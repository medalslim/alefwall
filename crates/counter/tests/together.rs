//! The helper and the window's side together, with made-up numbers and without
//! administrator rights. Needs the feature `trial`, whose helper cannot start a trace.
#![cfg(feature = "trial")]

use std::{
    env,
    fs::{self, OpenOptions},
    os::windows::io::{IntoRawHandle, OwnedHandle},
    process::{Child, Command, Stdio},
    sync::{Mutex, MutexGuard, PoisonError},
    thread::sleep,
    time::{Duration, Instant},
};

use alefwall_core::counting::Amount;
use alefwall_counter::{
    ended, pipe_name,
    window::{self, Helper, Trouble},
    wire::Message,
};

const HELPER: &str = env!("CARGO_BIN_EXE_alefwall-counter");
const SOON: Duration = Duration::from_secs(5);

/// One test at a time, so that few helpers run at once.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn command(args: &str, how: &str) -> Command {
    let mut command = Command::new(HELPER);
    command.args(args.split(' ')).env("ALEFWALL_COUNTER_TEST", how).env("ALEFWALL_COUNTER_WINDOW", env::current_exe().unwrap());
    command
}

fn hand_over(child: Child) -> OwnedHandle {
    // SAFETY: the handle is given away here and closed by its new owner.
    unsafe { window::process(OwnedHandle::from(child).into_raw_handle()) }.unwrap()
}

fn start(how: &str) -> Result<Helper, Trouble> {
    window::start(|args| Ok(hand_over(command(args, how).spawn().unwrap())))
}

/// Reads until there is trouble or `most` messages have come.
fn listen(helper: &mut Helper, most: usize) -> Result<Vec<Message>, Trouble> {
    let (mut all, begin) = (Vec::new(), Instant::now());
    while all.len() < most && begin.elapsed() < 2 * SOON {
        all.extend(helper.news()?);
        sleep(Duration::from_millis(20));
    }
    Ok(all)
}

#[test]
fn numbers_arrive_and_closing_ends_it() {
    let _one = alone();
    let mut helper = start("").unwrap();
    for message in listen(&mut helper, 2).unwrap() {
        assert_eq!(message.missed, 0);
        assert_eq!(message.amounts, [(102, Amount { down: 3_000, up: 0 }), (101, Amount { down: 1_500, up: 200 })]);
    }
    assert!(helper.ends_within(SOON));
}

#[test]
fn dropped_events_are_told() {
    let _one = alone();
    let mut helper = start("drops").unwrap();
    let missed: Vec<_> = listen(&mut helper, 3).unwrap().iter().take(3).map(|message| message.missed).collect();
    assert_eq!(missed, [0, 40, 0]);
}

#[test]
fn wrong_messages_end_it() {
    let _one = alone();
    for (how, trouble) in [("short", Trouble::Nonsense), ("order", Trouble::Nonsense), ("long", Trouble::Nonsense), ("crash", Trouble::Gone)] {
        let mut helper = start(how).unwrap();
        assert_eq!(listen(&mut helper, 5), Err(trouble), "{how}");
        assert!(helper.ends_within(SOON), "{how}");
    }
    let mut helper = start("full").unwrap();
    assert_eq!(listen(&mut helper, 1).unwrap()[0].amounts.len(), 501);
}

#[test]
fn a_session_ended_by_others_is_no_zero() {
    let _one = alone();
    let mut helper = start("lost").unwrap();
    assert_eq!(listen(&mut helper, 5), Err(Trouble::Gone));
    assert!(helper.ends_within(SOON));
}

#[test]
fn being_refused_by_windows_is_told_apart() {
    let _one = alone();
    let trouble = start("denied").and_then(|mut helper| listen(&mut helper, 5));
    assert_eq!(trouble, Err(Trouble::NotAllowed));
    assert_eq!(window::start(|_| Err(Trouble::Refused)).err(), Some(Trouble::Refused));
}

#[test]
fn a_killed_helper_is_noticed() {
    let _one = alone();
    let mut pid = 0;
    let mut helper = window::start(|args| {
        let child = command(args, "").spawn().unwrap();
        pid = child.id();
        Ok(hand_over(child))
    })
    .unwrap();
    listen(&mut helper, 1).unwrap();
    // Only the very process started above.
    assert!(Command::new("taskkill").args(["/F", "/PID", &pid.to_string()]).stdout(Stdio::null()).status().unwrap().success());
    assert_eq!(listen(&mut helper, 9), Err(Trouble::Gone));
}

#[test]
fn a_stranger_on_the_pipe_is_turned_away() {
    let _one = alone();
    let mut stranger = None;
    let result = window::start(|args| {
        let (me, once) = args.split_once(' ').unwrap();
        let name = pipe_name(me.parse().unwrap(), once);
        // The pipe exists once: nobody can put up a second one, and it can't be read.
        assert!(OpenOptions::new().read(true).open(&name).is_err());
        stranger = Some(OpenOptions::new().write(true).open(&name).unwrap());
        assert!(OpenOptions::new().write(true).open(&name).is_err(), "a second client");
        Ok(hand_over(command(args, "").spawn().unwrap()))
    });
    assert_eq!(result.err(), Some(Trouble::Stranger));
}

#[test]
fn the_helper_serves_only_the_window_that_started_it() {
    let _one = alone();
    let code = |command: &mut Command| command.status().unwrap().code();
    let once = "0".repeat(32);
    for args in ["", "x", "1", "1 2 3", "4 ..\\..\\file", &format!("-1 {once}")] {
        assert_eq!(code(&mut command(args, "")), Some(ended::NOT_FROM_A_WINDOW), "{args}");
    }
    assert_eq!(code(&mut command(&format!("4 {once}"), "")), Some(ended::WRONG_WINDOW), "no such pipe");
    // The right pipe, but made by a program that isn't the window.
    let result = window::start(|args| {
        let mut child = command(args, "").env_remove("ALEFWALL_COUNTER_WINDOW").spawn().unwrap();
        assert_eq!(child.wait().unwrap().code(), Some(ended::WRONG_WINDOW));
        Ok(hand_over(child))
    });
    assert!(result.is_err() || result.unwrap().news() == Err(Trouble::Gone));
}

/// Not a test of its own: the window that `the_helper_ends_with_a_killed_window` kills.
#[test]
fn play_window() {
    let Ok(note) = env::var("ALEFWALL_COUNTER_NOTE") else { return };
    let mut pid = 0;
    let mut helper = window::start(|args| {
        let child = command(args, "").spawn().unwrap();
        pid = child.id();
        Ok(hand_over(child))
    })
    .unwrap();
    listen(&mut helper, 1).unwrap();
    fs::write(note, pid.to_string()).unwrap();
    sleep(4 * SOON);
}

#[test]
fn the_helper_ends_with_a_killed_window() {
    let _one = alone();
    let note = env::temp_dir().join(format!("alefwall-counter-test-{}", std::process::id()));
    let mut window = Command::new(env::current_exe().unwrap()).args(["--exact", "play_window"]).env("ALEFWALL_COUNTER_NOTE", &note).stdout(Stdio::null()).spawn().unwrap();
    let begin = Instant::now();
    while !note.exists() && begin.elapsed() < 2 * SOON {
        sleep(Duration::from_millis(50));
    }
    sleep(Duration::from_millis(100));
    let helper = fs::read_to_string(&note);
    window.kill().unwrap();
    window.wait().unwrap();
    let (helper, _) = (helper.unwrap(), fs::remove_file(&note));
    let runs = || {
        let list = Command::new("tasklist").args(["/NH", "/FI", &format!("PID eq {helper}"), "/FI", "IMAGENAME eq alefwall-counter.exe"]).output().unwrap();
        String::from_utf8_lossy(&list.stdout).contains("alefwall-counter")
    };
    let begin = Instant::now();
    while runs() && begin.elapsed() < SOON {
        sleep(Duration::from_millis(100));
    }
    assert!(!runs());
}

#[test]
fn fifty_times_on_and_off() {
    let _one = alone();
    for round in 0..50 {
        let mut helper = start("").unwrap();
        if round % 10 == 0 {
            listen(&mut helper, 1).unwrap();
        }
        assert!(helper.ends_within(SOON), "round {round}");
    }
}

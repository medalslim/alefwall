//! The guard and those who talk to it, as real programs in a practice folder, with an engine
//! that filters nothing. This test's own program, copied there under the window's name, plays
//! the window. Needs the feature `trial`.
#![cfg(feature = "trial")]

use std::{
    env, fs,
    os::windows::io::AsRawHandle,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicU32, Ordering},
    thread::sleep,
    time::{Duration, Instant},
};

use alefwall_guard::{
    GUARD_FILE,
    link::{Link, Trouble},
    wire::{App, Big, LONGEST, No, Order, Reply, State},
};
use alefwall_rules::{File, Mode};
use alefwall_service::{
    CLIENTS, LIST_FILE,
    who::{Team, fingerprint},
};

use windows::Win32::{
    Foundation::HANDLE,
    System::{
        ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
        Threading::GetProcessHandleCount,
    },
};

const SOON: Duration = Duration::from_secs(8);

struct Practice {
    folder: PathBuf,
    pipe: String,
    hurries: bool,
    guard: Option<Child>,
}

impl Practice {
    fn new() -> Self {
        Self::with(false)
    }

    /// `hurries`: a second takes a thousandth of one.
    fn with(hurries: bool) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let pipe = format!("alefwall-guard-practice-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let folder = env::temp_dir().join(&pipe);
        fs::create_dir_all(&folder).unwrap();
        let folder = PathBuf::from(folder.canonicalize().unwrap().to_str().unwrap().trim_start_matches("\\\\?\\"));
        fs::copy(env!("CARGO_BIN_EXE_alefwall-guard"), folder.join(GUARD_FILE)).unwrap();
        CLIENTS.iter().chain(&["stranger.exe"]).for_each(|file| _ = fs::copy(env::current_exe().unwrap(), folder.join(file)).unwrap());
        let line = |file: &&str| format!("{} *{file}\n", fingerprint(&folder.join(file)).unwrap());
        fs::write(folder.join(LIST_FILE), [GUARD_FILE].iter().chain(&CLIENTS).map(line).collect::<String>()).unwrap();
        let mut practice = Self { folder, pipe, hurries, guard: None };
        practice.start();
        practice
    }

    fn start(&mut self) {
        let mut command = Command::new(self.folder.join(GUARD_FILE));
        command.arg("--practice").arg(&self.folder).arg(&self.pipe);
        if self.hurries {
            command.env("ALEFWALL_TRIAL_HURRY", "1");
        }
        self.guard = Some(command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
        let begin = Instant::now();
        while !fs::read_dir("\\\\.\\pipe\\").unwrap().flatten().any(|entry| entry.file_name() == *self.pipe) {
            assert!(begin.elapsed() < SOON, "it did not begin");
            sleep(Duration::from_millis(30));
        }
    }

    fn play(&self, file: &str, part: &str) -> bool {
        let mut command = Command::new(self.folder.join(file));
        command.args(["--exact", "play", "--nocapture"]).env("ALEFWALL_PLAY", part).env("ALEFWALL_PIPE", &self.pipe).env("ALEFWALL_FOLDER", &self.folder);
        command.status().unwrap().success()
    }

    /// Its own memory in KB, and its handles. The least of a few looks, because some is needed
    /// only for a moment.
    fn holds(&self) -> (usize, u32) {
        let guard = HANDLE(self.guard.as_ref().unwrap().as_raw_handle());
        let looks = (0..40).map(|_| {
            sleep(Duration::from_millis(25));
            let (mut memory, mut handles) = (PROCESS_MEMORY_COUNTERS_EX::default(), 0);
            // SAFETY: both have as much room as stated, and the process is ours.
            unsafe {
                GetProcessMemoryInfo(guard, (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>(), size_of_val(&memory) as u32).unwrap();
                GetProcessHandleCount(guard, &mut handles).unwrap();
            }
            (memory.PrivateUsage / 1024, handles)
        });
        looks.reduce(|a, b| (a.0.min(b.0), a.1.min(b.1))).unwrap()
    }

    /// Closes its input, as if Windows told it to stop.
    fn stop(&mut self) -> Option<i32> {
        let mut guard = self.guard.take()?;
        drop(guard.stdin.take());
        let begin = Instant::now();
        while begin.elapsed() < SOON {
            if let Some(code) = guard.try_wait().unwrap() {
                return code.code();
            }
            sleep(Duration::from_millis(30));
        }
        guard.kill().unwrap();
        None
    }
}

impl Drop for Practice {
    fn drop(&mut self) {
        let _ = self.stop();
        for _ in 0..20 {
            if fs::remove_dir_all(&self.folder).is_ok() {
                break;
            }
            sleep(Duration::from_millis(100));
        }
    }
}

/// Not a test of its own: what the copies with our programs' names do.
#[test]
fn play() {
    let Ok(part) = env::var("ALEFWALL_PLAY") else { return };
    let (pipe, folder) = (env::var("ALEFWALL_PIPE").unwrap(), env::var("ALEFWALL_FOLDER").unwrap());
    let open = || Link::open(&Team::practice(folder.clone().into(), format!(r"\\.\pipe\{pipe}")));
    // In place of Windows' question, which would start the same program as administrator.
    let approve = |number: u32| Command::new(format!("{folder}\\{GUARD_FILE}")).args(["--approve", &number.to_string(), &folder, &pipe]).status().unwrap().code();
    let app = File::new(&format!("{folder}\\stranger.exe")).unwrap();
    match part.as_str() {
        "use" => {
            let mut link = open().unwrap();
            assert_eq!(link.status().unwrap().state, State::Off);
            assert_eq!(link.ask(&Order::Block { apps: vec![App { name: "Stranger".into(), file: app.clone() }], sure: false }), Ok(Reply::Done));
            assert_eq!(link.ask(&Order::TurnOn { mode: Mode::BlockChosen }), Ok(Reply::Done));
            assert!(link.status().unwrap().state == State::On && link.rules().unwrap()[0].file == app);
            // No pause before somebody has said that everything still works.
            assert!(matches!(link.ask(&Order::Propose(Big::Pause)), Ok(Reply::No(No::Nonsense))));
            assert_eq!(link.ask(&Order::Confirm), Ok(Reply::Done));
            let Ok(Reply::Number { number, .. }) = link.ask(&Order::Propose(Big::Pause)) else { panic!() };
            assert_eq!(approve(number), Some(0));
            assert!(matches!(link.status().unwrap().state, State::Paused(290..=300)));
            assert!(matches!(link.ask(&Order::Propose(Big::Pause)), Ok(Reply::No(No::TooSoon(_)))));
            assert_eq!(link.ask(&Order::Resume), Ok(Reply::Done));
        }
        "big" => {
            let mut link = open().unwrap();
            assert_eq!(link.status().unwrap().state, State::On, "kept over a restart");
            let mut propose = |big| match link.ask(&Order::Propose(big)) {
                Ok(Reply::Number { number, .. }) => number,
                other => panic!("{other:?}"),
            };
            let number = propose(Big::Export);
            assert_eq!((approve(number + 1), approve(number)), (Some(9), Some(0)));
            let Ok(Reply::Text(text)) = link.ask(&Order::Fetch { number }) else { panic!() };
            let mut propose = |big| match link.ask(&Order::Propose(big)) {
                Ok(Reply::Number { number, .. }) => number,
                other => panic!("{other:?}"),
            };
            assert_eq!(approve(propose(Big::Unblock { apps: vec![App { name: "Stranger".into(), file: app.clone() }] })), Some(0));
            assert_eq!(approve(propose(Big::Wipe)), Some(0));
            // Longer than what is read at once, and than the room in the pipe.
            assert_eq!(approve(propose(Big::Import { text: text + &" ".repeat(300_000) })), Some(0));
            assert_eq!(approve(propose(Big::TurnOff)), Some(0));
            assert!(link.status().unwrap().state == State::Off && link.rules().unwrap().len() == 1);
        }
        "window can't approve" => {
            let mut link = open().unwrap();
            assert!(link.status().is_ok());
            assert_eq!(link.ask(&Order::Approve { number: 1 }), Err(Trouble::Away));
        }
        "stranger" => assert_eq!(open().unwrap().ask(&Order::Status), Err(Trouble::Away)),
        "largest" => {
            let mut link = open().unwrap();
            let text = "\"".repeat(alefwall_rules::MOST_BYTES);
            assert!(matches!(link.ask(&Order::Propose(Big::Import { text })), Ok(Reply::No(No::Import(_)))));
            // More than it takes ends this talk, and only this one.
            assert_eq!(link.ask(&Order::Propose(Big::Import { text: "x".repeat(LONGEST) })), Err(Trouble::Away));
            assert!(open().unwrap().status().is_ok());
        }
        "often" => {
            let mut link = open().unwrap();
            assert!((50..100).contains(&(0..1000).take_while(|_| link.status().is_ok()).count()));
            assert!(open().unwrap().status().is_ok());
        }
        "all day" => for n in 0..1000 {
            let mut link = open().unwrap();
            assert!(link.status().is_ok() && link.rules().is_ok() && link.unheld().is_ok());
            assert!(matches!(link.ask(&Order::Stopped), Ok(Reply::Stopped(_))));
            if n % 10 > 0 {
                continue;
            }
            // Looks at the file, at links and at what Windows protects.
            let block = Big::Block { apps: vec![App { name: "Stranger".into(), file: app.clone() }], sure: false };
            assert!(matches!(link.ask(&Order::Propose(block)), Ok(Reply::Number { .. })));
            // Reads and writes the rules.
            assert_eq!(link.ask(&Order::Block { apps: vec![App { name: "Stranger".into(), file: app.clone() }], sure: false }), Ok(Reply::Done));
        },
        "turn on" => assert_eq!(open().unwrap().ask(&Order::TurnOn { mode: Mode::BlockChosen }), Ok(Reply::Done)),
        other => panic!("{other}"),
    }
}

#[test]
fn it_holds_no_more_after_many_callers_than_after_some() {
    let practice = Practice::with(true);
    for on in [false, true] {
        if on {
            assert!(practice.play(CLIENTS[0], "turn on"));
        }
        assert!(practice.play(CLIENTS[0], "all day"));
        let before = practice.holds();
        (0..3).for_each(|_| assert!(practice.play(CLIENTS[0], "all day")));
        let after = practice.holds();
        println!("{before:?} KB and handles, then {after:?}");
        assert!(after.0 <= before.0 + 400 && after.1 <= before.1 + 6, "{before:?} {after:?}");
    }
}

#[test]
fn it_does_what_it_is_told_and_keeps_it() {
    let mut practice = Practice::new();
    assert!(practice.play(CLIENTS[0], "use"));
    assert_eq!(practice.stop(), Some(0));
    practice.start();
    assert!(practice.play(CLIENTS[1], "big"));
}

#[test]
fn it_answers_only_our_programs_and_only_what_they_may() {
    let practice = Practice::new();
    assert!(practice.play("stranger.exe", "stranger"));
    assert!(practice.play(CLIENTS[0], "window can't approve"));
}

#[test]
fn too_much_or_too_often_ends_only_that_talk() {
    let practice = Practice::new();
    assert!(practice.play(CLIENTS[0], "largest"));
    assert!(practice.play(CLIENTS[0], "often"));
}

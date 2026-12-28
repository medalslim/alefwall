//! The guard. Windows starts it, `--install` and `--remove` add and remove it, and
//! `--approve` is what Windows asks about when somebody wants one of the big things.

use std::{
    process::ExitCode,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

use alefwall_counter::modest;
use alefwall_engine::FilterEngine;
use alefwall_guard::{ask::DECLINED, inward, link, wire::{Order, Reply}};
use alefwall_service::who::Team;
use guard::Guard;

mod devices;
mod guard;
mod install;
mod question;
mod server;
#[cfg(not(feature = "trial"))]
mod windows_service;

mod ended {
    pub const NOT_REACHED: u8 = 8;
    pub const REFUSED: u8 = 9;
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--install"] => ExitCode::from(install::install()),
        ["--remove"] if !question::is_administrator() || question::started_by_an_administrator() || question::yes(vec![question::REMOVE.into()]) => ExitCode::from(install::remove()),
        ["--remove"] => ExitCode::from(DECLINED),
        // Other devices and an app. This changes rules of Windows Firewall, and nothing of the guard.
        #[cfg(not(feature = "trial"))]
        ["--stopped-devices"] => devices::list(alefwall_service::home::root().map(|root| inward::Notes::new(&root))),
        #[cfg(feature = "trial")]
        ["--stopped-devices", folder] => devices::list(Some(inward::Notes::practice(std::path::Path::new(folder)))),
        #[cfg(not(feature = "trial"))]
        [what @ (inward::STOP | inward::ALLOW), path] => devices::change(what, Some(path)),
        #[cfg(not(feature = "trial"))]
        [inward::ALLOW_ALL] => devices::change(inward::ALLOW_ALL, None),
        #[cfg(feature = "trial")]
        [what @ (inward::STOP | inward::ALLOW), path, folder] => devices::practise(what, Some(path), folder),
        #[cfg(feature = "trial")]
        [inward::ALLOW_ALL, folder] => devices::practise(inward::ALLOW_ALL, None, folder),
        #[cfg(not(feature = "trial"))]
        ["--approve", number] => approve(link::team(), number),
        #[cfg(feature = "trial")]
        ["--approve", number, folder, pipe] => approve(Some(practice_team(folder, pipe)), number),
        #[cfg(feature = "trial")]
        ["--practice", folder, pipe] => practice(folder, pipe),
        #[cfg(feature = "trial")]
        ["--question", count] => {
            let files = (0..count.parse().unwrap_or(1)).filter_map(|n| alefwall_rules::File::new(&format!(r"C:\Users\Somebody\AppData\Local\Some app {n}\app-1.0.{n}\app.exe"))).collect();
            let question = alefwall_guard::wire::Question { what: alefwall_guard::wire::Asks::Unblock, blocked: 40, frees: files, blocks: Vec::new() };
            if question::wanted(&question) { ExitCode::SUCCESS } else { ExitCode::from(DECLINED) }
        }
        #[cfg(not(feature = "trial"))]
        [] => {
            modest::give_up_what_is_not_needed();
            if windows_service::dispatch() { ExitCode::SUCCESS } else { ExitCode::from(2) }
        }
        _ => ExitCode::from(2),
    }
}

/// Windows has asked, and now the person sees what about. Then this tells the guard, which makes
/// sure itself that Windows did.
fn approve(team: Option<Team>, number: &str) -> ExitCode {
    modest::give_up_what_is_not_needed();
    let Ok(number) = number.parse() else { return ExitCode::from(2) };
    // Opened anew each time, because the guard doesn't wait as long as a person may need.
    let ask = |order| team.as_ref().and_then(|team| link::Link::open(team).and_then(|mut link| link.ask(&order)).ok());
    let question = match ask(Order::Ask { number }) {
        Some(Reply::Question(question)) => question,
        Some(_) => return ExitCode::from(ended::REFUSED),
        None => return ExitCode::from(ended::NOT_REACHED),
    };
    if cfg!(not(feature = "trial")) && !question::wanted(&question) {
        return ExitCode::from(DECLINED);
    }
    match ask(Order::Approve { number }) {
        Some(Reply::Done) => ExitCode::SUCCESS,
        Some(_) => ExitCode::from(ended::REFUSED),
        None => ExitCode::from(ended::NOT_REACHED),
    }
}

/// The guard's clock, in seconds. In a test a second can take a thousandth of one, so that a
/// whole day fits into a test.
fn seconds(since: Instant) -> u64 {
    if hurries() { since.elapsed().as_millis() as u64 } else { since.elapsed().as_secs() }
}

fn hurries() -> bool {
    cfg!(feature = "trial") && std::env::var_os("ALEFWALL_TRIAL_HURRY").is_some()
}

fn locked<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|broken| broken.into_inner())
}

/// A fault anywhere ends all of it. Windows then takes the filters away, and starts it again.
fn end_with_any_fault() {
    std::panic::set_hook(Box::new(|_| std::process::exit(70)));
}

/// Applies the rules and answers until it is told to stop. Then nothing of it is left.
fn work<E: FilterEngine + Send + 'static>(team: Team, owner: &'static str, guard: Guard<E>, stop: &Receiver<()>) {
    let begin = Instant::now();
    let (guard, ended) = (Arc::new(Mutex::new(guard)), Arc::new(AtomicBool::new(false)));
    let (theirs, ends) = (guard.clone(), ended.clone());
    let answers = thread::spawn(move || server::run(&Arc::new(team), owner, &theirs, &ends, begin));
    loop {
        let now = seconds(begin);
        let next = {
            let mut guard = locked(&guard);
            guard.tick(now);
            guard.next(now)
        };
        if !matches!(stop.recv_timeout(if hurries() { Duration::from_millis(next) } else { Duration::from_secs(next) }), Err(RecvTimeoutError::Timeout)) {
            break;
        }
    }
    ended.store(true, Ordering::Relaxed);
    locked(&guard).end();
    let _ = answers.join();
}

fn stopper() -> (Sender<()>, Receiver<()>) {
    channel()
}

#[cfg(feature = "trial")]
fn practice_team(folder: &str, pipe: &str) -> Team {
    Team::practice(folder.into(), format!(r"\\.\pipe\{pipe}"))
}

/// For tests: an ordinary program with an engine that filters nothing. It ends when its input
/// is closed, so never later than the test.
#[cfg(feature = "trial")]
fn practice(folder: &str, pipe: &str) -> ExitCode {
    modest::give_up_what_is_not_needed();
    end_with_any_fault();
    let Some(me) = alefwall_service::home::me() else { return ExitCode::from(2) };
    let (give, take) = stopper();
    thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        let _ = give.send(());
    });
    let Some(essential) = alefwall_guard::essential() else { return ExitCode::from(2) };
    let file = std::path::Path::new(folder).join("rules.json");
    let mut engine = alefwall_engine::pretend::Pretend::default();
    engine.restless = true;
    let guard = Guard::new(engine, file, essential, install::publisher, alefwall_guard::careful::needs_care);
    work(practice_team(folder, pipe), me.leak(), guard, &take);
    ExitCode::SUCCESS
}

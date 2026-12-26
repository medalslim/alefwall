//! Answers our own window and tray icon, and nobody else.

use std::{
    os::windows::io::OwnedHandle,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use alefwall_service::{
    CLIENTS,
    end::{End, Fault, owned},
    who::Team,
    wire::{LONGEST_ANSWER, LONGEST_QUESTION, Question},
};
use windows::{
    Win32::{
        Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX},
        System::Pipes::{CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE},
    },
    core::HSTRING,
};

use crate::{books::Books, fence::Described, people, watch::locked};

/// Windows and tray icons at once, on the whole PC.
const MOST: usize = 12;
/// The first question has to come at once, and later ones at least this often.
const FIRST: Duration = Duration::from_secs(2);
const IDLE: Duration = Duration::from_secs(90);
/// How long an answer may take to be picked up.
const SLOW: Duration = Duration::from_secs(4);

/// People who are signed in at this PC may ask, but not make a pipe with this name. Nobody
/// from another PC may do anything.
fn rules(owner: &str) -> String {
    format!("D:P(D;;GA;;;NU)(A;;GA;;;{owner})(A;;GA;;;SY)(A;;0x12018b;;;IU)")
}

/// Questions cost points, which come back with time. Whoever runs out is sent away.
struct Points {
    left: f64,
    then: Instant,
}

impl Points {
    fn new() -> Self {
        Self { left: 60.0, then: Instant::now() }
    }

    fn pay(&mut self, question: &Question) -> bool {
        // Those that write to the disk cost more. A whole history has at most 70 pieces.
        let price = match question {
            Question::Status | Question::News => 1.0,
            // A long list takes several, one after another.
            Question::Links(_) => 0.5,
            Question::Bring { .. } => 0.5,
            _ => 8.0,
        };
        self.left = (self.left + self.then.elapsed().as_secs_f64() * 4.0).min(60.0) - price;
        self.then = Instant::now();
        self.left >= 0.0
    }
}

fn make(name: &str, owner: &str, first: bool) -> Option<End> {
    let described = Described::new(&rules(owner)).ok()?;
    let mut open = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
    if first {
        // Nobody may have made one with this name before.
        open |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    let mode = PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_REJECT_REMOTE_CLIENTS;
    // SAFETY: the name and the description stay until after the call.
    let pipe: OwnedHandle = owned(unsafe {
        CreateNamedPipeW(&HSTRING::from(name), open, mode, MOST as u32 + 1, LONGEST_ANSWER as u32, LONGEST_QUESTION as u32, 0, Some(&described.attributes()))
    })?;
    End::new(pipe)
}

/// Runs until `stop` is set. One end always waits, so the name stays ours all the time.
pub fn run(team: &Arc<Team>, owner: &str, books: &Arc<Mutex<Books>>, stop: &Arc<AtomicBool>) {
    let busy = Arc::new(AtomicUsize::new(0));
    let mut waiting: Option<End> = None;
    let mut first = true;
    while !stop.load(Ordering::Relaxed) {
        let Some(end) = waiting.take().or_else(|| make(&team.pipe, owner, first)) else {
            // Somebody else has the name. They get nothing from our window, which looks who
            // it is talking to. It may be free later.
            thread::sleep(Duration::from_millis(if first { 1_000 } else { 100 }));
            continue;
        };
        first = false;
        match end.connect(Duration::from_millis(500)) {
            Err(Fault::Late) => {
                waiting = Some(end);
                continue;
            }
            // Somebody came and left at once.
            Err(Fault::Broken) | Ok(()) => waiting = make(&team.pipe, owner, false),
        }
        if waiting.is_none() {
            first = true;
        }
        if busy.fetch_add(1, Ordering::Relaxed) >= MOST {
            busy.fetch_sub(1, Ordering::Relaxed);
            continue;
        }
        let (team, books, theirs, ends) = (team.clone(), books.clone(), busy.clone(), stop.clone());
        let talk = move || {
            talk(&end, &team, &books, &ends);
            drop(end);
            theirs.fetch_sub(1, Ordering::Relaxed);
        };
        if thread::Builder::new().name("talk".into()).stack_size(256 * 1024).spawn(talk).is_err() {
            busy.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

/// The icon needs to know how the service is, and nothing else.
fn may(window: bool, question: &Question) -> bool {
    window || matches!(question, Question::Status)
}

fn talk(end: &End, team: &Team, books: &Mutex<Books>, stop: &AtomicBool) {
    let mut pid = 0;
    // SAFETY: a question about our own handle.
    if unsafe { GetNamedPipeClientProcessId(end.pipe(), &mut pid) }.is_err() {
        return;
    }
    let [window, icon] = CLIENTS.map(|file| team.knows(pid, &[file]));
    if !window && !icon {
        return;
    }
    // Windows tells who it is only after something was read.
    let Ok(question) = end.receive(LONGEST_QUESTION, FIRST) else { return };
    let Some((sid, session)) = people::at_the_other_end(end.pipe()) else { return };
    let Some(me) = locked(books).welcome(&sid, session) else { return };
    let mut points = Points::new();
    let mut message = Ok(question);
    while let Ok(question) = &message {
        let Some(question) = Question::read(question).filter(|question| may(window, question) && points.pay(question)) else { break };
        let Some(answer) = locked(books).answer(me, &question) else { break };
        if stop.load(Ordering::Relaxed) || end.send(&answer.write(), SLOW).is_err() {
            break;
        }
        message = end.receive(LONGEST_QUESTION, IDLE);
    }
    locked(books).goodbye(me);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asking_too_often_ends_it() {
        let mut points = Points::new();
        assert_eq!((0..1_000).take_while(|_| points.pay(&Question::News)).count(), 60);
        let mut points = Points::new();
        assert!((0..1_000).take_while(|_| points.pay(&Question::Save)).count() < 9);
        let mut points = Points::new();
        let piece = Question::Bring { packed: false, from: 0, all: 1, bytes: vec![1] };
        assert!((0..70).all(|_| points.pay(&piece)) && points.pay(&Question::Brought), "a whole history");
    }
}

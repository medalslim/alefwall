//! The watching itself: once a second it takes what Windows' events brought, and now and
//! then it looks through Windows' lists as well, in case an event was dropped.

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        mpsc::{Receiver, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

use alefwall_watch::{
    kept::local_minute,
    flows::State,
    apps::Own,
    net::{Link, News, Paths},
    vpn::{Looker, Search},
};

use crate::{
    books::{Books, Seen},
    events::{self as windows, Events},
    people,
};

pub enum Order {
    Stop,
    /// Somebody signed in or out.
    #[cfg_attr(feature = "trial", allow(dead_code))]
    People,
}

/// Seconds between two looks through the lists, with events and without.
const LIST: u64 = 10;
const LIST_ALONE: u64 = 2;
/// Seconds until events are asked for again after they ended.
const AGAIN: u64 = 60;

pub fn locked(books: &Mutex<Books>) -> MutexGuard<'_, Books> {
    books.lock().unwrap_or_else(PoisonError::into_inner)
}

fn look_again(books: &Mutex<Books>) {
    let (now, running) = (people::signed_in(), people::sessions().into_values().collect());
    locked(books).look_again(now, &running);
}

/// Runs until it is told to stop, then saves everything.
pub fn run(books: &Arc<Mutex<Books>>, orders: &Receiver<Order>) {
    let begin = Instant::now();
    let mut events = Events::start();
    let (paths, mut news) = (Paths::new(), News::default());
    let (mut listed, mut asked, mut looked) = (None, 0, 0);
    let mut last = 0;
    let mut before = HashMap::new();
    let mut sessions: HashMap<u32, u32> = HashMap::new();
    let (mut looker, mut search) = (Looker::default(), Search::default());
    let mut own = Own::default();
    let mut mine = windows::mine();
    locked(books).signed_in(people::signed_in());
    loop {
        match orders.recv_timeout(Duration::from_secs(1)) {
            Err(RecvTimeoutError::Timeout) => {}
            Ok(Order::People) => {
                look_again(books);
                looked = begin.elapsed().as_secs();
                continue;
            }
            Ok(Order::Stop) | Err(RecvTimeoutError::Disconnected) => break,
        }
        let time = begin.elapsed().as_secs();
        if events.as_ref().is_some_and(|events| !events.running()) {
            events = None;
            asked = time;
        }
        let mut missed = false;
        if events.is_none() && time >= asked + AGAIN {
            asked = time;
            events = Events::start();
            // What happened in between was not counted.
            missed = events.is_some();
        }
        let mut seen = Seen { minute: local_minute(), time, seconds: (time - last) as u32, counting: events.is_some(), ..Seen::default() };
        last = time;
        if let Some(events) = &mut events {
            let (amounts, opened, flows, dropped, crowded) = events.take(&mine);
            (seen.amounts, seen.opened, seen.flows, seen.missed, seen.crowded) = (amounts, opened, flows, dropped || missed, crowded);
        }
        // As often as the amounts come, so that nothing is counted for the wrong one for long.
        let vpn = looker.look();
        let each = if events.is_some() { LIST } else { LIST_ALONE };
        if listed.is_none_or(|then| time >= then + each) {
            listed = Some(time);
            mine = windows::mine();
            let now = windows::listed();
            let whole = now.failed == [false; 2];
            let open = now.links.iter().filter(|(_, state)| *state == State::Open);
            seen.links = open.map(|(ends, _)| Link { pid: ends.pid, local: ends.local, local_port: ends.local_port, remote: ends.remote, port: ends.port }).collect();
            seen.listed = Some(now);
            // After half a list, the other half would seem new.
            let new = if whole { news.since(&seen.links) } else { HashMap::new() };
            if events.is_none() {
                // Without events, what is new in the list has to do.
                let place = |pid: u32| seen.links.iter().find(|link| link.pid == pid).map(|link| (pid, link.remote));
                seen.opened = new.iter().flat_map(|(&pid, &count)| std::iter::repeat_n(place(pid), count)).flatten().collect();
            }
        }
        let pids: HashSet<u32> = seen.amounts.keys().copied().chain(seen.opened.iter().map(|(pid, _)| *pid)).chain(seen.links.iter().map(|link| link.pid)).chain(locked(books).nameless()).collect();
        let pids: HashSet<u32> = pids.into_iter().chain(seen.flows.keys().map(|ends| ends.pid)).chain(seen.listed.iter().flat_map(|listed| &listed.links).map(|(ends, _)| ends.pid)).collect();
        // Asked anew each time, because Windows uses process numbers again. One that has just
        // ended is still known from the look before.
        seen.paths = pids.iter().filter_map(|&pid| Some((pid, paths.of(pid).or_else(|| before.remove(&pid))?))).collect();
        // Whose programs they are matters most when several people are signed in.
        let changed = pids.iter().any(|pid| !sessions.contains_key(pid) || before.get(pid).is_some_and(|path| seen.paths.get(pid) != Some(path)));
        if changed || listed == Some(time) || locked(books).several() {
            let old = std::mem::replace(&mut sessions, people::sessions());
            for pid in &pids {
                if let (false, Some(&session)) = (sessions.contains_key(pid), old.get(pid)) {
                    sessions.insert(*pid, session);
                }
            }
        }
        let known: Vec<u32> = seen.paths.iter().filter(|(_, path)| own.is(path)).map(|(pid, _)| *pid).collect();
        seen.carriers = search.look(&vpn, seen.flows.keys().map(|ends| (ends.pid, ends.local, ends.remote)), &known, |pid| paths.of(pid));
        before.clone_from(&seen.paths);
        seen.sessions = pids.iter().filter_map(|pid| Some((*pid, *sessions.get(pid)?))).collect();
        let stranger = seen.sessions.values().any(|&session| !locked(books).knows_session(session));
        if stranger && time >= looked + 30 {
            looked = time;
            look_again(books);
        }
        locked(books).write(&seen);
    }
    locked(books).save_all();
}

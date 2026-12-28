//! Takes orders from our own window and tray icon, and nobody else.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use alefwall_engine::FilterEngine;
use alefwall_guard::{
    GUARD_FILE,
    wire::{LONGEST, Order, read, write},
};
use alefwall_service::{
    CLIENTS,
    asker::{self, Asker},
    end::{End, Fault, rules},
    who::Team,
};
use windows::Win32::System::Pipes::GetNamedPipeClientProcessId;

use crate::{guard::{By, Guard}, locked, seconds};

/// Windows and tray icons at once, on the whole PC.
const MOST: usize = 12;
const FIRST: Duration = Duration::from_secs(2);
const IDLE: Duration = Duration::from_secs(90);
const SLOW: Duration = Duration::from_secs(4);
/// Orders in a row, and how many more each second.
const ROW: f64 = 60.0;
const SPEED: f64 = 4.0;

fn make(name: &str, owner: &str, first: bool) -> Option<End> {
    End::make(name, &rules(owner), first, MOST as u32 + 1, (64 * 1024, 64 * 1024))
}

/// Runs until `stop` is set. One end always waits, so the name stays ours all the time.
pub fn run<E: FilterEngine + Send + 'static>(team: &Arc<Team>, owner: &str, guard: &Arc<Mutex<Guard<E>>>, stop: &Arc<AtomicBool>, begin: Instant) {
    let busy = Arc::new(AtomicUsize::new(0));
    let mut waiting: Option<End> = None;
    while !stop.load(Ordering::Relaxed) {
        // If others go on with this name, it is ours no more until all of those have left.
        let Some(end) = waiting.take().or_else(|| make(&team.pipe, owner, true)) else {
            thread::sleep(Duration::from_millis(500));
            continue;
        };
        if end.connect(Duration::from_millis(500)) == Err(Fault::Late) {
            waiting = Some(end);
            continue;
        }
        waiting = make(&team.pipe, owner, false);
        if busy.fetch_add(1, Ordering::Relaxed) >= MOST {
            busy.fetch_sub(1, Ordering::Relaxed);
            continue;
        }
        let (team, guard, theirs, ends) = (team.clone(), guard.clone(), busy.clone(), stop.clone());
        let talk = move || {
            talk(&end, &team, &guard, &ends, begin);
            drop(end);
            theirs.fetch_sub(1, Ordering::Relaxed);
        };
        if thread::Builder::new().name("talk".into()).stack_size(512 * 1024).spawn(talk).is_err() {
            busy.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

/// In a test, an administrator can play somebody who isn't one, never the other way round.
fn administrator(asker: &Asker) -> bool {
    asker.administrator && !(cfg!(feature = "trial") && std::env::var_os("ALEFWALL_TRIAL_STANDARD").is_some())
}

fn talk<E: FilterEngine>(end: &End, team: &Team, guard: &Mutex<Guard<E>>, stop: &AtomicBool, begin: Instant) {
    let mut pid = 0;
    // SAFETY: a question about our own handle.
    if unsafe { GetNamedPipeClientProcessId(end.pipe(), &mut pid) }.is_err() {
        return;
    }
    // The guard's own program comes only to say that Windows has asked, and says nothing else.
    let approver = team.knows(pid, &[GUARD_FILE]);
    if !approver && !team.knows(pid, &CLIENTS) {
        return;
    }
    // Windows tells who it is only after something was read.
    let Ok(mut message) = end.receive(LONGEST, FIRST) else { return };
    let Some(asker) = asker::at_the_other_end(end.pipe()) else { return };
    let (mut left, mut then) = (ROW, Instant::now());
    loop {
        left = (left + then.elapsed().as_secs_f64() * SPEED).min(ROW) - 1.0;
        then = Instant::now();
        let Some(order) = read::<Order>(&message).filter(|_| left >= 0.0) else { return };
        if approver != matches!(order, Order::Ask { .. } | Order::Approve { .. }) {
            return;
        }
        let approved = approver && (asker.approved || cfg!(feature = "trial"));
        let reply = locked(guard).answer(order, &By { sid: &asker.sid, approved, administrator: administrator(&asker) }, seconds(begin));
        if stop.load(Ordering::Relaxed) || end.send(&write(&reply), SLOW).is_err() {
            return;
        }
        match end.receive(LONGEST, IDLE) {
            Ok(next) => message = next,
            Err(_) => return,
        }
    }
}

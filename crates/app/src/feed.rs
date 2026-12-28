//! Brings in what the apps are doing, on a thread of its own. The window only picks
//! up what is ready and never waits, so slow data cannot hold up drawing. If reading fails,
//! the window stays, and reading starts again a few times.

use std::{
    sync::{
        Arc, Mutex, TryLockError,
        atomic::{AtomicU8, AtomicU64, Ordering},
        mpsc::{self, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use crate::safety::{contained, give_back, locked};

/// Reading may fail this often in `SPELL`. After that it stops, because it will not get better.
const MOST_FAULTS: usize = 5;
const SPELL: Duration = Duration::from_secs(600);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Health {
    Fine,
    /// It failed lately, and went on.
    Shaky,
    /// The values stay as they are now.
    Stopped,
}

struct Slot<T> {
    /// Goes up with each new set of values.
    number: AtomicU64,
    values: Mutex<T>,
    health: AtomicU8,
}

impl<T> Slot<T> {
    fn set_health(&self, health: Health) {
        if self.health.swap(health as u8, Ordering::Relaxed) != health as u8 {
            self.number.fetch_add(1, Ordering::Release);
        }
    }
}

/// How many looks there were.
#[cfg(feature = "trial")]
pub static LOOKS: AtomicU64 = AtomicU64::new(0);

pub struct Feed<T> {
    slot: Arc<Slot<T>>,
    seen: u64,
    /// Dropped with the feed, which ends the thread. Nobody waits for that.
    open: Sender<()>,
}

impl<T: Clone + PartialEq + Send + 'static> Feed<T> {
    /// Asks `source` again and again, with a pause of `each` between.
    pub fn start(first: T, each: impl Fn() -> Duration + Send + 'static, mut source: impl FnMut() -> T + Send + 'static) -> Self {
        let slot = Arc::new(Slot { number: AtomicU64::new(0), values: Mutex::new(first), health: AtomicU8::new(Health::Fine as u8) });
        let (open, closed) = mpsc::channel::<()>();
        let mine = slot.clone();
        let run = move || {
            let mut faults: Vec<Instant> = Vec::new();
            loop {
                #[cfg(feature = "trial")]
                LOOKS.fetch_add(1, Ordering::Relaxed);
                if let Some(new) = contained(&mut source) {
                    // The lock is held only to put finished values in place.
                    let mut values = locked(&mine.values);
                    if *values != new {
                        *values = new;
                        mine.number.fetch_add(1, Ordering::Release);
                    }
                } else {
                    faults.push(Instant::now());
                }
                faults.retain(|then| then.elapsed() < SPELL);
                if faults.len() > MOST_FAULTS {
                    return mine.set_health(Health::Stopped);
                }
                mine.set_health(if faults.is_empty() { Health::Fine } else { Health::Shaky });
                // Each look leaves gaps between what stays, and over hours they would add up.
                #[cfg(feature = "trial")]
                let give_back = || if crate::trial::number::<u8>("ALEFWALL_TRIAL_HOARD").is_none() { give_back() };
                give_back();
                // A word from the window means: look again now.
                #[cfg(feature = "trial")]
                let each = || crate::trial::hurried(each());
                if closed.recv_timeout(each()) == Err(RecvTimeoutError::Disconnected) {
                    return;
                }
            }
        };
        // Without the thread the window still works, with the values it started with.
        if thread::Builder::new().name("data".into()).stack_size(256 * 1024).spawn(run).is_err() {
            slot.set_health(Health::Stopped);
        }
        Self { slot, seen: 0, open }
    }

    /// Looks again without the usual pause.
    pub fn hurry(&self) {
        let _ = self.open.send(());
    }

    pub fn health(&self) -> Health {
        match self.slot.health.load(Ordering::Relaxed) {
            0 => Health::Fine,
            1 => Health::Shaky,
            _ => Health::Stopped,
        }
    }

    /// The newest values, if there are any not seen yet. Never waits.
    pub fn newest(&mut self) -> Option<T> {
        let number = self.slot.number.load(Ordering::Acquire);
        if number == self.seen {
            return None;
        }
        let values = match self.slot.values.try_lock() {
            Ok(values) => values.clone(),
            Err(TryLockError::Poisoned(values)) => values.into_inner().clone(),
            Err(TryLockError::WouldBlock) => return None,
        };
        self.seen = number;
        Some(values)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Waits for the feed to be like this, and returns the values it has then.
    fn wait_for(feed: &mut Feed<u32>, health: Health, value: u32) {
        let (start, mut last) = (Instant::now(), 0);
        while (feed.health(), last) != (health, value) {
            last = feed.newest().unwrap_or(last);
            assert!(start.elapsed() < Duration::from_secs(10), "{:?} {last}", feed.health());
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn reading_goes_on_after_a_fault() {
        let mut turn = 0;
        let mut feed = Feed::start(0, || Duration::from_millis(1), move || {
            turn += 1;
            assert!(!(3..6).contains(&turn), "made to fail");
            turn.min(20)
        });
        wait_for(&mut feed, Health::Shaky, 20);
    }

    #[test]
    fn reading_that_always_fails_stops_and_keeps_the_last_values() {
        let (tell, told) = mpsc::channel();
        let mut turn = 0;
        let mut feed = Feed::start(0, || Duration::from_millis(1), move || {
            turn += 1;
            tell.send(turn).unwrap();
            assert!(turn < 3, "made to fail");
            turn
        });
        wait_for(&mut feed, Health::Stopped, 2);
        assert_eq!(told.iter().last(), Some(2 + MOST_FAULTS as u32 + 1), "it tries no more");
    }

    #[test]
    fn a_lock_held_during_a_fault_still_opens() {
        let shared = Arc::new(Mutex::new(5));
        let theirs = shared.clone();
        assert!(thread::spawn(move || { let _held = theirs.lock(); panic!("made to fail") }).join().is_err());
        assert!(shared.is_poisoned());
        assert_eq!(*locked(&shared), 5);
    }

    #[test]
    fn slow_data_never_makes_the_window_wait() {
        let mut feed = Feed::start(vec![], || Duration::ZERO, || {
            thread::sleep(Duration::from_millis(400));
            vec![1.0]
        });
        let (start, mut worst, mut found) = (Instant::now(), Duration::ZERO, None);
        while found.is_none() && start.elapsed() < Duration::from_secs(10) {
            let ask = Instant::now();
            found = feed.newest();
            worst = worst.max(ask.elapsed());
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(found, Some(vec![1.0]));
        assert!(worst < Duration::from_millis(100), "{worst:?}");
        assert_eq!(feed.newest(), None, "the same values are not news");
    }
}

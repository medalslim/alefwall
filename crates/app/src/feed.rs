//! Brings in what the apps are doing, on a thread of its own. The window only picks
//! up what is ready and never waits, so slow data cannot hold up drawing.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, RecvTimeoutError, Sender},
    },
    thread,
    time::Duration,
};

struct Slot<T> {
    /// Goes up with each new set of values.
    number: AtomicU64,
    values: Mutex<T>,
}

pub struct Feed<T> {
    slot: Arc<Slot<T>>,
    seen: u64,
    /// Dropped with the feed, which ends the thread. Nobody waits for that.
    _open: Sender<()>,
}

impl<T: Clone + PartialEq + Send + 'static> Feed<T> {
    /// Asks `source` again and again, with a pause of `each` between.
    pub fn start(first: T, each: impl Fn() -> Duration + Send + 'static, mut source: impl FnMut() -> T + Send + 'static) -> Self {
        let slot = Arc::new(Slot { number: AtomicU64::new(0), values: Mutex::new(first) });
        let (open, closed) = mpsc::channel::<()>();
        let mine = slot.clone();
        let run = move || {
            loop {
                // The lock is held only to put finished values in place.
                let new = source();
                if let Ok(mut values) = mine.values.lock()
                    && *values != new
                {
                    *values = new;
                    mine.number.fetch_add(1, Ordering::Release);
                }
                if closed.recv_timeout(each()) != Err(RecvTimeoutError::Timeout) {
                    return;
                }
            }
        };
        // Without the thread the window still works, with the values it started with.
        let _ = thread::Builder::new().name("data".into()).stack_size(256 * 1024).spawn(run);
        Self { slot, seen: 0, _open: open }
    }

    /// The newest values, if there are any not seen yet. Never waits.
    pub fn newest(&mut self) -> Option<T> {
        let number = self.slot.number.load(Ordering::Acquire);
        if number == self.seen {
            return None;
        }
        let values = self.slot.values.try_lock().ok()?.clone();
        self.seen = number;
        Some(values)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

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

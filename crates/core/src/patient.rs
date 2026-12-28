//! Looks at files, but never waits long for them. A folder can belong to a program, such as one
//! that keeps files on the internet, and that one decides when Windows gets an answer.

use std::{
    cell::Cell,
    os::windows::io::{AsRawHandle, OwnedHandle},
    sync::{
        Arc, LazyLock, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU8, AtomicUsize, Ordering},
        mpsc::{Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

use windows::Win32::{Foundation::HANDLE, System::IO::CancelSynchronousIo};

/// Long enough for a drive that has to start turning, most of the time.
const LONGEST: Duration = Duration::from_secs(2);
/// Just after Windows started everything is slower, and nobody waits for an answer yet.
const LONGEST_AT_FIRST: Duration = Duration::from_secs(8);
const AT_FIRST: Duration = Duration::from_secs(60);
static BEGAN: LazyLock<Instant> = LazyLock::new(Instant::now);
/// A place that didn't answer isn't asked again for so long.
const LEFT_ALONE: Duration = Duration::from_secs(30);
const MOST_LATE: usize = 64;
/// Late looks that Windows couldn't even end. With so many of them nothing new is started.
const MOST_STUCK: usize = 8;
const SPARE: usize = 2;

type Work = Box<dyn FnOnce() + Send>;

struct Helper {
    work: Sender<Work>,
    thread: OwnedHandle,
}

static HELPERS: Mutex<Vec<Helper>> = Mutex::new(Vec::new());
static LATE: Mutex<Vec<(String, Instant)>> = Mutex::new(Vec::new());
static STUCK: AtomicUsize = AtomicUsize::new(0);
/// How a look ended: which came first.
const DONE: u8 = 1;
const GIVEN_UP: u8 = 2;

thread_local! { static HELPS: Cell<bool> = const { Cell::new(false) }; }

fn locked<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

fn helper() -> Option<Helper> {
    if let Some(helper) = locked(&HELPERS).pop() {
        return Some(helper);
    }
    let (work, all) = channel::<Work>();
    let run = move || {
        HELPS.set(true);
        all.iter().for_each(|one| one());
    };
    let thread = thread::Builder::new().name("files".into()).stack_size(256 * 1024).spawn(run).ok()?;
    Some(Helper { work, thread: thread.into() })
}

/// What `look` finds out about `place`. None if that took too long just now or a moment ago.
pub fn look<T: Send + 'static>(place: &str, look: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    within(if BEGAN.elapsed() < AT_FIRST { LONGEST_AT_FIRST } else { LONGEST }, place, look)
}

fn within<T: Send + 'static>(longest: Duration, place: &str, look: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    // A look that is part of another one, which has its own limit.
    if HELPS.get() {
        return Some(look());
    }
    {
        let mut late = locked(&LATE);
        late.retain(|(_, when)| when.elapsed() < LEFT_ALONE);
        if late.iter().any(|(other, _)| other == place) {
            return None;
        }
    }
    if STUCK.load(Ordering::SeqCst) >= MOST_STUCK {
        return None;
    }
    let helper = helper()?;
    let (give, take) = channel();
    let how = Arc::new(AtomicU8::new(0));
    let theirs = how.clone();
    let work = Box::new(move || {
        let _ = give.send(look());
        if theirs.swap(DONE, Ordering::SeqCst) == GIVEN_UP {
            STUCK.fetch_sub(1, Ordering::SeqCst);
        }
    });
    helper.work.send(work).ok()?;
    let Ok(found) = take.recv_timeout(longest) else {
        STUCK.fetch_add(1, Ordering::SeqCst);
        if how.swap(GIVEN_UP, Ordering::SeqCst) == DONE {
            STUCK.fetch_sub(1, Ordering::SeqCst);
        }
        // SAFETY: the handle is ours. It ends what that thread waits for, if Windows can.
        let _ = unsafe { CancelSynchronousIo(HANDLE(helper.thread.as_raw_handle())) };
        let mut late = locked(&LATE);
        if late.len() < MOST_LATE {
            late.push((place.into(), Instant::now()));
        }
        // The helper ends when its look does.
        return None;
    };
    let mut spare = locked(&HELPERS);
    if spare.len() < SPARE {
        spare.push(helper);
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_that_never_answers_holds_nobody_up() {
        let short = Duration::from_millis(200);
        let (end, never) = channel::<()>();
        let begin = Instant::now();
        assert_eq!(within(short, "slow", move || never.recv().is_ok()), None);
        assert!(begin.elapsed() < Duration::from_secs(1));
        let begin = Instant::now();
        assert_eq!(within(short, "slow", || true), None, "it isn't asked again at once");
        assert!(begin.elapsed() < short / 2);
        assert_eq!(within(short, "other", move || within(short, "inside", || 7)), Some(Some(7)), "others go on");
        assert_eq!(STUCK.load(Ordering::SeqCst), 1);
        drop(end);
        while STUCK.load(Ordering::SeqCst) > 0 && begin.elapsed() < Duration::from_secs(2) {
            thread::yield_now();
        }
        assert_eq!(STUCK.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_look_costs_next_to_nothing() {
        let begin = Instant::now();
        assert!((0..2_000).all(|n| look("quick", move || n) == Some(n)));
        println!("{:?} for each look", begin.elapsed() / 2_000);
        assert!(begin.elapsed() < Duration::from_secs(2));
        assert!(locked(&HELPERS).len() <= SPARE);
    }
}

//! One change to Windows' filters: all of it or nothing. It cancels itself unless it was
//! finished, and a second one can't start before the first has ended.

use std::sync::{Mutex, MutexGuard, TryLockError};

use windows::Win32::{Foundation::HANDLE, NetworkManagement::WindowsFilteringPlatform::*};

/// What Windows says itself about a second change on the same connection.
pub const ALREADY_CHANGING: u32 = 0x8032_000E;

/// The three calls, so that tests can play Windows.
pub trait Calls {
    fn begin(&self) -> u32;
    fn commit(&self) -> u32;
    fn abort(&self) -> u32;
}

/// An open connection to Windows' engine.
impl Calls for HANDLE {
    fn begin(&self) -> u32 {
        unsafe { FwpmTransactionBegin0(*self, 0) }
    }

    fn commit(&self) -> u32 {
        unsafe { FwpmTransactionCommit0(*self) }
    }

    fn abort(&self) -> u32 {
        unsafe { FwpmTransactionAbort0(*self) }
    }
}

/// A connection that takes one change at a time.
pub struct OneAtATime<C: Calls>(Mutex<C>);

pub struct Change<'a, C: Calls> {
    on: MutexGuard<'a, C>,
    open: bool,
}

impl<C: Calls> OneAtATime<C> {
    pub fn new(connection: C) -> Self {
        Self(Mutex::new(connection))
    }

    /// An error has Windows' number. It never waits here: a change inside another one would
    /// wait for itself.
    pub fn begin(&self) -> Result<Change<'_, C>, u32> {
        let on = match self.0.try_lock() {
            Ok(on) => on,
            // Whoever had it gave up in the middle, and that cancelled the change.
            Err(TryLockError::Poisoned(broken)) => broken.into_inner(),
            Err(TryLockError::WouldBlock) => return Err(ALREADY_CHANGING),
        };
        match on.begin() {
            0 => Ok(Change { on, open: true }),
            code => Err(code),
        }
    }
}

impl<C: Calls> Change<'_, C> {
    pub fn finish(mut self) -> Result<(), u32> {
        match self.on.commit() {
            0 => {
                self.open = false;
                Ok(())
            }
            code => Err(code),
        }
    }
}

impl<C: Calls> Drop for Change<'_, C> {
    fn drop(&mut self) {
        if self.open {
            self.on.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::{Cell, RefCell}, panic::{AssertUnwindSafe, catch_unwind}, thread};

    use super::*;

    /// Plays Windows, and writes down what it was asked.
    #[derive(Default)]
    struct Played {
        asked: RefCell<Vec<&'static str>>,
        no_begin: Cell<u32>,
        no_commit: Cell<u32>,
    }

    impl Calls for Played {
        fn begin(&self) -> u32 {
            self.asked.borrow_mut().push("begin");
            self.no_begin.take()
        }

        fn commit(&self) -> u32 {
            self.asked.borrow_mut().push("commit");
            self.no_commit.take()
        }

        fn abort(&self) -> u32 {
            self.asked.borrow_mut().push("abort");
            0
        }
    }

    fn asked(one: OneAtATime<Played>) -> Vec<&'static str> {
        one.0.into_inner().unwrap_or_else(|broken| broken.into_inner()).asked.into_inner()
    }

    #[test]
    fn finished_or_cancelled_and_never_both() {
        let one = OneAtATime::new(Played::default());
        one.begin().unwrap().finish().unwrap();
        drop(one.begin().unwrap());
        assert_eq!(asked(one), ["begin", "commit", "begin", "abort"]);
    }

    #[test]
    fn a_change_that_windows_refuses_is_cancelled() {
        let one = OneAtATime::new(Played { no_commit: Cell::new(0x8032_0010), ..Played::default() });
        assert_eq!(one.begin().unwrap().finish(), Err(0x8032_0010));
        assert_eq!(asked(one), ["begin", "commit", "abort"]);
        // One that never began has nothing to cancel.
        let one = OneAtATime::new(Played { no_begin: Cell::new(0x8032_0010), ..Played::default() });
        assert_eq!(one.begin().err(), Some(0x8032_0010));
        assert!(one.begin().is_ok());
        assert_eq!(asked(one), ["begin", "begin", "abort"]);
    }

    #[test]
    fn two_can_not_overlap() {
        let one = OneAtATime::new(Played::default());
        let first = one.begin().unwrap();
        assert_eq!(one.begin().err(), Some(ALREADY_CHANGING), "one inside the other");
        thread::scope(|all| assert_eq!(all.spawn(|| one.begin().err()).join().unwrap(), Some(ALREADY_CHANGING), "from another thread"));
        first.finish().unwrap();
        assert!(one.begin().is_ok());
        assert_eq!(asked(one), ["begin", "commit", "begin", "abort"]);
    }

    #[test]
    fn a_crash_in_the_middle_cancels_it_and_the_next_one_works() {
        let one = OneAtATime::new(Played::default());
        let crash = catch_unwind(AssertUnwindSafe(|| {
            let _change = one.begin().unwrap();
            panic!("on purpose");
        }));
        assert!(crash.is_err());
        one.begin().unwrap().finish().unwrap();
        assert_eq!(asked(one), ["begin", "abort", "begin", "commit"]);
    }
}

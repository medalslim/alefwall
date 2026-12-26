//! Adds up what Windows' events say, for one message each second.

use std::sync::{LazyLock, Mutex, PoisonError};

use alefwall_core::counting::{Counter, read_record};
use alefwall_counter::{leftover::NAME, session};
use windows::Win32::System::Diagnostics::Etw::EVENT_RECORD;

static COUNTER: LazyLock<Mutex<Counter>> = LazyLock::new(Mutex::default);

unsafe extern "system" fn event(record: *mut EVENT_RECORD) {
    // SAFETY: Windows hands over a valid event for as long as this runs.
    if let Some(piece) = unsafe { record.as_ref().and_then(|record| read_record(record)) } {
        COUNTER.lock().unwrap_or_else(PoisonError::into_inner).add(&piece);
    }
}

pub struct Events(session::Events);

impl Events {
    pub fn start() -> Result<Self, i32> {
        session::Events::start(NAME, event).map(Self)
    }

    pub fn running(&self) -> bool {
        self.0.running()
    }

    pub fn message(&mut self, number: u32) -> Vec<u8> {
        let amounts = COUNTER.lock().unwrap_or_else(PoisonError::into_inner).take();
        crate::message(number, &amounts, self.0.missed())
    }
}

/// The window's program file.
pub fn window_file() -> String {
    alefwall_core::PROGRAM_FILE.into()
}

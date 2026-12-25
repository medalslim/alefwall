//! For tests: made-up numbers, some of them wrong on purpose. No code here can ask Windows
//! for events.

use std::{
    collections::HashMap,
    env,
    time::{Duration, Instant},
};

use alefwall_core::counting::{Amount, Counter, read};
use alefwall_counter::{ended, wire};

pub struct Events(String, Instant);

impl Events {
    pub fn start() -> Result<Self, i32> {
        match env::var("ALEFWALL_COUNTER_TEST").unwrap_or_default() {
            how if how == "denied" => Err(ended::NOT_ALLOWED),
            how => Ok(Self(how, Instant::now())),
        }
    }

    /// "lost": as if somebody else ended the session after a while.
    pub fn running(&self) -> bool {
        self.0 != "lost" || self.1.elapsed() < Duration::from_millis(1_500)
    }

    pub fn message(&mut self, number: u32) -> Vec<u8> {
        // An event as Windows lays it out: program, bytes, two addresses, two ports.
        let event = |pid: u32, bytes: u32| [&pid.to_le_bytes()[..], &bytes.to_le_bytes(), &[203, 0, 113, 9, 192, 0, 2, 1, 1, 0xbb, 0xc0, 0]].concat();
        let mut counter = Counter::default();
        for (id, pid, bytes) in [(11, 101, 1_000), (10, 101, 200), (43, 102, 3_000), (11, 101, 500)] {
            counter.add(&read(id, &event(pid, bytes)).unwrap());
        }
        let amounts = counter.take();
        match self.0.as_str() {
            "crash" if number == 1 => std::process::abort(),
            "drops" => crate::message(number, &amounts, if number == 1 { 40 } else { 0 }),
            "short" if number == 1 => crate::message(number, &amounts, 0)[..30].to_vec(),
            "order" if number == 1 => crate::message(7, &amounts, 0),
            "long" if number == 1 => vec![b'A'; wire::LONGEST + 1],
            "full" => crate::message(number, &(0..4_000).map(|pid| (pid, Amount { down: 9, up: 9 })).collect::<HashMap<_, _>>(), 0),
            _ => crate::message(number, &amounts, 0),
        }
    }
}

/// Whichever program runs the test.
pub fn window_file() -> String {
    env::var("ALEFWALL_COUNTER_WINDOW").unwrap_or(alefwall_core::PROGRAM_FILE.into())
}

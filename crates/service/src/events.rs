//! What Windows' own network events tell: how many bytes each program moves, and which
//! connections it opens or lets in.

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{LazyLock, Mutex, PoisonError},
};

use alefwall_core::counting::{Amount, Counter, parts, read, read_opened};
use alefwall_counter::{leftover::WATCHER, session};
use alefwall_watch::net::{self, Link};
use windows::Win32::System::Diagnostics::Etw::EVENT_RECORD;

/// More connections than this between two looks are not kept one by one.
const MOST_OPENED: usize = 20_000;

#[derive(Default)]
struct Heard {
    counter: Counter,
    opened: Vec<(u32, IpAddr)>,
    too_many: u32,
}

static HEARD: LazyLock<Mutex<Heard>> = LazyLock::new(Mutex::default);

unsafe extern "system" fn event(record: *mut EVENT_RECORD) {
    // SAFETY: Windows hands over a valid event for as long as this runs.
    let Some((id, data)) = (unsafe { record.as_ref().and_then(|record| parts(record)) }) else { return };
    if let Some(piece) = read(id, data) {
        HEARD.lock().unwrap_or_else(PoisonError::into_inner).counter.add(&piece);
    } else if let Some(opened) = read_opened(id, data) {
        let mut heard = HEARD.lock().unwrap_or_else(PoisonError::into_inner);
        if heard.opened.len() < MOST_OPENED {
            heard.opened.push((opened.pid, opened.remote));
        } else {
            heard.too_many += 1;
        }
    }
}

/// Windows' list of open connections.
pub fn links() -> Vec<Link> {
    net::links().unwrap_or_default()
}

pub struct Events(session::Events);

/// Amounts by program, new connections, and whether some events were dropped.
pub type Taken = (HashMap<u32, Amount>, Vec<(u32, IpAddr)>, bool);

impl Events {
    pub fn start() -> Option<Self> {
        *HEARD.lock().unwrap_or_else(PoisonError::into_inner) = Heard::default();
        session::Events::start(WATCHER, event).ok().map(Self)
    }

    pub fn running(&self) -> bool {
        self.0.running()
    }

    pub fn take(&mut self) -> Taken {
        let missed = self.0.missed();
        let mut heard = HEARD.lock().unwrap_or_else(PoisonError::into_inner);
        let too_many = std::mem::take(&mut heard.too_many);
        (heard.counter.take(), std::mem::take(&mut heard.opened), missed + too_many > 0)
    }
}

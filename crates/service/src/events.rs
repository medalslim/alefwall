//! Windows' own network events, taken in by `heard`.

use std::{
    collections::{HashMap, HashSet},
    net::IpAddr,
    sync::PoisonError,
};

use alefwall_core::counting::Amount;
use alefwall_counter::{leftover::WATCHER, session};
use alefwall_watch::{
    flows::{self, Ends, Listed},
    net,
};

use crate::heard::{HEARD, Heard, event};

/// Windows' list of connections.
pub fn listed() -> Listed {
    net::listed()
}

/// This PC's own addresses.
pub fn mine() -> HashSet<IpAddr> {
    net::mine()
}

pub struct Events(session::Events);

/// Amounts by program, new connections, what each connection did, whether Windows dropped some
/// events, and whether there were too many connections for the list.
pub type Taken = (HashMap<u32, Amount>, Vec<(u32, IpAddr)>, HashMap<Ends, flows::Heard>, bool, bool);

impl Events {
    pub fn start() -> Option<Self> {
        *HEARD.lock().unwrap_or_else(PoisonError::into_inner) = Heard::default();
        session::Events::start(WATCHER, event).ok().map(Self)
    }

    pub fn running(&self) -> bool {
        self.0.running()
    }

    /// Ends them. What had arrived can still be taken.
    pub fn end(&mut self) {
        self.0.end();
    }

    pub fn take(&mut self, mine: &HashSet<IpAddr>) -> Taken {
        let missed = self.0.missed();
        let (counted, opened, flows, crowded) = HEARD.lock().unwrap_or_else(PoisonError::into_inner).take(mine);
        (counted, opened, flows, missed > 0, crowded)
    }
}

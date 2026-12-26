//! For tests: made-up events about this very program. No code here can ask Windows for real
//! ones.

use std::{collections::HashMap, env, net::IpAddr};

use alefwall_core::counting::Amount;
use alefwall_watch::net::Link;

/// Nothing of what this PC really does belongs in a test.
pub fn links() -> Vec<Link> {
    Vec::new()
}

pub struct Events {
    how: String,
    looks: u32,
}

pub type Taken = (HashMap<u32, Amount>, Vec<(u32, IpAddr)>, bool);

impl Events {
    pub fn start() -> Option<Self> {
        let how = env::var("ALEFWALL_SERVICE_TEST").unwrap_or_default();
        (how != "denied").then_some(Self { how, looks: 0 })
    }

    pub fn running(&self) -> bool {
        self.how != "lost" || self.looks < 2
    }

    pub fn take(&mut self) -> Taken {
        self.looks += 1;
        if self.how == "crash" && self.looks == 3 {
            panic!("on purpose");
        }
        let me = std::process::id();
        // A network of Google, which the list of companies knows.
        let opened = vec![(me, [142, 250, 1, 1].into())];
        (HashMap::from([(me, Amount { down: 3_000, up: 200 })]), opened, self.how == "drops")
    }
}

//! For tests: made-up events about this very program. No code here can ask Windows for real
//! ones.

use std::{
    collections::{HashMap, HashSet},
    env,
    net::IpAddr,
};

use alefwall_core::counting::Amount;
use alefwall_watch::flows::{self, Ends, Listed, State};

/// Nothing of what this PC really does belongs in a test.
pub fn listed() -> Listed {
    let many = env::var("ALEFWALL_SERVICE_LINKS").ok().and_then(|many| many.parse().ok()).unwrap_or(0);
    Listed { links: (0..many).map(|n| (ends(n), State::Open)).collect(), ..Listed::default() }
}

fn ends(n: u16) -> Ends {
    Ends { pid: std::process::id(), udp: false, local: [192, 0, 2, 1].into(), local_port: n, remote: [142, 250, 1, 1].into(), port: 443 }
}

pub fn mine() -> HashSet<IpAddr> {
    HashSet::new()
}

pub struct Events {
    how: String,
    looks: u32,
    ended: bool,
}

pub type Taken = (HashMap<u32, Amount>, Vec<(u32, IpAddr)>, HashMap<Ends, flows::Heard>, bool, bool);

impl Events {
    pub fn start() -> Option<Self> {
        let how = env::var("ALEFWALL_SERVICE_TEST").unwrap_or_default();
        (how != "denied").then_some(Self { how, looks: 0, ended: false })
    }

    #[cfg(test)]
    pub fn made_up(how: &str) -> Self {
        Self { how: how.into(), looks: 0, ended: false }
    }

    pub fn end(&mut self) {
        self.ended = true;
    }

    pub fn running(&self) -> bool {
        !self.ended && (self.how != "lost" || self.looks < 2)
    }

    pub fn take(&mut self, _: &HashSet<IpAddr>) -> Taken {
        self.looks += 1;
        if self.how == "crash" && self.looks == 3 {
            panic!("on purpose");
        }
        let me = std::process::id();
        // A network of Google, which the list of companies knows.
        let opened = vec![(me, [142, 250, 1, 1].into())];
        // A little more arrives while they end.
        let amount = Amount { down: 3_000 + if self.ended { 7 } else { 0 }, up: 200 };
        // A new one each second, and one that stays.
        let flows = [(ends(60_000), self.looks == 1), (ends(50_000 + self.looks as u16 % 9_000), true)];
        let flows = flows.map(|(ends, new)| (ends, flows::Heard { amount, opened: new.then_some(false), closed: ends.local_port < 60_000 }));
        (HashMap::from([(me, amount)]), opened, flows.into(), self.how == "drops", false)
    }
}

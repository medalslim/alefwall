//! What Windows' own network events tell: how many bytes each program moves, and which
//! connections it opens or lets in.

use std::{
    collections::{HashMap, HashSet},
    net::IpAddr,
    sync::{LazyLock, Mutex, PoisonError},
};

use alefwall_core::counting::{Amount, Counter, parts, read, read_closed, read_opened};
use alefwall_counter::{leftover::WATCHER, session};
use alefwall_watch::{
    flows::{self, Ends, Listed},
    net,
};
use windows::Win32::System::Diagnostics::Etw::EVENT_RECORD;

/// More connections than this between two looks are not kept one by one.
const MOST_OPENED: usize = 20_000;

/// The program, whether it is UDP, and both ends as the event has them.
type Pair = (u32, bool, [IpAddr; 2], [u16; 2]);

#[derive(Default)]
struct Heard {
    counter: Counter,
    opened: Vec<(u32, IpAddr)>,
    pairs: HashMap<Pair, flows::Heard>,
    /// More connections came than are kept one by one. Their bytes are counted all the same.
    crowded: bool,
}

impl Heard {
    fn pair(&mut self, pair: Pair, change: impl FnOnce(&mut flows::Heard)) {
        if self.pairs.len() < MOST_OPENED || self.pairs.contains_key(&pair) {
            change(self.pairs.entry(pair).or_default());
        } else {
            self.crowded = true;
        }
    }
}

static HEARD: LazyLock<Mutex<Heard>> = LazyLock::new(Mutex::default);

unsafe extern "system" fn event(record: *mut EVENT_RECORD) {
    // SAFETY: Windows hands over a valid event for as long as this runs.
    let Some((id, data)) = (unsafe { record.as_ref().and_then(|record| parts(record)) }) else { return };
    if let Some(piece) = read(id, data) {
        let mut heard = HEARD.lock().unwrap_or_else(PoisonError::into_inner);
        heard.counter.add(&piece);
        if !piece.stays_here() {
            heard.pair((piece.pid, piece.udp, piece.ends, piece.ports), |pair| pair.amount.add(piece.bytes.into(), piece.down));
        }
    } else if let Some(opened) = read_opened(id, data) {
        let mut heard = HEARD.lock().unwrap_or_else(PoisonError::into_inner);
        if heard.opened.len() < MOST_OPENED {
            heard.opened.push((opened.pid, opened.remote));
        } else {
            heard.crowded = true;
        }
        heard.pair((opened.pid, false, [opened.remote, opened.local], opened.ports), |pair| pair.opened = Some(opened.inward));
    } else if let Some((pid, ends, ports)) = read_closed(id, data) {
        // Two programs on this PC, or a listed end of one, are of no interest.
        if !ends.iter().any(|end| end.is_loopback() || end.is_unspecified()) && ends[0] != ends[1] {
            let mut heard = HEARD.lock().unwrap_or_else(PoisonError::into_inner);
            heard.pair((pid, false, ends, ports), |pair| pair.closed = true);
        }
    }
}

/// Windows' list of connections.
pub fn listed() -> Listed {
    net::listed()
}

/// This PC's own addresses.
pub fn mine() -> HashSet<IpAddr> {
    net::mine()
}

/// Which end is ours. The event names the other end first, but for UDP that comes in it may
/// be the other way round.
fn ends((pid, udp, [first, second], [port, local_port]): Pair, mine: &HashSet<IpAddr>) -> Ends {
    let group = |end: &IpAddr| end.is_multicast() || matches!(end, IpAddr::V4(end) if end.is_broadcast());
    let turned = udp && !mine.contains(&second) && (mine.contains(&first) || group(&first) && !group(&second));
    if turned {
        Ends { pid, udp, local: first, local_port: port, remote: second, port: local_port }
    } else {
        Ends { pid, udp, local: second, local_port, remote: first, port }
    }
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
        let mut heard = HEARD.lock().unwrap_or_else(PoisonError::into_inner);
        let crowded = std::mem::take(&mut heard.crowded);
        let (counted, opened, pairs) = (heard.counter.take(), std::mem::take(&mut heard.opened), std::mem::take(&mut heard.pairs));
        drop(heard);
        let mut flows: HashMap<Ends, flows::Heard> = HashMap::with_capacity(pairs.len());
        for (pair, one) in pairs {
            // Both ways of telling one pair come together here.
            let flow = flows.entry(ends(pair, mine)).or_default();
            flow.amount.down = flow.amount.down.saturating_add(one.amount.down);
            flow.amount.up = flow.amount.up.saturating_add(one.amount.up);
            flow.opened = flow.opened.or(one.opened);
            flow.closed |= one.closed;
        }
        (counted, opened, flows, missed > 0, crowded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn too_many_connections_are_not_missed_bytes() {
        let mut heard = Heard::default();
        let pair = |port: u16, pid: u32| (pid, true, [[192, 0, 2, 1].into(), [192, 0, 2, 2].into()], [port, 1]);
        (0..MOST_OPENED).for_each(|n| heard.pair(pair(n as u16, 1), |_| {}));
        assert!(!heard.crowded);
        heard.pair(pair(1, 1), |_| {});
        assert!(!heard.crowded, "a known one still fits");
        heard.pair(pair(1, 2), |_| {});
        assert!(heard.crowded && heard.pairs.len() == MOST_OPENED);
    }

    #[test]
    fn our_end_is_found_whichever_way_it_is_told() {
        let [here, there, all]: [IpAddr; 3] = ["192.0.2.1", "203.0.113.9", "239.255.255.250"].map(|end| end.parse().unwrap());
        let mine = HashSet::from([here]);
        let right = Ends { pid: 7, udp: true, local: here, local_port: 5000, remote: there, port: 443 };
        assert_eq!(ends((7, true, [there, here], [443, 5000]), &mine), right);
        assert_eq!(ends((7, true, [here, there], [5000, 443]), &mine), right);
        assert_eq!(ends((7, true, [all, there], [1900, 443]), &mine), Ends { local: all, local_port: 1900, ..right }, "sent to everyone");
        assert_eq!(ends((7, true, [all, here], [1900, 5000]), &mine), Ends { remote: all, port: 1900, ..right });
        assert_eq!(ends((7, false, [there, here], [443, 5000]), &HashSet::new()), Ends { udp: false, ..right });
    }
}

//! What Windows' events bring, added up as they come: how many bytes each program and each
//! connection moves, and which ones are opened and closed. Nothing here asks Windows.

use std::{
    collections::{HashMap, HashSet},
    net::IpAddr,
    sync::{LazyLock, Mutex, PoisonError},
};

use alefwall_core::counting::{Amount, Counter, Piece, parts, read, read_closed, read_opened, read_repeated};
use alefwall_watch::flows::{self, Ends};
use windows::Win32::System::Diagnostics::Etw::EVENT_RECORD;

/// More connections than this between two looks are not kept one by one.
const MOST_OPENED: usize = 20_000;

/// The program, whether it is UDP, and both ends as the event has them.
type Pair = (u32, bool, [IpAddr; 2], [u16; 2]);
/// How much, and in how many pieces down and up.
type Moved = (Amount, [u32; 2]);

/// The busiest connections have a place of their own, because a fast download brings many
/// thousand events a second for the same one or two.
const BUSY: usize = 64;

pub struct Heard {
    /// Amounts of connections that found no room below.
    counter: Counter,
    opened: Vec<(u32, IpAddr)>,
    pairs: HashMap<Pair, flows::Heard>,
    busy: [Option<(Pair, Moved)>; BUSY],
    /// Bytes that Windows sent once more, by program.
    repeated: HashMap<u32, u64>,
    /// More connections came than are kept one by one. Their bytes are counted all the same.
    crowded: bool,
}

impl Default for Heard {
    fn default() -> Self {
        Self { counter: Counter::default(), opened: Vec::new(), pairs: HashMap::new(), busy: [None; BUSY], repeated: HashMap::new(), crowded: false }
    }
}

impl Heard {
    fn moved(&mut self, piece: &Piece) {
        let pair = (piece.pid, piece.udp, piece.ends, piece.ports);
        let mixed = (piece.pid ^ u32::from(piece.ports[0]) << 16 ^ u32::from(piece.ports[1])).wrapping_mul(0x9e37_79b1);
        let place = (mixed >> 16) as usize % BUSY;
        match &mut self.busy[place] {
            Some((busy, (amount, pieces))) if *busy == pair => {
                amount.add(piece.bytes.into(), piece.down);
                pieces[usize::from(!piece.down)] += 1;
            }
            other => {
                let mut amount = Amount::default();
                amount.add(piece.bytes.into(), piece.down);
                if let Some(before) = other.replace((pair, (amount, [u32::from(piece.down), u32::from(!piece.down)]))) {
                    self.put_away(before);
                }
            }
        }
    }

    fn put_away(&mut self, (pair, (amount, pieces)): (Pair, Moved)) {
        if self.pairs.len() < MOST_OPENED || self.pairs.contains_key(&pair) {
            let one = self.pairs.entry(pair).or_default();
            one.amount.join(amount);
            one.join_pieces(pieces);
        } else {
            self.counter.join(pair.0, amount);
            self.crowded = true;
        }
    }

    /// Amounts by program, new connections, what each connection did, and whether there were
    /// too many of them, all since the last time.
    pub fn take(&mut self, mine: &HashSet<IpAddr>) -> (HashMap<u32, Amount>, Vec<(u32, IpAddr)>, HashMap<Ends, flows::Heard>, bool) {
        for place in 0..BUSY {
            if let Some(one) = self.busy[place].take() {
                self.put_away(one);
            }
        }
        let mut counted = self.counter.take();
        let mut flows: HashMap<Ends, flows::Heard> = HashMap::with_capacity(self.pairs.len());
        for (pair, one) in std::mem::take(&mut self.pairs) {
            if one.amount != Amount::default() {
                counted.entry(pair.0).or_default().join(one.amount);
            }
            // Both ways of telling one pair come together here.
            let flow = flows.entry(ends(pair, mine)).or_default();
            flow.amount.join(one.amount);
            flow.join_pieces(one.pieces);
            flow.opened = flow.opened.or(one.opened);
            flow.closed |= one.closed;
        }
        (counted, std::mem::take(&mut self.opened), flows, std::mem::take(&mut self.crowded))
    }

    /// What was sent once more since the last time. It is in no other amount.
    pub fn take_repeated(&mut self) -> HashMap<u32, u64> {
        std::mem::take(&mut self.repeated)
    }

    fn pair(&mut self, pair: Pair, change: impl FnOnce(&mut flows::Heard)) {
        if self.pairs.len() < MOST_OPENED || self.pairs.contains_key(&pair) {
            change(self.pairs.entry(pair).or_default());
        } else {
            self.crowded = true;
        }
    }
}

pub static HEARD: LazyLock<Mutex<Heard>> = LazyLock::new(Mutex::default);

/// Windows calls this for each event.
///
/// # Safety
/// The record must be valid for as long as this runs.
pub unsafe extern "system" fn event(record: *mut EVENT_RECORD) {
    // SAFETY: Windows hands over a valid event for as long as this runs.
    let Some((id, data)) = (unsafe { record.as_ref().and_then(|record| parts(record)) }) else { return };
    if let Some(piece) = read(id, data) {
        if !piece.stays_here() {
            HEARD.lock().unwrap_or_else(PoisonError::into_inner).moved(&piece);
        }
    } else if let Some((pid, bytes)) = read_repeated(id, data) {
        let mut heard = HEARD.lock().unwrap_or_else(PoisonError::into_inner);
        *heard.repeated.entry(pid).or_default() += u64::from(bytes);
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

#[cfg(test)]
mod tests {
    use super::*;
    use alefwall_core::counting::PROVIDER;

    /// One event of a connection to this port, as Windows hands it over.
    fn heard(id: u16, pid: u32, bytes: u32, port: u16) {
        let mut data = [pid.to_le_bytes(), bytes.to_le_bytes(), [203, 0, 113, 9], [192, 0, 2, 1]].concat();
        data.extend([443u16.to_be_bytes(), port.to_be_bytes()].concat());
        let mut record = EVENT_RECORD { UserDataLength: data.len() as u16, UserData: data.as_mut_ptr().cast(), ..Default::default() };
        (record.EventHeader.ProviderId, record.EventHeader.EventDescriptor.Id) = (PROVIDER, id);
        // SAFETY: the record and its data live until the end of this.
        unsafe { event(&mut record) };
    }

    /// Everything is there whatever the order, also for connections that share a place.
    #[test]
    fn a_fast_line_is_counted_to_the_byte() {
        const LINES: u32 = 3_000;
        let begin = std::time::Instant::now();
        let mut sum = Amount::default();
        for n in 0..600_000u32 {
            // Most of it is two downloads, and the rest comes from everywhere.
            let port = match n % 10 { 0..5 => 1, 5..9 => 1 + BUSY as u32, _ => n / 10 % LINES };
            let down = n % 7 != 0;
            sum.add(u64::from(1_000 + n % 400), down);
            heard(if down { 11 } else { 10 }, 4 * (1 + port % 5), 1_000 + n % 400, port as u16);
        }
        // Sent once more: no traffic of the app.
        (0..3).for_each(|_| heard(14, 4, 1_300, 1));
        let each = begin.elapsed().as_nanos() / 600_000;
        assert_eq!(HEARD.lock().unwrap().take_repeated(), HashMap::from([(4, 3_900)]));
        assert!(HEARD.lock().unwrap().take_repeated().is_empty());
        let (counted, _, flows, crowded) = HEARD.lock().unwrap().take(&HashSet::new());
        let all = |amounts: &mut dyn Iterator<Item = Amount>| amounts.fold(Amount::default(), |mut all, one| { all.join(one); all });
        assert_eq!(all(&mut counted.values().copied()), sum);
        assert_eq!(all(&mut flows.values().map(|flow| flow.amount)), sum);
        assert_eq!(flows.values().map(|flow| flow.pieces[0] + flow.pieces[1]).sum::<u32>(), 600_000);
        assert_eq!((counted.len(), flows.len(), crowded), (5, LINES as usize, false));
        assert!(HEARD.lock().unwrap().take(&HashSet::new()).0.is_empty(), "and nothing is counted twice");
        println!("{each} ns for each event");
    }

    #[test]
    fn without_room_the_bytes_still_count() {
        let mut heard = Heard::default();
        for n in 0..MOST_OPENED as u32 + 500 {
            heard.moved(&Piece { pid: 8, bytes: 10, down: true, udp: true, ends: [[203, 0, 113, 9].into(), std::net::Ipv4Addr::from(0xc000_0200 + n).into()], ports: [443, n as u16] });
        }
        let (counted, _, flows, crowded) = heard.take(&HashSet::new());
        assert_eq!((counted[&8].down, flows.len(), crowded), (10 * (MOST_OPENED as u64 + 500), MOST_OPENED, true));
    }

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

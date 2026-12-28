//! Every connection as a row of its own: who, with whom, how much, since when. Only in
//! memory, with a fixed limit, and gone when the program ends. Nothing here is written down.

use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    net::IpAddr,
    path::{Path, PathBuf},
    sync::Arc,
};

use alefwall_core::counting::Amount;

/// Rows at once. When it's full, those that ended first go first.
pub const MOST: usize = 10_000;
/// Seconds that a row stays after its connection ended.
pub const STAYS: u64 = 60;
/// UDP has no end. After this many seconds without data it counts as ended.
const QUIET: u64 = 30;

/// Two ends, and the program at ours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Ends {
    pub pid: u32,
    pub udp: bool,
    pub local: IpAddr,
    pub local_port: u16,
    pub remote: IpAddr,
    pub port: u16,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum State {
    Connecting,
    #[default]
    Open,
    Closing,
    Ended,
}

impl State {
    pub const ALL: [Self; 4] = [Self::Connecting, Self::Open, Self::Closing, Self::Ended];
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flow {
    pub id: u32,
    pub ends: Ends,
    /// The other side began it. None if nobody saw who did.
    pub inward: Option<bool>,
    /// Seconds on the clock of whoever keeps the table. It may be older if `seen_begin` is not set.
    pub began: u64,
    pub seen_begin: bool,
    pub state: State,
    pub amount: Amount,
    pub path: Option<Arc<Path>>,
    /// In whose session the program runs, if that is known.
    pub session: Option<u32>,
    /// Goes up with each change in the table.
    pub changed: u64,
    ended: u64,
    last: u64,
}

/// What Windows' events told about one connection since the last time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    pub amount: Amount,
    /// How many pieces that came in and went out.
    pub pieces: [u32; 2],
    /// Set when it was opened, with whether the other side did it.
    pub opened: Option<bool>,
    pub closed: bool,
}

impl Heard {
    pub fn join_pieces(&mut self, more: [u32; 2]) {
        self.pieces = [0, 1].map(|way| self.pieces[way].saturating_add(more[way]));
    }
}

/// Whether something that Windows was asked for could be read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Unread {
    #[default]
    Nothing,
    Some,
    All,
}

impl Unread {
    pub const ALL: [Self; 3] = [Self::Nothing, Self::Some, Self::All];

    pub fn of(failed: &[bool]) -> Self {
        match failed.iter().filter(|failed| **failed).count() {
            0 => Self::Nothing,
            all if all == failed.len() => Self::All,
            _ => Self::Some,
        }
    }
}

/// One look at Windows' own list.
#[derive(Clone, Debug, Default)]
pub struct Listed {
    pub links: Vec<(Ends, State)>,
    /// Programs that wait for others at a port.
    pub waiting: HashSet<(u32, u16)>,
    /// The list of old-style addresses couldn't be read, or the one of new-style ones.
    pub failed: [bool; 2],
}

impl Listed {
    /// Whether this may be open although it isn't in the list. The list of new-style addresses
    /// has old-style ones as well.
    fn may_hide(&self, ends: &Ends) -> bool {
        self.failed[1] || self.failed[0] && ends.local.is_ipv4()
    }
}

#[derive(Default)]
pub struct Flows {
    rows: BTreeMap<u32, Flow>,
    /// The newest row of each pair of ends.
    newest: HashMap<Ends, u32>,
    next: u32,
    turn: u64,
    /// Connections for which there is no room, since the last look at the whole list.
    refused: HashSet<Ends>,
    /// Rows that may go for new ones, the oldest first. Looked for once in each turn at most.
    spare: Option<VecDeque<u32>>,
    #[cfg(test)]
    looked_for_room: u32,
    /// The first look has been taken, so what comes after it is new.
    looked: bool,
}

impl Flows {
    /// Takes in what was heard and, every now and then, the whole list.
    pub fn write(&mut self, time: u64, heard: &HashMap<Ends, Heard>, listed: Option<&Listed>) {
        self.turn += 1;
        self.spare = None;
        if listed.is_some() {
            self.refused.clear();
        }
        for (ends, news) in heard {
            let known = self.newest.get(ends).copied();
            let live = known.is_some_and(|id| self.rows[&id].state != State::Ended);
            // The last bytes may be told after the end. They belong to the row that is there.
            let id = match known {
                Some(id) if live || news.opened.is_none() && !ends.udp => id,
                _ => match self.add(*ends, time) {
                    Some(id) => id,
                    None => continue,
                },
            };
            let row = self.rows.get_mut(&id).expect("just found");
            if let Some(inward) = news.opened {
                row.inward = Some(inward);
                row.seen_begin = true;
                if row.state == State::Connecting { row.state = State::Open; }
            }
            row.amount.down = row.amount.down.saturating_add(news.amount.down);
            row.amount.up = row.amount.up.saturating_add(news.amount.up);
            (row.last, row.changed) = (time, self.turn);
            if ends.udp && !live {
                // Nobody opens these: the first packet is the beginning.
                row.seen_begin = self.looked;
            }
            if news.closed && row.state != State::Ended {
                (row.state, row.ended) = (State::Ended, time);
                self.spare.iter_mut().for_each(|spare| spare.push_back(id));
            }
        }
        for (ends, _) in heard.iter().filter(|(_, news)| news.closed) {
            self.refused.remove(ends);
        }
        if let Some(listed) = listed {
            self.compare(time, listed, heard);
        }
        let mut gone = Vec::new();
        for row in self.rows.values_mut() {
            if row.ends.udp && row.state != State::Ended && time.saturating_sub(row.last) >= QUIET {
                (row.state, row.ended, row.changed) = (State::Ended, time, self.turn);
            }
            if row.state == State::Ended && time.saturating_sub(row.ended) > STAYS {
                gone.push(row.id);
            }
        }
        gone.into_iter().for_each(|id| self.remove(id));
        // After half a list, much of the next one would seem new.
        self.looked |= listed.is_none_or(|listed| listed.failed == [false; 2]);
    }

    fn compare(&mut self, time: u64, listed: &Listed, heard: &HashMap<Ends, Heard>) {
        let mut there = HashSet::with_capacity(listed.links.len());
        for (ends, state) in &listed.links {
            there.insert(*ends);
            let live = self.newest.get(ends).copied().filter(|id| self.rows[id].state != State::Ended);
            // Closed since the list was made up. It is gone the next time.
            if live.is_none() && heard.get(ends).is_some_and(|news| news.closed) {
                continue;
            }
            let Some(id) = live.or_else(|| self.add(*ends, time)) else { continue };
            let row = self.rows.get_mut(&id).expect("just found");
            if live.is_none() {
                row.seen_begin = self.looked;
            }
            if row.inward.is_none() {
                let waits = listed.waiting.contains(&(ends.pid, ends.local_port));
                if waits || listed.failed == [false; 2] {
                    (row.inward, row.changed) = (Some(waits), self.turn);
                }
            }
            if row.state != *state {
                (row.state, row.changed) = (*state, self.turn);
            }
        }
        for row in self.rows.values_mut() {
            if !row.ends.udp && row.state != State::Ended && !there.contains(&row.ends) && !heard.contains_key(&row.ends) && !listed.may_hide(&row.ends) {
                (row.state, row.ended, row.changed) = (State::Ended, time, self.turn);
            }
        }
    }

    fn add(&mut self, ends: Ends, time: u64) -> Option<u32> {
        if self.rows.len() >= MOST && !self.make_room() {
            // Far more than can be told apart in one look anyway.
            if self.refused.len() < 10 * MOST {
                self.refused.insert(ends);
            }
            return None;
        }
        self.refused.remove(&ends);
        self.next = self.next.wrapping_add(1);
        let id = self.next;
        let row = Flow { id, ends, inward: None, began: time, seen_begin: false, state: State::Open, amount: Amount::default(), path: None, session: None, changed: self.turn, ended: 0, last: time };
        self.rows.insert(id, row);
        self.newest.insert(ends, id);
        Some(id)
    }

    /// Gives up the row that ended first, if there is one.
    fn make_room(&mut self) -> bool {
        let rows = &self.rows;
        #[cfg(test)]
        if self.spare.is_none() {
            self.looked_for_room += 1;
        }
        let spare = self.spare.get_or_insert_with(|| {
            let mut ended: Vec<_> = rows.values().filter(|row| row.state == State::Ended).map(|row| (row.ended, row.id)).collect();
            ended.sort_unstable();
            ended.into_iter().map(|(_, id)| id).collect()
        });
        let Some(id) = spare.pop_front() else { return false };
        self.remove(id);
        true
    }

    /// How many connections have no row because the table is full.
    pub fn lost(&self) -> u64 {
        self.refused.len() as u64
    }

    fn remove(&mut self, id: u32) {
        if let Some(row) = self.rows.remove(&id)
            && self.newest.get(&row.ends) == Some(&id)
        {
            self.newest.remove(&row.ends);
        }
    }

    /// Says which program and whose session, for rows that don't know it yet. Windows uses
    /// process numbers again, so a row that knows keeps what it has.
    pub fn name(&mut self, paths: &HashMap<u32, PathBuf>, sessions: &HashMap<u32, u32>) {
        let mut shared: HashMap<u32, Arc<Path>> = HashMap::new();
        for row in self.rows.values_mut().filter(|row| row.state != State::Ended || row.last + 2 >= row.ended) {
            let pid = row.ends.pid;
            if row.path.is_none() && let Some(path) = paths.get(&pid) {
                row.path = Some(shared.entry(pid).or_insert_with(|| path.as_path().into()).clone());
                row.changed = self.turn;
            }
            if row.session.is_none() {
                row.session = sessions.get(&pid).copied();
            }
        }
    }

    /// Programs whose rows still lack a name.
    pub fn nameless(&self) -> impl Iterator<Item = u32> {
        self.rows.values().filter(|row| row.path.is_none() && row.state != State::Ended).map(|row| row.ends.pid)
    }

    pub fn rows(&self) -> impl Iterator<Item = &Flow> {
        self.rows.values()
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ends(pid: u32, port: u16) -> Ends {
        Ends { pid, udp: false, local: [192, 168, 1, 5].into(), local_port: port, remote: [203, 0, 113, 9].into(), port: 443 }
    }
    fn listed(open: &[Ends]) -> Listed {
        Listed { links: open.iter().map(|ends| (*ends, State::Open)).collect(), ..Listed::default() }
    }
    fn bytes(down: u64) -> Heard {
        Heard { amount: Amount { down, up: 1 }, ..Heard::default() }
    }
    fn nothing() -> HashMap<Ends, Heard> {
        HashMap::new()
    }

    #[test]
    fn a_connection_from_its_beginning_to_its_end() {
        let (mut flows, one) = (Flows::default(), ends(7, 5000));
        flows.write(0, &nothing(), Some(&listed(&[])));
        flows.write(1, &HashMap::from([(one, Heard { opened: Some(false), ..bytes(10) })]), None);
        flows.write(2, &HashMap::from([(one, bytes(5))]), Some(&listed(&[one])));
        let row = flows.rows().next().unwrap().clone();
        assert_eq!((row.amount, row.inward, row.began, row.seen_begin, row.state), (Amount { down: 15, up: 2 }, Some(false), 1, true, State::Open));
        flows.write(3, &HashMap::from([(one, Heard { closed: true, ..bytes(1) })]), None);
        // Told late, and nothing new.
        flows.write(4, &HashMap::from([(one, bytes(2))]), Some(&listed(&[])));
        assert_eq!(flows.len(), 1);
        assert_eq!(flows.rows().next().map(|row| (row.state, row.amount.down)), Some((State::Ended, 18)));
        // The same ends again are another connection.
        flows.write(5, &HashMap::from([(one, Heard { opened: Some(true), ..bytes(9) })]), None);
        assert_eq!(flows.rows().map(|row| (row.state, row.amount.down)).collect::<Vec<_>>(), [(State::Ended, 18), (State::Open, 9)]);
        flows.write(3 + STAYS + 1, &nothing(), Some(&listed(&[one])));
        assert_eq!(flows.rows().map(|row| row.amount.down).collect::<Vec<_>>(), [9]);
    }

    #[test]
    fn opened_and_closed_between_two_looks_still_gets_a_row() {
        let mut flows = Flows::default();
        flows.write(0, &nothing(), Some(&listed(&[])));
        flows.write(1, &HashMap::from([(ends(7, 1), Heard { opened: Some(false), closed: true, ..bytes(3) })]), Some(&listed(&[])));
        assert_eq!(flows.rows().next().map(|row| (row.state, row.amount.down)), Some((State::Ended, 3)));
    }

    #[test]
    fn every_row_of_windows_list_is_there_without_any_events() {
        let mut flows = Flows::default();
        let first: Vec<_> = (0..4000).map(|n| ends(7 + u32::from(n % 9), n)).collect();
        flows.write(0, &nothing(), Some(&listed(&first)));
        assert!(flows.rows().all(|row| !row.seen_begin));
        let second: Vec<_> = (2000..7000).map(|n| ends(7 + u32::from(n % 9), n)).collect();
        flows.write(1, &nothing(), Some(&listed(&second)));
        let open: HashSet<_> = flows.rows().filter(|row| row.state == State::Open).map(|row| row.ends).collect();
        assert_eq!(open, second.iter().copied().collect());
        assert_eq!(flows.rows().filter(|row| row.state == State::Ended).count(), 2000);
        assert_eq!(flows.lost(), 0);
    }

    #[test]
    fn the_table_never_grows_past_its_limit_and_says_what_it_lost() {
        let mut flows = Flows::default();
        let many = |from: u32, count: u32| -> HashMap<Ends, Heard> { (from..from + count).map(|n| (Ends { udp: true, ..ends(n, 1) }, bytes(1))).collect() };
        flows.write(0, &many(0, 6000), None);
        flows.write(QUIET, &many(10_000, 6000), None);
        assert_eq!((flows.len(), flows.lost()), (MOST, 2000), "all still open");
        flows.write(2 * QUIET, &nothing(), None);
        flows.write(2 * QUIET + 1, &many(20_000, 3000), None);
        assert!(flows.len() <= MOST);
        assert_eq!(flows.rows().filter(|row| row.state == State::Open).count(), 3000);
        assert_eq!(flows.lost(), 2000);
    }

    #[test]
    fn the_same_ones_are_left_out_once_and_room_is_looked_for_once() {
        let (mut flows, most) = (Flows::default(), MOST as u32);
        let all: Vec<_> = (0..most + 2000).map(|n| ends(n, 1)).collect();
        for time in 0..3 {
            let start = std::time::Instant::now();
            flows.write(time, &nothing(), Some(&listed(&all)));
            println!("{:.1} ms", start.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(flows.looked_for_room, time as u32 + 1);
            assert_eq!((flows.len(), flows.lost()), (MOST, 2000), "at {time}");
        }
        // One ends, and its place goes to one that had none.
        flows.write(3, &HashMap::from([(all[0], Heard { closed: true, ..bytes(1) })]), None);
        flows.write(4, &nothing(), Some(&listed(&all[1..])));
        assert_eq!((flows.len(), flows.lost()), (MOST, 1999));
        flows.write(5, &nothing(), Some(&listed(&all[1..9000])));
        assert_eq!(flows.lost(), 0, "there is room for all again");
    }

    #[test]
    fn what_could_not_be_read_has_not_ended() {
        let new = |port| Ends { local: "2001:db8::5".parse().unwrap(), remote: "2001:db8::9".parse().unwrap(), ..ends(7, port) };
        let (old, new) = (ends(7, 1), new(2));
        let mut flows = Flows::default();
        let open = |flows: &Flows| flows.rows().filter(|row| row.state == State::Open).map(|row| row.ends).collect::<Vec<_>>();
        flows.write(0, &nothing(), Some(&Listed { failed: [false, true], ..listed(&[old]) }));
        assert_eq!(flows.rows().next().unwrap().inward, None, "half a list can't say who began it");
        flows.write(1, &nothing(), Some(&listed(&[old, new])));
        assert!(flows.rows().all(|row| !row.seen_begin), "it may have been there before");
        flows.write(2, &nothing(), Some(&Listed { failed: [true, false], ..listed(&[new]) }));
        assert_eq!(open(&flows), [old, new]);
        flows.write(3, &nothing(), Some(&Listed { failed: [true, false], ..listed(&[]) }));
        assert_eq!(open(&flows), [old], "that list was read, and it isn't in it");
        flows.write(4, &nothing(), Some(&Listed { failed: [true, true], ..listed(&[]) }));
        flows.write(5, &nothing(), Some(&Listed { failed: [false, true], ..listed(&[]) }));
        assert_eq!(open(&flows), [old], "it may be in the other list");
        flows.write(6, &nothing(), Some(&listed(&[])));
        assert_eq!(open(&flows), []);
    }

    #[test]
    fn udp_ends_by_falling_silent() {
        let (mut flows, one) = (Flows::default(), Ends { udp: true, ..ends(7, 1) });
        flows.write(0, &HashMap::from([(one, bytes(1))]), None);
        flows.write(QUIET - 1, &nothing(), Some(&listed(&[])));
        assert_eq!(flows.rows().next().unwrap().state, State::Open, "the list is only about TCP");
        flows.write(QUIET, &nothing(), None);
        assert_eq!(flows.rows().next().unwrap().state, State::Ended);
        flows.write(QUIET + 1, &HashMap::from([(one, bytes(1))]), None);
        assert_eq!(flows.len(), 2, "it speaks again");
    }

    #[test]
    fn who_began_it_is_told_from_the_ports_that_wait() {
        let mut flows = Flows::default();
        let look = Listed { waiting: [(7, 80)].into(), ..listed(&[ends(7, 80), ends(7, 81)]) };
        flows.write(0, &nothing(), Some(&look));
        assert_eq!(flows.rows().map(|row| row.inward).collect::<Vec<_>>(), [Some(true), Some(false)]);
    }

    #[test]
    fn a_number_that_is_used_again_does_not_rename_old_rows() {
        let mut flows = Flows::default();
        flows.write(0, &nothing(), Some(&listed(&[ends(7, 1)])));
        flows.name(&HashMap::from([(7, "C:\\a.exe".into())]), &HashMap::from([(7, 1)]));
        flows.write(1, &nothing(), Some(&listed(&[ends(7, 2)])));
        flows.name(&HashMap::from([(7, "C:\\b.exe".into())]), &HashMap::from([(7, 2)]));
        let names: Vec<_> = flows.rows().map(|row| (row.path.clone().unwrap().to_string_lossy().into_owned(), row.session)).collect();
        assert_eq!(names, [("C:\\a.exe".into(), Some(1)), ("C:\\b.exe".into(), Some(2))]);
    }
}

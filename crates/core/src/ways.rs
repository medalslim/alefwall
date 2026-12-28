//! Which way the data of each hour went: through a VPN or not. It is decided when the data is
//! counted, never afterwards, and kept for the whole PC in a small file of its own. With it goes how
//! much Windows had to send once more on each day, which is no traffic of an app.

use std::{collections::BTreeMap, fmt::Write as _};

use crate::{
    diary::{Day, Diary, day, hour},
    hours::Span,
};

pub const THROUGH: usize = 0;
pub const AROUND: usize = 1;
/// There was no VPN, or it was off.
pub const OPEN: usize = 2;
/// To other devices at home, while a VPN was on. That never goes through one.
pub const HOME: usize = 3;
pub const UNCLEAR: usize = 4;
/// To the person's own devices through a mesh network, which is neither through nor around.
pub const PRIVATE: usize = 5;
pub const WAYS: usize = 6;
/// In the order in which to say them, what nobody can tell last.
pub const ORDER: [usize; WAYS] = [THROUGH, AROUND, OPEN, HOME, PRIVATE, UNCLEAR];
/// Lines from before `PRIVATE` have this many. So do those without any of it.
const FIRST_WAYS: usize = 5;

pub type Ways = [Day; WAYS];

/// A larger file isn't ours.
pub const MOST_BYTES: usize = 64 * 1024;
const FIRST_LINE: &str = "alefwall ways 1";
const AGAIN: &str = "again ";

pub fn join(ways: &mut Ways, more: &Ways) {
    ways.iter_mut().zip(more).for_each(|(one, more)| one.add(*more));
}

/// All of them together.
pub fn sum(ways: &Ways) -> Day {
    ways.iter().fold(Day::default(), |mut sum, one| { sum.add(*one); sum })
}

impl Diary {
    pub fn went(&mut self, minute: u64, ways: &Ways) {
        if sum(ways) != Day::default() {
            join(self.ways.entry(hour(minute)).or_default(), ways);
        }
    }

    /// Notes what was sent once more, because it didn't arrive the first time.
    pub fn repeat(&mut self, minute: u64, bytes: u64) {
        if bytes > 0 {
            let today = self.repeated.entry(day(minute)).or_default();
            *today = today.saturating_add(bytes);
        }
    }

    pub(crate) fn larger_repeated(&mut self, day: u32, bytes: u64) {
        let known = self.repeated.entry(day).or_default();
        *known = (*known).max(bytes);
    }

    /// Which way the data in each of these went, as far as that was recorded.
    pub fn ways(&self, spans: &[Span]) -> Vec<Ways> {
        let one = |span: &Span| {
            let (from, to) = match *span {
                Span::Hour(hour) => (hour, hour + 1),
                Span::Hours(from, to) => (from, to),
                Span::Days(from, to) => (from.saturating_mul(24), to.saturating_mul(24)),
            };
            let mut all = Ways::default();
            self.ways.range(from..to.max(from)).for_each(|(_, ways)| join(&mut all, ways));
            all
        };
        spans.iter().map(one).collect()
    }

    /// Whether a VPN was used in any hour that is still kept.
    pub fn knows_a_vpn(&self) -> bool {
        self.ways.values().any(|ways| ways[THROUGH] != Day::default())
    }

    pub(crate) fn ways_text(&self) -> String {
        let mut text = format!("{FIRST_LINE}\n");
        for (hour, ways) in &self.ways {
            let _ = write!(text, "{hour:x}");
            for one in &ways[..if ways[PRIVATE] == Day::default() { FIRST_WAYS } else { WAYS }] {
                let _ = write!(text, " {:x} {:x}", one.sent, one.received);
            }
            text.push('\n');
        }
        for (day, bytes) in &self.repeated {
            let _ = writeln!(text, "{AGAIN}{day:x} {bytes:x}");
        }
        text
    }

    /// Adds what a file says. Numbers only ever grow, so the larger one is newer. A damaged
    /// line only means that the colours of its hour are gone.
    pub(crate) fn read_ways(&mut self, text: &str) {
        let mut lines = text.lines();
        if lines.next() != Some(FIRST_LINE) {
            return;
        }
        for line in lines {
            if let Some((day, bytes)) = line.strip_prefix(AGAIN).and_then(|line| line.split_once(' ')) {
                if let (Ok(day), Ok(bytes)) = (u32::from_str_radix(day, 16), u64::from_str_radix(bytes, 16)) {
                    self.larger_repeated(day, bytes);
                }
                continue;
            }
            let numbers: Option<Vec<u64>> = line.split(' ').map(|part| u64::from_str_radix(part, 16).ok()).collect();
            let Some((&hour, amounts)) = numbers.as_ref().and_then(|all| all.split_first()) else { continue };
            // A sum of ten of these still fits.
            let (Ok(hour), true) = (u32::try_from(hour), [2 * FIRST_WAYS, 2 * WAYS].contains(&amounts.len()) && amounts.iter().all(|&one| one < 1 << 56)) else { continue };
            self.larger_ways(hour, &std::array::from_fn(|way| amounts.get(2 * way..2 * way + 2).map_or(Day::default(), |two| Day { sent: two[0], received: two[1], ..Day::default() })));
        }
    }

    pub(crate) fn join_ways(&mut self, newer: &BTreeMap<u32, Ways>) {
        newer.iter().for_each(|(&hour, new)| self.larger_ways(hour, new));
    }

    fn larger_ways(&mut self, hour: u32, new: &Ways) {
        for (one, new) in self.ways.entry(hour).or_default().iter_mut().zip(new) {
            (one.sent, one.received) = (one.sent.max(new.sent), one.received.max(new.received));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const NOW: u64 = 155_000 * 1440 + 700;

    fn moved(sent: u64, received: u64) -> Day {
        Day { sent, received, ..Day::default() }
    }

    fn one(way: usize, bytes: u64) -> Ways {
        let mut ways = Ways::default();
        ways[way] = moved(bytes / 10, bytes);
        ways
    }

    #[test]
    fn each_hour_keeps_its_ways_and_they_come_back() {
        let file = std::env::temp_dir().join(format!("alefwall-ways-{}", std::process::id())).join("history.txt");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let mut diary = Diary::default();
        assert!(!diary.knows_a_vpn());
        diary.went(NOW - 60, &one(OPEN, 500));
        diary.went(NOW - 60, &one(THROUGH, 1_000));
        diary.went(NOW, &one(AROUND, 70));
        diary.went(NOW, &Ways::default());
        let hour = (NOW / 60) as u32;
        let spans = [Span::Hour(hour - 1), Span::Hour(hour), Span::Hour(hour - 5), Span::Hours(hour - 1, hour + 1), Span::Days(155_000, 155_001)];
        let ways = diary.ways(&spans);
        assert_eq!((ways[0][OPEN], ways[0][THROUGH], ways[1][AROUND]), (moved(50, 500), moved(100, 1_000), moved(7, 70)));
        assert_eq!((sum(&ways[2]), sum(&ways[3])), (Day::default(), moved(157, 1_570)));
        assert_eq!(ways[3], ways[4]);
        diary.save(&file).unwrap();
        for again in [Diary::load(&file).0, Diary::load_only(&file)] {
            assert!(again.ways(&spans) == ways && again.knows_a_vpn());
        }
        // The same twice changes nothing.
        let text = diary.ways_text();
        diary.read_ways(&text);
        assert_eq!(diary.ways(&spans), ways);
        diary.delete(&file).unwrap();
        assert!(!diary.knows_a_vpn() && fs::read_dir(file.parent().unwrap()).unwrap().next().is_none());
        fs::remove_dir(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn lines_from_before_the_private_network_are_still_read() {
        let mut diary = Diary::default();
        diary.read_ways("alefwall ways 1\n5 1 2 0 0 0 0 0 0 7 8\n6 0 0 0 0 0 0 0 0 0 0 3 4\n7 1 2 3");
        assert_eq!((diary.ways[&5][THROUGH], diary.ways[&5][UNCLEAR], diary.ways[&5][PRIVATE]), (moved(1, 2), moved(7, 8), Day::default()));
        assert_eq!((diary.ways[&6][PRIVATE], diary.ways.len()), (moved(3, 4), 2));
        let text = diary.ways_text();
        assert_eq!(text, "alefwall ways 1\n5 1 2 0 0 0 0 0 0 7 8\n6 0 0 0 0 0 0 0 0 0 0 3 4\n", "an earlier version can read the first one too");
        let mut again = Diary::default();
        again.read_ways(&text);
        assert_eq!(again.ways, diary.ways);
    }

    #[test]
    fn what_was_sent_again_is_one_total_a_day() {
        let file = std::env::temp_dir().join(format!("alefwall-again-{}", std::process::id())).join("history.txt");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let (mut diary, today) = (Diary::default(), (NOW / 1440) as u32);
        diary.repeat(NOW, 0);
        assert!(diary.repeated.is_empty());
        for (back, bytes) in [(0, 1_300), (0, 700), (1, 5), (30, 9)] {
            diary.repeat(NOW - back * 1440, bytes);
        }
        diary.trim(NOW, usize::MAX);
        assert_eq!(diary.repeated, BTreeMap::from([(today - 1, 5), (today, 2_000)]), "for eight days");
        diary.save(&file).unwrap();
        for mut again in [Diary::load(&file).0, Diary::load_only(&file)] {
            assert_eq!(again.repeated, diary.repeated);
            // The same twice changes nothing, and a broken line does no harm.
            for text in [diary.ways_text().as_str(), "alefwall ways 1\nagain\nagain 1\nagain x 5\nagain 5 -1\nagain 1 2 3"] {
                again.read_ways(text);
            }
            assert_eq!(again.repeated, diary.repeated);
        }
        diary.repeat(NOW + 5 * 1440, 1);
        diary.forget_future(NOW);
        assert_eq!(diary.repeated.len(), 2);
        diary.delete(&file).unwrap();
        assert!(diary.repeated.is_empty() && fs::read_dir(file.parent().unwrap()).unwrap().next().is_none());
        fs::remove_dir(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn old_and_future_hours_go_and_broken_files_do_no_harm() {
        let mut diary = Diary::default();
        for back in 0..24 * 30 {
            diary.went(NOW - back * 60, &one(THROUGH, u64::MAX >> 9));
        }
        diary.went(NOW + 9 * 1440, &one(THROUGH, 1));
        diary.forget_future(NOW);
        diary.trim(NOW, crate::diary::MOST_BYTES);
        assert_eq!(diary.ways.len(), 192);
        assert!(diary.ways_text().len() < MOST_BYTES, "{}", diary.ways_text().len());
        let before = diary.ways.clone();
        for text in ["", "something", "alefwall ways 1\nzz", "alefwall ways 1\n1 2 3", "alefwall ways 1\n1 ffffffffffffffff 0 0 0 0 0 0 0 0 0", "alefwall ways 1\nfffffffff 0 0 0 0 0 0 0 0 0 0"] {
            diary.read_ways(text);
        }
        assert_eq!(diary.ways, before);
        diary.clear();
        assert!(diary.ways.is_empty());
    }
}

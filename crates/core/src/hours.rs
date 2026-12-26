//! How much moved in each hour of the last eight days, and in each day before that: for the
//! bars on the Apps page. The hours have a small file of their own.

use std::collections::BTreeMap;

use crate::{
    diary::{Day, Diary, Page, short},
    years,
};

/// Hours of single apps that are kept for one person. The oldest make room.
pub const MOST: usize = 20_000;
/// A larger file isn't ours.
pub const MOST_BYTES: usize = 2 * 1024 * 1024;

/// An hour or a day, counted as in the history: from any fixed start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Span {
    Hour(u32),
    /// The first hour, and the one after the last.
    Hours(u32, u32),
    /// The first day, and the one after the last.
    Days(u32, u32),
}

impl Page {
    /// As in `Diary::add`: numbers only ever grow, so the larger one is newer.
    pub(crate) fn larger_loads(&mut self, new: BTreeMap<u32, Day>) {
        for (hour, new) in new {
            let one = self.loads.entry(hour).or_default();
            (one.sent, one.received) = (one.sent.max(new.sent), one.received.max(new.received));
        }
    }

    fn moved(&self, span: Span) -> Day {
        let mut sum = Day::default();
        match span {
            Span::Hour(hour) => self.loads.get(&hour).into_iter().for_each(|one| sum.add(*one)),
            Span::Hours(from, to) => self.loads.range(from..to.max(from)).for_each(|(_, one)| sum.add(*one)),
            Span::Days(from, to) => {
                self.days.range(from..to.max(from)).for_each(|(_, one)| sum.add(*one));
                years::days(&self.old).filter(|(day, _)| (from..to).contains(day) && !self.days.contains_key(day)).for_each(|(_, one)| sum.add(one));
            }
        }
        sum
    }
}

impl Diary {
    /// What all apps moved in each of these. None where nothing was counted.
    pub fn bars(&self, spans: &[Span]) -> Vec<Option<Day>> {
        let counted = |span: &Span| match *span {
            // Some program of Windows always sends something, so an hour without any wasn't counted.
            Span::Hour(hour) => self.pages.values().any(|page| page.loads.contains_key(&hour)),
            Span::Hours(from, to) => self.pages.values().any(|page| page.loads.range(from..to.max(from)).next().is_some()),
            Span::Days(from, to) => self.counted_between(from, to),
        };
        let mut bars: Vec<_> = spans.iter().map(|span| counted(span).then(Day::default)).collect();
        for page in self.pages.values() {
            // Unpacked once, not for each bar.
            let mut old = years::days(&page.old).filter(|(day, _)| !page.days.contains_key(day)).peekable();
            for (span, bar) in spans.iter().zip(&mut bars) {
                let Some(bar) = bar else { continue };
                match *span {
                    Span::Hour(hour) => page.loads.get(&hour).into_iter().for_each(|one| bar.add(*one)),
                    Span::Hours(from, to) => page.loads.range(from..to.max(from)).for_each(|(_, one)| bar.add(*one)),
                    Span::Days(from, to) => {
                        page.days.range(from..to.max(from)).for_each(|(_, one)| bar.add(*one));
                        while old.next_if(|(day, _)| *day < from).is_some() {}
                        while let Some((_, one)) = old.next_if(|(day, _)| *day < to) {
                            bar.add(one);
                        }
                    }
                }
            }
        }
        bars
    }

    /// The apps that moved anything in that time, the most first.
    pub fn who(&self, span: Span) -> Vec<(&str, Day)> {
        let mut all: Vec<_> = self.apps().map(|(key, page)| (key, page.moved(span))).filter(|(_, one)| one.bytes() > 0).collect();
        all.sort_by(|a, b| b.1.bytes().cmp(&a.1.bytes()).then(a.0.cmp(b.0)));
        all
    }

    /// The last hour in which an app moved this much.
    pub fn last_load(&self, key: &str, least: u64) -> Option<u32> {
        self.page(key)?.loads.iter().rev().find(|(_, one)| one.bytes() >= least).map(|(hour, _)| *hour)
    }

    /// The hour of this day in which an app sent the most.
    pub fn top_hour(&self, key: &str, day: u32) -> Option<u32> {
        let hours = self.page(key)?.loads.range(day * 24..(day + 1) * 24);
        hours.max_by_key(|(_, one)| one.sent).map(|(hour, _)| *hour)
    }

    /// Forgets the oldest hours until there are no more than this for all apps together.
    pub(crate) fn shorten_loads(&mut self, most: usize) {
        let mut each: BTreeMap<u32, usize> = BTreeMap::new();
        self.pages.values().flat_map(|page| page.loads.keys()).for_each(|&hour| *each.entry(hour).or_default() += 1);
        let mut left: usize = each.values().sum();
        while left > most
            && let Some((hour, count)) = each.pop_first()
        {
            self.pages.values_mut().for_each(|page| _ = page.loads.remove(&hour));
            left -= count;
        }
    }

    pub(crate) fn packed_hours(&self) -> Vec<u8> {
        let all: Vec<_> = self.pages.iter().filter(|(_, page)| !page.loads.is_empty()).map(|(key, page)| (key.as_str(), years::pack(&page.loads))).collect();
        years::write(all.iter().map(|(key, packed)| (*key, packed.as_slice())))
    }

    /// A damaged file only means that these hours are gone.
    pub(crate) fn unpack_hours(&mut self, bytes: &[u8]) {
        for (key, packed) in years::parse(bytes).into_iter().flatten() {
            if let Some(page) = self.pages.get_mut(&*short(&key)) {
                page.larger_loads(years::days(&packed).take(MOST).collect());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diary::MOST_BYTES as MOST_TEXT;
    use std::fs;

    const NOW: u64 = 155_000 * 1440 + 700;
    const HOUR: u32 = (NOW / 60) as u32;
    const DAY: u32 = 155_000;

    fn moved(diary: &mut Diary, key: &str, back: u64, down: u64) {
        let minute = NOW - back * 60;
        diary.open(minute, true);
        diary.mark(key, key, key, minute);
        diary.count(key, minute, down / 10, down);
    }

    fn folder(name: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("alefwall-hours-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn hours_and_days_add_up_and_gaps_are_no_zeros() {
        let mut diary = Diary::default();
        for (key, back, down) in [("a", 0, 100), ("b", 0, 300), ("a", 3, 50), ("a", 24 * 20, 7)] {
            moved(&mut diary, key, back, down);
        }
        diary.trim(NOW, MOST_TEXT);
        let down = |bars: Vec<Option<Day>>| bars.iter().map(|bar| bar.map(|bar| bar.received)).collect::<Vec<_>>();
        assert_eq!(down(diary.bars(&[Span::Hour(HOUR - 3), Span::Hour(HOUR - 2), Span::Hour(HOUR)])), [Some(50), None, Some(400)]);
        assert_eq!(down(diary.bars(&[Span::Days(DAY - 40, DAY - 30), Span::Days(DAY - 30, DAY - 10), Span::Days(DAY, DAY + 1)])), [None, Some(7), Some(450)]);
        let who = |span| diary.who(span).iter().map(|(key, one)| (key.to_string(), one.received)).collect::<Vec<_>>();
        assert_eq!(who(Span::Hour(HOUR)), [("b".into(), 300), ("a".into(), 100)]);
        assert_eq!(who(Span::Days(DAY - 30, DAY - 10)), [("a".to_string(), 7)]);
        assert!(who(Span::Hour(HOUR - 2)).is_empty());
    }

    #[test]
    fn they_come_back_from_the_files_and_go_with_the_history() {
        let folder = folder("files");
        let file = folder.join("history.txt");
        let mut diary = Diary::default();
        moved(&mut diary, "a", 5, 100);
        moved(&mut diary, "b", 1, 9);
        diary.save(&file).unwrap();
        assert!(!fs::read_to_string(&file).unwrap().contains("\nin "), "not in the main file");
        // Newer amounts are in the small file until the next save of everything.
        moved(&mut diary, "a", 0, 40);
        diary.save_recent(&file, NOW - 1).unwrap();
        for loaded in [Diary::load(&file).0, Diary::load_only(&file)] {
            assert!(loaded == diary);
        }
        // Without its hours, everything else is still there.
        fs::write(file.with_extension("hours"), [7; 99]).unwrap();
        let (loaded, damaged) = Diary::load(&file);
        assert!(!damaged && loaded.today("a", NOW).received == 140);
        diary.delete(&file).unwrap();
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        fs::remove_dir_all(folder).unwrap();
    }

    /// The limit, in the worst case: far more apps in every hour than any PC has.
    #[test]
    fn the_file_stays_small_and_the_newest_hours_stay() {
        let mut diary = Diary::default();
        for back in (0..190).rev() {
            for app in 0..180 {
                moved(&mut diary, &format!("c:\\program files\\some maker {app}\\an app of usual length {app}.exe"), back, 90_000_007 * (app + 1));
            }
        }
        diary.trim(NOW, MOST_TEXT);
        let left: usize = diary.pages.values().map(|page| page.loads.len()).sum();
        assert_eq!(left, MOST / 180 * 180);
        assert_eq!(diary.who(Span::Hour(HOUR)).len(), 180);
        assert!(diary.who(Span::Hour(HOUR - 189)).is_empty());
        let size = diary.packed_hours().len();
        println!("{left} hours of apps: {size} bytes");
        assert!(size < 300_000);
        // And what a usual PC has: 30 apps in every second hour.
        let mut usual = Diary::default();
        (0..190).step_by(2).for_each(|back| (0..30).for_each(|app| moved(&mut usual, &format!("c:\\apps\\{app}.exe"), back, 9_000_007)));
        println!("on a usual PC: {} bytes", usual.packed_hours().len());
    }

    #[test]
    fn after_eight_days_they_are_gone_but_the_days_stay() {
        let mut diary = Diary::default();
        moved(&mut diary, "a", 24 * 9, 100);
        moved(&mut diary, "a", 0, 1);
        diary.trim(NOW, MOST_TEXT);
        assert!(diary.who(Span::Hour(HOUR - 24 * 9)).is_empty());
        assert_eq!(diary.who(Span::Days(DAY - 12, DAY - 8)), [("a", Day { links: 0, sent: 10, received: 100 })]);
    }
}

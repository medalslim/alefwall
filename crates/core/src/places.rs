//! Whose networks the data went to and came from: sent and received for each app, company and
//! day, for as long as the hours are kept, in a small file of its own. Never an address or a
//! site. What isn't in here is missing openly, because the totals of each day are kept apart.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    sync::Arc,
};

use crate::diary::{Day, Diary, OTHERS, day, short};

/// Other devices on the person's own network.
pub const HOME: &str = "*home";
/// Companies that aren't in the list.
pub const UNKNOWN: &str = "*unknown";
/// Known ones that there was no room for.
pub const REST: &str = "*rest";

/// Lines for one day. A usual one needs a few hundred.
const MOST: usize = 1_500;
/// Apps that still get a line for the rest after that.
const MOST_RESTS: usize = 500;
/// Days in the file: the last eight, and tomorrow for a clock that was wrong.
const DAYS: usize = 9;
/// A larger file isn't ours.
pub const MOST_BYTES: usize = 4 * 1024 * 1024;
const FIRST_LINE: &str = "alefwall places 1";

type Name = Arc<str>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Places {
    /// For each day, by app and place.
    days: BTreeMap<u32, BTreeMap<(Name, Name), Day>>,
    /// The same few names come again and again, so each is kept once.
    names: BTreeSet<Name>,
    /// The first minute of all this.
    began: Option<u64>,
}

/// What one app moved to and from one place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Went<'a> {
    pub app: &'a str,
    pub place: &'a str,
    pub moved: Day,
}

impl Places {
    fn name(&mut self, name: &str) -> Name {
        if let Some(name) = self.names.get(name) {
            return name.clone();
        }
        let name = Name::from(name);
        self.names.insert(name.clone());
        name
    }

    /// A line that is there already.
    fn find(&self, day: u32, app: &str, place: &str) -> Option<(Name, Name)> {
        let line = (self.names.get(app)?.clone(), self.names.get(place)?.clone());
        self.days.get(&day)?.contains_key(&line).then_some(line)
    }

    /// The line for this app and place on this day, or the one it has to share.
    fn line(&mut self, day: u32, app: &str, place: &str) -> &mut Day {
        let lines = self.days.get(&day).map_or(0, BTreeMap::len);
        let (app, place) = match () {
            () if lines < MOST || self.find(day, app, place).is_some() => (app, place),
            () if lines < MOST + MOST_RESTS || self.find(day, app, REST).is_some() => (app, REST),
            () => (OTHERS, REST),
        };
        let line = (self.name(app), self.name(place));
        self.days.entry(day).or_default().entry(line).or_default()
    }

    fn is_fine(name: &str) -> bool {
        !name.is_empty() && !name.contains(char::is_control)
    }

    fn keep_days(&mut self, stays: impl Fn(u32) -> bool) {
        let before = self.days.len();
        self.days.retain(|&day, _| stays(day));
        if self.days.len() != before {
            self.names = self.days.values().flat_map(BTreeMap::keys).flat_map(|(app, place)| [app.clone(), place.clone()]).collect();
        }
        if self.days.is_empty() {
            self.began = None;
        }
    }

    /// An app has another name now, or belongs to another one.
    pub(crate) fn rename(&mut self, old: &str, new: &str) {
        let new = self.name(new);
        for lines in self.days.values_mut() {
            let moving: Vec<_> = lines.keys().filter(|(app, _)| **app == *old).cloned().collect();
            for line in moving {
                let moved = lines.remove(&line).unwrap_or_default();
                lines.entry((new.clone(), line.1)).or_default().add(moved);
            }
        }
    }

    pub(crate) fn text(&self) -> String {
        let mut text = format!("{FIRST_LINE}\n");
        if let Some(began) = self.began {
            let _ = writeln!(text, "began {began:x}");
        }
        for (day, lines) in &self.days {
            let _ = writeln!(text, "day {day:x}");
            let mut last = "";
            for ((app, place), moved) in lines {
                if **app != *last {
                    let _ = writeln!(text, "app {app}");
                    last = app;
                }
                let _ = writeln!(text, "{:x} {:x} {place}", moved.sent, moved.received);
            }
        }
        text
    }

    /// Adds what a file says. Numbers only ever grow, so the larger one is newer, and a
    /// damaged line is left out.
    pub(crate) fn read(&mut self, text: &str) {
        let hex = |text: &str| u64::from_str_radix(text, 16).ok();
        let mut lines = text.lines();
        if lines.next() != Some(FIRST_LINE) {
            return;
        }
        let (mut day, mut app) = (None, "");
        for line in lines {
            let Some((first, rest)) = line.split_once(' ') else { continue };
            match first {
                "began" => self.began = self.began.into_iter().chain(hex(rest)).min(),
                "day" => {
                    (day, app) = (hex(rest).and_then(|day| u32::try_from(day).ok()), "");
                    if day.is_some_and(|day| self.days.len() >= DAYS && !self.days.contains_key(&day)) {
                        day = None;
                    }
                }
                "app" => app = rest,
                sent => {
                    let Some((received, place)) = rest.split_once(' ') else { continue };
                    let (Some(day), Some(sent), Some(received)) = (day, hex(sent), hex(received)) else { continue };
                    // A sum of all lines still fits.
                    if sent.max(received) < 1 << 48 && Self::is_fine(app) && Self::is_fine(place) {
                        self.larger(day, app, place, Day { sent, received, ..Day::default() });
                    }
                }
            }
        }
    }

    /// A line comes back just as it was written, also one that was over the first limit. What
    /// no longer fits stays out, and is then told as missing.
    fn larger(&mut self, day: u32, app: &str, place: &str, new: Day) {
        let lines = self.days.get(&day).map_or(0, BTreeMap::len);
        if lines > MOST + MOST_RESTS && self.find(day, app, place).is_none() {
            return;
        }
        let line = (self.name(app), self.name(place));
        let one = self.days.entry(day).or_default().entry(line).or_default();
        (one.sent, one.received) = (one.sent.max(new.sent), one.received.max(new.received));
    }

    pub(crate) fn join(&mut self, newer: &Self) {
        self.began = self.began.into_iter().chain(newer.began).min();
        for (&day, lines) in &newer.days {
            lines.iter().for_each(|((app, place), &moved)| self.larger(day, app, place, moved));
        }
    }

    pub(crate) fn trim(&mut self, oldest: u32) {
        self.keep_days(|day| day >= oldest);
    }

    pub(crate) fn forget_future(&mut self, end: u32, now: u64) {
        self.keep_days(|day| day < end);
        self.began = self.began.map(|began| began.min(now));
    }
}

impl Diary {
    /// Notes what an app that is already here moved to and from one place.
    pub fn moved(&mut self, app: &str, place: &str, minute: u64, sent: u64, received: u64) {
        if (sent, received) == (0, 0) || !Places::is_fine(app) || !Places::is_fine(place) {
            return;
        }
        self.places.began = Some(self.places.began.map_or(minute, |began| began.min(minute)));
        self.places.line(day(minute), &short(app), place).add(Day { sent, received, ..Day::default() });
    }

    /// All of that on the last `days` days, today included.
    pub fn places(&self, now: u64, days: u32) -> Vec<Went<'_>> {
        let mut all: BTreeMap<(&str, &str), Day> = BTreeMap::new();
        for lines in self.places.days.range((day(now) + 1).saturating_sub(days)..=day(now)).map(|(_, lines)| lines) {
            lines.iter().for_each(|((app, place), &moved)| all.entry((app, place)).or_default().add(moved));
        }
        all.into_iter().map(|((app, place), moved)| Went { app, place, moved }).collect()
    }

    /// Since which minute places are noted.
    pub fn places_began(&self) -> Option<u64> {
        self.places.began
    }

    /// What each day's totals have more than the places. The first day isn't counted, as its
    /// totals began earlier.
    pub fn without_place(&self, now: u64, days: u32) -> Day {
        let Some(began) = self.places.began else { return Day::default() };
        let first = (day(now) + 1).saturating_sub(days).max(day(began) + 1);
        let mut missing = Day::default();
        for today in first..=day(now) {
            let mut whole = Day::default();
            self.pages.values().filter_map(|page| page.days.get(&today)).for_each(|&one| whole.add(one));
            let mut told = Day::default();
            self.places.days.get(&today).into_iter().flat_map(BTreeMap::values).for_each(|&one| told.add(one));
            missing.add(Day { sent: whole.sent.saturating_sub(told.sent), received: whole.received.saturating_sub(told.received), links: 0 });
        }
        missing
    }

    pub(crate) fn read_places(&mut self, text: &str) {
        self.places.read(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const TODAY: u32 = 155_000;
    const NOW: u64 = TODAY as u64 * 1440 + 700;

    fn moved(sent: u64, received: u64) -> Day {
        Day { sent, received, ..Day::default() }
    }

    fn sum(diary: &Diary) -> Day {
        diary.places(NOW, 8).iter().fold(Day::default(), |mut sum, went| { sum.add(went.moved); sum })
    }

    #[test]
    fn places_come_back_from_disk_and_go_with_the_rest() {
        let file = std::env::temp_dir().join(format!("alefwall-places-{}", std::process::id())).join("history.txt");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let mut diary = Diary::default();
        for (app, path) in [("a app", "C:\\a app.exe"), ("b", "C:\\b.exe")] {
            diary.mark(app, path, app, NOW);
        }
        diary.moved("a app", "Example Networks, Inc.", NOW - 1440, 5, 50);
        diary.moved("a app", "Example Networks, Inc.", NOW, 1, 2);
        diary.moved("a app", HOME, NOW, 7, 0);
        diary.moved("b", UNKNOWN, NOW, 0, 9);
        diary.moved("b", "two\nlines", NOW, 1, 1);
        diary.moved("b", "Nothing", NOW, 0, 0);
        let want = [Went { app: "a app", place: HOME, moved: moved(7, 0) }, Went { app: "a app", place: "Example Networks, Inc.", moved: moved(6, 52) }, Went { app: "b", place: UNKNOWN, moved: moved(0, 9) }];
        assert_eq!(diary.places(NOW, 8), want);
        assert_eq!(diary.places(NOW, 1)[1].moved, moved(1, 2));
        assert_eq!(diary.places_began(), Some(NOW - 1440));
        diary.save(&file).unwrap();
        let text = fs::read_to_string(file.with_extension("places")).unwrap();
        for again in [Diary::load(&file).0, Diary::load_only(&file)] {
            assert!(again.places(NOW, 8) == want && again.places_began() == Some(NOW - 1440));
        }
        // The same twice changes nothing.
        diary.read_places(&text);
        assert_eq!(diary.places(NOW, 8), want);
        assert!(!diary.since(NOW).text().contains("Example"), "not in the small file");
        // A part takes its places along.
        assert!(diary.unite("a app", "b"));
        assert!(diary.places(NOW, 8).iter().all(|went| went.app == "b") && sum(&diary) == moved(13, 61));
        diary.delete(&file).unwrap();
        assert!(diary.places(NOW, 8).is_empty() && diary.places_began().is_none());
        assert!(fs::read_dir(file.parent().unwrap()).unwrap().next().is_none());
        fs::remove_dir(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_flood_shares_lines_and_loses_nothing() {
        let mut diary = Diary::default();
        let mut whole = moved(0, 0);
        for app in 0..700 {
            for place in 0..9 {
                diary.moved(&format!("app {app}"), &format!("Company {}", place * 1000 + app), NOW, 3, 4);
                whole.add(moved(3, 4));
            }
        }
        assert_eq!(sum(&diary), whole);
        let lines = diary.places(NOW, 8);
        assert!(lines.len() <= MOST + MOST_RESTS + 1, "{}", lines.len());
        assert!(lines.iter().any(|went| went.app == OTHERS && went.place == REST));
        assert!(diary.places.text().len() * DAYS < MOST_BYTES);
        let mut again = Diary::default();
        again.read_places(&diary.places.text());
        assert_eq!(sum(&again), whole);
        // What comes after that still has a line to share, and a file with more is cut.
        again.moved("app 1", "Another", NOW, 1, 1);
        whole.add(moved(1, 1));
        assert_eq!(sum(&again), whole);
        let text: String = (0..5_000).map(|n| format!("1 1 Made up {n}\n")).collect();
        again.read_places(&format!("{FIRST_LINE}\nday {TODAY:x}\napp a\n{text}"));
        assert!(again.places(NOW, 8).len() <= MOST + MOST_RESTS + 2);
    }

    #[test]
    fn old_and_future_days_go_and_broken_files_do_no_harm() {
        let mut diary = Diary::default();
        for back in 0..20 {
            diary.moved("a", &format!("Company {back}"), NOW - back * 1440, 1, 1);
        }
        diary.moved("a", "Later", NOW + 5 * 1440, 1, 1);
        diary.forget_future(NOW);
        diary.trim(NOW, crate::diary::MOST_BYTES);
        assert_eq!((diary.places.days.len(), diary.places.names.len()), (8, 9), "names go with their days");
        let before = diary.places.clone();
        for text in ["", "something", "alefwall places 1\n1 1 Company", "alefwall places 1\nday zz\napp a\n1 1 B", "alefwall places 1\nday 25d78\napp a\nffffffffffffffff 1 B\n1 1 \n1", "alefwall places 1\nday 25d78\n1 1 B"] {
            diary.read_places(text);
            assert_eq!(diary.places.days, before.days, "{text}");
        }
    }

    #[test]
    fn what_has_no_place_is_told_for_whole_days_only() {
        let mut diary = Diary::default();
        for back in [2, 1, 0] {
            let then = NOW - back * 1440;
            diary.mark("a", "C:\\a.exe", "a", then);
            diary.count("a", then, 100, 1_000);
            diary.moved("a", "Example", then, 90, 990);
        }
        assert_eq!(diary.without_place(NOW, 8), moved(20, 20), "the first day began before");
        assert_eq!(diary.without_place(NOW, 1), moved(10, 10));
        assert_eq!(Diary::default().without_place(NOW, 8), Day::default());
    }
}

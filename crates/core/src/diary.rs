//! In which minutes each app was online and whose networks it reached, for eight days, in one
//! small file on this PC. No addresses or sites are kept. Older days leave only totals for
//! each app, for as long as the person chooses: see `years.rs`.

use crate::years;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write},
    path::Path,
};

/// The file never gets larger than this. The oldest hours make room.
pub const MOST_BYTES: usize = 1024 * 1024;
/// A week, and the day that is not over yet.
const HOURS_KEPT: u32 = 8 * 24;
/// The newest changes, kept beside the file between two saves of it.
pub const MOST_RECENT_BYTES: usize = 64 * 1024;
const FIRST_LINE: &str = "alefwall history 3";
const SECOND: &str = "alefwall history 2";
const OLDER: &str = "alefwall history 1";
/// What can be chosen for how many days totals are kept. The last is the usual one.
pub const KEEP: [u32; 3] = [8, 92, 366];
/// Everything is new on the first day, so nothing is called new then.
const SETTLING: u64 = 24 * 60;

/// What one app did on one day.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Day {
    /// Connections it opened.
    pub links: u64,
    /// Bytes, if they were counted that day.
    pub sent: u64,
    pub received: u64,
}

impl Day {
    pub fn add(&mut self, other: Self) {
        self.links = self.links.saturating_add(other.links);
        self.sent = self.sent.saturating_add(other.sent);
        self.received = self.received.saturating_add(other.received);
    }

    fn larger(self, other: Self) -> Self {
        Self { links: self.links.max(other.links), sent: self.sent.max(other.sent), received: self.received.max(other.received) }
    }

    pub fn bytes(&self) -> u64 {
        self.sent.saturating_add(self.received)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub path: String,
    pub name: String,
    /// The hour, counted from any fixed start, and one bit for each of its minutes.
    hours: BTreeMap<u32, u64>,
    /// The minutes it was first and last online.
    pub first: u64,
    last: u64,
    days: BTreeMap<u32, Day>,
    /// The days before those, packed.
    pub(crate) old: Vec<u8>,
    /// Whose networks it reached, and the first and last day of that.
    companies: BTreeMap<String, (u32, u32)>,
    /// What the person last called a normal amount to send in a day.
    pub accepted: u64,
}

/// For how many minutes of a day bytes were counted, and the last of these minutes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Counted {
    minutes: u32,
    last: u64,
    /// Some traffic was missed, so the amounts of this day are too low.
    missed: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Diary {
    pages: BTreeMap<String, Page>,
    /// The first minute of this history.
    began: Option<u64>,
    /// Days on which Alefwall was open, and how long bytes were counted then.
    open: BTreeMap<u32, Counted>,
    /// For how many days totals are kept, once chosen.
    keep: Option<u32>,
}

/// Days before a company can be called new for an app.
const DAYS_TO_KNOW: u32 = 3;
/// More are not told apart. It is enough for any app but a browser.
const MOST_COMPANIES: usize = 60;
/// How far back days are looked for that are like today, and how many are enough.
const DAYS_BACK: u32 = 60;
const DAYS_ALIKE: usize = 28;
/// Days of amounts before today.
const DAYS_COUNTED: u32 = HOURS_KEPT / 24 - 1;

fn day(minute: u64) -> u32 {
    (minute / (24 * 60)) as u32
}

fn hour(minute: u64) -> u32 {
    (minute / 60) as u32
}

impl Diary {
    /// Notes that an app was online in this minute. Returns whether that was new.
    pub fn mark(&mut self, key: &str, path: &str, name: &str, minute: u64) -> bool {
        if [key, path, name].iter().any(|text| text.contains(['\t', '\n', '\r'])) {
            return false;
        }
        self.began = Some(self.began.map_or(minute, |began| began.min(minute)));
        let page = self.pages.entry(key.into()).or_insert_with(|| Page { first: minute, ..Page::default() });
        page.last = page.last.max(minute);
        page.first = page.first.min(minute);
        (page.path != path).then(|| page.path = path.into());
        (page.name != name).then(|| page.name = name.into());
        let bits = page.hours.entry(hour(minute)).or_default();
        let before = *bits;
        *bits |= 1 << (minute % 60);
        *bits != before
    }

    /// Apps that were online for the first time in or after minute `from`, oldest first.
    pub fn new_since(&self, from: u64) -> Vec<(&str, &Page)> {
        let settled = self.began.map_or(u64::MAX, |began| began + SETTLING);
        let mut new: Vec<_> = self.apps().filter(|(_, page)| page.first >= from.max(settled)).collect();
        new.sort_by_key(|(_, page)| page.first);
        new
    }

    /// Notes that Alefwall is open, and whether bytes are being counted.
    pub fn open(&mut self, minute: u64, counting: bool) {
        let today = self.open.entry(day(minute)).or_default();
        if counting && (today.minutes == 0 || minute > today.last) {
            (today.minutes, today.last) = (today.minutes + 1, minute);
        }
    }

    /// Notes that some traffic of this day was missed.
    pub fn miss(&mut self, minute: u64) {
        self.open.entry(day(minute)).or_default().missed = true;
    }

    /// Whether some traffic was missed today or on one of the days before, `days` in all.
    pub fn missed(&self, now: u64, days: u32) -> bool {
        self.open.range((day(now) + 1).saturating_sub(days)..=day(now)).any(|(_, counted)| counted.missed)
    }

    /// Adds bytes sent and received by an app that is already here.
    pub fn count(&mut self, key: &str, minute: u64, sent: u64, received: u64) {
        if let Some(page) = self.pages.get_mut(key) {
            page.days.entry(day(minute)).or_default().add(Day { links: 0, sent, received });
            self.open(minute, true);
        }
    }

    /// Adds connections: `new` ones, or at the first look of a day all that are open.
    pub fn connect(&mut self, key: &str, minute: u64, open: usize, new: usize) {
        if let Some(page) = self.pages.get_mut(key) {
            let day = page.days.entry(day(minute)).or_default();
            day.links += if day.links == 0 { open } else { new } as u64;
        }
    }

    pub fn keep(&self) -> u32 {
        self.keep.unwrap_or(KEEP[2])
    }

    /// Older totals go when the history is saved next.
    pub fn set_keep(&mut self, days: u32) {
        self.keep = Some(days);
    }

    /// For each of the last `points` stretches of `step` days, the newest last: whether
    /// Alefwall was open then, or if `counted`, whether it counted bytes then.
    pub fn recorded(&self, now: u64, points: usize, step: u32, counted: bool) -> Vec<bool> {
        let mut recorded = vec![false; points];
        for (&then, &count) in &self.open {
            if let Some(at) = point(day(now), then, points, step) {
                recorded[at] |= count.minutes > 0 || !counted;
            }
        }
        recorded
    }

    /// What an app did in each of those stretches.
    pub fn sums(&self, key: &str, now: u64, points: usize, step: u32) -> Vec<Day> {
        let mut sums = vec![Day::default(); points];
        let Some(page) = self.pages.get(key) else { return sums };
        let old = years::days(&page.old).filter(|(then, _)| !page.days.contains_key(then));
        for (then, one) in old.chain(page.days.iter().map(|(&then, &one)| (then, one))) {
            if let Some(at) = point(day(now), then, points, step) {
                sums[at].add(one);
            }
        }
        sums
    }

    /// Notes that an app reached a network of this company.
    pub fn reach(&mut self, key: &str, company: &str, minute: u64) {
        let Some(page) = self.pages.get_mut(key) else { return };
        if company.contains(['\t', '\n', '\r']) || (page.companies.len() >= MOST_COMPANIES && !page.companies.contains_key(company)) {
            return;
        }
        let today = day(minute);
        let days = page.companies.entry(company.into()).or_insert((today, today));
        days.1 = days.1.max(today);
    }

    /// Companies that an app reached for the first time in or after minute `from`. Says
    /// nothing of an app until its usual ones are known.
    pub fn new_companies(&self, key: &str, from: u64) -> Vec<&str> {
        let Some(page) = self.pages.get(key) else { return Vec::new() };
        let first = page.companies.values().map(|days| days.0).min().unwrap_or_default();
        let settled = (first + DAYS_TO_KNOW).max(day(from));
        page.companies.iter().filter(|(_, days)| days.0 >= settled).map(|(name, _)| name.as_str()).collect()
    }

    pub fn accept(&mut self, key: &str, bytes: u64) {
        if let Some(page) = self.pages.get_mut(key) {
            page.accepted = bytes;
        }
    }

    pub fn today(&self, key: &str, now: u64) -> Day {
        self.pages.get(key).and_then(|page| page.days.get(&day(now))).copied().unwrap_or_default()
    }

    /// What it sent on finished days that can be compared with today, the newest last. A day
    /// counts if bytes were counted for three quarters as long as today, so that an evening
    /// is not held against a whole day. Days before the app was there are left out, and
    /// those on which some traffic was missed.
    pub fn sent(&self, key: &str, now: u64) -> Vec<u64> {
        let (Some(page), today) = (self.pages.get(key), day(now)) else { return Vec::new() };
        let mut sent: BTreeMap<u32, u64> = years::days(&page.old).chain(page.days.iter().map(|(&day, &one)| (day, one))).map(|(day, one)| (day, one.sent)).collect();
        let counted = |day| self.open.get(&day).map_or(0, |counted| counted.minutes);
        let Some(first) = sent.keys().copied().find(|&day| counted(day) > 0) else { return Vec::new() };
        let from = first.max(today.saturating_sub(DAYS_BACK));
        let whole = |day| self.open.get(&day).is_some_and(|counted| !counted.missed);
        let alike = (from..today).rev().filter(|&day| whole(day) && counted(day) > 0 && counted(day) * 4 >= counted(today) * 3);
        let mut all: Vec<u64> = alike.take(DAYS_ALIKE).map(|day| sent.remove(&day).unwrap_or_default()).collect();
        all.reverse();
        all
    }

    pub fn apps(&self) -> impl Iterator<Item = (&str, &Page)> {
        self.pages.iter().map(|(key, page)| (key.as_str(), page))
    }

    /// Forgets everything but how long to keep things.
    pub fn clear(&mut self) {
        *self = Self { keep: self.keep, ..Self::default() };
    }

    /// Minutes online from one hour up to, but not including, another.
    pub fn minutes(&self, key: &str, from: u32, to: u32) -> u32 {
        let hours = self.pages.get(key).map(|page| page.hours.range(from..to.max(from)));
        hours.into_iter().flatten().map(|(_, bits)| bits.count_ones()).sum()
    }

    pub fn online_in(&self, key: &str, minute: u64) -> bool {
        let bits = self.pages.get(key).and_then(|page| page.hours.get(&hour(minute)));
        bits.is_some_and(|bits| bits >> (minute % 60) & 1 == 1)
    }

    /// Forgets what is too old, and more if the files would be too large. Days older than
    /// eight are packed. Returns whether the packed ones have changed.
    pub fn trim(&mut self, now: u64, most: usize) -> bool {
        let today = day(now);
        let recent = today.saturating_sub(DAYS_COUNTED);
        let mut from = today.saturating_sub(self.keep() - 1);
        let mut changed = false;
        self.open.retain(|&day, _| day >= from);
        for page in self.pages.values_mut() {
            let newer = page.days.split_off(&recent);
            let mut leaving = std::mem::replace(&mut page.days, newer);
            let expired = years::days(&page.old).next().is_some_and(|(first, _)| first < from);
            if expired || !leaving.is_empty() {
                let mut all: BTreeMap<_, _> = years::days(&page.old).collect();
                all.append(&mut leaving);
                page.old = years::pack(&all.split_off(&from));
                changed = true;
            }
        }
        while self.pages.values().map(|page| page.old.len()).sum::<usize>() > years::MOST_BYTES {
            from += 30;
            for page in self.pages.values_mut() {
                page.old = years::pack(&years::days(&page.old).filter(|(day, _)| *day >= from).collect());
            }
        }

        let mut oldest = hour(now).saturating_sub(HOURS_KEPT - 1);
        let mut names = self.keep();
        loop {
            self.pages.retain(|_, page| {
                page.hours = page.hours.split_off(&oldest);
                page.companies.retain(|_, days| days.1 + DAYS_COUNTED >= today && oldest <= hour(now));
                let stays = day(page.last) + names >= today;
                changed |= !stays && !page.old.is_empty();
                stays
            });
            if self.pages.is_empty() || self.text().len() <= most {
                return changed;
            }
            // First hours go, then old names, and in the end everything.
            match (oldest > hour(now), names) {
                (false, _) => oldest += 6,
                (true, 0) => self.pages.clear(),
                (true, _) => names /= 2,
            }
        }
    }

    pub fn text(&self) -> String {
        let mut text = format!("{FIRST_LINE}\nbegan {:x}\nkeep {:x}\n", self.began.unwrap_or_default(), self.keep.unwrap_or_default());
        for (day, counted) in &self.open {
            text += &format!("open {day:x} {:x} {:x}{}\n", counted.minutes, counted.last, if counted.missed { " 1" } else { "" });
        }
        for (key, page) in &self.pages {
            text += &format!("app\t{key}\t{}\t{}\t{:x}\t{:x}\t{:x}\n", page.path, page.name, page.first, page.last, page.accepted);
            for (day, Day { links, sent, received }) in &page.days {
                text += &format!("day {day:x} {sent:x} {received:x} {links:x}\n");
            }
            for (name, (first, last)) in &page.companies {
                text += &format!("to\t{first:x}\t{last:x}\t{name}\n");
            }
            for (hour, bits) in &page.hours {
                text += &format!("{hour:x} {bits:x}\n");
            }
        }
        text
    }

    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let first = lines.next()?;
        let older = first == OLDER;
        (older || first == SECOND || first == FIRST_LINE).then_some(())?;
        let number = |text: &str| u64::from_str_radix(text, 16).ok();
        let mut diary = Self::default();
        if !older {
            let began = number(lines.next()?.strip_prefix("began ")?)?;
            diary.began = (began > 0).then_some(began);
        }
        if first == FIRST_LINE {
            let keep = u32::try_from(number(lines.next()?.strip_prefix("keep ")?)?).ok()?;
            diary.keep = KEEP.contains(&keep).then_some(keep);
        }
        let mut page = None;
        for line in lines {
            if let Some(app) = line.strip_prefix("app\t") {
                let mut parts = app.split('\t');
                let (key, path, name) = (parts.next()?, parts.next()?, parts.next()?);
                let mut new = Page { path: path.into(), name: name.into(), ..Page::default() };
                if !older {
                    (new.first, new.last, new.accepted) = (number(parts.next()?)?, number(parts.next()?)?, number(parts.next()?)?);
                }
                parts.next().is_none().then_some(())?;
                page = Some(diary.pages.entry(key.into()).insert_entry(new).into_mut());
            } else if let Some(to) = line.strip_prefix("to\t") {
                let mut parts = to.splitn(3, '\t');
                let mut day = || u32::try_from(number(parts.next()?)?).ok();
                let days = (day()?, day()?);
                page.as_mut()?.companies.insert(parts.next()?.into(), days);
            } else if let Some(open) = line.strip_prefix("open ") {
                let mut parts = open.split(' ').map(number);
                let (day, minutes) = (u32::try_from(parts.next()??).ok()?, u32::try_from(parts.next()??).ok()?);
                // Files from before this was kept say only whether there was any counting.
                let last = parts.next().unwrap_or(Some(0))?;
                let missed = parts.next().unwrap_or(Some(0))? > 0;
                parts.next().is_none().then_some(())?;
                diary.open.insert(day, Counted { minutes, last, missed });
            } else if let Some(day) = line.strip_prefix("day ") {
                let mut parts = day.split(' ').map(number);
                let (day, sent, received) = (parts.next()??, parts.next()??, parts.next()??);
                let links = parts.next().unwrap_or(Some(0))?;
                parts.next().is_none().then_some(())?;
                page.as_mut()?.days.insert(u32::try_from(day).ok()?, Day { links, sent, received });
            } else {
                let (hour, bits) = line.split_once(' ')?;
                let bits = u64::from_str_radix(bits, 16).ok()?;
                (bits < 1 << 60).then_some(())?;
                page.as_mut()?.hours.insert(u32::from_str_radix(hour, 16).ok()?, bits);
            }
        }
        if older {
            // It kept no times of its own for this.
            for page in diary.pages.values_mut() {
                let minutes = |hour: Option<&u32>| hour.map_or(0, |&hour| u64::from(hour) * 60);
                (page.first, page.last) = (minutes(page.hours.keys().next()), minutes(page.hours.keys().next_back()));
            }
            diary.began = diary.pages.values().map(|page| page.first).min();
        }
        if first != FIRST_LINE {
            // Nor on which days it was open: at least on those when an app was online.
            let hours = diary.pages.values().flat_map(|page| page.hours.keys());
            let open: BTreeSet<_> = hours.map(|hour| hour / 24).collect();
            diary.open = open.into_iter().map(|day| (day, Counted::default())).collect();
        }
        Some(diary)
    }

    /// Only what changed in or after this minute.
    pub fn since(&self, minute: u64) -> Self {
        let recent = |page: &Page| Page {
            path: page.path.clone(),
            name: page.name.clone(),
            hours: page.hours.range(hour(minute)..).map(|(&hour, &bits)| (hour, bits)).collect(),
            days: page.days.range(day(minute)..).map(|(&day, &one)| (day, one)).collect(),
            companies: page.companies.iter().filter(|(_, days)| days.1 >= day(minute)).map(|(name, &days)| (name.clone(), days)).collect(),
            old: Vec::new(),
            ..*page
        };
        Self {
            pages: self.pages.iter().filter(|(_, page)| page.last >= minute).map(|(key, page)| (key.clone(), recent(page))).collect(),
            open: self.open.range(day(minute)..).map(|(&day, &counted)| (day, counted)).collect(),
            ..*self
        }
    }

    /// Adds what `since` gave. Everything in it only ever grows, so the larger number is
    /// the newer one, and adding it twice changes nothing.
    fn add(&mut self, recent: Self) {
        self.began = self.began.into_iter().chain(recent.began).min();
        for (day, new) in recent.open {
            let counted = self.open.entry(day).or_default();
            counted.minutes = counted.minutes.max(new.minutes);
            counted.last = counted.last.max(new.last);
            counted.missed |= new.missed;
        }
        for (key, new) in recent.pages {
            let Some(page) = self.pages.get_mut(&key) else {
                self.pages.insert(key, new);
                continue;
            };
            (page.path, page.name) = (new.path, new.name);
            page.last = page.last.max(new.last);
            for (hour, bits) in new.hours {
                *page.hours.entry(hour).or_default() |= bits;
            }
            for (day, new) in new.days {
                let one = page.days.entry(day).or_default();
                *one = one.larger(new);
            }
            for (name, days) in new.companies {
                let known = page.companies.entry(name).or_insert(days);
                known.1 = known.1.max(days.1);
            }
        }
    }

    /// Adds a newer history to this one, for the day on which the service takes over. As in
    /// `add`, the larger number counts where both know something.
    pub fn join(&mut self, newer: Self) {
        self.keep = newer.keep.or(self.keep);
        for (key, new) in &newer.pages {
            let Some(page) = self.pages.get_mut(key) else { continue };
            page.first = page.first.min(new.first);
            page.accepted = page.accepted.max(new.accepted);
            if !new.old.is_empty() {
                let mut all: BTreeMap<_, _> = years::days(&page.old).collect();
                for (day, new) in years::days(&new.old) {
                    let one = all.entry(day).or_default();
                    *one = one.larger(new);
                }
                page.old = years::pack(&all);
            }
        }
        self.add(newer);
    }

    /// Drops everything after tomorrow. A clock that was wrong could have left it, and in a
    /// file from elsewhere it could be anything.
    pub fn forget_future(&mut self, now: u64) {
        let end = day(now) + 2;
        self.open.retain(|&day, _| day < end);
        for page in self.pages.values_mut() {
            page.hours.retain(|&hour, _| hour < end * 24);
            page.days.retain(|&day, _| day < end);
            page.companies.retain(|_, days| days.0 <= days.1 && days.1 < end);
            page.old = years::pack(&years::days(&page.old).filter(|(day, _)| *day < end).collect());
            (page.first, page.last) = (page.first.min(now), page.last.min(now));
        }
        self.began = self.began.map(|began| began.min(now));
    }

    pub fn page(&self, key: &str) -> Option<&Page> {
        self.pages.get(key)
    }

    /// Gives packed days, as `packed` wrote them, to their apps. False if they are damaged.
    pub fn unpack(&mut self, bytes: &[u8]) -> bool {
        bytes.is_empty() || years::unpack(&mut self.pages, bytes)
    }

    /// The packed days as they are written to their file.
    pub fn packed(&self) -> Vec<u8> {
        years::bytes(&self.pages)
    }

    /// Whether everything in another history is here too. Days that are too old to be kept
    /// may be missing.
    pub fn holds(&self, other: &Self) -> bool {
        let oldest = other.open.keys().next_back().map_or(0, |last| last.saturating_sub(self.keep() - 1));
        let days = |page: &Page| -> BTreeMap<u32, Day> { years::days(&page.old).chain(page.days.iter().map(|(&day, &one)| (day, one))).collect() };
        other.pages.iter().all(|(key, old)| {
            let Some(page) = self.pages.get(key) else { return day(old.last) < oldest };
            let here = days(page);
            days(old).iter().filter(|(day, _)| **day >= oldest).all(|(day, one)| here.get(day).is_some_and(|now| now.larger(*one) == *now))
                && page.last >= old.last
        })
    }

    /// The same as `load`, but it changes nothing on the disk, not even for a damaged file.
    pub fn load_only(file: &Path) -> Self {
        let read = |file: &Path, most: usize| fs::metadata(file).ok().filter(|about| about.len() <= most as u64).and_then(|_| fs::read(file).ok());
        let text = |file: &Path, most: usize| String::from_utf8(read(file, most)?).ok().and_then(|text| Self::parse(&text));
        let mut diary = text(file, 2 * MOST_BYTES).unwrap_or_default();
        if let Some(days) = read(&file.with_extension("days"), 2 * years::MOST_BYTES) {
            years::unpack(&mut diary.pages, &days);
        }
        if let Some(recent) = text(&file.with_extension("recent"), MOST_RECENT_BYTES) {
            diary.add(recent);
        }
        diary
    }

    /// What was kept, or an empty one and whether a damaged file was set aside.
    pub fn load(file: &Path) -> (Self, bool) {
        let (mut diary, damaged) = Self::load_file(file);
        let recent = file.with_extension("recent");
        if fs::metadata(&recent).is_ok_and(|about| about.len() <= MOST_RECENT_BYTES as u64) {
            let text = fs::read_to_string(recent).ok();
            text.as_deref().and_then(Self::parse).into_iter().for_each(|recent| diary.add(recent));
        }
        (diary, damaged)
    }

    fn load_file(file: &Path) -> (Self, bool) {
        let bytes = match fs::metadata(file) {
            Ok(about) if about.len() <= 2 * MOST_BYTES as u64 => fs::read(file).unwrap_or_default(),
            Ok(_) => Vec::new(),
            Err(_) => return Default::default(),
        };
        match std::str::from_utf8(&bytes).ok().and_then(Self::parse) {
            Some(mut diary) => {
                let fine = years::load(&mut diary.pages, &file.with_extension("days"));
                (diary, !fine)
            }
            None => {
                let _ = fs::rename(file, file.with_extension("damaged"));
                // Its names were in the damaged file.
                let _ = fs::rename(file.with_extension("days"), file.with_extension("days-damaged"));
                (Self::default(), true)
            }
        }
    }

    /// Writes a new file completely before it replaces the old one.
    pub fn save(&self, file: &Path) -> io::Result<()> {
        replace(file, self.text().as_bytes(), "new")?;
        // All of it is in the file now.
        let _ = fs::remove_file(file.with_extension("recent"));
        Ok(())
    }

    /// Saves only what is new since the file was last saved, in or after this minute.
    pub fn save_recent(&self, file: &Path, minute: u64) -> io::Result<()> {
        let text = self.since(minute).text();
        if text.len() > MOST_RECENT_BYTES {
            return self.save(file);
        }
        replace(&file.with_extension("recent"), text.as_bytes(), "recent-new")
    }

    /// The packed days, which change once a day at most. To be saved before the rest, so
    /// that a day is never missing from both.
    pub fn save_old(&self, file: &Path) -> io::Result<()> {
        replace(&file.with_extension("days"), &years::bytes(&self.pages), "days-new")
    }

    /// Deletes everything, in memory and on disk, with every older copy.
    pub fn delete(&mut self, file: &Path) -> io::Result<()> {
        self.clear();
        for old in ["recent", "recent-new", "txt", "new", "damaged", "days", "days-new", "days-damaged"] {
            match fs::remove_file(file.with_extension(old)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }
}

/// In which stretch a day lies, if in any.
fn point(today: u32, then: u32, points: usize, step: u32) -> Option<usize> {
    let back = today.checked_sub(then)? / step;
    (points - 1).checked_sub(back as usize)
}

fn replace(file: &Path, bytes: &[u8], new: &str) -> io::Result<()> {
    let new = file.with_extension(new);
    let mut out = fs::File::create(&new)?;
    out.write_all(bytes)?;
    out.sync_all()?;
    drop(out);
    fs::rename(new, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 500_000 * 60 + 30;

    #[test]
    fn counts_minutes_once() {
        let mut diary = Diary::default();
        assert!(diary.mark("a", "C:\\a.exe", "A", NOW));
        assert!(!diary.mark("a", "C:\\a.exe", "A", NOW));
        assert!(diary.mark("a", "C:\\a.exe", "A", NOW - 60));
        assert_eq!(diary.minutes("a", 500_000, 500_001), 1);
        assert_eq!(diary.minutes("a", 0, u32::MAX), 2);
        assert_eq!(diary.minutes("b", 0, u32::MAX), 0);
        assert!(diary.online_in("a", NOW) && !diary.online_in("a", NOW - 1));
    }

    #[test]
    fn stays_within_a_week_and_its_size() {
        let mut diary = Diary::default();
        for app in 0..40 {
            for hour in 0..400 {
                diary.mark(&format!("app {app}"), "C:\\x.exe", "X", NOW - hour * 60);
            }
        }
        diary.trim(NOW, MOST_BYTES);
        assert_eq!(diary.minutes("app 1", 0, u32::MAX), HOURS_KEPT);
        diary.trim(NOW, 20_000);
        assert!(diary.text().len() <= 20_000);
        assert!(diary.online_in("app 1", NOW), "the newest stays");
        diary.trim(NOW + 60 * 24 * 30, MOST_BYTES);
        assert_eq!((diary.apps().count(), diary.minutes("app 1", 0, u32::MAX)), (40, 0), "only names");
        diary.trim(NOW + 60 * 24 * 367, MOST_BYTES);
        assert_eq!(diary.apps().count(), 0);
    }

    #[test]
    fn a_small_limit_always_ends() {
        let mut diary = Diary::default();
        (0..200).for_each(|app| _ = diary.mark(&format!("app {app}"), "C:\\x.exe", "X", NOW));
        diary.trim(NOW, 100);
        assert!(diary.text().len() <= 100);
    }

    #[test]
    fn new_only_once_and_not_on_the_first_day() {
        const DAY: u64 = 24 * 60;
        let mut diary = Diary::default();
        let names = |diary: &Diary, from| diary.new_since(from).iter().map(|(key, _)| key.to_string()).collect::<Vec<_>>();
        diary.mark("a", "", "A", NOW);
        diary.mark("b", "", "B", NOW + DAY - 1);
        assert!(names(&diary, 0).is_empty());
        diary.mark("c", "", "C", NOW + 2 * DAY);
        diary.mark("a", "", "A", NOW + 2 * DAY);
        assert_eq!(names(&diary, 0), ["c"]);
        assert!(names(&diary, NOW + 3 * DAY).is_empty());
        diary.trim(NOW + 20 * DAY, MOST_BYTES);
        diary.mark("c", "", "C", NOW + 20 * DAY);
        assert!(names(&diary, NOW + 14 * DAY).is_empty(), "back is not new");
    }

    #[test]
    fn a_company_is_new_only_once_the_usual_ones_are_known() {
        const DAY: u64 = 24 * 60;
        let mut diary = Diary::default();
        diary.mark("a", "", "A", NOW);
        diary.reach("a", "One", NOW);
        diary.reach("a", "Two", NOW + DAY);
        assert!(diary.new_companies("a", 0).is_empty());
        diary.reach("a", "Three & Sons", NOW + 4 * DAY);
        diary.reach("a", "One", NOW + 4 * DAY);
        assert_eq!(diary.new_companies("a", NOW + 4 * DAY), ["Three & Sons"]);
        assert!(diary.new_companies("a", NOW + 5 * DAY).is_empty());
        assert_eq!(Diary::parse(&diary.text()), Some(diary.clone()));
        diary.trim(NOW + 9 * DAY, MOST_BYTES);
        assert!(!diary.text().contains("Two"), "gone after eight days");
        (0..500).for_each(|n| diary.reach("a", &n.to_string(), NOW));
        assert!(diary.text().lines().count() < 80);
    }

    #[test]
    fn a_crash_loses_only_what_came_after_the_last_small_save() {
        let folder = std::env::temp_dir().join(format!("alefwall-recent-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("history.txt");
        let use_it = |diary: &mut Diary, minute: u64| {
            for key in ["a", "b"] {
                diary.mark(key, "p", key, minute);
                diary.count(key, minute, 10, 20);
                diary.connect(key, minute, 2, 1);
                diary.reach(key, &format!("company {}", minute / 7), minute);
            }
        };
        let mut diary = Diary::default();
        (NOW - 3000..NOW).for_each(|minute| use_it(&mut diary, minute));
        diary.save(&file).unwrap();
        // Over midnight, with an app and a missed second that the file does not know.
        let midnight = (NOW / 1440 + 1) * 1440;
        for minute in NOW..midnight + 5 {
            use_it(&mut diary, minute);
        }
        diary.mark("new", "p", "New", midnight + 5);
        diary.miss(midnight + 5);
        diary.save_recent(&file, NOW).unwrap();
        assert_eq!(Diary::load(&file), (diary.clone(), false));
        // As after a crash between the large save and the removal of the small one.
        let small = fs::read(file.with_extension("recent")).unwrap();
        diary.save(&file).unwrap();
        assert!(!file.with_extension("recent").exists());
        fs::write(file.with_extension("recent"), &small).unwrap();
        assert_eq!(Diary::load(&file), (diary.clone(), false));
        // Damage costs only the small file.
        fs::write(file.with_extension("recent"), &small[..small.len() / 2]).unwrap();
        assert_eq!(Diary::load(&file).0.apps().count(), 3);
        fs::write(file.with_extension("recent"), b"\xff\0").unwrap();
        assert_eq!(Diary::load(&file), (diary.clone(), false));
        diary.delete(&file).unwrap();
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        fs::remove_dir(folder).unwrap();
    }

    #[test]
    fn a_day_with_missed_traffic_is_marked_and_not_compared() {
        const DAY: u64 = 24 * 60;
        let mut diary = Diary::default();
        for day in 0..5 {
            diary.mark("a", "", "A", NOW + day * DAY);
            diary.count("a", NOW + day * DAY, 100 + day, 0);
        }
        diary.miss(NOW + 2 * DAY);
        let diary = Diary::parse(&diary.text()).unwrap();
        assert_eq!(diary.sent("a", NOW + 4 * DAY), [100, 101, 103]);
        assert!(!diary.missed(NOW + 4 * DAY, 2) && diary.missed(NOW + 4 * DAY, 3));
        assert!(diary.missed(NOW + 2 * DAY, 1) && !diary.missed(NOW + DAY, 366));
    }

    #[test]
    fn keeps_amounts_by_day() {
        const DAY: u64 = 24 * 60;
        let mut diary = Diary::default();
        diary.count("a", NOW, 5, 5);
        assert_eq!(diary, Diary::default(), "only apps that were seen");
        diary.mark("a", "", "A", NOW);
        diary.count("a", NOW, 5, 50);
        diary.count("a", NOW, 5, 0);
        diary.count("a", NOW + 2 * DAY, 7, 1);
        assert_eq!(diary.sent("a", NOW + 2 * DAY), [10], "a day without counting is left out");
        assert_eq!(diary.today("a", NOW + 2 * DAY), Day { links: 0, sent: 7, received: 1 });
        let all = diary.sums("a", NOW + 2 * DAY, 1, 3)[0];
        assert_eq!((all.sent, all.received), (17, 51));
        diary.accept("a", 99);
        assert_eq!(Diary::parse(&diary.text()), Some(diary.clone()));
        for day in 0..30 {
            diary.count("a", NOW + day * DAY, 1, 1);
        }
        diary.mark("a", "", "A", NOW + 29 * DAY);
        diary.trim(NOW + 29 * DAY, MOST_BYTES);
        assert_eq!(diary.sent("a", NOW + 29 * DAY).len(), DAYS_ALIKE);
        let older = diary.text().lines().map(|line| if line.starts_with("open ") { line.rsplit_once(' ').unwrap().0 } else { line }).collect::<Vec<_>>().join("\n");
        assert_eq!(Diary::parse(&older).unwrap().sent("a", NOW + 29 * DAY).len(), 7, "a file from before, without its packed days");
    }

    #[test]
    fn reads_the_first_kind_of_file() {
        let diary = Diary::parse("alefwall history 1\napp\ta\tC:\\a.exe\tA\n7a120 1\n").unwrap();
        assert!(diary.online_in("a", NOW - 30));
        assert!(diary.new_since(0).is_empty());
    }

    #[test]
    fn comes_back_from_disk_and_goes_away_completely() {
        let folder = std::env::temp_dir().join(format!("alefwall-diary-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("history.txt");
        assert_eq!(Diary::load(&file), (Diary::default(), false));
        let mut diary = Diary::default();
        diary.mark("ä", "C:\\ä b.exe", "Ä B", NOW);
        assert!(!diary.mark("x\ty", "", "", NOW), "nothing that would break the file");
        diary.save(&file).unwrap();
        assert_eq!(Diary::load(&file), (diary.clone(), false));

        fs::write(&file, "alefwall history 2\nnonsense").unwrap();
        assert_eq!(Diary::load(&file), (Diary::default(), true));
        diary.save(&file).unwrap();
        diary.delete(&file).unwrap();
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        assert_eq!(diary, Diary::default());
        fs::remove_dir(folder).unwrap();
    }
}

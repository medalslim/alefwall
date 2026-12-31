//! In which minutes each app was online and whose networks it reached, for eight days, in one
//! small file on this PC. No addresses or sites are kept. Older days leave only totals for
//! each app, for as long as the person chooses: see `years.rs`.

use crate::{hours, places::{self, Places}, programs, ways, years};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    fmt, fs,
    io::{self, Write},
    path::Path,
};

/// The file never gets larger than this. The oldest hours make room.
pub const MOST_BYTES: usize = 1024 * 1024;
/// A week, and the day that is not over yet.
pub(crate) const HOURS_KEPT: u32 = 8 * 24;
/// The newest changes, kept beside the file between two saves of it.
pub const MOST_RECENT_BYTES: usize = 80 * 1024;
const FIRST_LINE: &str = "alefwall history 3";
const SECOND: &str = "alefwall history 2";
const OLDER: &str = "alefwall history 1";
/// What can be chosen for how many days totals are kept. The last is the usual one.
pub const KEEP: [u32; 3] = [8, 92, 366];
/// The one a new history begins with.
const USUAL: u32 = KEEP[1];
/// Programs that came when there were already too many share this row.
pub const OTHERS: &str = "*others";
/// More new programs in a day than this are only counted together.
pub const MOST_NEW: usize = 200;
/// A history never has more rows. The rest share one, as they do when the file is full.
const MOST_ROWS: usize = 20_000;
/// The files as they were before their rows got other names, without companies: the history,
/// the packed days and what was newest. The first one is written last.
const BACKUP: [&str; 3] = ["before", "before-days", "before-recent"];
/// For how long, in seconds.
const BACKUP_KEPT: u64 = 7 * 24 * 3600;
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
    pub(crate) days: BTreeMap<u32, Day>,
    /// Bytes in each hour, as long as the minutes are kept.
    pub(crate) loads: BTreeMap<u32, Day>,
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

/// Counts letters instead of keeping them.
struct Length(usize);

impl fmt::Write for Length {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.0 += text.len();
        Ok(())
    }
}

impl Page {
    pub fn last(&self) -> u64 {
        self.last
    }

    /// The minutes of these hours, as in `hours`.
    pub(crate) fn hours_in(&self, from: u32, to: u32) -> impl Iterator<Item = (u32, u64)> {
        self.hours.range(from..=to.max(from)).map(|(&hour, &bits)| (hour, bits))
    }

    /// `loads` are kept in a file of their own, so the main one goes without.
    fn write(&self, key: &str, loads: bool, out: &mut impl fmt::Write) -> fmt::Result {
        writeln!(out, "app\t{key}\t{}\t{}\t{:x}\t{:x}\t{:x}", self.path, self.name, self.first, self.last, self.accepted)?;
        for (day, Day { links, sent, received }) in &self.days {
            writeln!(out, "day {day:x} {sent:x} {received:x} {links:x}")?;
        }
        for (name, (first, last)) in &self.companies {
            writeln!(out, "to\t{first:x}\t{last:x}\t{name}")?;
        }
        for (hour, one) in self.loads.iter().filter(|_| loads) {
            writeln!(out, "in {hour:x} {:x} {:x}", one.sent, one.received)?;
        }
        self.hours.iter().try_for_each(|(hour, bits)| writeln!(out, "{hour:x} {bits:x}"))
    }

    fn size(&self, key: &str) -> usize {
        let mut length = Length(0);
        let _ = self.write(key, false, &mut length);
        length.0
    }

    /// What this row is called now, if it still has a name from before 0.9.4. Different apps
    /// could share one then. It goes to the program that was seen last.
    pub(crate) fn new_key(&self, key: &str) -> Option<String> {
        (*short(&programs::earlier(&self.path)) == *key).then(|| short(&programs::key(&self.path)).into_owned()).filter(|new| new != key)
    }

    /// Adds what another app did, but not its companies. `packed` are this one's packed days,
    /// to be packed again once everything is in.
    fn pour(&mut self, other: Page, packed: &mut BTreeMap<u32, Day>) {
        (self.first, self.last) = (self.first.min(other.first), self.last.max(other.last));
        for (hour, bits) in other.hours {
            *self.hours.entry(hour).or_default() |= bits;
        }
        for (day, one) in other.days {
            self.days.entry(day).or_default().add(one);
        }
        for (hour, one) in other.loads {
            self.loads.entry(hour).or_default().add(one);
        }
        years::days(&other.old).for_each(|(day, one)| packed.entry(day).or_default().add(one));
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Diary {
    pub(crate) pages: BTreeMap<String, Page>,
    /// The first minute of this history.
    began: Option<u64>,
    /// Days on which Alefwall was open, and how long bytes were counted then.
    open: BTreeMap<u32, Counted>,
    /// For how many days totals are kept, once chosen. A history from before there was a
    /// shorter usual time has none, and keeps the longest.
    keep: Option<u32>,
    /// The last minute in which different apps could share a row, if any did.
    shared: Option<u64>,
    /// Which way the data of each hour went, for the whole PC.
    pub(crate) ways: BTreeMap<u32, crate::ways::Ways>,
    /// Bytes that Windows sent once more on each day, for all apps together.
    pub(crate) repeated: BTreeMap<u32, u64>,
    /// Whose networks it went to and came from.
    pub(crate) places: Places,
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

pub(crate) fn day(minute: u64) -> u32 {
    (minute / (24 * 60)) as u32
}

pub(crate) fn hour(minute: u64) -> u32 {
    (minute / 60) as u32
}

/// A very long path or name, cut in the middle. Two of them stay two, and one that was cut
/// already stays as it is.
pub fn short(text: &str) -> Cow<'_, str> {
    const LONGEST: usize = 400;
    if text.len() <= LONGEST {
        return text.into();
    }
    let edge = |mut at: usize| {
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        at
    };
    format!("{}…{:016x}…{}", &text[..edge(100)], years::sum(text.as_bytes()), &text[edge(text.len() - 200)..]).into()
}

/// Whether this may be one that was cut, so that it leads to no file.
pub fn is_cut(text: &str) -> bool {
    text.len() > 300 && text.split('…').any(|part| part.len() == 16 && part.bytes().all(|b| b.is_ascii_hexdigit()))
}

impl Diary {
    /// Notes that an app was online in this minute. Returns whether that was new.
    pub fn mark(&mut self, key: &str, path: &str, name: &str, minute: u64) -> bool {
        let Some(page) = self.meet(key, path, name, minute) else { return false };
        let bits = page.hours.entry(hour(minute)).or_default();
        let before = *bits;
        *bits |= 1 << (minute % 60);
        *bits != before
    }

    /// Gives an app its page, but doesn't say that it was online.
    pub fn meet(&mut self, key: &str, path: &str, name: &str, minute: u64) -> Option<&mut Page> {
        if [key, path, name].iter().any(|text| text.contains(['\t', '\n', '\r'])) {
            return None;
        }
        self.began = Some(self.began.map_or(minute, |began| began.min(minute)));
        let (mut key, mut path, mut name) = (short(key), short(path), short(name));
        let new = |page: &&Page| day(page.first) == day(minute);
        if !self.pages.contains_key(&*key) && self.pages.values().filter(new).count() >= MOST_NEW {
            (key, path, name) = (OTHERS.into(), "".into(), "Many other programs".into());
        }
        let page = self.pages.entry(key.into_owned()).or_insert_with(|| Page { first: minute, ..Page::default() });
        page.last = page.last.max(minute);
        page.first = page.first.min(minute);
        (page.path != path).then(|| page.path = path.into_owned());
        (page.name != name).then(|| page.name = name.into_owned());
        Some(page)
    }

    /// The row of an app, or the one that it shares.
    fn row(&mut self, key: &str) -> Option<&mut Page> {
        let key = short(key);
        let key = if self.pages.contains_key(&*key) { &*key } else { OTHERS };
        self.pages.get_mut(key)
    }

    /// One app is a part of another. Returns whether there was anything of it. Nothing
    /// happens as long as the other one isn't here.
    pub fn unite(&mut self, part: &str, main: &str) -> bool {
        if part == main || !self.pages.contains_key(main) {
            return false;
        }
        let Some(old) = self.pages.remove(part) else { return false };
        self.places.rename(part, main);
        let (companies, accepted) = (old.companies.clone(), old.accepted);
        let page = self.pages.get_mut(main).expect("looked at above");
        let mut packed = years::days(&page.old).collect();
        page.pour(old, &mut packed);
        page.old = years::pack(&packed);
        page.accepted = page.accepted.max(accepted);
        for (name, days) in companies {
            if page.companies.len() < MOST_COMPANIES || page.companies.contains_key(&name) {
                let known = page.companies.entry(name).or_insert(days);
                *known = (known.0.min(days.0), known.1.max(days.1));
            }
        }
        true
    }

    /// Gives rows from before 0.9.4 the names they have now. Returns whether there were any.
    fn rename(&mut self) -> bool {
        let moves: Vec<_> = self.pages.iter().filter_map(|(key, page)| Some((key.clone(), page.new_key(key)?))).collect();
        // Only the old rows can hold the amounts of several apps.
        self.shared = self.shared.or_else(|| moves.iter().map(|(old, _)| self.pages[old].last).max());
        for (old, new) in &moves {
            if !self.unite(old, new) {
                self.places.rename(old, new);
                let page = self.pages.remove(old).expect("listed above");
                self.pages.insert(new.clone(), page);
            }
        }
        !moves.is_empty()
    }

    /// Whether the amounts of this app for the last `days` can include those of another, from
    /// when they shared a row. They can't be told apart any more.
    pub fn mixed(&self, key: &str, now: u64, days: u32) -> bool {
        let Some((shared, page)) = self.shared.zip(self.pages.get(&*short(key))) else { return false };
        day(shared) + days > day(now) && page.first <= shared && programs::earlier(&page.path).contains("\\*\\")
    }

    /// The same history with the names that rows have now.
    pub fn renamed(mut self) -> Self {
        self.rename();
        self
    }

    /// The newest changes, which can still have a name that the file has given up already.
    fn add_recent(&mut self, mut recent: Self) {
        let gone: Vec<_> = recent.pages.iter().filter(|(key, _)| !self.pages.contains_key(*key)).filter_map(|(key, page)| Some((key.clone(), page.new_key(key)?))).collect();
        for (old, new) in gone.into_iter().filter(|(_, new)| self.pages.contains_key(new)) {
            if let Some(page) = recent.pages.remove(&old) {
                recent.pages.insert(new, page);
            }
        }
        self.add(recent);
    }

    /// Whether some programs had to share a row today or on one of the days before, `days` in all.
    pub fn crowded(&self, now: u64, days: u32) -> bool {
        self.pages.get(OTHERS).is_some_and(|page| day(page.last) + days > day(now))
    }

    /// Apps that were online for the first time in or after minute `from`, oldest first.
    pub fn new_since(&self, from: u64) -> Vec<(&str, &Page)> {
        let settled = self.began.map_or(u64::MAX, |began| began + SETTLING);
        let mut new: Vec<_> = self.apps().filter(|(key, page)| *key != OTHERS && page.first >= from.max(settled)).collect();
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

    /// Whether bytes were counted on any of these days.
    pub(crate) fn counted_between(&self, from: u32, to: u32) -> bool {
        self.open.range(from..to.max(from)).any(|(_, counted)| counted.minutes > 0)
    }

    /// Adds bytes sent and received by an app that is already here.
    pub fn count(&mut self, key: &str, minute: u64, sent: u64, received: u64) {
        if let Some(page) = self.row(key) {
            let one = Day { links: 0, sent, received };
            page.days.entry(day(minute)).or_default().add(one);
            page.loads.entry(hour(minute)).or_default().add(one);
            self.open(minute, true);
        }
    }

    /// Adds connections: `new` ones, or at the first look of a day all that are open.
    pub fn connect(&mut self, key: &str, minute: u64, open: usize, new: usize) {
        if let Some(page) = self.row(key) {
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
        let Some(page) = self.pages.get(&*short(key)) else { return sums };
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
        let Some(page) = self.row(key) else { return };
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
        let Some(page) = self.pages.get(&*short(key)) else { return Vec::new() };
        let first = page.companies.values().map(|days| days.0).min().unwrap_or_default();
        let settled = (first + DAYS_TO_KNOW).max(day(from));
        page.companies.iter().filter(|(_, days)| days.0 >= settled).map(|(name, _)| name.as_str()).collect()
    }

    pub fn accept(&mut self, key: &str, bytes: u64) {
        if let Some(page) = self.pages.get_mut(&*short(key)) {
            page.accepted = bytes;
        }
    }

    /// The most it sent on one of the last eight days. More isn't told of in the window.
    pub fn most_sent(&self, key: &str, now: u64) -> u64 {
        let days = self.pages.get(&*short(key)).map(|page| page.days.range((day(now) + 1).saturating_sub(HOURS_KEPT / 24)..=day(now)));
        days.into_iter().flatten().map(|(_, one)| one.sent).max().unwrap_or_default()
    }

    pub fn today(&self, key: &str, now: u64) -> Day {
        self.pages.get(&*short(key)).and_then(|page| page.days.get(&day(now))).copied().unwrap_or_default()
    }

    /// What it sent on finished days that can be compared with today, the newest last. A day
    /// counts if bytes were counted for three quarters as long as today, so that an evening
    /// is not held against a whole day. Days before the app was there are left out, and
    /// those on which some traffic was missed.
    pub fn sent(&self, key: &str, now: u64) -> Vec<u64> {
        let (Some(page), today) = (self.pages.get(&*short(key)), day(now)) else { return Vec::new() };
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
        let hours = self.pages.get(&*short(key)).map(|page| page.hours.range(from..to.max(from)));
        hours.into_iter().flatten().map(|(_, bits)| bits.count_ones()).sum()
    }

    pub fn online_in(&self, key: &str, minute: u64) -> bool {
        let bits = self.pages.get(&*short(key)).and_then(|page| page.hours.get(&hour(minute)));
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
        while from <= today && self.pages.values().map(|page| page.old.len()).sum::<usize>() > years::MOST_BYTES {
            from += 30;
            for page in self.pages.values_mut() {
                page.old = years::pack(&years::days(&page.old).filter(|(day, _)| *day >= from).collect());
            }
        }

        let mut oldest = hour(now).saturating_sub(HOURS_KEPT - 1);
        let keep = self.keep();
        self.pages.retain(|_, page| {
            let stays = day(page.last) + keep >= today;
            changed |= !stays && !page.old.is_empty();
            stays
        });
        self.shorten(oldest, now);
        self.ways = self.ways.split_off(&oldest);
        self.repeated = self.repeated.split_off(&(oldest / 24));
        self.places.trim(recent);
        self.shorten_loads(hours::MOST);
        let mut size = self.size();
        // First programs that were there on one day only make room, the newest first: there
        // are never this many of them on a usual PC, and the others are what matters.
        changed |= self.make_room(&mut size, most, |page| (day(page.first) == day(page.last)).then_some(u64::MAX - page.first));
        while size > most && oldest <= hour(now) {
            oldest += 6;
            self.shorten(oldest, now);
            size = self.size();
        }
        // Then those with the shortest history, however new it is. One row always stays.
        changed |= self.make_room(&mut size, most, |page| Some(page.last.saturating_sub(page.first)));
        changed
    }

    /// Forgets the hours before `oldest`, and companies that were not reached lately.
    fn shorten(&mut self, oldest: u32, now: u64) {
        for page in self.pages.values_mut() {
            page.hours = page.hours.split_off(&oldest);
            page.loads = page.loads.split_off(&oldest);
            page.companies.retain(|_, days| days.1 + DAYS_COUNTED >= day(now) && oldest <= hour(now));
        }
    }

    /// Lets programs share a row until the text is small enough, those with the lowest
    /// number first. Returns whether packed days were among them.
    fn make_room(&mut self, size: &mut usize, most: usize, order: impl Fn(&Page) -> Option<u64>) -> bool {
        if *size <= most && self.pages.len() <= MOST_ROWS {
            return false;
        }
        let mut all: Vec<_> = self.pages.iter().filter(|(key, _)| *key != OTHERS).filter_map(|(key, page)| Some((order(page)?, key.clone()))).collect();
        if all.is_empty() {
            return false;
        }
        all.sort_unstable();
        let mut shared = self.pages.remove(OTHERS);
        // Only sizes are added up. Writing all of it again for a few rows would take minutes.
        *size -= shared.as_ref().map_or(0, |page| page.size(OTHERS));
        let shared = shared.get_or_insert_with(|| Page { name: "Many other programs".into(), first: u64::MAX, ..Page::default() });
        let mut days = years::days(&shared.old).collect();
        let (mut rest, mut packed) = (*size, false);
        for group in all.chunks(20) {
            for (_, key) in group {
                let Some(page) = self.pages.remove(key) else { continue };
                rest -= page.size(key);
                packed |= !page.old.is_empty();
                shared.pour(page, &mut days);
            }
            *size = rest + shared.size(OTHERS);
            if *size <= most && self.pages.len() < MOST_ROWS {
                break;
            }
        }
        shared.old = years::pack(&days);
        self.pages.insert(OTHERS.into(), std::mem::take(shared));
        packed
    }

    fn write_head(&self, out: &mut impl fmt::Write) -> fmt::Result {
        write!(out, "{FIRST_LINE}\nbegan {:x}\nkeep {:x}\n", self.began.unwrap_or_default(), self.keep.unwrap_or_default())?;
        if let Some(shared) = self.shared {
            writeln!(out, "shared {shared:x}")?;
        }
        for (day, counted) in &self.open {
            writeln!(out, "open {day:x} {:x} {:x}{}", counted.minutes, counted.last, if counted.missed { " 1" } else { "" })?;
        }
        Ok(())
    }

    pub fn text(&self) -> String {
        self.written(true)
    }

    fn written(&self, loads: bool) -> String {
        let mut text = String::new();
        let _ = self.write_head(&mut text);
        self.pages.iter().for_each(|(key, page)| _ = page.write(key, loads, &mut text));
        text
    }

    /// How long the main file gets.
    fn size(&self) -> usize {
        let mut head = Length(0);
        let _ = self.write_head(&mut head);
        head.0 + self.pages.iter().map(|(key, page)| page.size(key)).sum::<usize>()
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
                let mut new = Page { path: short(path).into(), name: short(name).into(), ..Page::default() };
                if !older {
                    (new.first, new.last, new.accepted) = (number(parts.next()?)?, number(parts.next()?)?, number(parts.next()?)?);
                }
                parts.next().is_none().then_some(())?;
                (diary.pages.len() < MOST_ROWS).then_some(())?;
                page = Some(diary.pages.entry(short(key).into()).insert_entry(new).into_mut());
            } else if let Some(to) = line.strip_prefix("to\t") {
                let mut parts = to.splitn(3, '\t');
                let mut day = || u32::try_from(number(parts.next()?)?).ok();
                let days = (day()?, day()?);
                page.as_mut()?.companies.insert(parts.next()?.into(), days);
            } else if let Some(shared) = line.strip_prefix("shared ") {
                diary.shared = Some(number(shared)?);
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
            } else if let Some(load) = line.strip_prefix("in ") {
                let mut parts = load.split(' ').map(number);
                let (hour, sent, received) = (parts.next()??, parts.next()??, parts.next()??);
                parts.next().is_none().then_some(())?;
                page.as_mut()?.loads.insert(u32::try_from(hour).ok()?, Day { links: 0, sent, received });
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
            loads: page.loads.range(hour(minute)..).map(|(&hour, &one)| (hour, one)).collect(),
            companies: page.companies.iter().filter(|(_, days)| days.1 >= day(minute)).map(|(name, &days)| (name.clone(), days)).collect(),
            old: Vec::new(),
            ..*page
        };
        Self {
            pages: self.pages.iter().filter(|(_, page)| page.last >= minute).map(|(key, page)| (key.clone(), recent(page))).collect(),
            open: self.open.range(day(minute)..).map(|(&day, &counted)| (day, counted)).collect(),
            ways: self.ways.range(hour(minute)..).map(|(&hour, &ways)| (hour, ways)).collect(),
            repeated: self.repeated.range(day(minute)..).map(|(&day, &bytes)| (day, bytes)).collect(),
            places: Places::default(),
            ..*self
        }
    }

    /// Adds what `since` gave. Everything in it only ever grows, so the larger number is
    /// the newer one, and adding it twice changes nothing.
    fn add(&mut self, recent: Self) {
        self.began = self.began.into_iter().chain(recent.began).min();
        self.shared = self.shared.or(recent.shared);
        self.join_ways(&recent.ways);
        recent.repeated.iter().for_each(|(&day, &bytes)| self.larger_repeated(day, bytes));
        self.places.join(&recent.places);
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
            page.larger_loads(new.loads);
            for (name, days) in new.companies {
                let known = page.companies.entry(name).or_insert(days);
                known.1 = known.1.max(days.1);
            }
        }
    }

    /// Adds a newer history to this one, for the day on which the service takes over. As in
    /// `add`, the larger number counts where both know something.
    pub fn join(&mut self, newer: Self) {
        self.keep = match newer.keep {
            // Only the usual time of a new history. It mustn't shorten an older one.
            Some(USUAL) if self.keep.is_none() && !self.pages.is_empty() => None,
            keep => keep.or(self.keep),
        };
        self.shared = self.shared.max(newer.shared);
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
        self.ways.retain(|&hour, _| hour < end * 24);
        self.repeated.retain(|&day, _| day < end);
        self.places.forget_future(end, now);
        for page in self.pages.values_mut() {
            page.hours.retain(|&hour, _| hour < end * 24);
            page.days.retain(|&day, _| day < end);
            page.loads.retain(|&hour, _| hour < end * 24);
            page.companies.retain(|_, days| days.0 <= days.1 && days.1 < end);
            page.old = years::pack(&years::days(&page.old).filter(|(day, _)| *day < end).collect());
            (page.first, page.last) = (page.first.min(now), page.last.min(now));
        }
        self.began = self.began.map(|began| began.min(now));
    }

    pub fn page(&self, key: &str) -> Option<&Page> {
        self.pages.get(&*short(key))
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
            let shared = || self.pages.get(OTHERS).is_some_and(|page| page.last >= old.last);
            let Some(page) = self.pages.get(&*short(key)) else { return day(old.last) < oldest || shared() };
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
        if let Some(recent) = text(&file.with_extension("recent"), MOST_RECENT_BYTES) {
            diary.add_recent(recent);
        }
        if let Some(days) = read(&file.with_extension("days"), 2 * years::MOST_BYTES) {
            years::unpack(&mut diary.pages, &days);
        }
        if let Some(loads) = read(&file.with_extension("hours"), hours::MOST_BYTES) {
            diary.unpack_hours(&loads);
        }
        if let Some(ways) = read(&file.with_extension("ways"), ways::MOST_BYTES).and_then(|ways| String::from_utf8(ways).ok()) {
            diary.read_ways(&ways);
        }
        diary.load_places(file);
        diary.renamed()
    }

    /// Takes in only the places of a newer file.
    pub fn load_places(&mut self, file: &Path) {
        let file = file.with_extension("places");
        if fs::metadata(&file).is_ok_and(|about| about.len() <= places::MOST_BYTES as u64) {
            if let Ok(places) = fs::read_to_string(file) { self.read_places(&places); }
        }
    }

    /// What was kept, or an empty one and whether a damaged file was set aside.
    pub fn load(file: &Path) -> (Self, bool) {
        let (diary, damaged) = Self::load_as_it_is(file);
        let diary = if damaged { diary } else { diary.or_new(file) };
        // If the files can't be written, the rows keep their names until the next start.
        let new = diary.clone();
        match new.move_rows(file) {
            Some(new) => (new, damaged),
            None => (diary, damaged),
        }
    }

    /// If nothing was ever kept there, it begins with the usual time to keep totals.
    pub fn or_new(mut self, file: &Path) -> Self {
        if ["txt", "days", "recent"].iter().all(|part| matches!(file.with_extension(part).try_exists(), Ok(false))) {
            self.keep = Some(USUAL);
        }
        self
    }

    /// Writes the history with the names that rows have now. It can stop anywhere: `load`
    /// understands the packed days with either name, and does the rest again.
    fn move_rows(mut self, file: &Path) -> Option<Self> {
        self.rename().then_some(())?;
        back_up(file).and_then(|()| self.save_old(file)).and_then(|()| self.save(file)).ok()?;
        Some(self)
    }

    fn load_as_it_is(file: &Path) -> (Self, bool) {
        let (mut diary, damaged) = Self::load_text(file);
        let recent = file.with_extension("recent");
        if fs::metadata(&recent).is_ok_and(|about| about.len() <= MOST_RECENT_BYTES as u64) {
            let text = fs::read_to_string(recent).ok();
            text.as_deref().and_then(Self::parse).into_iter().for_each(|recent| diary.add_recent(recent));
        }
        // Last, because the days can belong to a row that is only among the newest changes.
        let fine = damaged || years::load(&mut diary.pages, &file.with_extension("days"));
        // They are only for pictures of the last days, so without them everything else goes on.
        if fs::metadata(file.with_extension("hours")).is_ok_and(|about| about.len() <= hours::MOST_BYTES as u64) {
            if let Ok(loads) = fs::read(file.with_extension("hours")) { diary.unpack_hours(&loads); }
        }
        if fs::metadata(file.with_extension("ways")).is_ok_and(|about| about.len() <= ways::MOST_BYTES as u64) {
            if let Ok(ways) = fs::read_to_string(file.with_extension("ways")) { diary.read_ways(&ways); }
        }
        diary.load_places(file);
        (diary, damaged || !fine)
    }

    fn load_text(file: &Path) -> (Self, bool) {
        let bytes = match fs::metadata(file) {
            Ok(about) if about.len() <= 2 * MOST_BYTES as u64 => fs::read(file).unwrap_or_default(),
            Ok(_) => Vec::new(),
            Err(_) => return Default::default(),
        };
        match std::str::from_utf8(&bytes).ok().and_then(Self::parse) {
            Some(diary) => (diary, false),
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
        replace(&file.with_extension("hours"), &self.packed_hours(), "hours-new")?;
        replace(&file.with_extension("ways"), self.ways_text().as_bytes(), "ways-new")?;
        replace(&file.with_extension("places"), self.places.text().as_bytes(), "places-new")?;
        replace(file, self.written(false).as_bytes(), "new")?;
        // All of it is in the files now.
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
        for old in ["recent", "recent-new", "txt", "new", "damaged", "days", "days-new", "days-damaged", "before-new", "hours", "hours-new", "ways", "ways-new", "places", "places-new"].into_iter().chain(BACKUP) {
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

/// Copies the files before their rows get other names. A second try after a crash finds the
/// history unchanged, and must not copy packed days that are new already.
fn back_up(file: &Path) -> io::Result<()> {
    let read = |file: &Path| match fs::read(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        other => other,
    };
    let lean = |bytes: Vec<u8>| bytes.split_inclusive(|&b| b == b'\n').filter(|line| !line.starts_with(b"to\t")).collect::<Vec<_>>().concat();
    let [text, days, recent] = BACKUP;
    let now = lean(read(file)?);
    if fs::read(file.with_extension(text)).is_ok_and(|before| before == now) {
        return Ok(());
    }
    replace(&file.with_extension(days), &read(&file.with_extension("days"))?, "before-new")?;
    replace(&file.with_extension(recent), &lean(read(&file.with_extension("recent"))?), "before-new")?;
    replace(&file.with_extension(text), &now, "before-new")
}

/// Deletes the copies, at once or when they are a week old.
pub fn forget_backup(file: &Path, at_once: bool) {
    let old = |file: &Path| fs::metadata(file).and_then(|about| about.modified()).is_ok_and(|then| then.elapsed().map_or(true, |age| age.as_secs() > BACKUP_KEPT));
    if at_once || old(&file.with_extension(BACKUP[0])) {
        BACKUP.iter().for_each(|copy| _ = fs::remove_file(file.with_extension(copy)));
    }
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

    /// As large as a history can be that the service takes in, in this many small rows.
    fn tiny(bytes: usize, rows: usize, first: u64) -> String {
        let mut text = format!("{FIRST_LINE}\nbegan 1\nkeep 0\n");
        for at in 0..rows {
            text += &format!("app\t{at:x}\t\t\t{first:x}\t{NOW:x}\t0\n");
            let mut hour = NOW / 60;
            while text.len() < bytes / rows * at {
                text += &format!("{hour:x} 1\n");
                hour -= 1;
            }
        }
        text
    }

    #[test]
    fn the_worst_history_is_made_smaller_quickly() {
        for (rows, first) in [(60_000, NOW), (MOST_ROWS, NOW), (MOST_ROWS, NOW - 3 * 1440), (2_000, NOW - 9 * 1440)] {
            let text = tiny(4 * MOST_BYTES, rows, first);
            let start = std::time::Instant::now();
            let diary = Diary::parse(&text);
            assert_eq!(diary.is_some(), rows <= MOST_ROWS);
            if let Some(mut diary) = diary {
                diary.forget_future(NOW);
                diary.trim(NOW, MOST_BYTES);
                assert!(diary.text().len() <= MOST_BYTES);
                assert_eq!(diary.size(), diary.text().len());
            }
            assert!(start.elapsed().as_secs_f32() < 3.0, "{rows} rows: {:?}", start.elapsed());
        }
    }

    /// 195 new programs a day, and all of them are back every day.
    #[test]
    fn a_slow_flood_does_not_push_out_what_was_there() {
        let mut diary = Diary::default();
        let long = |name: &str| format!("c:\\program files\\{name}\\{}\\{name}.exe", "a folder with a long name ".repeat(6));
        for day in 0..75 {
            let now = NOW + day * 1440;
            for app in (0..20).filter(|_| day < 62) {
                let key = long(&format!("mine {app}"));
                diary.mark(&key, &key, "Mine", now);
            }
            for app in (0..195).filter(|_| day >= 60) {
                for from in 60..=day {
                    let key = long(&format!("flood {from} {app}"));
                    if from == day || diary.page(&key).is_some() {
                        diary.mark(&key, &key, "Flood", now);
                        diary.count(&key, now, 1 << 40, 1 << 40);
                    }
                }
            }
            diary.trim(now, 700_000);
        }
        assert!(diary.text().len() <= 700_000);
        let mine = diary.apps().filter(|(_, page)| page.name == "Mine").count();
        assert_eq!(mine, 20);
    }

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
        assert!(diary.text().len() <= 200 && diary.apps().count() == 1);
    }

    #[test]
    fn a_flood_of_programs_can_not_wipe_the_history() {
        const DAY: u64 = 24 * 60;
        let mut diary = Diary::default();
        for app in 0..20 {
            let key = format!("c:\\real {app}.exe");
            for day in 0..30 {
                diary.mark(&key, &key, "Real", NOW + day * DAY);
                diary.count(&key, NOW + day * DAY, 10, 100);
            }
        }
        let now = NOW + 29 * DAY;
        diary.trim(now, MOST_BYTES);
        let real = |diary: &Diary| (0..20).map(|app| diary.sums(&format!("c:\\real {app}.exe"), now, 30, 1)).collect::<Vec<_>>();
        let before = real(&diary);
        // Eight days of it, each day more than fit.
        for day in 0..8 {
            for app in 0..2_000 {
                let key = format!("c:\\{}\\{day}-{app}.exe", "x".repeat(900));
                diary.mark(&key, &key, &"n".repeat(900), now + day * DAY);
                diary.count(&key, now + day * DAY, 1, 2);
            }
            diary.trim(now + day * DAY, MOST_BYTES);
            assert!(diary.size() <= MOST_BYTES);
        }
        assert_eq!(real(&diary), before);
        assert!(!diary.page("c:\\real 3.exe").unwrap().hours.is_empty(), "nor the hours of the week");
        assert!(diary.apps().count() <= 8 * MOST_NEW + 21);
        // What was put together still counts.
        let all = diary.apps().map(|(key, _)| key.to_string()).collect::<Vec<_>>();
        let sum: u64 = all.iter().flat_map(|key| diary.sums(key, now + 7 * DAY, 8, 1)).map(|day| day.sent).sum();
        assert_eq!(sum, 8 * 2_000 + 20 * 10);
        assert!(diary.page(OTHERS).is_some());
        assert!(diary.new_since(0).iter().all(|(key, _)| *key != OTHERS));
        assert_eq!(Diary::parse(&diary.text()).unwrap().text(), diary.text());
    }

    #[test]
    fn a_part_brings_its_history_along() {
        let mut diary = Diary::default();
        for (key, bytes) in [("main", 10), ("part", 5)] {
            diary.mark(key, key, key, NOW);
            diary.count(key, NOW, bytes, 0);
            diary.reach(key, key, NOW);
        }
        assert!(!diary.unite("part", "missing") && !diary.unite("main", "main"));
        assert!(diary.unite("part", "main") && !diary.unite("part", "main"));
        assert_eq!((diary.today("main", NOW).sent, diary.apps().count(), diary.pages["main"].companies.len()), (15, 1, 2));
    }

    #[test]
    fn too_many_at_once_make_room_from_the_newest_on() {
        const DAY: u64 = 24 * 60;
        let mut diary = Diary::default();
        for app in 0..100 {
            // Every second one was there on two days.
            diary.mark(&format!("app {app:03}"), "C:\\x.exe", "X", NOW + app);
            diary.mark(&format!("app {:03}", app & !1), "C:\\x.exe", "X", NOW + DAY + app);
        }
        diary.trim(NOW + DAY + 100, 6_000);
        let left: Vec<_> = diary.apps().map(|(key, _)| key.to_string()).collect();
        assert!(diary.text().len() <= 6_000 && left.contains(&OTHERS.to_string()));
        assert_eq!(left.iter().filter(|key| *key != OTHERS && key[4..].parse::<u32>().unwrap() % 2 == 0).count(), 50, "{left:?}");
        diary.trim(NOW + DAY + 100, 100);
        assert!(diary.page(OTHERS).is_some(), "never everything");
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
    fn a_new_history_keeps_three_months_and_an_older_one_all_it_has() {
        let folder = std::env::temp_dir().join(format!("alefwall-keep-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("history.txt");
        assert_eq!(Diary::load(&file).0.keep(), 92);
        assert_eq!(Diary::load_only(&file).keep(), 366, "only a look, and nothing is known");
        // One from before, in which nobody chose.
        let mut old = Diary::default();
        for back in [0, 200, 300] {
            old.mark("a", "", "A", NOW - back * 24 * 60);
            old.count("a", NOW - back * 24 * 60, 5, 50);
        }
        old.save(&file).unwrap();
        assert_eq!(Diary::load(&file).0.keep(), 366);
        // A new one of the service that takes it over, and one with a choice.
        for (newer, keep) in [(Some(92), 366), (Some(8), 8), (None, 366)] {
            let mut joined = old.clone();
            joined.join(Diary { keep: newer, ..Diary::default() });
            assert_eq!(joined.keep(), keep, "{newer:?}");
        }
        let mut chosen = Diary { keep: Some(366), ..old.clone() };
        chosen.join(Diary { keep: Some(92), ..Diary::default() });
        assert_eq!(chosen.keep(), 92);
        // What is left without its main part isn't new.
        fs::remove_file(&file).unwrap();
        fs::write(file.with_extension("days"), "x").unwrap();
        assert_eq!(Diary::load(&file).0.keep(), 366);
        let _ = fs::remove_dir_all(&folder);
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
        assert_eq!(Diary::load(&file), (Diary { keep: Some(USUAL), ..Diary::default() }, false));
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

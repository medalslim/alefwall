//! Totals for each app and day, up to a year back: connections, and bytes if they were
//! counted. Packed, so that a year of many apps stays small, and in a file of its own that
//! is written once a day at most.

use std::{collections::BTreeMap, fs, path::Path};

use crate::diary::{Day, Page};

/// All packed days together never get larger than this. The oldest make room.
pub const MOST_BYTES: usize = 2 * 1024 * 1024;
const MARK: &[u8] = b"alefwall days 1\n";

fn put(mut number: u64, to: &mut Vec<u8>) {
    while number > 0x7f {
        to.push(number as u8 | 0x80);
        number >>= 7;
    }
    to.push(number as u8);
}

fn take(from: &mut &[u8]) -> Option<u64> {
    let mut number = 0;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = from.split_first()?;
        *from = rest;
        number |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(number);
        }
    }
    None
}

/// Each day as the days since the one before, and its three numbers.
pub fn pack(days: &BTreeMap<u32, Day>) -> Vec<u8> {
    let (mut packed, mut before) = (Vec::new(), 0);
    for (&day, one) in days {
        for number in [u64::from(day - before), one.links, one.sent, one.received] {
            put(number, &mut packed);
        }
        before = day;
    }
    packed.shrink_to_fit();
    packed
}

/// The days again, oldest first. Ends early if they are damaged.
pub fn days(mut packed: &[u8]) -> impl Iterator<Item = (u32, Day)> {
    let mut before = 0u32;
    std::iter::from_fn(move || {
        let mut next = || take(&mut packed);
        before = before.checked_add(u32::try_from(next()?).ok()?)?;
        Some((before, Day { links: next()?, sent: next()?, received: next()? }))
    })
}

/// FNV-1a. It finds damage, not forgery.
pub(crate) fn sum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |sum, &byte| (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3))
}

pub fn bytes(pages: &BTreeMap<String, Page>) -> Vec<u8> {
    write(pages.iter().filter(|(_, page)| !page.old.is_empty()).map(|(key, page)| (key.as_str(), page.old.as_slice())))
}

/// Keys and what was packed for them, as a file.
pub(crate) fn write<'a>(all: impl Iterator<Item = (&'a str, &'a [u8])>) -> Vec<u8> {
    let mut out = MARK.to_vec();
    for (key, packed) in all {
        for part in [key.as_bytes(), packed] {
            put(part.len() as u64, &mut out);
            out.extend(part);
        }
    }
    out.extend(sum(&out).to_le_bytes());
    out
}

pub(crate) fn parse(bytes: &[u8]) -> Option<BTreeMap<String, Vec<u8>>> {
    let (body, end) = bytes.split_last_chunk::<8>()?;
    (sum(body) == u64::from_le_bytes(*end)).then_some(())?;
    let mut rest = body.strip_prefix(MARK)?;
    let mut all = BTreeMap::new();
    while !rest.is_empty() {
        let mut part = || {
            let length = usize::try_from(take(&mut rest)?).ok()?;
            let (part, after) = rest.split_at_checked(length)?;
            rest = after;
            Some(part)
        };
        all.insert(std::str::from_utf8(part()?).ok()?.to_string(), part()?.to_vec());
    }
    Some(all)
}

/// Gives the packed days to their apps. A damaged file is set aside, and then this is false.
pub fn load(pages: &mut BTreeMap<String, Page>, file: &Path) -> bool {
    let bytes = match fs::metadata(file) {
        Ok(about) if about.len() <= 2 * MOST_BYTES as u64 => fs::read(file).unwrap_or_default(),
        Ok(_) => Vec::new(),
        Err(_) => return true,
    };
    let whole = unpack(pages, &bytes);
    if !whole {
        let _ = fs::rename(file, file.with_extension("days-damaged"));
    }
    whole
}

pub fn unpack(pages: &mut BTreeMap<String, Page>, bytes: &[u8]) -> bool {
    let Some(all) = parse(bytes) else { return false };
    let mut left = Vec::new();
    for (key, old) in all {
        match pages.get_mut(&*crate::diary::short(&key)) {
            Some(page) => page.old = old,
            None => left.push((key, old)),
        }
    }
    // The power went while rows got other names: the days have the new ones already.
    if !left.is_empty() {
        let new: BTreeMap<_, _> = pages.iter().filter_map(|(key, page)| Some((page.new_key(key)?, key.clone()))).collect();
        for (key, old) in left {
            let Some(page) = new.get(&key).and_then(|key| pages.get_mut(key)) else { continue };
            let mut sum: BTreeMap<u32, Day> = days(&page.old).collect();
            days(&old).for_each(|(day, one)| sum.entry(day).or_default().add(one));
            page.old = pack(&sum);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diary::{Diary, KEEP, MOST_BYTES as MOST_TEXT};
    use std::time::Instant;

    const DAY: u64 = 1440;
    const NOW: u64 = 155_000 * DAY + 700;

    /// `apps` apps, each online on most days of the last year, except in one month in which
    /// Alefwall was closed. Bytes are counted in the last 100 days.
    fn year(apps: u64) -> Diary {
        let mut diary = Diary::default();
        for back in (0..366).rev().filter(|back| !(200..230).contains(back)) {
            let now = NOW - back * DAY;
            diary.open(now, back < 100);
            for app in (0..apps).filter(|app| !(back * 7 + app * 13).is_multiple_of(5)) {
                let key = format!("c:\\program files\\some maker {app}\\an app of usual length {app}.exe");
                diary.mark(&key, &key, &format!("An app of usual length {app}"), now);
                diary.connect(&key, now, 20 + app as usize, 0);
                if back < 100 {
                    diary.count(&key, now, 1_000_003 * (app + 1), 90_000_007 * (app + 1));
                }
            }
            diary.trim(now, MOST_TEXT);
        }
        diary
    }

    #[test]
    fn a_year_of_200_apps_stays_small() {
        let diary = year(200);
        let folder = std::env::temp_dir().join(format!("alefwall-years-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("history.txt");
        let begin = Instant::now();
        diary.save_old(&file).unwrap();
        diary.save(&file).unwrap();
        let saved = begin.elapsed();
        let begin = Instant::now();
        let (loaded, damaged) = Diary::load(&file);
        let read = begin.elapsed();
        assert!(!damaged);
        assert!(loaded == diary, "comes back whole");
        let begin = Instant::now();
        for (key, _) in loaded.apps() {
            assert_eq!(loaded.sums(key, NOW, 53, 7).len(), 53);
            assert_eq!(loaded.sums(key, NOW, 30, 1).len(), 30);
        }
        let asked = begin.elapsed();
        let size = |end| fs::metadata(file.with_extension(end)).unwrap().len();
        println!("a year of 200 apps: {} bytes packed, {} bytes of text, saved in {saved:?}, read in {read:?}, all apps asked in {asked:?}", size("days"), size("txt"));
        assert!(size("days") < 1_000_000 && size("txt") < 200_000);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn closed_days_are_not_zero() {
        let diary = year(3);
        let recorded = diary.recorded(NOW, 366, 1, false);
        assert_eq!(recorded.iter().filter(|r| !**r).count(), 30);
        assert!(!recorded[365 - 210] && recorded[365] && recorded[0]);
        assert_eq!(diary.recorded(NOW, 366, 1, true).iter().filter(|r| **r).count(), 100);
        let key = diary.apps().next().unwrap().0.to_string();
        let days = diary.sums(&key, NOW, 366, 1);
        assert_eq!((days[365 - 1].links, days[365 - 1].sent, days[365 - 210].links), (20, 1_000_003, 0));
        let weeks = diary.sums(&key, NOW, 53, 7);
        assert_eq!(weeks.iter().map(|w| w.links).sum::<u64>(), days.iter().map(|d| d.links).sum::<u64>());
    }

    #[test]
    fn keeping_less_deletes_the_rest() {
        let mut diary = year(3);
        for keep in [KEEP[1], KEEP[0]] {
            diary.set_keep(keep);
            assert!(diary.trim(NOW, MOST_TEXT));
            assert_eq!(diary.recorded(NOW, 400, 1, false).iter().filter(|r| **r).count(), keep as usize);
            let key = diary.apps().next().unwrap().0.to_string();
            assert!(diary.sums(&key, NOW, 400, 1)[..400 - keep as usize].iter().all(|day| *day == Day::default()));
            assert_eq!(Diary::parse(&diary.text()).unwrap().keep(), keep);
        }
        assert!(diary.apps().all(|(_, page)| page.old.is_empty()));
        diary.clear();
        assert_eq!((diary.apps().count(), diary.keep()), (0, 8));
    }

    #[test]
    fn a_crash_between_the_two_files_changes_nothing() {
        let folder = std::env::temp_dir().join(format!("alefwall-years-crash-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("history.txt");
        let mut diary = year(3);
        diary.save_old(&file).unwrap();
        diary.save(&file).unwrap();
        let before: Vec<_> = diary.sums(diary.apps().next().unwrap().0, NOW, 366, 1);
        // The next day the packed file is written, and then the power goes.
        assert!(diary.trim(NOW + DAY, MOST_TEXT));
        diary.save_old(&file).unwrap();
        fs::write(file.with_extension("new"), "alef").unwrap();
        let (mut loaded, damaged) = Diary::load(&file);
        assert!(!damaged);
        let key = loaded.apps().next().unwrap().0.to_string();
        // The very oldest day has gone, and nothing is there twice.
        assert_eq!(loaded.sums(&key, NOW, 366, 1)[1..], before[1..]);
        loaded.trim(NOW + DAY, MOST_TEXT);
        assert_eq!(loaded.sums(&key, NOW, 366, 1)[1..], before[1..]);
        // A damaged file of old days costs only those.
        let mut bytes = fs::read(file.with_extension("days")).unwrap();
        bytes[60] ^= 1;
        fs::write(file.with_extension("days"), bytes).unwrap();
        let (loaded, damaged) = Diary::load(&file);
        assert!(damaged && loaded.apps().count() == 3 && file.with_extension("days-damaged").exists());
        diary.delete(&file).unwrap();
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0, "every copy is gone");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_size_has_a_hard_limit() {
        let mut diary = Diary::default();
        for app in 0..600u64 {
            let key = format!("{app}");
            diary.mark(&key, &key, &key, NOW);
        }
        for back in (0..366).rev() {
            for app in 0..600 {
                diary.count(&format!("{app}"), NOW - back * DAY, u64::MAX / 2, u64::MAX / 2);
            }
        }
        diary.trim(NOW, MOST_TEXT);
        assert!(diary.apps().map(|(_, page)| page.old.len()).sum::<usize>() <= MOST_BYTES);
        assert!(diary.apps().all(|(_, page)| !page.old.is_empty()));
    }

    #[test]
    fn nonsense_is_never_taken() {
        let mut page = Page::default();
        page.old = pack(&BTreeMap::from([(5, Day { links: 1, sent: 2, received: 3 })]));
        let good = bytes(&BTreeMap::from([("a".into(), page)]));
        assert_eq!(days(&parse(&good).unwrap()["a"]).collect::<Vec<_>>(), [(5, Day { links: 1, sent: 2, received: 3 })]);
        for length in 0..good.len() {
            assert_eq!(parse(&good[..length]), None);
        }
        for at in 0..good.len() {
            let mut bad = good.clone();
            bad[at] ^= 0x41;
            assert_eq!(parse(&bad), None);
        }
        assert_eq!(days(&[0xff; 40]).count(), 0);
    }
}

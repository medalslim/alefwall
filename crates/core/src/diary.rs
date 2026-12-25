//! In which minutes each app was online, for a week, in one small file on this PC. No
//! addresses, sites or amounts are kept.

use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::Path,
};

/// The file never gets larger than this. The oldest hours make room.
pub const MOST_BYTES: usize = 1024 * 1024;
/// A week, and the day that is not over yet.
const HOURS_KEPT: u32 = 8 * 24;
const FIRST_LINE: &str = "alefwall history 1";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub path: String,
    pub name: String,
    /// The hour, counted from any fixed start, and one bit for each of its minutes.
    hours: BTreeMap<u32, u64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Diary(BTreeMap<String, Page>);

fn hour(minute: u64) -> u32 {
    (minute / 60) as u32
}

impl Diary {
    /// Notes that an app was online in this minute. Returns whether that was new.
    pub fn mark(&mut self, key: &str, path: &str, name: &str, minute: u64) -> bool {
        if [key, path, name].iter().any(|text| text.contains(['\t', '\n', '\r'])) {
            return false;
        }
        let page = self.0.entry(key.into()).or_default();
        (page.path != path).then(|| page.path = path.into());
        (page.name != name).then(|| page.name = name.into());
        let bits = page.hours.entry(hour(minute)).or_default();
        let before = *bits;
        *bits |= 1 << (minute % 60);
        *bits != before
    }

    pub fn apps(&self) -> impl Iterator<Item = (&str, &Page)> {
        self.0.iter().map(|(key, page)| (key.as_str(), page))
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Minutes online from one hour up to, but not including, another.
    pub fn minutes(&self, key: &str, from: u32, to: u32) -> u32 {
        let hours = self.0.get(key).map(|page| page.hours.range(from..to.max(from)));
        hours.into_iter().flatten().map(|(_, bits)| bits.count_ones()).sum()
    }

    pub fn online_in(&self, key: &str, minute: u64) -> bool {
        let bits = self.0.get(key).and_then(|page| page.hours.get(&hour(minute)));
        bits.is_some_and(|bits| bits >> (minute % 60) & 1 == 1)
    }

    /// Forgets what is too old, and more if the file would be too large.
    pub fn trim(&mut self, now: u64, most: usize) {
        let mut oldest = hour(now).saturating_sub(HOURS_KEPT - 1);
        loop {
            self.0.retain(|_, page| {
                page.hours = page.hours.split_off(&oldest);
                !page.hours.is_empty()
            });
            if self.0.is_empty() || self.text().len() <= most {
                return;
            }
            oldest += 6;
        }
    }

    pub fn text(&self) -> String {
        let mut text = format!("{FIRST_LINE}\n");
        for (key, page) in &self.0 {
            text += &format!("app\t{key}\t{}\t{}\n", page.path, page.name);
            for (hour, bits) in &page.hours {
                text += &format!("{hour:x} {bits:x}\n");
            }
        }
        text
    }

    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        (lines.next()? == FIRST_LINE).then_some(())?;
        let mut diary = Self::default();
        let mut page = None;
        for line in lines {
            if let Some(app) = line.strip_prefix("app\t") {
                let mut parts = app.split('\t');
                let (key, path, name) = (parts.next()?, parts.next()?, parts.next()?);
                parts.next().is_none().then_some(())?;
                let new = Page { path: path.into(), name: name.into(), ..Page::default() };
                page = Some(diary.0.entry(key.into()).insert_entry(new).into_mut());
            } else {
                let (hour, bits) = line.split_once(' ')?;
                let bits = u64::from_str_radix(bits, 16).ok()?;
                (bits < 1 << 60).then_some(())?;
                page.as_mut()?.hours.insert(u32::from_str_radix(hour, 16).ok()?, bits);
            }
        }
        Some(diary)
    }

    /// What was kept, or an empty one and whether a damaged file was set aside.
    pub fn load(file: &Path) -> (Self, bool) {
        let bytes = match fs::metadata(file) {
            Ok(about) if about.len() <= 2 * MOST_BYTES as u64 => fs::read(file).unwrap_or_default(),
            Ok(_) => Vec::new(),
            Err(_) => return Default::default(),
        };
        match std::str::from_utf8(&bytes).ok().and_then(Self::parse) {
            Some(diary) => (diary, false),
            None => {
                let _ = fs::rename(file, file.with_extension("damaged"));
                (Self::default(), true)
            }
        }
    }

    /// Writes a new file completely before it replaces the old one.
    pub fn save(&self, file: &Path) -> io::Result<()> {
        let new = file.with_extension("new");
        let mut out = fs::File::create(&new)?;
        out.write_all(self.text().as_bytes())?;
        out.sync_all()?;
        drop(out);
        fs::rename(new, file)
    }

    /// Deletes everything, in memory and on disk, with every older copy.
    pub fn delete(&mut self, file: &Path) -> io::Result<()> {
        self.clear();
        for old in [file.into(), file.with_extension("new"), file.with_extension("damaged")] {
            match fs::remove_file(old) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }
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
        assert_eq!(diary.apps().count(), 0);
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

        fs::write(&file, "alefwall history 1\nnonsense").unwrap();
        assert_eq!(Diary::load(&file), (Diary::default(), true));
        diary.save(&file).unwrap();
        diary.delete(&file).unwrap();
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        assert_eq!(diary, Diary::default());
        fs::remove_dir(folder).unwrap();
    }
}

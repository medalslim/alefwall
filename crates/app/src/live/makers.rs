//! Who made earlier versions of an app. An update deletes the old file, and then nobody can
//! check it any more, so its publisher is remembered while its history is there.

use std::{collections::BTreeMap, fs, io::Write, path::{Path, PathBuf}};

const FILE: &str = "makers.txt";
const NEW: &str = "makers.new";
const MOST: usize = 2_000;

#[derive(Default)]
pub struct Makers {
    known: BTreeMap<String, String>,
    file: Option<PathBuf>,
    changed: bool,
}

impl Makers {
    pub fn open(folder: &Path) -> Self {
        let file = folder.join(FILE);
        let bytes = fs::metadata(&file).ok().filter(|about| about.len() < 1024 * 1024).and_then(|_| fs::read(&file).ok()).unwrap_or_default();
        let lines = String::from_utf8_lossy(&bytes).lines().take(MOST).filter_map(|line| line.split_once('\t').map(|(key, maker)| (key.into(), maker.into()))).collect();
        Self { known: lines, file: Some(file), changed: false }
    }

    pub fn of(&self, key: &str) -> Option<&str> {
        self.known.get(key).map(String::as_str)
    }

    /// Notes what a signature says now. Without a valid one, the publisher is forgotten.
    pub fn note(&mut self, key: &str, maker: Option<&str>) {
        if self.of(key) == maker || maker.is_some_and(|maker| [key, maker].iter().any(|text| text.contains(['\t', '\n', '\r']))) {
            return;
        }
        self.changed = true;
        match maker {
            Some(maker) if self.known.len() < MOST => _ = self.known.insert(key.into(), maker.into()),
            _ => _ = self.known.remove(key),
        }
    }

    /// Keeps only programs that still have a history, and writes the file if anything changed.
    pub fn tidy(&mut self, stays: impl Fn(&str) -> bool) {
        let before = self.known.len();
        self.known.retain(|key, _| stays(key));
        self.changed |= self.known.len() != before;
        if let Some(file) = self.file.as_ref().filter(|_| self.changed) {
            let text: String = self.known.iter().map(|(key, maker)| format!("{key}\t{maker}\n")).collect();
            let new = file.with_file_name(NEW);
            let write = || {
                let mut out = fs::File::create(&new)?;
                out.write_all(text.as_bytes())?;
                out.sync_all()?;
                drop(out);
                fs::rename(&new, file)
            };
            // If it can't be saved, it still holds until the window closes.
            let _ = write();
        }
        self.changed = false;
    }
}

/// Goes together with the history.
pub fn forget(folder: &Path) {
    [FILE, NEW].iter().for_each(|file| _ = fs::remove_file(folder.join(file)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_only_while_there_is_a_history() {
        let folder = std::env::temp_dir().join(format!("alefwall-makers-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let mut makers = Makers::open(&folder);
        makers.note("a", Some("Maker"));
        makers.note("b", Some("Some\tbody"));
        makers.note("c", Some("Other"));
        makers.note("c", None);
        makers.tidy(|_| true);
        let mut makers = Makers::open(&folder);
        assert_eq!((makers.of("a"), makers.of("b"), makers.of("c")), (Some("Maker"), None, None));
        makers.tidy(|_| false);
        assert_eq!(Makers::open(&folder).of("a"), None);
        fs::write(folder.join(FILE), b"\xff\xfe\nnothing\na\tMaker\n").unwrap();
        assert_eq!(Makers::open(&folder).known.len(), 1);
        forget(&folder);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        fs::remove_dir_all(folder).unwrap();
    }
}

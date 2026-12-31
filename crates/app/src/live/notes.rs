//! What is worth a look on the Apps page: a program without a valid signature that is new
//! and sent more than a little, one whose path looks like another, and an app that sent far more than it usually does. All of
//! it comes from the history, so it is there again after a restart, for eight days.

use std::{collections::{BTreeMap, BTreeSet, HashSet}, fs, io::Write, path::{Path, PathBuf}, sync::{Arc, Mutex}};

use alefwall_core::{diary::Diary, exact::ODD, programs::small, verified::Signature};
use alefwall_watch::apps::{LOST, SERVICES, WINDOWS_ITSELF};
use alefwall_core::diary::OTHERS;

use super::unusual;
use crate::{book::{App, Note, What}, when};

/// What a new program without a valid signature may send before it is worth a look. Looking
/// for updates and saying hello stays far below this.
pub const LITTLE: u64 = 5_000_000;
/// Days that a note stays, with today.
const DAYS: u64 = 8;

const FILE: &str = "fine.txt";
const NEW: &str = "fine.new";
const MOST: usize = 500;

/// Files of which this person said that they are fine. Each is one exact file, known by its
/// fingerprint. It is never taken for a signature.
#[derive(Default)]
pub struct Fine {
    known: BTreeMap<String, Known>,
    file: Option<PathBuf>,
}

/// The fingerprint, and the ports that were open to others when the person said so.
#[derive(Default)]
struct Known {
    print: String,
    ports: BTreeSet<String>,
}

pub type SharedFine = Arc<Mutex<Fine>>;

impl Fine {
    pub fn open(folder: &Path) -> Self {
        let file = folder.join(FILE);
        let bytes = fs::metadata(&file).ok().filter(|about| about.len() < 1024 * 1024).and_then(|_| fs::read(&file).ok()).unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes);
        let lines = text.lines().take(MOST).filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let (print, key, ports) = (parts.next()?, parts.next()?, parts.next().unwrap_or_default());
            Some((key.into(), Known { print: print.into(), ports: ports.split(',').filter(|port| !port.is_empty()).map(String::from).collect() }))
        });
        Self { known: lines.collect(), file: Some(file) }
    }

    /// Whether it is about this very file. One without a fingerprint is never known.
    pub fn has(&self, key: &str, print: &str) -> bool {
        !print.is_empty() && self.known.get(key).is_some_and(|known| known.print == print)
    }

    /// The same, and it had all these ports open then.
    pub fn covers(&self, key: &str, print: &str, ports: &BTreeSet<String>) -> bool {
        self.has(key, print) && self.known[key].ports.is_superset(ports)
    }

    /// Whether the person said that one app may be opened by the other, and so skip the VPN.
    pub fn knows_opener(&self, key: &str, by: &str) -> bool {
        self.has(&pair(key, by), OPENED)
    }

    pub fn set_opener(&mut self, key: &str, by: &str) {
        self.set(&pair(key, by), OPENED, &BTreeSet::new(), true);
    }

    /// Says that the file is fine, or takes it back.
    pub fn set(&mut self, key: &str, print: &str, ports: &BTreeSet<String>, fine: bool) {
        let mut ports = ports.clone();
        if let Some(old) = self.known.remove(key).filter(|old| old.print == print) {
            ports.extend(old.ports);
        }
        if fine && !print.is_empty() && self.known.len() < MOST && !key.contains(['\t', '\n', '\r']) {
            self.known.insert(key.into(), Known { print: print.into(), ports });
        }
        let Some(file) = &self.file else { return };
        let text: String = self.known.iter().map(|(key, known)| format!("{}\t{key}\t{}\n", known.print, known.ports.iter().map(String::as_str).collect::<Vec<_>>().join(","))).collect();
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

    /// Goes together with the history.
    pub fn forget(&mut self) {
        self.known.clear();
        let gone = |file: &PathBuf| [FILE, NEW].iter().for_each(|name| _ = fs::remove_file(file.with_file_name(name)));
        self.file.iter().for_each(gone);
    }
}

/// Stands where the fingerprint of a file would be.
const OPENED: &str = "opened";

/// No path has this sign in it.
fn pair(key: &str, by: &str) -> String {
    format!("{key}|{}", small(by))
}

/// The notes of the last days, the newest first, at most one of each kind for an app.
pub fn notes(diary: &Diary, apps: &[App], order: &[usize], now: u64, fine: &Fine) -> Vec<Note> {
    let midnight = now - now % 1440;
    let from = midnight.saturating_sub((DAYS - 1) * 1440);
    // Nothing of the first day, when every program is new.
    let new: HashSet<&str> = diary.new_since(from).into_iter().map(|(key, _)| key).collect();
    let mut notes = Vec::new();
    for &at in order {
        let app = &apps[at];
        // Of each day as it was when it ended.
        let ends = (0..DAYS).map(|back| if back == 0 { now } else { (midnight + 1439).saturating_sub(back * 1440) });
        if let Some((end, found)) = ends.filter_map(|end| Some((end, unusual(diary, &app.key, end, now, app.group)?))).next() {
            let hour = diary.top_hour(&app.key, (end / 1440) as u32).map_or(end / 60, u64::from);
            notes.push(Note { app: at, minute: hour * 60, what: What::Uploads(found.days), title: "Sent more than usual".into(), words: found.words });
        }
        let unproven = matches!(app.signature, Signature::None | Signature::Bad);
        let program = ![WINDOWS_ITSELF, SERVICES, LOST, OTHERS].contains(&&*app.key);
        if app.odd && let Some(page) = diary.page(&app.key).filter(|page| page.last() >= from) {
            let words = format!("{ODD} It was last online {}.", when::on(page.last(), now));
            notes.push(Note { app: at, minute: page.first.max(from), what: What::Odd, title: "Its path looks like another one".into(), words });
            continue;
        }
        if !(unproven && program && new.contains(&*app.key)) || fine.has(&app.key, &app.print) {
            continue;
        }
        let sent = diary.sums(&app.key, now, DAYS as usize, 1).iter().map(|day| day.sent).fold(0, u64::saturating_add);
        if sent >= LITTLE && let Some(page) = diary.page(&app.key) {
            let why = if app.signature == Signature::Bad { "Its signature isn't valid" } else { "It has no signature" };
            let amount = crate::bars::bytes(sent).replace(' ', "\u{a0}");
            let words = format!("{why}, so nobody can say who made it. It was online for the first time {} and has sent {amount}.", when::on(page.first, now));
            notes.push(Note { app: at, minute: page.first, what: What::New, title: "New, maker not known".into(), words });
        }
    }
    notes.sort_by_key(|note| std::cmp::Reverse(note.minute));
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 155_592 * 1440 + 900;
    const DAY: u64 = 1440;

    fn app(key: &str, signature: Signature) -> App {
        App { key: key.into(), name: key.into(), signature, print: "a".repeat(64), ..crate::sample::first().apps[0].clone() }
    }

    fn count(diary: &mut Diary, key: &str, minute: u64, sent: u64) {
        diary.mark(key, key, key, minute);
        diary.count(key, minute, sent, 100);
    }

    #[test]
    fn a_new_unsigned_program_is_noted_once_it_sent_more_than_a_little() {
        let apps = [app("new", Signature::None), app("old", Signature::None), app("signed", Signature::Valid("Maker".into())), app("small", Signature::Bad)];
        let mut diary = Diary::default();
        count(&mut diary, "old", NOW - 20 * DAY, 90_000_000);
        count(&mut diary, "new", NOW - 2 * DAY, LITTLE / 2);
        count(&mut diary, "signed", NOW - 2 * DAY, 90_000_000);
        count(&mut diary, "small", NOW - 2 * DAY, 300_000);
        let of = |diary: &Diary, now, fine: &Fine| notes(diary, &apps, &[0, 1, 2, 3], now, fine);
        assert!(of(&diary, NOW, &Fine::default()).is_empty());
        count(&mut diary, "new", NOW, LITTLE);
        let found = of(&diary, NOW, &Fine::default());
        assert_eq!(found.iter().map(|note| (note.app, note.minute, note.what.clone())).collect::<Vec<_>>(), [(0, NOW - 2 * DAY, What::New)]);
        assert!(found[0].words.starts_with("It has no signature") && found[0].words.contains("on Tuesday"), "{}", found[0].words);
        assert!(of(&diary, NOW + 6 * DAY, &Fine::default()).is_empty(), "gone after eight days");
        // Fine is this file only, and no other one in its place.
        let mut fine = Fine::default();
        fine.set("new", &apps[0].print, &BTreeSet::new(), true);
        assert!(of(&diary, NOW, &fine).is_empty());
        let mut changed = apps.clone();
        changed[0].print = "b".repeat(64);
        assert_eq!(notes(&diary, &changed, &[0], NOW, &fine).len(), 1);
        fine.set("new", &apps[0].print, &BTreeSet::new(), false);
        assert_eq!(of(&diary, NOW, &fine).len(), 1);
    }

    /// Whatever it sent, and from the first day on.
    #[test]
    fn a_path_that_looks_like_another_is_noted() {
        let mut diary = Diary::default();
        count(&mut diary, "c:\\windows.\\a.exe", NOW, 1);
        let odd = App { odd: true, print: String::new(), ..app("c:\\windows.\\a.exe", Signature::Unknown) };
        let found = |now| notes(&diary, std::slice::from_ref(&odd), &[0], now, &Fine::default());
        assert_eq!(found(NOW).iter().map(|note| (&note.what, &*note.words)).collect::<Vec<_>>(), [(&What::Odd, &*format!("{ODD} It was last online today."))]);
        assert_eq!((found(NOW + 7 * DAY).len(), found(NOW + 8 * DAY).len()), (1, 0), "gone after eight days");
    }

    #[test]
    fn nothing_on_the_first_day() {
        let mut diary = Diary::default();
        count(&mut diary, "a", NOW - 600, 1);
        count(&mut diary, "new", NOW, 900_000_000);
        assert!(notes(&diary, &[app("new", Signature::None)], &[0], NOW, &Fine::default()).is_empty());
    }

    #[test]
    fn a_large_upload_is_still_there_the_next_day() {
        let mut diary = Diary::default();
        for back in (0..12).rev() {
            for hour in 0..10 {
                let sent = if back == 1 && hour == 4 { 3_000_000_000 } else { 2_000_000 };
                count(&mut diary, "tool", NOW - 600 + hour * 60 - back * DAY, sent);
            }
        }
        let apps = [app("tool", Signature::Valid("Maker".into()))];
        let found = notes(&diary, &apps, &[0], NOW, &Fine::default());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].minute, (NOW - 600 + 240 - DAY) / 60 * 60, "the hour of the upload");
        assert!(found[0].words.contains("sent yesterday"), "{}", found[0].words);
        // "This is fine" makes it normal.
        diary.accept("tool", diary.most_sent("tool", NOW));
        assert!(notes(&diary, &apps, &[0], NOW, &Fine::default()).is_empty());
    }

    #[test]
    fn what_is_fine_is_kept_until_the_history_goes() {
        let folder = std::env::temp_dir().join(format!("alefwall-fine-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (key, print) = ("c:\\ü\\a.exe", "a".repeat(64));
        let ports = |all: &[&str]| -> BTreeSet<String> { all.iter().map(|port| port.to_string()).collect() };
        Fine::open(&folder).set(key, &print, &ports(&["t80", "u+"]), true);
        let mut again = Fine::open(&folder);
        assert!(again.has(key, &print) && again.covers(key, &print, &ports(&["t80"])));
        assert!(!again.covers(key, &print, &ports(&["t80", "t81"])), "a new port");
        assert!(!again.has(key, &"b".repeat(64)), "another file");
        // Said again for the notes, it keeps the ports.
        again.set(key, &print, &BTreeSet::new(), true);
        assert!(again.covers(key, &print, &ports(&["t80", "u+"])));
        assert!(!again.knows_opener(key, "C:\\Bot.exe"));
        again.set_opener(key, "C:\\Bot.exe");
        let there = Fine::open(&folder);
        assert!(there.knows_opener(key, "c:\\bot.EXE") && !there.knows_opener(key, "C:\\b.exe") && !there.knows_opener("c:\\b.exe", "C:\\Bot.exe") && there.has(key, &print));
        again.set("no print", "", &BTreeSet::new(), true);
        assert!(!again.has("no print", ""));
        again.forget();
        assert!(!again.has(key, &print) && !Fine::open(&folder).has(key, &print));
        fs::remove_dir_all(folder).unwrap();
    }
}

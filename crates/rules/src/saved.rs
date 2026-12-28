//! Keeps the rules in a file, with a copy of the version before. A file that can't be read
//! never blocks anything: Alefwall is then off, and says so.

use std::{fs, io::{self, Read, Write}, path::{Path, PathBuf}, thread, time::Duration};

use serde::{Deserialize, Serialize};

use crate::{Action, Essential, MOST_RULES, Mode, Rule, Rules, Shield};

/// The second has the privacy shield. Without one the first is written, which 0.10.0 can read.
const VERSION: u32 = 2;
/// Room for the most rules with the longest names and paths.
const MOST_BYTES: u64 = 16 * 1024 * 1024;
const TRIES: u32 = 5;
const AGAIN: Duration = Duration::from_millis(200);

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Page<R> {
    alefwall_rules: u32,
    mode: Mode,
    #[serde(default, skip_serializing_if = "is_off")]
    shield: Shield,
    rules: R,
}

fn is_off(shield: &Shield) -> bool {
    shield.is_off()
}

/// Only the number, so that a file from a later version is told from a damaged one.
#[derive(Deserialize)]
struct Number {
    alefwall_rules: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The version before was used instead. The person should look at the rules.
    Older,
    /// Neither is whole. The rules that can still be read are used.
    Part,
    /// Neither could be read, so there are no rules.
    Lost,
    /// A later Alefwall wrote it. It is left as it is, and must not be saved over.
    Newer,
}

#[derive(Debug)]
pub struct Loaded {
    pub rules: Rules,
    pub trouble: Option<Trouble>,
}

enum Problem {
    None,
    Newer,
    Damaged,
    /// It may be whole, but Windows doesn't give it.
    Unreadable,
}

fn beside(file: &Path, end: &str) -> PathBuf {
    file.with_extension(end)
}

/// Never more than the limit, also if the file grows meanwhile.
fn text(file: &Path) -> io::Result<String> {
    let mut text = String::new();
    fs::File::open(file)?.take(MOST_BYTES + 1).read_to_string(&mut text)?;
    if text.len() as u64 > MOST_BYTES { Err(io::ErrorKind::FileTooLarge.into()) } else { Ok(text) }
}

fn read(file: &Path, essential: &Essential) -> Result<Rules, Problem> {
    let mut tries = 0;
    let text = loop {
        match text(file) {
            Ok(text) => break text,
            Err(e) => match e.kind() {
                io::ErrorKind::NotFound => return Err(Problem::None),
                io::ErrorKind::InvalidData | io::ErrorKind::FileTooLarge => return Err(Problem::Damaged),
                // Another program may hold it for a moment, such as a virus scanner.
                _ if tries < TRIES => thread::sleep(AGAIN),
                _ => return Err(Problem::Unreadable),
            },
        }
        tries += 1;
    };
    if serde_json::from_str::<Number>(&text).is_ok_and(|number| number.alefwall_rules > VERSION) {
        return Err(Problem::Newer);
    }
    let page: Page<Vec<Rule>> = serde_json::from_str(&text).map_err(|_| Problem::Damaged)?;
    if !(1..=VERSION).contains(&page.alefwall_rules) || page.rules.len() > MOST_RULES {
        return Err(Problem::Damaged);
    }
    let mut rules = Rules { mode: page.mode, shield: page.shield, ..Rules::default() };
    for rule in page.rules {
        // One about something essential does nothing, wherever it came from.
        let _ = rules.set(rule, essential);
    }
    Ok(rules)
}

/// The rules in a damaged file that are whole by themselves. Only blocks, because a damaged file
/// must not let anything through.
fn what_is_left(file: &Path, essential: &Essential) -> Option<Rules> {
    let page: Page<Vec<serde_json::Value>> = serde_json::from_str(&text(file).ok()?).ok()?;
    if !(1..=VERSION).contains(&page.alefwall_rules) || page.rules.len() > MOST_RULES {
        return None;
    }
    let mut rules = Rules { mode: page.mode, shield: page.shield, ..Rules::default() };
    for rule in page.rules.into_iter().filter_map(|rule| serde_json::from_value::<Rule>(rule).ok()).filter(|rule| rule.action == Action::Block) {
        let _ = rules.set(rule, essential);
    }
    (!rules.is_empty()).then_some(rules)
}

pub fn load(file: &Path, essential: &Essential) -> Loaded {
    let trouble = match read(file, essential) {
        Ok(rules) => return Loaded { rules, trouble: None },
        Err(Problem::Newer) => return Loaded { rules: Rules::default(), trouble: Some(Trouble::Newer) },
        Err(Problem::Damaged) => {
            let _ = fs::rename(file, beside(file, "damaged"));
            Trouble::Lost
        }
        Err(Problem::Unreadable) => Trouble::Lost,
        // It can be gone because saving was cut short between two renames.
        Err(Problem::None) => Trouble::Older,
    };
    match read(&beside(file, "before"), essential) {
        Ok(rules) => Loaded { rules, trouble: Some(Trouble::Older) },
        // The damaged one is still there after the next start, and then it has to be said again.
        Err(Problem::None) if trouble == Trouble::Older && !beside(file, "damaged").exists() => Loaded { rules: Rules::default(), trouble: None },
        Err(_) => match ["damaged", "before"].iter().find_map(|end| what_is_left(&beside(file, end), essential)) {
            Some(rules) => Loaded { rules, trouble: Some(Trouble::Part) },
            None => Loaded { rules: Rules::default(), trouble: Some(Trouble::Lost) },
        },
    }
}

/// The new file is whole on the disk before it takes the place of the old one, which is kept.
pub fn save(file: &Path, rules: &Rules) -> io::Result<()> {
    let page = Page { alefwall_rules: if rules.shield.is_off() { 1 } else { VERSION }, mode: rules.mode, shield: rules.shield, rules: rules.iter().collect::<Vec<_>>() };
    let new = beside(file, "new");
    let mut out = fs::File::create(&new)?;
    out.write_all(&serde_json::to_vec_pretty(&page)?)?;
    out.sync_all()?;
    drop(out);
    match fs::rename(file, beside(file, "before")) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    fs::rename(new, file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, tests::{essential, rule}};

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("alefwall-rules-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn rules(count: usize) -> Rules {
        let mut rules = Rules { mode: Mode::AskFirst, ..Rules::default() };
        for n in 0..count {
            rules.set(rule(&format!("C:\\Größe \u{1F600}\\a{n}.exe"), (n % 2 == 0).then_some("\"Maker\", Inc."), if n % 3 == 0 { Action::Allow } else { Action::Block }), &essential()).unwrap();
        }
        rules
    }

    #[test]
    fn saved_rules_come_back() {
        let folder = folder("back");
        let file = folder.join("rules.json");
        let loaded = load(&file, &essential());
        assert!(loaded.rules == Rules::default() && loaded.trouble.is_none(), "a first start");
        for count in [0, 7, MOST_RULES] {
            save(&file, &rules(count)).unwrap();
            let loaded = load(&file, &essential());
            assert!(loaded.rules == rules(count) && loaded.trouble.is_none(), "{count}");
        }
        assert!(!folder.join("rules.new").exists());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_a_shield_needs_the_newer_file() {
        let folder = folder("shield");
        let file = folder.join("rules.json");
        save(&file, &rules(2)).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("\"alefwall_rules\": 1") && !text.contains("shield"), "0.10.0 can read it");
        let with = Rules { shield: Shield { reports: true, ..Shield::default() }, ..rules(2) };
        save(&file, &with).unwrap();
        assert!(fs::read_to_string(&file).unwrap().contains("\"alefwall_rules\": 2"));
        let loaded = load(&file, &essential());
        assert!(loaded.rules == with && loaded.trouble.is_none());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn wherever_saving_is_cut_short_rules_are_left() {
        let folder = folder("short");
        let file = folder.join("rules.json");
        save(&file, &rules(1)).unwrap();
        save(&file, &rules(2)).unwrap();
        // While writing.
        fs::write(folder.join("rules.new"), "{\"alefw").unwrap();
        assert!(load(&file, &essential()).rules == rules(2));
        // Between the two renames.
        fs::rename(&file, folder.join("rules.before")).unwrap();
        let loaded = load(&file, &essential());
        assert!(loaded.rules == rules(2) && loaded.trouble == Some(Trouble::Older));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_damaged_file_falls_back_and_then_blocks_nothing() {
        let folder = folder("damaged");
        let file = folder.join("rules.json");
        save(&file, &rules(1)).unwrap();
        save(&file, &rules(2)).unwrap();
        let whole = fs::read(&file).unwrap();
        for bad in [&b""[..], b"\xff\xfe", b"[]", b"{\"alefwall_rules\":0,\"mode\":\"off\",\"rules\":[]}", &whole[..whole.len() / 2]] {
            fs::write(&file, bad).unwrap();
            let loaded = load(&file, &essential());
            assert!(loaded.rules == rules(1) && loaded.trouble == Some(Trouble::Older), "{bad:?}");
            assert!(folder.join("rules.damaged").exists() && !file.exists());
        }
        fs::write(&file, "x").unwrap();
        fs::write(folder.join("rules.before"), "x").unwrap();
        let loaded = load(&file, &essential());
        assert!(loaded.rules == Rules::default() && loaded.trouble == Some(Trouble::Lost));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn one_damaged_rule_costs_only_itself_and_is_never_silent() {
        let folder = folder("one-bad");
        let file = folder.join("rules.json");
        save(&file, &rules(6)).unwrap();
        // Rules 1, 2, 4 and 5 block. The path of the second one is damaged.
        let damaged = fs::read_to_string(&file).unwrap().replace("a2.exe", "a2.e|e");
        fs::write(&file, damaged).unwrap();
        for _ in 0..3 {
            let loaded = load(&file, &essential());
            let left: Vec<_> = loaded.rules.iter().map(|rule| rule.file.path().rsplit('\\').next().unwrap().to_string()).collect();
            assert_eq!((left, loaded.trouble, loaded.rules.mode), (vec!["a1.exe".into(), "a4.exe".into(), "a5.exe".into()], Some(Trouble::Part), Mode::AskFirst), "after each start");
        }
        fs::write(folder.join("rules.damaged"), "x").unwrap();
        assert!((0..3).all(|_| load(&file, &essential()).trouble == Some(Trouble::Lost)), "after each start");
        save(&file, &rules(1)).unwrap();
        assert_eq!(load(&file, &essential()).trouble, None);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_file_from_a_later_version_is_left_alone() {
        let folder = folder("later");
        let file = folder.join("rules.json");
        let later = "{\"alefwall_rules\":3,\"mode\":\"something\",\"more\":[1]}";
        fs::write(&file, later).unwrap();
        let loaded = load(&file, &essential());
        assert!(loaded.rules.mode == Mode::Off && loaded.trouble == Some(Trouble::Newer));
        assert_eq!(fs::read_to_string(&file).unwrap(), later);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_rule_about_something_essential_does_nothing() {
        let folder = folder("essential");
        let file = folder.join("rules.json");
        fs::write(&file, r#"{"alefwall_rules":1,"mode":"ask-first","rules":[{"name":"x","file":"C:\\Windows\\System32\\svchost.exe","action":"block"}]}"#).unwrap();
        let loaded = load(&file, &essential());
        assert!(loaded.rules.is_empty() && loaded.trouble.is_none() && loaded.rules.mode == Mode::AskFirst);
        fs::remove_dir_all(folder).unwrap();
    }
}

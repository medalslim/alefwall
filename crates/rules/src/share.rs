//! Rules as a file to keep or take to another PC. A file that comes in can be from anybody, so
//! nothing changes before the person has seen what it would do, and it never changes the mode.

use serde::{Deserialize, Serialize};

use crate::{Action, Essential, File, MOST_RULES, Rule, Rules};

const VERSION: u32 = 1;
/// Far more than a real list needs.
pub const MOST_BYTES: usize = 1024 * 1024;
const LONGEST_NAME: usize = 200;

#[derive(Serialize)]
struct Out<'a> {
    alefwall_export: u32,
    rules: Vec<&'a Rule>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct In {
    alefwall_export: u32,
    rules: Vec<Raw>,
}

/// Taken as text first, so that one bad rule doesn't spoil the others.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    name: String,
    file: String,
    publisher: Option<String>,
    action: Action,
}

/// Why nothing of a file was taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Refused {
    TooBig,
    NotOurs,
    Newer,
}

/// What a file would do. Nothing has changed yet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Import {
    /// For apps without a rule.
    pub new: Vec<Rule>,
    /// Different from the rule that is there.
    pub changed: Vec<Rule>,
    /// Already there.
    pub same: usize,
    /// About no plain program file, or about something that must not be blocked.
    pub skipped: usize,
}

impl Import {
    /// These let programs through, so the person should see how many there are.
    pub fn allows(&self) -> usize {
        self.new.iter().chain(&self.changed).filter(|rule| rule.action == Action::Allow).count()
    }

    /// Returns how many there was no room for.
    pub fn put_into(self, rules: &mut Rules, essential: &Essential) -> usize {
        self.changed.into_iter().chain(self.new).filter(|rule| rules.set(rule.clone(), essential).is_err()).count()
    }
}

/// The rules without the mode. Paths can name the person's folder, which they should be told.
pub fn export(rules: &Rules) -> String {
    let all = Out { alefwall_export: VERSION, rules: rules.iter().collect() };
    serde_json::to_string_pretty(&all).expect("rules are plain text")
}

/// Shown to people, so nothing that hides or turns text around.
pub fn is_plain(text: &str) -> bool {
    let odd = |c: char| c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}');
    !text.trim().is_empty() && text.chars().count() <= LONGEST_NAME && !text.chars().any(odd)
}

pub fn import(text: &str, rules: &Rules, essential: &Essential) -> Result<Import, Refused> {
    if text.len() > MOST_BYTES {
        return Err(Refused::TooBig);
    }
    let text = text.trim_start_matches('\u{FEFF}');
    let page: In = match serde_json::from_str(text) {
        Ok(page) => page,
        Err(_) => {
            let number = serde_json::from_str::<serde_json::Value>(text).ok().and_then(|all| all.get("alefwall_export")?.as_u64());
            return Err(if number.is_some_and(|number| number > VERSION.into()) { Refused::Newer } else { Refused::NotOurs });
        }
    };
    match page.alefwall_export {
        VERSION => {}
        number if number > VERSION => return Err(Refused::Newer),
        _ => return Err(Refused::NotOurs),
    }
    if page.rules.len() > MOST_RULES {
        return Err(Refused::TooBig);
    }
    // Into a list of its own first: if an app is in it twice, the last one counts.
    let mut wanted = Rules::default();
    let mut import = Import::default();
    for raw in page.rules {
        let plain = is_plain(&raw.name) && raw.publisher.as_deref().is_none_or(is_plain) && is_plain_path(&raw.file);
        let rule = File::new(&raw.file).filter(|_| plain).map(|file| Rule { name: raw.name, file, publisher: raw.publisher, action: raw.action });
        if rule.is_none_or(|rule| wanted.set(rule, essential).is_err()) {
            import.skipped += 1;
        }
    }
    for rule in wanted.iter() {
        match rules.of(&rule.file) {
            Some(old) if old.action == rule.action && old.publisher == rule.publisher && old.file == rule.file => import.same += 1,
            Some(_) => import.changed.push(rule.clone()),
            None => import.new.push(rule.clone()),
        }
    }
    Ok(import)
}

fn is_plain_path(path: &str) -> bool {
    path.split('\\').all(is_plain)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Mode, tests::{essential, rule}};

    fn some() -> Rules {
        let mut rules = Rules { mode: Mode::AskFirst, ..Rules::default() };
        rules.set(rule(r"C:\Apps\one.exe", Some("One Inc."), Action::Block), &essential()).unwrap();
        rules.set(rule(r"C:\Apps\two.exe", None, Action::Allow), &essential()).unwrap();
        rules
    }

    fn page(rules: &str) -> String {
        format!("{{\"alefwall_export\":1,\"rules\":[{rules}]}}")
    }

    #[test]
    fn an_export_comes_back_without_the_mode() {
        let text = export(&some());
        assert!(!text.contains("ask-first"));
        let mut empty = Rules::default();
        let all = import(&text, &empty, &essential()).unwrap();
        assert_eq!((all.new.len(), all.changed.len(), all.same, all.skipped, all.allows()), (2, 0, 0, 0, 1));
        assert_eq!(all.put_into(&mut empty, &essential()), 0);
        assert!(empty.iter().eq(some().iter()) && empty.mode == Mode::Off);
        let again = import(&text, &some(), &essential()).unwrap();
        assert_eq!((again.same, again.new.len() + again.changed.len()), (2, 0));
    }

    #[test]
    fn changes_are_told_apart_and_nothing_changes_by_looking() {
        let rules = some();
        let text = page(r#"{"name":"One","file":"c:\\apps\\ONE.exe","action":"allow"},{"name":"New","file":"C:\\Apps\\new.exe","action":"block"}"#);
        let all = import(&text, &rules, &essential()).unwrap();
        assert_eq!((all.changed.len(), all.new.len(), all.allows()), (1, 1, 1));
        assert!(rules == some());
    }

    #[test]
    fn bad_rules_are_skipped_one_by_one() {
        let rule = |name: &str, file: &str, action: &str| format!(r#"{{"name":"{name}","file":"{file}","action":"{action}"}}"#);
        let text = page(&[
            rule("Good", r"C:\\Apps\\a.exe", "block"),
            rule("Other PC", r"\\\\server\\a.exe", "allow"),
            rule("Detour", r"C:\\Apps\\..\\Windows\\a.exe", "allow"),
            rule("Windows", r"C:\\Windows\\System32\\svchost.exe", "block"),
            rule("Turned \\u202e around", r"C:\\Apps\\b.exe", "allow"),
            rule("Hidden", r"C:\\Apps\\b\u200b.exe", "allow"),
            rule("", r"C:\\Apps\\c.exe", "allow"),
            rule(&"x".repeat(300), r"C:\\Apps\\d.exe", "allow"),
        ].join(","));
        let all = import(&text, &Rules::default(), &essential()).unwrap();
        assert_eq!((all.new.len(), all.skipped), (1, 7));
    }

    #[test]
    fn other_files_are_refused_and_never_crash() {
        let deep = "[".repeat(200_000);
        for bad in ["", "hello", "[]", "{}", "null", "{\"alefwall_export\":0,\"rules\":[]}", "{\"alefwall_export\":1}", &page("{}"), &page(r#"{"name":"a","file":"C:\\a.exe","action":"allow","run":"x"}"#), &page(r#"{"name":"a","file":"C:\\a.exe","action":"open"}"#), &deep] {
            assert_eq!(import(bad, &Rules::default(), &essential()), Err(Refused::NotOurs), "{}", &bad[..bad.len().min(60)]);
        }
        assert_eq!(import("{\"alefwall_export\":2,\"news\":1}", &Rules::default(), &essential()), Err(Refused::Newer));
        assert_eq!(import(&" ".repeat(MOST_BYTES + 1), &Rules::default(), &essential()), Err(Refused::TooBig));
        let many = vec![r#"{"name":"a","file":"C:\\a.exe","action":"block"}"#; MOST_RULES + 1].join(",");
        assert_eq!(import(&page(&many), &Rules::default(), &essential()), Err(Refused::TooBig));
        // Cut off anywhere, or with one byte changed.
        let whole = export(&some());
        for end in 0..whole.len() - 1 {
            assert!(import(&whole[..end], &Rules::default(), &essential()).is_err());
            let mut bytes = whole.clone().into_bytes();
            bytes[end] ^= 0x15;
            let _ = import(&String::from_utf8_lossy(&bytes), &Rules::default(), &essential());
        }
    }
}

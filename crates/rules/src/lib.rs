//! What Alefwall may block: rules for apps, and three modes. Only decides and remembers. It
//! knows nothing about Windows' filters, so all of it can be tested anywhere.

mod essential;
mod pause;
mod programs;
mod saved;
mod share;
mod shield;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use essential::Essential;
pub use pause::{MINUTES, Pause, TooSoon};
pub use programs::{File, key, small};
pub use saved::{Loaded, Trouble, load, save};
pub use shield::{Service, Shield};
pub use share::{Import, MOST_BYTES, Refused, export, import, is_plain};

/// More rules than this are no list a person made.
pub const MOST_RULES: usize = 2000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// Shows activity and blocks nothing.
    #[default]
    Off,
    /// Everything may go online except the apps that were blocked.
    BlockChosen,
    /// Apps without a rule are stopped until the person has answered.
    AskFirst,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::BlockChosen => "Block chosen apps",
            Self::AskFirst => "Ask me first",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Action {
    Allow,
    Block,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// For people. Never used to find the app.
    pub name: String,
    pub file: File,
    /// Who signed the app when the rule was made. None if nobody did, or it can't be told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    pub action: Action,
}

/// A program as it is now.
#[derive(Clone, Copy, Debug)]
pub struct Program<'a> {
    pub file: &'a File,
    /// Only if Windows found the signature valid.
    pub publisher: Option<&'a str>,
}

impl Rule {
    /// Blocking follows an app to its next version, whoever signed that. Allowing is stricter:
    /// a program that takes an app's place without its signature has to ask again.
    pub fn fits(&self, program: Program) -> bool {
        match self.action {
            Action::Block => self.file.same_app(program.file),
            Action::Allow if self.publisher.is_some() => self.file.same_app(program.file) && self.publisher.as_deref() == program.publisher,
            Action::Allow => self.file == *program.file,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    Block,
    /// Stopped for now, and the person is asked.
    Ask,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotSet {
    /// Windows, the VPN or Alefwall itself needs it.
    Essential,
    TooMany,
}

/// All rules, one for each app, and the mode.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules {
    pub mode: Mode,
    /// Holds only while the mode is not Off, like the rules.
    pub shield: Shield,
    by_app: BTreeMap<String, Rule>,
}

impl Rules {
    pub fn iter(&self) -> impl Iterator<Item = &Rule> {
        self.by_app.values()
    }

    pub fn len(&self) -> usize {
        self.by_app.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_app.is_empty()
    }

    /// The rule for this app, whatever its version.
    pub fn of(&self, file: &File) -> Option<&Rule> {
        self.by_app.get(&file.key())
    }

    /// Takes the place of an earlier rule for the same app. Gives that one back, for Undo.
    pub fn set(&mut self, rule: Rule, essential: &Essential) -> Result<Option<Rule>, NotSet> {
        if rule.action == Action::Block && essential.has(&rule.file) {
            return Err(NotSet::Essential);
        }
        let key = rule.file.key();
        if self.by_app.len() >= MOST_RULES && !self.by_app.contains_key(&key) {
            return Err(NotSet::TooMany);
        }
        Ok(self.by_app.insert(key, rule))
    }

    pub fn remove(&mut self, file: &File) -> Option<Rule> {
        self.by_app.remove(&file.key())
    }

    pub fn clear(&mut self) {
        self.by_app.clear();
    }

    /// Whether this program may go online. Loopback never gets here: it is always allowed.
    pub fn decide(&self, program: Program, essential: &Essential) -> Verdict {
        if self.mode == Mode::Off || essential.has(program.file) {
            return Verdict::Allow;
        }
        match self.of(program.file).filter(|rule| rule.fits(program)) {
            Some(Rule { action: Action::Block, .. }) => Verdict::Block,
            // Everything else is allowed in this mode anyway.
            _ if self.mode == Mode::BlockChosen => Verdict::Allow,
            Some(_) => Verdict::Allow,
            None => Verdict::Ask,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn file(path: &str) -> File {
        File::new(path).unwrap()
    }

    pub(crate) fn rule(path: &str, publisher: Option<&str>, action: Action) -> Rule {
        Rule { name: "An app".into(), file: file(path), publisher: publisher.map(Into::into), action }
    }

    pub(crate) fn essential() -> Essential {
        Essential::new(r"C:\Windows", r"C:\Program Files", r"C:\ProgramData")
    }

    const ONE: &str = r"C:\Apps\Talk\app-1.0.1\Talk.exe";
    const TWO: &str = r"C:\Apps\Talk\app-1.0.2\talk.exe";

    fn decide(rules: &Rules, path: &str, publisher: Option<&str>) -> Verdict {
        rules.decide(Program { file: &file(path), publisher }, &essential())
    }

    #[test]
    fn a_first_start_blocks_nothing() {
        let mut rules = Rules::default();
        assert_eq!(rules.mode, Mode::Off);
        rules.set(rule(ONE, None, Action::Block), &essential()).unwrap();
        assert_eq!(decide(&rules, ONE, None), Verdict::Allow);
    }

    #[test]
    fn the_modes_differ_only_for_apps_without_a_rule() {
        let mut rules = Rules::default();
        rules.set(rule(ONE, Some("Talk Inc."), Action::Block), &essential()).unwrap();
        rules.set(rule(r"C:\Apps\mail.exe", Some("Mail Inc."), Action::Allow), &essential()).unwrap();
        for (mode, other) in [(Mode::BlockChosen, Verdict::Allow), (Mode::AskFirst, Verdict::Ask)] {
            rules.mode = mode;
            assert_eq!(decide(&rules, ONE, Some("Talk Inc.")), Verdict::Block);
            assert_eq!(decide(&rules, r"c:\apps\MAIL.exe", Some("Mail Inc.")), Verdict::Allow);
            assert_eq!(decide(&rules, r"C:\Apps\new.exe", None), other);
        }
    }

    #[test]
    fn blocking_follows_an_update_and_allowing_needs_the_same_publisher() {
        let mut rules = Rules { mode: Mode::AskFirst, ..Rules::default() };
        rules.set(rule(ONE, Some("Talk Inc."), Action::Block), &essential()).unwrap();
        for publisher in [Some("Talk Inc."), Some("Somebody"), None] {
            assert_eq!(decide(&rules, TWO, publisher), Verdict::Block);
        }
        rules.set(rule(ONE, Some("Talk Inc."), Action::Allow), &essential()).unwrap();
        assert_eq!(rules.len(), 1, "one rule for each app");
        assert_eq!(decide(&rules, TWO, Some("Talk Inc.")), Verdict::Allow);
        for path in [ONE, TWO] {
            assert_eq!(decide(&rules, path, Some("Somebody")), Verdict::Ask);
            assert_eq!(decide(&rules, path, None), Verdict::Ask);
        }
        // Without a publisher only this very file is allowed.
        rules.set(rule(ONE, None, Action::Allow), &essential()).unwrap();
        assert_eq!((decide(&rules, ONE, None), decide(&rules, TWO, None)), (Verdict::Allow, Verdict::Ask));
    }

    #[test]
    fn what_the_pc_needs_can_not_be_blocked() {
        let mut rules = Rules { mode: Mode::AskFirst, ..Rules::default() };
        let vpn = r"C:\Program Files\Mullvad VPN\resources\mullvad-daemon.exe";
        for path in [r"C:\Windows\System32\svchost.exe", vpn, r"C:\Program Files\Alefwall\alefwall.exe"] {
            assert_eq!(rules.set(rule(path, None, Action::Block), &essential()), Err(NotSet::Essential));
            assert_eq!(decide(&rules, path, None), Verdict::Allow);
        }
        // The same name in another folder is another program.
        let fake = r"C:\Users\Example\svchost.exe";
        rules.set(rule(fake, None, Action::Block), &essential()).unwrap();
        assert_eq!(decide(&rules, fake, None), Verdict::Block);
    }

    #[test]
    fn setting_gives_the_earlier_rule_back() {
        let mut rules = Rules::default();
        let (block, allow) = (rule(ONE, None, Action::Block), rule(TWO, None, Action::Allow));
        assert_eq!(rules.set(block.clone(), &essential()), Ok(None));
        assert_eq!(rules.set(allow.clone(), &essential()), Ok(Some(block)));
        assert_eq!(rules.remove(&file(ONE)), Some(allow));
        assert!(rules.is_empty());
    }

    #[test]
    fn there_is_a_limit() {
        let mut rules = Rules::default();
        for n in 0..MOST_RULES {
            rules.set(rule(&format!(r"C:\Apps\a{n}.exe"), None, Action::Block), &essential()).unwrap();
        }
        assert_eq!(rules.set(rule(r"C:\Apps\more.exe", None, Action::Block), &essential()), Err(NotSet::TooMany));
        assert!(rules.set(rule(r"C:\Apps\a1.exe", None, Action::Allow), &essential()).is_ok(), "a change is no new rule");
    }
}

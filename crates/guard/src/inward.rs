//! "Stop other devices connecting" and "Allow again", for one app. It only turns off rules of
//! Windows Firewall that let others in to that app alone, and only turns on again what it turned
//! off itself. The guard service has no part in it.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use alefwall_core::inbound::{Place, Rule, is_on, is_same, turned_on};
use alefwall_rules::{Essential, File, small};
use alefwall_service::{fence, who::only_administrators_change};

use crate::{careful, real::{Why, real}, vpn};

/// How the guard's program is asked for it.
pub const STOP: &str = "--stop-devices";
pub const ALLOW: &str = "--allow-devices";
pub const ALLOW_ALL: &str = "--allow-all-devices";

/// How it ends, besides 0, and the answers of the question.
pub mod ended {
    /// There was nothing to turn off or on.
    pub const NOTHING: u8 = 12;
    /// Some rules are as asked and some aren't.
    pub const PARTLY: u8 = 14;
    /// Alefwall leaves this program alone.
    pub const NEVER: u8 = 15;
    /// Windows Firewall or our own note couldn't be read or changed.
    pub const FAILED: u8 = 16;
}

pub const FOLDER: &str = "inward";
const FILE: &str = "turned-off.txt";
/// More than any PC has. A longer list isn't one of ours.
const MOST: usize = 2000;
const LARGEST: u64 = 4 * 1024 * 1024;

/// Programs to use this PC from another one, by a part of their file's name. Without the rule the
/// person could be locked out of the PC. This only ever leads to "no".
const FROM_AFAR: [&str; 32] = [
    "anydesk", "aweray", "dwagent", "dwservice", "getscreen", "gotomypc", "hoptodesk", "jumpconnect", "logmein", "meshagent", "nomachine", "nvstreamer", "nxd.exe", "nxservice", "parsec", "remoting_host",
    "rserver3", "rustdesk", "rutserv", "screenconnect", "splashtop", "sragent", "srserver", "sshd", "sunlogin", "sunshine", "supremo", "teamviewer", "todesk", "tvnserver", "ultraviewer", "vnc",
];
/// Private networks between a person's own devices, some without the usual drivers beside them.
const MESHES: [&str; 7] = ["hamachi", "mullvad", "nebula", "netbird", "tailscale", "wireguard", "zerotier"];

/// A rule as Windows keeps it, with its exact name in the registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raw {
    pub id: String,
    pub text: String,
}

impl Raw {
    /// The program it lets others in to, with the folders written out.
    fn program(&self) -> Option<File> {
        let text = crate::wall::written_out(&turned_on(&self.text));
        let path = text.split('|').find_map(|part| part.strip_prefix("App=")).and_then(File::new)?;
        Rule::read(&self.id, Place::Here, &text).ok()??.lets_in_to(path.path()).then_some(path)
    }

    pub fn name(&self) -> &str {
        self.text.split('|').find_map(|part| part.strip_prefix("Name=")).unwrap_or_default()
    }
}

/// Windows Firewall's own rules, or made-up ones.
pub trait Wall {
    /// Those that were made on this PC, on or off. None if one couldn't be read.
    fn rules(&self) -> Option<Vec<Raw>>;
    /// Turns the one with exactly this name on or off. What came of it is looked at afterwards.
    fn switch(&mut self, id: &str, on: bool) -> bool;
}

/// The rules that let other devices in to this program, and that are for nothing else.
pub fn of_program(rules: &[Raw], file: &File) -> Vec<Raw> {
    rules.iter().filter(|rule| is_on(&rule.text) && rule.program().as_ref() == Some(file)).cloned().collect()
}

/// Why Alefwall leaves this program alone, or nothing. What a link leads to counts as well.
pub fn never(file: &File, essential: Option<&Essential>) -> Option<&'static str> {
    never_by_path(file, essential).or_else(|| match real(file) {
        Ok(real) if real != *file => never_by_path(&real, essential),
        Err(Why::Refused) => Some("Alefwall can't tell which program this path leads to, so it doesn't change its rule."),
        _ => None,
    })
}

fn never_by_path(file: &File, essential: Option<&Essential>) -> Option<&'static str> {
    let path = small(file.path());
    let name = path.rsplit('\\').next().unwrap_or_default();
    if FROM_AFAR.iter().any(|part| name.contains(part)) {
        return Some("People use this app to reach the PC from another device, so Alefwall doesn't change its rule.");
    }
    if MESHES.iter().any(|part| path.contains(part)) || vpn::looks_like_one(file) {
        return Some("This looks like a VPN, so Alefwall doesn't change its rule.");
    }
    if essential.is_none_or(|essential| essential.has(file)) || careful::needs_care(file) {
        return Some("It's part of Windows or protects your PC, so Alefwall doesn't change its rule.");
    }
    None
}

/// What Alefwall turned off, each rule as it was before.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Off(Vec<Raw>);

impl Off {
    /// None if it can't be read, which is not the same as none.
    pub fn read(text: &str) -> Option<Self> {
        let mut all = Vec::new();
        let mut lines = text.lines();
        while let Some(line) = lines.next() {
            if line == "end" {
                return lines.next().is_none().then_some(Self(all));
            }
            let (id, text) = line.split_once('\t').filter(|(id, _)| !id.is_empty() && all.len() < MOST)?;
            all.push(Raw { id: id.into(), text: text.into() });
        }
        None
    }

    fn text(&self) -> String {
        self.0.iter().map(|raw| format!("{}\t{}\n", raw.id, raw.text)).collect::<String>() + "end\n"
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// The programs, each once.
    pub fn programs(&self) -> Vec<File> {
        let mut all: Vec<File> = Vec::new();
        for file in self.0.iter().filter_map(Raw::program) {
            if !all.contains(&file) {
                all.push(file);
            }
        }
        all
    }

    fn of(&self, file: Option<&File>) -> Vec<Raw> {
        self.0.iter().filter(|raw| file.is_none() || raw.program().as_ref() == file).cloned().collect()
    }

    fn forget(&mut self, id: &str) {
        self.0.retain(|raw| raw.id != id);
    }
}

/// Where that is kept.
pub struct Notes {
    folder: PathBuf,
    /// Only tests do without.
    guarded: bool,
}

impl Notes {
    pub fn new(root: &Path) -> Self {
        Self { folder: root.join(FOLDER), guarded: true }
    }

    /// Whoever can write there could have it turn a rule on, so only tests use this.
    pub fn practice(root: &Path) -> Self {
        Self { folder: root.join(FOLDER), guarded: false }
    }

    pub fn file(&self) -> PathBuf {
        self.folder.join(FILE)
    }

    /// None if there is something that can't be read, or that somebody else could have written.
    pub fn read(&self) -> Option<Off> {
        let file = self.file();
        match fs::symlink_metadata(&file) {
            Err(e) if matches!(e.kind(), io::ErrorKind::NotFound) => return Some(Off::default()),
            Ok(about) if about.is_file() && about.len() <= LARGEST => {}
            _ => return None,
        }
        if self.guarded && ![&self.folder, &file].iter().all(|path| only_administrators_change(path)) {
            return None;
        }
        Off::read(&fs::read_to_string(file).ok()?)
    }

    /// The old one stays until the new one is whole.
    fn save(&self, off: &Off) -> io::Result<()> {
        let new = self.folder.join("turned-off.new");
        let file = if self.guarded { fence::make_file(&new)? } else { fs::File::create(&new)? };
        io::Write::write_all(&mut &file, off.text().as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(new, self.file())
    }

    /// One change at a time. It lasts as long as the file is open.
    fn lock(&self) -> io::Result<fs::File> {
        use std::os::windows::fs::OpenOptionsExt;
        fs::File::options().write(true).create(true).truncate(false).share_mode(0).open(self.folder.join("busy"))
    }
}

/// How many rules are as asked now, and how many aren't.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Done {
    pub well: usize,
    pub not: usize,
}

impl Done {
    pub fn code(self) -> u8 {
        match self {
            Self { well: 0, not: 0 } => ended::NOTHING,
            Self { not: 0, .. } => 0,
            Self { well: 0, .. } => ended::FAILED,
            _ => ended::PARTLY,
        }
    }
}

/// Turns off exactly these rules, which the person has just seen. Written down first, so that
/// they can be found again whatever happens. None if nothing was changed.
pub fn stop(wall: &mut impl Wall, notes: &Notes, file: &File, seen: &[Raw]) -> Option<Done> {
    let _busy = notes.lock().ok()?;
    let mut off = notes.read()?;
    // Something may have changed while the question was open.
    if of_program(&wall.rules()?, file) != seen {
        return None;
    }
    let plain = |raw: &Raw| !raw.id.is_empty() && !raw.id.contains(char::is_control) && !raw.text.contains(char::is_control);
    if !seen.iter().all(plain) || off.len() + seen.len() > MOST {
        return None;
    }
    for raw in seen {
        off.forget(&raw.id);
        off.0.push(raw.clone());
    }
    notes.save(&off).ok()?;
    for raw in seen {
        wall.switch(&raw.id, false);
    }
    let Some(now) = wall.rules() else { return Some(Done { well: 0, not: seen.len() }) };
    let mut done = Done::default();
    for raw in seen {
        let after = now.iter().find(|one| one.id == raw.id);
        // Without the rule nobody gets in either, but there is nothing to turn on again.
        match after {
            Some(after) if !is_on(&after.text) => {
                done.well += 1;
                // As Windows writes it now, if it is still for this program.
                if let Some(mine) = off.0.iter_mut().find(|one| one.id == raw.id).filter(|_| after.program() == raw.program()) {
                    mine.text.clone_from(&after.text);
                }
            }
            Some(_) => {
                done.not += 1;
                off.forget(&raw.id);
            }
            None => {
                done.well += 1;
                off.forget(&raw.id);
            }
        }
    }
    // If this fails, a rule that is on is noted as one that is off, which does no harm.
    let _ = notes.save(&off);
    Some(done)
}

/// Turns on again what Alefwall turned off, for one program or for all. A rule that is gone or
/// says something else by now is left as it is, and forgotten.
pub fn allow(wall: &mut impl Wall, notes: &Notes, file: Option<&File>) -> Option<Done> {
    if !notes.file().exists() {
        return Some(Done::default());
    }
    let _busy = notes.lock().ok()?;
    let mut off = notes.read()?;
    let ours = off.of(file);
    let before = wall.rules()?;
    let mut asked = Vec::new();
    for raw in &ours {
        match before.iter().find(|one| one.id == raw.id) {
            Some(now) if !is_on(&now.text) && is_same(&now.text, &raw.text) => {
                wall.switch(&raw.id, true);
                asked.push(raw);
            }
            _ => off.forget(&raw.id),
        }
    }
    let mut done = Done::default();
    if !asked.is_empty() {
        let after = wall.rules().unwrap_or_default();
        for raw in asked {
            if after.iter().any(|one| one.id == raw.id && is_on(&one.text)) {
                done.well += 1;
                off.forget(&raw.id);
            } else {
                done.not += 1;
            }
        }
    }
    notes.save(&off).ok()?;
    Some(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Pretend {
        rules: Vec<Raw>,
        /// These don't change, whatever is asked.
        stuck: Vec<&'static str>,
        asked: Vec<(String, bool)>,
    }

    impl Wall for Pretend {
        fn rules(&self) -> Option<Vec<Raw>> {
            Some(self.rules.clone())
        }

        fn switch(&mut self, id: &str, on: bool) -> bool {
            self.asked.push((id.into(), on));
            let Some(rule) = self.rules.iter_mut().find(|rule| rule.id == id).filter(|_| !self.stuck.contains(&id)) else { return false };
            rule.text = if on { turned_on(&rule.text) } else { rule.text.replace("Active=TRUE", "Active=FALSE") };
            true
        }
    }

    const APP: &str = r"C:\Apps\Talk\talk.exe";

    fn raw(id: &str, rest: &str) -> Raw {
        Raw { id: id.into(), text: format!("v2.33|Action=Allow|Active=TRUE|Dir=In|Protocol=6|{rest}|Name={id}|") }
    }

    fn wall() -> Pretend {
        let mut rules = vec![
            raw("a", r"App=c:\apps\talk\talk.exe"), raw("b", r"LPort=80|App=C:\Apps\Talk\Talk.exe"), raw("other", r"App=C:\Apps\other.exe"), raw("port", "LPort=80"),
            raw("service", r"App=C:\Apps\Talk\talk.exe|Svc=x"), raw("block", r"App=C:\Apps\Talk\talk.exe"), raw("out", r"App=C:\Apps\Talk\talk.exe"), raw("off", r"App=C:\Apps\Talk\talk.exe"),
        ];
        rules[5].text = rules[5].text.replace("Allow", "Block");
        rules[6].text = rules[6].text.replace("Dir=In", "Dir=Out");
        rules[7].text = rules[7].text.replace("TRUE", "FALSE");
        Pretend { rules, ..Pretend::default() }
    }

    struct Place(PathBuf);

    impl Place {
        fn new(name: &str) -> (Self, Notes) {
            let root = std::env::temp_dir().join(format!("alefwall-inward-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(root.join(FOLDER)).unwrap();
            let notes = Notes::practice(&root);
            (Self(root), notes)
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn ids(all: &[Raw]) -> Vec<&str> {
        all.iter().map(|raw| raw.id.as_str()).collect()
    }

    #[test]
    fn only_its_own_rules_go_off_and_only_those_come_back() {
        let (_place, notes) = Place::new("both");
        let (mut wall, file) = (wall(), File::new(APP).unwrap());
        let before = wall.rules.clone();
        let mine = of_program(&wall.rules, &file);
        assert_eq!(ids(&mine), ["a", "b"]);
        assert_eq!(stop(&mut wall, &notes, &file, &mine), Some(Done { well: 2, not: 0 }));
        assert_eq!(wall.asked, [("a".into(), false), ("b".into(), false)]);
        assert_eq!(of_program(&wall.rules, &file), []);
        assert_eq!(notes.read().unwrap().programs(), [file.clone()]);
        assert_eq!(allow(&mut wall, &notes, Some(&File::new(r"C:\Apps\other.exe").unwrap())), Some(Done::default()), "another app has nothing to get back");
        assert_eq!(allow(&mut wall, &notes, Some(&file)), Some(Done { well: 2, not: 0 }));
        assert_eq!(wall.rules, before, "everything as it was");
        assert!(notes.read().unwrap().is_empty());
        assert_eq!(allow(&mut wall, &notes, None), Some(Done::default()), "never what was off before");
    }

    #[test]
    fn a_rule_that_says_something_else_by_now_stays_off() {
        let (_place, notes) = Place::new("changed");
        let (mut wall, file) = (wall(), File::new(APP).unwrap());
        let mine = of_program(&wall.rules, &file);
        stop(&mut wall, &notes, &file, &mine).unwrap();
        wall.rules[0].text = wall.rules[0].text.replace(r"App=c:\apps\talk\talk.exe|", "");
        wall.rules.remove(1);
        wall.asked.clear();
        assert_eq!(allow(&mut wall, &notes, None), Some(Done::default()));
        assert!(wall.asked.is_empty() && notes.read().unwrap().is_empty());
    }

    #[test]
    fn what_did_not_work_is_said_and_noted_right() {
        let (_place, notes) = Place::new("stuck");
        let (mut wall, file) = (wall(), File::new(APP).unwrap());
        let mine = of_program(&wall.rules, &file);
        wall.stuck = vec!["b"];
        assert_eq!(stop(&mut wall, &notes, &file, &mine), Some(Done { well: 1, not: 1 }));
        assert_eq!(ids(&notes.read().unwrap().0), ["a"]);
        wall.stuck = vec!["a"];
        assert_eq!(allow(&mut wall, &notes, None), Some(Done { well: 0, not: 1 }));
        assert_eq!(ids(&notes.read().unwrap().0), ["a"], "it can be tried again");
        let codes = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(well, not)| Done { well, not }.code());
        assert_eq!(codes, [ended::NOTHING, 0, ended::FAILED, ended::PARTLY]);
    }

    #[test]
    fn nothing_happens_when_the_rules_or_the_notes_are_not_as_expected() {
        let (_place, notes) = Place::new("odd");
        let (mut wall, file) = (wall(), File::new(APP).unwrap());
        let mine = of_program(&wall.rules, &file);
        assert_eq!(stop(&mut wall, &notes, &file, &mine[..1]), None, "another rule came meanwhile");
        let busy = notes.lock().unwrap();
        assert_eq!(stop(&mut wall, &notes, &file, &mine), None, "one at a time");
        drop(busy);
        for bad in ["", "a\tb\n", "a\n end\n", "end\nend\n", "\tb\nend\n"] {
            fs::write(notes.file(), bad).unwrap();
            assert_eq!(notes.read(), None, "{bad:?}");
            assert_eq!(stop(&mut wall, &notes, &file, &mine), None);
            assert_eq!(allow(&mut wall, &notes, None), None);
        }
        assert!(wall.asked.is_empty());
        assert_eq!(Notes { guarded: true, folder: notes.folder.clone() }.read(), None, "a person could have written it");
    }

    #[test]
    fn some_programs_are_left_alone() {
        let essential = crate::essential();
        let never = |path: &str| never(&File::new(path).unwrap(), essential.as_ref());
        for path in [r"C:\Program Files\Tailscale\tailscaled.exe", r"C:\Program Files\Sunshine\sunshine.exe", r"D:\Tools\AnyDesk-1.exe", r"C:\Windows\System32\svchost.exe", r"C:\Program Files\Alefwall\alefwall.exe", r"C:\Program Files\Mullvad VPN\resources\mullvad-daemon.exe"] {
            assert!(never(path).is_some(), "{path}");
        }
        assert_eq!(never(r"C:\Apps\Talk\talk.exe"), None);
        // Under another name, through a folder that is a link.
        let place = std::env::temp_dir().join(format!("alefwall-never-{}", std::process::id()));
        let (real, link) = (place.join("Tailscale"), place.join("Talk"));
        fs::create_dir_all(&real).unwrap();
        fs::write(real.join("talk.exe"), "").unwrap();
        let made = std::process::Command::new("cmd").args(["/d", "/c", "mklink", "/J"]).args([&link, &real]).output().unwrap();
        assert!(made.status.success());
        let answer = never(link.join("talk.exe").to_str().unwrap());
        fs::remove_dir(&link).unwrap();
        fs::remove_dir_all(&place).unwrap();
        assert!(answer.is_some());
    }
}

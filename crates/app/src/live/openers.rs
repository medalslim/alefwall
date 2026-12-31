//! Which program opened another one. A VPN that leaves a program out also leaves out all that
//! this program opens, which surprises people. It is only said when it is certain: the one that
//! opened it still runs and is the same one, which the time of its start shows.

use std::{collections::{HashMap, HashSet}, path::{Path, PathBuf}};

use alefwall_core::programs::small;
use alefwall_tray::mullvad::Split;
use alefwall_watch::net::Running;

/// Seconds until Windows' list is read again.
const AGAIN: f64 = 30.0;
/// No real chain is as long.
const MOST: usize = 16;

struct Chain {
    path: PathBuf,
    start: i64,
    /// Who opened it, who opened that one, and so on, as far as it is certain.
    above: Vec<PathBuf>,
}

#[derive(Default)]
pub struct Openers {
    chains: HashMap<u32, Chain>,
    asked: HashSet<u32>,
    read: Option<f64>,
}

impl Openers {
    /// `wanted` are the programs to ask about, and `there` all that are online with their files.
    pub fn look(&mut self, wanted: &HashSet<u32>, there: &HashMap<u32, PathBuf>, time: f64, running: impl FnOnce() -> HashMap<u32, Running>, path: impl Fn(u32) -> Option<PathBuf>) {
        self.chains.retain(|pid, chain| there.get(pid) == Some(&chain.path));
        if wanted.is_empty() || wanted.is_subset(&self.asked) && self.read.is_some_and(|then| time - then < AGAIN) {
            return;
        }
        let all = running();
        for pid in wanted {
            let (Some(of), Some(one)) = (there.get(pid), all.get(pid)) else { continue };
            let above = climb(&all, *pid, &path);
            match self.chains.get_mut(pid) {
                // What was certain once stays so, also after the other one has ended.
                Some(old) if old.start == one.start => if above.len() > old.above.len() { old.above = above },
                _ => _ = self.chains.insert(*pid, Chain { path: of.clone(), start: one.start, above }),
            }
        }
        (self.asked, self.read) = (wanted.clone(), Some(time));
    }

    /// The nearest one above it that is on the VPN's list.
    pub fn listed(&self, pid: u32, split: &Split) -> Option<&Path> {
        self.chains.get(&pid)?.above.iter().find(|path| split.has(&path.to_string_lossy())).map(PathBuf::as_path)
    }
}

fn climb(all: &HashMap<u32, Running>, pid: u32, path: &impl Fn(u32) -> Option<PathBuf>) -> Vec<PathBuf> {
    let mut above = Vec::new();
    let mut child = all.get(&pid).filter(|one| !one.ended);
    while let Some(one) = child.filter(|_| above.len() < MOST) {
        // Windows gives numbers again, and then the new owner is younger than its "child".
        child = all.get(&one.parent).filter(|parent| !parent.ended && parent.start > 0 && parent.start < one.start);
        match child.and_then(|_| path(one.parent)) {
            Some(path) => above.push(path),
            None => break,
        }
    }
    above
}

/// Whether a program lies in the other one's folder, as its own helpers do.
pub fn is_beside(path: &str, opener: &Path) -> bool {
    let folder = opener.parent().filter(|folder| folder.parent().is_some());
    folder.is_some_and(|folder| small(path).starts_with(&(small(&folder.to_string_lossy()) + "\\")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOT: &str = "C:\\Bot\\Bot.exe";
    const WEB: &str = "C:\\Web\\web.exe";

    fn one(parent: u32, start: i64) -> Running {
        Running { session: 1, start, ended: false, parent }
    }

    fn file(pid: u32) -> Option<PathBuf> {
        Some(match pid { 10 => BOT, 20 | 21 => WEB, 5 => "C:\\Windows\\explorer.exe", _ => return None }.into())
    }

    fn ask(openers: &mut Openers, all: &[(u32, Running)], time: f64) -> bool {
        let all: HashMap<_, _> = all.iter().copied().collect();
        openers.look(&[21].into(), &[(21, WEB.into())].into(), time, || all, file);
        let split = Split { on: true, apps: vec!["c:\\bot\\BOT.exe".into()] };
        let found = openers.listed(21, &split);
        assert!(found.is_none_or(|path| path == Path::new(BOT)));
        assert_eq!(openers.listed(21, &Split { on: true, apps: vec![WEB.replace("web.exe", "other.exe")] }), None);
        found.is_some()
    }

    #[test]
    fn only_the_same_program_that_still_runs_counts() {
        // The part that goes online was opened by the browser, and that by the bot.
        let chain = [(5, one(4, 10)), (10, one(5, 100)), (20, one(10, 200)), (21, one(20, 300))];
        let with = |pid: u32, new: Running| chain.map(|(at, old)| (at, if at == pid { new } else { old }));
        let first = |all: &[(u32, Running)]| ask(&mut Openers::default(), all, 0.0);
        assert!(first(&chain));
        assert!(!first(&with(10, one(5, 250))), "another program got its number later");
        assert!(!first(&with(10, one(5, 200))), "nothing shows which came first");
        assert!(!first(&with(20, one(10, 301))), "the same one step below");
        assert!(!first(&with(10, Running { ended: true, ..one(5, 100) })), "it has ended");
        assert!(!first(&with(20, one(5, 200))), "the person opened it");
        assert!(!first(&chain[2..]) && !first(&[]), "it is gone, or Windows says nothing");
        assert!(!first(&[(21, one(21, 300))]) && !first(&with(20, one(21, 200))), "no way round in circles");
    }

    #[test]
    fn it_stays_said_for_the_same_program_only() {
        let chain = [(10, one(5, 100)), (20, one(10, 200)), (21, one(20, 300))];
        let mut openers = Openers::default();
        assert!(ask(&mut openers, &chain, 0.0));
        assert!(ask(&mut openers, &[], 5.0), "not read again yet");
        assert!(ask(&mut openers, &chain[1..], 40.0), "the bot has ended since");
        assert!(!ask(&mut openers, &[(20, one(5, 700)), (21, one(20, 800))], 80.0), "opened again by the person");
        // A new one is asked about at once.
        let asked = |openers: &mut Openers, wanted: &[u32], time| {
            let asked = std::cell::Cell::new(false);
            openers.look(&wanted.iter().copied().collect(), &[(20, WEB.into()), (21, WEB.into())].into(), time, || { asked.set(true); chain.into() }, file);
            asked.get()
        };
        assert!(!asked(&mut openers, &[21], 81.0) && asked(&mut openers, &[20, 21], 82.0) && !asked(&mut openers, &[20], 83.0) && !asked(&mut openers, &[], 900.0));
        // Windows gives numbers again. Nobody knows yet who opened the new one.
        assert!(ask(&mut openers, &chain, 950.0));
        openers.look(&[21].into(), &[(21, "C:\\Other\\other.exe".into())].into(), 951.0, || panic!("not read again yet"), file);
        assert_eq!(openers.listed(21, &Split { on: true, apps: vec![BOT.into()] }), None);
        openers.look(&HashSet::new(), &HashMap::new(), 952.0, HashMap::new, file);
        assert!(openers.chains.is_empty(), "nothing is kept of what is gone");
    }

    #[test]
    fn helpers_lie_beside_their_program() {
        assert!(is_beside("c:\\bot\\helper.exe", Path::new(BOT)) && is_beside("C:\\Bot\\new\\x.exe", Path::new(BOT)));
        assert!(!is_beside(WEB, Path::new(BOT)) && !is_beside("C:\\Bottle\\x.exe", Path::new(BOT)) && !is_beside(WEB, Path::new("C:\\bot.exe")));
    }

    /// On the PC it runs on: a test program was opened by something that still runs.
    #[test]
    fn windows_says_who_opened_this_test() {
        let all = alefwall_watch::net::running();
        assert!(!climb(&all, std::process::id(), &alefwall_watch::net::program).is_empty());
    }
}

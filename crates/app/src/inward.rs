//! "Stop other devices connecting" and "Allow again" on the Ports page. The window only asks.
//! The guard's program does it after Windows' own question, and works out itself what changes.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    fs,
    rc::Rc,
    time::{Duration, SystemTime},
};

use alefwall_guard::{ask::{self, Asked}, inward::{ALLOW, ALLOW_ALL, Notes, STOP, ended, never}};
use alefwall_rules::File;
use alefwall_service::who::Team;
use alefwall_watch::flows::Unread;
use slint::ComponentHandle;

use crate::{MainWindow, live::doors::{Opener, Part, Port}};

/// How long it may take until a change shows in the list of rules.
const REREAD: Duration = Duration::from_secs(5);

/// What the details of a port offer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Offer {
    #[default]
    Nothing,
    Stop,
    Allow,
}

#[derive(Default)]
pub struct Devices {
    /// Without the guard's program nobody could do it.
    team: Option<Team>,
    notes: Option<Notes>,
    /// When the note was last written, and the programs in it.
    seen: RefCell<(Option<SystemTime>, Vec<File>)>,
    /// Why a program is left alone. It doesn't change while the window is open.
    never: RefCell<HashMap<String, &'static str>>,
    busy: Cell<bool>,
}

impl Devices {
    pub fn new(team: Option<Team>) -> Rc<Self> {
        #[cfg(not(feature = "trial"))]
        let notes = team.as_ref().and_then(|_| alefwall_service::home::root()).map(|root| Notes::new(&root));
        #[cfg(feature = "trial")]
        let notes = team.as_ref().map(|team| Notes::practice(&team.folder));
        Rc::new(Self { team, notes, ..Self::default() })
    }

    /// The programs that Alefwall stopped other devices connecting to.
    pub fn stopped(&self) -> Vec<File> {
        let Some(notes) = &self.notes else { return Vec::new() };
        let written = fs::metadata(notes.file()).and_then(|about| about.modified()).ok();
        let mut seen = self.seen.borrow_mut();
        if seen.0 != written {
            *seen = (written, notes.read().map(|off| off.programs()).unwrap_or_default());
        }
        seen.1.clone()
    }

    /// The line in Settings, or nothing.
    pub fn words(&self) -> String {
        let mut names: Vec<String> = self.stopped().iter().map(short).collect();
        names.sort_unstable();
        names.dedup();
        names.join(", ")
    }

    /// What is offered for the app that has this port, and what is said about it.
    pub fn offer(&self, opener: &Opener, port: &Port, unread: Unread) -> (Offer, String) {
        let Some(file) = File::new(&opener.who.path).filter(|_| self.team.is_some()) else { return Default::default() };
        let stopped = self.stopped().contains(&file);
        // The rules are read again a moment after a change. Until then they aren't what they say.
        let just_now = stopped && self.seen.borrow().0.and_then(|written| written.elapsed().ok()).is_some_and(|ago| ago < REREAD);
        let own = !just_now && opener.part == Part::Open && port.causes.iter().any(|cause| cause.tied && !cause.fixed);
        if !own {
            let more = if !just_now && opener.part == Part::Open { " Another rule, which counts for other apps too, still lets them in." } else { "" };
            return if stopped { (Offer::Allow, format!("You stopped other devices connecting to this app.{more}")) } else { Default::default() };
        }
        let why = *self.never.borrow_mut().entry(file.path().into()).or_insert_with(|| never(&file, alefwall_guard::essential().as_ref()).unwrap_or_default());
        match (why, unread, opener.used) {
            ("", Unread::Nothing, false) => {}
            // It may be the very connection that somebody uses this PC with.
            ("", Unread::Nothing, true) => return (Offer::Nothing, "Another device is connected to this app right now, so Alefwall doesn't change its rule.".into()),
            ("", ..) => return (Offer::Nothing, "Windows didn't say whether another device is connected to this app, so Alefwall doesn't change its rule.".into()),
            (why, ..) => return (Offer::Nothing, why.into()),
        }
        let before = if stopped { "You stopped this before, but a rule of this app is on again.\n" } else { "" };
        (Offer::Stop, format!("{before}This app, or others from the same maker, may stop working. Windows asks you first."))
    }

    /// Asks Windows, on a thread of its own. `done` gets what to say, back on the window's thread.
    fn change(self: &Rc<Self>, window: &MainWindow, what: &'static str, file: Option<File>) {
        let Some(team) = self.team.clone().filter(|_| !self.busy.replace(true)) else { return };
        let weak = window.as_weak();
        let work = move || {
            let words = say(what, ask::about_devices(&team, what, file.as_ref()));
            let _ = weak.upgrade_in_event_loop(move |window| window.invoke_devices_changed(words.into()));
        };
        if std::thread::Builder::new().name("devices".into()).spawn(work).is_err() {
            window.invoke_devices_changed("Nothing was changed".into());
        }
    }
}

/// What a person calls a program, as far as its path says.
fn short(file: &File) -> String {
    let name = file.path().rsplit('\\').next().unwrap_or_default();
    name.rsplit_once('.').map_or(name, |(name, _)| name).into()
}

fn say(what: &str, answer: Result<u8, Asked>) -> &'static str {
    match (answer, what == STOP) {
        (Ok(0), true) => "Its rules in Windows Firewall are off now",
        (Ok(0), false) => "The rules that Alefwall turned off are on again",
        (Ok(ended::NOTHING), true) => "Nothing was changed: no rule is for this app alone",
        (Ok(ended::NOTHING), false) => "Nothing was turned on: the rules are gone or were changed since",
        (Ok(ended::PARTLY), _) => "Only some of the rules were changed. Look at Windows Firewall",
        (Ok(ended::NEVER), _) => "Nothing was changed: Alefwall leaves this app alone",
        (Ok(ended::FAILED), _) => "It didn't work. Look at Windows Firewall",
        (Ok(ask::COVERED) | Err(Asked::Covered), _) => "Nothing was changed: another window covered the question",
        (Ok(ask::DECLINED) | Err(_), _) => "Nothing was changed",
        (Ok(_), _) => "It didn't work. Look at Windows Firewall",
    }
}

/// Answers the clicks. `open` says which program the details are about.
pub fn answer(window: &MainWindow, devices: &Rc<Devices>, open: impl Fn() -> Option<File> + 'static, tell: impl Fn(&MainWindow, &str) + 'static) {
    let (weak, mine) = (window.as_weak(), devices.clone());
    window.on_change_devices(move |on| {
        if let (Some(window), Some(file)) = (weak.upgrade(), open()) {
            mine.change(&window, if on { ALLOW } else { STOP }, Some(file));
        }
    });
    let (weak, mine) = (window.as_weak(), devices.clone());
    window.on_allow_all_devices(move || {
        if let Some(window) = weak.upgrade() {
            mine.change(&window, ALLOW_ALL, None);
        }
    });
    let (weak, mine) = (window.as_weak(), devices.clone());
    window.on_devices_changed(move |words| {
        mine.busy.set(false);
        if let Some(window) = weak.upgrade() {
            tell(&window, &words);
            window.invoke_refresh();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::{doors::Cause, lines::Who};

    fn opener(part: Part, path: &str, used: bool) -> Opener {
        Opener { part, used, who: Who { path: path.into(), ..Who::default() }, ..Opener::default() }
    }

    fn port(tied: bool, fixed: bool) -> Port {
        Port { causes: [Cause { id: "a".into(), name: "A".into(), tied, limited: false, fixed }].into(), ..Port::default() }
    }

    fn devices(stopped: &[&str]) -> Devices {
        let team = Team { folder: "C:\\none".into(), pipe: "none".into(), guarded: true };
        let files = stopped.iter().map(|path| File::new(path).unwrap()).collect();
        // No file, so what is kept here stays.
        Devices { team: Some(team), notes: Some(Notes::new(std::path::Path::new("C:\\none"))), seen: RefCell::new((None, files)), ..Devices::default() }
    }

    const APP: &str = r"C:\Apps\Talk\talk.exe";

    #[test]
    fn stopping_is_only_offered_for_an_apps_own_rule() {
        let offer = |part, path: &str, used, tied, fixed| devices(&[]).offer(&opener(part, path, used), &port(tied, fixed), Unread::Nothing);
        assert_eq!(offer(Part::Open, APP, false, true, false).0, Offer::Stop);
        for (part, tied, fixed) in [(Part::Open, false, false), (Part::Open, true, true), (Part::Kept, true, false), (Part::Here, true, false), (Part::Unclear, true, false)] {
            assert_eq!(offer(part, APP, false, tied, fixed), Default::default());
        }
        for (path, used, says) in [(APP, true, "right now"), (r"C:\Program Files\Tailscale\tailscaled.exe", false, "VPN"), (r"C:\Apps\sunshine.exe", false, "reach the PC"), (r"C:\Windows\System32\a.exe", false, "part of Windows")] {
            let (what, words) = offer(Part::Open, path, used, true, false);
            assert!(what == Offer::Nothing && words.contains(says), "{path}: {words}");
        }
        assert_eq!(devices(&[]).offer(&opener(Part::Open, APP, false), &port(true, false), Unread::Some).0, Offer::Nothing);
        assert_eq!(Devices::default().offer(&opener(Part::Open, APP, false), &port(true, false), Unread::Nothing), Default::default());
    }

    #[test]
    fn afterwards_the_same_place_allows_it_again() {
        let mine = devices(&[&APP.to_uppercase()]);
        let offer = |part, tied| mine.offer(&opener(part, APP, false), &port(tied, false), Unread::Nothing);
        assert_eq!(offer(Part::Kept, false), (Offer::Allow, "You stopped other devices connecting to this app.".into()));
        assert!(offer(Part::Open, false).1.contains("still lets them in"));
        let (what, words) = offer(Part::Open, true);
        assert!(what == Offer::Stop && words.contains("is on again"));
        assert_eq!(mine.words().to_lowercase(), "talk");
        // Right after the change the old rules are still in the list.
        let root = std::env::temp_dir().join(format!("alefwall-devices-{}", std::process::id()));
        let notes = Notes::practice(&root);
        fs::create_dir_all(notes.file().parent().unwrap()).unwrap();
        fs::write(notes.file(), format!("a\tv2.33|Action=Allow|Active=FALSE|Dir=In|App={APP}|\nend\n")).unwrap();
        let mine = Devices { notes: Some(notes), ..devices(&[]) };
        assert_eq!(mine.offer(&opener(Part::Open, APP, false), &port(true, false), Unread::Nothing), (Offer::Allow, "You stopped other devices connecting to this app.".into()));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn every_end_is_told_and_only_a_good_one_as_good() {
        for code in 1..=255 {
            for what in [STOP, ALLOW] {
                let words = say(what, Ok(code));
                assert!(!words.contains("are off now") && !words.contains("are on again"), "{code}");
            }
        }
        assert_eq!(say(STOP, Err(Asked::Refused)), "Nothing was changed");
    }
}

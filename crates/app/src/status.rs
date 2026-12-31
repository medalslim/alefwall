//! The line at the top of the Apps page: whether anything needs the person's attention, and
//! what. Only one thing at a time, the worst.

use std::time::{Duration, Instant};

use alefwall_guard::wire::{Notice, State};
use alefwall_rules::Mode;
use alefwall_tray::guarding::Guarding;
use alefwall_watch::flows::Unread;

use crate::{blocking::Seen, book::{Note, What}, feed::Health, live, when};

/// At least this long between two changes, so that the line never flickers.
const STAYS: Duration = Duration::from_secs(3);

const RESTART: &str = "Restart the PC. If that doesn't help, add Alefwall again.";
const BLIND: &str = "Alefwall can't see your apps right now";
const PARTLY: &str = "Alefwall can't see everything right now";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd)]
#[repr(i32)]
pub enum Kind {
    #[default]
    Checking,
    Fine,
    Look,
    Bad,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub kind: Kind,
    pub title: String,
    pub line: String,
    pub button: &'static str,
    /// What to do, once the button was pressed.
    pub help: &'static str,
    /// The app that the button shows instead.
    pub app: Option<String>,
    /// The button turns blocking on.
    pub turns: bool,
}

fn told(kind: Kind, title: &str, line: &str, help: &'static str) -> Option<Status> {
    let button = if help.is_empty() { "" } else { "What to do" };
    Some(Status { kind, title: title.into(), line: line.into(), button, help, app: None, turns: false })
}

/// What is wrong with the part that blocks.
fn blocking(seen: &Seen) -> Option<Status> {
    use Kind::{Bad, Look};
    const NOT: &str = "Alefwall can't block right now";
    let status = match seen.guarding {
        Guarding::Away => return told(Bad, NOT, "The part that blocks isn't answering, so your apps may go online.", RESTART),
        Guarding::Stranger { runs } => return told(Bad, if runs { "Alefwall can't reach the part that blocks" } else { NOT }, if runs { "Another program took its place. What was blocked may stay blocked, but you can't change it here." } else { "Another program answered in place of the part that blocks." }, "Alefwall doesn't listen to that program. Restart the PC. If it happens again, check the PC with Windows Security."),
        Guarding::Said(status) => status,
        Guarding::None | Guarding::Asking => return None,
    };
    // Whatever was the reason, this is only said while it's true.
    let off = status.state == State::Off;
    let so = |yes: &'static str| if off { yes } else { "Some apps may not be blocked." };
    match status.notice {
        _ if status.state == State::Problem => told(Bad, NOT, "Your apps may go online.", "Alefwall tries again by itself. If this stays, restart the PC."),
        Some(Notice::LostRules) => told(Bad, "Your rules can't be read", so("Nothing is blocked right now."), "Choose the apps again, then turn Alefwall on."),
        Some(Notice::NewerRules) => told(Bad, "Your rules can't be read", so("Nothing is blocked right now."), "A newer Alefwall made these rules. Add the newer Alefwall again."),
        Some(Notice::NoReset) => told(Bad, NOT, so("The emergency reset is missing, so nothing is blocked."), "Add Alefwall again, then turn it on."),
        Some(Notice::SomeRules) => told(Look, "Some of your rules are lost", "The others are used.", "Look at the blocked apps, and add what is missing."),
        Some(Notice::OlderRules) => told(Look, "Your last rule change is lost", "The rules from before it are used.", "Look at the blocked apps, and change what is missing."),
        Some(Notice::WasReset) if off => told(Look, "Alefwall turned itself off", "The emergency reset was used, so nothing is blocked.", "Turn Alefwall on again when your internet works."),
        Some(Notice::WasReset) => None,
        Some(Notice::Unconfirmed) if off => Some(Status { kind: Look, title: "Blocking was turned off because nobody confirmed it".into(), line: "Nothing is blocked. You can turn it on again.".into(), button: "Turn on", help: "", app: None, turns: true }),
        Some(Notice::TakenBack) if off => Some(Status { kind: Look, title: "Blocking was turned off again right after it was turned on".into(), line: "Nothing is blocked. You can turn it on again.".into(), button: "Turn on", help: "", app: None, turns: true }),
        Some(Notice::Unconfirmed | Notice::TakenBack) => None,
        None if status.state == State::On && !seen.unheld.is_empty() => {
            let mut names: Vec<_> = seen.unheld.values().collect();
            names.sort();
            names.dedup();
            let who = if let [one] = names[..] { one.clone() } else { format!("{} apps", names.len()) };
            let line = if names.len() == 1 { "It may go online." } else { "They may go online." };
            told(Bad, &format!("{who} can't be blocked"), line, "")
        }
        None => None,
    }
}

/// What keeps Alefwall from seeing the apps.
fn sight(feed: Health, service: live::Health, unread: Unread) -> Option<Status> {
    use Kind::{Bad, Look};
    match (feed, service) {
        (Health::Stopped, _) => told(Bad, BLIND, "This list is old.", "Close Alefwall and open it again."),
        _ if unread == Unread::All => told(Bad, BLIND, "Windows couldn't list the connections.", "Alefwall tries again by itself. If this stays, restart the PC."),
        (_, live::Health::Away) => told(Bad, PARTLY, "Its service isn't answering, so new activity may be missing.", RESTART),
        (_, live::Health::Stranger) => told(Bad, PARTLY, "Another program answered in place of its service.", "Alefwall doesn't listen to that program. Restart the PC. If it happens again, check the PC with Windows Security."),
        (_, live::Health::NotSaving) => told(Look, "Your history isn't being saved", "You see new activity, but Alefwall can't keep it.", "Make sure that the disk isn't full. If this stays, restart the PC."),
        _ => None,
    }
}

/// Two VPNs at once. Whether they do block each other can't be seen without trying.
pub fn two_vpns() -> Status {
    Status {
        kind: Kind::Look, title: "Two VPNs are on and may block each other".into(), line: "Some apps may not get online.".into(),
        button: "What to do", help: "Turn one of them off in its own app.", app: None, turns: false,
    }
}

/// The worst thing that is wrong with Alefwall itself. Nothing if all is well.
pub fn trouble(feed: Health, service: live::Health, seen: Option<&Seen>, unread: Unread) -> Option<Status> {
    let (blocking, sight) = (seen.and_then(blocking), sight(feed, service, unread));
    match (blocking, sight) {
        (Some(blocking), Some(sight)) => Some(if sight.kind > blocking.kind { sight } else { blocking }),
        (blocking, sight) => blocking.or(sight),
    }
}

/// Apps that were chosen while blocking is off, by name. Nothing stops them yet.
pub fn marked(names: &[&str]) -> Option<Status> {
    let (title, line) = match names {
        [] => return None,
        [one] => ("1 app is marked, but blocking is off".into(), format!("{one} can still go online.")),
        more => (format!("{} apps are marked, but blocking is off", more.len()), "They can still go online.".into()),
    };
    Some(Status { kind: Kind::Look, title, line, button: "Turn on", help: "", app: None, turns: true })
}

/// The apps that are worth a look, the newest first, as (key, name, note).
pub fn look(notes: &[(&str, &str, &Note)]) -> Option<Status> {
    let (key, name, note) = notes.first()?;
    let mut keys: Vec<_> = notes.iter().map(|(key, ..)| *key).collect();
    keys.sort_unstable();
    keys.dedup();
    let one = keys.len() == 1;
    let line = match &note.what {
        What::Uploads(_) => format!("{name} sent more than usual."),
        What::New if note.words.starts_with("Its signature") => format!("{name} is new, and its signature isn't valid."),
        What::New => format!("{name} is new and has no signature."),
        What::Odd => format!("{name} has a path that looks like another one."),
        What::Skips { name: by, .. } => format!("{name} skips the VPN because {by} opened it."),
    };
    let title = if one { "1 app is worth a look".into() } else { format!("{} apps are worth a look", keys.len()) };
    Some(Status { kind: Kind::Look, title, line, button: if one { "Show it" } else { "Show them" }, help: "", app: Some((*key).into()), turns: false })
}

/// Which mode Alefwall is in, in one short sentence. `until` is the end of a pause.
pub fn mode(guarding: Guarding, until: Option<u64>) -> String {
    match guarding {
        Guarding::Asking => String::new(),
        Guarding::Said(status) => match status.state {
            State::Paused(_) => until.map_or("Paused.".into(), |until| format!("Paused until {}.", when::clock(until))),
            State::On if status.mode == Mode::AskFirst => "Asking about new apps.".into(),
            State::On => match status.blocks.saturating_sub(status.unheld) {
                0 if !status.shield.is_off() => "Only the privacy shield blocks.".into(),
                0 => "No app is blocked.".into(),
                1 => "Blocking 1 app.".into(),
                more => format!("Blocking {more} apps."),
            },
            State::Off => "Blocking is off.".into(),
            State::Problem => String::new(),
        },
        Guarding::None => "Blocking is off.".into(),
        Guarding::Away | Guarding::Stranger { .. } => String::new(),
    }
}

/// The line that is shown now.
#[derive(Default)]
pub struct Shown {
    now: Status,
    since: Option<Instant>,
    until: Option<u64>,
}

impl Shown {
    /// The same status a little later. It stays for a moment, except while still checking, and
    /// except for marked apps: that comes and goes with a click.
    pub fn show(&mut self, new: Status, now: Instant) -> &Status {
        let early = self.since.is_some_and(|since| now.duration_since(since) < STAYS);
        if new != self.now && (!early || self.now.kind == Kind::Checking || self.now.turns != new.turns) {
            (self.now, self.since) = (new, Some(now));
        }
        &self.now
    }

    pub fn app(&self) -> Option<String> {
        self.now.app.clone()
    }

    /// When a pause ends. The minutes left are rounded, so one more or less is the same.
    pub fn until(&mut self, guarding: Guarding, minute: u64) -> Option<u64> {
        let end = match guarding {
            Guarding::Said(status) => match status.state {
                State::Paused(left) => Some(minute + left.div_ceil(60)),
                _ => None,
            },
            _ => None,
        };
        self.until = match (self.until, end) {
            (Some(old), Some(new)) if old.abs_diff(new) <= 1 => Some(old),
            _ => end,
        };
        self.until
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, sync::Arc};

    use super::*;
    use alefwall_guard::wire;

    fn guard(state: State, notice: Option<Notice>, blocks: u32) -> Seen {
        let mode = if state == State::Off { Mode::Off } else { Mode::BlockChosen };
        let status = wire::Status { state, mode, rules: blocks, blocks, unheld: 0, pause_in: 0, notice, shield: Default::default(), shield_loose: Default::default(), unconfirmed: None, may_confirm: false, always_asks: false };
        Seen { guarding: Guarding::Said(status), ..Seen::default() }
    }

    fn all(feed: Health, service: live::Health, seen: &Seen) -> Option<Status> {
        trouble(feed, service, Some(seen), Unread::Nothing)
    }

    #[test]
    fn it_says_that_nothing_is_blocked_only_when_that_is_true() {
        for notice in [Notice::LostRules, Notice::NewerRules, Notice::WasReset, Notice::NoReset, Notice::Unconfirmed, Notice::TakenBack, Notice::OlderRules, Notice::SomeRules] {
            for state in [State::On, State::Paused(60), State::Problem] {
                let said = all(Health::Fine, live::Health::Fine, &guard(state, Some(notice), 2));
                assert!(said.is_none_or(|said| !said.line.contains("othing is blocked")), "{notice:?} {state:?}");
            }
        }
        let lost = all(Health::Fine, live::Health::Fine, &guard(State::Off, Some(Notice::LostRules), 0)).unwrap();
        assert_eq!((lost.kind, &*lost.title, &*lost.line, lost.button), (Kind::Bad, "Your rules can't be read", "Nothing is blocked right now.", "What to do"));
    }

    #[test]
    fn whatever_alefwall_cannot_see_is_never_fine() {
        let well = guard(State::Off, None, 0);
        assert_eq!(all(Health::Fine, live::Health::Fine, &well), None);
        for (feed, service) in [(Health::Stopped, live::Health::Fine), (Health::Fine, live::Health::Away), (Health::Fine, live::Health::Stranger)] {
            let said = all(feed, service, &well).unwrap();
            assert!(said.kind == Kind::Bad && said.title.starts_with("Alefwall can't see") && !said.help.is_empty());
        }
        assert_eq!(trouble(Health::Fine, live::Health::Fine, None, Unread::All).unwrap().title, BLIND);
        for guarding in [Guarding::Away, Guarding::Stranger { runs: false }] {
            assert_eq!(all(Health::Fine, live::Health::Fine, &Seen { guarding, ..Seen::default() }).unwrap().kind, Kind::Bad);
        }
    }

    #[test]
    fn the_worst_one_wins() {
        let reset = guard(State::Off, Some(Notice::WasReset), 0);
        assert_eq!(all(Health::Stopped, live::Health::Fine, &reset).unwrap().title, BLIND);
        assert_eq!(all(Health::Stopped, live::Health::Fine, &guard(State::Problem, None, 1)).unwrap().title, "Alefwall can't block right now");
        assert_eq!(all(Health::Fine, live::Health::NotSaving, &reset).unwrap().title, "Alefwall turned itself off");
    }

    #[test]
    fn apps_that_cannot_be_blocked_are_named_once() {
        let mut seen = guard(State::On, None, 2);
        seen.unheld = Arc::new(BTreeMap::from([("a".into(), "Talk".into()), ("b".into(), "Talk".into())]));
        assert_eq!(all(Health::Fine, live::Health::Fine, &seen).unwrap().title, "Talk can't be blocked");
    }

    #[test]
    fn several_notes_about_one_app_are_one_app() {
        let note = |what, words: &str| Note { app: 0, minute: 0, what, title: String::new(), words: words.into() };
        let (new, sent) = (note(What::New, "It has no signature, so"), note(What::Uploads(Vec::new()), ""));
        let one = look(&[("k", "helper.exe", &new), ("k", "helper.exe", &sent)]).unwrap();
        assert_eq!((&*one.title, &*one.line, one.button), ("1 app is worth a look", "helper.exe is new and has no signature.", "Show it"));
        let two = look(&[("t", "Talk", &sent), ("k", "helper.exe", &new)]).unwrap();
        assert_eq!((&*two.title, &*two.line, two.button, two.app.as_deref()), ("2 apps are worth a look", "Talk sent more than usual.", "Show them", Some("t")));
        assert_eq!(look(&[]), None);
    }

    #[test]
    fn marked_apps_are_never_called_blocked() {
        assert_eq!(marked(&[]), None);
        let one = marked(&["Talk"]).unwrap();
        assert_eq!((one.kind, &*one.title, &*one.line, one.button, one.turns), (Kind::Look, "1 app is marked, but blocking is off", "Talk can still go online.", "Turn on", true));
        assert_eq!(marked(&["Talk", "Mail"]).unwrap().title, "2 apps are marked, but blocking is off");
        // It goes as soon as blocking is on.
        let (mut shown, start) = (Shown::default(), Instant::now());
        assert!(shown.show(one, start).turns);
        assert!(!shown.show(Status { kind: Kind::Fine, ..Status::default() }, start + Duration::from_millis(100)).turns);
    }

    #[test]
    fn the_mode_is_said_in_plain_words() {
        let words = |state, blocks| mode(guard(state, None, blocks).guarding, None);
        assert_eq!([words(State::Off, 3), words(State::On, 0), words(State::On, 1), words(State::On, 2)], ["Blocking is off.", "No app is blocked.", "Blocking 1 app.", "Blocking 2 apps."]);
        assert!(mode(guard(State::Paused(60), None, 1).guarding, Some(870)).starts_with("Paused until "));
    }

    #[test]
    fn it_does_not_flicker() {
        let (mut shown, start) = (Shown::default(), Instant::now());
        let at = |ms| start + Duration::from_millis(ms);
        let of = |title: &str| Status { kind: Kind::Fine, title: title.into(), ..Status::default() };
        // The first one doesn't wait.
        assert_eq!(shown.show(of("a"), at(0)).title, "a");
        assert_eq!(shown.show(of("b"), at(1_000)).title, "a");
        assert_eq!(shown.show(of("a"), at(2_000)).title, "a");
        assert_eq!(shown.show(of("b"), at(3_000)).title, "b");
        // The end of a pause stays the same although the minutes left are rounded.
        let paused = |left| guard(State::Paused(left), None, 1).guarding;
        assert_eq!([shown.until(paused(300), 100), shown.until(paused(300), 101), shown.until(paused(240), 101)], [Some(105); 3]);
        assert_eq!((shown.until(Guarding::None, 102), shown.until(paused(3600), 102)), (None, Some(162)));
    }
}

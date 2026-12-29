//! The window's side of the guard, the small service that blocks the apps the person chose.
//! The window only asks, on a thread of its own, and shows as blocked only what the guard says
//! that it blocks.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc::{self, Receiver, RecvTimeoutError, Sender}},
    thread,
    time::{Duration, Instant},
};

use alefwall_core::{GUARD_NAME, exact::is_odd};
use alefwall_guard::{
    GUARD_FILE,
    ask::{Asked, let_windows_ask},
    link::{self, Link, Trouble},
    wire::{App, Big, MOST_UNBLOCKED, No, Notice, Order, Reply, State, Status, Stop, Summary},
};
use alefwall_rules::{Action, Essential, File, MOST_BYTES, Mode, Refused, Shield};
use alefwall_service::{link::{installed, runs}, who::{Team, only_administrators_change}};
use alefwall_tray::guarding::{Button, Guarding, Light, minutes};

use crate::{live, safety::locked, web};

/// "Block chosen apps".
pub const TURN_ON: Order = Order::TurnOn { mode: Mode::BlockChosen };
/// Between two looks for the shared web program.
const WEB: Duration = Duration::from_secs(10);

/// Something the person clicked on.
pub enum Wish {
    /// All programs of one row.
    Block { name: String, files: Vec<File> },
    /// The same, and then turns blocking on. Whoever is asked about every change is asked twice.
    BlockAndTurnOn { name: String, files: Vec<File> },
    /// Windows asks, once for all that follow each other quickly.
    Allow { name: String, files: Vec<File> },
    Simple(Order),
    /// Windows asks before one of these happens.
    Big(Big),
    /// Writes the rules to a new file in this folder.
    Export(PathBuf),
    /// Looks at a file with rules. Nothing changes before the person has seen what is in it.
    Import(PathBuf),
    /// Yes to what the import would do.
    Approve(u32),
    /// Windows has asked, and this came of it.
    Asked { number: u32, answer: Asked, after: After },
}

/// What follows once Windows has asked.
#[derive(Clone, Debug)]
pub enum After {
    Say(&'static str),
    /// This app is blocked, and Undo frees these files. `on`: blocking is turned on next.
    Blocked { name: String, files: Vec<File>, new: Vec<File>, on: bool },
    /// The app was marked before, and blocking was to be turned on.
    TurnedOn { name: String, files: Vec<File>, new: Vec<File> },
    /// These apps are free again.
    Allowed(Vec<App>),
    /// The rules are ready, and go into this folder.
    Save(PathBuf),
}

/// What came of a wish.
pub enum Told {
    Said { words: String, undo: Option<Wish> },
    /// The person has to look at this before the import goes on.
    Look { number: u32, summary: Summary },
}

#[derive(Clone, Default, PartialEq)]
pub struct Seen {
    pub guarding: Guarding,
    /// By the app's key, from the rules.
    pub rules: Arc<HashMap<String, Action>>,
    /// The files of those apps, so that all of them can be shown.
    pub files: Arc<Vec<PathBuf>>,
    /// Apps that should be blocked, and can't be: their names, by key.
    pub unheld: Arc<BTreeMap<String, String>>,
    /// The apps that were stopped lately, the latest first.
    pub stopped: Arc<Vec<Stopped>>,
    /// Blocked apps that go online through Windows' shared web program, by key, with that
    /// program. Once seen, it counts until the window closes.
    pub web: Arc<BTreeMap<String, File>>,
    /// Windows is asking the person.
    pub asking: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stopped {
    pub name: String,
    /// Its programs, and the minutes since each one tried.
    pub keys: Vec<(String, u64)>,
    pub times: u32,
    /// Minutes since the last one did.
    pub ago: u64,
}

/// An app and its helpers have one name, and are one line.
fn together(all: Vec<Stop>) -> Vec<Stopped> {
    let mut lines: Vec<Stopped> = Vec::new();
    for one in all {
        let key = (one.file.key(), one.ago / 60);
        match lines.iter_mut().find(|line| line.name == one.name) {
            Some(line) => {
                line.times = line.times.saturating_add(one.times);
                line.keys.push(key);
            }
            None => lines.push(Stopped { name: one.name, keys: vec![key], times: one.times, ago: one.ago / 60 }),
        }
    }
    lines
}

/// An app that was chosen while blocking is off. It still goes online.
const MARKED: &str = "Will be blocked when you turn blocking on";

/// Whether an app is blocked, for the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    Free,
    /// The guard stops it now.
    Blocked,
    /// It would, if it were on.
    Chosen,
    /// It should, but the guard can't.
    Loose,
}

impl Hold {
    /// The app's own program is the first and decides, or a helper that can't be blocked would
    /// leave no way to allow the app again. Also whether a helper is held otherwise.
    pub fn of_row(mut all: impl Iterator<Item = Self>) -> (Self, bool) {
        let own = all.next().unwrap_or(Self::Free);
        let free = |hold| matches!(hold, Self::Free | Self::Loose);
        (own, all.any(|helper| free(helper) != free(own)))
    }

    /// What the list says about a row that is held, or has a helper that is.
    pub fn words(self, mixed: bool, light: Light) -> Option<&'static str> {
        Some(match self {
            Self::Free if mixed => match light {
                Light::On => "A helper is blocked",
                Light::Paused => "A helper is blocked after the pause",
                _ => "A helper is marked",
            },
            Self::Free => return None,
            Self::Loose => "Can't be blocked",
            Self::Blocked if mixed => "Blocked, but a helper isn't",
            Self::Blocked => "Blocked by you",
            Self::Chosen if light == Light::Paused => "Blocked after the pause",
            Self::Chosen if light == Light::Problem => "Can't be blocked right now",
            Self::Chosen => MARKED,
        })
    }
}

/// What came of blocking an app, by how its own program and then its helpers are held.
fn outcome(name: &str, all: &[Hold], light: Light) -> String {
    let when = match light {
        Light::Paused => "after the pause",
        Light::Problem => "once Alefwall can block again",
        _ => "when you turn blocking on",
    };
    let free = all.iter().skip(1).filter(|hold| matches!(hold, Hold::Free | Hold::Loose)).count();
    let but = match free {
        0 => String::new(),
        1 => ", but one of its helper programs isn't".into(),
        many => format!(", but {many} of its helper programs aren't"),
    };
    match all.first() {
        Some(Hold::Blocked) => format!("{name} is blocked{but}"),
        Some(Hold::Chosen) => format!("{name} will be blocked {when}{}", but.replace("isn't", "won't be").replace("aren't", "won't be")),
        Some(Hold::Loose) => format!("{name} can't be blocked, so it may go online"),
        Some(Hold::Free) | None => format!("{name} couldn't be blocked"),
    }
}

/// The words under "Blocking is off. Turn it on now?".
pub fn about_turning_on(name: &str, marked: usize, twice: bool) -> String {
    let mut words = format!("{name} can still go online until blocking is on.");
    match marked {
        0 => {}
        1 => words += " The other app you marked will be blocked too.",
        more => words += &format!(" The {more} other apps you marked will be blocked too."),
    }
    if twice {
        words += " Windows will ask you twice.";
    }
    words
}

/// The words under "Is everything still working?".
pub fn about_confirming(left: u64) -> String {
    let left = if left == 1 { "1 second".into() } else { format!("{left} seconds") };
    format!("Try a website and anything else you need. Without an answer, blocking turns itself off in {left}.")
}

/// How many apps these programs are, by name.
fn count(apps: &[App]) -> usize {
    apps.iter().map(|app| &app.name).collect::<HashSet<_>>().len()
}

impl Seen {
    pub fn status(&self) -> Option<Status> {
        match self.guarding {
            Guarding::Said(status) => Some(status),
            _ => None,
        }
    }

    /// Nobody has chosen anything on this PC, as far as is known now.
    pub fn is_untouched(&self) -> bool {
        match self.guarding {
            Guarding::Asking => true,
            Guarding::Said(status) => status.state == State::Off && status.rules == 0 && status.notice.is_none() && status.shield.is_off(),
            _ => false,
        }
    }

    /// Blocking is off, and one click could turn it on.
    pub fn can_turn_on(&self) -> bool {
        self.guarding.button() == Some(Button::TurnOn)
    }

    /// Whether it still goes online through the shared web program, which isn't blocked.
    pub fn leaks(&self, file: &File) -> bool {
        self.web.get(&file.key()).is_some_and(|web| self.hold(web) != Hold::Blocked)
    }

    pub fn hold(&self, file: &File) -> Hold {
        let Some(status) = self.status() else { return Hold::Free };
        let stopped = match self.rules.get(&file.key()) {
            Some(Action::Block) => true,
            Some(Action::Allow) => false,
            None => status.mode == Mode::AskFirst,
        };
        match status.state {
            _ if !stopped => Hold::Free,
            State::On if self.unheld.contains_key(&file.key()) => Hold::Loose,
            State::On => Hold::Blocked,
            _ => Hold::Chosen,
        }
    }

    /// What is worth a line above the list.
    pub fn trouble(&self) -> String {
        if let (Guarding::Said(Status { state: State::On, notice: None, .. }), Some(first)) = (self.guarding, self.unheld.values().min()) {
            // Several programs can have one name.
            let more = self.unheld.values().filter(|name| *name != first).collect::<HashSet<_>>().len();
            let who = if more == 0 { first.clone() } else { format!("{first} and {more} more") };
            return format!("{who} can't be blocked, so it may go online.");
        }
        self.known_trouble().into()
    }

    fn known_trouble(&self) -> &'static str {
        match self.guarding {
            Guarding::Away => "The part of Alefwall that blocks isn't answering, so apps may not be blocked.",
            Guarding::Stranger { runs: true } => "Another program took the place of the part that blocks. What was blocked may stay blocked, but you can't change it here.",
            Guarding::Stranger { runs: false } => "Another program answered in place of the part that blocks, so apps may not be blocked.",
            Guarding::Said(Status { state: State::Problem, .. }) => "Alefwall can't block right now, so apps may go online.",
            Guarding::Said(Status { notice: Some(notice), .. }) => match notice {
                Notice::OlderRules => "Your rules couldn't be read, so the ones from before the last change are used.",
                Notice::SomeRules => "Some of your rules were damaged and are gone. The others are used.",
                Notice::LostRules => "Your rules couldn't be read, so nothing is blocked. Choose the apps again.",
                Notice::NewerRules => "A newer Alefwall made your rules. This one can't read them, so nothing is blocked. Add the newer Alefwall again.",
                Notice::WasReset => "The emergency reset was used, so Alefwall turned itself off.",
                Notice::Unconfirmed => "Blocking was turned off because nobody confirmed it.",
                Notice::TakenBack => "Blocking was turned off again right after it was turned on.",
                Notice::NoReset => "The emergency reset is missing, so Alefwall blocks nothing. Add Alefwall again, then turn it on.",
            },
            _ => "",
        }
    }
}

#[derive(Clone)]
pub struct Blocking {
    seen: Arc<Mutex<Seen>>,
    wishes: Sender<Wish>,
}

/// What the thread works with.
struct Worker {
    team: Team,
    link: Option<Link>,
    seen: Arc<Mutex<Seen>>,
    wishes: Sender<Wish>,
    /// How many looks ago the rules were read.
    rules_age: u32,
    /// The last look for the shared web program.
    web_seen: Option<Instant>,
    /// Apps to unblock, and since when no other was added.
    unblock: Vec<App>,
    since: Instant,
}

/// Looks between two times that all rules are read, in case another person changed one.
const READ_AGAIN: u32 = 15;
/// How long to wait for another app to unblock before Windows asks.
const GATHER: Duration = Duration::from_millis(1500);

/// Whether this copy of the window has a guard: installed, and out of others' reach.
pub fn find() -> Option<Team> {
    let team = link::team()?;
    let ours = installed(GUARD_NAME) && only_administrators_change(&team.folder) && team.folder.join(GUARD_FILE).is_file();
    ours.then_some(team)
}

/// The guard of a test.
#[cfg(feature = "trial")]
pub fn practice() -> Option<Team> {
    let text = std::env::var("ALEFWALL_TRIAL_GUARD").ok()?;
    let (folder, pipe) = text.split_once('|')?;
    Some(Team::practice(folder.into(), format!(r"\\.\pipe\{pipe}")))
}

impl Blocking {
    /// `tell` is called on the thread that talks: with nothing when there is something new to
    /// see, and otherwise with what came of a wish.
    pub fn start(team: Team, tell: impl Fn(Option<Told>) + Send + 'static) -> Self {
        let (wishes, asked) = mpsc::channel();
        let seen = Arc::new(Mutex::new(Seen { guarding: Guarding::Asking, ..Seen::default() }));
        let mut worker = Worker { team, link: None, seen: seen.clone(), wishes: wishes.clone(), rules_age: READ_AGAIN, web_seen: None, unblock: Vec::new(), since: Instant::now() };
        let run = move || worker.run(&asked, tell);
        if thread::Builder::new().name("blocking".into()).stack_size(512 * 1024).spawn(run).is_err() {
            locked(&seen).guarding = Guarding::Away;
        }
        Self { seen, wishes }
    }

    pub fn seen(&self) -> Seen {
        locked(&self.seen).clone()
    }

    pub fn wish(&self, wish: Wish) {
        let _ = self.wishes.send(wish);
    }

    /// For the list, which also shows apps that have a rule and were not online for long.
    pub fn files(&self) -> Arc<Vec<PathBuf>> {
        locked(&self.seen).files.clone()
    }
}

impl Worker {
    fn run(&mut self, asked: &Receiver<Wish>, tell: impl Fn(Option<Told>)) {
        loop {
            if self.look() {
                tell(None);
            }
            let counting = locked(&self.seen).guarding.asks().is_some();
            let every = if counting { 1 } else if live::pause() > Duration::from_secs(1) { 10 } else { 2 };
            // Not while Windows is asking. Those that came meanwhile are next.
            let gathering = !self.unblock.is_empty() && !locked(&self.seen).asking;
            if gathering && self.since.elapsed() >= GATHER {
                let apps = std::mem::take(&mut self.unblock);
                if let Some(told) = self.propose(Big::Unblock { apps: apps.clone() }, After::Allowed(apps)) {
                    tell(Some(told));
                }
                continue;
            }
            let wait = if gathering { GATHER.saturating_sub(self.since.elapsed()) } else { Duration::from_secs(every) };
            match asked.recv_timeout(wait) {
                Ok(wish) => {
                    let told = self.follow(wish);
                    self.rules_age = READ_AGAIN;
                    // First what is true now, then the words about it.
                    self.look();
                    tell(told);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn ask(&mut self, order: &Order) -> Result<Reply, Trouble> {
        // The guard hangs up on one that was quiet for long or asked a lot, so once more then.
        if let Some(mut link) = self.link.take()
            && let Ok(reply) = link.ask(order)
        {
            self.link = Some(link);
            return Ok(reply);
        }
        let mut link = Link::open(&self.team)?;
        let reply = link.ask(order)?;
        self.link = Some(link);
        Ok(reply)
    }

    /// Asks how it is, and for the rules if they may have changed. Returns whether anything is new.
    fn look(&mut self) -> bool {
        let status = self.status();
        let before = locked(&self.seen).clone();
        let mut now = Seen { guarding: Guarding::from(status, || runs(GUARD_NAME)), ..before.clone() };
        let about = |seen: &Seen| seen.status().map(|status| (status.mode, status.rules, status.blocks, status.unheld, status.notice));
        self.rules_age += 1;
        // Others can take the place of those that can't be blocked, and their number stays.
        let loose = now.status().is_some_and(|status| status.unheld > 0);
        if loose || !before.unheld.is_empty() {
            let unheld = if loose { self.link.as_mut().map_or(Err(Trouble::Away), Link::unheld) } else { Ok(Vec::new()) };
            match unheld {
                Ok(apps) => {
                    let apps: BTreeMap<_, _> = apps.into_iter().map(|app| (app.file.key(), app.name)).collect();
                    if apps != *before.unheld {
                        now.unheld = Arc::new(apps);
                    }
                }
                Err(_) => {
                    self.link = None;
                    now.guarding = Guarding::Away;
                }
            }
        }
        if now.status().is_some() && (self.rules_age > READ_AGAIN || about(&now) != about(&before)) {
            self.rules_age = 0;
            match self.link.as_mut().map(Link::rules) {
                Some(Ok(rules)) => {
                    let all: HashMap<_, _> = rules.iter().map(|rule| (rule.file.key(), rule.action)).collect();
                    if all != *before.rules {
                        now.files = Arc::new(rules.iter().map(|rule| rule.file.path().into()).collect());
                        now.rules = Arc::new(all);
                    }
                }
                _ => {
                    self.link = None;
                    now.guarding = Guarding::Away;
                }
            }
        }
        // Also after a rule is gone, because it was still stopped before.
        if now.status().is_some_and(|status| status.rules > 0 || !status.shield.is_off()) || !before.stopped.is_empty() {
            if let Ok(Reply::Stopped(all)) = self.ask(&Order::Stopped) {
                let all = together(all);
                if all != *before.stopped {
                    now.stopped = Arc::new(all);
                }
            } else {
                // Without an answer the times would grow old and still say "just now".
                now.stopped = Arc::default();
            }
        }
        if now.status().is_some_and(|status| status.blocks > 0) && self.web_seen.is_none_or(|when| when.elapsed() >= WEB) {
            self.web_seen = Some(Instant::now());
            let mut all = (*before.web).clone();
            all.extend(web::users());
            if all != *before.web {
                now.web = Arc::new(all);
            }
        }
        let new = now != before;
        // Only this thread changes it, except for `asking`, which it also set itself.
        *locked(&self.seen) = now;
        new
    }

    fn status(&mut self) -> Result<Status, Trouble> {
        match self.ask(&Order::Status)? {
            Reply::Status(status) => Ok(status),
            _ => Err(Trouble::Nonsense),
        }
    }

    fn follow(&mut self, wish: Wish) -> Option<Told> {
        let say = |words: String| Some(Told::Said { words, undo: None });
        match wish {
            Wish::Block { name, files } => self.block(name, files, false),
            Wish::BlockAndTurnOn { name, files } => self.block(name, files, true),
            Wish::Allow { name, files } => {
                for file in files {
                    if self.unblock.len() < MOST_UNBLOCKED && self.unblock.iter().all(|app| app.file.key() != file.key()) {
                        self.unblock.push(App { name: name.clone(), file });
                    }
                }
                self.since = Instant::now();
                say(match count(&self.unblock) {
                    1 => format!("Windows will ask you before {name} is allowed"),
                    apps => format!("Windows will ask you once for {apps} apps"),
                })
            }
            Wish::Simple(Order::Propose(big)) => self.follow(Wish::Big(big)),
            Wish::Simple(Order::TurnOn { mode: Mode::BlockChosen }) if self.always_asks() => self.propose(Big::TurnOn, After::Say("Alefwall is on")),
            Wish::Simple(Order::Resume) if self.always_asks() => self.propose(Big::Resume, After::Say("Alefwall is on again")),
            Wish::Simple(Order::Shield(parts)) if self.always_asks() => self.propose(Big::Shield(parts), After::Say(shield_words(parts, self.paused()))),
            Wish::Simple(Order::ForgetStopped) => {
                let _ = self.ask(&Order::ForgetStopped);
                None
            }
            Wish::Simple(order) => {
                let words = match order {
                    Order::TurnOn { .. } => "Alefwall is on",
                    Order::Confirm => "Alefwall stays on",
                    Order::TakeBack => "Alefwall is off, so nothing is blocked",
                    Order::Shield(parts) => shield_words(parts, self.paused()),
                    _ => "Alefwall is on again",
                };
                let answer = self.ask(&order);
                self.done(answer, words.into(), None)
            }
            Wish::Big(big) => {
                let words = match &big {
                    Big::TurnOff => "Alefwall is off, so nothing is blocked",
                    Big::Pause => "Paused for 5 minutes",
                    Big::PauseFor { .. } => "Paused for 1 hour",
                    Big::Wipe => "All rules are gone",
                    Big::Unshield(parts) if parts.reports => "The privacy shield is off",
                    Big::Unshield(_) => "That part of the privacy shield is off",
                    Big::Import { .. } | Big::Export | Big::Unblock { .. } | Big::Block { .. } | Big::TurnOn | Big::Resume | Big::Shield(_) => "Done",
                };
                self.propose(big, After::Say(words))
            }
            Wish::Export(folder) => self.propose(Big::Export, After::Save(folder)),
            Wish::Import(file) => match read(&file) {
                Ok(text) => self.propose(Big::Import { text }, After::Say("")),
                Err(why) => say(why.into()),
            },
            Wish::Approve(number) => {
                self.let_windows_ask(number, After::Say("The rules were added"));
                None
            }
            Wish::Asked { number, answer, after } => {
                locked(&self.seen).asking = false;
                match (answer, after) {
                    // Whatever the answer was, the app is marked, and this says how it is now.
                    (_, After::TurnedOn { name, files, new }) => Some(self.blocked(name, &files, new)),
                    (Asked::Refused, _) => say("Nothing was changed".into()),
                    (Asked::Covered, _) => say("Another window covered Alefwall's question, so nothing was changed".into()),
                    (Asked::Failed, _) => say("That didn't work, so nothing was changed".into()),
                    (Asked::Done, After::Say(words)) => say(words.into()),
                    (Asked::Done, After::Blocked { name, files, new, on }) => self.then_on(name, files, new, on),
                    (Asked::Done, After::Allowed(apps)) => {
                        self.forget_queued(&apps);
                        match (count(&apps), apps.first().map(|app| app.name.clone())) {
                            (1, Some(name)) => Some(Told::Said { words: format!("{name} is allowed"), undo: Some(Wish::Block { name, files: apps.into_iter().map(|app| app.file).collect() }) }),
                            (many, _) => say(format!("{many} apps are allowed")),
                        }
                    }
                    (Asked::Done, After::Save(folder)) => match self.ask(&Order::Fetch { number }) {
                        Ok(Reply::Text(text)) => match save(&folder, &text) {
                            Ok(name) => say(format!("Saved as {name}")),
                            Err(_) => say("Your rules couldn't be saved there".into()),
                        },
                        _ => say("That didn't work, so nothing was saved".into()),
                    },
                }
            }
        }
    }

    fn block(&mut self, name: String, files: Vec<File>, on: bool) -> Option<Told> {
        let rules = locked(&self.seen).rules.clone();
        // Undo is for what this click changes.
        let new: Vec<_> = files.iter().filter(|file| !rules.contains_key(&file.key())).cloned().collect();
        // The last click counts.
        self.unblock.retain(|app| files.iter().all(|file| app.file.key() != file.key()));
        let apps: Vec<_> = files.iter().take(MOST_UNBLOCKED).map(|file| App { name: name.clone(), file: file.clone() }).collect();
        let Some((first, helpers)) = apps.split_first() else { return None };
        // Somebody who is asked about every change is asked once, about all of it.
        let answer = if self.always_asks() { Ok(Reply::No(No::Care)) } else { self.ask(&Order::Block { apps: vec![first.clone()], sure: false }) };
        // The app comes first. A helper that can't be blocked must not keep it free.
        match answer {
            Ok(Reply::Done) => {
                if !helpers.is_empty() && !matches!(self.ask(&Order::Block { apps: helpers.to_vec(), sure: false }), Ok(Reply::Done)) {
                    for helper in helpers {
                        let _ = self.ask(&Order::Block { apps: vec![helper.clone()], sure: false });
                    }
                }
                self.then_on(name, files, new, on)
            }
            // Windows' question comes by itself, and nothing changes before it.
            Ok(Reply::No(No::Care)) => {
                let free = !locked(&self.seen).asking;
                let all = free && matches!(self.ask(&Order::Propose(Big::Block { apps: apps.clone(), sure: false })), Ok(Reply::Number { .. }));
                let apps = if all { apps } else { vec![first.clone()] };
                self.propose(Big::Block { apps, sure: false }, After::Blocked { name, files, new, on })
            }
            other => self.done(other, String::new(), None),
        }
    }

    /// The app is marked or blocked now. Turns blocking on, if that was asked for too.
    fn then_on(&mut self, name: String, files: Vec<File>, new: Vec<File>, on: bool) -> Option<Told> {
        if on {
            self.rules_age = READ_AGAIN;
            self.look();
            let marked = files.first().is_some_and(|file| locked(&self.seen).hold(file) == Hold::Chosen);
            if marked && locked(&self.seen).can_turn_on() {
                if self.always_asks() {
                    return self.propose(Big::TurnOn, After::TurnedOn { name, files, new });
                }
                // If it doesn't work, the words below say that the app is only marked.
                let _ = self.ask(&TURN_ON);
            }
        }
        Some(self.blocked(name, &files, new))
    }

    /// The guard says so. If it hasn't said it yet, its answer to an order does.
    fn always_asks(&self) -> bool {
        locked(&self.seen).status().is_some_and(|status| status.always_asks)
    }

    fn paused(&self) -> bool {
        locked(&self.seen).status().is_some_and(|status| matches!(status.state, State::Paused(_)))
    }

    /// They were clicked again while Windows was asking about them.
    fn forget_queued(&mut self, done: &[App]) {
        self.unblock.retain(|app| done.iter().all(|other| other.file.key() != app.file.key()));
    }

    /// Says what the guard has now, and not what it was asked for. The app's own file is the first.
    fn blocked(&mut self, name: String, files: &[File], new: Vec<File>) -> Told {
        (self.rules_age, self.web_seen) = (READ_AGAIN, None);
        self.look();
        let web = files.iter().any(|file| { let seen = locked(&self.seen); seen.hold(file) == Hold::Blocked && seen.leaks(file) });
        let words = outcome(&name, &files.iter().map(|file| locked(&self.seen).hold(file)).collect::<Vec<_>>(), locked(&self.seen).guarding.light());
        let words = if web { format!("{words}. It also uses a web part, which isn't blocked") } else { words };
        Told::Said { words, undo: (!new.is_empty()).then_some(Wish::Allow { name, files: new }) }
    }

    fn done(&self, answer: Result<Reply, Trouble>, words: String, undo: Option<Wish>) -> Option<Told> {
        Some(match answer {
            Ok(Reply::Done) => Told::Said { words, undo },
            Ok(Reply::No(no)) => Told::Said { words: refusal(no), undo: None },
            _ => Told::Said { words: "Alefwall didn't answer, so this may not have worked".into(), undo: None },
        })
    }

    fn propose(&mut self, big: Big, after: After) -> Option<Told> {
        if locked(&self.seen).asking {
            return Some(Told::Said { words: "Windows is still asking you about something".into(), undo: None });
        }
        match self.ask(&Order::Propose(big)) {
            Ok(Reply::Number { import: Some(Summary { new: 0, changed: 0, skipped, .. }), .. }) => {
                let words = if skipped == 0 { "You already have all of these rules" } else { "Nothing in this file can be used here" };
                Some(Told::Said { words: words.into(), undo: None })
            }
            Ok(Reply::Number { number, import: Some(summary) }) => Some(Told::Look { number, summary }),
            Ok(Reply::Number { number, import: None }) => {
                self.let_windows_ask(number, after);
                None
            }
            answer => self.done(answer, String::new(), None),
        }
    }

    /// On another thread, because the person may take their time.
    fn let_windows_ask(&self, number: u32, after: After) {
        let (team, wishes, seen) = (self.team.clone(), self.wishes.clone(), self.seen.clone());
        locked(&seen).asking = true;
        let ask = move || _ = wishes.send(Wish::Asked { number, answer: let_windows_ask(&team, number), after });
        if thread::Builder::new().name("windows asks".into()).spawn(ask).is_err() {
            locked(&seen).asking = false;
        }
    }
}

fn shield_words(parts: Shield, paused: bool) -> &'static str {
    match parts.reports {
        _ if paused => "The privacy shield works again after the pause",
        true => "The privacy shield is on",
        false => "That part of the privacy shield is on",
    }
}

fn refusal(no: No) -> String {
    match no {
        No::NotAllowed => "Windows has to ask you first".into(),
        No::Essential => "Windows, your VPN or Alefwall needs this app, so it can't be blocked".into(),
        No::Protects => PROTECTS.trim_end_matches('.').into(),
        No::Care => "This app is part of Windows or protects your PC, so Windows has to ask you first".into(),
        No::Vpn => "This looks like a VPN app. Blocking it could cut off your internet, so it wasn't blocked".into(),
        No::TooMany => "There are too many rules already".into(),
        No::TooFast => "That was a lot of apps at once. Try again in a minute".into(),
        No::TooSoon(seconds) => format!("You can pause again in {}", minutes(seconds)),
        No::NotSaved => "This couldn't be saved, so nothing was changed".into(),
        No::Import(Refused::Newer) => "A newer Alefwall made this file".into(),
        No::Import(_) => "This isn't a file with Alefwall rules".into(),
        No::Unknown | No::Nonsense => "That didn't work, so nothing was changed".into(),
    }
}

/// No more than a file with rules can have.
fn read(file: &Path) -> Result<String, &'static str> {
    let mut text = Vec::new();
    let opened = fs::File::open(file).and_then(|file| file.take(MOST_BYTES as u64 + 1).read_to_end(&mut text));
    opened.map_err(|_| "This file can't be read")?;
    if text.len() > MOST_BYTES {
        return Err("This file is too large");
    }
    String::from_utf8(text).map_err(|_| "This isn't a file with Alefwall rules")
}

/// Never over a file that is there. Returns the name.
fn save(folder: &Path, text: &str) -> io::Result<String> {
    for turn in 1..100 {
        let name = if turn == 1 { "Alefwall rules.json".into() } else { format!("Alefwall rules ({turn}).json") };
        match fs::File::options().write(true).create_new(true).open(folder.join(&name)) {
            Ok(mut file) => return file.write_all(text.as_bytes()).and_then(|()| file.sync_all()).map(|()| name),
            Err(why) if why.kind() == io::ErrorKind::AlreadyExists => {}
            Err(why) => return Err(why),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

const PROTECTS: &str = "This keeps your PC safe or up to date, so Alefwall never blocks it.";

/// Why an app has no switch, or its file if it has one.
pub fn switch(program: &str, essential: Option<&Essential>) -> Result<File, &'static str> {
    let Some(file) = File::new(program) else {
        let words = if program.contains('\u{fffd}') { "Its folder has a name that Alefwall can't read, so it can't be blocked." } else if is_odd(program) { "Its path is made to look like another one, so Alefwall can't block it." } else { "This is part of Windows or its file isn't known, so it can't be blocked." };
        return Err(words);
    };
    match essential {
        Some(essential) if !essential.has(&file) => Ok(file),
        Some(essential) if essential.protects(&file) => Err(PROTECTS),
        _ => Err("Windows, your VPN or Alefwall needs this, so it can't be blocked."),
    }
}

/// What an import would do, in short lines.
pub fn about_import(summary: &Summary) -> String {
    let rules = |count: u32, kind: &str| if count == 1 { format!("1 {kind}rule") } else { format!("{count} {kind}rules") };
    let lines = [
        (summary.new, rules(summary.new, "new ")),
        (summary.changed, rules(summary.changed, "changed ")),
        (summary.same, format!("{} you already have", rules(summary.same, ""))),
        (summary.skipped, format!("{} that can't be used here", rules(summary.skipped, ""))),
        (summary.allows, format!("{} to let an app go online", rules(summary.allows, ""))),
        (summary.vpns, if summary.vpns == 1 { "1 rule that blocks a VPN app and could cut off your internet".into() } else { format!("{} rules that block VPN apps and could cut off your internet", summary.vpns) }),
        (summary.careful, if summary.careful == 1 { "1 rule that blocks a part of Windows or what protects your PC".into() } else { format!("{} rules that block parts of Windows or what protects your PC", summary.careful) }),
    ];
    lines.into_iter().filter(|(count, _)| *count > 0).map(|(_, line)| line).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(state: State, mode: Mode, rules: &[(&str, Action)]) -> Seen {
        let rules = rules.iter().map(|(path, action)| (File::new(path).unwrap().key(), *action)).collect();
        let status = Status { state, mode, rules: 1, blocks: 1, unheld: 0, pause_in: 0, notice: None, shield: Default::default(), shield_loose: Default::default(), unconfirmed: None, may_confirm: false, always_asks: false };
        Seen { guarding: Guarding::Said(status), rules: Arc::new(rules), ..Seen::default() }
    }

    #[test]
    fn blocked_is_only_what_the_guard_blocks_now() {
        let app = File::new(r"C:\Talk\app-1.0.1\Talk.exe").unwrap();
        let newer = File::new(r"C:\Talk\app-1.0.2\Talk.exe").unwrap();
        let block = [(app.path(), Action::Block)];
        assert_eq!(seen(State::On, Mode::BlockChosen, &block).hold(&newer), Hold::Blocked);
        for state in [State::Off, State::Paused(9), State::Problem] {
            assert_eq!(seen(state, Mode::BlockChosen, &block).hold(&app), Hold::Chosen);
        }
        for guarding in [Guarding::None, Guarding::Asking, Guarding::Away, Guarding::Stranger { runs: true }] {
            assert_eq!(Seen { guarding, ..seen(State::On, Mode::BlockChosen, &block) }.hold(&app), Hold::Free, "nobody said so");
        }
        assert_eq!(seen(State::On, Mode::BlockChosen, &[]).hold(&app), Hold::Free);
        assert_eq!(seen(State::On, Mode::AskFirst, &[]).hold(&app), Hold::Blocked);
        assert_eq!(seen(State::On, Mode::AskFirst, &[(app.path(), Action::Allow)]).hold(&app), Hold::Free);
    }

    #[test]
    fn an_app_leaks_until_the_shared_web_program_is_blocked_too() {
        let (app, web) = (File::new(r"C:\Talk\Talk.exe").unwrap(), File::new(r"C:\Web\msedgewebview2.exe").unwrap());
        let status = Status { state: State::On, mode: Mode::BlockChosen, rules: 1, blocks: 1, unheld: 0, notice: None, pause_in: 0, shield: Default::default(), shield_loose: Default::default(), unconfirmed: None, may_confirm: false, always_asks: false };
        let seen = |rules: &[&File]| Seen {
            guarding: Guarding::Said(status),
            rules: Arc::new(rules.iter().map(|file| (file.key(), Action::Block)).collect()),
            web: Arc::new(BTreeMap::from([(app.key(), web.clone())])),
            ..Seen::default()
        };
        assert!(seen(&[&app]).leaks(&app) && !seen(&[&app, &web]).leaks(&app) && !seen(&[&app]).leaks(&web));
    }

    #[test]
    fn an_app_and_its_helpers_are_one_line() {
        let stop = |name: &str, path: &str, times, ago| Stop { name: name.into(), file: File::new(path).unwrap(), times, ago };
        let lines = together(vec![stop("Talk", r"C:\Talk\Help.exe", 2, 30), stop("Mail", r"C:\Mail\Mail.exe", 1, 61), stop("Talk", r"C:\Talk\Talk.exe", 3, 500)]);
        assert_eq!(lines.iter().map(|line| (line.name.as_str(), line.keys.len(), line.times, line.ago)).collect::<Vec<_>>(), [("Talk", 2, 5, 0), ("Mail", 1, 1, 1)]);
    }

    #[test]
    fn what_the_guard_cannot_hold_is_never_called_blocked() {
        let (app, other) = (File::new(r"C:\Talk\app-1.0.1\Talk.exe").unwrap(), File::new(r"C:\Mail\Talk.exe").unwrap());
        let newer = File::new(r"C:\Talk\app-1.0.2\Talk.exe").unwrap();
        let block = [(app.path(), Action::Block), (other.path(), Action::Block)];
        let loose = |file: &File| Arc::new(BTreeMap::from([(file.key(), "Talk".to_string())]));
        let on = Seen { unheld: loose(&app), ..seen(State::On, Mode::BlockChosen, &block) };
        assert_eq!([&app, &newer, &other].map(|file| on.hold(file)), [Hold::Loose, Hold::Loose, Hold::Blocked], "by its file, not its name");
        assert_eq!(on.trouble(), "Talk can't be blocked, so it may go online.");
        let off = Seen { unheld: loose(&app), ..seen(State::Off, Mode::Off, &block) };
        assert_eq!(off.hold(&app), Hold::Chosen);
        assert_eq!(Hold::Loose.words(false, Light::On), Some("Can't be blocked"));
        assert_eq!((Hold::Free.words(false, Light::On), Hold::Free.words(true, Light::On)), (None, Some("A helper is blocked")));
        assert_eq!(Hold::Free.words(true, Light::Off), Some("A helper is marked"));
    }

    #[test]
    fn a_free_helper_shows_and_never_locks_the_switch() {
        use Hold::{Blocked, Chosen, Free, Loose};
        for (all, row) in [
            (vec![Blocked, Blocked], (Blocked, false)), (vec![Blocked, Free], (Blocked, true)), (vec![Chosen, Free], (Chosen, true)),
            (vec![Free, Blocked], (Free, true)), (vec![Free, Loose], (Free, false)), (vec![Blocked, Loose], (Blocked, true)),
            (vec![Loose, Blocked], (Loose, true)), (vec![], (Free, false)),
        ] {
            assert_eq!(Hold::of_row(all.into_iter()), row);
        }
    }

    #[test]
    fn says_what_is_really_blocked() {
        use Hold::{Blocked, Chosen, Free, Loose};
        for (all, words) in [
            (vec![Blocked, Blocked], "Talk is blocked"),
            (vec![Blocked, Free, Blocked], "Talk is blocked, but one of its helper programs isn't"),
            (vec![Blocked, Free, Free], "Talk is blocked, but 2 of its helper programs aren't"),
            (vec![Chosen], "Talk will be blocked when you turn blocking on"),
            (vec![Chosen, Free], "Talk will be blocked when you turn blocking on, but one of its helper programs won't be"),
            (vec![Free, Blocked], "Talk couldn't be blocked"),
            (vec![Loose, Blocked], "Talk can't be blocked, so it may go online"),
            (vec![Blocked, Loose], "Talk is blocked, but one of its helper programs isn't"),
            (vec![], "Talk couldn't be blocked"),
        ] {
            assert_eq!(outcome("Talk", &all, Light::Off), words);
        }
        assert_eq!(outcome("Talk", &[Chosen], Light::Paused), "Talk will be blocked after the pause");
        assert_eq!(Chosen.words(false, Light::Off), Some("Will be blocked when you turn blocking on"));
        assert_eq!(Chosen.words(false, Light::Problem), Some("Can't be blocked right now"));
    }

    #[test]
    fn the_question_names_everything_that_turning_on_does() {
        assert_eq!(about_turning_on("Talk", 0, false), "Talk can still go online until blocking is on.");
        assert!(about_turning_on("Talk", 1, false).ends_with("The other app you marked will be blocked too."));
        assert!(about_turning_on("Talk", 3, true).ends_with("The 3 other apps you marked will be blocked too. Windows will ask you twice."));
    }

    #[test]
    fn what_everything_needs_has_no_switch() {
        let essential = Essential::new(r"C:\Windows", r"C:\Program Files", r"C:\ProgramData");
        assert!(switch(r"C:\Apps\a.exe", Some(&essential)).is_ok());
        for fixed in ["", r"C:\Windows\System32\svchost.exe", r"C:\Program Files\Mullvad VPN\resources\mullvad-daemon.exe"] {
            assert!(switch(fixed, Some(&essential)).is_err());
        }
        assert!(switch(r"C:\Apps\a.exe", None).is_err());
    }

    #[test]
    fn files_with_rules_are_read_and_written_with_care() {
        let folder = std::env::temp_dir().join(format!("alefwall-blocking-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        assert_eq!((save(&folder, "a").unwrap(), save(&folder, "b").unwrap()), ("Alefwall rules.json".into(), "Alefwall rules (2).json".into()));
        assert_eq!(read(&folder.join("Alefwall rules.json")), Ok("a".into()));
        fs::write(folder.join("large"), vec![b' '; MOST_BYTES + 1]).unwrap();
        fs::write(folder.join("other"), b"\xff\xfe").unwrap();
        assert!(["large", "other", "missing"].iter().all(|name| read(&folder.join(name)).is_err()));
        fs::remove_dir_all(folder).unwrap();
        let summary = Summary { new: 1, changed: 2, same: 3, skipped: 0, allows: 1, vpns: 1, careful: 0 };
        assert_eq!(about_import(&summary), "1 new rule\n2 changed rules\n3 rules you already have\n1 rule to let an app go online\n1 rule that blocks a VPN app and could cut off your internet");
    }
}

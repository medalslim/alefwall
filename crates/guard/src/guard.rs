//! Decides what happens with an order, and keeps the engine at what the rules say. Knows no
//! Windows service and no pipe, so tests can use all of it.

use std::{
    cell::Cell,
    collections::HashMap,
    fs,
    hash::{BuildHasher, RandomState},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use alefwall_core::{RESET_MARK, patient};
use alefwall_engine::{FilterEngine, Plan, Problem, Tried};
use alefwall_guard::wire::{App, Asks, Big, LONGEST_PAUSE, MOST_UNBLOCKED, No, Notice, Order, Question, Reply, State, Status, Stop, Summary};
use alefwall_guard::{accounts::{self, Homes, is_anothers}, ask::PATIENCE, real::{Why, is_here, real}, vpn};
use alefwall_rules::{Action, Essential, File, Import, Mode, NotSet, Pause, Program, Rule, Rules, Shield, TooSoon, Trouble, export, import, is_plain, key, load, save, small};

/// How often to look whether the filters are still there, in seconds.
const LOOK: u64 = 60;
/// While something is blocked, seconds between two quick looks whether that still holds.
const HOLDS: u64 = 2;
/// The fewest and the most seconds between two looks at every blocked app's files. Each look
/// is timed, and the next one waits so long that they stay below 0.05 % of one core.
const WHOLE: [u64; 2] = [10, 120];
/// So many folders can be looked at each second. With more of them it's done less often.
const QUICK: usize = 20;
/// How many seconds an update may take from its folder to its program.
const UPDATING: u64 = 60;
/// A folder in which something changes all the time is no update. After so many seconds it
/// gets fewer looks.
const RESTLESS: u64 = 600;
/// Seconds until something that failed is tried again.
const RETRY: u64 = 5;
/// Seconds that a person has to say that everything still works, after blocking was turned on.
const CONFIRM: u64 = 60;
/// Lies beside the rules from then on until that was said, or until a person has chosen anew.
const UNCONFIRMED: &str = "not-confirmed";
/// Bytes of rules in one reply, about.
const PAGE: usize = 256 * 1024;
/// Apps in the list of those that were stopped lately.
const MOST_STOPPED: usize = 200;
/// Versions of one app that lie side by side.
const MOST_VERSIONS: usize = 40;
/// Folders that are looked into for them.
const MOST_FOLDERS: usize = 400;
/// Programs that can be blocked in one minute without Windows asking. No person clicks as fast.
const MOST_NEW: usize = 120;

/// Who signed a file, if Windows finds that valid.
pub type Publisher = fn(&Path) -> Option<String>;
/// Whether Windows has to ask before this one is blocked.
pub type Careful = fn(&File) -> bool;

/// A file as it was when it was looked at. Any change to it makes another one.
type Stamp = (SystemTime, u64);

/// Who asks. Windows says all of it, never the program.
#[derive(Clone, Copy)]
pub struct By<'a> {
    pub sid: &'a str,
    /// The program that asks has administrator rights.
    pub approved: bool,
    /// The account is an administrator's.
    pub administrator: bool,
}

struct Waiting {
    number: u32,
    sid: String,
    until: u64,
    what: What,
    /// The programs that the question named: what it frees and what it blocks.
    shown: [Vec<File>; 2],
    /// The folders of others, if they are private for whoever proposed it.
    homes: Option<Vec<(String, String)>>,
}

impl Waiting {
    fn seen(&self, file: &File) -> bool {
        self.homes.as_ref().is_none_or(|homes| !is_anothers(file, &self.sid, homes))
    }
}

/// Blocking was turned on, and nobody has said yet that everything still works.
struct Unconfirmed {
    until: u64,
    /// Who turned it on. Windows was asked if it had to be.
    sid: String,
}

enum What {
    Asked(Big),
    /// Checked already, and exactly what the person saw.
    Import(Import),
    /// Checked already.
    Block(Vec<Rule>),
    /// The rules that would let the apps through, and the mode that they were made for.
    Unblock(Vec<Rule>, Mode),
    /// Approved, and ready to be fetched once.
    Export(String),
}

pub struct Guard<E> {
    engine: E,
    file: PathBuf,
    essential: Essential,
    publisher: Publisher,
    careful: Careful,
    rules: Rules,
    /// The file is from a later version, so it is not touched.
    locked: bool,
    notice: Option<Notice>,
    /// "Ask me first" can be used. Not before a VPN is let through in it.
    asks: bool,
    pause: Pause,
    /// While this is set, the rules on disk say "off". So a restart or a fault ends it too.
    unconfirmed: Option<Unconfirmed>,
    waiting: Vec<Waiting>,
    last_number: u32,
    /// What the engine was given last, and which of the files were there.
    given: Option<(Plan, Vec<bool>)>,
    problem: Option<Problem>,
    looked: u64,
    signed: HashMap<String, (Stamp, Option<String>)>,
    /// Whether Windows has to ask about a file that a link led to.
    asks_about: HashMap<String, bool>,
    /// Should be blocked, and can't be: found here, and found by the engine.
    unheld: [Vec<File>; 2],
    /// Parts of the privacy shield that are on, and not there or not to be blocked.
    loose: Shield,
    tried: u64,
    /// The apps that were stopped lately, by key and whose they were. Only here, so gone with the guard.
    stopped: HashMap<(String, String), (Tried, String)>,
    homes: Homes,
    /// The folders in which new versions of blocked apps appear, and when they last changed.
    places: Vec<(String, Option<SystemTime>)>,
    /// When everything was looked at, how long that took, and until when it is done more often.
    whole: u64,
    took: Duration,
    busy: u64,
    busy_since: u64,
    /// When this minute of new blocks began, and how many there were.
    minute: (u64, usize),
    /// Without these files it blocks nothing.
    needs: Vec<PathBuf>,
}

impl<E: FilterEngine> Guard<E> {
    pub fn new(engine: E, file: PathBuf, essential: Essential, publisher: Publisher, careful: Careful) -> Self {
        let loaded = load(&file, &essential);
        let notice = loaded.trouble.map(|trouble| match trouble {
            Trouble::Older => Notice::OlderRules,
            Trouble::Part => Notice::SomeRules,
            Trouble::Lost => Notice::LostRules,
            Trouble::Newer => Notice::NewerRules,
        });
        let mut guard = Self {
            engine, file, essential, publisher, careful, notice,
            rules: loaded.rules,
            locked: loaded.trouble == Some(Trouble::Newer),
            asks: false,
            pause: Pause::default(),
            unconfirmed: None,
            waiting: Vec::new(),
            // Not the same ones after each start, or an old question could fit a new request.
            last_number: RandomState::new().hash_one(0) as u32,
            given: None,
            problem: None,
            looked: 0,
            signed: HashMap::new(),
            asks_about: HashMap::new(),
            unheld: Default::default(),
            loose: Shield::default(),
            tried: 0,
            stopped: HashMap::new(),
            homes: accounts::homes,
            places: Vec::new(),
            whole: 0,
            took: Duration::ZERO,
            busy: 0,
            busy_since: 0,
            minute: (0, 0),
            needs: Vec::new(),
        };
        if guard.rules.mode == Mode::AskFirst && !guard.asks {
            guard.rules.mode = Mode::Off;
        }
        if guard.notice.is_none() && guard.rules.mode == Mode::Off && fs::symlink_metadata(guard.confirm_mark()).is_ok() {
            guard.notice = Some(Notice::Unconfirmed);
        }
        guard.heed_the_reset();
        guard
    }

    fn confirm_mark(&self) -> PathBuf {
        self.file.with_file_name(UNCONFIRMED)
    }

    /// Off from now on. What is on disk is another matter.
    fn switch_off(&mut self) {
        (self.rules.mode, self.unconfirmed) = (Mode::Off, None);
    }

    /// Nobody confirmed it in time: the window was closed, the connection to this PC is gone, or
    /// nobody was there.
    fn heed_the_silence(&mut self, now: u64) {
        if self.unconfirmed.as_ref().is_some_and(|one| now >= one.until) {
            self.switch_off();
            self.pause.resume();
            self.notice = Some(Notice::Unconfirmed);
            self.refresh(now);
        }
    }

    /// Who may say so: whoever turned it on, and whoever could have done it with one click.
    fn may_confirm(&self, by: &By) -> bool {
        self.unconfirmed.as_ref().is_some_and(|one| by.administrator || one.sid == by.sid)
    }

    /// Blocking goes on, for now. If it was off, somebody has to say that everything still works.
    fn switch_on(&mut self, mut rules: Rules, mode: Mode, sid: &str, now: u64) -> Reply {
        let new = self.rules.mode == Mode::Off;
        if new {
            self.unconfirmed = Some(Unconfirmed { until: now + CONFIRM, sid: sid.into() });
        }
        rules.mode = mode;
        let done = self.change(rules, now);
        let done = self.seen_if(done);
        if new && done == Reply::Done {
            // Without it only the words about it are missing after a restart.
            let _ = fs::write(self.confirm_mark(), "");
        } else if new {
            self.unconfirmed = None;
        }
        done
    }

    /// It only blocks while these files are there: the ones a person undoes a block with.
    #[cfg_attr(feature = "trial", allow(dead_code, reason = "a test build is no service"))]
    pub fn only_with(mut self, files: Vec<PathBuf>) -> Self {
        self.needs = files;
        self.heed_missing_files();
        self
    }

    /// An older Alefwall removes only the files it knows, and would leave this service behind.
    fn heed_missing_files(&mut self) {
        let gone = |file: &PathBuf| fs::symlink_metadata(file).is_err_and(|why| why.kind() == std::io::ErrorKind::NotFound);
        if self.rules.mode != Mode::Off && self.needs.iter().any(gone) {
            self.switch_off();
            self.notice = Some(Notice::NoReset);
            let _ = self.keep(&self.rules) && self.keep(&self.rules);
        }
    }

    /// The emergency reset was used, now or while the guard was not running. Whoever used it
    /// wants everything to pass until blocking is turned on again.
    fn heed_the_reset(&mut self) {
        let mark = self.file.with_file_name(RESET_MARK);
        if fs::symlink_metadata(&mark).is_err() {
            return;
        }
        self.switch_off();
        self.notice = Some(Notice::WasReset);
        // The mark stays until that is also on disk, twice so that the older file says it too.
        if self.keep(&self.rules) && self.keep(&self.rules) {
            let _ = fs::remove_file(mark);
        }
    }

    /// Takes all filters away, for the end of the service.
    pub fn end(&mut self) {
        let _ = self.engine.clear();
    }

    /// Seconds until something is to be done.
    pub fn next(&self, now: u64) -> u64 {
        // In small steps, because Windows doesn't count the time asleep as time waited.
        if self.unconfirmed.is_some() {
            return 1;
        }
        let most = if self.is_busy_blocking() { HOLDS } else { WHOLE[0] };
        self.pause.left(now).unwrap_or(if self.places.is_empty() { most } else { 1 + (self.places.len() / QUICK) as u64 }).clamp(1, WHOLE[0])
    }

    /// Whether the engine has something to block, or should have it again soon.
    fn is_busy_blocking(&self) -> bool {
        self.problem.is_some() || self.given.as_ref().is_some_and(|(plan, _)| !plan.is_nothing())
    }

    /// The regular look: a pause that is over, an app that was updated, filters that are gone.
    pub fn tick(&mut self, now: u64) {
        self.heed_the_reset();
        self.heed_missing_files();
        self.heed_the_silence(now);
        self.hear();
        self.look_for_updates(now);
        // In between, only those folders are looked at. A pause that just ended is not in between.
        let well = self.problem.is_none() && self.given.as_ref().is_some_and(|(plan, _)| !plan.is_nothing()) && self.pause.left(now).is_none() && self.rules.mode != Mode::Off;
        let took = if cfg!(test) { 0 } else { self.took.as_millis() as u64 };
        let wait = match now <= self.busy {
            true if now > self.busy_since + RESTLESS => took.clamp(2, WHOLE[1] / 2),
            true => (took / 5).clamp(1, WHOLE[0]),
            false => (took * 2).clamp(WHOLE[0], WHOLE[1]),
        };
        // Windows' filtering service may have been restarted, or the emergency reset used.
        let lost = well && !self.engine.holds();
        if well && !lost && now < self.whole + wait || self.problem.is_some() && now < self.whole + RETRY {
            return;
        }
        self.whole = now;
        let begin = Instant::now();
        self.waiting.retain(|waiting| waiting.until > now);
        if self.given.is_some() && self.problem.is_none() && (lost || now >= self.looked + LOOK) {
            self.looked = now;
            // While nothing is blocked there is nothing of ours to count.
            let blocks = self.given.as_ref().is_some_and(|(plan, _)| !plan.is_nothing());
            match if blocks { self.engine.count() } else { self.engine.answers().map(|()| 0) } {
                // The emergency reset. Whoever used it wants everything to pass.
                Ok(0) if blocks => {
                    self.switch_off();
                    self.notice = Some(Notice::WasReset);
                    let _ = self.keep(&self.rules) && self.keep(&self.rules);
                    self.given = None;
                }
                Ok(_) => {}
                // Windows' filtering service was restarted, and forgot them.
                Err(_) => {
                    let _ = self.engine.clear();
                    self.given = None;
                }
            }
        }
        if self.rules.mode != Mode::Off {
            self.follow_moves();
        }
        self.refresh(now);
        self.took = begin.elapsed();
    }

    /// Gives the engine what should hold now, if that is something else than before.
    fn refresh(&mut self, now: u64) {
        let paused = self.pause.left(now).is_some();
        self.look_for_updates(now);
        let filters = !paused && self.rules.mode != Mode::Off;
        // Before the look at the files, so that a change during it is seen the next time.
        self.places = if filters { self.places() } else { Vec::new() };
        let (plan, there, odd, loose) = if filters { self.plan() } else { Default::default() };
        (self.unheld[0], self.loose) = (odd, loose);
        // One that the engine could not take is tried again now and then.
        let again = !self.unheld[1].is_empty() && now >= self.tried + LOOK;
        if !again && self.problem.is_none() && self.given.as_ref().is_some_and(|(p, t)| *p == plan && *t == there) {
            return;
        }
        let done = if plan.is_nothing() { self.engine.clear().map(|()| Vec::new()) } else { self.engine.apply(&plan) };
        self.tried = now;
        self.problem = done.as_ref().err().copied();
        if let Ok(unheld) = done {
            self.unheld[1] = unheld;
            self.given = Some((plan, there));
            self.looked = now;
        }
    }

    fn look_for_updates(&mut self, now: u64) {
        if self.places.iter().any(|(place, then)| changed(place) != *then) {
            // Something is being installed. Its program comes some time after its folder.
            if now > self.busy {
                self.busy_since = now;
            }
            self.busy = now + UPDATING;
        }
    }

    fn places(&self) -> Vec<(String, Option<SystemTime>)> {
        let mut places: Vec<_> = self.rules.iter().filter(|rule| rule.action == Action::Block).flat_map(|rule| {
            // Each folder that has one for every version. There can be several in one path.
            let (key, mut folder, mut found) = (rule.file.key(), String::new(), Vec::new());
            for (part, general) in small(rule.file.path()).split('\\').zip(key.split('\\')) {
                if general.contains('*') {
                    found.push(folder.clone());
                }
                folder = folder + part + "\\";
            }
            // One that was removed can be installed again.
            if found.is_empty() && stamp(&rule.file).is_none() {
                found.extend(rule.file.path().rsplit_once('\\').map(|(folder, _)| small(folder) + "\\"));
            }
            found
        }).collect();
        places.sort();
        places.dedup();
        places.into_iter().map(|place| { let when = changed(&place); (place, when) }).collect()
    }

    /// What should hold, which files are there, and which of those can't be blocked safely.
    fn plan(&mut self) -> (Plan, Vec<bool>, Vec<File>, Shield) {
        let rules: Vec<(File, bool)> = self.rules.iter().map(|rule| (rule.file.clone(), rule.action == Action::Allow && rule.publisher.is_some())).collect();
        let (mut seen, mut hidden) = (Vec::new(), Vec::new());
        for (file, signed) in rules {
            let (all, whole) = versions(&file);
            if !whole {
                hidden.push(file);
            }
            for file in all {
                let publisher = if signed { self.signer(&file) } else { None };
                seen.push((file, publisher));
            }
        }
        let programs: Vec<_> = seen.iter().map(|(file, publisher)| Program { file, publisher: publisher.as_deref() }).collect();
        let mut plan = Plan::new(&self.rules, &programs, &self.essential);
        // The file may have been moved, with a link in its place. Then its new place counts.
        let found: Vec<_> = plan.blocked().map(|file| (file.clone(), real(file))).collect();
        // Filters are only for files that are there, so one that appears needs a new look.
        let mut there: Vec<_> = plan.allowed().map(real).chain(found.iter().map(|(_, real)| real.clone())).map(|real| real != Err(Why::Missing)).collect();
        // A folder that can't be looked into may hold a version that isn't blocked.
        let (mut leads, mut odd) = (HashMap::new(), hidden);
        for (file, real) in found {
            // One that the person let through stays free, whatever leads to it.
            if real.as_ref().is_ok_and(|real| *real != file && self.allows(real)) {
                continue;
            }
            match self.leads_to(&file, real) {
                Some(to) => _ = leads.insert(small(file.path()), to),
                None => odd.push(file),
            }
        }
        plan.block_instead(|file| leads.get(&small(file.path())).cloned());
        let mut loose = Shield::default();
        for part in self.rules.shield.parts() {
            let (mut any, mut all) = (false, true);
            for (_, file) in part.programs(&self.essential) {
                let (files, whole) = versions(&file);
                all &= whole;
                for file in files {
                    // Only Windows' own files at just these places, never what a link there leads to.
                    let real = real(&file);
                    there.push(real != Err(Why::Missing));
                    if real.as_ref().is_ok_and(|real| *real == file && !self.essential.has(real)) {
                        plan.block_program(file);
                        any = true;
                    } else {
                        all &= real == Err(Why::Missing);
                    }
                }
            }
            if !any || !all {
                loose = loose.and(part);
            }
        }
        if let Some(shared) = self.essential.services() {
            self.rules.shield.services().iter().for_each(|service| plan.block_service(shared.clone(), *service));
        }
        (plan, there, odd, loose)
    }

    /// The parts of the privacy shield that don't hold, also those that the engine couldn't take.
    fn loose(&self) -> Shield {
        let failed = |part: &Shield| {
            let services = self.essential.services().filter(|_| !part.services().is_empty());
            let programs = part.programs(&self.essential);
            self.unheld[1].iter().any(|file| services.as_ref() == Some(file) || programs.iter().any(|(_, one)| one.same_app(file)))
        };
        self.rules.shield.parts().filter(failed).fold(self.loose, Shield::and)
    }

    /// The file to block for this one, which really is `found`. None if a link leads to something
    /// that everything needs, or that Windows has to ask about.
    fn leads_to(&mut self, file: &File, found: Result<File, Why>) -> Option<File> {
        // Looked up each time, because nothing about the file itself tells that it was moved.
        match found {
            Ok(real) if real == *file => Some(real),
            Ok(real) => {
                let careful = self.careful;
                let asks = *self.asks_about.entry(small(real.path())).or_insert_with(|| careful(&real));
                (!asks && !self.essential.has(&real) && !vpn::looks_like_one(&real)).then_some(real)
            }
            Err(Why::Refused) => None,
            // One that is not there gets no filter. For one that can't be read the engine still
            // knows the name that it had.
            Err(Why::Missing | Why::Unreadable) => Some(file.clone()),
        }
    }

    /// The rule that blocks this app, if it may be made. `asked` is that Windows has asked, or
    /// is going to.
    fn to_block(&self, name: String, file: File, sure: bool, asked: bool) -> Result<Rule, No> {
        if !is_plain(&name) {
            return Err(No::Nonsense);
        }
        // An app that was removed keeps its path. It counts only if it really is there.
        let file = match real(&file) {
            Ok(real) => real,
            Err(Why::Missing) => file,
            Err(Why::Refused | Why::Unreadable) => return Err(No::Nonsense),
        };
        // A block that is there stays just as it is. Nobody was asked about changing it.
        let (name, file) = match self.rules.of(&file) {
            Some(rule) if rule.action == Action::Block => (rule.name.clone(), rule.file.clone()),
            _ => (name, file),
        };
        if self.essential.protects(&file) {
            return Err(No::Protects);
        }
        if self.essential.has(&file) {
            return Err(No::Essential);
        }
        let vpn = vpn::looks_like_one(&file);
        if vpn && !sure {
            return Err(No::Vpn);
        }
        // Without its VPN the whole PC can be offline, so being sure is not enough.
        if !asked && (vpn || (self.careful)(&file)) {
            return Err(No::Care);
        }
        // Who signed it doesn't matter for a block, so nobody waits for that.
        Ok(Rule { name, file, publisher: None, action: Action::Block })
    }

    fn all_to_block(&self, apps: Vec<App>, sure: bool, asked: bool) -> Result<Vec<Rule>, No> {
        if apps.is_empty() || apps.len() > MOST_UNBLOCKED {
            return Err(No::Nonsense);
        }
        apps.into_iter().map(|App { name, file }| self.to_block(name, file, sure, asked)).collect()
    }

    /// The first of each minute always work, however many they are.
    fn is_too_fast(&mut self, rules: &[Rule], now: u64) -> bool {
        let new = rules.iter().filter(|rule| !self.blocks(&rule.file)).count();
        if now >= self.minute.0 + 60 {
            self.minute = (now, 0);
        }
        let too_fast = new > 0 && self.minute.1 > 0 && self.minute.1 + new > MOST_NEW;
        self.minute.1 += if too_fast { 0 } else { new };
        too_fast
    }

    /// All of them or none.
    fn add(&mut self, all: Vec<Rule>, now: u64) -> Reply {
        let mut rules = self.rules.clone();
        for rule in all {
            match rules.set(rule, &self.essential) {
                Ok(_) => {}
                Err(NotSet::Essential) => return Reply::No(No::Essential),
                Err(NotSet::TooMany) => return Reply::No(No::TooMany),
            }
        }
        self.change(rules, now)
    }

    /// An app that was moved, with a link in its old place, gets a rule for its new place too.
    /// The old one stays, or a link that is there only for a moment would free the app.
    fn follow_moves(&mut self) {
        let blocked: Vec<_> = self.rules.iter().filter(|rule| rule.action == Action::Block).cloned().collect();
        let mut rules = self.rules.clone();
        for rule in blocked {
            // Any of its versions may be the one that was moved.
            for file in versions(&rule.file).0 {
                let found = real(&file);
                if let Some(to) = self.leads_to(&file, found).filter(|to| *to != file && self.rules.of(to).is_none()) {
                    let _ = rules.set(Rule { file: to, ..rule.clone() }, &self.essential);
                }
            }
        }
        if rules != self.rules && self.keep(&rules) {
            self.rules = rules;
        }
    }

    /// Takes up what the engine stopped, while the rules still know the names.
    fn hear(&mut self) {
        for one in self.engine.tried() {
            let (key, name) = match self.rules.of(&one.file) {
                Some(rule) => (rule.file.key(), rule.name.clone()),
                None => {
                    let part = self.rules.shield.programs(&self.essential).into_iter().find(|(_, file)| file.same_app(&one.file)).map(|(name, _)| name);
                    (one.file.key(), part.unwrap_or_else(|| one.file.path().rsplit('\\').next().unwrap_or_default()).into())
                }
            };
            let key = (key, one.user.clone());
            match self.stopped.get_mut(&key) {
                Some((before, called)) => {
                    let times = before.times.saturating_add(one.times);
                    (*before, *called) = (Tried { times, last: before.last.max(one.last), ..one }, name);
                }
                None => _ = self.stopped.insert(key, (one, name)),
            }
        }
        while self.stopped.len() > MOST_STOPPED {
            let Some(oldest) = self.stopped.iter().min_by_key(|(_, (one, _))| one.last).map(|(key, _)| key.clone()) else { return };
            self.stopped.remove(&oldest);
        }
    }

    /// The apps that should be blocked, and can't be. The files are those of their rules.
    fn unheld(&self) -> Vec<App> {
        let mut apps: Vec<_> = self.unheld.iter().flatten().filter_map(|file| self.rules.of(file)).map(|rule| (rule.name.clone(), rule.file.key(), rule.file.clone())).collect();
        apps.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        apps.dedup_by(|a, b| a.1 == b.1);
        apps.into_iter().map(|(name, _, file)| App { name, file }).collect()
    }

    /// Checking a signature reads the whole file, so it is done again only when that changed.
    fn signer(&mut self, file: &File) -> Option<String> {
        let now = stamp(file)?;
        let name = small(file.path());
        if let Some((then, publisher)) = self.signed.get(&name) && *then == now {
            return publisher.clone();
        }
        let publisher = (self.publisher)(Path::new(file.path()));
        self.signed.insert(name, (now, publisher.clone()));
        publisher
    }

    fn keep(&self, rules: &Rules) -> bool {
        // Not on before somebody has confirmed it.
        let off = self.unconfirmed.is_some().then(|| {
            let mut off = rules.clone();
            off.mode = Mode::Off;
            off
        });
        !self.locked && save(&self.file, off.as_ref().unwrap_or(rules)).is_ok()
    }

    /// Changes the rules on disk first, so that what was said to be done is also there tomorrow.
    fn change(&mut self, rules: Rules, now: u64) -> Reply {
        if !self.keep(&rules) {
            return Reply::No(No::NotSaved);
        }
        self.rules = rules;
        self.refresh(now);
        Reply::Done
    }

    /// Rules hold for everyone, so everyone may see them. But an app in somebody's own folder is
    /// their matter, and administrators'.
    fn seen_by(&self, by: &By) -> impl Fn(&File) -> bool + use<E> {
        let (sid, homes) = (by.sid.to_string(), (!by.administrator).then(|| (self.homes)()));
        move |file| homes.as_ref().is_none_or(|homes| !is_anothers(file, &sid, homes))
    }

    fn status(&self, by: &By, now: u64) -> Status {
        let seen = self.seen_by(by);
        let state = match self.pause.left(now) {
            _ if self.rules.mode == Mode::Off => if self.problem.is_some() { State::Problem } else { State::Off },
            _ if self.problem.is_some() => State::Problem,
            Some(left) => State::Paused(left),
            None => State::On,
        };
        let pause_in = self.pause.clone().short(now).err().map_or(0, |TooSoon(wait)| wait);
        let rules = self.rules.iter().filter(|rule| seen(&rule.file)).count() as u32;
        let blocks = self.rules.iter().filter(|rule| rule.action == Action::Block && seen(&rule.file)).count() as u32;
        let unheld = self.unheld().iter().filter(|app| seen(&app.file)).count() as u32;
        Status { state, mode: self.rules.mode, rules, blocks, unheld, pause_in, unconfirmed: self.unconfirmed.as_ref().map(|one| one.until.saturating_sub(now)), may_confirm: self.may_confirm(by), notice: self.notice, shield: self.rules.shield, shield_loose: if state == State::On { self.loose() } else { Shield::default() }, always_asks: !by.administrator }
    }

    pub fn answer(&mut self, order: Order, by: &By, now: u64) -> Reply {
        // After the PC was asleep, an answer can come before the next look.
        self.heed_the_silence(now);
        if by.administrator {
            return self.follow(order, by, now);
        }
        // Rules and modes hold for the whole PC. So for other accounts each change waits until
        // an administrator has said yes to Windows.
        match order {
            Order::Block { apps, sure } => self.propose(Big::Block { apps, sure }, by, now),
            Order::TurnOn { mode: Mode::BlockChosen } => self.propose(Big::TurnOn, by, now),
            Order::Resume => self.propose(Big::Resume, by, now),
            Order::Shield(parts) => self.propose(Big::Shield(parts), by, now),
            Order::TurnOn { .. } | Order::Forget { .. } => Reply::No(No::NotAllowed),
            // They confirm only what they turned on themselves, and Windows was asked about that.
            Order::Status | Order::Confirm | Order::TakeBack | Order::Rules { .. } | Order::Unheld { .. } | Order::Stopped | Order::ForgetStopped | Order::Propose(_) | Order::Ask { .. } | Order::Approve { .. } | Order::Fetch { .. } => self.follow(order, by, now),
        }
    }

    fn follow(&mut self, order: Order, by: &By, now: u64) -> Reply {
        let By { sid, approved, administrator } = *by;
        match order {
            Order::Status => Reply::Status(self.status(by, now)),
            Order::Rules { from } => self.page(by, from as usize),
            Order::Unheld { from } => {
                let seen = self.seen_by(by);
                let all: Vec<_> = self.unheld().into_iter().filter(|app| seen(&app.file)).collect();
                let apps = fitting(all.iter().skip(from as usize), |app| (&app.file, &app.name));
                Reply::Unheld { more: from as usize + apps.len() < all.len(), apps }
            }
            Order::Stopped => {
                self.hear();
                let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |since| since.as_secs());
                // An administrator gets one line for each app, whoever used it.
                let mut all = HashMap::<&String, Stop>::new();
                for ((key, _), (one, name)) in self.stopped.iter().filter(|((_, user), _)| administrator || user == sid) {
                    let ago = now.saturating_sub(one.last);
                    let line = all.entry(key).or_insert_with(|| Stop { name: name.clone(), file: one.file.clone(), times: 0, ago });
                    (line.times, line.ago) = (line.times.saturating_add(one.times), line.ago.min(ago));
                }
                let mut all: Vec<_> = all.into_values().collect();
                all.sort_by(|a, b| (a.ago, &a.name).cmp(&(b.ago, &b.name)));
                Reply::Stopped(fitting(all.iter(), |one| (&one.file, &one.name)))
            }
            Order::ForgetStopped => {
                self.hear();
                self.stopped.retain(|(_, user), _| !administrator && user != sid);
                Reply::Done
            }
            Order::Block { apps, sure } => match self.all_to_block(apps, sure, false) {
                Ok(rules) if self.is_too_fast(&rules, now) => Reply::No(No::TooFast),
                Ok(rules) => self.add(rules, now),
                Err(no) => Reply::No(no),
            },
            Order::Forget { file } if self.blocks(&file) => Reply::No(No::NotAllowed),
            Order::Forget { file } => {
                let mut rules = self.rules.clone();
                if rules.remove(&file).is_some() { self.change(rules, now) } else { Reply::No(No::Unknown) }
            }
            Order::TurnOn { mode: Mode::Off } => Reply::No(No::NotAllowed),
            Order::TurnOn { mode: Mode::AskFirst } if !self.asks => Reply::No(No::Nonsense),
            // It would let more through than before, and Windows has not asked about that.
            Order::TurnOn { mode: Mode::BlockChosen } if self.rules.mode == Mode::AskFirst => Reply::No(No::NotAllowed),
            Order::TurnOn { mode } => {
                self.pause.resume();
                self.switch_on(self.rules.clone(), mode, sid, now)
            }
            Order::Confirm | Order::TakeBack if self.unconfirmed.is_none() => Reply::No(No::Unknown),
            Order::Confirm | Order::TakeBack if !self.may_confirm(by) => Reply::No(No::NotAllowed),
            Order::Confirm => {
                let before = self.unconfirmed.take();
                if !self.keep(&self.rules) {
                    self.unconfirmed = before;
                    return Reply::No(No::NotSaved);
                }
                self.seen_if(Reply::Done)
            }
            Order::TakeBack => {
                self.switch_off();
                self.pause.resume();
                self.refresh(now);
                self.seen_if(Reply::Done);
                // Windows didn't ask about it, so it is said where everybody sees it.
                self.notice = Some(Notice::TakenBack);
                Reply::Done
            }
            Order::Resume => {
                self.pause.resume();
                self.refresh(now);
                Reply::Done
            }
            Order::Shield(parts) if parts.is_off() => Reply::No(No::Nonsense),
            Order::Shield(parts) => {
                let mut rules = self.rules.clone();
                rules.shield = rules.shield.and(parts);
                let mode = if rules.mode == Mode::Off { Mode::BlockChosen } else { rules.mode };
                self.switch_on(rules, mode, sid, now)
            }
            Order::Propose(big) => self.propose(big, by, now),
            Order::Ask { .. } | Order::Approve { .. } if !approved => Reply::No(No::NotAllowed),
            Order::Ask { number } => {
                self.waiting.retain(|waiting| waiting.until > now);
                let Some(waiting) = self.waiting.iter_mut().find(|waiting| waiting.number == number && !matches!(waiting.what, What::Export(_))) else { return Reply::No(No::Unknown) };
                // Windows has asked by now, and the person needs time to read.
                waiting.until = now + PATIENCE;
                let Some(at) = self.waiting.iter().position(|waiting| waiting.number == number) else { return Reply::No(No::Unknown) };
                let question = self.question(&self.waiting[at].what);
                self.waiting[at].shown = [question.frees.clone(), question.blocks.clone()];
                Reply::Question(question)
            }
            Order::Approve { number } => match self.take(|waiting| waiting.number == number && !matches!(waiting.what, What::Export(_)), now) {
                // Rules can change while the question is open, and then a Yes would do something else.
                Some(waiting) if { let now = self.question(&waiting.what); [now.frees, now.blocks] != waiting.shown } => Reply::No(No::Unknown),
                Some(waiting) => {
                    let done = self.carry_out(waiting, now);
                    self.seen_if(done)
                }
                None => Reply::No(No::Unknown),
            },
            Order::Fetch { number } => match self.take(|waiting| waiting.number == number && waiting.sid == sid && matches!(waiting.what, What::Export(_)), now) {
                Some(Waiting { what: What::Export(text), .. }) => Reply::Text(text),
                _ => Reply::No(No::Unknown),
            },
        }
    }

    /// A choice that only a person makes also means that they saw what was said about the rules.
    fn seen_if(&mut self, reply: Reply) -> Reply {
        if reply == Reply::Done {
            self.notice = None;
            if self.unconfirmed.is_none() {
                let _ = fs::remove_file(self.confirm_mark());
            }
        }
        reply
    }

    fn blocks(&self, file: &File) -> bool {
        self.rules.of(file).is_some_and(|rule| rule.action == Action::Block)
    }

    /// Where only chosen apps are blocked, a person lets an app through with all its versions. In
    /// "Ask me first" it is only this very file.
    fn allows(&self, file: &File) -> bool {
        self.rules.of(file).is_some_and(|rule| rule.action == Action::Allow && (self.rules.mode == Mode::BlockChosen || rule.fits(Program { file, publisher: None })))
    }

    /// What the person is shown after Windows has asked. The paths are those of the rules, not
    /// what the program that proposed it says.
    fn question(&self, what: &What) -> Question {
        let blocked = self.rules.iter().filter(|rule| rule.action == Action::Block).count() as u32;
        let frees = |rules: &mut dyn Iterator<Item = &Rule>| rules.filter(|rule| rule.action == Action::Allow).filter_map(|rule| match self.rules.of(&rule.file) {
            Some(now) if now.action == Action::Block => Some(now.file.clone()),
            _ => (self.rules.mode == Mode::AskFirst).then(|| rule.file.clone()),
        }).collect::<Vec<_>>();
        let (what, frees, blocks) = match what {
            What::Asked(Big::TurnOff) => (Asks::TurnOff, Vec::new(), Vec::new()),
            What::Asked(Big::Pause) => (Asks::Pause, Vec::new(), Vec::new()),
            What::Asked(Big::PauseFor { minutes }) => (Asks::PauseFor { minutes: *minutes }, Vec::new(), Vec::new()),
            What::Asked(Big::Wipe) => (Asks::Wipe, Vec::new(), Vec::new()),
            What::Asked(Big::Unshield(parts)) => (Asks::Unshield(*parts), Vec::new(), Vec::new()),
            What::Asked(Big::TurnOn) => (Asks::TurnOn, Vec::new(), Vec::new()),
            What::Asked(Big::Resume) => (Asks::Resume, Vec::new(), Vec::new()),
            What::Asked(Big::Shield(parts)) => (Asks::Shield(*parts), Vec::new(), Vec::new()),
            What::Unblock(rules, _) => (Asks::Unblock, frees(&mut rules.iter()), Vec::new()),
            What::Block(rules) => (if rules.iter().any(|rule| vpn::looks_like_one(&rule.file) || (self.careful)(&rule.file)) { Asks::Block } else { Asks::BlockApp }, Vec::new(), rules.iter().map(|rule| rule.file.clone()).collect()),
            What::Import(all) => {
                let care = all.new.iter().chain(&all.changed).filter(|rule| rule.action == Action::Block && (vpn::looks_like_one(&rule.file) || (self.careful)(&rule.file)));
                (Asks::Import(self.summary(all)), frees(&mut all.new.iter().chain(&all.changed)), care.map(|rule| rule.file.clone()).collect())
            }
            // The others were made into one of those above when they were proposed.
            What::Asked(Big::Export | Big::Import { .. } | Big::Unblock { .. } | Big::Block { .. }) | What::Export(_) => (Asks::Export, Vec::new(), Vec::new()),
        };
        Question { what, blocked, frees, blocks }
    }

    fn summary(&self, all: &Import) -> Summary {
        let blocks = |which: &dyn Fn(&File) -> bool| all.new.iter().chain(&all.changed).filter(|rule| rule.action == Action::Block && which(&rule.file)).count() as u32;
        Summary {
            new: all.new.len() as u32, changed: all.changed.len() as u32, same: all.same as u32, skipped: all.skipped as u32, allows: all.allows() as u32,
            vpns: blocks(&vpn::looks_like_one), careful: blocks(&|file| (self.careful)(file)),
        }
    }

    fn page(&self, by: &By, from: usize) -> Reply {
        let seen = self.seen_by(by);
        let all: Vec<_> = self.rules.iter().filter(|rule| seen(&rule.file)).collect();
        let rules = fitting(all.iter().skip(from).copied(), |rule| (&rule.file, &rule.name));
        let more = from + rules.len() < all.len();
        Reply::Rules { rules, more }
    }

    fn take(&mut self, which: impl Fn(&Waiting) -> bool, now: u64) -> Option<Waiting> {
        self.waiting.retain(|waiting| waiting.until > now);
        self.waiting.iter().position(which).map(|at| self.waiting.remove(at))
    }

    fn propose(&mut self, big: Big, by: &By, now: u64) -> Reply {
        let sid = by.sid;
        let mut summary = None;
        let what = match big {
            // It would hide whether everything still works.
            Big::Pause | Big::PauseFor { .. } if self.unconfirmed.is_some() => return Reply::No(No::Nonsense),
            Big::Pause if self.rules.mode == Mode::Off => return Reply::No(No::Nonsense),
            Big::Pause if let Err(TooSoon(wait)) = self.pause.clone().short(now) => return Reply::No(No::TooSoon(wait)),
            Big::PauseFor { minutes } if minutes == 0 || minutes > LONGEST_PAUSE || self.rules.mode == Mode::Off => return Reply::No(No::Nonsense),
            // The same as with one click, or there is nothing to ask about.
            Big::TurnOn if self.rules.mode == Mode::AskFirst => return Reply::No(No::NotAllowed),
            Big::Shield(parts) if parts.is_off() => return Reply::No(No::Nonsense),
            Big::Unshield(parts) if parts.both(self.rules.shield).is_off() => return Reply::No(No::Unknown),
            Big::Unshield(parts) => What::Asked(Big::Unshield(parts.both(self.rules.shield))),
            Big::Import { text } => match import(&text, &self.rules, &self.essential) {
                Ok(all) => {
                    summary = Some(self.summary(&all));
                    What::Import(all)
                }
                Err(refused) => return Reply::No(No::Import(refused)),
            },
            Big::Block { apps, sure } => match self.all_to_block(apps, sure, true) {
                Ok(rules) => What::Block(rules),
                Err(no) => return Reply::No(no),
            },
            Big::Unblock { apps } if apps.is_empty() || apps.len() > MOST_UNBLOCKED || !apps.iter().all(|app| is_plain(&app.name)) => return Reply::No(No::Nonsense),
            Big::Unblock { apps } => {
                let mode = self.rules.mode;
                if mode != Mode::AskFirst && !apps.iter().any(|app| self.blocks(&app.file)) {
                    return Reply::No(No::Unknown);
                }
                // Who signed it counts from now, so a file exchanged meanwhile is not let through.
                let rules = apps.into_iter().map(|app| {
                    let publisher = if mode == Mode::AskFirst { self.signer(&app.file).filter(|publisher| is_plain(publisher)) } else { None };
                    Rule { name: app.name, file: app.file, publisher, action: Action::Allow }
                });
                What::Unblock(rules.collect(), mode)
            }
            big => What::Asked(big),
        };
        // One at a time for each person. A newer one takes its place.
        self.waiting.retain(|waiting| waiting.sid != sid);
        self.last_number = self.last_number.wrapping_add(1);
        let question = self.question(&what);
        self.waiting.push(Waiting { number: self.last_number, sid: sid.into(), until: now + PATIENCE, shown: [question.frees, question.blocks], homes: (!by.administrator).then(|| (self.homes)()), what });
        Reply::Number { number: self.last_number, import: summary }
    }

    fn carry_out(&mut self, waiting: Waiting, now: u64) -> Reply {
        match waiting.what {
            What::Asked(Big::TurnOff) => {
                // Off now in any case, also if the disk is full.
                self.pause.resume();
                self.switch_off();
                self.refresh(now);
                if self.keep(&self.rules) { Reply::Done } else { Reply::No(No::NotSaved) }
            }
            What::Asked(Big::Pause) => match self.pause.short(now) {
                Ok(()) => {
                    self.refresh(now);
                    Reply::Done
                }
                Err(TooSoon(wait)) => Reply::No(No::TooSoon(wait)),
            },
            What::Asked(Big::PauseFor { minutes }) => {
                self.pause.long(now, u64::from(minutes) * 60);
                self.refresh(now);
                Reply::Done
            }
            What::Asked(Big::Wipe) => {
                let mut rules = self.rules.clone();
                rules.clear();
                self.change(rules, now)
            }
            What::Asked(Big::Unshield(parts)) => {
                let mut rules = self.rules.clone();
                rules.shield = rules.shield.without(parts);
                self.change(rules, now)
            }
            What::Asked(big @ (Big::TurnOn | Big::Resume | Big::Shield(_))) => {
                let order = match big {
                    Big::Shield(parts) => Order::Shield(parts),
                    Big::Resume => Order::Resume,
                    _ => Order::TurnOn { mode: Mode::BlockChosen },
                };
                self.follow(order, &By { sid: &waiting.sid, approved: true, administrator: true }, now)
            }
            What::Asked(Big::Export) => {
                let mut rules = self.rules.clone();
                for file in rules.iter().map(|rule| rule.file.clone()).filter(|file| !waiting.seen(file)).collect::<Vec<_>>() {
                    rules.remove(&file);
                }
                self.waiting.push(Waiting { what: What::Export(export(&rules)), until: now + PATIENCE, ..waiting });
                Reply::Done
            }
            What::Import(all) => {
                let mut rules = self.rules.clone();
                match all.put_into(&mut rules, &self.essential) {
                    0 => self.change(rules, now),
                    _ => Reply::No(No::TooMany),
                }
            }
            What::Block(asked) => {
                // A path may lead to another file by now, and nobody was asked about that one.
                let still = |rule: &Rule| self.to_block(rule.name.clone(), rule.file.clone(), true, true).ok().as_ref() == Some(rule);
                if asked.iter().all(still) { self.add(asked, now) } else { Reply::No(No::Unknown) }
            }
            What::Unblock(_, mode) if mode != self.rules.mode => Reply::No(No::Unknown),
            What::Unblock(apps, mode) => {
                let mut rules = self.rules.clone();
                for rule in apps {
                    if mode != Mode::AskFirst {
                        // Without a rule an app is free here. One that allows can stay.
                        if self.blocks(&rule.file) {
                            rules.remove(&rule.file);
                            // Another rule may lead here through a link, such as the one from before
                            // it was moved. That one stays, because it wasn't in the question. This
                            // app gets a rule that lets it through instead.
                            let led = rules.iter().filter(|other| other.action == Action::Block).flat_map(|other| versions(&other.file).0).filter_map(|file| real(&file).ok()).find(|to| to.same_app(&rule.file));
                            if let Some(file) = led && rules.set(Rule { file, ..rule }, &self.essential).is_err() {
                                return Reply::No(No::TooMany);
                            }
                        }
                    } else if rules.set(rule, &self.essential).is_err() {
                        return Reply::No(No::TooMany);
                    }
                }
                self.change(rules, now)
            }
            What::Asked(Big::Import { .. } | Big::Unblock { .. } | Big::Block { .. }) | What::Export(_) => Reply::No(No::Unknown),
        }
    }
}

/// Windows changes a folder's time when something in it is added, renamed or removed.
fn changed(folder: &str) -> Option<SystemTime> {
    let mine = folder.to_string();
    patient::look(folder, move || {
        is_here(&mine).ok()?;
        fs::metadata(mine).and_then(|about| about.modified()).ok()
    })?
}

fn stamp(file: &File) -> Option<Stamp> {
    let mine = file.clone();
    patient::look(file.path(), move || {
        let about = fs::symlink_metadata(mine.path()).ok().filter(fs::Metadata::is_file)?;
        Some((about.modified().ok()?, about.len()))
    })?
}

/// This file, and the same one in folders beside it that are named after other versions. Also
/// whether all of those folders could be looked into.
fn versions(file: &File) -> (Vec<File>, bool) {
    let mine = file.clone();
    patient::look(file.path(), move || find_versions(&mine)).unwrap_or_else(|| (vec![file.clone()], false))
}

fn find_versions(file: &File) -> (Vec<File>, bool) {
    let whole = Cell::new(true);
    let (own, general) = (file.path().split('\\'), file.key());
    let mut found = vec![String::new()];
    for (part, general) in own.zip(general.split('\\')) {
        if !general.contains('*') {
            found.iter_mut().for_each(|path| *path += &if path.is_empty() { part.to_string() } else { format!("\\{part}") });
            continue;
        }
        let mut next = found.iter().flat_map(|path| {
            let folder = format!("{path}\\");
            // Through links too, or an app could hide behind one, but never to another PC.
            let folders = is_here(&folder).and_then(|()| Ok(fs::read_dir(folder)?));
            if folders.as_ref().is_err_and(|why| *why != Why::Missing) {
                whole.set(false);
            }
            let folders = folders.into_iter().flatten().flatten();
            folders.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir() || kind.is_symlink())).filter_map(move |entry| {
                let name = entry.file_name().into_string().ok().filter(|name| key(&format!("{path}\\{name}\\x")).rsplit('\\').nth(1) == Some(general))?;
                Some((entry.metadata().and_then(|about| about.modified()).ok(), format!("{path}\\{name}")))
            })
        }).collect::<Vec<_>>();
        // The newest ones, if there are too many.
        next.sort_by_key(|(when, _)| std::cmp::Reverse(*when));
        if next.len() > MOST_FOLDERS {
            whole.set(false);
        }
        found = next.into_iter().map(|(_, path)| path).take(MOST_FOLDERS).collect();
    }
    let mut all: Vec<_> = found.iter().filter_map(|path| File::new(path)).filter(|other| real(other) != Err(Why::Missing)).take(MOST_VERSIONS + 1).collect();
    if all.len() > MOST_VERSIONS {
        whole.set(false);
        all.truncate(MOST_VERSIONS);
    }
    if !all.contains(file) {
        all.push(file.clone());
    }
    (all, whole.get())
}

/// The first of them, as many as go into one reply.
fn fitting<'a, T: Clone + 'a>(all: impl Iterator<Item = &'a T>, of: impl Fn(&T) -> (&File, &String)) -> Vec<T> {
    let mut room = PAGE;
    all.take_while(|one| {
        let (fits, (file, name)) = (room > 0, of(one));
        room = room.saturating_sub(file.path().len() + name.len() + 200);
        fits
    }).cloned().collect()
}

#[cfg(test)]
#[path = "guard_tests.rs"]
mod tests;

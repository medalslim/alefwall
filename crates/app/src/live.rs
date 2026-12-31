//! What this PC's apps are really doing, from what Windows tells any program. It only
//! looks: nothing here can stop, change or send anything.

mod data;
mod files;
pub mod doors;
pub mod lines;
pub mod makers;
pub mod notes;
mod names;
mod openers;
mod own;
mod rules;
mod service;
#[cfg(any(test, feature = "trial"))]
pub mod storm;

use alefwall_watch::flows::Unread;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    net::IpAddr,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use alefwall_core::{
    companies::{self, Company},
    counting::Amount,
    diary::{Day, Diary, OTHERS, is_cut},
    exact::{is_odd, text},
    explain::{Facts, explain},
    groups::{self, Group},
    misused::{self, Tool},
    parts,
    ports,
    programs,
    usual,
    verified::{Doubt, Signature},
    ways::{self, Ways},
};
use windows::{
    Win32::Globalization::{GEO_FRIENDLYNAME, GetGeoInfoEx},
    core::HSTRING,
};

pub use data::{Counting, can_start};
use data::Counted;
pub use service::{Health, Service};
use service::Talk;
use lines::Table;
pub use alefwall_watch::{apps::hands_off, kept::{History, Kept, history}, net::program};
pub use files::{READ_FILES, certificate, read_for_window};
#[cfg(not(any(test, feature = "trial")))]
pub use files::signature_of;
pub use rules::{READ_RULES, read_for_window as read_rules_for_window};
use files::{About, Files};
use alefwall_tray::{
    mullvad::{Mullvad, Status},
    vpn::{self, Memory},
};
use alefwall_watch::{
    apps::{LOST, SERVICES, WINDOWS_ITSELF, in_windows_folder, is_mesh, is_mullvad, key},
    kept::local_minute,
    net::{self, Cards, Link, News, Paths},
    vpn::{Carriers, Carries, Found, Home, Looker, Near, Search, among_own},
};

#[cfg(any(test, feature = "trial"))]
use {
    alefwall_service::wire::{Links, Row},
    alefwall_core::inbound::Wall,
    alefwall_watch::{flows::{Ends, Flows, Heard, Listed, State}, net::Door},
};

use crate::{blocking::Blocking, my_data, safety::locked, when};
use crate::book::{App, Live, Note, Place, Route, Unusual, Vpn, What, World};
use crate::proof::clean;

/// Whether anyone can see the window. If not, it looks less often.
static WATCHED: AtomicBool = AtomicBool::new(true);

pub fn watched(seen: bool) {
    WATCHED.store(seen, Ordering::Relaxed);
}

pub fn pause() -> Duration {
    Duration::from_secs(if WATCHED.load(Ordering::Relaxed) { 1 } else { 10 })
}

/// Alefwall changed something in the VPN, so its settings are read again at the next look.
static VPN_CHANGED: AtomicBool = AtomicBool::new(false);

pub fn vpn_changed() {
    VPN_CHANGED.store(true, Ordering::Relaxed);
}

/// Seconds for which connections are still followed after an app needed that.
const FOLLOW: f64 = 30.0;

/// An app that went quiet stays in the list this long, so rows do not jump about.
const LINGER: f64 = 60.0;
/// So long, in seconds, an app may wait for an answer before the window says that none comes.
/// After as long without another try it has given up.
const UNANSWERED: (f64, f64) = (10.0, 40.0);
/// Speeds are the average of this many seconds, so that they can be read.
const EVEN: f64 = 3.0;
/// And for the order of the list, of this many, so that rows stay where they are.
const STEADY: f64 = 10.0;
/// Bytes a second that make an app active, and bytes in an hour that make it worth a line later.
const WORTH: f64 = 500.0;
const WORTH_LATER: u64 = 100_000;
/// Seconds between two saves of the whole history. In between, a small file takes what is
/// new, so that a crash costs a minute at most and little is written.
const SAVE: f64 = 900.0;
const SAVE_RECENT: f64 = 50.0;
/// More than this are not told apart. No PC comes close.
const MOST_APPS: usize = 600;

/// One app as the list knows it. It keeps its place for as long as the window is open.
struct Known {
    key: String,
    /// What its row was called up to 0.9.3.
    earlier: String,
    path: String,
    online_at: Option<f64>,
    /// Since when it sends without any answer, and when it last sent something.
    asks: Option<(f64, f64)>,
    /// Bytes received and sent each second, and the looks they come from: how many seconds
    /// each took, and what moved in it.
    rate: (f64, f64),
    moved: Vec<(f64, Amount)>,
    /// Bytes each second, evened out over a longer time, and the last minute with any worth
    /// a line.
    steady: f64,
    active_at: Option<u64>,
}

/// What one look found, before it is put into words.
#[derive(Default)]
struct Look {
    links: Vec<Link>,
    /// Programs with an open UDP port.
    udp: Vec<u32>,
    /// What of Windows' lists of these couldn't be read.
    unread: Unread,
    paths: HashMap<u32, PathBuf>,
    opened: HashMap<u32, usize>,
    /// The apps that have a rule.
    ruled: Arc<Vec<PathBuf>>,
    /// The VPN's state, and which apps are set to go around it.
    status: Status,
    /// This PC's addresses inside VPNs, and the programs that carry them.
    tunnel: Vec<IpAddr>,
    /// The same in tunnels that lead only to some networks.
    private: Vec<IpAddr>,
    /// Which private addresses are at home.
    home: Home,
    /// Programs that were seen going around the VPN without being on its list, and which one
    /// on the list opened them, if that is certain.
    opened_by: HashMap<u32, Option<PathBuf>>,
    carriers: Carriers,
    /// The amounts of those programs are only what is their own.
    own_amounts: bool,
    went_off: bool,
    vpn_known: bool,
    two_vpns: bool,
    /// For programs that are set to skip the VPN: how many connections go through it and
    /// around it. Windows' own list has no UDP, which most games use.
    ways: HashMap<u32, [usize; 2]>,
    total: String,
    counted: Counted,
    /// Seconds since the window opened, and the minute on the clock.
    time: f64,
    minute: u64,
}

impl Look {
    /// Through a tunnel to some networks only, or to one of the person's own devices.
    fn is_private(&self, local: IpAddr, remote: IpAddr) -> bool {
        self.private.contains(&local) || among_own(&self.tunnel, local, remote)
    }

    fn near(&self, local: IpAddr, remote: IpAddr) -> Near {
        self.home.near(&self.tunnel, &self.private, local, remote)
    }

    /// To the internet, or through the VPN to wherever it leads.
    fn goes_out(&self, local: IpAddr, remote: IpAddr) -> bool {
        matches!(self.near(local, remote), Near::Far | Near::Within) && !self.is_private(local, remote)
    }

    /// Programs with a connection that surely leaves outside the VPN, although nobody put them
    /// on its list.
    fn outside(&self) -> HashSet<u32> {
        let (Some(split), Home::Some { addresses, .. }) = (self.status.split.as_ref().filter(|split| split.on && self.vpn_known && self.status.vpn.carries()), &self.home) else { return HashSet::new() };
        let out = self.links.iter().filter(|link| addresses.contains(&link.local) && self.near(link.local, link.remote) == Near::Far && !self.carriers.pids.contains(&link.pid));
        out.map(|link| link.pid).filter(|pid| self.paths.get(pid).is_some_and(|path| !split.has(&path.to_string_lossy()))).collect()
    }

    /// Whether a program is set to skip the VPN and is online, but nothing shows yet that it does.
    fn wants_ways(&self) -> bool {
        let Some(split) = self.status.split.as_ref().filter(|split| split.on && !split.apps.is_empty() && self.vpn_known && self.status.vpn.carries()) else { return false };
        let around: HashSet<_> = self.links.iter().filter(|link| !self.tunnel.contains(&link.local) && self.goes_out(link.local, link.remote)).map(|link| link.pid).collect();
        self.paths.iter().any(|(pid, path)| !around.contains(pid) && split.has(&path.to_string_lossy()))
    }

    /// The counting helper tells amounts by program only. What the VPN carries was counted
    /// already, for the apps it carries it for, so its programs are left out as a whole.
    fn leave_out_the_vpn(&mut self) {
        self.own_amounts = false;
        self.counted.amounts.retain(|pid, _| !self.carriers.pids.contains(pid));
    }

    /// Which way the data went, without the service. The helper doesn't say it for each
    /// connection, so only a program that uses one way alone counts for it.
    fn ways(&self, vpn: &Found) -> Ways {
        let mut all = Ways::default();
        for (pid, amount) in &self.counted.amounts {
            let way = |link: &Link| match () {
                () if self.is_private(link.local, link.remote) => ways::UNCLEAR,
                () if vpn.addresses.contains(&link.local) => ways::THROUGH,
                () if self.near(link.local, link.remote) == Near::Home => ways::HOME,
                () if self.near(link.local, link.remote) != Near::Far || self.carriers.unsure => ways::UNCLEAR,
                () => ways::AROUND,
            };
            let mut used = self.links.iter().filter(|link| link.pid == *pid).map(way);
            let way = match (&vpn.carries, used.next()) {
                (Carries::Nothing, _) => ways::OPEN,
                (Carries::Some | Carries::All, Some(first)) if !vpn.addresses.is_empty() && used.all(|way| way == first) => first,
                _ => ways::UNCLEAR,
            };
            all[way].add(Day { sent: amount.up, received: amount.down, ..Day::default() });
        }
        all
    }
}

#[derive(Default)]
struct Book {
    known: Vec<Known>,
    /// When some traffic was last missed.
    missed_at: Option<f64>,
    /// Programs that are a part of another one, for as long as the window is open.
    parts: BTreeMap<usize, usize>,
    /// Those of them that are another version of it, and not a helper.
    versions: BTreeSet<usize>,
    makers: makers::Makers,
    fine: notes::SharedFine,
    /// Rows that were seen skipping the VPN because of who opened them.
    opened: BTreeMap<usize, Opened>,
}

/// By whom, and since which minute.
struct Opened {
    by: PathBuf,
    since: u64,
}

impl Book {
    /// Puts the versions of an app together: the same folder but for the number, and a valid
    /// signature from the same publisher. The newest one leads.
    fn join_versions(&mut self, world: &World, look: &Look, kept: &Kept) {
        let running: HashSet<_> = look.paths.values().map(|path| programs::small(&text(path))).collect();
        let mut same: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
        for (at, known) in self.known.iter().enumerate() {
            let Some(folder) = programs::versions(&known.path).filter(|_| !is_odd(&known.path)) else { continue };
            let maker = match &world.apps[at].signature {
                Signature::Valid(maker) => {
                    self.makers.note(&known.key, Some(maker));
                    Some(maker.clone())
                }
                // What runs has to prove it itself. The file of an old version is gone.
                Signature::Unknown if running.contains(&programs::small(&known.path)) => None,
                Signature::Unknown => self.makers.of(&known.key).map(String::from),
                Signature::None | Signature::Bad => {
                    self.makers.note(&known.key, None);
                    None
                }
            };
            match maker {
                Some(maker) => same.entry((folder, maker)).or_default().push(at),
                None if self.versions.remove(&at) => _ = self.parts.remove(&at),
                None => {}
            }
        }
        for all in same.into_values() {
            let free = all.into_iter().filter(|at| !self.parts.contains_key(at));
            let mut free: Vec<_> = free.map(|at| (kept.diary.page(&self.known[at].key).map_or(u64::MAX, |page| page.first), at)).collect();
            free.sort_unstable();
            let Some((_, newest)) = free.pop() else { continue };
            for (_, at) in free {
                self.parts.values_mut().filter(|main| **main == at).for_each(|main| *main = newest);
                self.parts.insert(at, newest);
                self.versions.insert(at);
            }
        }
    }

    fn place(&mut self, key: String, path: &str) -> Option<usize> {
        if let Some(at) = self.known.iter().position(|known| known.key == key) {
            if !path.is_empty() && self.known[at].path != path {
                self.known[at].path = path.into();
            }
            return Some(at);
        }
        (self.known.len() < MOST_APPS).then(|| {
            self.known.push(Known { key, earlier: programs::earlier(path), path: path.into(), online_at: None, asks: None, rate: (0.0, 0.0), moved: Vec::new(), steady: 0.0, active_at: None });
            self.known.len() - 1
        })
    }

    /// Another file may have taken the place of one that shared a row. What runs has to prove it
    /// itself, so one in `unproven` leaves. A file that wasn't read yet, or is gone, changes nothing.
    fn part_again(&mut self, world: &World, unproven: &HashSet<usize>) {
        let of = |at: usize| &world.apps[at].signature;
        let apart = |part: usize, main: usize| match (of(part), of(main)) {
            (Signature::Valid(one), Signature::Valid(other)) => one != other,
            (one, other) => [one, other].iter().any(|signature| matches!(signature, Signature::None | Signature::Bad)),
        };
        self.parts.retain(|part, main| !apart(*part, *main) && !unproven.contains(part));
        self.versions.retain(|part| self.parts.contains_key(part));
    }

    /// Finds out which programs are parts of others, for the next look, and gives the rest
    /// names that tell them apart.
    fn name(&mut self, world: &mut World, look: &Look, kept: &Kept, unproven: &HashSet<usize>) {
        let of = |(app, known): (&App, &Known)| {
            let maker = if let Signature::Valid(maker) = &app.signature { Some(maker.clone()) } else { None };
            (known.path.clone(), app.name.clone(), maker)
        };
        let all: Vec<_> = world.apps.iter().zip(&self.known).map(of).collect();
        let programs: Vec<_> = all.iter().map(|(path, name, maker)| parts::Program { path, name, maker: maker.as_deref() }).collect();
        self.part_again(world, unproven);
        for (part, main) in parts::parts(&programs) {
            if !self.parts.contains_key(&part) && !self.parts.contains_key(&main) && !self.parts.values().any(|&main| main == part) {
                self.parts.insert(part, main);
            }
        }
        self.join_versions(world, look, kept);
        let shown: Vec<_> = (0..all.len()).filter(|at| !self.parts.contains_key(at) && world.apps[*at].ever).collect();
        let rest: Vec<_> = shown.iter().map(|&at| parts::Program { ..programs[at] }).collect();
        for (at, name) in parts::apart(&rest) {
            world.apps[shown[at]].name = name;
        }
        for (&part, &main) in &self.parts {
            let file = world.apps[part].file.clone();
            (world.apps[part].shown, world.apps[part].ever) = (false, false);
            world.parts.insert(self.known[part].key.clone(), main);
            if !world.apps[main].file.to_lowercase().contains(&file.to_lowercase()) {
                world.apps[main].file += &format!(" and {file}");
            }
        }
    }

    /// Says of an app that it skips the VPN because of another one, if that holds for all of it
    /// that was seen outside.
    fn say_who_opened(&mut self, world: &mut World, look: &Look) {
        let mut rows: BTreeMap<usize, Vec<Option<&PathBuf>>> = BTreeMap::new();
        for (pid, by) in &look.opened_by {
            let key = key(look.paths.get(pid), *pid);
            if let Some(at) = self.known.iter().position(|known| known.key == key) {
                rows.entry(self.parts.get(&at).copied().unwrap_or(at)).or_default().push(by.as_ref());
            }
        }
        for (at, all) in rows {
            let Some(by) = all[0].filter(|by| all.iter().all(|other| *other == Some(by))) else { continue };
            let app = &world.apps[at];
            if app.listed || app.route != Route::Around {
                continue;
            }
            world.apps[at].opened_by = Some(self.name_of(world, by));
            if self.opened.get(&at).is_none_or(|old| old.by != *by) {
                self.opened.insert(at, Opened { by: by.clone(), since: look.minute });
            }
        }
        // It stays until the app is closed or uses the VPN, so that it doesn't come and go.
        self.opened.retain(|at, _| {
            let app = &world.apps[*at];
            !app.listed && app.route != Route::Through && self.known[*at].online_at.is_some_and(|then| look.time - then < LINGER)
        });
    }

    fn name_of(&self, world: &World, path: &Path) -> String {
        let key = key(Some(&path.to_path_buf()), 0);
        let row = self.known.iter().position(|known| known.key == key).map(|at| self.parts.get(&at).copied().unwrap_or(at));
        let file = text(path);
        let short = file_name(&file);
        clean(&row.map_or_else(|| short.rsplit_once('.').map_or(short, |(name, _)| name).to_string(), |at| world.apps[at].name.clone()))
    }

    /// Notes about them. Not for Windows' own programs, and not for helpers that lie in the
    /// folder of the one on the list.
    fn skipping(&self, world: &World, look: &Look) -> Vec<Note> {
        if !(look.vpn_known && look.status.vpn.carries()) {
            return Vec::new();
        }
        let fine = locked(&self.fine);
        let note = |(&at, opened): (&usize, &Opened)| {
            let (app, by) = (&world.apps[at], text(&opened.by));
            let own = [WINDOWS_ITSELF, SERVICES, LOST, OTHERS].contains(&&*app.key) || in_windows_folder(&app.path);
            if own || self.parts.contains_key(&at) || openers::is_beside(&app.path, &opened.by) || fine.knows_opener(&app.key, &by) {
                return None;
            }
            let name = self.name_of(world, &opened.by);
            let words = format!("It was opened by {name}, which is set to skip the VPN. Close it and open it yourself to use the VPN.");
            Some(Note { app: at, minute: opened.since, what: What::Skips { by, name }, title: "Skips the VPN".into(), words })
        };
        self.opened.iter().filter_map(note).collect()
    }

    /// Names that rows had before: up to 0.9.3, and as an earlier version of the same app.
    fn renamed(&self) -> Vec<(String, String)> {
        let main = |at: usize| self.known[self.parts.get(&at).filter(|_| self.versions.contains(&at)).copied().unwrap_or(at)].key.clone();
        let mut renamed = Vec::new();
        for (at, known) in self.known.iter().enumerate().filter(|(_, known)| known.path.contains('.')) {
            if known.earlier != known.key {
                renamed.push((known.earlier.clone(), main(at)));
            }
            if self.versions.contains(&at) {
                renamed.push((known.key.clone(), main(at)));
            }
        }
        renamed
    }

    /// Puts a look into words. `about` tells what is known of a program file.
    fn write(&mut self, look: &Look, kept: &mut Kept, about: impl Fn(&Path) -> Option<About>) -> World {
        let place = |book: &mut Self, pid: u32| {
            let path = look.paths.get(&pid);
            let text = path.map(|path| text(path)).unwrap_or_default();
            let at = book.place(key(path, pid), &text)?;
            Some(book.parts.get(&at).copied().unwrap_or(at))
        };
        let mut links: BTreeMap<usize, Vec<&Link>> = BTreeMap::new();
        for link in &look.links {
            if let Some(at) = place(self, link.pid) {
                links.entry(at).or_default().push(link);
                self.known[at].online_at = Some(look.time);
            }
        }
        let mut amounts: BTreeMap<usize, Amount> = BTreeMap::new();
        for (&pid, amount) in &look.counted.amounts {
            if let Some(at) = place(self, pid) {
                amounts.entry(at).or_default().join(*amount);
                let known = &mut self.known[at];
                if amount.down > 0 {
                    known.online_at = Some(look.time);
                    known.asks = None;
                } else if amount.up > 0 {
                    known.asks = Some((known.asks.map_or(look.time, |(since, _)| since), look.time));
                }
            }
        }
        for (at, known) in self.known.iter_mut().enumerate() {
            let Some(seconds) = Some(look.counted.seconds as f64).filter(|&s| s > 0.0) else { break };
            let now = amounts.get(&at).copied().unwrap_or_default();
            known.moved.push((seconds, now));
            let mut sum = 0.0;
            // The newest looks that make up three seconds.
            let keep = known.moved.iter().rev().take_while(|(seconds, _)| { let more = sum < EVEN; sum += seconds; more }).count();
            known.moved.drain(..known.moved.len() - keep);
            let time: f64 = known.moved.iter().map(|(seconds, _)| seconds).sum();
            let each = |of: fn(&Amount) -> u64| known.moved.iter().map(|(_, amount)| of(amount) as f64).sum::<f64>() / time;
            known.rate = (each(|amount| amount.down), each(|amount| amount.up));
            let new = (now.down as f64 + now.up as f64) / seconds;
            known.steady += (new - known.steady) * (1.0 - (-seconds / STEADY).exp());
            if known.steady >= WORTH {
                known.active_at = Some(look.minute);
            }
        }
        kept.diary.open(look.minute, look.counted.on);
        if look.counted.on && look.counted.missed {
            kept.diary.miss(look.minute);
            kept.unsaved = true;
            self.missed_at = Some(look.time);
        }
        let missed = |days| kept.diary.missed(look.minute, days);
        let just_now = self.missed_at.is_some_and(|then| look.time - then < LINGER);
        let missed = [look.counted.on && just_now, missed(1), missed(7), missed(30), missed(366)];
        let udp: HashSet<_> = look.udp.iter().filter_map(|&pid| place(self, pid)).collect();
        // A rule must be easy to find again, also for an app that was not online for long.
        for path in look.ruled.iter() {
            self.place(key(Some(path), 0), &path.to_string_lossy());
        }
        for (&part, &main) in &self.parts {
            kept.unsaved |= kept.diary.unite(&self.known[part].key, &self.known[main].key);
        }
        // Apps from earlier days that have not been seen yet today.
        let earlier: Vec<_> = kept.diary.apps().map(|(key, page)| (key.to_string(), page.path.clone(), page.name.clone())).collect();
        let mut names = HashMap::new();
        for (key, path, name) in earlier {
            // One that was cut leads to no file, so nothing could be blocked by it.
            let path = if is_cut(&path) { "" } else { &path };
            if let Some(at) = self.place(key, path) {
                names.insert(at, name);
            }
        }

        let counted = kept.diary.recorded(look.minute, 1, 1, true) == [true];
        let mut world = World { minute: look.minute, ..World::default() };
        for (at, known) in self.known.iter().enumerate() {
            let none = Vec::new();
            let links = links.get(&at).unwrap_or(&none);
            let recent = known.online_at.is_some_and(|then| look.time - then < LINGER);
            let app = describe(known, links, amounts.get(&at), counted, udp.contains(&at), recent, names.get(&at), look, kept, &about);
            world.apps.push(app);
        }
        let running: HashSet<_> = look.paths.values().map(|path| programs::small(&text(path))).collect();
        let unproven = self.parts.keys().copied().filter(|&part| {
            let path = &self.known[part].path;
            running.contains(&programs::small(path)) && about(Path::new(path)).is_some_and(|about| about.signature == Signature::Unknown)
        }).collect();
        self.name(&mut world, look, kept, &unproven);
        self.say_who_opened(&mut world, look);
        world.renamed = self.renamed();
        let known: HashSet<_> = self.parts.iter().filter(|(_, main)| kept.diary.page(&self.known[**main].key).is_some()).map(|(part, _)| self.known[*part].key.as_str()).collect();
        self.makers.tidy(|key| known.contains(key) || kept.diary.page(key).is_some());
        world.order = (0..world.apps.len()).filter(|at| !self.parts.contains_key(at)).collect();
        // Those online first, each group by name, so a row moves only when that changes.
        world.order.sort_by_cached_key(|&at| {
            let known = &self.known[at];
            let recent = known.online_at.is_some_and(|then| look.time - then < LINGER);
            (!recent, world.apps[at].name.to_lowercase(), known.key.clone())
        });
        world.notes = notes::notes(&kept.diary, &world.apps, &world.order, look.minute, &locked(&self.fine));
        world.notes.extend(self.skipping(&world, look));
        world.notes.sort_by_key(|note| std::cmp::Reverse(note.minute));
        let midnight = look.minute - look.minute % 1440;
        world.many = [1, 7].map(|days| kept.diary.crowded(look.minute, days));
        let position = |(key, _): &(&str, _)| self.known.iter().position(|known| known.key == *key).filter(|at| !self.parts.contains_key(at));
        world.new = [midnight, midnight.saturating_sub(6 * 1440)].map(|from| kept.diary.new_since(from).iter().filter_map(position).collect());
        // Browsers and Windows reach new companies all the time, so that is no news.
        let telling = |app: &App| !matches!(app.group, Group::Browsing | Group::Windows | Group::Security);
        world.reached = [midnight, midnight.saturating_sub(6 * 1440)].map(|from| {
            let new = |(at, app): (usize, &App)| {
                let company = kept.diary.new_companies(&app.key, from).first()?.to_string();
                telling(app).then_some((at, company))
            };
            world.apps.iter().enumerate().filter_map(new).collect()
        });
        let online = (0..self.known.len()).filter(|at| links.contains_key(at) || amounts.get(at).is_some_and(|amount| amount.down > 0)).count();
        world.live = Some(Live { vpn: look.status.vpn, vpn_went_off: look.went_off, vpn_known: look.vpn_known, two_vpns: look.two_vpns, twice: look.counted.on && look.carriers.unsure, private_twice: look.counted.on && look.counted.private, total: look.total.clone(), online, counting: look.counted.on, unread: look.unread, missed, data: counted });
        world
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

/// The name of a program, who made it, and its signature.
fn identity(key: &str, path: &str, about: Option<&About>, checking: bool, earlier: Option<&str>) -> (String, String, Signature) {
    let file = file_name(path);
    let signature = about.map_or(Signature::Unknown, |a| a.signature.clone());
    let name = match key {
        WINDOWS_ITSELF => "Windows itself",
        SERVICES => "Windows services",
        LOST => "Unknown program",
        OTHERS => "Many other programs",
        _ => match (about, earlier) {
            (Some(About { name: Some(name), .. }), _) => name,
            (None, Some(name)) => name,
            _ => file.rsplit_once('.').map_or(file, |(name, _)| name),
        },
    };
    let maker = match &signature {
        _ if key == WINDOWS_ITSELF => "Microsoft".into(),
        Signature::Valid(publisher) => publisher.clone(),
        Signature::Bad => "Signature is not valid".into(),
        _ if checking => "Checking who made it".into(),
        Signature::None => "Publisher not known".into(),
        Signature::Unknown => "Not checked".into(),
    };
    (name.into(), maker, signature)
}

#[allow(clippy::too_many_arguments)]
fn describe(
    known: &Known,
    links: &[&Link],
    moved: Option<&Amount>,
    counted: bool,
    udp: bool,
    recent: bool,
    earlier: Option<&String>,
    look: &Look,
    kept: &mut Kept,
    about: &impl Fn(&Path) -> Option<About>,
) -> App {
    let path = known.path.as_str();
    let file = file_name(path);
    let odd = is_odd(path);
    let untouched = !path.is_empty() && !odd && hands_off(Path::new(path));
    let about = (!path.is_empty()).then(|| about(Path::new(path)));
    let checking = matches!(about, Some(None));
    let about = about.flatten();
    let (name, maker, signature) = identity(&known.key, path, about.as_ref(), checking, earlier.map(String::as_str));

    let moved = moved.copied().unwrap_or_default();
    // Windows also counts what an app only tried to send, so that alone isn't online.
    if !links.is_empty() || moved.down > 0 {
        kept.unsaved |= kept.diary.mark(&known.key, path, &name, look.minute);
    } else if moved.up > 0 {
        kept.diary.meet(&known.key, path, &name, look.minute);
    }
    if !links.is_empty() {
        let new = links.iter().map(|link| link.pid).collect::<HashSet<_>>().iter().filter_map(|pid| look.opened.get(pid)).sum();
        kept.diary.connect(&known.key, look.minute, links.len(), new);
        kept.unsaved |= new > 0;
    }
    if moved != Amount::default() {
        kept.diary.count(&known.key, look.minute, moved.up, moved.down);
        kept.unsaved = true;
    }
    let near = |link: &Link| look.near(link.local, link.remote);
    let far: Vec<_> = links.iter().filter(|l| near(l) == Near::Far).collect();
    let carries = |pid: &u32| *pid != 4 && look.paths.get(pid).is_some_and(|carrier| carrier.as_os_str() == path);
    let vpn_itself = is_mullvad(path, &signature) || look.carriers.pids.iter().any(carries);
    let group = match known.key.as_str() {
        WINDOWS_ITSELF | SERVICES => Group::Windows,
        LOST | OTHERS => Group::Unsure,
        // Its file is never opened, so this is a guess from the folder's name.
        _ if untouched => Group::Games,
        _ if checking => groups::guess(file),
        _ => groups::group(&signature, file),
    };
    let (nearby, ports): (Vec<&&Link>, Vec<&&Link>) = links.iter().partition(|link| near(link) == Near::Home);
    let [nearby, ports] = [nearby, ports].map(|links| links.iter().map(|link| link.port).collect::<Vec<_>>());
    // Not if the others' data that the VPN carries can't be told from its own.
    let carrier = vpn_itself || known.key == WINDOWS_ITSELF && look.carriers.pids.contains(&4);
    let rate = (look.counted.on && (look.own_amounts || !carrier)).then_some(known.rate);
    let runs = about.as_ref().and_then(|about| about.name.as_deref()).is_some_and(|name| misused::runs_commands(&signature, name));
    let tool = misused::tool(file, about.as_ref().is_some_and(|a| a.tool), &signature).or(runs.then_some(Tool::Runner));
    let explained = explain(&Facts {
        group,
        signature: &signature,
        services: matches!(known.key.as_str(), WINDOWS_ITSELF | SERVICES),
        lost: known.key == LOST,
        many: known.key == OTHERS,
        left_alone: untouched,
        odd,
        doubt: about.as_ref().and_then(|about| about.doubt),
        tool: tool.is_some_and(|tool| tool != Tool::Runner),
        vpn: vpn_itself.then_some(look.status.vpn.carries()),
        ports: &ports,
        nearby: &nearby,
        minutes: (0..60).filter(|m| kept.diary.online_in(&known.key, look.minute.saturating_sub(*m))).count() as u32,
        down: rate.map(|rate| rate.0),
        up: rate.map(|rate| rate.1),
    });
    let doing = match look.status.vpn {
        Vpn::On | Vpn::Part if vpn_itself => "Your VPN, connected",
        Vpn::Off if vpn_itself => "Your VPN, off",
        _ if vpn_itself => "Your VPN",
        _ if links.is_empty() && rate.is_some_and(|(down, up)| down + up > 0.0) => explained.short,
        _ if known.key == OTHERS => "Too many new ones to list",
        _ if links.is_empty() && recent => "Just went quiet",
        _ if links.is_empty() && udp => "May be online",
        _ if links.is_empty() => "Not online now",
        _ => explained.short,
    };
    // Whose networks it reaches, those with most connections first.
    let mut owners: Vec<(Option<Company>, usize)> = Vec::new();
    for owner in far.iter().map(|l| companies::of(l.remote)) {
        match owners.iter_mut().find(|(known, _)| *known == owner) {
            Some((_, count)) => *count += 1,
            None => owners.push((owner, 1)),
        }
    }
    owners.sort_by_key(|(owner, count)| (owner.is_none(), usize::MAX - count, *owner));
    if !far.is_empty() {
        for company in owners.iter().filter_map(|(owner, _)| *owner) {
            kept.diary.reach(&known.key, company.name, look.minute);
        }
    }
    let count = |links: &[&&Link]| links.iter().map(|l| l.remote).collect::<HashSet<_>>().len();
    let addresses = count(&far);
    let kinds: BTreeSet<_> = links.iter().map(|link| near(link)).collect();
    let (to, land) = match (owners.first(), owners.len()) {
        (None, _) if links.is_empty() => (String::new(), String::new()),
        (None, _) if kinds.len() == 1 => (kinds.first().map_or("", |near| whose(*near)).into(), String::new()),
        (None, _) => (format!("{} places", count(&links.iter().collect::<Vec<_>>())), "In private networks".into()),
        (Some((Some(company), _)), 1) => (company.name.into(), String::new()),
        (Some((Some(company), _)), n) => (company.name.into(), format!("and {} more", n - 1)),
        _ if addresses == 1 => ("1 place".into(), "Name not known".into()),
        _ => (format!("{addresses} places"), "Names not known".into()),
    };

    let hour = (look.minute / 60) as u32;
    let midnight = hour - hour % 24;
    let today = kept.diary.minutes(&known.key, midnight, hour + 1);
    let moved_today = kept.diary.today(&known.key, look.minute).bytes();
    let part = |part: u64| {
        let minutes = (0..5).filter(|m| kept.diary.online_in(&known.key, look.minute - part * 5 - m));
        minutes.count() as f32 / 5.0
    };

    // When it last did something worth a line. The hours before the window opened are only
    // known as a whole.
    let earlier = kept.diary.last_load(&known.key, WORTH_LATER).map(|hour| (u64::from(hour) * 60 + 59).min(look.minute));
    let seen = kept.diary.page(&known.key).map(|page| page.last()).filter(|_| links.is_empty());
    let last = known.active_at.max(earlier.filter(|_| known.active_at.is_none()).map(|then| then.min(seen.unwrap_or(then)))).or(seen);

    let listed = !path.is_empty() && look.status.split.as_ref().is_some_and(|split| split.on && split.has(path));
    // The list belongs to one VPN and says nothing while another one is on.
    let skips = listed && look.vpn_known && look.status.vpn.carries();
    let outside = |l: &&&&Link| !look.tunnel.contains(&l.local);
    let far: Vec<_> = links.iter().filter(|l| look.goes_out(l.local, l.remote)).collect();
    let mut around = far.iter().filter(outside).count();
    let mut within = far.len() - around;
    for (_, ways) in look.ways.iter().filter(|(pid, _)| skips && look.paths.get(pid).is_some_and(|of| of.as_os_str() == path)) {
        (within, around) = (within + ways[0], around + ways[1]);
    }
    let (vpn, route) = match look.status.vpn {
        Vpn::Missing => ("No VPN found", Route::Open),
        Vpn::Unknown => ("Can't tell", Route::Unknown),
        Vpn::Off => ("VPN is off", Route::Open),
        Vpn::Connecting | Vpn::Blocking => ("Not connected", Route::Unknown),
        _ if vpn_itself => ("On", Route::Itself),
        // Being on the VPN's list proves nothing. Its connections do.
        _ if skips && (look.tunnel.is_empty() || within + around == 0) => ("Set to skip it", Route::Set),
        _ if skips && around == 0 => ("Restart the app to skip it", Route::Late),
        _ if skips && within == 0 => ("Not used", Route::Around),
        _ if far.is_empty() && kinds.len() == 1 && kinds.contains(&Near::Home) => ("Not needed at home", Route::Near),
        _ if far.is_empty() && kinds.len() == 1 && kinds.contains(&Near::Private) => ("Private network", Route::Private),
        _ if far.is_empty() => ("Nothing to see now", Route::Unknown),
        _ if look.tunnel.is_empty() => ("Can't tell", Route::Unknown),
        _ if around == 0 => ("Used", Route::Through),
        _ => ("Not used by all", Route::Around),
    };

    App {
        key: known.key.clone(),
        group,
        explained,
        rate,
        icon: match known.key.as_str() {
            WINDOWS_ITSELF | SERVICES => "Windows Update".into(),
            _ if untouched || odd => String::new(),
            _ => path.into(),
        },
        name,
        maker,
        doing: doing.into(),
        to,
        land,
        amount: match rate {
            Some((down, up)) if down + up > 0.0 => crate::sample::amount((down + up) / 1000.0, 0),
            None if !look.counted.on && !links.is_empty() => links.len().to_string(),
            _ => "–".into(),
        },
        used: match today {
            _ if counted => crate::sample::some(moved_today as f64 / 1000.0, 1),
            0 => String::new(),
            _ => duration(today),
        },
        today: if counted { moved_today } else { today.into() },
        both: rate.map(|(down, up)| [down, up].map(|bytes| crate::sample::some(bytes / 1000.0, 0))),
        shown: recent || udp,
        ever: recent || udp || kept.diary.page(&known.key).is_some(),
        // Without counting, nobody knows how much goes which way.
        power: rate.map_or([0.0; 2], |(down, up)| [down, up].map(|bytes| crate::sample::power(bytes / 1000.0))),
        hour: (0..12).rev().map(part).collect(),
        file: file.into(),
        path: path.into(),
        program: file.into(),
        print: about.as_ref().and_then(|about| about.print.clone()).unwrap_or_default(),
        paper: about.as_ref().and_then(|about| about.paper.clone()),
        unchecked: match about.as_ref().and_then(|about| about.doubt) {
            Some(doubt) => doubt.words(),
            None if untouched => Doubt::LeftAlone.words(),
            None if checking => "Alefwall is reading this file right now.",
            None => "",
        },
        says: about.and_then(|about| about.says).unwrap_or_default(),
        steady: look.counted.on.then_some(if rate.is_some() { known.steady } else { 0.0 }),
        online: !links.is_empty() || udp,
        unanswered: links.is_empty() && known.asks.is_some_and(|(since, last)| last - since >= UNANSWERED.0 && look.time - last < UNANSWERED.1),
        last,
        mixed: kept.diary.mixed(&known.key, look.minute, 1),
        tool,
        reaches_out: !far.is_empty(),
        signature,
        odd,
        skips_vpn: skips,
        listed,
        route,
        opened_by: None,
        vpn: Some(vpn.into()),
        places: places(links, look),
    }
}

/// Whether it sends more on the day of `minute` than on its own normal days before. Says nothing for as long as
/// amounts are not counted, because then there are no days to compare with.
fn unusual(diary: &Diary, key: &str, minute: u64, now: u64, group: Group) -> Option<Unusual> {
    // Most apps end here, so the older days are looked at only now and then.
    let Day { sent: today, received, .. } = diary.today(key, minute);
    (today > usual::LEAST).then_some(())?;
    let accepted = diary.apps().find(|(name, _)| *name == key)?.1.accepted;
    let days = diary.sent(key, minute);
    let found = usual::check(&days, today, received, accepted)?;
    // A number and its unit stay on one line.
    let amount = |bytes: u64| crate::sample::amount(bytes as f64 / 1000.0, 1).replace(' ', "\u{a0}");
    let normal = if found.normal == 0 { "It normally sends nothing.".into() } else { format!("A normal day is about {}.", amount(found.normal)) };
    // What often does this. Nobody can tell from amounts, so it never sounds like a finding.
    let maybe = match group {
        Group::Work => "It could be a new backup.",
        Group::Chat => "A long video call or shared files can do that.",
        Group::Games => "Sharing a game or a recording can do that.",
        Group::Browsing => "Uploading photos or videos to a site can do that.",
        _ => "Backups, syncing and shared files can do that.",
    };
    let last = days.iter().rev().take(6).rev().chain([&today]);
    Some(Unusual {
        words: format!("{} sent {}. {normal} {maybe}", amount(found.today), when::on(minute, now)),
        days: last.map(|&day| (day as f32 / today as f32).min(1.0)).collect(),
    })
}

/// Where a connection goes that leads to no company.
pub fn whose(near: Near) -> &'static str {
    match near {
        Near::Far => "Owner not known",
        Near::Home => "Your network",
        Near::Within => "Inside your VPN",
        Near::Private => "Private network",
        Near::Unsure => "Can't tell",
    }
}

/// Connections by whose network they go to and what their port is normally used for, most
/// first.
fn places(links: &[&Link], look: &Look) -> Vec<Place> {
    let mut kinds: BTreeMap<(Near, Option<Company>, u16), Vec<&Link>> = BTreeMap::new();
    for link in links {
        let near = look.near(link.local, link.remote);
        let owner = if near == Near::Far { companies::of(link.remote) } else { None };
        kinds.entry((near, owner, link.port)).or_default().push(link);
    }
    let mut kinds: Vec<_> = kinds.into_iter().collect();
    kinds.sort_by_key(|(kind, links)| (usize::MAX - links.len(), *kind));
    let place = |((near, owner, port), mine): ((Near, Option<Company>, u16), Vec<&Link>)| {
        let words = ports::describe(port);
        let use_for = match words.split_once(", ") {
            Some((_, usual)) => usual[..1].to_uppercase() + &usual[1..],
            None => "Purpose unknown".into(),
        };
        let mut addresses: Vec<_> = mine.iter().map(|l| l.remote).collect();
        addresses.sort();
        addresses.dedup();
        let more = if addresses.len() > 3 { format!(" and {} more", addresses.len() - 3) } else { String::new() };
        let some: Vec<_> = addresses.iter().take(3).map(IpAddr::to_string).collect();
        let registered = owner.and_then(|company| Some(format!("\n{}, registered in {}", company.name, land(company.land?))));
        Place {
            what: match owner {
                Some(company) => company.name.into(),
                None => whose(near).into(),
            },
            place: use_for,
            share: mine.len() as f32 / links.len() as f32,
            port: words,
            address: some.join("\n") + &more + &registered.unwrap_or_default(),
        }
    };
    kinds.into_iter().take(6).map(place).collect()
}

/// The name of a country in the language of Windows, or its two letters.
pub fn land(code: &str) -> String {
    let mut name = [0u16; 128];
    // SAFETY: the buffer is as long as stated, and Windows ends it with a zero.
    let length = unsafe { GetGeoInfoEx(&HSTRING::from(code), GEO_FRIENDLYNAME, Some(&mut name)) };
    match usize::try_from(length) {
        Ok(length @ 2..=128) => String::from_utf16_lossy(&name[..length - 1]),
        _ => code.into(),
    }
}

fn duration(minutes: u32) -> String {
    match minutes {
        0..60 => format!("{minutes} min"),
        _ => format!("{} h {} m", minutes / 60, minutes % 60),
    }
}

/// How fast data goes in and out, from two looks at the network cards.
fn speed(before: &Cards, now: &Cards, seconds: f64) -> String {
    let rate = |then: u64, now: u64| crate::sample::amount(now.saturating_sub(then) as f64 / 1000.0 / seconds, 0);
    format!("{} down, {} up", rate(before.down, now.down), rate(before.up, now.up))
}

/// Where this PC's numbers come from: the history, whether a damaged one was set aside, and
/// the service if there is one.
pub struct Here {
    pub history: History,
    pub damaged: bool,
    pub service: Option<Service>,
    pub blocking: Option<Blocking>,
    pub folder: PathBuf,
    pub fine: notes::SharedFine,
}

impl Here {
    pub fn open(folder: &Path, service: Option<Service>) -> Self {
        let (history, damaged) = history(folder);
        if let Some(service) = &service {
            service.show(&mut locked(&history));
        }
        Self { history, damaged, service, blocking: None, folder: folder.into(), fine: Arc::new(std::sync::Mutex::new(notes::Fine::open(folder))) }
    }
}

/// Notices when a VPN that carried everything goes off.
#[derive(Default)]
struct Lost {
    was_on: bool,
    /// It was the one whose program Alefwall knows.
    known: bool,
    since: Option<f64>,
}

impl Lost {
    /// Seconds it has to stay off, because some go off for a moment to change servers.
    const WAIT: f64 = 2.0;

    fn look(&mut self, vpn: Vpn, known: bool, time: f64) -> bool {
        if vpn.carries() {
            self.known = known;
        }
        self.was_on |= vpn == Vpn::On;
        self.since = (vpn == Vpn::Off && self.was_on).then(|| self.since.unwrap_or(time));
        self.since.is_some_and(|since| time - since >= Self::WAIT)
    }
}

/// Seconds that two VPNs have to be on together before the window says so.
const TWO: f64 = 10.0;

/// Looks again each time it is asked, on the data thread.
pub fn source(here: Here, counting: Counting) -> impl FnMut() -> Arc<World> + Send + 'static {
    let (start, history, blocking) = (Instant::now(), here.history, here.blocking);
    let mut talk = here.service.map(Talk::new);
    let (paths, files) = (Paths::new(), Files::new());
    let mullvad = Mullvad::new(|| WATCHED.load(Ordering::Relaxed));
    let (mut looker, mut search, mut found) = (Looker::default(), Search::default(), Found::default());
    let mut memory = Memory::open(&here.folder);
    let mut lost = Lost::default();
    let mut two_since = None;
    let (mut book, mut news) = (Book { makers: makers::Makers::open(&here.folder), fine: here.fine, ..Book::default() }, News::default());
    let mut cards: Option<(Cards, f64)> = None;
    let (mut saved, mut saved_recent) = (0.0, 0.0);
    let mut before = HashMap::new();
    let mut unfinished = false;
    let mut follow_until = 0.0;
    let (mut table, mut reader): (Option<Table>, _) = (None, doors::Reader::default());
    let mut data = my_data::Reader::default();
    let mut openers = openers::Openers::default();
    move || {
        let mut look = Look { time: start.elapsed().as_secs_f64(), minute: local_minute(), ..Look::default() };
        let new = looker.look();
        if new != found || VPN_CHANGED.swap(false, Ordering::Relaxed) {
            found = new;
            mullvad.something_changed();
        }
        look.status = mullvad.newest();
        look.ruled = blocking.as_ref().map(Blocking::files).unwrap_or_default();
        // Its own tool says nothing about another VPN, or about two at once.
        let theirs = look.status.vpn == Vpn::On && found.by_programs + usize::from(found.in_windows) == 1;
        look.status.vpn = vpn::judge(&found, &look.status, memory.seen);
        memory.note(look.status.vpn);
        look.went_off = lost.look(look.status.vpn, theirs, look.time);
        look.vpn_known = lost.known;
        // Not while one takes the other's place.
        two_since = found.two.then(|| two_since.unwrap_or(look.time));
        look.two_vpns = two_since.is_some_and(|since| look.time - since >= TWO);
        look.tunnel.clone_from(&found.addresses);
        look.private.clone_from(&found.private);
        look.home.clone_from(&found.home);
        let (links, udp) = (net::links(), net::udp());
        look.unread = if links.1 == udp.1 { links.1 } else { Unread::Some };
        (look.links, look.udp) = (links.0, udp.0);
        // After half a list, the other half would seem new.
        if links.1 == Unread::Nothing {
            look.opened = news.since(&look.links);
        }
        let mut ended = HashMap::new();
        if let Some(talk) = &mut talk {
            if let Some((counted, opened, paths, carriers)) = talk.news(&history) {
                (look.carriers, look.own_amounts) = (carriers, true);
                if counted.on {
                    look.opened = opened;
                }
                (look.counted, ended) = (counted, paths);
            }
        } else {
            look.counted = counting.take();
        }
        let listed = if lines::is_listing() || look.time < follow_until {
            let table = table.get_or_insert_default();
            match &mut talk {
                Some(talk) => talk.links(table, &look),
                None => table.look(&net::listed(), &look),
            }
            table.pids()
        } else {
            table = None;
            HashSet::new()
        };
        let open = doors::is_reading().then(net::doors);
        // Only the service knows this.
        let moved = if my_data::is_reading() {
            data.read(look.time, || talk.as_mut()?.moved(&history, look.minute))
        } else {
            data = my_data::Reader::default();
            None
        };
        // The look before failed, and the bytes it had were lost with it.
        look.counted.missed |= std::mem::replace(&mut unfinished, true);
        let pids: HashSet<_> = look.links.iter().map(|l| l.pid).chain(look.udp.iter().copied()).chain(look.counted.amounts.keys().copied()).chain(listed).chain(open.iter().flat_map(|(doors, _)| doors).map(|door| door.pid)).collect();
        // Asked anew each time, because Windows uses process numbers again.
        // One that has just ended is still known from the look before.
        look.paths = pids.into_iter().filter_map(|pid| Some((pid, paths.of(pid).or_else(|| before.remove(&pid)).or_else(|| ended.remove(&pid))?))).collect();
        if look.paths.iter().any(|(pid, path)| before.get(pid) != Some(path)) {
            files.started(&look.paths);
        }
        before.clone_from(&look.paths);
        // The service sees more, so its word counts.
        if !matches!(&talk, Some(talk) if talk.is_on()) {
            let known: Vec<_> = look.paths.iter().filter(|(_, path)| files.about(path).is_some_and(|about| is_mullvad(&text(path), &about.signature))).map(|(pid, _)| *pid).collect();
            search.know_mesh(look.paths.iter().filter(|(_, path)| files.about(path).is_some_and(|about| is_mesh(&text(path), &about.signature))).map(|(pid, _)| *pid).collect());
            look.carriers = search.look(&found, look.links.iter().map(|link| (link.pid, link.local, link.remote)), &known, |pid| paths.of(pid));
            look.leave_out_the_vpn();
        }
        if let Some(now) = net::cards() {
            if let Some((before, then)) = &cards {
                look.total = speed(before, &now, look.time - then);
                if before.active != now.active {
                    mullvad.something_changed();
                }
            }
            cards = Some((now, look.time));
        }
        if look.wants_ways() {
            follow_until = look.time + FOLLOW;
        }
        if let Some(table) = table.as_mut().filter(|_| look.time < follow_until) {
            look.ways = table.ways(&look);
        }
        let outside = look.outside();
        openers.look(&outside, &look.paths, look.time, net::running, |pid| paths.of(pid));
        if let Some(split) = &look.status.split {
            look.opened_by = outside.into_iter().map(|pid| (pid, openers.listed(pid, split).map(PathBuf::from))).collect();
        }
        let mut kept = locked(&history);
        kept.diary.went(look.minute, &look.counted.ways.unwrap_or_else(|| look.ways(&found)));
        let mut world = book.write(&look, &mut kept, |path| files.about(path));
        if let Some(table) = table.as_mut().filter(|_| lines::is_listing()) {
            world.lines = Some(Arc::new(table.write(&look, &world, |path| files.about(path))));
        }
        world.moved = moved;
        if let Some((open, unread)) = &open {
            world.ports = reader.read(open, *unread, &look, &world, |path| files.about(path)).map(Arc::new);
        } else {
            // The rules are only kept while someone looks at them.
            reader = doors::Reader::default();
        }
        if look.time - saved > SAVE {
            (saved, saved_recent) = (look.time, look.time);
            kept.save();
        } else if look.time - saved_recent > SAVE_RECENT {
            saved_recent = look.time;
            kept.save_recent();
        }
        unfinished = false;
        Arc::new(world)
    }
}

/// The first look after a new install: no history, no VPN ever, and nothing online yet.
#[cfg(any(test, feature = "trial"))]
pub fn first_look() -> World {
    let look = Look { home: Home::All, minute: 224_000_000, time: 1.0, total: "0 KB/s down, 0 KB/s up".into(), status: Status { vpn: Vpn::Missing, ..Status::default() }, counted: Counted { on: true, seconds: 1, ..Counted::default() }, ..Look::default() };
    Book::default().write(&look, &mut Kept::nowhere(), |_| None)
}

/// A made-up look, put into words by the real code. For tests and pictures only.
#[cfg(any(test, feature = "trial"))]
pub fn pretend(vpn: Vpn, counting: bool) -> World {
    let program = |pid: u32, path: &str| (pid, PathBuf::from(path));
    let home = "C:\\Users\\Example\\AppData\\Local\\";
    let mut look = Look {
        paths: HashMap::from([
            program(1, "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe"),
            program(2, "C:\\Program Files (x86)\\Steam\\steam.exe"),
            program(3, &format!("{home}Discord\\app-1.0.1\\Discord.exe")),
            program(5, "C:\\Riot Games\\League of Legends\\Game\\League of Legends.exe"),
            program(6, &format!("{home}Temp\\setup_helper.exe")),
            program(7, "C:\\Windows\\System32\\svchost.exe"),
            program(8, "C:\\Program Files\\Mullvad VPN\\resources\\mullvad-daemon.exe"),
            program(9, "C:\\Windows\\System32\\spoolsv.exe"),
            program(10, "C:\\Program Files\\Microsoft OneDrive\\OneDrive.exe"),
            program(11, "C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"),
            program(12, &format!("{home}Spotify\\Spotify.exe")),
        ]),
        udp: vec![4, 7, 8, 1, 77],
        opened: HashMap::from([(1, 2)]),
        time: 100.0,
        minute: 224_000_000 / 1440 * 1440 + 15 * 60 + 20,
        total: "3.2 MB/s down, 120 KB/s up".into(),
        ..Look::default()
    };
    look.home = Home::All;
    if vpn.carries() {
        look.home = Home::Some { addresses: vec![[192, 168, 1, 5].into()], ways: Vec::new() };
        look.carriers.pids = [4, 8].into();
        look.tunnel = vec!["10.64.0.2".parse().unwrap()];
        look.status.split = Some(alefwall_tray::mullvad::Split { on: true, apps: vec!["c:\\riot games\\league of legends\\game\\league of legends.exe".into()] });
        look.vpn_known = true;
    }
    look.status.vpn = vpn;
    look.went_off = vpn == Vpn::Off;
    let mut add = |pid, count: u8, port, inside| {
        for n in 0..count {
            let local = if inside { "10.64.0.2" } else { "192.168.1.5" }.parse().unwrap();
            // In networks of Google, Valve, Cloudflare, Riot Games and Microsoft.
            let [a, b, c] = [[142, 250, 1], [155, 133, 246], [162, 159, 135], [0; 3], [104, 160, 131], [203, 0, 113], [13, 107, 42]][(pid as usize - 1).min(6)];
            let remote = IpAddr::from([a, b, c, pid as u8 * 20 + n]);
            look.links.push(Link { pid, local, local_port: 50_000 + u16::from(n), remote, port });
        }
    };
    add(1, 9, 443, true);
    add(2, 3, 443, true);
    add(2, 1, 27020, true);
    add(3, 4, 443, true);
    add(3, 1, 50004, true);
    add(5, 1, 5100, false);
    add(6, 1, 8443, true);
    add(7, 2, 443, true);
    add(10, 1, 443, true);
    add(11, 1, 443, true);
    look.links.push(Link { pid: 12, local: [10, 64, 0, 2].into(), local_port: 6, remote: [35, 186, 224, 25].into(), port: 4070 });
    look.links.push(Link { pid: 9, local: [192, 168, 1, 5].into(), local_port: 5, remote: [192, 168, 1, 20].into(), port: 9100 });
    // A browser that a program on the VPN's list opened.
    if vpn.carries() && std::env::var_os("ALEFWALL_TRIAL_OPENED").is_some() {
        look.links.iter_mut().filter(|link| link.pid == 1).for_each(|link| link.local = [192, 168, 1, 5].into());
        look.opened_by.insert(1, look.paths.get(&5).cloned());
    }
    let about = |path: &Path| {
        let (name, signed) = match file_name(&path.to_string_lossy()) {
            "chrome.exe" => ("Google Chrome", "Google LLC"),
            "steam.exe" => ("Steam", "Valve Corp."),
            "Spotify.exe" => ("Spotify", "Spotify AB"),
            "Discord.exe" => ("Discord", "Discord Inc."),
            "svchost.exe" => ("Host Process", "Microsoft Windows Publisher"),
            "mullvad-daemon.exe" => ("Mullvad VPN", "Mullvad VPN AB"),
            "OneDrive.exe" => ("Microsoft OneDrive", "Microsoft Corporation"),
            "spoolsv.exe" => ("Spooler SubSystem App", "Microsoft Windows"),
            "powershell.exe" => return Some(About { doubt: None, paper: None, name: Some("Windows PowerShell".into()), signature: Signature::Valid("Microsoft Windows".into()), tool: true, says: None, print: None }),
            "setup_helper.exe" => return Some(About { doubt: None, paper: None, name: None, signature: Signature::None, tool: false, says: Some("Setup Helper, Any Company".into()), print: Some("c".repeat(64)) }),
            _ => return Some(About { doubt: None, paper: None, name: None, signature: Signature::Unknown, tool: false, says: None, print: None }),
        };
        Some(About { doubt: None, paper: None, name: Some(name.into()), signature: Signature::Valid(signed.into()), tool: false, says: None, print: None })
    };
    let mut kept = Kept::nowhere();
    // A week of made-up hours, then this look.
    for (pid, path) in look.paths.iter().filter(|(pid, _)| **pid != 6) {
        for back in (1..7 * 24 * 60u64).filter(|back| (back / 37 + u64::from(*pid) * 5) % (u64::from(*pid) + 2) == 0) {
            let name = about(path).and_then(|a| a.name).unwrap_or_else(|| file_name(&path.to_string_lossy()).replace(".exe", ""));
            kept.diary.mark(&key(Some(path), *pid), &path.to_string_lossy(), &name, look.minute - back);
        }
        // And a year of totals, with a holiday and a few days on which it was closed.
        for back in (0..340u64).filter(|back| !(9..13).contains(back) && !(150..175).contains(back)) {
            let (minute, wave) = (look.minute - back * 1440, (back * 7 + u64::from(*pid) * 3) % 11);
            kept.diary.connect(&key(Some(path), *pid), minute, 1, 0);
            kept.diary.connect(&key(Some(path), *pid), minute, 0, (wave * 9 + 5) as usize * (12 - *pid as usize));
            kept.diary.open(minute, false);
            if counting && back < 250 && *pid != 8 {
                kept.diary.count(&key(Some(path), *pid), minute, (wave + 1) * 3_000_000, (wave + 2) * 90_000_000 / u64::from(*pid));
            }
        }
    }
    kept.diary.trim(look.minute, alefwall_core::diary::MOST_BYTES);
    // And a new backup, as it will look once amounts are counted.
    let drive = key(look.paths.get(&10), 10);
    for back in (0..8).filter(|_| counting) {
        let sent = if back == 0 { 4_200_000_000 } else { 55_000_000 + back * 1_500_000 };
        kept.diary.count(&drive, look.minute - back * 1440, sent, 2_000_000);
    }
    let mut book = Book::default();
    if counting {
        // Two looks, because speeds are evened out. What the VPN carries comes on top.
        look.counted = Counted { on: true, seconds: 1, ..Counted::default() };
        for (pid, down, up) in [(1, 12_400_000, 40_000), (2, 9_000, 7_000), (3, 60_000, 55_000), (5, 30_000, 12_000), (10, 9_000, 3_100_000), (8, 9_000_000, 9_000_000), (4, 7_000_000, 7_000_000)] {
            look.counted.amounts.insert(pid, Amount { down, up });
        }
        look.leave_out_the_vpn();
        (0..12).for_each(|_| _ = book.write(&look, &mut kept, about));
    }
    let mut world = book.write(&look, &mut kept, about);
    let (mut flows, mut table) = (Flows::default(), Table::default());
    heard(&mut flows, &mut table, &look, counting);
    world.lines = Some(Arc::new(table.write(&look, &world, about)));
    let door = |pid, udp, address: [u8; 4], port| Door { pid, udp, address: address.into(), port };
    let mut open = vec![
        door(4, false, [0; 4], 445), door(4, false, [10, 64, 0, 2], 139), door(3, true, [0; 4], 5353), door(5, false, [0; 4], 4444),
        door(5, false, [127, 0, 0, 1], 9222), door(2, false, [127, 0, 0, 1], 27_060), door(2, true, [0; 4], 27_036), door(12, false, [0; 4], 57_621),
    ];
    open.extend((0..40).map(|n| door(1, true, [0; 4], 50_000 + n)));
    open.extend([door(6, false, [0; 4], 4710), door(6, true, [0; 4], 8700), door(6, true, [0; 4], 8800)]);
    world.ports = Some(Arc::new(doors::put_together(&open, Some(&made_up_wall()), &look, &world, &HashMap::new(), &mut HashMap::new(), about)));
    world.moved = Some(Arc::new(my_data::made_up(&world)));
    world
}

/// Made-up rules of a test, beside its guard.
#[cfg(any(test, feature = "trial"))]
pub fn firewall_file() -> Option<PathBuf> {
    let guard = std::env::var("ALEFWALL_TRIAL_GUARD").ok()?;
    Some(Path::new(guard.split_once('|')?.0).join("firewall.txt")).filter(|file| file.is_file())
}

/// Rules that let some of the made-up programs in.
#[cfg(any(test, feature = "trial"))]
pub fn made_up_wall() -> Wall {
    let rules = ["Protocol=17|LPort=5353|Name=mDNS", "Protocol=6|LPort=445|App=System|Name=File sharing", "App=c:\\users\\example\\appdata\\local\\temp\\setup_helper.exe|Name=setup_helper", "Protocol=6|LPort=57621|IF={x}|Name=Music"];
    let mut rules: Vec<_> = rules.iter().enumerate().map(|(at, rule)| format!("r{at}\tv2.33|Active=TRUE|Dir=In|Action=Allow|{rule}|")).collect();
    // A test may keep them in a file, and change that.
    if let Some(text) = firewall_file().and_then(|file| std::fs::read_to_string(file).ok()) {
        rules = text.lines().map(String::from).collect();
    }
    let rules: String = rules.iter().map(|rule| format!("rule\there\t{rule}\n")).collect();
    Wall::from_lines(format!("kind\t0\t100\nkind\t1\t100\nkind\t2\t100\nnetwork\t1\t10.64.0.2\n{rules}end").lines()).expect("rules")
}

/// Made-up connections, told as the service tells them.
#[cfg(any(test, feature = "trial"))]
fn heard(flows: &mut Flows, table: &mut Table, look: &Look, counting: bool) {
    let ends = |link: &Link| Ends { pid: link.pid, udp: false, local: link.local, local_port: link.local_port, remote: link.remote, port: link.port };
    let listed = Listed { links: look.links.iter().map(|link| (ends(link), State::Open)).collect(), ..Listed::default() };
    let amount = |link: &Link| Amount { down: u64::from(link.local_port) * 977 % 90_000_000, up: u64::from(link.port) * 31 };
    let news = look.links.iter().filter(|link| counting && link.local_port % 2 == 0).map(|link| (ends(link), Heard { amount: amount(link), ..Heard::default() }));
    flows.write(look.time as u64, &news.collect(), Some(&listed));
    flows.name(&look.paths, &HashMap::new());
    let mut links = Links { now: look.time as u64, counting, lost: flows.lost(), upto: table.since, ..Links::default() };
    let mut paths: HashMap<String, u16> = HashMap::new();
    for row in flows.rows().filter(|row| (row.changed, row.id) > table.since) {
        links.upto = links.upto.max((row.changed, row.id));
        let path = row.path.as_ref().map(|path| {
            let next = paths.len() as u16;
            *paths.entry(path.to_string_lossy().into()).or_insert_with_key(|path| {
                links.paths.push(path.clone());
                next
            })
        });
        links.rows.push(Row { id: row.id, ends: row.ends, inward: row.inward, began: row.began, seen_begin: row.seen_begin, state: row.state, amount: row.amount, path });
    }
    table.take(links, look);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::{Filter, State};

    fn app<'a>(world: &'a World, name: &str) -> &'a App {
        world.apps.iter().find(|app| app.name == name).unwrap_or_else(|| panic!("{name}"))
    }

    #[test]
    fn around_the_vpn_is_only_said_when_connections_show_it() {
        let file = "C:\\Games\\Ü game.exe";
        let link = |local: [u8; 4]| Link { pid: 5, local: local.into(), local_port: 9, remote: [142, 250, 1, 1].into(), port: 443 };
        let (within, around) = (link([10, 64, 0, 2]), link([192, 168, 1, 5]));
        let split = |on, app: &str| Some(alefwall_tray::mullvad::Split { on, apps: vec![app.into()] });
        let look = |split, links: Vec<Link>, ways: Option<[usize; 2]>| Look {
            paths: HashMap::from([(5, PathBuf::from(file))]),
            udp: vec![5],
            links,
            ways: ways.map(|ways| (5, ways)).into_iter().collect(),
            status: Status { vpn: Vpn::On, split },
            vpn_known: true,
            tunnel: vec![[10, 64, 0, 2].into()],
            home: Home::Some { addresses: vec![[192, 168, 1, 5].into()], ways: Vec::new() },
            minute: 224_000_000,
            ..Look::default()
        };
        let of = |look: &Look| {
            let world = Book::default().write(look, &mut Kept::nowhere(), |_| None);
            let app = world.apps.iter().find(|app| app.path == file).unwrap().clone();
            (app.route, app.listed, app.vpn.unwrap())
        };
        let on = || split(true, "c:\\games\\ü GAME.exe");
        let is = |route, words: &str| (route, true, words.to_string());
        // On the list, but nothing shows where it goes. Then the connections are followed.
        assert_eq!(of(&look(on(), vec![], None)), is(Route::Set, "Set to skip it"));
        assert!(look(on(), vec![], None).wants_ways() && look(on(), vec![within], None).wants_ways());
        assert!(!look(on(), vec![around], None).wants_ways() && !look(split(false, file), vec![], None).wants_ways() && !look(split(true, "C:\\b.exe"), vec![], None).wants_ways());
        // It was started before, so all of it still goes through.
        assert_eq!(of(&look(on(), vec![within], None)), is(Route::Late, "Restart the app to skip it"));
        assert_eq!(of(&look(on(), vec![around], None)), is(Route::Around, "Not used"));
        // Another VPN is on, which knows nothing of that list.
        let other = Look { vpn_known: false, ..look(on(), vec![within], None) };
        assert_eq!(of(&other), is(Route::Through, "Used"));
        // Only UDP, as in many games.
        assert_eq!(of(&look(on(), vec![], Some([0, 2]))), is(Route::Around, "Not used"));
        assert_eq!(of(&look(on(), vec![], Some([2, 0]))), is(Route::Late, "Restart the app to skip it"));
        assert_eq!(of(&look(on(), vec![within], Some([1, 2]))), is(Route::Around, "Not used by all"));
        // Not on the list, or it is switched off.
        for other in [None, split(false, file), split(true, "C:\\b.exe")] {
            assert_eq!(of(&look(other, vec![within], None)), (Route::Through, false, "Used".into()));
        }
    }

    /// A bot on the VPN's list opens a browser that isn't.
    #[test]
    fn it_says_which_program_made_another_one_skip_the_vpn() {
        const BOT: &str = "C:\\Bot\\Bot.exe";
        let link = |pid, local: [u8; 4], remote: [u8; 4]| Link { pid, local: local.into(), local_port: pid as u16, remote: remote.into(), port: 443 };
        let (home, inside, far, recorder) = ([192, 168, 1, 5], [10, 64, 0, 2], [142, 250, 1, 1], [192, 168, 1, 20]);
        let look = |time: f64, links: Vec<Link>| Look {
            paths: [(5, "C:\\Web\\web.exe"), (6, "C:\\Web\\web.exe"), (7, "C:\\Bot\\tools\\help.exe"), (8, BOT), (9, "C:\\Windows\\System32\\curl.exe")].map(|(pid, path)| (pid, path.into())).into(),
            links, time,
            status: Status { vpn: Vpn::On, split: Some(alefwall_tray::mullvad::Split { on: true, apps: vec!["c:\\bot\\BOT.exe".into()] }) },
            vpn_known: true, tunnel: vec![inside.into()], home: Home::Some { addresses: vec![home.into()], ways: Vec::new() },
            minute: 224_000_000 + time as u64 / 60, ..Look::default()
        };
        let all = || vec![link(5, home, far), link(7, home, far), link(8, home, far), link(9, home, far)];
        // Only what was seen outside, and nothing on the list itself.
        assert_eq!(look(0.0, all()).outside(), [5, 7, 9].into());
        assert_eq!(look(0.0, vec![link(5, inside, far), link(6, home, recorder), link(7, [192, 168, 7, 7], far)]).outside(), HashSet::new(), "through it, at home, and from an unknown card");
        let not = [Look { vpn_known: false, ..look(0.0, all()) }, Look { status: Status { vpn: Vpn::Off, ..look(0.0, all()).status }, ..look(0.0, all()) }, Look { status: Status { split: None, vpn: Vpn::On }, ..look(0.0, all()) }, Look { home: Home::All, ..look(0.0, all()) }];
        assert!(not.iter().all(|look| look.outside().is_empty()), "another VPN, none, or no list");

        let (mut book, mut kept) = (Book::default(), Kept::nowhere());
        let mut write = |book: &mut Book, time, links: Vec<Link>, by: &[(u32, bool)]| {
            let opened_by = by.iter().map(|&(pid, sure)| (pid, sure.then(|| BOT.into()))).collect();
            book.write(&Look { opened_by, ..look(time, links) }, &mut kept, |_| None)
        };
        let said = |world: &World| world.apps.iter().filter_map(|app| Some((app.file.clone(), app.opened_by.clone()?))).collect::<Vec<_>>();
        let sure = [(5, true), (7, true), (9, true)];
        let world = write(&mut book, 0.0, all(), &sure);
        assert_eq!(said(&world).len(), 3, "{:?}", said(&world));
        assert!(said(&world).contains(&("web.exe".into(), "Bot".into())));
        // One note: not for the bot's own helper, nor for a part of Windows.
        let notes = |world: &World| world.notes.iter().map(|note| (world.apps[note.app].file.clone(), note.minute, note.what.clone())).collect::<Vec<_>>();
        let one = vec![("web.exe".to_string(), 224_000_000, What::Skips { by: BOT.into(), name: "Bot".into() })];
        assert_eq!(notes(&world), one);
        assert_eq!(world.notes[0].words, "It was opened by Bot, which is set to skip the VPN. Close it and open it yourself to use the VPN.");
        // Quiet for a while: the note stays as it is.
        assert_eq!(notes(&write(&mut book, 50.0, vec![link(6, home, recorder)], &[])), one);
        assert_eq!(notes(&write(&mut book, 90.0, all(), &sure)), one, "and doesn't start again");
        // Not certain for all of it.
        let mut two = all();
        two.push(link(6, home, far));
        assert!(!said(&write(&mut Book::default(), 91.0, two, &[(5, true), (6, false)])).iter().any(|(file, _)| file == "web.exe"));
        // The VPN is off for a moment, and on again.
        let off = Look { status: Status { vpn: Vpn::Off, ..look(0.0, all()).status }, ..look(95.0, all()) };
        assert!(notes(&book.write(&off, &mut Kept::nowhere(), |_| None)).is_empty());
        assert_eq!(notes(&write(&mut book, 99.0, all(), &sure)), one);
        // Closed, and opened by the person.
        assert!(notes(&write(&mut book, 100.0, vec![link(5, inside, far)], &[])).is_empty());
        write(&mut book, 101.0, all(), &sure);
        assert!(notes(&write(&mut book, 101.0 + LINGER, Vec::new(), &[])).is_empty(), "closed for good");
        // The person says that it is fine.
        assert_eq!(notes(&write(&mut book, 200.0, all(), &sure)).len(), 1);
        locked(&book.fine).set_opener(&key(Some(&"C:\\Web\\web.exe".into()), 5), BOT);
        let world = write(&mut book, 201.0, all(), &sure);
        assert!(notes(&world).is_empty() && said(&world).len() == 3, "the details still say it");
    }

    #[test]
    fn an_app_at_home_says_so() {
        let of = |remotes: &[([u8; 4], [u8; 4])]| {
            let links = remotes.iter().map(|&(local, remote)| Link { pid: 5, local: local.into(), local_port: 9, remote: remote.into(), port: 80 }).collect();
            let look = Look { paths: [(5, "C:\\Cam\\cam.exe".into())].into(), links, status: Status { vpn: Vpn::On, split: None }, tunnel: vec![[10, 64, 0, 2].into()], private: vec![[100, 64, 0, 2].into()], home: Home::Some { addresses: vec![[192, 168, 1, 5].into()], ways: Vec::new() }, minute: 224_000_000, ..Look::default() };
            let app = Book::default().write(&look, &mut Kept::nowhere(), |_| None).apps[0].clone();
            (app.to, app.route, app.places[0].what.clone(), app.reaches_out)
        };
        let is = |to: &str, route, what: &str, out| (to.to_string(), route, what.to_string(), out);
        let (home, inside, mesh) = ([192, 168, 1, 5], [10, 64, 0, 2], [100, 64, 0, 2]);
        assert_eq!(of(&[(home, [192, 168, 1, 20])]), is("Your network", Route::Near, "Your network", false));
        assert_eq!(of(&[(home, [192, 168, 20, 20])]), is("Your network", Route::Near, "Your network", false), "a second one behind the router");
        assert_eq!(of(&[(inside, [192, 168, 20, 20])]), is("Inside your VPN", Route::Through, "Inside your VPN", true));
        assert_eq!(of(&[(mesh, [100, 64, 0, 9])]), is("Private network", Route::Private, "Private network", false));
        assert_eq!(of(&[([192, 168, 7, 7], [192, 168, 1, 20])]), is("Can't tell", Route::Unknown, "Can't tell", false));
        assert_eq!(of(&[(home, [192, 168, 1, 20]), (inside, [192, 168, 20, 20])]), is("2 places", Route::Through, "Your network", true));
        assert!(of(&[(home, [192, 168, 1, 20]), (home, [203, 0, 113, 9])]).3);
    }

    #[test]
    fn a_path_that_looks_like_another_proves_nothing() {
        let paths = ["C:\\Talk\\app-1.0.1\\Talk.exe", "C:\\Talk\\app-1.0.2.\\Talk.exe", "C:\\Riot Games.\\Talk.exe"];
        let look = Look {
            links: (1..=3).map(|pid| Link { pid, local: [192, 168, 1, 5].into(), local_port: pid as u16, remote: [8, 8, 8, 8].into(), port: 443 }).collect(),
            paths: (1..).zip(paths.map(PathBuf::from)).collect(),
            minute: 155_592 * 1440,
            ..Look::default()
        };
        let (mut book, mut kept) = (Book::default(), Kept::nowhere());
        // Even if somebody read the wrong file for it, as the real reader never does.
        let about = |path: &Path| Some(if is_odd(&text(path)) { About { doubt: None, paper: None, name: None, signature: Signature::Unknown, tool: false, says: None, print: None } } else { About { doubt: None, paper: None, name: Some("Talk".into()), signature: Signature::Valid("Maker".into()), tool: false, says: None, print: None } });
        book.write(&look, &mut kept, about);
        let world = book.write(&look, &mut kept, about);
        assert_eq!(world.order.len(), 3, "never one app with others");
        let odd: Vec<_> = world.apps.iter().filter(|app| app.odd).collect();
        assert_eq!(odd.len(), 2);
        for app in odd {
            assert!(!app.verified(false) && app.icon.is_empty() && app.group == Group::Unsure && app.signature_text() == "Not checked", "{}", app.key);
            assert!(app.explained.why.contains("look like another one"), "{}", app.explained.why);
        }
        assert_eq!(world.notes.iter().filter(|note| note.what == crate::book::What::Odd).count(), 2);
        assert_eq!(lines::who("k".into(), Some(Path::new(paths[1])), None, Vec::new(), &about).doubt, alefwall_core::exact::ODD);
    }

    #[test]
    fn a_new_install_begins_quietly() {
        let world = first_look();
        let live = world.live.as_ref().unwrap();
        assert!(world.apps.is_empty() && !live.vpn_went_off && !live.twice);
        assert_eq!((live.missed, live.vpn), ([false; 5], Vpn::Missing));
        // Everything is new on the first day, so that is no news.
        let look = |time: f64| Look {
            links: vec![Link { pid: 4_000, local: [192, 0, 2, 1].into(), local_port: 5, remote: [35, 186, 224, 25].into(), port: 443 }],
            paths: [(4_000, "C:\\a\\a.exe".into())].into(),
            minute: 224_000_000 + time as u64 / 60,
            status: Status { vpn: Vpn::Missing, ..Status::default() },
            time,
            ..Look::default()
        };
        let (mut book, mut kept) = (Book::default(), Kept::nowhere());
        book.write(&look(1.0), &mut kept, |_| None);
        let world = book.write(&look(120.0), &mut kept, |_| None);
        assert_eq!(world.apps[0].vpn.as_deref(), Some("No VPN found"));
        for range in 1..=2 {
            assert_eq!(world.news(&State::default(), range), Vec::<String>::new());
        }
    }

    #[test]
    fn sending_without_an_answer_is_not_online() {
        let look = |time: f64, down| Look {
            paths: [(7, "C:\\a\\talk.exe".into())].into(),
            counted: Counted { on: true, seconds: 1, amounts: [(7, Amount { down, up: 70 })].into(), ..Counted::default() },
            time,
            minute: 224_000_000,
            ..Look::default()
        };
        let (mut book, mut kept) = (Book::default(), Kept::nowhere());
        let world = book.write(&look(1.0, 0), &mut kept, |_| None);
        let online = |world: &World| (world.apps[0].hour.last().copied(), world.live.as_ref().unwrap().online);
        assert_eq!((online(&world), kept.diary.today(&world.apps[0].key, 224_000_000).sent), ((Some(0.0), 0), 70));
        assert!(!world.apps[0].unanswered, "the answer may still come");
        assert!(book.write(&look(12.0, 0), &mut kept, |_| None).apps[0].unanswered);
        let world = book.write(&look(13.0, 9), &mut kept, |_| None);
        assert_eq!((online(&world), world.apps[0].unanswered), ((Some(0.2), 1), false));
        assert!(!book.write(&look(14.0, 0), &mut kept, |_| None).apps[0].unanswered, "it counts from the last answer");
        // After that it doesn't try any more.
        assert!(book.write(&look(30.0, 0), &mut kept, |_| None).apps[0].unanswered);
        let still = Look { counted: Counted { on: true, seconds: 1, ..Counted::default() }, ..look(69.0, 0) };
        assert!(book.write(&still, &mut kept, |_| None).apps[0].unanswered);
        assert!(!book.write(&Look { time: 71.0, ..still }, &mut kept, |_| None).apps[0].unanswered);
    }

    #[test]
    fn a_helper_shares_the_row_of_its_app() {
        let folder = "C:\\Program Files\\WindowsApps\\Maker.App_1.2_x64__a\\app\\";
        let about = |path: &Path| Some(About { doubt: None, paper: None, name: Some(if path.ends_with("app.exe") { "app" } else { "App" }.into()), signature: Signature::Valid("Maker".into()), tool: false, says: None, print: None });
        let look = |time: f64| Look {
            paths: [(4_000, format!("{folder}Main.exe").into()), (4_004, format!("{folder}resources\\app.exe").into()), (4_008, "D:\\other\\app.exe".into())].into(),
            counted: Counted { on: true, seconds: 1, amounts: [4_000, 4_004, 4_008].map(|pid| (pid, Amount { down: 1_000_000, up: 1_000 })).into(), ..Counted::default() },
            time,
            minute: 224_000_000,
            ..Look::default()
        };
        let (mut book, mut kept) = (Book::default(), Kept::nowhere());
        book.write(&look(1.0), &mut kept, about);
        for time in [2.0, 3.0, 4.0, 5.0, 6.0] {
            book.write(&look(time), &mut kept, about);
        }
        let world = book.write(&look(7.0), &mut kept, about);
        let shown: Vec<_> = world.order.iter().map(|&at| (world.apps[at].name.as_str(), world.apps[at].amount.as_str())).collect();
        assert_eq!(shown, [("app (app.exe)", "1.0 MB/s"), ("App (Main.exe)", "2.0 MB/s")]);
        let main = world.app(&key(Some(&format!("{folder}resources\\app.exe").into()), 1)).unwrap();
        assert_eq!(world.apps[main].file, "Main.exe and app.exe");
        // The history of both is one, and nothing is lost or there twice.
        assert_eq!(kept.diary.apps().count(), 2);
        assert_eq!(kept.diary.today(&world.apps[main].key, 224_000_000).received, 14_000_000);
        // Another file takes the helper's place. It gets a row of its own as soon as it was checked.
        let rows = |world: &World| world.order.len();
        for (signature, count) in [(Some(Signature::Unknown), 3), (Some(Signature::Valid("Maker".into())), 2), (None, 2), (Some(Signature::None), 3), (Some(Signature::Valid("Maker".into())), 2), (Some(Signature::Valid("Somebody else".into())), 3)] {
            let other = |path: &Path| {
                let known = about(path)?;
                // None is one that wasn't read yet.
                if path.ends_with("resources\\app.exe") { Some(About { signature: signature.clone()?, ..known }) } else { Some(known) }
            };
            book.write(&look(8.0), &mut kept, other);
            assert_eq!(rows(&book.write(&look(9.0), &mut kept, other)), count, "{signature:?}");
        }
    }

    /// Two versions of one program in folders of their own, one after the other.
    fn versions(second: Signature, running: &[u32]) -> (Vec<u64>, Vec<(String, String)>) {
        let path = |version: &str| PathBuf::from(format!("C:\\Users\\X\\AppData\\Local\\Talk\\app-{version}\\Talk.exe"));
        let look = |time: f64, pids: &[u32]| Look {
            paths: pids.iter().map(|&pid| (pid, path(if pid == 4_000 { "1.0.1" } else { "1.0.2" }))).collect(),
            counted: Counted { on: true, seconds: 1, amounts: pids.iter().map(|&pid| (pid, Amount { down: 1_000, up: 0 })).collect(), ..Counted::default() },
            time,
            minute: 224_000_000 + time as u64,
            ..Look::default()
        };
        let about = |file: &Path| {
            let signature = if file == path("1.0.1") { Signature::Valid("Maker".into()) } else { second.clone() };
            Some(About { doubt: None, paper: None, name: Some("Talk".into()), signature, tool: false, says: None, print: None })
        };
        let (mut book, mut kept) = (Book::default(), Kept::nowhere());
        (1..4).for_each(|time| _ = book.write(&look(f64::from(time), &[4_000]), &mut kept, about));
        // After the update the old file is gone, and nobody can ask for its signature.
        let gone = |file: &Path| if file == path("1.0.1") && !running.contains(&4_000) { Some(About { doubt: None, paper: None, name: None, signature: Signature::Unknown, tool: false, says: None, print: None }) } else { about(file) };
        (4..9).for_each(|time| _ = book.write(&look(f64::from(time), running), &mut kept, gone));
        let world = book.write(&look(9.0, running), &mut kept, gone);
        let rows = world.order.iter().map(|&at| kept.diary.today(&world.apps[at].key, 224_000_009).received).collect();
        (rows, world.renamed)
    }

    #[test]
    fn a_very_long_path_stays_whole() {
        let path = PathBuf::from(format!("C:\\{}\\talk.exe", ["\u{6f22}".repeat(60), "\u{6f22}".repeat(60), "\u{6f22}".repeat(60)].join("\\")));
        let look = |time: f64, running: bool| Look {
            paths: if running { HashMap::from([(7, path.clone())]) } else { HashMap::new() },
            counted: Counted { on: true, seconds: 1, amounts: if running { HashMap::from([(7, Amount { down: 9, up: 9 })]) } else { HashMap::new() }, ..Counted::default() },
            time,
            minute: 224_000_000 + time as u64,
            ..Look::default()
        };
        let (mut book, mut kept) = (Book::default(), Kept::nowhere());
        for time in 1..5 {
            let world = book.write(&look(f64::from(time), true), &mut kept, |_| None);
            assert_eq!(world.apps[world.order[0]].path, path.to_string_lossy());
        }
        // After a restart only the history knows it, and that has no whole path.
        let world = Book::default().write(&look(6.0, false), &mut kept, |_| None);
        assert_eq!((world.apps.len(), world.apps[0].path.as_str()), (1, ""));
    }

    #[test]
    fn an_update_goes_on_in_the_same_row_only_from_the_same_publisher() {
        let maker = || Signature::Valid("Maker".into());
        let (rows, renamed) = versions(maker(), &[5_000]);
        assert_eq!(rows, [9_000]);
        // What was chosen for the old version, or for both up to 0.9.3, is for the new one now.
        let new = "c:\\users\\x\\appdata\\local\\talk\\app-1.0.2\\talk.exe";
        for old in ["c:\\users\\x\\appdata\\local\\talk\\app-1.0.1\\talk.exe", "c:\\\\\\users\\x\\appdata\\local\\talk\\*\\talk.exe"] {
            let mut state = crate::book::State { hidden: [old.to_string()].into(), moved: [(old.to_string(), Group::Chat)].into(), ..Default::default() };
            assert!(state.carry(&renamed) && !state.carry(&renamed), "{old}");
            assert_eq!((state.hidden, state.moved), ([new.to_string()].into(), [(new.to_string(), Group::Chat)].into()));
        }
        assert_eq!(versions(maker(), &[4_000, 5_000]).0, [15_000], "both at once");
        for other in [Signature::None, Signature::Bad, Signature::Unknown, Signature::Valid("Somebody else".into())] {
            for running in [&[5_000][..], &[4_000, 5_000]] {
                let (mut rows, renamed) = versions(other.clone(), running);
                rows.sort();
                assert_eq!(rows, if running.len() == 1 { [3_000, 6_000] } else { [6_000, 9_000] }, "{other:?}");
                let mut state = crate::book::State { hidden: ["c:\\users\\x\\appdata\\local\\talk\\app-1.0.1\\talk.exe".to_string()].into(), ..Default::default() };
                assert!(!state.carry(&renamed), "hiding one never hides the other");
            }
        }
    }

    /// Compares with netstat, on the PC it runs on. Prints counts only.
    /// cargo test -p alefwall -- --ignored --nocapture nothing_that_windows_lists
    #[test]
    fn says_vpn_is_off_only_when_it_went_off() {
        let mut lost = Lost::default();
        assert!(!lost.look(Vpn::Off, false, 0.0) && !lost.look(Vpn::Off, false, 60.0), "it was never on");
        lost.look(Vpn::Part, false, 61.0);
        assert!(!lost.look(Vpn::Off, false, 70.0) && !lost.look(Vpn::Off, false, 80.0), "it never carried everything");
        lost.look(Vpn::On, true, 90.0);
        assert!(!lost.look(Vpn::Off, false, 91.0) && !lost.look(Vpn::Off, false, 92.0), "it may be changing servers");
        assert!(lost.look(Vpn::Off, false, 94.0) && lost.known);
        assert!(!lost.look(Vpn::Unknown, false, 95.0) && !lost.look(Vpn::On, false, 96.0));
        assert!(!lost.known);
    }

    #[test]
    #[ignore = "depends on this PC"]
    fn nothing_that_windows_lists_is_missing() {
        type Row = (bool, IpAddr, u16, Option<(IpAddr, u16)>, u32);
        let netstat = || -> HashSet<Row> {
            let said = std::process::Command::new("C:\\Windows\\System32\\netstat.exe").arg("-ano").output().unwrap().stdout;
            let end = |text: &str| -> Option<(IpAddr, u16)> {
                let (address, port) = text.rsplit_once(':')?;
                let address = address.trim_matches(['[', ']']).split('%').next()?;
                Some((address.parse::<IpAddr>().ok()?.to_canonical(), port.parse().ok()?))
            };
            let said = String::from_utf8_lossy(&said).into_owned();
            said.lines().filter_map(|line| {
                let words: Vec<_> = line.split_whitespace().collect();
                let (udp, pid) = (*words.first()? == "UDP", words.last()?.parse().ok()?);
                let (local, port) = end(words.get(1)?)?;
                let to = end(words[2]).filter(|to| to.1 != 0);
                (pid != 0).then_some((udp, local, port, to, pid))
            }).collect()
        };
        lines::listing(true);
        doors::reading(true);
        let folder = std::env::temp_dir().join(format!("alefwall-netstat-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut look = source(Here::open(&folder, None), Counting::default());
        // The rules take a moment the first time.
        for _ in 0..100 {
            if look().ports.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let (mut links, mut open, mut missing) = (0, 0, 0);
        let (mut ruled, mut world_parts) = (false, Vec::new());
        for _ in 0..5 {
            let before = netstat();
            let world = look();
            let after = netstat();
            let rows: HashSet<_> = world.lines.as_ref().unwrap().all.iter().map(|line| (line.ends.local, line.ends.local_port, line.ends.remote, line.ends.port, line.ends.pid)).collect();
            let ports = world.ports.as_ref().unwrap();
            (ruled, world_parts) = (ports.ruled, ports.openers.iter().map(|opener| opener.part).collect());
            let doors: HashSet<_> = ports.openers.iter().flat_map(|app| &app.ports).flat_map(|port| port.pids.iter().map(|pid| (port.number, *pid))).collect();
            for (udp, local, port, to, pid) in before.intersection(&after) {
                match to {
                    // Pairs inside this PC are no traffic.
                    Some((remote, _)) if remote.is_loopback() || remote == local => {}
                    Some((remote, end)) if !udp => {
                        links += 1;
                        missing += usize::from(!rows.contains(&(*local, *port, *remote, *end, *pid)));
                    }
                    _ => {
                        open += 1;
                        missing += usize::from(!doors.contains(&(*port, *pid)));
                    }
                }
            }
        }
        lines::listing(false);
        doors::reading(false);
        std::fs::remove_dir_all(folder).unwrap();
        let parts = doors::PARTS.map(|part| world_parts.iter().filter(|one| **one == part).count());
        println!("Rules read: {ruled}. Apps let in, unclear, kept in, only here: {parts:?}");
        println!("5 looks: {links} connections and {open} open ports in Windows' own list, {missing} of them missing here");
        assert!(links + open > 0 && missing == 0);
    }

    #[test]
    fn says_only_what_is_known() {
        let world = pretend(Vpn::On, false);
        let chrome = app(&world, "Google Chrome");
        assert_eq!((&*chrome.doing, &*chrome.amount, &*chrome.to, &*chrome.land), ("Probably web pages", "9", "Google", ""));
        assert_eq!(chrome.vpn.as_deref(), Some("Used"));
        assert_eq!(app(&world, "Steam").doing, "Probably game service");
        let place = &app(&world, "Discord").places[0];
        assert_eq!((&*place.what, &*place.place), ("Cloudflare", "Secure web"));
        assert!(place.address.contains("Cloudflare, registered in "));
        let game = app(&world, "League of Legends");
        assert!(game.skips_vpn && game.icon.is_empty() && game.signature == Signature::Unknown);
        assert_eq!((&*game.maker, &*game.doing, &*game.signature_text()), ("Not checked", "Not checked", "Not checked"));
        assert!(!game.verified(false));
        let helper = app(&world, "setup_helper");
        assert_eq!((&*helper.maker, &*helper.signature_text(), &*helper.places[0].what, &*helper.to), ("Publisher not known", "Not signed", "Owner not known", "1 place"));
        assert_eq!(app(&world, "Spooler SubSystem App").to, "Your network");
        assert_eq!(app(&world, "Mullvad VPN").doing, "Your VPN, connected");
        assert_eq!(app(&world, "Unknown program").doing, "May be online");
        assert_eq!(helper.explained.what, "Purpose unknown.");
        assert_eq!(app(&world, "Spooler SubSystem App").doing, "Probably your printer");
        assert_eq!(world.skipping_vpn(&State::default()), 1);
        // A tool that attackers misuse stays in the list, although Microsoft signed it.
        let shell = world.apps.iter().position(|app| app.name == "Windows PowerShell").unwrap();
        assert_eq!((world.apps[shell].tool, world.apps[shell].reaches_out), (Some(misused::Tool::Real), true));
        assert_eq!(world.apps[shell].doing, "Purpose unknown");
        assert!(world.wanted(shell, "", Filter::All, true, &State::default()));
        // Nothing in the window may look like a measured amount for one app.
        for app in &world.apps {
            assert!([&app.amount, &app.used].iter().all(|a| !a.contains("B/s") && !a.contains("MB") && !a.contains("GB")));
        }
    }

    /// The folder is not made, because the name alone must decide.
    #[test]
    fn a_folder_named_like_a_game_proves_nothing() {
        let path = PathBuf::from("C:\\Users\\x\\AppData\\Local\\Temp\\Riot Games\\update.exe");
        let link = Link { pid: 1, local: [192, 168, 1, 5].into(), local_port: 5, remote: [203, 0, 113, 9].into(), port: 443 };
        let look = Look { links: vec![link], paths: HashMap::from([(1, path)]), minute: 224_000_000, ..Look::default() };
        let mut kept = Kept::nowhere();
        let files = Files::new();
        let world = Book::default().write(&look, &mut kept, |path| files.about(path));
        let app = app(&world, "update");
        assert_eq!((&*app.maker, &*app.signature_text(), app.verified(false)), ("Not checked", "Not checked", false));
        assert!(app.explained.why.contains("can't check who made this"));
        assert!(world.wanted(0, "", Filter::All, true, &State::default()), "Hide verified keeps it in the list");
    }

    #[test]
    fn online_first_then_by_name() {
        let world = pretend(Vpn::On, false);
        let names: Vec<_> = world.order.iter().map(|&i| world.apps[i].name.as_str()).collect();
        assert_eq!(names.len(), 13);
        // The last three have no connection now.
        let online = 10;
        assert!(world.order[..online].iter().all(|&i| world.apps[i].online));
        assert!(names[..online].is_sorted_by_key(|name| name.to_lowercase()) && names[online..].is_sorted_by_key(|name| name.to_lowercase()), "{names:?}");
        let left = world.order.iter().filter(|&&app| world.wanted(app, "", Filter::All, true, &State::default())).count();
        assert_eq!(left, 6, "unsigned, unread and unknown ones stay, and tools that attackers misuse");
    }

    #[test]
    fn says_what_is_new_once_and_plainly() {
        let world = pretend(Vpn::On, true);
        let mut state = State::default();
        assert!(world.news(&state, 0).is_empty());
        assert_eq!(world.news(&state, 1), ["First time online: setup_helper"]);
        let [note] = &world.notes[..] else { panic!("{:?}", world.notes) };
        assert_eq!((&*world.apps[note.app].name, note.words.replace('\u{a0}', " ")), ("Microsoft OneDrive", "4.3 GB sent today. A normal day is about 24 MB. It could be a new backup.".into()));
        assert!(matches!(&note.what, crate::book::What::Uploads(days) if days.len() == 7 && days[6] == 1.0));
        state.hidden.extend(world.apps.iter().map(|app| app.key.clone()));
        assert!(world.news(&state, 2).is_empty(), "hidden apps stay out of it");
    }

    #[test]
    fn counted_amounts_are_shown_and_the_vpn_is_not_counted_twice() {
        let world = pretend(Vpn::On, true);
        let live = world.live.as_ref().unwrap();
        assert!(live.counting && live.data);
        assert_eq!((world.measure(), world.measure_today()), ("Speed", "Data"));
        let chrome = app(&world, "Google Chrome");
        assert_eq!(&*chrome.amount, "12 MB/s");
        println!("{:?}", (&chrome.both, &app(&world, "Microsoft OneDrive").both));
        for carrier in ["Mullvad VPN", "Windows itself"] {
            assert_eq!((&*app(&world, carrier).amount, app(&world, carrier).rate), ("–", None), "{carrier}");
        }
        assert_eq!(app(&world, "Mullvad VPN").used, "–");
        // Without the VPN, what Windows itself moves is its own.
        assert!(app(&pretend(Vpn::Off, true), "Windows itself").rate.is_some());
    }

    #[test]
    fn missed_traffic_is_never_shown_as_complete() {
        let mut kept = Kept::nowhere();
        let mut book = Book::default();
        let counted = |missed| Counted { on: true, missed, private: false, seconds: 1, amounts: HashMap::from([(1, Amount { down: 5_000, up: 0 })]), ways: None };
        let mut look = Look { minute: 224_000_640, counted: counted(false), ..Look::default() };
        let mut missed = |look: &Look| book.write(look, &mut kept, |_| None).live.unwrap().missed;
        assert_eq!(missed(&look), [false; 5]);
        look.counted = counted(true);
        assert_eq!(missed(&look), [true; 5]);
        // The speed is right again soon, but the day stays marked.
        (look.time, look.counted) = (2.0 * LINGER, counted(false));
        assert_eq!(missed(&look), [false, true, true, true, true]);
        look.minute += 3 * 1440;
        assert_eq!(missed(&look), [false, false, true, true, true]);
    }

    #[test]
    fn a_new_company_is_told_once() {
        let mut kept = Kept::nowhere();
        let mut book = Book::default();
        let link = |remote: &str| Link { pid: 1, local: [10, 0, 0, 1].into(), local_port: 1, remote: remote.parse().unwrap(), port: 443 };
        let mut look = Look { paths: HashMap::from([(1, "C:\\tool.exe".into())]), minute: 224_000_640, ..Look::default() };
        for day in 0..5 {
            look.links = vec![link("8.8.8.8")];
            look.minute += 1440;
            assert!(book.write(&look, &mut kept, |_| None).reached[0].is_empty(), "day {day}");
        }
        look.links.push(link("1.1.1.1"));
        let world = book.write(&look, &mut kept, |_| None);
        assert_eq!(world.news(&State::default(), 1), ["Reached a new company: tool (Cloudflare)"]);
        look.minute += 1440;
        let world = book.write(&look, &mut kept, |_| None);
        assert!(world.reached[0].is_empty() && world.reached[1].len() == 1);
    }

    #[test]
    fn a_note_on_uploads_is_calm() {
        let mut diary = Diary::default();
        for day in 0..9 {
            diary.mark("a", "", "A", 224_000_640 + day * 1440);
            diary.count("a", 224_000_640 + day * 1440, if day == 8 { 2_100_000_000 } else { 60_000_000 }, 0);
        }
        for group in Group::ALL {
            let words = unusual(&diary, "a", 224_000_640 + 8 * 1440, 224_000_640 + 8 * 1440, group).expect("a note").words.replace('\u{a0}', " ");
            let text = words.to_lowercase();
            for word in ["steal", "stol", "theft", "leak", "malware", "virus", "attack", "suspicious", "danger", "warning", "risk", "safe", "hack", "alert", "!"] {
                assert!(!text.contains(word), "{words}");
            }
            assert!(words.starts_with("2.1 GB sent today. A normal day is about 60 MB. ") && words.len() < 110, "{words}");
            assert!(words.contains(" can do that.") || words.contains(" could be "), "never a finding: {words}");
        }
    }

    #[test]
    fn nothing_is_unusual_while_amounts_are_not_counted() {
        let mut diary = Diary::default();
        (0..20 * 1440).step_by(30).for_each(|minute| _ = diary.mark("a", "", "A", 224_000_000 + minute));
        assert_eq!(unusual(&diary, "a", 224_000_000 + 20 * 1440, 224_000_000 + 20 * 1440, Group::Work), None);
    }

    #[test]
    fn without_the_vpn_it_does_not_claim_anything() {
        for (vpn, words) in [(Vpn::Off, "VPN is off"), (Vpn::Missing, "No VPN found"), (Vpn::Unknown, "Can't tell"), (Vpn::Blocking, "Not connected")] {
            let world = pretend(vpn, false);
            assert!(world.apps.iter().all(|app| app.vpn.as_deref() == Some(words) && !app.skips_vpn));
        }
    }

    #[test]
    fn a_row_keeps_its_place_and_lingers() {
        let mut book = Book::default();
        let mut kept = Kept::nowhere();
        let link = |pid, port| Link { pid, local: [10, 0, 0, 1].into(), local_port: port, remote: [203, 0, 113, 1].into(), port: 443 };
        let mut look = Look {
            links: vec![link(1, 1), link(2, 2)],
            paths: HashMap::from([(1, "C:\\b.exe".into()), (2, "C:\\a.exe".into())]),
            minute: 224_000_000,
            ..Look::default()
        };
        let shown = |world: &World| world.order.iter().copied().filter(|&app| world.apps[app].shown).collect::<Vec<_>>();
        let world = book.write(&look, &mut kept, |_| None);
        assert_eq!(shown(&world), [1, 0]);
        assert_eq!(world.apps[0].maker, "Checking who made it");
        look.links.pop();
        (look.time, look.minute) = (30.0, look.minute + 1);
        let world = book.write(&look, &mut kept, |_| None);
        assert_eq!((shown(&world), &*world.apps[1].doing), (vec![1, 0], "Just went quiet"));
        look.time = 90.0;
        let world = book.write(&look, &mut kept, |_| None);
        assert_eq!(shown(&world), [0]);
        assert_eq!(world.order, [0, 1], "the one online comes first");
        assert_eq!((&*world.apps[0].used, &*world.apps[1].used), ("2 min", "1 min"));
        // After deleting, the past is gone and the present goes on.
        kept.diary.clear();
        let world = book.write(&look, &mut kept, |_| None);
        assert!(!world.apps[1].shown && !world.apps[1].ever);
        assert_eq!(&*world.apps[0].used, "1 min");
    }

    #[test]
    fn whole_pc_speed_in_plain_words() {
        let cards = |down, up| Cards { down, up, ..Cards::default() };
        assert_eq!(speed(&cards(0, 0), &cards(6_400_000, 240_000), 2.0), "3.2 MB/s down, 120 KB/s up");
        assert_eq!(speed(&cards(9, 9), &cards(0, 0), 1.0), "0 KB/s down, 0 KB/s up", "a card that started again");
    }

    /// The real thing, on whichever PC runs the tests. Only counts are looked at.
    #[test]
    fn looks_at_this_pc_quickly() {
        let folder = std::env::temp_dir().join(format!("alefwall-live-{}", std::process::id()));
        let mut look = source(Here::open(&folder, None), Counting::default());
        look();
        // Work and waiting have limits of their own: a busy PC makes only the second one longer.
        let (start, begun) = (Instant::now(), storm::worked());
        let world = look();
        let work = storm::worked() - begun;
        assert!(work < Duration::from_millis(150), "{work:?}");
        assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
        assert!(world.live.as_ref().is_some_and(|live| live.total.contains("down")));
        let written: Vec<_> = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|file| file.file_name()).collect();
        assert!(written.iter().all(|name| name == "vpn"), "no history is written before the first save");
        let _ = std::fs::remove_dir_all(folder);
    }
}

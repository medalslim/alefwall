//! What this PC's apps are really doing, from what Windows tells any program. It only
//! looks: nothing here can stop, change or send anything.

mod files;
mod mullvad;
mod net;

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    net::IpAddr,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use alefwall_core::{
    diary::{Diary, MOST_BYTES},
    ports,
    verified::Signature,
};
use windows::Win32::{
    Foundation::FILETIME,
    System::{SystemInformation::GetLocalTime, Time::SystemTimeToFileTime},
};

pub use files::{READ_FILES, hands_off, read_for_window};
use files::{About, Files};
use mullvad::{Mullvad, Status};
use net::{Cards, Link, News, Paths};

use crate::book::{App, Live, Place, Vpn, World};

/// Whether anyone can see the window. If not, it looks less often.
static WATCHED: AtomicBool = AtomicBool::new(true);

pub fn watched(seen: bool) {
    WATCHED.store(seen, Ordering::Relaxed);
}

pub fn pause() -> Duration {
    Duration::from_secs(if WATCHED.load(Ordering::Relaxed) { 1 } else { 10 })
}

/// An app that went quiet stays in the list this long, so rows do not jump about.
const LINGER: f64 = 60.0;
/// The light in a tube moves this long after its app opened a connection.
const STIR: f64 = 2.5;
/// Seconds between two saves of the history.
const SAVE: f64 = 300.0;
/// More than this are not told apart. No PC comes close.
const MOST_APPS: usize = 600;

/// The history, shared with the "Delete history" button.
pub struct Kept {
    pub diary: Diary,
    file: PathBuf,
    /// Something is not on disk yet.
    unsaved: bool,
}

pub type History = Arc<Mutex<Kept>>;

/// Also returns whether a damaged file was set aside.
pub fn history(folder: &Path) -> (History, bool) {
    let file = folder.join("history.txt");
    let (diary, damaged) = Diary::load(&file);
    (Arc::new(Mutex::new(Kept { diary, file, unsaved: false })), damaged)
}

impl Kept {
    pub fn save(&mut self) {
        if !self.unsaved {
            return;
        }
        self.diary.trim(local_minute(), MOST_BYTES);
        self.unsaved = self.diary.save(&self.file).is_err();
    }

    pub fn delete(&mut self) -> bool {
        self.unsaved = false;
        self.diary.delete(&self.file).is_ok()
    }
}

/// Minutes since 1601 on the clock on the wall, so that days begin at midnight.
fn local_minute() -> u64 {
    let mut time = FILETIME::default();
    // SAFETY: plain questions.
    let known = unsafe { SystemTimeToFileTime(&GetLocalTime(), &mut time) };
    let ticks = u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    if known.is_ok() { ticks / 600_000_000 } else { 0 }
}

/// One app as the list knows it. It keeps its place for as long as the window is open.
struct Known {
    key: String,
    path: String,
    online_at: Option<f64>,
    opened_at: f64,
}

/// What one look found, before it is put into words.
#[derive(Default)]
struct Look {
    links: Vec<Link>,
    /// Programs with an open UDP port.
    udp: Vec<u32>,
    paths: HashMap<u32, PathBuf>,
    opened: HashMap<u32, usize>,
    status: Status,
    tunnel: Vec<IpAddr>,
    total: String,
    /// Seconds since the window opened, and the minute on the clock.
    time: f64,
    minute: u64,
}

#[derive(Default)]
struct Book {
    known: Vec<Known>,
}

const WINDOWS_ITSELF: &str = "windows itself";
const SERVICES: &str = "windows services";
const LOST: &str = "not known";

/// Which app a program belongs to. Windows runs its services in many copies of one
/// program, which are shown as one.
fn key(path: Option<&PathBuf>, pid: u32) -> String {
    match path {
        _ if pid == 4 => WINDOWS_ITSELF.into(),
        None => LOST.into(),
        Some(path) if is_service_host(path) => SERVICES.into(),
        Some(path) => files::key(path),
    }
}

fn is_service_host(path: &Path) -> bool {
    path.to_string_lossy().to_lowercase().ends_with(":\\windows\\system32\\svchost.exe")
}

impl Book {
    fn place(&mut self, key: String, path: &str) -> Option<usize> {
        if let Some(at) = self.known.iter().position(|known| known.key == key) {
            if !path.is_empty() && self.known[at].path != path {
                self.known[at].path = path.into();
            }
            return Some(at);
        }
        (self.known.len() < MOST_APPS).then(|| {
            self.known.push(Known { key, path: path.into(), online_at: None, opened_at: f64::MIN });
            self.known.len() - 1
        })
    }

    /// Puts a look into words. `about` tells what is known of a program file.
    fn write(&mut self, look: &Look, kept: &mut Kept, about: impl Fn(&Path) -> Option<About>) -> World {
        let place = |book: &mut Self, pid: u32| {
            let path = look.paths.get(&pid);
            let text = path.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            book.place(key(path, pid), &text)
        };
        let mut links: BTreeMap<usize, Vec<&Link>> = BTreeMap::new();
        for link in &look.links {
            if let Some(at) = place(self, link.pid) {
                links.entry(at).or_default().push(link);
                self.known[at].online_at = Some(look.time);
                if look.opened.contains_key(&link.pid) {
                    self.known[at].opened_at = look.time;
                }
            }
        }
        let udp: HashSet<_> = look.udp.iter().filter_map(|&pid| place(self, pid)).collect();
        // Apps from earlier days that have not been seen yet today.
        let earlier: Vec<_> = kept.diary.apps().map(|(key, page)| (key.to_string(), page.path.clone(), page.name.clone())).collect();
        let mut names = HashMap::new();
        for (key, path, name) in earlier {
            if let Some(at) = self.place(key, &path) {
                names.insert(at, name);
            }
        }

        let mut world = World::default();
        for (at, known) in self.known.iter().enumerate() {
            let none = Vec::new();
            let links = links.get(&at).unwrap_or(&none);
            let recent = known.online_at.is_some_and(|then| look.time - then < LINGER);
            let app = describe(known, links, udp.contains(&at), recent, names.get(&at), look, kept, &about);
            world.apps.push(app);
        }
        world.order = (0..world.apps.len()).collect();
        // Those online first, each group by name, so a row moves only when that changes.
        world.order.sort_by_cached_key(|&at| {
            let known = &self.known[at];
            let recent = known.online_at.is_some_and(|then| look.time - then < LINGER);
            (!recent, world.apps[at].name.to_lowercase(), known.key.clone())
        });
        world.live = Some(Live { vpn: look.status.vpn, total: look.total.clone(), online: links.len() });
        world
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

fn is_mullvad(path: &str) -> bool {
    path.to_lowercase().contains(":\\program files\\mullvad vpn\\")
}

#[allow(clippy::too_many_arguments)]
fn describe(
    known: &Known,
    links: &[&Link],
    udp: bool,
    recent: bool,
    earlier: Option<&String>,
    look: &Look,
    kept: &mut Kept,
    about: &impl Fn(&Path) -> Option<About>,
) -> App {
    let path = known.path.as_str();
    let file = file_name(path);
    let untouched = !path.is_empty() && hands_off(Path::new(path));
    let about = (!path.is_empty()).then(|| about(Path::new(path)));
    let checking = matches!(about, Some(None));
    let about = about.flatten();
    let signature = about.as_ref().map_or(Signature::Unknown, |a| a.signature.clone());
    let plain = file.rsplit_once('.').map_or(file, |(name, _)| name);
    let name = match known.key.as_str() {
        WINDOWS_ITSELF => "Windows itself".into(),
        SERVICES => "Windows services".into(),
        LOST => "Unknown program".into(),
        _ => match (about.as_ref(), earlier) {
            (Some(About { name: Some(name), .. }), _) => name.clone(),
            (None, Some(name)) => name.clone(),
            _ => plain.to_string(),
        },
    };
    let maker = match &signature {
        _ if known.key == WINDOWS_ITSELF => "Microsoft".into(),
        Signature::Valid(publisher) => publisher.clone(),
        Signature::Bad => "Signature is not valid".into(),
        _ if checking => "Checking who made it".into(),
        _ if untouched => "Game file, left alone".into(),
        Signature::None => "Publisher not known".into(),
        Signature::Unknown => "Not checked".into(),
    };

    if !links.is_empty() && kept.diary.mark(&known.key, path, &name, look.minute) {
        kept.unsaved = true;
    }
    let far: Vec<_> = links.iter().filter(|l| !net::is_nearby(l.remote)).collect();
    let web = |l: &&&&Link| matches!(l.port, 80 | 443);
    let vpn_itself = is_mullvad(path);
    let doing = match look.status.vpn {
        Vpn::On if vpn_itself => "Your VPN, connected",
        Vpn::Off if vpn_itself => "Your VPN, off",
        _ if vpn_itself => "Your VPN",
        _ if links.is_empty() && recent => "Just went quiet",
        _ if links.is_empty() && udp => "May be online",
        _ if links.is_empty() => "Not online now",
        _ if far.is_empty() => "Only on your own network",
        _ if far.iter().filter(web).count() == far.len() => "Web connections",
        _ => "Purpose unknown",
    };
    let addresses: HashSet<_> = links.iter().map(|l| l.remote).collect();
    let (to, land) = match addresses.len() {
        0 => ("", ""),
        _ if far.is_empty() => ("Your network", ""),
        1 => ("1 place", "Name not known"),
        n => (&*format!("{n} places"), "Names not known"),
    };

    let hour = (look.minute / 60) as u32;
    let midnight = hour - hour % 24;
    let count = |from, to| kept.diary.minutes(&known.key, from, to);
    let (today, week) = (count(midnight, hour + 1), count(midnight - 6 * 24, hour + 1));
    // A whole hour, or a whole day, fills the line.
    let mut by_hour: Vec<_> = (midnight..=hour).map(|h| count(h, h + 1) as f32 / 60.0).collect();
    if by_hour.len() == 1 {
        by_hour.push(by_hour[0]);
    }
    let by_day = |day: u32| count(midnight - day * 24, midnight - day * 24 + 24) as f32 / 1440.0;
    let part = |part: u64| {
        let minutes = (0..5).filter(|m| kept.diary.online_in(&known.key, look.minute - part * 5 - m));
        minutes.count() as f32 / 5.0
    };

    let skips = look.status.vpn == Vpn::On && look.status.skipping.contains(&path.to_lowercase());
    let outside = |l: &&&&Link| !look.tunnel.contains(&l.local);
    let vpn = match look.status.vpn {
        Vpn::Missing => "Not installed",
        Vpn::Unknown => "Not known",
        Vpn::Off => "Mullvad is off",
        Vpn::Connecting | Vpn::Blocking => "Not connected",
        Vpn::On if vpn_itself => "On",
        Vpn::On if skips => "Not used",
        Vpn::On if far.is_empty() => "Nothing to see now",
        Vpn::On if look.tunnel.is_empty() => "Not known",
        Vpn::On if far.iter().filter(outside).count() == 0 => "Used",
        Vpn::On => "Not used by all",
    };

    App {
        icon: match known.key.as_str() {
            WINDOWS_ITSELF | SERVICES => "Windows Update".into(),
            _ if untouched => String::new(),
            _ => path.into(),
        },
        name,
        maker,
        doing: doing.into(),
        to: to.into(),
        land: land.into(),
        amount: [
            if links.is_empty() { "–".into() } else { links.len().to_string() },
            duration(today),
            duration(week),
        ],
        shown_in: [recent || udp, today > 0, week > 0],
        power: if links.is_empty() { 0.0 } else { (links.len() as f32 / 40.0).powf(0.3).clamp(0.2, 0.9) },
        stirs: look.time - known.opened_at < STIR,
        incoming: false,
        levels: [by_hour, (0..7).rev().map(|day| by_day(day).sqrt()).collect()],
        hour: (0..12).rev().map(part).collect(),
        file: file.into(),
        signature,
        skips_vpn: skips,
        vpn: Some(vpn.into()),
        places: places(links),
    }
}

/// Connections by what their port is normally used for, most first.
fn places(links: &[&Link]) -> Vec<Place> {
    let mut kinds: BTreeMap<(bool, u16), Vec<&Link>> = BTreeMap::new();
    for link in links {
        kinds.entry((net::is_nearby(link.remote), link.port)).or_default().push(link);
    }
    let mut kinds: Vec<_> = kinds.into_iter().collect();
    kinds.sort_by_key(|((nearby, port), links)| (usize::MAX - links.len(), *nearby, *port));
    let place = |((nearby, port), mine): ((bool, u16), Vec<&Link>)| {
        let words = ports::describe(port);
        let what = match words.split_once(", ") {
            Some((_, usual)) => usual[..1].to_uppercase() + &usual[1..],
            None => "Purpose unknown".into(),
        };
        let mut addresses: Vec<_> = mine.iter().map(|l| l.remote).collect();
        addresses.sort();
        addresses.dedup();
        let more = if addresses.len() > 3 { format!(" and {} more", addresses.len() - 3) } else { String::new() };
        let some: Vec<_> = addresses.iter().take(3).map(IpAddr::to_string).collect();
        Place {
            what,
            place: match addresses.len() {
                _ if nearby => "Your network".into(),
                1 => "1 place".into(),
                n => format!("{n} places"),
            },
            share: mine.len() as f32 / links.len() as f32,
            port: words,
            address: some.join("\n") + &more,
        }
    };
    kinds.into_iter().take(6).map(place).collect()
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

/// Looks again each time it is asked, on the data thread.
pub fn source(history: History) -> impl FnMut() -> Arc<World> + Send + 'static {
    let start = Instant::now();
    let (paths, files) = (Paths::new(), Files::new());
    let mullvad = Mullvad::new(|| WATCHED.load(Ordering::Relaxed));
    let (mut book, mut news) = (Book::default(), News::default());
    let mut cards: Option<(Cards, f64)> = None;
    let mut saved = 0.0;
    move || {
        let mut look = Look { time: start.elapsed().as_secs_f64(), minute: local_minute(), ..Look::default() };
        look.status = mullvad.newest();
        look.links = net::links().unwrap_or_default();
        look.udp = net::udp().unwrap_or_default();
        look.opened = news.since(&look.links);
        let pids: HashSet<_> = look.links.iter().map(|l| l.pid).chain(look.udp.iter().copied()).collect();
        // Asked anew each time, because Windows uses process numbers again.
        look.paths = pids.into_iter().filter_map(|pid| Some((pid, paths.of(pid)?))).collect();
        if let Some(now) = net::cards(&look.status.tunnel) {
            if let Some((before, then)) = &cards {
                look.total = speed(before, &now, look.time - then);
                if (before.active, &before.tunnel) != (now.active, &now.tunnel) {
                    mullvad.something_changed();
                }
            }
            look.tunnel = now.tunnel.clone();
            cards = Some((now, look.time));
        }
        let mut kept = history.lock().unwrap();
        let world = book.write(&look, &mut kept, |path| files.about(path));
        if look.time - saved > SAVE {
            saved = look.time;
            kept.save();
        }
        Arc::new(world)
    }
}

/// A made-up look, put into words by the real code. For tests and pictures only.
#[cfg(any(test, feature = "trial"))]
pub fn pretend(vpn: Vpn) -> World {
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
        ]),
        udp: vec![4, 7, 8, 1, 77],
        opened: HashMap::from([(1, 2)]),
        time: 100.0,
        minute: 224_000_000 / 1440 * 1440 + 15 * 60 + 20,
        total: "3.2 MB/s down, 120 KB/s up".into(),
        ..Look::default()
    };
    if vpn == Vpn::On {
        look.tunnel = vec!["10.64.0.2".parse().unwrap()];
        look.status.skipping = vec!["c:\\riot games\\league of legends\\game\\league of legends.exe".into()];
    }
    look.status.vpn = vpn;
    let mut add = |pid, count: u8, port, inside| {
        for n in 0..count {
            let local = if inside { "10.64.0.2" } else { "192.168.1.5" }.parse().unwrap();
            let remote = IpAddr::from([203, 0, 113, pid as u8 * 20 + n]);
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
    look.links.push(Link { pid: 9, local: [192, 168, 1, 5].into(), local_port: 5, remote: [192, 168, 1, 20].into(), port: 9100 });
    let about = |path: &Path| {
        let (name, signed) = match file_name(&path.to_string_lossy()) {
            "chrome.exe" => ("Google Chrome", "Google LLC"),
            "steam.exe" => ("Steam", "Valve Corp."),
            "Discord.exe" => ("Discord", "Discord Inc."),
            "svchost.exe" => ("Host Process", "Microsoft Windows Publisher"),
            "mullvad-daemon.exe" => ("Mullvad VPN", "Mullvad VPN AB"),
            "spoolsv.exe" => ("Spooler SubSystem App", "Microsoft Windows"),
            "setup_helper.exe" => return Some(About { name: None, signature: Signature::None }),
            _ => return Some(About { name: None, signature: Signature::Unknown }),
        };
        Some(About { name: Some(name.into()), signature: Signature::Valid(signed.into()) })
    };
    let mut kept = Kept { diary: Diary::default(), file: PathBuf::new(), unsaved: false };
    // A week of made-up hours, then this look.
    for (pid, path) in &look.paths {
        for back in (1..7 * 24 * 60u64).filter(|back| (back / 37 + u64::from(*pid) * 5) % (u64::from(*pid) + 2) == 0) {
            let name = about(path).and_then(|a| a.name).unwrap_or_else(|| file_name(&path.to_string_lossy()).replace(".exe", ""));
            kept.diary.mark(&key(Some(path), *pid), &path.to_string_lossy(), &name, look.minute - back);
        }
    }
    Book::default().write(&look, &mut kept, about)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::{Filter, State};

    fn app<'a>(world: &'a World, name: &str) -> &'a App {
        world.apps.iter().find(|app| app.name == name).unwrap_or_else(|| panic!("{name}"))
    }

    #[test]
    fn says_only_what_is_known() {
        let world = pretend(Vpn::On);
        let chrome = app(&world, "Google Chrome");
        assert_eq!((&*chrome.doing, &*chrome.amount[0], &*chrome.to, &*chrome.land), ("Web connections", "9", "9 places", "Names not known"));
        assert!(chrome.stirs && !app(&world, "Steam").stirs);
        assert_eq!(chrome.vpn.as_deref(), Some("Used"));
        assert_eq!(app(&world, "Steam").doing, "Purpose unknown");
        let game = app(&world, "League of Legends");
        assert!(game.skips_vpn && game.icon.is_empty() && game.signature == Signature::Unknown);
        assert_eq!(game.maker, "Game file, left alone");
        let helper = app(&world, "setup_helper");
        assert_eq!((&*helper.maker, helper.signature_text(), &*helper.places[0].what), ("Publisher not known", "None", "Purpose unknown"));
        assert_eq!(app(&world, "Spooler SubSystem App").to, "Your network");
        assert_eq!(app(&world, "Mullvad VPN").doing, "Your VPN, connected");
        assert_eq!(app(&world, "Unknown program").doing, "May be online");
        assert_eq!(world.headline(0, &State::default()), "7 apps online");
        assert_eq!(world.skipping_vpn(&State::default()), 1);
        // Nothing in the window may look like a measured amount for one app.
        for app in &world.apps {
            assert!(app.amount.iter().all(|a| !a.contains("B/s") && !a.contains("MB") && !a.contains("GB")));
        }
    }

    #[test]
    fn online_first_then_by_name() {
        let world = pretend(Vpn::On);
        let names: Vec<_> = world.shown("", Filter::All, false, &State::default(), 0).into_iter().map(|i| world.apps[i].name.as_str()).collect();
        assert_eq!(names, ["Discord", "Google Chrome", "League of Legends", "setup_helper", "Spooler SubSystem App", "Steam", "Windows services", "Mullvad VPN", "Unknown program", "Windows itself"]);
        let left: Vec<_> = world.shown("", Filter::All, true, &State::default(), 0);
        assert_eq!(left.len(), 4, "unsigned, unread and unknown ones stay");
    }

    #[test]
    fn without_the_vpn_it_does_not_claim_anything() {
        for (vpn, words) in [(Vpn::Off, "Mullvad is off"), (Vpn::Missing, "Not installed"), (Vpn::Unknown, "Not known"), (Vpn::Blocking, "Not connected")] {
            let world = pretend(vpn);
            assert!(world.apps.iter().all(|app| app.vpn.as_deref() == Some(words) && !app.skips_vpn));
        }
    }

    #[test]
    fn a_row_keeps_its_place_and_lingers() {
        let mut book = Book::default();
        let mut kept = Kept { diary: Diary::default(), file: PathBuf::new(), unsaved: false };
        let link = |pid, port| Link { pid, local: [10, 0, 0, 1].into(), local_port: port, remote: [203, 0, 113, 1].into(), port: 443 };
        let mut look = Look {
            links: vec![link(1, 1), link(2, 2)],
            paths: HashMap::from([(1, "C:\\b.exe".into()), (2, "C:\\a.exe".into())]),
            minute: 224_000_000,
            ..Look::default()
        };
        let shown = |world: &World| world.shown("", Filter::All, false, &State::default(), 0);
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
        assert_eq!(world.shown("", Filter::All, false, &State::default(), 1), [0, 1], "the one online comes first");
        assert_eq!((&*world.apps[0].amount[1], &*world.apps[1].amount[1]), ("2 min", "1 min"));
        // After deleting, the past is gone and the present goes on.
        kept.diary.clear();
        let world = book.write(&look, &mut kept, |_| None);
        assert_eq!(world.apps[1].shown_in, [false; 3]);
        assert_eq!(world.apps[0].amount[2], "1 min");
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
        let mut look = source(history(&folder).0);
        look();
        let start = Instant::now();
        let world = look();
        assert!(start.elapsed() < Duration::from_millis(200), "{:?}", start.elapsed());
        assert!(world.live.as_ref().is_some_and(|live| live.total.contains("down")));
        assert!(!folder.exists(), "nothing is written before the first save");
    }
}

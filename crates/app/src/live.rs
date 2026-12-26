//! What this PC's apps are really doing, from what Windows tells any program. It only
//! looks: nothing here can stop, change or send anything.

mod data;
mod files;
pub mod doors;
pub mod lines;
mod names;
mod service;
#[cfg(any(test, feature = "trial"))]
pub mod storm;

use alefwall_watch::flows::Unread;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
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
    diary::{Day, Diary, OTHERS},
    explain::{Facts, explain},
    groups::{self, Group},
    misused,
    parts,
    ports,
    usual,
    verified::Signature,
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
pub use files::{READ_FILES, read_for_window};
use files::{About, Files};
use alefwall_tray::{
    mullvad::{Mullvad, Status},
    vpn::{self, Memory},
};
use alefwall_watch::{
    apps::{LOST, SERVICES, WINDOWS_ITSELF, is_mullvad, key},
    kept::local_minute,
    net::{self, Cards, Link, News, Paths},
    vpn::{Carriers, Found, Looker, Search},
};

#[cfg(any(test, feature = "trial"))]
use {
    alefwall_service::wire::{Links, Row},
    alefwall_watch::{flows::{Ends, Flows, Heard, Listed, State}, net::Door},
};

use crate::safety::locked;
use crate::book::{App, Live, Place, Route, Unusual, Vpn, World};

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
/// Speeds are the average of this many seconds, so that they can be read.
const EVEN: f64 = 3.0;
/// Seconds between two saves of the whole history. In between, a small file takes what is
/// new, so that a crash costs a minute at most and little is written.
const SAVE: f64 = 900.0;
const SAVE_RECENT: f64 = 50.0;
/// More than this are not told apart. No PC comes close.
const MOST_APPS: usize = 600;

/// One app as the list knows it. It keeps its place for as long as the window is open.
struct Known {
    key: String,
    path: String,
    online_at: Option<f64>,
    /// Bytes received and sent each second, and the looks they come from: how many seconds
    /// each took, and what moved in it.
    rate: (f64, f64),
    moved: Vec<(f64, Amount)>,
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
    /// The VPN's state, and which apps are set to go around it.
    status: Status,
    /// This PC's addresses inside VPNs, and the programs that carry them.
    tunnel: Vec<IpAddr>,
    carriers: Carriers,
    went_off: bool,
    vpn_known: bool,
    total: String,
    counted: Counted,
    /// Seconds since the window opened, and the minute on the clock.
    time: f64,
    minute: u64,
}

#[derive(Default)]
struct Book {
    known: Vec<Known>,
    /// When some traffic was last missed.
    missed_at: Option<f64>,
    /// Programs that are a part of another one, for as long as the window is open.
    parts: BTreeMap<usize, usize>,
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
            self.known.push(Known { key, path: path.into(), online_at: None, rate: (0.0, 0.0), moved: Vec::new() });
            self.known.len() - 1
        })
    }

    /// Finds out which programs are parts of others, for the next look, and gives the rest
    /// names that tell them apart.
    fn name(&mut self, world: &mut World) {
        let of = |(app, known): (&App, &Known)| {
            let maker = if let Signature::Valid(maker) = &app.signature { Some(maker.clone()) } else { None };
            (known.path.clone(), app.name.clone(), maker)
        };
        let all: Vec<_> = world.apps.iter().zip(&self.known).map(of).collect();
        let programs: Vec<_> = all.iter().map(|(path, name, maker)| parts::Program { path, name, maker: maker.as_deref() }).collect();
        for (part, main) in parts::parts(&programs) {
            if !self.parts.contains_key(&part) && !self.parts.contains_key(&main) && !self.parts.values().any(|&main| main == part) {
                self.parts.insert(part, main);
            }
        }
        let shown: Vec<_> = (0..all.len()).filter(|at| !self.parts.contains_key(at) && world.apps[*at].shown_in.contains(&true)).collect();
        let rest: Vec<_> = shown.iter().map(|&at| parts::Program { ..programs[at] }).collect();
        for (at, name) in parts::apart(&rest) {
            world.apps[shown[at]].name = name;
        }
        for (&part, &main) in &self.parts {
            let file = world.apps[part].file.clone();
            world.apps[part].shown_in = [false; 5];
            world.parts.insert(self.known[part].key.clone(), main);
            if !world.apps[main].file.to_lowercase().contains(&file.to_lowercase()) {
                world.apps[main].file += &format!(" and {file}");
            }
        }
    }

    /// Puts a look into words. `about` tells what is known of a program file.
    fn write(&mut self, look: &Look, kept: &mut Kept, about: impl Fn(&Path) -> Option<About>) -> World {
        let place = |book: &mut Self, pid: u32| {
            let path = look.paths.get(&pid);
            let text = path.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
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
            // What the VPN carries was counted already, for the apps it carries it for.
            if let Some(at) = (!look.carriers.pids.contains(&pid)).then(|| place(self, pid)).flatten() {
                let sum = amounts.entry(at).or_default();
                (sum.down, sum.up) = (sum.down.saturating_add(amount.down), sum.up.saturating_add(amount.up));
                self.known[at].online_at = Some(look.time);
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
        }
        kept.diary.open(look.minute, look.counted.on);
        if look.counted.on && look.counted.missed {
            kept.diary.miss(look.minute);
            kept.unsaved = true;
            self.missed_at = Some(look.time);
        }
        let missed = |days| kept.diary.missed(look.minute, days);
        let just_now = self.missed_at.is_some_and(|then| look.time - then < LINGER);
        let missed = [look.counted.on && just_now, missed(1), missed(7), missed(MONTH.0 as u32 * MONTH.1), missed(YEAR.0 as u32 * YEAR.1)];
        let udp: HashSet<_> = look.udp.iter().filter_map(|&pid| place(self, pid)).collect();
        for (&part, &main) in &self.parts {
            kept.unsaved |= kept.diary.unite(&self.known[part].key, &self.known[main].key);
        }
        // Apps from earlier days that have not been seen yet today.
        let earlier: Vec<_> = kept.diary.apps().map(|(key, page)| (key.to_string(), page.path.clone(), page.name.clone())).collect();
        let mut names = HashMap::new();
        for (key, path, name) in earlier {
            if let Some(at) = self.place(key, &path) {
                names.insert(at, name);
            }
        }

        let long = Long::of(&kept.diary, look.minute);
        let mut world = World::default();
        for (at, known) in self.known.iter().enumerate() {
            let none = Vec::new();
            let links = links.get(&at).unwrap_or(&none);
            let recent = known.online_at.is_some_and(|then| look.time - then < LINGER);
            let app = describe(known, links, amounts.get(&at), &long, udp.contains(&at), recent, names.get(&at), look, kept, &about);
            world.apps.push(app);
        }
        self.name(&mut world);
        world.order = (0..world.apps.len()).filter(|at| !self.parts.contains_key(at)).collect();
        // Those online first, each group by name, so a row moves only when that changes.
        world.order.sort_by_cached_key(|&at| {
            let known = &self.known[at];
            let recent = known.online_at.is_some_and(|then| look.time - then < LINGER);
            (!recent, world.apps[at].name.to_lowercase(), known.key.clone())
        });
        let midnight = look.minute - look.minute % 1440;
        world.many = [1, 7].map(|days| kept.diary.crowded(look.minute, days));
        let position = |(key, _): &(&str, _)| self.known.iter().position(|known| known.key == *key);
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
        let online = (0..self.known.len()).filter(|at| links.contains_key(at) || amounts.contains_key(at)).count();
        world.live = Some(Live { vpn: look.status.vpn, vpn_went_off: look.went_off, vpn_known: look.vpn_known, twice: look.counted.on && look.carriers.unsure, total: look.total.clone(), online, counting: look.counted.on, unread: look.unread, missed, data: long.data });
        world
    }
}

/// The four stretches of time other than now: how many points their lines have, and how
/// many days each of the last two's points stand for.
const MONTH: (usize, u32) = (30, 1);
const YEAR: (usize, u32) = (53, 7);

/// Which parts of the longer times were recorded, and whether amounts are shown for them.
struct Long {
    /// For today, this week, this month and this year.
    data: [bool; 4],
    month: Vec<bool>,
    year: Vec<bool>,
}

impl Long {
    fn of(diary: &Diary, minute: u64) -> Self {
        // Amounts only if they were counted on at least half of the days it was open.
        let most = |(points, step): (usize, u32)| {
            let of = |counted| diary.recorded(minute, points, step, counted);
            let (open, counted) = (of(false), of(true));
            let count = |all: &[bool]| all.iter().filter(|r| **r).count();
            let data = count(&counted) > 0 && 2 * count(&counted) >= count(&open);
            (data, if data { counted } else { open })
        };
        let (today, week, month, year) = (most((1, 1)), most((7, 1)), most(MONTH), most(YEAR));
        Self { data: [today.0, week.0, month.0, year.0], month: month.1, year: year.1 }
    }
}

/// The total of a longer time in words, and its line, with -1 where nothing was recorded.
fn over(days: &[Day], recorded: &[bool], data: bool) -> (String, Vec<f32>) {
    let value = |day: &Day| if data { day.bytes() } else { day.links };
    let most = days.iter().map(value).max().unwrap_or_default().max(1) as f32;
    let line = days.iter().zip(recorded).map(|(day, recorded)| if *recorded { (value(day) as f32 / most).sqrt() } else { -1.0 });
    let sum = days.iter().zip(recorded).filter(|(_, recorded)| **recorded).map(|(day, _)| value(day)).fold(0, u64::saturating_add);
    (total(sum, data), line.collect())
}

/// What came and what went on these days.
fn apart(days: &[Day]) -> [String; 2] {
    let sum = |of: fn(&Day) -> u64| days.iter().map(of).fold(0, u64::saturating_add);
    [sum(|day| day.received), sum(|day| day.sent)].map(|bytes| crate::sample::some(bytes as f64 / 1000.0, 1))
}

fn total(sum: u64, data: bool) -> String {
    match sum {
        0 => "–".into(),
        _ if data => crate::sample::amount(sum as f64 / 1000.0, 1),
        0..10_000 => sum.to_string(),
        _ => format!("{} k", sum / 1000),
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
    long: &Long,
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
    let (name, maker, signature) = identity(&known.key, path, about.as_ref(), checking, earlier.map(String::as_str));

    let moved = moved.copied().unwrap_or_default();
    if (!links.is_empty() || moved != Amount::default()) && kept.diary.mark(&known.key, path, &name, look.minute) {
        kept.unsaved = true;
    }
    if !links.is_empty() {
        let new = links.iter().map(|link| link.pid).collect::<HashSet<_>>().iter().filter_map(|pid| look.opened.get(pid)).sum();
        kept.diary.connect(&known.key, look.minute, links.len(), new);
    }
    if moved != Amount::default() {
        kept.diary.count(&known.key, look.minute, moved.up, moved.down);
    }
    let far: Vec<_> = links.iter().filter(|l| !net::is_nearby(l.remote)).collect();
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
    let ports: Vec<_> = far.iter().map(|l| l.port).collect();
    let nearby: Vec<_> = links.iter().filter(|l| net::is_nearby(l.remote)).map(|l| l.port).collect();
    // The VPN carries the others' data, so it has none of its own to show.
    let rate = (look.counted.on && !vpn_itself && (known.key != WINDOWS_ITSELF || !look.carriers.pids.contains(&4))).then_some(known.rate);
    let tool = misused::tool(file, about.as_ref().is_some_and(|a| a.tool), &signature);
    let explained = explain(&Facts {
        group,
        signature: &signature,
        services: matches!(known.key.as_str(), WINDOWS_ITSELF | SERVICES),
        lost: known.key == LOST,
        many: known.key == OTHERS,
        left_alone: untouched,
        tool: tool.is_some(),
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
    let addresses = far.iter().map(|l| l.remote).collect::<HashSet<_>>().len();
    let (to, land) = match (owners.first(), owners.len()) {
        (None, _) if links.is_empty() => (String::new(), String::new()),
        (None, _) => ("Your network".into(), String::new()),
        (Some((Some(company), _)), 1) => (company.name.into(), String::new()),
        (Some((Some(company), _)), n) => (company.name.into(), format!("and {} more", n - 1)),
        _ if addresses == 1 => ("1 place".into(), "Name not known".into()),
        _ => (format!("{addresses} places"), "Names not known".into()),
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

    let sums = |(points, step): (usize, u32)| kept.diary.sums(&known.key, look.minute, points, step);
    let (days, weeks) = (sums(MONTH), sums(YEAR));
    let (month, by_month) = over(&days, &long.month, long.data[2]);
    let (year, by_week) = over(&weeks, &long.year, long.data[3]);
    let recent_days = |count: usize, data: bool, minutes: u32| {
        let sum = days[MONTH.0 - count..].iter().map(Day::bytes).fold(0, u64::saturating_add);
        if data { total(sum, true) } else { duration(minutes) }
    };
    let active = |all: &[Day]| all.iter().any(|day| *day != Day::default());

    let skips = look.status.vpn.carries() && look.status.skipping.contains(&path.to_lowercase());
    let outside = |l: &&&&Link| !look.tunnel.contains(&l.local);
    let (vpn, route) = match look.status.vpn {
        Vpn::Missing => ("No VPN found", Route::Open),
        Vpn::Unknown => ("Can't tell", Route::Unknown),
        Vpn::Off => ("VPN is off", Route::Open),
        Vpn::Connecting | Vpn::Blocking => ("Not connected", Route::Unknown),
        _ if vpn_itself => ("On", Route::Itself),
        _ if skips => ("Not used", Route::Around),
        _ if far.is_empty() => ("Nothing to see now", Route::Unknown),
        _ if look.tunnel.is_empty() => ("Can't tell", Route::Unknown),
        _ if far.iter().filter(outside).count() == 0 => ("Used", Route::Through),
        _ => ("Not used by all", Route::Around),
    };

    App {
        key: known.key.clone(),
        group,
        explained,
        rate,
        unusual: unusual(&kept.diary, &known.key, look.minute, group),
        icon: match known.key.as_str() {
            WINDOWS_ITSELF | SERVICES => "Windows Update".into(),
            _ if untouched => String::new(),
            _ => path.into(),
        },
        name,
        maker,
        doing: doing.into(),
        to,
        land,
        amount: [
            match rate {
                Some((down, up)) if down + up > 0.0 => crate::sample::amount((down + up) / 1000.0, 0),
                None if !look.counted.on && !links.is_empty() => links.len().to_string(),
                _ => "–".into(),
            },
            recent_days(1, long.data[0], today),
            recent_days(7, long.data[1], week),
            month,
            year,
        ],
        today: if long.data[0] { days[MONTH.0 - 1].bytes() } else { today.into() },
        both: [
            rate.map(|(down, up)| [down, up].map(|bytes| crate::sample::some(bytes / 1000.0, 0))),
            long.data[0].then(|| apart(&days[MONTH.0 - 1..])),
            long.data[1].then(|| apart(&days[MONTH.0 - 7..])),
            long.data[2].then(|| apart(&days)),
            long.data[3].then(|| apart(&weeks)),
        ],
        shown_in: [recent || udp, today > 0, week > 0, active(&days), active(&weeks)],
        // Without counting, nobody knows how much goes which way.
        power: rate.map_or([0.0; 2], |(down, up)| [down, up].map(|bytes| crate::sample::power(bytes / 1000.0))),
        levels: [by_hour, (0..7).rev().map(|day| by_day(day).sqrt()).collect(), by_month, by_week],
        hour: (0..12).rev().map(part).collect(),
        file: file.into(),
        program: file.into(),
        says: about.and_then(|about| about.says).unwrap_or_default(),
        tool,
        reaches_out: !far.is_empty(),
        signature,
        skips_vpn: skips,
        route,
        vpn: Some(vpn.into()),
        places: places(links),
    }
}

/// Whether it sends more today than on its own normal days. Says nothing for as long as
/// amounts are not counted, because then there are no days to compare with.
fn unusual(diary: &Diary, key: &str, minute: u64, group: Group) -> Option<Unusual> {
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
        words: format!("{} sent today. {normal} {maybe}", amount(found.today)),
        days: last.map(|&day| (day as f32 / today as f32).min(1.0)).collect(),
    })
}

/// Connections by whose network they go to and what their port is normally used for, most
/// first.
fn places(links: &[&Link]) -> Vec<Place> {
    let mut kinds: BTreeMap<(bool, Option<Company>, u16), Vec<&Link>> = BTreeMap::new();
    for link in links {
        let nearby = net::is_nearby(link.remote);
        let owner = if nearby { None } else { companies::of(link.remote) };
        kinds.entry((nearby, owner, link.port)).or_default().push(link);
    }
    let mut kinds: Vec<_> = kinds.into_iter().collect();
    kinds.sort_by_key(|(kind, links)| (usize::MAX - links.len(), *kind));
    let place = |((nearby, owner, port), mine): ((bool, Option<Company>, u16), Vec<&Link>)| {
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
                _ if nearby => "Your network".into(),
                Some(company) => company.name.into(),
                None => "Owner not known".into(),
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
    pub folder: PathBuf,
}

impl Here {
    pub fn open(folder: &Path, service: Option<Service>) -> Self {
        let (history, damaged) = history(folder);
        if let Some(service) = &service {
            service.show(&mut locked(&history));
        }
        Self { history, damaged, service, folder: folder.into() }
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
        if vpn == Vpn::On {
            (self.was_on, self.known) = (true, known);
        }
        self.since = (vpn == Vpn::Off && self.was_on).then(|| self.since.unwrap_or(time));
        self.since.is_some_and(|since| time - since >= Self::WAIT)
    }
}

/// Looks again each time it is asked, on the data thread.
pub fn source(here: Here, counting: Counting) -> impl FnMut() -> Arc<World> + Send + 'static {
    let (start, history) = (Instant::now(), here.history);
    let mut talk = here.service.map(Talk::new);
    let (paths, files) = (Paths::new(), Files::new());
    let mullvad = Mullvad::new(|| WATCHED.load(Ordering::Relaxed));
    let (mut looker, mut search, mut found) = (Looker::default(), Search::default(), Found::default());
    let mut memory = Memory::open(&here.folder);
    let mut lost = Lost::default();
    let (mut book, mut news) = (Book::default(), News::default());
    let mut cards: Option<(Cards, f64)> = None;
    let (mut saved, mut saved_recent) = (0.0, 0.0);
    let mut before = HashMap::new();
    let mut unfinished = false;
    let (mut table, mut reader): (Option<Table>, _) = (None, doors::Reader::default());
    move || {
        let mut look = Look { time: start.elapsed().as_secs_f64(), minute: local_minute(), ..Look::default() };
        let new = looker.look();
        if new != found {
            found = new;
            mullvad.something_changed();
        }
        look.status = mullvad.newest();
        let theirs = look.status.vpn == Vpn::On;
        look.status.vpn = vpn::judge(&found, &look.status, memory.seen);
        memory.note(look.status.vpn);
        look.went_off = lost.look(look.status.vpn, theirs, look.time);
        look.vpn_known = lost.known;
        look.tunnel.clone_from(&found.addresses);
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
                look.carriers = carriers;
                if counted.on {
                    look.opened = opened;
                }
                (look.counted, ended) = (counted, paths);
            }
        } else {
            look.counted = counting.take();
        }
        let listed = if lines::is_listing() {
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
        // The look before failed, and the bytes it had were lost with it.
        look.counted.missed |= std::mem::replace(&mut unfinished, true);
        let pids: HashSet<_> = look.links.iter().map(|l| l.pid).chain(look.udp.iter().copied()).chain(look.counted.amounts.keys().copied()).chain(listed).chain(open.iter().flat_map(|(doors, _)| doors).map(|door| door.pid)).collect();
        // Asked anew each time, because Windows uses process numbers again.
        // One that has just ended is still known from the look before.
        look.paths = pids.into_iter().filter_map(|pid| Some((pid, paths.of(pid).or_else(|| before.remove(&pid)).or_else(|| ended.remove(&pid))?))).collect();
        files.started(look.paths.iter().filter(|&(pid, path)| before.get(pid) != Some(path)).map(|(_, path)| path));
        before.clone_from(&look.paths);
        // The service sees more, so its word counts.
        if !matches!(&talk, Some(talk) if talk.is_on()) {
            let known: Vec<_> = look.paths.iter().filter(|(_, path)| files.about(path).is_some_and(|about| is_mullvad(&path.to_string_lossy(), &about.signature))).map(|(pid, _)| *pid).collect();
            look.carriers = search.look(&found, look.links.iter().map(|link| (link.pid, link.local, link.remote)), &known, |pid| paths.of(pid));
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
        let mut kept = locked(&history);
        let mut world = book.write(&look, &mut kept, |path| files.about(path));
        if let Some(table) = &mut table {
            world.lines = Some(Arc::new(table.write(&look, &world, |path| files.about(path))));
        }
        if let Some((open, unread)) = &open {
            world.ports = Some(Arc::new(reader.read(open, *unread, &look, &world, |path| files.about(path))));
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
    let look = Look { minute: 224_000_000, time: 1.0, total: "0 KB/s down, 0 KB/s up".into(), status: Status { vpn: Vpn::Missing, ..Status::default() }, counted: Counted { on: true, seconds: 1, ..Counted::default() }, ..Look::default() };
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
    if vpn.carries() {
        look.carriers.pids = [4, 8].into();
        look.tunnel = vec!["10.64.0.2".parse().unwrap()];
        look.status.skipping = vec!["c:\\riot games\\league of legends\\game\\league of legends.exe".into()];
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
            "powershell.exe" => return Some(About { name: Some("Windows PowerShell".into()), signature: Signature::Valid("Microsoft Windows".into()), tool: true, says: None }),
            "setup_helper.exe" => return Some(About { name: None, signature: Signature::None, tool: false, says: Some("Setup Helper, Any Company".into()) }),
            _ => return Some(About { name: None, signature: Signature::Unknown, tool: false, says: None }),
        };
        Some(About { name: Some(name.into()), signature: Signature::Valid(signed.into()), tool: false, says: None })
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
    world.ports = Some(Arc::new(doors::put_together(&open, &look, &world, &HashMap::from([(3, vec!["DNS Client".into()])]), about)));
    world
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
    fn a_new_install_begins_quietly() {
        let world = first_look();
        let live = world.live.as_ref().unwrap();
        assert!(world.apps.is_empty() && !live.vpn_went_off && !live.twice);
        assert_eq!((live.missed, live.vpn), ([false; 5], Vpn::Missing));
        assert_eq!(world.headline(0, &State::default()), "No apps online");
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
    fn a_helper_shares_the_row_of_its_app() {
        let folder = "C:\\Program Files\\WindowsApps\\Maker.App_1.2_x64__a\\app\\";
        let about = |path: &Path| Some(About { name: Some(if path.ends_with("app.exe") { "app" } else { "App" }.into()), signature: Signature::Valid("Maker".into()), tool: false, says: None });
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
        let shown: Vec<_> = world.order.iter().map(|&at| (world.apps[at].name.as_str(), world.apps[at].amount[0].as_str())).collect();
        assert_eq!(shown, [("app (app.exe)", "1.0 MB/s"), ("App (Main.exe)", "2.0 MB/s")]);
        let main = world.app(&key(Some(&format!("{folder}resources\\app.exe").into()), 1)).unwrap();
        assert_eq!(world.apps[main].file, "Main.exe and app.exe");
        // The history of both is one, and nothing is lost or there twice.
        assert_eq!(kept.diary.apps().count(), 2);
        assert_eq!(kept.diary.today(&world.apps[main].key, 224_000_000).received, 14_000_000);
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
        let (mut links, mut open, mut missing) = (0, 0, 0);
        for _ in 0..5 {
            let before = netstat();
            let world = look();
            let after = netstat();
            let rows: HashSet<_> = world.lines.as_ref().unwrap().all.iter().map(|line| (line.ends.local, line.ends.local_port, line.ends.remote, line.ends.port, line.ends.pid)).collect();
            let ports = world.ports.as_ref().unwrap();
            let doors: HashSet<_> = ports.network.iter().chain(&ports.here).flat_map(|app| &app.ports).flat_map(|port| port.pids.iter().map(|pid| (port.number, *pid))).collect();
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
        println!("5 looks: {links} connections and {open} open ports in Windows' own list, {missing} of them missing here");
        assert!(links + open > 0 && missing == 0);
    }

    #[test]
    fn says_only_what_is_known() {
        let world = pretend(Vpn::On, false);
        let chrome = app(&world, "Google Chrome");
        assert_eq!((&*chrome.doing, &*chrome.amount[0], &*chrome.to, &*chrome.land), ("Probably web pages", "9", "Google", ""));
        assert_eq!(chrome.vpn.as_deref(), Some("Used"));
        assert_eq!(app(&world, "Steam").doing, "Probably game service");
        let place = &app(&world, "Discord").places[0];
        assert_eq!((&*place.what, &*place.place), ("Cloudflare", "Secure web"));
        assert!(place.address.contains("Cloudflare, registered in "));
        let game = app(&world, "League of Legends");
        assert!(game.skips_vpn && game.icon.is_empty() && game.signature == Signature::Unknown);
        assert_eq!((&*game.maker, &*game.doing, game.signature_text()), ("Not checked", "Not checked", "Not checked"));
        assert!(!game.verified(false));
        let helper = app(&world, "setup_helper");
        assert_eq!((&*helper.maker, helper.signature_text(), &*helper.places[0].what, &*helper.to), ("Publisher not known", "None", "Owner not known", "1 place"));
        assert_eq!(app(&world, "Spooler SubSystem App").to, "Your network");
        assert_eq!(app(&world, "Mullvad VPN").doing, "Your VPN, connected");
        assert_eq!(app(&world, "Unknown program").doing, "May be online");
        assert_eq!(world.headline(0, &State::default()), "10 apps online");
        assert_eq!(helper.explained.what, "Purpose unknown.");
        assert_eq!(app(&world, "Spooler SubSystem App").doing, "Probably your printer");
        assert_eq!(world.mostly(&State::default()), None, "nothing is measured");
        assert_eq!(world.skipping_vpn(&State::default()), 1);
        // A tool that attackers misuse stays in the list, although Microsoft signed it.
        let shell = world.apps.iter().position(|app| app.name == "Windows PowerShell").unwrap();
        assert_eq!((world.apps[shell].tool, world.apps[shell].reaches_out), (Some(misused::Tool::Real), true));
        assert_eq!(world.apps[shell].doing, "Purpose unknown");
        assert!(world.shown("", Filter::All, true, &State::default(), 0).contains(&shell));
        // Nothing in the window may look like a measured amount for one app.
        for app in &world.apps {
            assert!(app.amount.iter().all(|a| !a.contains("B/s") && !a.contains("MB") && !a.contains("GB")));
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
        assert_eq!((&*app.maker, app.signature_text(), app.verified(false)), ("Not checked", "Not checked", false));
        assert!(app.explained.why.contains("can't check who made this"));
        assert_eq!(world.shown("", Filter::All, true, &State::default(), 0).len(), 1, "Hide verified keeps it in the list");
    }

    #[test]
    fn online_first_then_by_name() {
        let world = pretend(Vpn::On, false);
        let names: Vec<_> = world.shown("", Filter::All, false, &State::default(), 0).into_iter().map(|i| world.apps[i].name.as_str()).collect();
        assert_eq!(names, ["setup_helper", "Unknown program", "League of Legends", "Steam", "Spotify", "Google Chrome", "Discord", "Microsoft OneDrive", "Mullvad VPN", "Spooler SubSystem App", "Windows PowerShell", "Windows services", "Windows itself"]);
        let left: Vec<_> = world.shown("", Filter::All, true, &State::default(), 0);
        assert_eq!(left.len(), 6, "unsigned, unread and unknown ones stay, and tools that attackers misuse");
    }

    #[test]
    fn says_what_is_new_once_and_plainly() {
        let world = pretend(Vpn::On, true);
        let mut state = State::default();
        assert!(world.news(&state, 0).is_empty());
        assert_eq!(world.news(&state, 1), ["First time online: setup_helper", "Sending more than usual today: Microsoft OneDrive"]);
        let unusual = app(&world, "Microsoft OneDrive").unusual.clone().unwrap();
        assert_eq!(unusual.words.replace('\u{a0}', " "), "4.3 GB sent today. A normal day is about 24 MB. It could be a new backup.");
        assert_eq!((unusual.days.len(), unusual.days[6]), (7, 1.0));
        assert!(world.apps.iter().filter(|app| app.unusual.is_some()).count() == 1);
        state.hidden.extend(world.apps.iter().map(|app| app.key.clone()));
        assert!(world.news(&state, 2).is_empty(), "hidden apps stay out of it");
    }

    #[test]
    fn counted_amounts_are_shown_and_the_vpn_is_not_counted_twice() {
        let world = pretend(Vpn::On, true);
        let live = world.live.as_ref().unwrap();
        assert!(live.counting && live.data == [true; 4]);
        assert_eq!((world.measure(0), world.measure(1), world.measure(4)), ("Speed", "Data", "Data"));
        let chrome = app(&world, "Google Chrome");
        assert_eq!(&*chrome.amount[0], "12 MB/s");
        println!("{:?}", (&chrome.both, &app(&world, "Microsoft OneDrive").both));
        for carrier in ["Mullvad VPN", "Windows itself"] {
            assert_eq!((&*app(&world, carrier).amount[0], app(&world, carrier).rate), ("–", None), "{carrier}");
        }
        assert_eq!(app(&world, "Mullvad VPN").amount[4], "–");
        // Without the VPN, what Windows itself moves is its own.
        assert!(app(&pretend(Vpn::Off, true), "Windows itself").rate.is_some());
        assert!(world.mostly(&State::default()).is_some());
    }

    #[test]
    fn missed_traffic_is_never_shown_as_complete() {
        let mut kept = Kept::nowhere();
        let mut book = Book::default();
        let counted = |missed| Counted { on: true, missed, seconds: 1, amounts: HashMap::from([(1, Amount { down: 5_000, up: 0 })]) };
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
    fn longer_times_have_gaps_where_nothing_was_recorded() {
        let world = pretend(Vpn::On, false);
        assert_eq!((world.measure(2), world.measure(3), world.measure(4)), ("Time", "Connections", "Connections"));
        let steam = app(&world, "Steam");
        let gaps = |line: &[f32]| line.iter().filter(|level| **level < 0.0).count();
        assert_eq!((steam.levels[2].len(), gaps(&steam.levels[2])), (30, 4));
        // The holiday, and the weeks before Alefwall was there.
        assert!((5..=8).contains(&gaps(&steam.levels[3])), "{}", gaps(&steam.levels[3]));
        assert!(steam.levels[3].iter().all(|level| *level == -1.0 || (0.0..=1.0).contains(level)));
        assert!(steam.shown_in[3] && steam.shown_in[4] && steam.amount[4].ends_with(" k"));
        assert!(!app(&world, "Unknown program").shown_in[4]);
        assert_eq!(world.headline(4, &State::default()), "11 apps online this year");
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
            let words = unusual(&diary, "a", 224_000_640 + 8 * 1440, group).expect("a note").words.replace('\u{a0}', " ");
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
        assert_eq!(unusual(&diary, "a", 224_000_000 + 20 * 1440, Group::Work), None);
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
        assert_eq!(world.apps[1].shown_in, [false; 5]);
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
        let mut look = source(Here::open(&folder, None), Counting::default());
        look();
        let start = Instant::now();
        let world = look();
        assert!(start.elapsed() < Duration::from_millis(200), "{:?}", start.elapsed());
        assert!(world.live.as_ref().is_some_and(|live| live.total.contains("down")));
        let written: Vec<_> = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|file| file.file_name()).collect();
        assert!(written.iter().all(|name| name == "vpn"), "no history is written before the first save");
        let _ = std::fs::remove_dir_all(folder);
    }
}

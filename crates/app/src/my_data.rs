//! The "My data" page: how much was sent or received, and whose network it went to. The
//! numbers are read only while the page is on screen, from what the service has saved.

use std::{
    cell::RefCell,
    collections::BTreeMap,
    f32::consts::TAU,
    rc::Rc,
    sync::{Arc, atomic::{AtomicBool, Ordering}},
    time::Duration,
};

use alefwall_core::{
    diary::{Day, Diary, OTHERS},
    places::{HOME, REST, UNKNOWN},
};
use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, Timer, VecModel};

use crate::{DataRow, MainWindow, Shared, bars::{bytes, percent}, book::World, live::Health, when};

static READING: AtomicBool = AtomicBool::new(false);
/// The history was deleted, so what was read is wrong now.
static AGAIN: AtomicBool = AtomicBool::new(false);

/// Whether the page is on screen.
pub fn is_reading() -> bool {
    READING.load(Ordering::Relaxed)
}

/// Trials read it without a page.
#[cfg(feature = "trial")]
pub fn reading(on: bool) {
    READING.store(on, Ordering::Relaxed);
}

pub fn read_again() {
    AGAIN.store(true, Ordering::Relaxed);
}

/// Today, and today with the six days before.
const DAYS: [u32; 2] = [1, 7];
/// Seconds between two looks at what was saved.
const EVERY: f64 = 60.0;
/// After a try that failed.
const SOON: f64 = 5.0;

#[derive(Clone, Debug, PartialEq)]
struct Line {
    app: String,
    place: String,
    moved: Day,
}

/// What was saved, as far as the page needs it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Moved {
    began: Option<u64>,
    lines: [Vec<Line>; 2],
    /// What was counted for the apps, but not for any place.
    missing: [Day; 2],
}

impl Moved {
    pub fn read(diary: &Diary, minute: u64) -> Self {
        let lines = |days| diary.places(minute, days).into_iter().map(|went| Line { app: went.app.into(), place: went.place.into(), moved: went.moved }).collect();
        Self { began: diary.places_began(), lines: DAYS.map(lines), missing: DAYS.map(|days| diary.without_place(minute, days)) }
    }
}

/// Holds it on the data thread while the page is open.
#[derive(Default)]
pub struct Reader {
    last: Option<Arc<Moved>>,
    next: f64,
}

impl Reader {
    pub fn read(&mut self, time: f64, moved: impl FnOnce() -> Option<Moved>) -> Option<Arc<Moved>> {
        if AGAIN.swap(false, Ordering::Relaxed) {
            *self = Self::default();
        }
        if time >= self.next {
            let new = moved().map(Arc::new);
            self.next = time + if new.is_some() { EVERY } else { SOON };
            self.last = new.or(self.last.take());
        }
        self.last.clone()
    }
}

/// Networks where many other companies keep their sites, by how their names begin. So the
/// data may have been for any of them.
const HOSTS: [&str; 22] = [
    "Akamai", "Alibaba", "Amazon", "BunnyCDN", "Bunny Communications", "Cloudflare", "Contabo", "Datacamp", "DigitalOcean", "Edgecast", "Fastly",
    "G-Core Labs", "Google", "Hetzner", "IBM Cloud", "Leaseweb", "LeaseWeb", "Microsoft", "OVH", "Oracle", "Rackspace", "The Constant Company",
];

fn is_host(name: &str) -> bool {
    let whole = |rest: &str| !rest.starts_with(char::is_alphanumeric);
    HOSTS.iter().any(|host| name.strip_prefix(host).is_some_and(whole))
}

/// The most names in one ring.
const NAMES: usize = 5;
/// From light to dark, then everything else.
const SHADES: [u32; NAMES + 1] = [0xF5F5F7, 0xC6C6CB, 0xA0A0A6, 0x838389, 0x6D6D73, 0x58585E];
/// The two of the stripes, for what isn't known.
const STRIPES: [u32; 2] = [0x8C8C92, 0x2E2E33];

/// What a click on a row does.
#[derive(Clone, Debug, PartialEq)]
enum Click {
    Nothing,
    /// The apps that this went to one place with.
    Place(String),
    /// The names after these.
    Rest,
    /// The menu of an app, by its number.
    App(usize),
}

#[derive(Clone, Debug, PartialEq)]
struct Part {
    name: String,
    note: String,
    icon: String,
    bytes: u64,
    /// Which of the shades. None has stripes.
    shade: Option<usize>,
    click: Click,
}

/// What the person wants to see.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Ask {
    received: bool,
    by_app: bool,
    today: bool,
}

/// One step into the page: the apps of a place, or the names after the first ones.
#[derive(Clone, Debug, Default, PartialEq)]
struct Step {
    place: Option<String>,
    skip: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct View {
    parts: Vec<Part>,
    /// Above the amount in the ring, the amount, and under it.
    when: String,
    amount: String,
    whom: String,
    /// Where this is, or empty at the start.
    inside: String,
    notes: Vec<String>,
}

fn many(count: usize, one: &str, more: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { more })
}

fn shown_place(place: &str) -> &str {
    if place == UNKNOWN { "Unknown" } else { place }
}

/// "Sent today", or since when if that is later.
fn stretch(ask: Ask, began: Option<u64>, now: u64) -> String {
    let verb = if ask.received { "Received" } else { "Sent" };
    let (today, days) = ((now / 1440) as u32, DAYS[usize::from(!ask.today)]);
    match began.map(|began| (began, (began / 1440) as u32)) {
        Some((began, day)) if day == today => format!("{verb} since {}", when::clock(began)),
        Some((_, day)) if day + days > today + 1 => format!("{verb} since {}", when::day(day, true)),
        _ if ask.today => format!("{verb} today"),
        _ => format!("{verb} in 7 days"),
    }
}

/// Adds up what one word of the page stands for.
struct Sum<'a> {
    name: String,
    icon: &'a str,
    app: Option<usize>,
    bytes: u64,
}

fn view(moved: &Moved, world: &World, ask: Ask, step: &Step) -> View {
    let of = |moved: Day| if ask.received { moved.received } else { moved.sent };
    let span = usize::from(!ask.today);
    let lines = || moved.lines[span].iter().map(|line| (line, of(line.moved))).filter(|(_, bytes)| *bytes > 0);
    let away = || lines().filter(|(line, _)| line.place != HOME && step.place.as_ref().is_none_or(|place| *place == line.place));
    let who = |app: &str| match world.app(app) {
        Some(at) => Sum { name: world.apps[at].name.clone(), icon: &world.apps[at].icon, app: Some(at), bytes: 0 },
        None => Sum { name: alefwall_core::diary::short(app).rsplit('\\').next().unwrap_or_default().into(), icon: "", app: None, bytes: 0 },
    };
    let by_app = ask.by_app || step.place.is_some();

    // One entry for each name. Those that have no name of their own are kept apart.
    let (mut sums, mut unknown, mut rest): (BTreeMap<String, Sum>, u64, u64) = (BTreeMap::new(), 0, 0);
    let mut users: BTreeMap<&str, BTreeMap<String, u64>> = BTreeMap::new();
    for (line, bytes) in away() {
        if by_app {
            if line.app == OTHERS {
                rest += bytes;
                continue;
            }
            let app = who(&line.app);
            let key = app.app.map_or_else(|| line.app.clone(), |at| at.to_string());
            sums.entry(key).or_insert(app).bytes += bytes;
        } else {
            *users.entry(&line.place).or_default().entry(who(&line.app).name).or_default() += bytes;
            match &*line.place {
                UNKNOWN => unknown += bytes,
                REST => rest += bytes,
                place => sums.entry(place.into()).or_insert_with(|| Sum { name: place.into(), icon: "", app: None, bytes: 0 }).bytes += bytes,
            }
        }
    }
    let mut sums: Vec<_> = sums.into_values().collect();
    sums.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    let skip = if step.skip < sums.len() { step.skip } else { 0 };
    if skip > 0 {
        sums.drain(..skip);
        unknown = 0;
    }
    let later = sums.split_off(sums.len().min(NAMES));
    let (count, unnamed) = (sums.len() + later.len(), rest > 0);
    rest += later.iter().map(|sum| sum.bytes).sum::<u64>();

    let whose = |place: &str| {
        let mut apps: Vec<_> = users.get(place).into_iter().flatten().collect();
        apps.sort_by_key(|(_, bytes)| std::cmp::Reverse(**bytes));
        match apps.as_slice() {
            [] => String::new(),
            [(one, _)] => (*one).clone(),
            [(one, _), more @ ..] => format!("{one} and {}", many(more.len(), "more app", "more apps")),
        }
    };
    let mut parts: Vec<_> = sums.into_iter().enumerate().map(|(at, sum)| Part {
        note: if by_app { String::new() } else if is_host(&sum.name) { "Also hosts many other sites".into() } else { whose(&sum.name) },
        icon: sum.icon.into(),
        bytes: sum.bytes,
        shade: Some(at),
        click: if by_app { sum.app.map_or(Click::Nothing, Click::App) } else { Click::Place(sum.name.clone()) },
        name: sum.name,
    }).collect();
    let (one, more) = if by_app { ("app", "apps") } else { ("company", "companies") };
    if rest > 0 {
        let note = match later.len() {
            0 => format!("More {more}"),
            _ if unnamed => format!("Over {}", many(later.len(), &format!("smaller {one}"), &format!("smaller {more}"))),
            count => many(count, &format!("smaller {one}"), &format!("smaller {more}")),
        };
        parts.push(Part { name: "Everything else".into(), note, icon: String::new(), bytes: rest, shade: Some(NAMES), click: if later.is_empty() { Click::Nothing } else { Click::Rest } });
    }
    if unknown > 0 {
        parts.push(Part { name: "Unknown".into(), note: "Not in Alefwall's list".into(), icon: String::new(), bytes: unknown, shade: None, click: Click::Place(UNKNOWN.into()) });
    }

    let all: u64 = parts.iter().map(|part| part.bytes).sum();
    let mut notes = Vec::new();
    // They are about everything, so not about one company.
    if *step == Step::default() {
        let home: u64 = lines().filter(|(line, _)| line.place == HOME).map(|(_, bytes)| bytes).sum();
        if home > 0 {
            notes.push(match ask.received {
                true => format!("{} came from other devices on your own network, so it isn't in the chart.", bytes(home)),
                false => format!("{} stayed at home. It went to other devices on your own network, so it isn't in the chart.", bytes(home)),
            });
        }
        let missing = of(moved.missing[span]);
        if missing > 0 {
            notes.push(format!("{} more was {}, but Alefwall couldn't tell {}.", bytes(missing), if ask.received { "received" } else { "sent" }, if ask.received { "from where" } else { "where to" }));
        }
    }
    let link = match (by_app, ask.received) {
        (true, _) => "by",
        (_, true) => "from",
        _ => "to",
    };
    View {
        when: stretch(ask, moved.began, world.minute),
        amount: if all == 0 { "Nothing yet".into() } else { bytes(all) },
        whom: if count == 0 { String::new() } else { format!("{link} {}{}", if unnamed { "over " } else { "" }, many(count, one, more)) },
        inside: match &step.place {
            _ if skip > 0 => "Everything else".into(),
            Some(place) => shown_place(place).into(),
            None => String::new(),
        },
        parts,
        notes,
    }
}

/// How much of the ring each part gets. Even the smallest one can be seen.
fn turns(parts: &[(u64, Option<usize>)]) -> Vec<f32> {
    const LEAST: f32 = 0.012;
    let all = parts.iter().map(|part| part.0 as f32).sum::<f32>().max(1.0);
    let shares: Vec<_> = parts.iter().map(|part| (part.0 as f32 / all).max(LEAST)).collect();
    let sum: f32 = shares.iter().sum();
    shares.iter().map(|share| share / sum).collect()
}

fn solid(rgb: u32, cover: f32) -> Rgba8Pixel {
    let of = |shift: u32| ((rgb >> shift & 0xFF) as f32 * cover).round() as u8;
    Rgba8Pixel::new(of(16), of(8), of(0), (255.0 * cover).round() as u8)
}

fn shade(shade: Option<usize>, x: usize, y: usize, s: f32) -> u32 {
    match shade {
        Some(shade) => SHADES[shade.min(NAMES)],
        None => STRIPES[usize::from((x + y) as f32 / s % 6.0 >= 3.0)],
    }
}

/// The ring, from the top and with the clock, as a picture. Drawn once for each change.
fn ring(parts: &[(u64, Option<usize>)], size: f32, s: f32) -> Image {
    let side = (size * s).round().clamp(1.0, 2048.0) as usize;
    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(side as u32, side as u32);
    let (outer, gap) = (side as f32 / 2.0, 2.0 * s);
    let inner = outer * 0.76;
    let mut ends = turns(parts);
    for at in 1..ends.len() {
        ends[at] += ends[at - 1];
    }
    for (at, pixel) in out.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (at % side, at / side);
        let (dx, dy) = (x as f32 + 0.5 - outer, y as f32 + 0.5 - outer);
        let far = dx.hypot(dy);
        let mut cover = (outer - far + 0.5).clamp(0.0, 1.0) * (far - inner + 0.5).clamp(0.0, 1.0);
        if cover == 0.0 {
            continue;
        }
        let turn = (dx.atan2(-dy) / TAU).rem_euclid(1.0);
        let part = ends.partition_point(|end| *end <= turn).min(ends.len().saturating_sub(1));
        if ends.len() > 1 {
            let from = if part == 0 { 0.0 } else { ends[part - 1] };
            let edge = (turn - from).min(ends[part] - turn).max(0.0) * TAU * far;
            cover *= (edge - gap / 2.0 + 0.5).clamp(0.0, 1.0);
        }
        *pixel = match parts.get(part) {
            Some((_, look)) => solid(shade(*look, x, y, s), cover),
            None => solid(0x2E2E33, cover),
        };
    }
    Image::from_rgba8_premultiplied(out)
}

/// The same shade beside a name.
fn dot(look: i32, size: f32, s: f32) -> Image {
    let side = (size * s).round().clamp(1.0, 256.0) as usize;
    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(side as u32, side as u32);
    let middle = side as f32 / 2.0;
    for (at, pixel) in out.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (at % side, at / side);
        let far = (x as f32 + 0.5 - middle).hypot(y as f32 + 0.5 - middle);
        *pixel = solid(shade(usize::try_from(look).ok(), x, y, s), (middle - far + 0.5).clamp(0.0, 1.0));
    }
    Image::from_rgba8_premultiplied(out)
}

/// What is on the page now.
#[derive(Default)]
pub struct Page {
    steps: Vec<Step>,
    asked: Ask,
    shown: Option<View>,
    /// What the ring is made of.
    ring: Rc<RefCell<Vec<(u64, Option<usize>)>>>,
}

pub type Mine = Rc<RefCell<Page>>;

impl Page {
    pub fn new(window: &MainWindow) -> Mine {
        let page = Self::default();
        let parts = page.ring.clone();
        let glass = window.global::<crate::Glass>();
        glass.on_ring(move |_, size, scale| ring(&parts.borrow(), size, scale));
        glass.on_dot(dot);
        Rc::new(RefCell::new(page))
    }

    pub fn show(&mut self, window: &MainWindow, world: &World, health: Health) {
        let ask = Ask { received: window.get_data_received(), by_app: window.get_data_by_app(), today: window.get_data_today() };
        if ask.by_app != self.asked.by_app {
            self.steps.clear();
        }
        self.asked = ask;
        window.set_data_waits(match (&world.moved, health) {
            (Some(_), _) => "",
            (None, Health::None) => "This works once Alefwall is installed.",
            (None, Health::Fine | Health::Asking) => "One moment",
            _ => "The Alefwall service isn't answering, so there is nothing to show.",
        }.into());
        let Some(moved) = &world.moved else { return self.shown = None };
        let new = view(moved, world, ask, self.steps.last().unwrap_or(&Step::default()));
        if self.shown.as_ref() == Some(&new) {
            return;
        }
        let all = new.parts.iter().map(|part| part.bytes).sum();
        let rows: Vec<_> = new.parts.iter().map(|part| DataRow {
            name: part.name.as_str().into(),
            note: part.note.as_str().into(),
            amount: bytes(part.bytes).into(),
            share: percent(part.bytes, all).unwrap_or_default().into(),
            shade: part.shade.map_or(-1, |shade| shade as i32),
            icon: part.icon.as_str().into(),
            app: if let Click::App(app) = part.click { app as i32 } else { -1 },
            opens: matches!(part.click, Click::Place(_) | Click::Rest),
        }).collect();
        window.set_data_rows(ModelRc::new(VecModel::from(rows)));
        window.set_data_when(new.when.as_str().into());
        window.set_data_amount(new.amount.as_str().into());
        window.set_data_whom(new.whom.as_str().into());
        window.set_data_inside(new.inside.as_str().into());
        window.set_data_notes(new.notes.join("\n").into());
        let parts: Vec<_> = new.parts.iter().map(|part| (part.bytes, part.shade)).collect();
        if *self.ring.borrow() != parts {
            self.ring.replace(parts);
            window.set_data_turn(window.get_data_turn().wrapping_add(1));
        }
        self.shown = Some(new);
    }

    fn open(&mut self, row: usize) {
        let Some(part) = self.shown.as_ref().and_then(|shown| shown.parts.get(row)) else { return };
        let now = self.steps.last().cloned().unwrap_or_default();
        match &part.click {
            Click::Place(place) => self.steps.push(Step { place: Some(place.clone()), skip: 0 }),
            Click::Rest => self.steps.push(Step { skip: now.skip + NAMES, ..now }),
            Click::App(_) | Click::Nothing => {}
        }
    }
}

pub fn answer(window: &MainWindow, page: &Mine, traffic: &Shared, refresh: impl Fn() + Clone + 'static) {
    let (page2, again) = (page.clone(), refresh.clone());
    window.on_open_data(move |row| {
        page2.borrow_mut().open(row as usize);
        again();
    });
    let (page2, again) = (page.clone(), refresh.clone());
    window.on_data_back(move || {
        page2.borrow_mut().steps.pop();
        again();
    });
    let (page, seen, weak) = (page.clone(), traffic.clone(), window.as_weak());
    window.on_read_data(move |on| {
        if READING.swap(on, Ordering::Relaxed) == on {
            return;
        }
        if !on {
            // Nobody looks at it, so nothing of it is kept.
            let ring = page.borrow().ring.clone();
            *page.borrow_mut() = Page { ring, ..Page::default() };
            if let Some(window) = weak.upgrade() {
                window.set_data_rows(ModelRc::default());
            }
            return;
        }
        refresh();
        for wait in [60, 200, 500, 1000] {
            // It is asked for now, and shown as soon as it is there.
            seen.borrow().hurry();
            let (seen, weak) = (seen.clone(), weak.clone());
            Timer::single_shot(Duration::from_millis(wait), move || {
                seen.borrow_mut().listen();
                if let Some(window) = weak.upgrade() {
                    window.invoke_refresh();
                }
            });
        }
    });
}

/// Made-up amounts for the apps of a made-up look.
pub fn made_up(world: &World) -> Moved {
    const PLACES: [&str; 13] = ["Google", "Cloudflare", "Valve", "Microsoft", UNKNOWN, "Riot Games", "Akamai", HOME, "Discord", "Spotify", "Fastly", "Amazon", "Hetzner Online"];
    let mut diary = Diary::default();
    let now = world.minute;
    for (at, app) in world.apps.iter().enumerate().take(14) {
        diary.mark(&app.key, &app.path, &app.name, now - 9 * 1440);
        for (n, place) in PLACES.iter().enumerate().filter(|(n, _)| (n + at) % 3 != 1) {
            for back in 0..8u64 {
                let size = 900_000_000 / ((n as u64 + 1) * (at as u64 + 1)) / (back + 2);
                diary.moved(&app.key, place, now - back * 1440, size, size * (n as u64 % 4 + 2));
                diary.count(&app.key, now - back * 1440, size + 400_000, size * (n as u64 % 4 + 2) + 900_000);
            }
        }
    }
    Moved::read(&diary, now)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 155_000 * 1440 + 700;

    fn world() -> World {
        let mut world = World::clone(&crate::sample::first());
        world.minute = NOW;
        world
    }

    fn made(lines: &[(&str, &str, u64, u64)]) -> Moved {
        let mut diary = Diary::default();
        for (app, place, back, sent) in lines {
            diary.mark(app, app, app, NOW - 9 * 1440);
            diary.count(app, NOW - back * 1440, sent + 10, 2 * sent);
            diary.moved(app, place, NOW - back * 1440, *sent, 2 * sent);
        }
        Moved::read(&diary, NOW)
    }

    fn at(place: Option<&str>, skip: usize) -> Step {
        Step { place: place.map(String::from), skip }
    }

    #[test]
    fn the_largest_come_first_and_all_of_it_is_there() {
        let lines: Vec<_> = (1..=8).map(|n| (["A", "B", "C", "D", "E", "F", "G", "H"][n - 1], n as u64 * 1000)).collect();
        let mut all: Vec<_> = lines.iter().map(|(name, sent)| ("c:\\x\\one.exe", *name, 7, *sent)).collect();
        all.extend([("c:\\x\\one.exe", UNKNOWN, 7, 99_000), ("c:\\x\\two.exe", UNKNOWN, 0, 1_000), ("c:\\x\\one.exe", HOME, 1, 5_000), ("c:\\x\\one.exe", "H", 6, 500)]);
        let (moved, world) = (made(&all), world());
        // The eighth day back isn't one of the seven.
        let seven = view(&moved, &world, Ask::default(), &Step::default());
        assert_eq!(seven.parts.iter().map(|part| (&*part.name, part.bytes)).collect::<Vec<_>>(), [("H", 500), ("Unknown", 1_000)]);
        let all: Vec<_> = all.into_iter().map(|(app, place, _, sent)| (app, place, 0, sent)).collect();
        let moved = made(&all);
        let start = view(&moved, &world, Ask::default(), &Step::default());
        let names = |view: &View| view.parts.iter().map(|part| part.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&start), ["H", "G", "F", "E", "D", "Everything else", "Unknown"]);
        assert_eq!(start.parts.iter().map(|part| part.bytes).sum::<u64>(), 136_500, "home isn't in it");
        assert_eq!((&*start.parts[5].note, start.parts[6].shade), ("3 smaller companies", None));
        assert!(start.notes[0].contains("stayed at home") && start.whom == "to 8 companies", "{start:?}");
        // The next names, and the apps of one place.
        let rest = view(&moved, &world, Ask::default(), &at(None, NAMES));
        assert_eq!((names(&rest), &*rest.inside, rest.notes.len()), (vec!["C".into(), "B".into(), "A".into()], "Everything else", 0));
        let apps = view(&moved, &world, Ask::default(), &at(Some(UNKNOWN), 0));
        assert_eq!((names(&apps), &*apps.inside, &*apps.whom), (vec!["one.exe".into(), "two.exe".into()], "Unknown", "by 2 apps"));
        let by_app = view(&moved, &world, Ask { by_app: true, received: true, ..Ask::default() }, &Step::default());
        assert_eq!(by_app.parts.iter().map(|part| part.bytes).sum::<u64>(), 2 * 136_500, "the same sum either way");
    }

    #[test]
    fn a_click_opens_what_it_says_and_back_leads_out() {
        let lines: Vec<_> = ["A", "B", "C", "D", "E", "F", "G"].map(|place| ("c:\\x\\one.exe", place, 0, 100)).into();
        let (moved, world) = (made(&lines), world());
        let mut page = Page::default();
        let look = |page: &mut Page| page.shown = Some(view(&moved, &world, Ask::default(), page.steps.last().unwrap_or(&Step::default())));
        look(&mut page);
        page.open(5);
        assert_eq!(page.steps, [at(None, 5)]);
        look(&mut page);
        page.open(1);
        assert_eq!(page.steps, [at(None, 5), at(Some("G"), 0)]);
        look(&mut page);
        // An app that is no longer known has no menu, and there is no such row.
        page.open(0);
        page.open(9);
        assert_eq!(page.steps.len(), 2);
    }

    #[test]
    fn it_says_since_when_and_what_is_missing() {
        let ask = |today, received| Ask { today, received, ..Ask::default() };
        let days = |back: u64| Some(NOW - back * 1440);
        assert_eq!(stretch(ask(false, false), days(9), NOW), "Sent in 7 days");
        assert_eq!(stretch(ask(false, false), days(7), NOW), "Sent in 7 days");
        assert_eq!(stretch(ask(false, true), days(3), NOW), format!("Received since {}", when::day(154_997, true)));
        assert_eq!(stretch(ask(true, false), days(3), NOW), "Sent today");
        for today in [true, false] {
            assert_eq!(stretch(ask(today, false), days(0), NOW), format!("Sent since {}", when::clock(NOW)));
        }
        // The first day began earlier, so only the second one can say what is missing.
        let moved = made(&[("c:\\x\\one.exe", "A", 1, 100), ("c:\\x\\one.exe", "A", 0, 100)]);
        let all = view(&moved, &world(), Ask::default(), &Step::default());
        assert!(all.notes.len() == 1 && all.notes[0].contains("more was sent, but Alefwall couldn't tell where to."), "{:?}", all.notes);
        let none = view(&Moved::default(), &world(), Ask::default(), &Step::default());
        assert_eq!((none.parts.len(), &*none.amount, none.notes.len()), (0, "Nothing yet", 0));
    }

    #[test]
    fn only_real_hosts_are_called_so() {
        for name in ["Amazon", "Cloudflare", "Hetzner Online", "Leaseweb USA", "The Constant Company"] {
            assert!(is_host(name), "{name}");
        }
        for name in ["Amazonas Net", "OVHcom", "Valve", UNKNOWN, ""] {
            assert!(!is_host(name), "{name}");
        }
    }

    #[test]
    fn every_part_can_be_seen_in_the_ring() {
        let shares = turns(&[(1_000_000_000, Some(0)), (1, Some(1)), (0, None)]);
        assert!(shares.iter().all(|share| *share > 0.01) && (shares.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        // Half and half: right is the first, left the second, and the middle is empty.
        let picture = ring(&[(1, Some(0)), (1, Some(2))], 100.0, 1.0).to_rgba8_premultiplied().unwrap();
        let of = |x: usize, y: usize| picture.as_slice()[y * 100 + x];
        assert_eq!((of(95, 50), of(5, 50), of(50, 50).a), (solid(SHADES[0], 1.0), solid(SHADES[2], 1.0), 0));
        // Nothing at all is a dim ring.
        assert_eq!(ring(&[], 100.0, 1.0).to_rgba8_premultiplied().unwrap().as_slice()[50 * 100 + 5], solid(0x2E2E33, 1.0));
    }

    #[test]
    fn it_is_read_once_a_minute_and_a_failure_keeps_the_last() {
        let (mut reader, mut asked) = (Reader::default(), 0);
        let mut look = |time: f64, works: bool| {
            let mut now = false;
            let seen = reader.read(time, || { now = true; works.then(Moved::default) }).is_some();
            asked += u32::from(now);
            (seen, asked)
        };
        assert_eq!(look(0.0, false), (false, 1));
        assert_eq!(look(1.0, true), (false, 1));
        assert_eq!(look(5.0, true), (true, 2));
        assert_eq!(look(64.0, true), (true, 2));
        assert_eq!(look(65.0, false), (true, 3));
    }
}

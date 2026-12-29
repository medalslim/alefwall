#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bars;
mod blocking;
mod book;
mod connections;
mod feed;
mod glass;
mod groups;
mod icons;
mod inward;
mod lanes;
mod list;
mod live;
mod mark;
mod motion;
mod my_data;
mod order;
mod page;
mod place;
mod proof;
mod ports;
mod report;
mod safety;
mod sample;
mod search;
mod show;
mod skip;
mod signs;
mod status;
mod strip;
mod traffic;
#[cfg(feature = "trial")]
mod trial;
mod visible;
mod web;
#[cfg(test)]
mod weigh;
mod when;

use std::{cell::{Cell, RefCell}, collections::HashSet, ops::Range, path::PathBuf, rc::Rc, sync::Arc, time::Duration};

use alefwall_core::{
    conflicts::{Conflict, Conflicts},
    groups::Group,
    signature::Paper,
};
use alefwall_guard::wire::Big;
use blocking::{Blocking, Told, Wish};
use book::{State, Vpn, World, toggle};
use connections::Connections;
use feed::{Feed, Health};
use glass::Rounded;
use safety::{Opening, Settings, locked};
use slint::{
    CloseRequestResponse, Color, ComponentHandle, Image, ModelRc, PlatformError,
    SharedString, Timer, TimerMode, VecModel,
};
use traffic::Traffic;
use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories};

slint::include_modules!();

/// Nothing can be dropped on the window. Being ready for it makes Windows load more of its own libraries.
fn backend() -> slint::BackendSelector {
    use slint::winit_030::winit::platform::windows::WindowAttributesExtWindows;
    slint::BackendSelector::new().with_winit_window_attributes_hook(|window| window.with_drag_and_drop(false))
}

fn main() -> Result<(), PlatformError> {
    // The same for libraries that are loaded later. The link setting covers the others.
    // SAFETY: only narrows where this program looks.
    let _ = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if std::env::args().nth(1).as_deref() == Some(live::READ_FILES) {
        live::read_for_window();
        return Ok(());
    }
    if std::env::args().nth(1).as_deref() == Some(live::READ_RULES) {
        live::read_rules_for_window();
        return Ok(());
    }
    if std::env::args().nth(1).as_deref() == Some(icons::READ_ICONS) {
        icons::read_for_window();
        return Ok(());
    }
    if std::env::args().nth(1).as_deref() == Some(show::SHOW) {
        show::run();
        return Ok(());
    }
    if std::env::args().nth(1).as_deref() == Some("--close") {
        place::close_other();
        return Ok(());
    }
    if let Some(what) = std::env::args().nth(1).filter(|what| [skip::LIST, skip::UNDO_ALL].contains(&what.as_str())) {
        #[cfg(feature = "trial")]
        let folder = PathBuf::from(std::env::var_os("ALEFWALL_TRIAL_DIR").unwrap_or_default());
        #[cfg(not(feature = "trial"))]
        let folder = safety::folder();
        skip::for_script(&what, &folder);
        return Ok(());
    }
    #[cfg(feature = "trial")]
    return trial::run();
    #[cfg(not(feature = "trial"))]
    launch(safety::folder())
}

#[cfg_attr(feature = "trial", allow(dead_code))]
fn launch(folder: PathBuf) -> Result<(), PlatformError> {
    // The demo is made up and says so. Everything else is this PC.
    let demo = std::env::args().any(|arg| arg.starts_with("--sample"));
    // The demo may lie beside the real window.
    let _only = if demo { None } else {
        match place::only() {
            Some(only) => Some(only),
            None => return Ok(()),
        }
    };
    let (opening, unfinished) = Opening::begin(&folder);
    safety::log_faults(folder.clone());
    let first = !demo && safety::first_time(&folder);
    let from = if demo { From::Sample } else { From::Here(live::Here::open(&folder, live::Service::find(&folder))) };
    let history = match &from {
        From::Here(here) => Some(here.history.clone()),
        _ => None,
    };
    backend().select()?;
    let (window, traffic) = prepare(&folder, unfinished, from)?;
    // It asks for the mode, so without the part that blocks there is nothing to ask.
    if first && window.get_guard_there() {
        welcome(&window);
        // It never comes back, also not after a crash.
        let _ = Settings::default().save(&folder);
    }
    safety::watch_self(folder.clone());

    // Software drawing cannot report its first frame. A window that has run for a
    // second has drawn it, because a drawing error ends the event loop.
    let opening = Rc::new(opening);
    let opened = opening.clone();
    Timer::single_shot(Duration::from_secs(1), move || opened.finished());

    let _beat = motion::start(&window, traffic);
    window.run()?;
    opening.finished();
    if let Some(history) = history {
        locked(&history).save();
    }
    let _ = Settings {
        bars: window.get_bars_kind(),
        order: window.get_order(),
        hide_verified: window.get_hide_verified(),
        list: window.get_listing(),
    }
    .save(&folder);
    Ok(())
}

/// The one screen for somebody who has never opened Alefwall.
fn welcome(window: &MainWindow) {
    window.set_welcome(true);
    window.global::<Theme>().set_asking(true);
}

fn end_welcome(window: &MainWindow) {
    window.set_welcome(false);
    window.global::<Theme>().set_asking(false);
}

/// Drawing is always done in software, the safest mode there is. After a start that
/// never finished, reading other programs' icons is left out as well.
fn prepare(
    folder: &std::path::Path,
    unfinished: bool,
    from: From,
) -> Result<(MainWindow, Shared), PlatformError> {
    let (settings, damaged) = Settings::load(folder);
    let lost = matches!(&from, From::Here(here) if here.damaged);
    let (window, traffic) = open(!unfinished, from, Some(folder))?;
    window.set_bars_kind(settings.bars);
    window.set_order(settings.order);
    window.set_hide_verified(settings.hide_verified);
    if settings.list {
        window.invoke_show_list(true);
    }
    if unfinished {
        window.set_notice("Alefwall didn't open properly last time, so app icons are off.".into());
        safety::note(
            folder,
            "The last start did not finish, so this one left out app icons.",
        );
    } else if damaged {
        window.set_notice("Your settings couldn't be read, so the defaults are used.".into());
        safety::note(
            folder,
            "The settings could not be read. A copy is in settings-damaged.txt.",
        );
    } else if lost {
        window.set_notice("Your history couldn't be read, so it starts again.".into());
        safety::note(folder, "The history could not be read. A copy is in history.damaged.");
    }
    window.invoke_refresh();

    let folder = folder.to_owned();
    place::restore(window.window(), &folder);
    let weak = window.as_weak();
    window.window().on_close_requested(move || {
        if let Some(window) = weak.upgrade() {
            place::save(window.window(), &folder);
        }
        safety::must_close_soon(folder.clone());
        CloseRequestResponse::HideWindow
    });
    Ok((window, traffic))
}

/// Which of the apps in the list are on screen.
fn in_view(window: &MainWindow, traffic: &Traffic) -> Range<usize> {
    traffic.in_view(-window.get_scrolled(), window.get_list_seen())
}

/// Where the numbers come from.
enum From {
    /// This PC.
    #[cfg_attr(feature = "trial", allow(dead_code))]
    Here(live::Here),
    Sample,
    #[cfg(feature = "trial")]
    Pretend(Vpn, bool),
    /// This many made-up apps, busy all the time.
    #[cfg(feature = "trial")]
    Storm(u32),
}

/// Shows the most serious problem, or none, and how the VPN is doing.
fn show_vpn(window: &MainWindow, conflicts: &Conflicts, state: &State, world: &World) {
    let showing = conflicts.showing();
    let problem = showing.map(Conflict::card).map(|card| Problem {
        title: card.title.into(),
        sentence: card.sentence.into(),
        // The real window only watches, so it offers nothing it cannot do.
        main: if world.live.as_ref().is_some_and(|live| !live.vpn_known) { "" } else { card.main }.into(),
        later: if world.live.is_some() { "OK" } else { card.later }.into(),
    });
    window.set_problem(problem.unwrap_or_default());
    let theme = window.global::<Theme>();
    let (grey, blue) = (theme.get_soft(), theme.get_around());
    let (amber, red) = (theme.get_look(), theme.get_blocked());
    let skipping = match world.skipping_vpn(state) {
        _ if world.live.as_ref().is_some_and(|live| !live.vpn_known) => ("Used for your internet".into(), grey),
        0 if world.live.is_some() => ("None set to skip it".into(), grey),
        0 => ("All apps use it".into(), grey),
        1 => ("1 app around it".into(), blue),
        more => (format!("{more} apps around it"), blue),
    };
    let still = |text: &str, ink: Color| (text.to_string(), ink);
    let vpn = match (&world.live, showing) {
        (Some(live), _) => live.vpn,
        (_, Some(Conflict::VpnBlocking)) => Vpn::Connecting,
        (_, Some(Conflict::VpnOff)) => Vpn::Off,
        _ => Vpn::On,
    };
    let (shield, name, (note, _)) = match vpn {
        _ if state.blocked.contains(sample::MULLVAD) => {
            let note = still("Internet may stop", red);
            (Shield::Blocked, "VPN blocked", note)
        }
        Vpn::Connecting => (Shield::Look, "VPN", still("Reconnecting", amber)),
        Vpn::Blocking => (Shield::Look, "VPN", still("Blocking the internet", amber)),
        Vpn::Off => (Shield::Off, "VPN off", still("Not in use", grey)),
        Vpn::Missing => (Shield::Off, "No VPN found", still("Normal connection", grey)),
        Vpn::Unknown => (Shield::Off, "VPN", still("Can't tell", grey)),
        Vpn::On => (Shield::On, "VPN on", skipping),
        Vpn::Part => (Shield::On, "VPN on", still("For some traffic", grey)),
    };
    window.set_vpn(shield);
    window.set_vpn_name(name.into());
    window.set_vpn_note(note.into());
    // The same in one short sentence, for the corner.
    let two = world.live.as_ref().is_some_and(|live| live.two_vpns);
    let around = world.skipping_vpn(state);
    let (line, ink) = match vpn {
        _ if state.blocked.contains(sample::MULLVAD) => ("VPN blocked. Your internet may stop.".into(), red),
        Vpn::Connecting => ("Your VPN is reconnecting.".into(), amber),
        Vpn::Blocking => ("Your VPN blocks the internet.".into(), amber),
        _ if two => ("Two VPNs are on.".into(), amber),
        Vpn::Off => ("VPN off.".into(), grey),
        Vpn::Missing => ("No VPN found.".into(), grey),
        Vpn::Unknown => ("Can't tell about a VPN.".into(), grey),
        Vpn::Part => ("VPN on for some traffic.".into(), grey),
        Vpn::On if around == 0 || world.live.as_ref().is_some_and(|live| !live.vpn_known) => ("VPN on.".into(), grey),
        Vpn::On if around == 1 => ("VPN on, 1 app around it.".into(), grey),
        Vpn::On => (format!("VPN on, {around} apps around it."), grey),
    };
    window.set_vpn_warns(ink != grey);
    window.set_vpn_line(line.into());
    window.set_vpn_line_ink(ink);
}

/// The menu, the main part and the details, as laid out in main.slint.
fn panels(w: f32, h: f32, margin: f32, menu: f32, details: f32) -> Vec<Rounded> {
    let main = 2.0 * margin + menu;
    let end = w - margin - if details > 0.0 { details + margin } else { 0.0 };
    let mut across = vec![(margin, menu), (main, end - main)];
    if details > 0.0 {
        across.push((end + margin, details));
    }
    let panel = |(x, w)| Rounded { x, y: margin, w, h: h - 2.0 * margin, r: 22.0 };
    across.into_iter().map(panel).collect()
}

// Microseconds spent on the backdrop, for the test build.
#[cfg(feature = "trial")]
thread_local! { static GLASS_TIME: std::cell::Cell<u128> = const { std::cell::Cell::new(0) }; }

fn draw_backdrop(size: (f32, f32), panels: &[Rounded], region: (f32, f32, f32, f32), detail: (f32, f32)) -> Image {
    #[cfg(feature = "trial")]
    let start = std::time::Instant::now();
    let picture = Image::from_rgb8(glass::backdrop(size, panels, region, detail));
    #[cfg(feature = "trial")]
    GLASS_TIME.set(GLASS_TIME.get() + start.elapsed().as_micros());
    picture
}

/// From where to where a part of the backdrop goes: all that open details can change is in
/// the second. A narrow window has no room for them beside the list, and only one part.
fn side(part: i32, w: f32, margin: f32, scale: f32) -> (f32, f32) {
    // Beside the details is their shadow. On whole pixels of the picture.
    let detail = scale / 2.0;
    let cut = if w < 1160.0 { w } else { ((w - 340.0 - 2.0 * margin - 48.0) * detail).floor() / detail };
    if part == 0 { (0.0, cut) } else { (cut, w) }
}

fn draw_glass(window: &MainWindow, traffic: &Shared) {
    let glass = window.global::<Glass>();
    glass.on_backdrop(|part, w, h, margin, menu, details, scale| {
        // An eighth of the rows saves megabytes, and nobody can see it: the edges come in full.
        let detail = (scale, scale / 8.0);
        let panels = panels(w, h, margin, menu, details);
        let (from, to) = side(part, w, margin, scale);
        let picture = if to > from { draw_backdrop((w, h), &panels, (from, 0.0, to - from, h), detail) } else { Image::default() };
        Edge { x: from, y: 0.0, width: to - from, height: h, picture }
    });
    glass.on_edges(|part, w, h, margin, menu, details, scale| {
        let (from, to) = side(part, w, margin, scale);
        if to <= from {
            return ModelRc::default();
        }
        let panels = panels(w, h, margin, menu, details);
        // The corners with what lies beside them, then the straight edges between them.
        let (round, band) = (24.0, margin + 24.0);
        let mut parts = Vec::new();
        let mut add = |x: f32, y: f32, end: f32, high: f32| {
            let (x, end) = (x.max(from), end.min(to));
            if end > x {
                parts.push((x, y, end - x, high));
            }
        };
        let mut begin = 0.0;
        for (at, p) in panels.iter().enumerate() {
            let (left, right) = (p.x + round, p.x + p.w - round);
            let beside = panels.get(at + 1).map_or(w, |next| next.x + round);
            for y in [0.0, h - band] {
                add(begin, y, left, band);
                add(right, y, beside, band);
            }
            add(left, p.y - 4.0, right, 12.0);
            add(left, p.y + p.h - 8.0, right, margin + 8.0);
            begin = beside;
        }
        for p in &panels {
            for x in [p.x, p.x + p.w].into_iter().filter(|x| (from..to).contains(x)) {
                parts.push((x - 4.0, band, 8.0, h - 2.0 * band));
            }
        }
        let edge = |(x, y, w2, h2): (f32, f32, f32, f32)| {
            // On whole screen pixels.
            let snap = |v: f32| (v * scale).round() / scale;
            let (x, y, right, foot) = (snap(x), snap(y), snap(x + w2), snap(y + h2));
            let region = (x, y, right - x, foot - y);
            let picture = draw_backdrop((w, h), &panels, region, (scale, scale));
            Edge { x, y, width: region.2, height: region.3, picture }
        };
        ModelRc::new(VecModel::from(parts.into_iter().map(edge).collect::<Vec<_>>()))
    });
    glass.on_pane(signs::pane);
    glass.on_switch(signs::switch);
    glass.on_sign(|name, side| signs::sign(&name, side));
    let t = traffic.clone();
    glass.on_still_turn(move |app| t.borrow().turns(app as usize).0);
    let t = traffic.clone();
    glass.on_light_turn(move |app| t.borrow().turns(app as usize).1);
    let t = traffic.clone();
    glass.on_still(move |app, _, w, s| t.borrow().still(app as usize, w, s));
    let t = traffic.clone();
    glass.on_level(move |app, up, _| t.borrow().level(app as usize, up) as f32 / glass::LEVELS as f32);
    let t = traffic.clone();
    glass.on_open(move |app, _| t.borrow().open(app as usize));
    let t = traffic.clone();
    glass.on_lights(move |app, up, _, x, y, w, top, bottom, s| {
        let at = |v: f32| (v * s).round() as i32;
        let place = lanes::Place { x: at(x), y: at(y), long: at(x + w) - at(x), list: (at(top), at(bottom)) };
        lanes::place(app as usize, up, place);
        t.borrow().picture(app as usize, up, place.long, s).unwrap_or_default()
    });
    let t = traffic.clone();
    glass.on_busy(move |app, _| t.borrow().busy(app as usize));
    let t = traffic.clone();
    glass.on_attempt(move |app, _, w, s| t.borrow().attempt(app as usize, w, s));
}

type Shared = Rc<RefCell<Traffic>>;

/// What the person has chosen, and how it was before the last change.
#[derive(Default)]
struct Choices {
    now: State,
    before: Option<State>,
    /// What the guard is asked for Undo, if the last change was about blocking.
    back: Option<Wish>,
    /// Takes the message away after a while.
    fade: Timer,
}

impl Choices {
    /// Follows rows whose key has changed, also in what can be undone.
    fn carry(&mut self, renamed: &[(String, String)]) -> bool {
        if let Some(before) = &mut self.before {
            before.carry(renamed);
        }
        self.now.carry(renamed)
    }

    /// Makes a change and offers to undo it.
    fn change(&mut self, window: &MainWindow, text: String, to: State) {
        self.before = Some(std::mem::replace(&mut self.now, to));
        self.back = None;
        self.show(window, text, true);
    }

    /// What the guard did, or why not.
    fn say(&mut self, window: &MainWindow, text: String, back: Option<Wish>) {
        self.before = None;
        let undo = back.is_some();
        self.back = back;
        self.show(window, text, undo);
    }

    fn show(&mut self, window: &MainWindow, text: String, undo: bool) {
        window.set_toast_undo(undo);
        window.set_toast(text.into());
        let weak = window.as_weak();
        self.fade.start(TimerMode::SingleShot, Duration::from_secs(8), move || {
            if let Some(window) = weak.upgrade().filter(|window| window.get_toast_undo() == undo) {
                window.set_toast("".into());
            }
        });
    }
}

/// Creates the window. It redraws only when something in it changes.
/// Without a folder, or in the demo, it remembers nothing.
fn open(with_icons: bool, from: From, folder: Option<&std::path::Path>) -> Result<(MainWindow, Shared), PlatformError> {
    let window = MainWindow::new()?;
    let rows = Rc::new(VecModel::<Item>::default());
    window.set_items(ModelRc::from(rows.clone()));
    let names = Group::ALL.map(|group| SharedString::from(group.name()));
    window.set_group_names(ModelRc::new(VecModel::from(names.to_vec())));

    let weak = window.as_weak();
    let ask = icons::reader(move |app, size, pixels| {
        // Fails only when the window is already closed; then nobody needs it.
        let _ = weak.upgrade_in_event_loop(move |window| {
            let tile = glass::tile(&pixels, window.window().scale_factor());
            window.invoke_icon_loaded(app.into(), size as i32, tile);
        });
    });
    let cache = Rc::new(RefCell::new(icons::Cache::default()));
    let mine = cache.clone();
    let window2 = window.as_weak();
    window.global::<Glass>().on_icon(move |app, size, _| {
        let find = |size: f32| {
            let size = size.round() as u32;
            let (icon, missing) = mine.borrow_mut().get(&app, size);
            if missing && with_icons {
                let _ = ask.send((app.to_string(), size));
            }
            icon.unwrap_or_default()
        };
        // The details panel's larger one is read along with a row's, so that it is there
        // when the panel opens.
        let scale = window2.upgrade().map_or(1.0, |w| w.window().scale_factor());
        if (20.0 * scale..30.0 * scale).contains(&size) {
            find(48.0 * 0.7 * scale);
        }
        find(size)
    });

    window.set_live(!matches!(from, From::Sample));
    let folder = folder.filter(|_| !matches!(from, From::Sample)).map(std::path::Path::to_owned);
    let kept = folder.as_deref().map(groups::Kept::load).unwrap_or_default();
    let searched = Rc::new(Cell::new(kept.searched));
    let folded = Rc::new(RefCell::new(kept.folded));
    let mut state = State { moved: kept.moved, hidden: kept.hidden, ..State::default() };
    let mut history = None;
    let (mut service, mut fine) = (None, None);
    let told = News::default();
    #[cfg(not(feature = "trial"))]
    let team = if window.get_live() { blocking::find() } else { None };
    #[cfg(feature = "trial")]
    let team = if window.get_live() { blocking::practice() } else { None };
    let devices = inward::Devices::new(team.clone());
    let blocking = team.map(|team| {
        let (weak, told) = (window.as_weak(), told.clone());
        Blocking::start(team, move |news| {
            locked(&told).extend(news);
            let _ = weak.upgrade_in_event_loop(|window| window.invoke_guard_spoke());
        })
    });
    let counting = live::Counting::default();
    window.set_can_count(live::can_start());
    let (first, feed) = match from {
        From::Here(mut here) => {
            here.blocking = blocking.clone();
            (history, service, fine) = (Some(here.history.clone()), here.service.clone(), Some(here.fine.clone()));
            window.set_keep(locked(&here.history).keep() as i32);
            let counting = counting.clone();
            let first = Arc::new(World { live: Some(book::Live::default()), ..World::default() });
            // Made on its own thread, so that the window never waits for Windows.
            let (mut source, mut here) = (None, Some(here));
            let look = move || {
                if let Some(here) = here.take() {
                    source = Some(live::source(here, counting.clone()));
                }
                source.as_mut().expect("made just now")()
            };
            (first.clone(), Feed::start(first, live::pause, look))
        }
        From::Sample => {
            state = sample::state();
            (sample::first(), Feed::start(sample::first(), sample::pause, sample::source()))
        }
        #[cfg(feature = "trial")]
        From::Storm(apps) => {
            let mut storm = live::storm::Storm::new(apps, folder.as_deref().expect("a folder")).pace(trial::number("ALEFWALL_TRIAL_MINUTE").unwrap_or(1), trial::number("ALEFWALL_TRIAL_CHANGE").unwrap_or(0));
            let first = Arc::new(storm.look());
            (first.clone(), Feed::start(first, sample::pause, move || Arc::new(storm.look())))
        }
        #[cfg(feature = "trial")]
        From::Pretend(vpn, counting) => {
            let mut first = if std::env::var("ALEFWALL_TRIAL_LIVE").as_deref() == Ok("new") { live::first_look() } else { live::pretend(vpn, counting) };
            if let Some(live) = &mut first.live {
                live.two_vpns = std::env::var_os("ALEFWALL_TRIAL_TWO").is_some();
            }
            let first = Arc::new(first);
            let (mut again, mut turn) = (first.clone(), 0);
            let written = || std::fs::metadata(live::firewall_file()?).ok()?.modified().ok();
            let mut last = written();
            let look = move || {
                turn += 1;
                if written() != last {
                    last = written();
                    again = Arc::new(live::pretend(vpn, counting));
                }
                Arc::new(trial::other_amounts(&again, turn))
            };
            (first, Feed::start(Arc::default(), || std::time::Duration::from_secs(1), look))
        }
    };
    let skips = skip::Skips::open(folder.as_deref());
    let past = history.clone().unwrap_or_else(|| bars::made_up(&first));
    // The sample keeps what is known only until it closes.
    let fine: live::notes::SharedFine = fine.unwrap_or_default();
    let apps = Rc::new(RefCell::new(page::Page::new(rows, Some(past), Some(fine.clone()), skips.clone())));
    let traffic = Rc::new(RefCell::new(Traffic::new(first, feed)));
    draw_glass(&window, &traffic);
    window.global::<Theme>().set_motion(visible::animations_on());

    // Sample problems show only when asked for, one after another.
    let conflicts = Rc::new(RefCell::new(Conflicts::default()));
    if std::env::args().any(|arg| arg == "--sample-conflicts") {
        conflicts.borrow_mut().update(&sample::CONFLICTS);
    }
    let choices = Rc::new(RefCell::new(Choices { now: state, ..Choices::default() }));

    let remember = {
        let (choices, folded, searched, folder) = (choices.clone(), folded.clone(), searched.clone(), folder.clone());
        move || {
            if let Some(folder) = &folder {
                let State { moved, hidden, .. } = choices.borrow().now.clone();
                let kept = groups::Kept { folded: folded.borrow().clone(), moved, hidden, searched: searched.get() };
                // If it cannot be saved, it still holds until the window closes.
                let _ = kept.save(folder);
            }
        }
    };
    let words = {
        let (weak, counting) = (window.as_weak(), counting.clone());
        move || {
            if let Some(window) = weak.upgrade() {
                window.set_count_note(counting.words().into());
                window.set_count_on(counting.is_on());
            }
        }
    };
    window.on_count_words(words.clone());
    let health = move || service.as_ref().map_or(live::Health::None, live::Service::health);
    #[cfg(feature = "trial")]
    let health = trial::health(health);

    // The icon near the clock comes with the service.
    let tray = std::env::current_exe().ok().and_then(|exe| alefwall_tray::file(exe.parent()?));
    window.set_has_tray(tray.is_some());
    let look = {
        let (window, tray) = (window.as_weak(), tray.clone());
        move || {
            let (Some(window), Some(tray)) = (window.upgrade(), &tray) else { return };
            window.set_tray_on(alefwall_tray::is_there(tray));
            window.set_tray_starts(alefwall_tray::start::is_on(tray));
        }
    };
    look();
    let (window2, shown) = (window.as_weak(), tray.clone());
    window.on_show_tray(move |on| {
        let (Some(window), Some(tray)) = (window2.upgrade(), &shown) else { return };
        if on { alefwall_tray::show(tray); } else { alefwall_tray::close(tray); }
        // It needs a moment to come or go.
        window.set_tray_on(on);
    });
    window.on_start_tray({
        let look = look.clone();
        move |on| {
            tray.as_deref().inspect(|tray| _ = alefwall_tray::start::set(tray, on));
            look();
        }
    });
    window.on_look_at_tray(look);

    let (connections, page) = (Connections::new(&window), ports::Page::new(&window, fine, devices.clone()));
    let data = my_data::Page::new(&window);
    let (weak, list, ports, tubes) = (window.as_weak(), connections.clone(), page.clone(), traffic.clone());
    let tidy = [Timer::default(), Timer::default(), Timer::default()];
    window.on_turned(move || {
        let Some(window) = weak.upgrade() else { return };
        // Only what is on screen keeps its words and pictures.
        let (view, listing) = (window.get_view(), window.get_listing());
        if view != 1 {
            ports.borrow_mut().leave();
        }
        if view != 0 || !listing {
            list.borrow().leave();
        }
        if view != 0 || listing {
            tubes.borrow().leave();
        }
        signs::forget();
        // The page before is gone once the new one is drawn, and some of it a little later.
        for (timer, wait) in tidy.iter().zip([40, 300, 1_000]) {
            timer.start(TimerMode::SingleShot, Duration::from_millis(wait), safety::give_back);
        }
    });
    let weak = window.as_weak();
    let refresh = {
        let (connections, page, data) = (connections.clone(), page.clone(), data.clone());
        let (words, counting) = (words.clone(), counting.clone());
        let (choices, conflicts) = (choices.clone(), conflicts.clone());
        let (traffic, folded, blocking) = (traffic.clone(), folded.clone(), blocking.clone());
        let (save, apps, devices) = (remember.clone(), apps.clone(), devices.clone());
        move || {
            let Some(window) = weak.upgrade() else { return };
            #[cfg(feature = "trial")]
            let _part = trial::Part::of("new data");
            let renamed = traffic.borrow().world();
            if choices.borrow_mut().carry(&renamed.renamed) {
                save();
            }
            if let Some(blocking) = &blocking {
                show_guard(&window, &blocking.seen(), &traffic.borrow().world(), &mut choices.borrow_mut().now);
            }
            let state = choices.borrow().now.clone();
            words();
            window.set_service_note(health().words().into());
            #[cfg(feature = "trial")]
            let conflicts = trial::conflicts(&conflicts);
            let world = traffic.borrow().world();
            if let Some(live) = &world.live {
                conflicts.borrow_mut().update(match live.vpn {
                    Vpn::Off if live.vpn_went_off => &[Conflict::VpnOff],
                    Vpn::Blocking => &[Conflict::VpnBlocking],
                    _ => &[],
                });
            }
            let (feed, guard) = (traffic.borrow().health(), blocking.as_ref().map(Blocking::seen));
            match feed {
                Health::Fine => {
                    let blocking = guard.as_ref().map_or(String::new(), blocking::Seen::trouble);
                    window.set_trouble(if blocking.is_empty() { health().trouble().into() } else { slint::SharedString::from(blocking) });
                }
                Health::Shaky => window.set_trouble("Something went wrong for a moment. Alefwall carried on.".into()),
                Health::Stopped => {
                    // Nobody reads its numbers any more.
                    counting.stop();
                    window.set_trouble("Alefwall can't look at your PC right now, so this list is old. Close it and open it again.".into());
                }
            }
            show_vpn(&window, &conflicts.borrow(), &state, &world);
            window.set_vpn_opens(world.live.as_ref().is_some_and(|live| live.vpn_known));
            window.set_skips_other(world.live.as_ref().is_some_and(|live| live.vpn.carries() && !live.vpn_known));
            if window.get_view() == 2 {
                window.set_stopped_devices(devices.words().into());
            }
            if window.get_view() == 1 {
                page.borrow_mut().show(&window, &world);
            } else if window.get_view() == 3 {
                data.borrow_mut().show(&window, &world, health());
            } else if window.get_listing() {
                connections.borrow_mut().show(&window, &world);
            } else {
                let unread = world.live.as_ref().map_or(Default::default(), |live| live.unread);
                let about = page::About {
                    trouble: status::trouble(feed, health(), guard.as_ref(), unread),
                    checking: health() == live::Health::Asking,
                    guarding: guard.map_or(Default::default(), |guard| guard.guarding),
                    vpn: conflicts.borrow().showing().is_some(),
                };
                apps.borrow_mut().fill(&window, &state, &folded.borrow(), &traffic, &world, about);
            }
        }
    };
    refresh();
    window.on_refresh(refresh.clone());
    page::answer(&window, &apps, &traffic, history.clone(), refresh.clone());
    let saying = connections.clone();
    skip::answer(&window, &skips, &traffic, move |window, words| saying.borrow().say(window, words));
    let seen = traffic.clone();
    window.on_open_vpn(move || {
        if seen.borrow().world().live.is_some() {
            open_vpn();
        }
    });
    let chosen = choices.clone();
    let group = move |world: &World, app| world.group(app, &chosen.borrow().now).name();
    connections::answer(&window, &connections, &traffic, group, refresh.clone());
    my_data::answer(&window, &data, &traffic, refresh.clone());
    let (seen, mine, state) = (traffic.clone(), skips.clone(), choices.clone());
    window.on_app_choices(move |app| {
        let world = seen.borrow().world();
        let Some(app) = world.apps.get(app as usize) else { return Default::default() };
        let (skip, why) = page::skip(app, &world, &mine);
        let now = &state.borrow().now;
        let cannot = if world.live.is_some() { cannot(app) } else { "" };
        AppRow { skip, skip_why: why.into(), search: app.search_note().into(), cannot: cannot.into(), blocked: now.blocks(app), chosen: now.holds(app), marked: now.marked.contains(&app.key), ..Default::default() }
    });
    ports::answer(&window, &page, &connections, &traffic, refresh.clone());
    let saying = connections.clone();
    inward::answer(&window, &devices, move || page.borrow().file(), move |window, words| saying.borrow().say(window, words));
    let chosen = choices.clone();
    connections::answer_save(&window, &connections, &traffic, move || chosen.borrow().now.clone());

    let (again, save) = (refresh.clone(), remember.clone());
    window.on_fold(move |group| {
        let Some(&group) = Group::ALL.get(group as usize) else { return };
        let mut folded = folded.borrow_mut();
        let _ = folded.insert(group) || !folded.remove(&group);
        drop(folded);
        save();
        again();
    });
    let (window2, state, again, save, seen) = (window.as_weak(), choices.clone(), refresh.clone(), remember.clone(), traffic.clone());
    window.on_move_current(move |group| {
        let (Some(window), Some(&group)) = (window2.upgrade(), Group::ALL.get(group as usize)) else { return };
        let world = seen.borrow().world();
        let Some(app) = usize::try_from(window.get_open()).ok().and_then(|open| world.apps.get(open)) else { return };
        let mut choices = state.borrow_mut();
        let mut to = choices.now.clone();
        if app.group == group {
            to.moved.remove(&app.key);
        } else {
            to.moved.insert(app.key.clone(), group);
        }
        if to != choices.now {
            choices.change(&window, format!("{} is in {} now", app.name, group.name()), to);
        }
        drop(choices);
        save();
        again();
    });

    let (weak, again) = (window.as_weak(), refresh.clone());
    let seen = traffic.clone();
    window.on_problem_answered(move |main| {
        let showing = conflicts.borrow().showing();
        if main && seen.borrow().world().live.is_some() {
            open_vpn();
        }
        if let Some(showing) = showing {
            conflicts.borrow_mut().set_aside(showing);
        }
        again();
    });

    let block = {
        let (choices, again, traffic) = (choices.clone(), refresh.clone(), traffic.clone());
        move |window: &MainWindow, key: &str| {
            let world = traffic.borrow().world();
            // In the real window only the guard blocks.
            if world.live.is_some() {
                return;
            }
            let Some(app) = world.apps.iter().find(|app| app.key == key) else { return };
            let mut choices = choices.borrow_mut();
            let mut to = choices.now.clone();
            let what = if toggle(&mut to.blocked, key) { "blocked" } else { "allowed" };
            choices.change(window, format!("{} {what}", app.name), to);
            drop(choices);
            again();
        }
    };
    let (window2, choose, state, seen) = (weak.clone(), block.clone(), choices.clone(), traffic.clone());
    let (guard, essential) = (blocking.clone(), alefwall_guard::essential());
    // What the question is about is settled at the click, so a new list can't change it.
    let to_block = Rc::new(RefCell::new(None));
    if let Some(guard) = guard.clone() {
        let to_block = to_block.clone();
        window.on_block_answered(move |on| {
            if let Some((name, files)) = to_block.take() {
                guard.wish(if on { Wish::BlockAndTurnOn { name, files } } else { Wish::Block { name, files } });
            }
        });
    }
    window.on_flip(move |app| {
        let world = seen.borrow().world();
        let at = usize::try_from(app).unwrap_or(usize::MAX);
        let (Some(window), Some(app)) = (window2.upgrade(), world.apps.get(at)) else { return };
        if let Some(guard) = &guard {
            let essential = essential.as_ref();
            return match blocking::switch(&app.path, essential) {
                Ok(_) if state.borrow().now.holds(app) => guard.wish(Wish::Allow { name: app.name.clone(), files: files_of(&world, at) }),
                Ok(_) => {
                    let (name, files) = (app.name.clone(), files_of(&world, at));
                    if !guard.seen().can_turn_on() {
                        return guard.wish(Wish::Block { name, files });
                    }
                    let twice = guard.seen().status().is_some_and(|status| status.always_asks);
                    window.set_block_text(blocking::about_turning_on(&name, state.borrow().now.marked.len(), twice).into());
                    // A long name wouldn't fit on the button, and the words above say it.
                    window.set_block_name(if name.chars().count() > 20 { "it".into() } else { name.as_str().into() });
                    to_block.replace(Some((name, files)));
                    window.set_block_asking(true);
                    window.global::<Theme>().set_asking(true);
                }
                Err(why) => state.borrow_mut().say(&window, why.trim_end_matches('.').into(), None),
            };
        }
        if app.key == sample::MULLVAD && !state.borrow().now.blocks(app) {
            window.global::<Theme>().set_asking(true);
        } else {
            choose(&window, &app.key);
        }
    });
    let window2 = weak.clone();
    window.on_block_vpn(move || {
        let Some(window) = window2.upgrade() else { return };
        window.global::<Theme>().set_asking(false);
        block(&window, sample::MULLVAD);
    });
    let (window2, state, again) = (weak.clone(), choices.clone(), refresh.clone());
    let (save, guard) = (remember.clone(), blocking.clone());
    window.on_undo(move || {
        let Some(window) = window2.upgrade() else { return };
        let mut state = state.borrow_mut();
        if let (Some(wish), Some(guard)) = (state.back.take(), &guard) {
            window.set_toast("".into());
            return guard.wish(wish);
        }
        if let Some(before) = state.before.take() {
            state.now = before;
        }
        drop(state);
        window.set_toast("".into());
        save();
        again();
    });
    if let Some(blocking) = blocking.clone() {
        answer_guard(&window, &blocking, told, &choices, refresh.clone());
    }
    // What to search for is settled at the click, so a new list can't change it.
    let asked = searched.clone();
    let ready = Rc::new(RefCell::new(String::new()));
    let go = search_now(&window, &connections);
    let (start, wanted, saying) = (go.clone(), ready.clone(), connections.clone());
    let ask = move |window: &MainWindow, words: String, note: &str| {
        if words.is_empty() {
            saying.borrow().say(window, "There is no name to search for");
        } else if asked.get() {
            start(words);
        } else {
            window.set_search_note(note.into());
            *wanted.borrow_mut() = words;
            window.set_search_asking(true);
            window.global::<Theme>().set_asking(true);
        }
    };
    let (window2, search) = (window.as_weak(), ask.clone());
    window.on_search_words(move |words| {
        if let Some(window) = window2.upgrade() {
            search(&window, words.into(), "This opens Google in your browser. Google sees the file name.");
        }
    });
    let (window2, seen) = (window.as_weak(), traffic.clone());
    window.on_search_web(move |app| {
        let world = seen.borrow().world();
        let (Some(window), Some(app)) = (window2.upgrade(), usize::try_from(app).ok().and_then(|app| world.apps.get(app))) else { return };
        ask(&window, search::words(&app.program, &app.signature), app.search_note());
    });
    let save = remember.clone();
    window.on_search_anyway(move || {
        searched.set(true);
        save();
        go(ready.take());
    });
    // What the buttons open is settled when the panel opens, with what it says.
    let shown: Rc<RefCell<(Option<Arc<Paper>>, String)>> = Rc::default();
    let (window2, seen, now) = (window.as_weak(), traffic.clone(), shown.clone());
    window.on_ask_proof(move |app| {
        let world = seen.borrow().world();
        let (Some(window), Some(app)) = (window2.upgrade(), usize::try_from(app).ok().and_then(|app| world.apps.get(app))) else { return };
        *now.borrow_mut() = (app.paper.clone(), proof::path(app).into());
        window.set_proof(proof::proof(app));
    });
    let (saying, window2) = (connections.clone(), window.as_weak());
    window.on_show_proof(move |certificate| {
        let shown = shown.borrow();
        let opened = if certificate { shown.0.as_deref().and_then(show::certificate) } else { show::folder(&shown.1) };
        if let (None, Some(window)) = (opened, window2.upgrade()) {
            saying.borrow().say(&window, "Windows couldn't open that");
        }
    });
    let (again, names) = (refresh.clone(), traffic.clone());
    window.on_hide_current(move || {
        let Some(window) = weak.upgrade() else { return };
        let world = names.borrow().world();
        let Some(app) = usize::try_from(window.get_open()).ok().and_then(|open| world.apps.get(open)) else { return };
        let mut choices = choices.borrow_mut();
        let mut to = choices.now.clone();
        let hidden = toggle(&mut to.hidden, &app.key);
        let what = match (hidden, to.blocks(app)) {
            (true, _) if world.live.is_some() => "hidden",
            (false, _) => "is back in the list",
            (true, true) => "hidden, still blocked",
            (true, false) => "hidden, still allowed",
        };
        choices.change(&window, format!("{} {what}", app.name), to);
        drop(choices);
        remember();
        window.set_open(-1);
        again();
    });
    window.on_count_data(move |on| {
        if on { counting.start() } else { counting.stop() }
        words();
    });
    let (window2, keeper) = (window.as_weak(), history.clone());
    window.on_keep_for(move |days| {
        let (Some(window), Some(kept)) = (window2.upgrade(), &keeper) else { return };
        locked(kept).set_keep(days as u32);
        window.set_keep(locked(kept).keep() as i32);
        window.invoke_refresh();
    });
    let (window2, guard) = (window.as_weak(), blocking.clone());
    window.on_delete_history(move || {
        if let Some(guard) = &guard {
            guard.wish(Wish::Simple(alefwall_guard::wire::Order::ForgetStopped));
        }
        let gone = history.as_ref().is_none_or(|kept| locked(kept).delete());
        if let Some(folder) = folder.as_ref().filter(|_| gone) {
            live::makers::forget(folder);
            safety::forget_log(folder);
        }
        if gone {
            apps.borrow_mut().forget();
            my_data::read_again();
        }
        if let Some(window) = window2.upgrade() {
            let words = if gone { "Deleted" } else { "Couldn't delete it. Try again." };
            window.set_history_note(words.into());
        }
    });
    let window2 = window.as_weak();
    window.on_icon_loaded(move |app, size, icon| {
        cache.borrow_mut().store(&app, size as u32, icon);
        if let Some(window) = window2.upgrade() {
            let glass = window.global::<Glass>();
            glass.set_icons_read(glass.get_icons_read().wrapping_add(1));
        }
    });
    Ok((window, traffic))
}

/// If it can't be opened, nothing is lost: it has its own icon.
#[cfg(not(any(test, feature = "trial")))]
fn open_vpn() {
    if let Some(app) = alefwall_tray::mullvad::app() {
        let _ = std::process::Command::new(app).spawn();
    }
}

/// A test never opens the real one.
#[cfg(any(test, feature = "trial"))]
fn open_vpn() {}
/// What came of the wishes, for the thread that draws.
type News = Arc<std::sync::Mutex<Vec<Told>>>;

/// For the middle of a sentence.
fn ago(minutes: u64, world: &World) -> String {
    let words = when::ago(world.minute.saturating_sub(minutes), world.minute);
    words.replace("Just now", "just now").replace("Yesterday", "yesterday")
}

/// The state in the corner and in Settings, and which apps are blocked. Only what the guard said.
fn show_guard(window: &MainWindow, seen: &blocking::Seen, world: &World, state: &mut State) {
    let guarding = seen.guarding;
    window.set_guard_there(true);
    window.set_guard_title(guarding.title().into());
    window.set_guard_note(guarding.fact().into());
    window.set_guard_button(guarding.button().map_or("", |button| button.words()).into());
    match guarding.asks() {
        Some(left) => {
            // Whatever else is open gives way: this one has an end.
            if !window.get_confirming() {
                window.invoke_close_question();
            }
            window.set_confirm_text(blocking::about_confirming(left).into());
            window.set_confirming(true);
            window.global::<Theme>().set_asking(true);
        }
        None if window.get_confirming() => window.invoke_close_question(),
        None => {}
    }
    window.set_guard_wait(guarding.wait().unwrap_or_default().into());
    window.set_guard_stoppable(guarding.off().is_some());
    window.set_guard_light(guarding.light() as i32);
    window.set_guard_answers(seen.status().is_some());
    window.set_guard_asks(seen.asking);
    window.set_guard_always_asks(seen.status().is_some_and(|status| status.always_asks));
    window.set_guard_rules(seen.rules.len() as i32);
    let shield = seen.status().map(|status| status.shield).unwrap_or_default();
    let loose = seen.status().map(|status| status.shield_loose).unwrap_or_default();
    window.set_shield_on(shield.reports);
    window.set_shield_any(!shield.is_off());
    window.set_shield_loose(loose.reports);
    window.set_shield_search(crate::Part { on: shield.search, loose: loose.search });
    window.set_shield_widgets(crate::Part { on: shield.widgets, loose: loose.widgets });
    window.set_shield_feedback(crate::Part { on: shield.feedback, loose: loose.feedback });
    state.guard = [guarding.title().to_string(), guarding.fact()].iter().filter(|text| !text.is_empty()).map(|text| format!("{text}. ")).collect::<String>().trim_end().into();
    state.blocked.clear();
    state.chosen.clear();
    state.marked.clear();
    state.held.clear();
    state.stopped = seen.stopped.iter().map(|one| match one.times {
        1 => format!("{} tried once, {}", one.name, ago(one.ago, world)),
        times => format!("{} tried {times} times, last {}", one.name, ago(one.ago, world)),
    }).collect();
    for (at, app) in world.apps.iter().enumerate() {
        let (own, mixed) = blocking::Hold::of_row(files_of(world, at).iter().map(|file| seen.hold(file)));
        let web = own == blocking::Hold::Blocked && !mixed && files_of(world, at).iter().any(|file| seen.leaks(file));
        if web {
            state.held.insert(app.key.clone(), "Blocked, but its web part isn't".into());
        } else if let Some(words) = own.words(mixed, guarding.light()) {
            let mine: HashSet<_> = files_of(world, at).iter().map(alefwall_rules::File::key).collect();
            let tried = seen.stopped.iter().flat_map(|one| &one.keys).filter(|(key, _)| mine.contains(key)).map(|(_, ago)| *ago).min();
            let tried = tried.filter(|_| own == blocking::Hold::Blocked && !mixed);
            let words = tried.map_or(words.into(), |minutes| format!("Blocked. Tried {}", ago(minutes, world)));
            state.held.insert(app.key.clone(), words);
        }
        if own == blocking::Hold::Chosen && guarding.light() == alefwall_tray::guarding::Light::Off {
            state.marked.insert(app.key.clone());
        }
        match own {
            blocking::Hold::Free => {}
            // Something of it still goes online, so it keeps its amounts and isn't called blocked.
            blocking::Hold::Blocked if !mixed && !web => _ = state.blocked.insert(app.key.clone()),
            blocking::Hold::Blocked | blocking::Hold::Chosen | blocking::Hold::Loose => _ = state.chosen.insert(app.key.clone()),
        }
    }
}

thread_local! {
    static ESSENTIAL: Option<alefwall_rules::Essential> = alefwall_guard::essential();
}

/// Why a row has no switch. Empty if it has one.
pub fn cannot(app: &book::App) -> &'static str {
    ESSENTIAL.with(|essential| blocking::switch(&app.path, essential.as_ref()).err().unwrap_or(""))
}

/// The programs that a row's switch blocks: the one it's named after, and its helpers, which lie
/// in its own folder and have a valid signature from the same publisher. Of several versions only
/// one, because a rule covers the others by itself. The guard never stops the essential ones,
/// whatever a rule says.
fn files_of(world: &World, at: usize) -> Vec<alefwall_rules::File> {
    let helpers = world.apps.iter().filter(|app| world.parts.get(&app.key) == Some(&at));
    let mut keys = HashSet::new();
    let all = world.apps.get(at).into_iter().chain(helpers).filter_map(|app| alefwall_rules::File::new(&app.path)).filter(|file| keys.insert(file.key()));
    ESSENTIAL.with(|essential| essential.as_ref().map_or(Vec::new(), |essential| all.filter(|file| !essential.has(file)).collect()))
}

/// The clicks that are for the guard, and what it says to them.
fn answer_guard(window: &MainWindow, blocking: &Blocking, told: News, choices: &Rc<RefCell<Choices>>, refresh: impl Fn() + 'static) {
    use alefwall_guard::wire::Order;
    use alefwall_rules::Shield;
    let asks = |wish: fn(&Blocking) -> Option<Wish>| {
        let blocking = blocking.clone();
        move || _ = wish(&blocking).map(|wish| blocking.wish(wish))
    };
    // The same order as the button in the menu gives. Off changes nothing, so it can't turn
    // off what somebody else on this PC has turned on.
    let (mine, weak) = (blocking.clone(), window.as_weak());
    window.on_begin(move |block| {
        let Some(window) = weak.upgrade().filter(MainWindow::get_welcome) else { return };
        end_welcome(&window);
        if block {
            mine.wish(Wish::Simple(blocking::TURN_ON));
        }
    });
    window.on_guard_act(asks(|blocking| blocking.seen().guarding.button().map(|button| Wish::Simple(button.order()))));
    // Not the button of the moment: it may be another one by the time of the click.
    window.on_turn_on(asks(|blocking| blocking.seen().can_turn_on().then_some(Wish::Simple(blocking::TURN_ON))));
    let mine = blocking.clone();
    window.on_confirmed(move |yes| mine.wish(Wish::Simple(if yes { Order::Confirm } else { Order::TakeBack })));
    window.on_turn_off(asks(|blocking| blocking.seen().guarding.off().map(|off| if let Order::Propose(big) = off { Wish::Big(big) } else { Wish::Simple(off) })));
    window.on_long_pause(asks(|_| Some(Wish::Big(Big::PauseFor { minutes: 60 }))));
    window.on_forget_rules(asks(|_| Some(Wish::Big(Big::Wipe))));
    let mine = blocking.clone();
    window.on_flip_shield(move |part, on| {
        let all = mine.seen().status().map(|status| status.shield).unwrap_or_default();
        let part = match part {
            0 if !on => all,
            0 => Shield { reports: true, ..Shield::default() },
            1 => Shield { search: true, ..Shield::default() },
            2 => Shield { widgets: true, ..Shield::default() },
            _ => Shield { feedback: true, ..Shield::default() },
        };
        mine.wish(if on { Wish::Simple(Order::Shield(part)) } else { Wish::Big(Big::Unshield(part)) });
    });
    let number = Rc::new(std::cell::Cell::new(0));
    let (mine, which) = (blocking.clone(), number.clone());
    window.on_add_rules(move || mine.wish(Wish::Approve(which.get())));

    // Windows' own question for a folder or a file, which waits, so on a thread of its own.
    for export in [true, false] {
        let (weak, blocking) = (window.as_weak(), blocking.clone());
        let ask = move || {
            let Some(window) = weak.upgrade() else { return };
            let owner = visible::handle(window.window()).map_or(0, |window| window.0 as usize);
            let blocking = blocking.clone();
            let _ = std::thread::Builder::new().name("folder".into()).spawn(move || {
                #[cfg(not(feature = "trial"))]
                let place = if export { report::ask(owner, None, "Where should your rules go?", Some("Save here")) } else { report::ask(owner, None, "Which file has the rules?", None) };
                #[cfg(feature = "trial")]
                let place = { let _ = owner; trial::ask_rules(export) };
                if let Some(place) = place {
                    blocking.wish(if export { Wish::Export(place) } else { Wish::Import(place) });
                }
            });
        };
        if export { window.on_export_rules(ask) } else { window.on_import_rules(ask) }
    }

    let (weak, choices, mine) = (window.as_weak(), choices.clone(), blocking.clone());
    window.on_guard_spoke(move || {
        let Some(window) = weak.upgrade() else { return };
        // On a PC where somebody has chosen already, there is no mode to choose.
        if window.get_welcome() && !mine.seen().is_untouched() {
            end_welcome(&window);
        }
        for news in std::mem::take(&mut *locked(&told)) {
            match news {
                Told::Said { words, undo } => choices.borrow_mut().say(&window, words, undo),
                Told::Look { number: which, summary } => {
                    number.set(which);
                    window.set_import_summary(blocking::about_import(&summary).into());
                    window.set_importing(true);
                    window.global::<Theme>().set_asking(true);
                }
            }
        }
        refresh();
    });
}

/// Opens the browser from a thread of its own, and says so if that didn't work.
fn search_now(window: &MainWindow, connections: &Rc<RefCell<Connections>>) -> impl Fn(String) + Clone + 'static {
    let (weak, connections) = (window.as_weak(), connections.clone());
    window.on_search_failed({
        let weak = weak.clone();
        move |why| {
            if let Some(window) = weak.upgrade() {
                connections.borrow().say(&window, &why);
            }
        }
    });
    move |words| {
        let weak = weak.clone();
        std::thread::spawn(move || {
            if let Err(why) = search::open(&words) {
                let _ = weak.upgrade_in_event_loop(move |window| window.invoke_search_failed(why.into()));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_covers_the_app_and_its_helpers_and_nobody_else() {
        let mut world = (*sample::first()).clone();
        let paths = [r"C:\Apps\Talk\app-1.2\talk.exe", r"C:\Apps\Talk\app-1.1\talk.exe", r"C:\Apps\Talk\app-1.2\helper\talk.exe", r"C:\Apps\Other\other.exe", r"C:\Windows\System32\svchost.exe"];
        world.parts.clear();
        for (at, path) in paths.iter().enumerate() {
            (world.apps[at].key, world.apps[at].path) = (path.to_lowercase(), path.to_string());
        }
        for part in [1, 2, 4] {
            world.parts.insert(paths[part].to_lowercase(), 0);
        }
        let files = |at| files_of(&world, at).iter().map(|file| file.path().to_string()).collect::<Vec<_>>();
        assert_eq!(files(0), [paths[0], paths[2]], "one rule covers both versions, and Windows' own is never in it");
        assert_eq!(files(3), [paths[3]]);
        assert!(files(usize::MAX).is_empty());
    }
}

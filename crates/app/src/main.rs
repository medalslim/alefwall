#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bars;
mod book;
mod connections;
mod feed;
mod glass;
mod groups;
mod icons;
mod lanes;
mod list;
mod live;
mod mark;
mod motion;
mod order;
mod page;
mod place;
mod ports;
mod report;
mod safety;
mod sample;
mod search;
mod tips;
mod traffic;
#[cfg(feature = "trial")]
mod trial;
mod visible;
mod when;

use std::{cell::{Cell, RefCell}, ops::Range, path::PathBuf, rc::Rc, sync::Arc, time::Duration};

use alefwall_core::{
    conflicts::{Conflict, Conflicts},
    groups::Group,
};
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
    if std::env::args().nth(1).as_deref() == Some("--close") {
        place::close_other();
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
    let from = if demo { From::Sample } else { From::Here(live::Here::open(&folder, live::Service::find(&folder))) };
    let history = match &from {
        From::Here(here) => Some(here.history.clone()),
        _ => None,
    };
    let (window, traffic, tip) = prepare(&folder, unfinished, from)?;
    safety::watch_self(folder.clone());

    // Software drawing cannot report its first frame. A window that has run for a
    // second has drawn it, because a drawing error ends the event loop.
    let opening = Rc::new(opening);
    let opened = opening.clone();
    Timer::single_shot(Duration::from_secs(1), move || opened.finished());

    // The tip fades in once, just after the window has opened.
    window.set_tip_shown(false);
    let weak = window.as_weak();
    Timer::single_shot(Duration::from_millis(250), move || {
        if let Some(window) = weak.upgrade() {
            window.set_tip_shown(true);
        }
    });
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
        tips: window.get_tips(),
        tip,
        list: window.get_listing(),
    }
    .save(&folder);
    Ok(())
}

/// Drawing is always done in software, the safest mode there is. After a start that
/// never finished, reading other programs' icons is left out as well.
fn prepare(
    folder: &std::path::Path,
    unfinished: bool,
    from: From,
) -> Result<(MainWindow, Shared, usize), PlatformError> {
    let (settings, damaged) = Settings::load(folder);
    let tip = tips::next(settings.tip, alefwall_tray::vpn::Memory::open(folder).seen);
    let lost = matches!(&from, From::Here(here) if here.damaged);
    let (window, traffic) = open(!unfinished, tip, from, Some(folder))?;
    window.set_tips(settings.tips);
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
    Ok((window, traffic, tip))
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
    let (shield, name, (note, ink)) = match vpn {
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
    window.set_vpn_note_ink(ink);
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

fn draw_backdrop(size: (f32, f32), panels: &[Rounded], region: (f32, f32, f32, f32), detail: f32) -> Image {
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
        // Half the detail saves megabytes, and nobody can see it: the edges come in full.
        let detail = scale / 2.0;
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
        // The rounded top and bottom, then the straight sides between them.
        let band = margin + 24.0;
        let mut parts = vec![(from, 0.0, to - from, band), (from, h - band, to - from, band)];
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
            let picture = draw_backdrop((w, h), &panels, region, scale);
            Edge { x, y, width: region.2, height: region.3, picture }
        };
        ModelRc::new(VecModel::from(parts.into_iter().map(edge).collect::<Vec<_>>()))
    });
    glass.on_pane(glass::pane);
    glass.on_switch(glass::switch);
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
        t.borrow().strip(app as usize, up, place.long, s).map(slint::Image::from_rgba8_premultiplied).unwrap_or_default()
    });
    glass.on_period(glass::period);
    let t = traffic.clone();
    glass.on_busy(move |app, _| t.borrow().busy(app as usize));
    let t = traffic.clone();
    glass.on_attempt(move |app, _, w, s| t.borrow().attempt(app as usize, w, s));
    let t = traffic.clone();
    glass.on_hour(move |app, _, w, h, s| t.borrow().hour(app as usize, w, h, s));
}

type Shared = Rc<RefCell<Traffic>>;

/// What the person has chosen, and how it was before the last change.
#[derive(Default)]
struct Choices {
    now: State,
    before: Option<State>,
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
        window.set_toast_undo(true);
        window.set_toast(text.into());
        let weak = window.as_weak();
        self.fade.start(TimerMode::SingleShot, Duration::from_secs(8), move || {
            if let Some(window) = weak.upgrade().filter(|window| window.get_toast_undo()) {
                window.set_toast("".into());
            }
        });
    }
}

/// Creates the window. It redraws only when something in it changes.
/// Without a folder, or in the demo, it remembers nothing.
fn open(with_icons: bool, tip: usize, from: From, folder: Option<&std::path::Path>) -> Result<(MainWindow, Shared), PlatformError> {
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
    let counting = live::Counting::default();
    window.set_can_count(live::can_start());
    let (first, feed) = match from {
        From::Here(here) => {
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
            let mut storm = live::storm::Storm::new(apps, folder.as_deref().expect("a folder"));
            let first = Arc::new(storm.look());
            (first.clone(), Feed::start(first, sample::pause, move || Arc::new(storm.look())))
        }
        #[cfg(feature = "trial")]
        From::Pretend(vpn, counting) => {
            let first = Arc::new(if std::env::var("ALEFWALL_TRIAL_LIVE").as_deref() == Ok("new") { live::first_look() } else { live::pretend(vpn, counting) });
            let (again, mut turn) = (first.clone(), 0);
            let look = move || {
                turn += 1;
                Arc::new(trial::other_amounts(&again, turn))
            };
            (first, Feed::start(Arc::default(), || std::time::Duration::from_secs(1), look))
        }
    };
    let past = history.clone().unwrap_or_else(|| bars::made_up(&first));
    // The sample keeps what is known only until it closes.
    let fine: live::notes::SharedFine = fine.unwrap_or_default();
    let apps = Rc::new(RefCell::new(page::Page::new(rows, Some(past), Some(fine.clone()))));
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

    let (connections, page) = (Connections::new(&window), ports::Page::new(&window, fine));
    let weak = window.as_weak();
    let refresh = {
        let (connections, page) = (connections.clone(), page.clone());
        let (words, counting) = (words.clone(), counting.clone());
        let (choices, conflicts) = (choices.clone(), conflicts.clone());
        let (traffic, folded, save, apps) = (traffic.clone(), folded.clone(), remember.clone(), apps.clone());
        move || {
            let Some(window) = weak.upgrade() else { return };
            let renamed = traffic.borrow().world();
            if choices.borrow_mut().carry(&renamed.renamed) {
                save();
            }
            let state = choices.borrow().now.clone();
            words();
            window.set_service_note(health().words().into());
            window.set_tip(if window.get_tips() { tips::text(tip) } else { "" }.into());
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
            match traffic.borrow().health() {
                Health::Fine => window.set_trouble(health().trouble().into()),
                Health::Shaky => window.set_trouble("Something went wrong for a moment. Alefwall carried on.".into()),
                Health::Stopped => {
                    // Nobody reads its numbers any more.
                    counting.stop();
                    window.set_trouble("Alefwall can't look at your PC right now, so this list is old. Close it and open it again.".into());
                }
            }
            show_vpn(&window, &conflicts.borrow(), &state, &world);
            if window.get_view() == 1 {
                page.borrow_mut().show(&window, &world);
            } else if window.get_listing() {
                connections.borrow_mut().show(&window, &world);
            } else {
                apps.borrow_mut().fill(&window, &state, &folded.borrow(), &traffic, &world);
            }
        }
    };
    refresh();
    window.on_refresh(refresh.clone());
    page::answer(&window, &apps, &traffic, history.clone(), refresh.clone());
    let chosen = choices.clone();
    let group = move |world: &World, app| world.group(app, &chosen.borrow().now).name();
    connections::answer(&window, &connections, &traffic, group, refresh.clone());
    ports::answer(&window, &page, &connections, &traffic, refresh.clone());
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
        if main && seen.borrow().world().live.is_some() && let Some(app) = alefwall_tray::mullvad::app() {
            // If it can't be opened, nothing is lost: it has its own icon.
            let _ = std::process::Command::new(app).spawn();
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
            // There is nothing to switch in the real window, and no way to block.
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
    window.on_flip(move |app| {
        let world = seen.borrow().world();
        let app = usize::try_from(app).ok().and_then(|app| world.apps.get(app));
        let (Some(window), Some(app)) = (window2.upgrade(), app) else { return };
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
    let save = remember.clone();
    window.on_undo(move || {
        let Some(window) = window2.upgrade() else { return };
        let mut state = state.borrow_mut();
        if let Some(before) = state.before.take() {
            state.now = before;
        }
        drop(state);
        window.set_toast("".into());
        save();
        again();
    });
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
    let window2 = window.as_weak();
    window.on_delete_history(move || {
        let gone = history.as_ref().is_none_or(|kept| locked(kept).delete());
        if let Some(folder) = folder.as_ref().filter(|_| gone) {
            live::makers::forget(folder);
        }
        if gone {
            apps.borrow_mut().forget();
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

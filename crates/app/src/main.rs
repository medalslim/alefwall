#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod book;
mod feed;
mod glass;
mod icons;
mod live;
mod mark;
mod motion;
mod safety;
mod sample;
mod tips;
mod traffic;
#[cfg(feature = "trial")]
mod trial;
mod visible;

use std::{cell::RefCell, ops::Range, path::PathBuf, rc::Rc, sync::Arc, time::Duration};

use alefwall_core::conflicts::{Conflict, Conflicts};
use book::{Filter, State, Vpn, World};
use feed::Feed;
use glass::Rounded;
use safety::{Opening, Settings};
use slint::{
    CloseRequestResponse, Color, ComponentHandle, Image, Model, ModelRc, PlatformError, Timer,
    TimerMode, VecModel,
};
use traffic::Traffic;

slint::include_modules!();

fn main() -> Result<(), PlatformError> {
    if std::env::args().nth(1).as_deref() == Some(live::READ_FILES) {
        live::read_for_window();
        return Ok(());
    }
    #[cfg(feature = "trial")]
    return trial::run();
    #[cfg(not(feature = "trial"))]
    launch(safety::folder())
}

#[cfg_attr(feature = "trial", allow(dead_code))]
fn launch(folder: PathBuf) -> Result<(), PlatformError> {
    let (opening, unfinished) = Opening::begin(&folder);
    // The demo is made up and says so. Everything else is this PC.
    let demo = std::env::args().any(|arg| arg.starts_with("--sample"));
    let from = if demo { From::Sample } else { From::Here(live::history(&folder)) };
    let history = match &from {
        From::Here((history, _)) => Some(history.clone()),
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
        history.lock().unwrap().save();
    }
    let _ = Settings {
        range: window.get_range(),
        hide_verified: window.get_hide_verified(),
        tips: window.get_tips(),
        tip,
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
    let tip = tips::next(settings.tip, tips::mullvad_installed());
    let lost = matches!(&from, From::Here((_, true)));
    let (window, traffic) = open(!unfinished, tip, from)?;
    window.set_tips(settings.tips);
    window.set_range(settings.range);
    window.set_hide_verified(settings.hide_verified);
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
    window.window().on_close_requested(move || {
        safety::must_close_soon(folder.clone());
        CloseRequestResponse::HideWindow
    });
    Ok((window, traffic, tip))
}

/// The rows of the list that are on screen, and one more for a row that is half in view.
fn in_view(window: &MainWindow) -> Range<usize> {
    let first = window.get_first_row().max(0) as usize;
    first..first + window.get_rows_in_view().max(0) as usize
}

/// Where the numbers come from.
enum From {
    /// This PC. The history, and whether a damaged one was set aside.
    #[cfg_attr(feature = "trial", allow(dead_code))]
    Here((live::History, bool)),
    Sample,
    #[cfg(feature = "trial")]
    Pretend(Vpn),
}

/// Shows the most serious problem, or none, and how the VPN is doing.
fn show_vpn(window: &MainWindow, conflicts: &Conflicts, state: &State, world: &World) {
    let showing = conflicts.showing();
    let problem = showing.map(Conflict::card).map(|card| Problem {
        title: card.title.into(),
        sentence: card.sentence.into(),
        // The real window only watches, so it offers nothing it cannot do.
        main: if world.live.is_some() { "" } else { card.main }.into(),
        later: if world.live.is_some() { "OK" } else { card.later }.into(),
    });
    window.set_problem(problem.unwrap_or_default());
    let theme = window.global::<Theme>();
    let (grey, amber, red) = (theme.get_soft(), theme.get_look(), theme.get_blocked());
    let skipping = match world.skipping_vpn(state) {
        0 if world.live.is_some() => ("No app is set to skip it".into(), grey),
        0 => ("All apps use it".into(), grey),
        1 => ("1 app skips it".into(), amber),
        more => (format!("{more} apps skip it"), amber),
    };
    let still = |text: &str, ink: Color| (text.to_string(), ink);
    let vpn = match (&world.live, showing) {
        (Some(live), _) => live.vpn,
        (_, Some(Conflict::MullvadBlocking)) => Vpn::Connecting,
        (_, Some(Conflict::MullvadOff)) => Vpn::Off,
        _ => Vpn::On,
    };
    let (shield, name, (note, ink)) = match vpn {
        _ if state.blocked.contains(&sample::MULLVAD) => {
            let note = still("Internet may stop", red);
            (Shield::Blocked, "VPN blocked", note)
        }
        Vpn::Connecting => (Shield::Look, "Mullvad", still("Reconnecting", amber)),
        Vpn::Blocking => (Shield::Look, "Mullvad", still("Blocking the internet", amber)),
        Vpn::Off => (Shield::Off, "Mullvad off", still("Not in use", amber)),
        Vpn::Missing => (Shield::Off, "No Mullvad", still("Not installed", grey)),
        Vpn::Unknown => (Shield::Off, "Mullvad", still("Didn't answer", grey)),
        Vpn::On => (Shield::On, "Mullvad on", skipping),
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

/// From this scaling on, the backdrop is kept at half the detail, except its edges.
const SHARP: f32 = 1.4;

fn draw_glass(window: &MainWindow, traffic: &Shared) {
    let glass = window.global::<Glass>();
    glass.on_backdrop(|w, h, margin, menu, details, scale| {
        let detail = if scale < SHARP { scale } else { scale / 2.0 };
        let panels = panels(w, h, margin, menu, details);
        Image::from_rgb8(glass::backdrop((w, h), &panels, (0.0, 0.0, w, h), detail))
    });
    glass.on_edges(|w, h, margin, menu, details, scale| {
        if scale < SHARP {
            return ModelRc::default();
        }
        let panels = panels(w, h, margin, menu, details);
        // The rounded top and bottom, then the straight sides between them.
        let band = margin + 24.0;
        let mut parts = vec![(0.0, 0.0, w, band), (0.0, h - band, w, band)];
        for p in &panels {
            for x in [p.x, p.x + p.w] {
                parts.push((x - 4.0, band, 8.0, h - 2.0 * band));
            }
        }
        let edge = |(x, y, w2, h2): (f32, f32, f32, f32)| {
            // On whole screen pixels.
            let snap = |v: f32| (v * scale).round() / scale;
            let (x, y, right, foot) = (snap(x), snap(y), snap(x + w2), snap(y + h2));
            let region = (x, y, right - x, foot - y);
            let picture = Image::from_rgb8(glass::backdrop((w, h), &panels, region, scale));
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
    glass.on_still(move |app, _, w, h, s| t.borrow().still(app as usize, w, h, s));
    let t = traffic.clone();
    glass.on_light(move |app, _, w, s| t.borrow().light(app as usize, w, s));
    let t = traffic.clone();
    glass.on_light_rows(move |app, _, s| t.borrow().light_rows(app as usize, s));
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
    /// Makes a change and offers to undo it.
    fn change(&mut self, window: &MainWindow, text: String, to: State) {
        self.before = Some(std::mem::replace(&mut self.now, to));
        window.set_toast(text.into());
        let weak = window.as_weak();
        self.fade.start(TimerMode::SingleShot, Duration::from_secs(8), move || {
            if let Some(window) = weak.upgrade() {
                window.set_toast("".into());
            }
        });
    }
}

/// Creates the window. It redraws only when something in it changes.
fn open(with_icons: bool, tip: usize, from: From) -> Result<(MainWindow, Shared), PlatformError> {
    let window = MainWindow::new()?;
    let rows = Rc::new(VecModel::<AppRow>::default());
    window.set_rows(ModelRc::from(rows.clone()));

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
        if size < 30.0 * scale {
            find(48.0 * 0.7 * scale);
        }
        find(size)
    });

    window.set_live(!matches!(from, From::Sample));
    let mut state = State::default();
    let mut history = None;
    let (first, feed) = match from {
        From::Here((kept, _)) => {
            history = Some(kept.clone());
            let first = Arc::new(World { live: Some(book::Live::default()), ..World::default() });
            // Made on its own thread, so that the window never waits for Windows.
            let mut source = None;
            let look = move || source.get_or_insert_with(|| live::source(kept.clone()))();
            (first.clone(), Feed::start(first, live::pause, look))
        }
        From::Sample => {
            state = sample::state();
            (sample::first(), Feed::start(sample::first(), sample::pause, sample::source()))
        }
        #[cfg(feature = "trial")]
        From::Pretend(vpn) => {
            let first = Arc::new(live::pretend(vpn));
            let again = first.clone();
            (first.clone(), Feed::start(first, sample::pause, move || again.clone()))
        }
    };
    let traffic = Rc::new(RefCell::new(Traffic::new(first, feed)));
    draw_glass(&window, &traffic);
    window.global::<Theme>().set_motion(visible::animations_on());

    // Sample problems show only when asked for, one after another.
    let conflicts = Rc::new(RefCell::new(Conflicts::default()));
    if std::env::args().any(|arg| arg == "--sample-conflicts") {
        conflicts.borrow_mut().update(&sample::CONFLICTS);
    }
    let choices = Rc::new(RefCell::new(Choices { now: state, ..Choices::default() }));

    let weak = window.as_weak();
    let refresh = {
        let (choices, conflicts) = (choices.clone(), conflicts.clone());
        let traffic = traffic.clone();
        move || {
            let Some(window) = weak.upgrade() else { return };
            let state = choices.borrow().now.clone();
            window.set_tip(if window.get_tips() { tips::text(tip) } else { "" }.into());
            #[cfg(feature = "trial")]
            let conflicts = trial::conflicts(&conflicts);
            let world = traffic.borrow().world();
            if let Some(live) = &world.live {
                conflicts.borrow_mut().update(match live.vpn {
                    Vpn::Off => &[Conflict::MullvadOff],
                    Vpn::Blocking => &[Conflict::MullvadBlocking],
                    _ => &[],
                });
            }
            show_vpn(&window, &conflicts.borrow(), &state, &world);
            fill(&window, &rows, &state, &traffic, &world);
        }
    };
    refresh();
    window.on_refresh(refresh.clone());

    let (weak, again) = (window.as_weak(), refresh.clone());
    window.on_problem_answered(move || {
        let showing = conflicts.borrow().showing();
        if let Some(showing) = showing {
            conflicts.borrow_mut().set_aside(showing);
        }
        again();
    });

    let block = {
        let (choices, again, traffic) = (choices.clone(), refresh.clone(), traffic.clone());
        move |window: &MainWindow, app: usize| {
            let world = traffic.borrow().world();
            // There is nothing to switch in the real window, and no way to block.
            if world.live.is_some() {
                return;
            }
            let mut choices = choices.borrow_mut();
            let mut to = choices.now.clone();
            let now = to.blocked.insert(app) || !to.blocked.remove(&app);
            let what = if now { "blocked" } else { "allowed" };
            choices.change(window, format!("{} {what}", world.apps[app].name), to);
            drop(choices);
            again();
        }
    };
    let (window2, choose, state) = (weak.clone(), block.clone(), choices.clone());
    window.on_flip(move |app| {
        let (Some(window), Ok(app)) = (window2.upgrade(), usize::try_from(app)) else { return };
        if app == sample::MULLVAD && !state.borrow().now.blocked.contains(&app) {
            window.global::<Theme>().set_asking(true);
        } else {
            choose(&window, app);
        }
    });
    let window2 = weak.clone();
    window.on_block_vpn(move || {
        let Some(window) = window2.upgrade() else { return };
        window.global::<Theme>().set_asking(false);
        block(&window, sample::MULLVAD);
    });
    let (window2, state, again) = (weak.clone(), choices.clone(), refresh.clone());
    window.on_undo(move || {
        let Some(window) = window2.upgrade() else { return };
        let mut state = state.borrow_mut();
        if let Some(before) = state.before.take() {
            state.now = before;
        }
        drop(state);
        window.set_toast("".into());
        again();
    });
    let (again, names) = (refresh.clone(), traffic.clone());
    window.on_hide_current(move || {
        let Some(window) = weak.upgrade() else { return };
        let Ok(app) = usize::try_from(window.get_open()) else {
            return;
        };
        let mut choices = choices.borrow_mut();
        let mut to = choices.now.clone();
        let hidden = to.hidden.insert(app) || !to.hidden.remove(&app);
        let world = names.borrow().world();
        let what = match (hidden, to.blocked.contains(&app)) {
            (true, _) if world.live.is_some() => "hidden",
            (false, _) => "is back in the list",
            (true, true) => "hidden, still blocked",
            (true, false) => "hidden, still allowed",
        };
        choices.change(&window, format!("{} {what}", world.apps[app].name), to);
        drop(choices);
        window.set_open(-1);
        again();
    });
    let window2 = window.as_weak();
    window.on_delete_history(move || {
        let gone = history.as_ref().is_none_or(|kept| kept.lock().unwrap().delete());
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

fn fill(
    window: &MainWindow,
    rows: &VecModel<AppRow>,
    state: &State,
    traffic: &Shared,
    world: &World,
) {
    let range = window.get_range().clamp(0, 2) as usize;
    let row = |i: usize| {
        let (app, blocked) = (&world.apps[i], state.blocked.contains(&i));
        let demo = world.live.is_none();
        AppRow {
            id: i as i32,
            name: app.name.as_str().into(),
            icon_key: app.icon.as_str().into(),
            letter: app.name.chars().take(1).collect::<String>().to_uppercase().into(),
            maker: app.maker.as_str().into(),
            doing: match window.get_vpn() {
                _ if !demo => &app.doing,
                _ if blocked && i != sample::HELPER => "Stopped by you",
                Shield::Off if i == sample::MULLVAD => "Your VPN, off",
                Shield::Look if i == sample::MULLVAD => "Your VPN, reconnecting",
                _ => &app.doing,
            }
            .into(),
            to: app.to.as_str().into(),
            land: app.land.as_str().into(),
            amount: app.amount[range].as_str().into(),
            incoming: app.incoming,
            blocked,
            skips_vpn: app.skips_vpn
                && !blocked
                && !matches!(window.get_vpn(), Shield::Off | Shield::Blocked),
            file: app.file.as_str().into(),
            signature: app.signature_text().into(),
            vpn: match (&app.vpn, window.get_vpn()) {
                (Some(vpn), _) => vpn,
                (_, Shield::Off) if !blocked => "Mullvad is off",
                _ => sample::vpn_text(world, state, i),
            }
            .into(),
            hidden: state.hidden.contains(&i),
        }
    };
    let filter = match window.get_filter() {
        1 => Filter::Blocked,
        2 => Filter::Hidden,
        _ => Filter::All,
    };
    let count = |filter, verified| world.shown("", filter, verified, state, range).len() as i32;
    let all = count(Filter::All, false);
    let counts = [
        all,
        count(Filter::Blocked, false),
        count(Filter::Hidden, false),
    ];
    // A new list, even with the same numbers, would draw the buttons again.
    if !window.get_counts().iter().eq(counts) {
        window.set_counts(ModelRc::new(VecModel::from(counts.to_vec())));
    }
    window.set_verified_count(all - count(Filter::All, true));

    let shown = world.shown(
        &window.get_query(),
        filter,
        window.get_hide_verified(),
        state,
        range,
    );
    let moving = window.get_lively() && window.global::<Theme>().get_motion();
    traffic.borrow_mut().show(&shown, state, range, moving);
    if rows.row_count() == shown.len() && rows.iter().zip(&shown).all(|(r, &i)| r.id == i as i32) {
        // Same apps: change them in place, which keeps the keyboard focus.
        for (at, i) in shown.into_iter().enumerate() {
            let new = row(i);
            if rows.row_data(at).as_ref() != Some(&new) {
                rows.set_row_data(at, new);
            }
        }
    } else {
        rows.set_vec(shown.into_iter().map(row).collect::<Vec<_>>());
    }
    window.set_headline(world.headline(range, state).into());

    window.set_whole_pc(world.live.as_ref().map_or("", |live| &live.total).into());

    if let Some(open) = usize::try_from(window.get_open()).ok().filter(|&i| i < world.apps.len()) {
        window.set_current(row(open));
        let place = |place: &book::Place| Place {
            what: place.what.as_str().into(),
            r#where: place.place.as_str().into(),
            share: place.share,
            port: place.port.as_str().into(),
            address: place.address.as_str().into(),
        };
        let places: Vec<_> = world.apps[open].places.iter().map(place).collect();
        // The same ones are left as they are, or the panel would be made anew each second.
        if !window.get_places().iter().eq(places.iter().cloned()) {
            window.set_places(ModelRc::new(VecModel::from(places)));
        }
    }
}

//! Test builds only. Nothing here may ever show on the person's desktop.
//!
//! ALEFWALL_TRIAL chooses the check. Without any window: `shots` saves pictures of
//! each screen to ALEFWALL_TRIAL_DIR, `keys` uses only the keyboard, `long` does so in
//! a list of ALEFWALL_TRIAL_APPS,
//! `safe` starts after an unfinished start, and `stuck` freezes while closing.
//! With a real window, which only opens on the separate desktop made by
//! tools/compare.ps1: `idle` keeps it open, `stay` does so with made-up data, and `cycles` opens, resizes, switches
//! and closes it ALEFWALL_TRIAL_CYCLES times (50 if not given). `smooth` times frames
//! and clicks, and `load` keeps the processor busy; see tools/smooth.ps1.

use std::{cell::RefCell, env, fs, path::PathBuf, rc::Rc, time::Duration};

use slint::{BackendSelector, ComponentHandle, Model, PhysicalSize, PlatformError, Timer};
use windows::Win32::{
    Foundation::HANDLE,
    System::{
        StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_NAME},
        Threading::GetCurrentThreadId,
    },
};

use alefwall_core::conflicts::Conflicts;

mod smooth;
pub use smooth::{paced, stepped};

use crate::{From, MainWindow, open, safety};

pub fn run() -> Result<(), PlatformError> {
    let check = env::var("ALEFWALL_TRIAL").unwrap_or_default();
    #[cfg(feature = "software")]
    if ["shots", "keys", "safe", "stuck", "bench", "long", "look", "rows", "doors"].contains(&check.as_str()) {
        headless::start();
        return match check.as_str() {
            "shots" => shots(),
            "keys" => keys(),
            "bench" => bench(),
            "long" => long(),
            "look" => look(),
            "rows" => rows(),
            "doors" => doors(),
            "safe" => safe(),
            _ => stuck(),
        };
    }
    if check == "load" {
        smooth::load();
        return Ok(());
    }
    if !desktop_name().starts_with("AlefwallTest") {
        eprintln!("This test build only opens a window on the separate test desktop.");
        std::process::exit(9);
    }
    if check == "smooth" {
        return smooth::run();
    }
    BackendSelector::new().select()?;
    match check.as_str() {
        "report" => report(),
        "cycles" => cycles(),
        "stay" => {
            let (window, traffic, _) = crate::prepare(&folder(), false, from())?;
            let _beat = crate::motion::start(&window, traffic);
            window.run()
        }
        _ => crate::launch(folder()),
    }
}

/// Sample data, unless ALEFWALL_TRIAL_LIVE asks for made-up apps in the real window's
/// words (`pretend`), or for this PC (`here`).
fn from() -> From {
    match env::var("ALEFWALL_TRIAL_LIVE").as_deref() {
        Ok("here") => From::Here(here()),
        Ok("new") => From::Pretend(crate::book::Vpn::Missing, true),
        Ok("off") => From::Pretend(crate::book::Vpn::Off, false),
        Ok("storm") => From::Storm(number("ALEFWALL_TRIAL_APPS").unwrap_or(500)),
        Ok("counting") => From::Pretend(crate::book::Vpn::On, true),
        Ok(_) => From::Pretend(crate::book::Vpn::On, false),
        Err(_) => From::Sample,
    }
}

/// The same apps with other speeds, as ordinary traffic has them from one second to the next.
pub fn other_amounts(world: &crate::book::World, turn: u32) -> crate::book::World {
    let mut world = world.clone();
    for (at, app) in world.apps.iter_mut().enumerate() {
        let Some((down, up)) = &mut app.rate else { continue };
        let part = |salt: u32| 0.6 + f64::from((turn * 37 + at as u32 * 53 + salt) % 80) / 100.0;
        (*down, *up) = (*down * part(0), *up * part(29));
        let (down, up) = (*down / 1000.0, *up / 1000.0);
        app.power = [down, up].map(crate::sample::power);
        app.both = Some([down, up].map(|amount| crate::sample::some(amount, 0)));
        if down + up > 0.0 {
            app.amount = crate::sample::amount(down + up, 0);
        }
    }
    world
}

thread_local! {
    static PRETEND: std::cell::Cell<crate::live::Health> = const { std::cell::Cell::new(crate::live::Health::None) };
}

/// How the service is, or what a picture asks for.
pub fn health(real: impl Fn() -> crate::live::Health + Clone) -> impl Fn() -> crate::live::Health + Clone {
    move || match PRETEND.get() {
        crate::live::Health::None => real(),
        other => other,
    }
}

/// This PC, with the practice service from ALEFWALL_TRIAL_SERVICE (`folder|pipe`) if there is one.
fn here() -> crate::live::Here {
    let service = env::var("ALEFWALL_TRIAL_SERVICE").ok().and_then(|text| {
        let (folder, pipe) = text.split_once('|')?;
        Some(crate::live::Service::practice(folder.into(), format!(r"\\.\pipe\{pipe}"), &self::folder()))
    });
    crate::live::Here::open(&folder(), service)
}

/// Looks at this PC like the real window does, and writes down counts only: no names of
/// apps, no addresses.
#[cfg(feature = "software")]
fn look() -> Result<(), PlatformError> {
    use crate::book::State;
    use alefwall_core::verified::Signature;
    let start = std::time::Instant::now();
    let here = here();
    let (history, service) = (here.history.clone(), here.service.clone());
    let mut source = crate::live::source(here, Default::default());
    let (mut times, mut log) = (Vec::new(), format!("ready after {} ms\n", start.elapsed().as_millis()));
    let looks = number("ALEFWALL_TRIAL_LOOKS").unwrap_or(25);
    for turn in 0..looks {
        let start = std::time::Instant::now();
        let world = source();
        times.push(start.elapsed().as_micros());
        if [0, 2, looks - 1].contains(&turn) {
            let shown: Vec<_> = world.order.iter().copied().filter(|&app| world.apps[app].shown).collect();
            let count = |f: &dyn Fn(&crate::book::App) -> bool| shown.iter().filter(|&&i| f(&world.apps[i])).count();
            let live = world.live.as_ref().expect("live");
            log += &format!(
                "look {turn}: {} apps shown, {} online, {} with a valid signature, {} unsigned, {} not checked, \
                 {} still being read, {} with an icon path, {} without a program; VPN {:?}, {} skip it, {} use it fully, \
                 {} partly, speed known {}, {} on the verified list\n",
                shown.len(), live.online,
                count(&|a| matches!(a.signature, Signature::Valid(_))), count(&|a| a.signature == Signature::None),
                count(&|a| a.signature == Signature::Unknown), count(&|a| a.maker.starts_with("Checking")),
                count(&|a| !a.icon.is_empty()), count(&|a| a.name == "Unknown program"), live.vpn,
                world.skipping_vpn(&State::default()), count(&|a| a.vpn.as_deref() == Some("Used")),
                count(&|a| a.vpn.as_deref() == Some("Not used by all")), !live.total.is_empty(),
                count(&|a| a.verified(false)),
            );
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    if let Some(service) = service {
        // With a practice service: how it went, and that a click reaches it.
        let page = |key: &str| history.lock().unwrap().diary.page(key).is_some();
        log += &format!("service: {}\nold app here {}, service itself here {}\n", service.health().words(), page("old app"), history.lock().unwrap().diary.apps().any(|(key, _)| key.ends_with("alefwall-service.exe")));
        history.lock().unwrap().set_keep(number("ALEFWALL_TRIAL_DAYS").unwrap_or(92));
        log += &format!("keeps {} days\n", history.lock().unwrap().keep());
    }
    history.lock().unwrap().save();
    times.sort();
    log += &format!("microseconds for a look: typical {}, worst {}\n", times[looks / 2], times[looks - 1]);
    if number::<u8>("ALEFWALL_TRIAL_KEEP").is_some() {
        return fs::write(folder().join("look.txt"), log).map_err(|error| PlatformError::Other(error.to_string()));
    }
    let kept = fs::metadata(folder().join("history.txt")).map_or(0, |m| m.len());
    let gone = history.lock().unwrap().delete() && !folder().join("history.txt").exists();
    log += &format!("history {kept} bytes; deleted {gone}\n");
    fs::write(folder().join("look.txt"), log).unwrap();
    Ok(())
}

thread_local! {
    static LISTED: RefCell<Vec<crate::Item>> = RefCell::default();
}

/// Everything in the list, also what is out of view.
pub fn listed(items: &[crate::Item]) {
    LISTED.set(items.to_vec());
}

fn items() -> Vec<crate::Item> {
    LISTED.with_borrow(Clone::clone)
}

thread_local! {
    static COPIED: RefCell<String> = RefCell::default();
}

/// Takes what would have gone to the clipboard.
pub fn copied(text: String) {
    COPIED.set(text);
}

/// The real question for a folder only on the test desktop. Elsewhere it is answered at once.
pub fn ask_folder(owner: usize) -> Option<PathBuf> {
    if desktop_name().starts_with("AlefwallTest") { crate::report::ask_folder(owner, Some(&folder())) } else { Some(folder()) }
}

/// "Save report" with Windows' own question for a folder: once cancelled, then twice answered.
fn report() -> Result<(), PlatformError> {
    use windows::{
        Win32::{Foundation::{LPARAM, WPARAM}, UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_COMMAND}},
        core::w,
    };
    let (window, traffic, _) = crate::prepare(&folder(), false, from())?;
    let _beat = crate::motion::start(&window, traffic);
    // OK is 1 and Cancel is 2 in every such window.
    let press = |button: usize| {
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(100));
            // SAFETY: plain calls about our own question, on a desktop that nobody sees.
            if let Ok(question) = unsafe { FindWindowW(None, w!("Where should the report go?")) } {
                std::thread::sleep(Duration::from_millis(700));
                let _ = unsafe { PostMessageW(Some(question), WM_COMMAND, WPARAM(button), LPARAM(0)) };
                return true;
            }
        }
        false
    };
    let weak = window.as_weak();
    std::thread::spawn(move || {
        let mut log = String::new();
        for (button, name) in [(2, "Cancel"), (1, "OK"), (1, "OK again")] {
            let (say, said) = std::sync::mpsc::channel();
            let _ = weak.upgrade_in_event_loop(|window| {
                window.set_toast("".into());
                window.invoke_save_report();
            });
            let asked = press(button);
            std::thread::sleep(Duration::from_millis(2500));
            let _ = weak.upgrade_in_event_loop(move |window| _ = say.send(window.get_toast()));
            let files = fs::read_dir(folder()).unwrap().flatten().filter(|file| file.file_name().to_string_lossy().starts_with("Alefwall ")).count();
            log += &format!("{name}: asked {asked}, message '{}', files {files}\n", said.recv_timeout(Duration::from_secs(5)).unwrap_or_default());
        }
        fs::write(folder().join("report.txt"), log).unwrap();
        let _ = slint::invoke_from_event_loop(|| slint::quit_event_loop().unwrap());
    });
    window.run()
}

/// A number from the environment.
pub fn number<T: std::str::FromStr>(name: &str) -> Option<T> {
    env::var(name).ok()?.parse().ok()
}

/// Test data in place of the usual: `slow` takes three seconds each time, `wild` changes
/// every app by a lot, all the time, and `broken` fails from the third time on.
pub fn data(turn: u64) -> Option<Vec<f64>> {
    let wild = |app: usize| {
        let n = (turn * 31 + app as u64 * 17) % 97;
        10f64.powf(n as f64 / 97.0 * 4.4)
    };
    match env::var("ALEFWALL_TRIAL_DATA").ok()?.as_str() {
        "slow" => std::thread::sleep(Duration::from_secs(3)),
        "wild" => {}
        "broken" => assert!(turn < 3, "made to fail"),
        _ => return None,
    }
    Some((0..crate::sample::count()).map(wild).collect())
}

thread_local! {
    static CONFLICTS: Rc<RefCell<Conflicts>> = Rc::default();
}

fn fake(conflicts: Conflicts) {
    CONFLICTS.with(|c| *c.borrow_mut() = conflicts);
}

/// The made-up problems of a picture, if there are any.
pub fn conflicts(usual: &Rc<RefCell<Conflicts>>) -> Rc<RefCell<Conflicts>> {
    let mine = CONFLICTS.with(Rc::clone);
    let any = mine.borrow().showing().is_some();
    if any { mine } else { usual.clone() }
}

fn desktop_name() -> String {
    let mut name = [0u16; 64];
    // SAFETY: the buffer is as long as stated.
    let found = unsafe {
        GetThreadDesktop(GetCurrentThreadId()).and_then(|desktop| {
            let size = size_of_val(&name) as u32;
            let buffer = Some(name.as_mut_ptr().cast());
            GetUserObjectInformationW(HANDLE(desktop.0), UOI_NAME, buffer, size, None)
        })
    };
    let end = name.iter().position(|&c| c == 0).unwrap_or(0);
    found
        .map(|()| String::from_utf16_lossy(&name[..end]))
        .unwrap_or_default()
}

/// Draws into memory. No window is ever created.
#[cfg(feature = "software")]
mod headless {
    use std::{rc::Rc, sync::mpsc, time::Duration};

    use slint::{
        EventLoopError, PhysicalSize, PlatformError,
        platform::{
            EventLoopProxy, Platform, WindowAdapter,
            software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
        },
    };

    type Task = Option<Box<dyn FnOnce() + Send>>;

    struct Headless {
        window: Rc<MinimalSoftwareWindow>,
        tasks: (mpsc::Sender<Task>, mpsc::Receiver<Task>),
    }
    struct Proxy(mpsc::Sender<Task>);

    thread_local! {
        pub static SCREEN: std::cell::RefCell<Option<Rc<MinimalSoftwareWindow>>> = const { std::cell::RefCell::new(None) };
    }

    pub fn start() {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        window.set_size(PhysicalSize::new(1200, 760));
        SCREEN.set(Some(window.clone()));
        slint::platform::set_platform(Box::new(Headless {
            window,
            tasks: mpsc::channel(),
        }))
        .expect("platform");
    }

    impl Platform for Headless {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
            Ok(self.window.clone())
        }
        fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
            Some(Box::new(Proxy(self.tasks.0.clone())))
        }
        fn run_event_loop(&self) -> Result<(), PlatformError> {
            loop {
                slint::platform::update_timers_and_animations();
                match self.tasks.1.recv_timeout(Duration::from_millis(5)) {
                    Ok(Some(task)) => task(),
                    Ok(None) => return Ok(()),
                    Err(_) => {}
                }
            }
        }
    }

    impl EventLoopProxy for Proxy {
        fn quit_event_loop(&self) -> Result<(), EventLoopError> {
            self.0
                .send(None)
                .map_err(|_| EventLoopError::EventLoopTerminated)
        }
        fn invoke_from_event_loop(
            &self,
            task: Box<dyn FnOnce() + Send>,
        ) -> Result<(), EventLoopError> {
            self.0
                .send(Some(task))
                .map_err(|_| EventLoopError::EventLoopTerminated)
        }
    }
}

fn folder() -> PathBuf {
    PathBuf::from(env::var_os("ALEFWALL_TRIAL_DIR").expect("ALEFWALL_TRIAL_DIR"))
}

#[cfg(feature = "software")]
type Screen = (&'static str, fn(&MainWindow));
#[cfg(feature = "software")]
const SCREENS: [Screen; 36] = [
    ("activity", |w| {
        w.set_tech(false);
        w.set_order(0);
        w.set_bars_kind(0);
        w.set_quiet_shown(false);
        w.invoke_choose_bar(-1);
    }),
    ("hour", |w| w.invoke_choose_bar(19)),
    ("day", |w| w.invoke_choose_bar(24)),
    ("week", |w| {
        w.invoke_choose_bar(-1);
        w.set_bars_kind(1);
    }),
    ("month", |w| w.set_bars_kind(2)),
    ("year", |w| w.set_bars_kind(3)),
    ("name", |w| {
        w.set_bars_kind(0);
        w.set_order(1);
        w.set_quiet_shown(true);
    }),
    ("groups", |w| w.set_order(2)),
    ("details", |w| {
        w.set_order(0);
        w.set_open(1);
    }),
    ("technical", |w| w.set_tech(true)),
    ("group", |w| {
        w.set_tech(false);
        // The app that is worth a look.
        let note = items().into_iter().find(|item| item.kind == 4);
        w.set_open(note.map_or(1, |item| item.app.id));
        w.set_moving_app(true);
    }),
    ("tool", |w| {
        w.set_moving_app(false);
        let all = items();
        let noted = |id| all.iter().any(|item| item.kind == 4 && item.app.id == id);
        let tool = all.iter().find(|item| item.app.warning != "" && !noted(item.app.id));
        w.set_open(tool.map_or(1, |item| item.app.id));
    }),
    ("verified", |w| {
        w.set_moving_app(false);
        w.set_open(-1);
        w.set_hide_verified(true);
    }),
    ("search", |w| w.set_query("mull".into())),
    ("settings", |w| {
        w.set_query("".into());
        w.set_hide_verified(false);
        w.set_view(2);
    }),
    ("settings-asking", |w| {
        w.set_can_count(true);
        w.set_shorter(8);
        w.set_count_sure(true);
    }),
    ("settings-service", |w| {
        w.set_shorter(0);
        w.set_count_sure(false);
        PRETEND.set(crate::live::Health::Fine);
        w.set_has_tray(true);
        w.set_tray_on(true);
        w.invoke_refresh();
    }),
    ("conflict", |w| {
        PRETEND.set(crate::live::Health::None);
        w.set_has_tray(false);
        w.set_shorter(0);
        w.set_count_sure(false);
        w.set_view(0);
        let mut all = Conflicts::default();
        all.update(&crate::sample::CONFLICTS);
        fake(all);
        w.invoke_refresh();
    }),
    ("vpn-off", |w| {
        let mut one = Conflicts::default();
        one.update(&[alefwall_core::conflicts::Conflict::VpnOff]);
        fake(one);
        w.invoke_refresh();
    }),
    ("conflict-details", |w| w.set_open(4)),
    ("conflict-long", |w| {
        let mut one = Conflicts::default();
        one.update(&[alefwall_core::conflicts::Conflict::RulesChanged]);
        fake(one);
        w.invoke_refresh();
    }),
    ("vpn-warning", |w| {
        fake(Default::default());
        w.set_open(-1);
        w.invoke_flip(5);
    }),
    ("vpn-blocked", |w| w.invoke_block_vpn()),
    ("blocked", |w| {
        w.invoke_undo();
        w.invoke_flip(0);
    }),
    ("blocked-details", |w| w.set_open(0)),
    ("blocked-details-end", |w| {
        let size = w.window().size().to_logical(w.window().scale_factor());
        let position = slint::LogicalPosition::new(size.width - 100.0, 300.0);
        let (delta_x, delta_y) = (0.0, -2000.0);
        let scroll = slint::platform::WindowEvent::PointerScrolled { position, delta_x, delta_y };
        let _ = w.window().dispatch_event_with_result(scroll);
    }),
    ("list", |w| {
        w.set_open(-1);
        w.set_toast("".into());
        w.invoke_show_list(true);
    }),
    ("list-sorted", |w| w.invoke_sort_links(7)),
    ("list-unknown", |w| {
        w.invoke_sort_links(1);
        w.set_unknown_only(true);
    }),
    ("list-details", |w| w.invoke_choose_link(0)),
    ("ports", |w| {
        w.set_link_open(-1);
        w.set_view(1);
    }),
    ("ports-details", |w| w.invoke_choose_port(1, 1)),
    ("search-question", |w| {
        w.invoke_close_port();
        w.set_view(0);
        w.invoke_show_list(false);
        w.set_open(4);
        w.invoke_refresh();
        w.invoke_search_web(4);
    }),
    ("row-menu", |w| {
        w.invoke_close_question();
        w.set_open(-1);
        w.invoke_refresh();
        right_click(w, 380.0, 525.0);
    }),
    ("long-name", |w| {
        w.invoke_close_question();
        let items = w.get_items();
        let at = items.iter().position(|item| item.app.name == "Steam").expect("Steam");
        let mut item = items.row_data(at).unwrap();
        item.app.name = "a_control_and_monitoring_service_with_a_long_name".into();
        let y = 167.0 + item.y;
        items.set_row_data(at, item);
        let _ = w.window().take_snapshot();
        let position = slint::LogicalPosition::new(330.0, y);
        let _ = w.window().dispatch_event_with_result(slint::platform::WindowEvent::PointerMoved { position });
    }),
    ("save-report", |w| {
        w.invoke_close_question();
        w.set_saving(true);
        w.global::<crate::Theme>().set_asking(true);
    }),
];

fn right_click(window: &MainWindow, x: f32, y: f32) {
    use slint::platform::{PointerEventButton, WindowEvent};
    let (position, button) = (slint::LogicalPosition::new(x, y), PointerEventButton::Right);
    for event in [WindowEvent::PointerMoved { position }, WindowEvent::PointerPressed { position, button }, WindowEvent::PointerReleased { position, button }] {
        let _ = window.window().dispatch_event_with_result(event);
    }
}

/// Every screen at every width in ALEFWALL_TRIAL_WIDTHS, at one scaling.
#[cfg(feature = "software")]
fn shots() -> Result<(), PlatformError> {
    let number = |name| {
        env::var(name)
            .ok()
            .and_then(|n: String| n.parse::<f32>().ok())
    };
    let scale = number("ALEFWALL_TRIAL_SCALE").unwrap_or(1.0);
    let height = number("ALEFWALL_TRIAL_HEIGHT").unwrap_or(760.0);
    let widths = env::var("ALEFWALL_TRIAL_WIDTHS").unwrap_or("1200".into());
    let turns = widths
        .split(',')
        .map(|w| w.parse::<f32>().expect("width"))
        .flat_map(|width| SCREENS.into_iter().map(move |screen| (width, screen)))
        .collect();
    let (window, traffic) = open(true, 10, from(), None)?;
    // Blocked is blocked at once: no time passes between these pictures.
    window.global::<crate::Theme>().set_motion(false);
    let event = slint::platform::WindowEvent::ScaleFactorChanged {
        scale_factor: scale,
    };
    let _ = window.window().dispatch_event_with_result(event);
    window.show()?;
    let weak = window.as_weak();
    Timer::single_shot(Duration::from_millis(400), move || {
        shoot(weak.unwrap(), traffic, turns, scale, height);
    });
    slint::run_event_loop()
}

/// Takes the first picture, then goes on to the rest. Each step waits for the one
/// before, so a busy computer cannot mix them up.
#[cfg(feature = "software")]
fn shoot(
    window: MainWindow,
    traffic: crate::Shared,
    mut turns: std::collections::VecDeque<(f32, Screen)>,
    scale: f32,
    height: f32,
) {
    let Some((width, (name, change))) = turns.pop_front() else {
        // Last, a tube on its way to blocked and back, at a few moments.
        window.invoke_undo();
        window.invoke_show_list(false);
        window.set_open(-1);
        window.invoke_refresh();
        window.global::<crate::Theme>().set_motion(true);
        moves(window, traffic, scale, 0);
        return;
    };
    if name == SCREENS[0].0 {
        window.set_open(-1);
        window.set_saving(false);
        window.global::<crate::Theme>().set_asking(false);
        window.set_unknown_only(false);
        window.invoke_show_list(false);
        fake(Default::default());
        if !window.get_toast().is_empty() {
            window.invoke_undo();
        }
        let size = PhysicalSize::new((width * scale) as u32, (height * scale) as u32);
        window.window().set_size(size);
    }
    change(&window);
    window.invoke_refresh();
    // Time for icons that are read in the background.
    Timer::single_shot(Duration::from_millis(130), move || {
        picture(&window, &format!("{name}-{width}-{:.0}", scale * 100.0));
        shoot(window, traffic, turns, scale, height);
    });
}

/// How long one look takes in memory, with the usual pause between looks, because
/// everything is slower after a pause.
#[cfg(feature = "software")]
fn bench() -> Result<(), PlatformError> {
    use slint::platform::software_renderer::RepaintBufferType::{NewBuffer, ReusedBuffer};
    let (window, traffic) = open(true, 10, from(), None)?;
    window.show()?;
    let surface = headless::SCREEN.take().expect("screen");
    let mut screen = vec![slint::Rgb8Pixel::default(); 1200 * 760];
    let mut log = String::new();
    for (name, moves) in [("nothing changed", false), ("all apps", true)] {
        let (mut step, mut draw) = (Vec::new(), Vec::new());
        for _ in 0..80 {
            std::thread::sleep(Duration::from_millis(20));
            let start = std::time::Instant::now();
            if moves {
                let view = crate::in_view(&window, &traffic.borrow());
                traffic.borrow_mut().pass(0.02, view);
            }
            step.push(start.elapsed().as_micros());
            surface.request_redraw();
            surface.draw_if_needed(|r| {
                r.set_repaint_buffer_type(ReusedBuffer);
                r.render(&mut screen, 1200);
            });
            draw.push(start.elapsed().as_micros());
        }
        (step.sort(), draw.sort());
        log += &format!("{name}: {} us, {} of them before drawing\n", draw[40], step[40]);
    }
    // The whole window anew: a click that opens or closes the details, at three scalings.
    for scale in [1.0f32, 1.5, 2.0] {
        let event = slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale };
        let _ = window.window().dispatch_event_with_result(event);
        let (w, h) = ((1200.0 * scale) as usize, (760.0 * scale) as usize);
        surface.set_size(PhysicalSize::new(w as u32, h as u32));
        let mut screen = vec![slint::Rgb8Pixel::default(); w * h];
        let (mut words, mut draw, mut glass) = (Vec::new(), Vec::new(), Vec::new());
        for turn in 0..40 {
            std::thread::sleep(Duration::from_millis(20));
            crate::GLASS_TIME.set(0);
            let start = std::time::Instant::now();
            window.set_open(if turn % 2 == 0 { 1 } else { -1 });
            window.invoke_refresh();
            words.push(start.elapsed().as_micros());
            surface.request_redraw();
            surface.draw_if_needed(|r| {
                r.set_repaint_buffer_type(ReusedBuffer);
                r.render(&mut screen, w);
            });
            draw.push(start.elapsed().as_micros());
            glass.push(crate::GLASS_TIME.get());
        }
        // Pixels alone: everything again, with every picture already made.
        let mut plain = Vec::new();
        for open in [-1, 1] {
            window.set_open(open);
            window.invoke_refresh();
            for _ in 0..12 {
                surface.request_redraw();
                let start = std::time::Instant::now();
                surface.draw_if_needed(|r| {
                    r.set_repaint_buffer_type(NewBuffer);
                    r.render(&mut screen, w);
                });
                plain.push(start.elapsed().as_micros());
            }
        }
        log += &format!("all pixels at {scale}: list {} us, with details {} us\n", plain[8], plain[20]);
        [&mut words, &mut draw, &mut glass].into_iter().for_each(|times| times.sort());
        log += &format!("details at {scale}: {} us, words {} us, backdrop and edges {} us; slowest {} us\n", draw[20], words[20], glass[20], draw[39]);
    }
    fs::write(folder().join("bench.txt"), log).unwrap();
    Ok(())
}

#[cfg(feature = "software")]
/// Uses the app with Tab, Enter, the arrow keys and Escape alone.
fn keys() -> Result<(), PlatformError> {
    use slint::{SharedString, platform::Key, platform::WindowEvent};
    let (window, _) = open(true, 10, from(), None)?;
    window.show()?;
    let weak = window.as_weak();
    Timer::single_shot(Duration::from_millis(500), move || {
        let window = weak.unwrap();
        let _ = window
            .window()
            .dispatch_event_with_result(WindowEvent::WindowActiveChanged(true));
        let press = |text: SharedString| {
            for event in [
                WindowEvent::KeyPressed { text: text.clone() },
                WindowEvent::KeyReleased { text },
            ] {
                window
                    .window()
                    .dispatch_event_with_result(event)
                    .expect("key");
            }
        };
        let tab = || press(Key::Tab.into());
        let enter = || press(Key::Return.into());
        let mut log = String::new();
        // Order: Activity, Ports, Settings, Save report, Apps, List, search, All, Blocked, Hidden, Hide verified,
        // Busiest first, Name, Groups, four times, their sum, the chart, a note's two, first app.
        tab();
        tab();
        enter();
        log += &format!("Tab, Tab, Enter: view {} (want 1, Ports)\n", window.get_view());
        press(Key::Backtab.into());
        enter();
        log += &format!("Shift+Tab, Enter: view {} (want 0)\n", window.get_view());
        (0..6).for_each(|_| tab());
        press("st".into());
        log += &format!("typed in search: '{}' (want 'st')\n", window.get_query());
        press(Key::Escape.into());
        log += &format!("Escape: '{}' (want '')\n", window.get_query());
        (0..4).for_each(|_| tab());
        press(" ".into());
        log += &format!(
            "Space on Hide verified: {} (want true)\n",
            window.get_hide_verified()
        );
        press(" ".into());
        tab();
        tab();
        press(" ".into());
        log += &format!("Space on Name: order {} (want 1)\n", window.get_order());
        tab();
        press(" ".into());
        log += &format!("Space on Groups: order {} (want 2)\n", window.get_order());
        tab();
        tab();
        press(" ".into());
        log += &format!("Space on Week: {} bars (want 7)\n", window.get_bars().row_count());
        // Past the two longer times and the sum, on the chart.
        (0..4).for_each(|_| tab());
        press(Key::LeftArrow.into());
        press(Key::LeftArrow.into());
        press(Key::Return.into());
        log += &format!("Left twice, Enter: bar {}, '{}' (want 4 and a day)\n", window.get_bar_chosen(), window.get_headline());
        press(Key::Return.into());
        log += &format!("Enter again: bar {} (want -1)\n", window.get_bar_chosen());
        // On to the first heading, past the note. Folding keeps the keyboard there.
        press(Key::DownArrow.into());
        window.window().take_snapshot().expect("list");
        slint::platform::update_timers_and_animations();
        let items = || items().len();
        let before = items();
        press(" ".into());
        let folded = items();
        press(" ".into());
        log += &format!("Space on a heading, twice: {before}, {folded}, {} (want fewer, then the same)\n", items());
        press(Key::DownArrow.into());
        let weak = window.as_weak();
        Timer::single_shot(Duration::from_millis(300), move || {
            let window = weak.unwrap();
            let text: SharedString = Key::Return.into();
            window
                .window()
                .dispatch_event_with_result(WindowEvent::KeyPressed { text })
                .expect("key");
            log += &format!("Down, Enter: opened app {} (want 4 in the demo)\n", window.get_open());
            // The row's menu, then "Search the web" and its question, with keys alone.
            window.set_open(-1);
            let press = |key: Key| {
                window.window().take_snapshot().expect("menu");
                slint::platform::update_timers_and_animations();
                window.window().dispatch_event_with_result(WindowEvent::KeyPressed { text: key.into() }).expect("key");
                slint::platform::update_timers_and_animations();
                (window.get_menu_app(), window.get_search_asking(), window.global::<crate::Theme>().get_asking())
            };
            for last in [Key::Escape, Key::Return] {
                let opened = press(Key::Menu);
                let down = press(Key::DownArrow);
                log += &format!("Menu key {opened:?}, Down {down:?}, Enter {:?}, then {:?}, message '{}'\n", press(Key::Return), press(last), window.get_toast());
                window.window().take_snapshot().expect("list");
            }
            log += "(want (4, false, true) twice, (-1, true, true), (-1, false, false))\n";
            // The question about the VPN: Escape and Enter both keep it on.
            window.set_open(-1);
            let mullvad = self::items().into_iter().find(|item| item.app.name == crate::sample::MULLVAD).expect("Mullvad").app.id;
            for (name, key) in [("Escape", Key::Escape), ("Enter", Key::Return)] {
                window.invoke_flip(mullvad);
                let asked = window.global::<crate::Theme>().get_asking();
                window.window().take_snapshot().expect("question");
                slint::platform::update_timers_and_animations();
                let text: SharedString = key.into();
                window
                    .window()
                    .dispatch_event_with_result(WindowEvent::KeyPressed { text })
                    .expect("key");
                let still = window.global::<crate::Theme>().get_asking();
                log += &format!("VPN question, {name}: asked {asked}, still asking {still}, message '{}' (want true, false, '')\n", window.get_toast());
            }
            fs::write(folder().join("keys.txt"), log).unwrap();
            slint::quit_event_loop().unwrap();
        });
    });
    slint::run_event_loop()
}

/// The List view with the keyboard and the pointer alone.
#[cfg(feature = "software")]
fn rows() -> Result<(), PlatformError> {
    use slint::{LogicalPosition, SharedString, platform::{Key, PointerEventButton, WindowEvent}};
    let (window, _) = open(false, 10, from(), Some(&folder()))?;
    window.show()?;
    window.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
    window.invoke_show_list(true);
    Timer::single_shot(Duration::from_millis(1500), move || {
        let draw = || {
            window.window().take_snapshot().expect("drawing");
            slint::platform::update_timers_and_animations();
            window.window().take_snapshot().expect("drawing");
        };
        let press = |text: SharedString| {
            window.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            window.window().dispatch_event(WindowEvent::KeyReleased { text });
            draw();
        };
        draw();
        let mut log = format!("{}, {}\n", window.get_headline(), window.get_subline());
        // Every row that is there is in the list, wherever it is scrolled to.
        let count = window.get_link_count();
        let in_view = || {
            let mut rows: Vec<_> = window.get_links().iter().map(|link| link.index).filter(|&index| index >= 0).collect();
            rows.sort();
            rows
        };
        let mut seen = std::collections::BTreeSet::new();
        for top in (0..=count * 28).step_by(200) {
            window.set_link_scrolled(-(top as f32).min((count * 28) as f32 - window.get_link_seen()).max(0.0));
            draw();
            seen.extend(in_view());
        }
        window.set_link_scrolled(0.0);
        draw();
        log += &format!("rows seen while scrolling: {} of {count}\n", seen.len());
        // Tab: two pages, view, search, two filters, eleven headings at most, then the rows.
        for _ in 0..30 {
            press(Key::Tab.into());
            press(Key::End.into());
            if window.get_link_scrolled() < 0.0 { break; }
        }
        log += &format!("End: last row in view {}\n", in_view().last() == Some(&(count - 1)));
        press(Key::Return.into());
        log += &format!("Enter: details open {}\n", window.get_link_open() >= 0);
        press(Key::Return.into());
        log += &format!("Enter again: details closed {}\n", window.get_link_open() < 0);
        window.set_unknown_only(true);
        window.invoke_refresh();
        draw();
        // A single row is less than the view, and must be drawn all the same.
        let shot = window.window().take_snapshot().expect("drawing");
        let bright = shot.as_slice().chunks(shot.width() as usize).skip(190).take(24).flatten().filter(|pixel| pixel.r > 200).count();
        log += &format!("its row is drawn: {}\n", bright > 50);
        log += &format!("not identified: {:?} of {}, scrolled {}\n", in_view(), window.get_link_count(), window.get_link_scrolled());
        window.set_unknown_only(false);
        window.invoke_refresh();
        draw();
        window.invoke_copy_link(0);
        let text = COPIED.take();
        log += &format!("copied {} facts, message '{}'\n", text.lines().count(), window.get_toast());
        // Pointing at the list holds the order, and leaving lets it go.
        let position = LogicalPosition::new(600.0, 400.0);
        window.window().dispatch_event(WindowEvent::PointerMoved { position });
        draw();
        log += &format!("held {}\n", window.get_subline().contains("order waits"));
        window.window().dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
        window.window().dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
        draw();
        log += &format!("click: details open {}\n", window.get_link_open() >= 0);
        window.invoke_show_app_of_link();
        log += &format!("show the app: list {}, app {}\n", window.get_listing(), window.get_open() >= 0);
        fs::write(folder().join("rows.txt"), log).unwrap();
        slint::quit_event_loop().unwrap();
    });
    slint::run_event_loop()
}

/// The Ports page: folding, scrolling, the keyboard and the details.
#[cfg(feature = "software")]
fn doors() -> Result<(), PlatformError> {
    use slint::{SharedString, platform::{Key, WindowEvent}};
    let (window, _) = open(false, 10, from(), Some(&folder()))?;
    window.show()?;
    window.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
    window.set_view(1);
    Timer::single_shot(Duration::from_millis(1500), move || {
        let draw = || {
            window.window().take_snapshot().expect("drawing");
            slint::platform::update_timers_and_animations();
            window.window().take_snapshot().expect("drawing");
        };
        let press = |key: Key| {
            let text: SharedString = key.into();
            window.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            window.window().dispatch_event(WindowEvent::KeyReleased { text });
            draw();
        };
        draw();
        window.set_ports_scrolled(0.0);
        draw();
        let folded = window.get_ports_height();
        let many = window.get_port_rows().iter().find(|row| row.index >= 0 && row.numbers.iter().any(|cell| cell.kind == 2)).map(|row| (row.index, row.height)).expect("an app with many ports");
        let pick = |window: &MainWindow| window.get_port_rows().iter().find(|row| row.index == many.0).and_then(|row| row.numbers.iter().find(|cell| cell.kind == 2).map(|cell| cell.pick)).expect("more or fewer");
        let start = std::time::Instant::now();
        window.invoke_choose_port(many.0, pick(&window));
        let took = start.elapsed();
        draw();
        let count = window.get_ports_count();
        let mut log = format!("{count} rows; {folded} high, {} unfolded\n", window.get_ports_height());
        let mut seen = std::collections::BTreeSet::new();
        let mut top = 0.0;
        while top <= window.get_ports_height() {
            window.set_ports_scrolled(-top.min(window.get_ports_height() - window.get_ports_seen()).max(0.0));
            draw();
            seen.extend(window.get_port_rows().iter().map(|row| row.index).filter(|index| *index >= 0));
            top += 200.0;
        }
        log += &format!("rows seen while scrolling: {} of {count}\n", seen.len());
        window.set_ports_scrolled(0.0);
        draw();
        window.invoke_choose_port(many.0, pick(&window));
        draw();
        log += &format!("folded again: {}\n", window.get_ports_height() == folded);
        // A name that is cut off shows in full while someone points at its row.
        let rows = window.get_port_rows();
        let (at, mut row) = rows.iter().enumerate().find(|(_, row)| row.kind == 1 && row.index >= 0).expect("an app");
        let size = window.window().size().to_logical(window.window().scale_factor());
        let name = "a_control_and_monitoring_service_with_a_very_long_name_that_never_fits_into_any_row_of_this_page_not_even_in_a_wide_window_like_this_one".to_string();
        row.name = name.clone().into();
        rows.set_row_data(at, row);
        draw();
        let mut found = Vec::new();
        for y in (100..size.height as i32).step_by(20) {
            let position = slint::LogicalPosition::new(size.width * 0.3, y as f32);
            window.window().dispatch_event(WindowEvent::PointerMoved { position });
            draw();
            found.push(window.global::<crate::Hover>().get_text() == name.as_str());
        }
        log += &format!("full name: shown {}, gone afterwards {}\n", found.contains(&true), window.global::<crate::Hover>().get_text() == "");
        window.window().dispatch_event(WindowEvent::PointerExited);
        // Tab: three pages, Save report, and the first app.
        (0..5).for_each(|_| press(Key::Tab));
        press(Key::Return);
        log += &format!("Enter: details {}, '{}', {} facts\n", window.get_port_open(), window.get_port_title(), window.get_port_facts().row_count());
        press(Key::RightArrow);
        press(Key::Return);
        log += &format!("Right, Enter: '{}'\n", window.get_port_title());
        if window.get_port_warns() {
            window.invoke_know_port(true);
            let quiet = !window.get_port_warns() && window.get_port_known();
            window.invoke_know_port(false);
            log += &format!("I know this app: quiet {quiet}, and back {}\n", window.get_port_warns());
        }
        window.invoke_copy_port();
        log += &format!("copied {} facts\n", COPIED.take().lines().count());
        window.invoke_show_app_of_port();
        draw();
        log += &format!("show the app: view {}, app {}\n", window.get_view(), window.get_open() >= 0);
        if took > Duration::from_millis(50) {
            log += &format!("SLOW: unfolding took {took:?}\n");
        }
        fs::write(folder().join("doors.txt"), log).unwrap();
        slint::quit_event_loop().unwrap();
    });
    slint::run_event_loop()
}

/// Goes down a long list with the arrow keys and with Tab, and back up. Rows are made
/// only when they come into view, and the keyboard must not get lost on the way.
#[cfg(feature = "software")]
fn long() -> Result<(), PlatformError> {
    use slint::{SharedString, platform::Key, platform::WindowEvent};
    let (window, _) = open(false, 10, from(), None)?;
    window.show()?;
    window.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
    let tabs = |n: usize| vec![Key::Tab; n];
    let mut keys = tabs(18);
    keys.extend(vec![Key::DownArrow; 40]);
    keys.push(Key::Return);
    // Each app has two stops: the row and its switch.
    keys.extend(tabs(60));
    keys.push(Key::Return);
    keys.extend(vec![Key::UpArrow; 65]);
    keys.push(Key::Return);
    let timer = Rc::new(Timer::default());
    let (mine, mut at, mut log) = (timer.clone(), 0, String::new());
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(12), move || {
        // Drawing makes the rows that have come into view.
        window.window().take_snapshot().expect("drawing");
        let Some(&key) = keys.get(at) else {
            fs::write(folder().join("long.txt"), &log).unwrap();
            mine.stop();
            slint::quit_event_loop().unwrap();
            return;
        };
        at += 1;
        let text: SharedString = key.into();
        window.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        window.window().dispatch_event(WindowEvent::KeyReleased { text });
        if key == Key::Return {
            let (open, first) = (window.get_open(), -window.get_scrolled());
            log += &format!("opened app {open} with the list at {first} (want 56, 176, 44)\n");
        }
    });
    slint::run_event_loop()
}

/// Leaves a start unfinished, then takes a picture of the next one.
#[cfg(feature = "software")]
fn safe() -> Result<(), PlatformError> {
    let _ = safety::Opening::begin(&folder());
    let (opening, unfinished) = safety::Opening::begin(&folder());
    let (window, ..) = crate::prepare(&folder(), unfinished, from())?;
    window.show()?;
    picture(&window, "safe-start");
    opening.finished();
    Ok(())
}

/// Closing starts the 3-second limit. The sleep stands for a freeze.
#[cfg(feature = "software")]
fn stuck() -> Result<(), PlatformError> {
    let (window, ..) = crate::prepare(&folder(), false, from())?;
    window.show()?;
    let close = slint::platform::WindowEvent::CloseRequested;
    let _ = window.window().dispatch_event_with_result(close);
    std::thread::sleep(Duration::from_secs(20));
    Ok(())
}

#[cfg(feature = "software")]
/// Pictures of a tube being blocked and allowed again, in real time.
fn moves(window: MainWindow, traffic: crate::Shared, scale: f32, step: usize) {
    if step == 8 {
        slint::quit_event_loop().unwrap();
        return;
    }
    let way = ["split", "join"][step / 4];
    let name = format!("{way}-{}-{:.0}", step % 4, scale * 100.0);
    if step % 4 == 0 {
        // Two looks at the window, so that a switch moves from where it was.
        window.window().take_snapshot().expect("before");
        window.invoke_flip(1);
        window.window().take_snapshot().expect("start");
    }
    let seconds = [0.07, 0.13, 0.2, 1.0][step % 4];
    Timer::single_shot(Duration::from_secs_f32(seconds), move || {
        let view = crate::in_view(&window, &traffic.borrow());
        traffic.borrow_mut().pass(seconds.into(), view);
        picture(&window, &name);
        moves(window, traffic, scale, step + 1);
    });
}

fn picture(window: &MainWindow, name: &str) {
    let shot = window.window().take_snapshot().expect("picture");
    let size = [shot.width().to_le_bytes(), shot.height().to_le_bytes()].concat();
    let bytes = [&size, shot.as_bytes()].concat();
    fs::write(folder().join(format!("{name}.rgba")), bytes).unwrap();
}

fn cycles() -> Result<(), PlatformError> {
    // Nobody sees what a program without a console says, so it goes into a file.
    std::panic::set_hook(Box::new(|why| _ = fs::write(folder().join("panic.txt"), why.to_string())));
    let log = Rc::new(RefCell::new(String::new()));
    let count = env::var("ALEFWALL_TRIAL_CYCLES")
        .ok()
        .and_then(|n| n.parse().ok());
    next(0, count.unwrap_or(50), log.clone());
    slint::run_event_loop_until_quit()?;
    fs::write(folder().join("cycles.txt"), &*log.borrow()).unwrap();
    Ok(())
}

fn next(cycle: usize, count: usize, log: Rc<RefCell<String>>) {
    if cycle == count {
        slint::quit_event_loop().unwrap();
        return;
    }
    let (window, _) = open(true, 10, from(), None).expect("window");
    window.show().expect("show");
    type Step = fn(&MainWindow);
    const STEPS: [Step; 9] = [
        |w| w.window().set_size(PhysicalSize::new(760, 560)),
        |w| w.set_open(1),
        |w| w.window().set_size(PhysicalSize::new(1600, 1000)),
        |w| w.set_bars_kind(2),
        |w| w.set_hide_verified(true),
        |w| w.set_view(1),
        |w| w.set_view(2),
        |w| w.set_view(0),
        |w| w.set_open(-1),
    ];
    for (i, step) in STEPS.into_iter().enumerate() {
        let weak = window.as_weak();
        Timer::single_shot(Duration::from_millis(40 * (i as u64 + 1)), move || {
            let window = weak.unwrap();
            step(&window);
            window.invoke_refresh();
        });
    }
    Timer::single_shot(Duration::from_millis(420), move || {
        window.hide().expect("hide");
        drop(window);
        Timer::single_shot(Duration::from_millis(60), move || {
            log.borrow_mut().push_str(&{
                let now = safety::usage();
                let (kb, gdi, user) = (now.private_kb, now.gdi, now.user);
                format!("{} {kb} {gdi} {user} {}\n", cycle + 1, now.handles)
            });
            next(cycle + 1, count, log);
        });
    });
}

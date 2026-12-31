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

use slint::{ComponentHandle, Model, PhysicalSize, PlatformError, Timer};
use windows::Win32::{
    Foundation::HANDLE,
    System::{
        StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_NAME},
        Threading::GetCurrentThreadId,
    },
};

use alefwall_core::conflicts::Conflicts;

mod memory;
mod sampler;
mod smooth;
pub use smooth::{Part, cause, asked_early, lit, paced, stepped};

use crate::{From, MainWindow, open, safety};

pub fn run() -> Result<(), PlatformError> {
    let check = env::var("ALEFWALL_TRIAL").unwrap_or_default();
    #[cfg(feature = "software")]
    if ["shots", "keys", "safe", "stuck", "bench", "long", "look", "rows", "doors", "guard", "skips"].contains(&check.as_str()) {
        headless::start();
        return match check.as_str() {
            "shots" => shots(),
            "keys" => keys(),
            "bench" => bench(),
            "long" => long(),
            "look" => look(),
            "guard" => guard(),
            "rows" => rows(),
            "doors" => doors(),
            "skips" => skips(),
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
    if check == "certificate" {
        // Windows' own window, for the file in ALEFWALL_TRIAL_FILE. Only on the test desktop.
        let (_, paper) = alefwall_core::signature::check_fully(env::var("ALEFWALL_TRIAL_FILE").unwrap_or_default().as_ref());
        crate::show::certificate_now(&paper.expect("a signed file"));
        return Ok(());
    }
    // The real way to open the window does this itself.
    if ["report", "cycles", "stay"].contains(&check.as_str()) {
        crate::backend().select()?;
    }
    match check.as_str() {
        "report" => report(),
        "cycles" => cycles(),
        "stay" => {
            let (window, traffic) = crate::prepare(&folder(), false, from())?;
            let _beat = crate::motion::start(&window, traffic);
            window.run()
        }
        _ => crate::launch(folder()),
    }
}

/// Hours in minutes: a pause is as many times shorter as ALEFWALL_TRIAL_HURRY says.
pub fn hurried(pause: Duration) -> Duration {
    pause / number("ALEFWALL_TRIAL_HURRY").unwrap_or(1)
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
    crate::my_data::reading(number::<u8>("ALEFWALL_TRIAL_NODATA").is_none());
    crate::live::lines::listing(number::<u8>("ALEFWALL_TRIAL_LIST").is_some());
    let mut source = crate::live::source(here, Default::default());
    let mut data = false;
    let (mut times, mut log) = (Vec::new(), format!("ready after {} ms\n", start.elapsed().as_millis()));
    let looks = number("ALEFWALL_TRIAL_LOOKS").unwrap_or(25);
    for turn in 0..looks {
        let start = std::time::Instant::now();
        let world = source();
        times.push(start.elapsed().as_micros());
        data |= world.moved.is_some();
        if [0, 2, looks - 1].contains(&turn) {
            let shown: Vec<_> = world.order.iter().copied().filter(|&app| world.apps[app].shown).collect();
            let count = |f: &dyn Fn(&crate::book::App) -> bool| shown.iter().filter(|&&i| f(&world.apps[i])).count();
            let live = world.live.as_ref().expect("live");
            log += &format!(
                "look {turn}: {} apps shown, {} online, {} with a valid signature, {} unsigned, {} not checked, \
                 {} still being read, {} with an icon path, {} without a program; VPN {:?}, {} skip it, {} use it fully, \
                 {} partly, speed known {}, {} on the verified list; not checked because: {:?}\n",
                shown.len(), live.online,
                count(&|a| matches!(a.signature, Signature::Valid(_))), count(&|a| a.signature == Signature::None),
                count(&|a| a.signature == Signature::Unknown), count(&|a| a.maker.starts_with("Checking")),
                count(&|a| !a.icon.is_empty()), count(&|a| a.name == "Unknown program"), live.vpn,
                world.skipping_vpn(&State::default()), count(&|a| a.vpn.as_deref() == Some("Used")),
                count(&|a| a.vpn.as_deref() == Some("Not used by all")), !live.total.is_empty(),
                count(&|a| a.verified(false)),
                shown.iter().map(|&i| world.apps[i].unchecked).filter(|why| !why.is_empty()).map(|why| why.chars().take(48).collect::<String>()).collect::<Vec<_>>(),
            );
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    if let Some(service) = service {
        // With a practice service: how it went, and that a click reaches it.
        let page = |key: &str| history.lock().unwrap().diary.page(key).is_some();
        log += &format!("service: {}\nold app here {}, service itself here {}\n", service.health().words(), page("old app"), history.lock().unwrap().diary.apps().any(|(key, _)| key.ends_with("alefwall-service.exe")));
        history.lock().unwrap().set_keep(number("ALEFWALL_TRIAL_DAYS").unwrap_or(92));
        log += &format!("keeps {} days\nmy data read {data}\n", history.lock().unwrap().keep());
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

/// Where the rules go, and where they come from.
pub fn ask_rules(export: bool) -> Option<PathBuf> {
    Some(if export { folder() } else { folder().join("Alefwall rules.json") })
}

/// "Save report" with Windows' own question for a folder: once cancelled, then twice answered.
fn report() -> Result<(), PlatformError> {
    use windows::{
        Win32::{Foundation::{LPARAM, WPARAM}, UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_COMMAND}},
        core::w,
    };
    let (window, traffic) = crate::prepare(&folder(), false, from())?;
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

/// Everything that is worth a look is fine.
fn all_fine(w: &MainWindow) {
    for item in items().into_iter().filter(|item| item.kind == 4) {
        w.invoke_this_is_fine(item.app.id, item.about);
    }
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
const SCREENS: [Screen; 52] = [
    ("activity", |w| {
        w.set_tech(false);
        w.set_order(0);
        w.set_bars_kind(0);
        w.set_quiet_shown(false);
        w.invoke_choose_bar(-1);
    }),
    ("bar", |w| {
        // The mouse on a bar in which everything occurs.
        let width = w.window().size().width as f32 / w.window().scale_factor();
        let position = slint::LogicalPosition::new(width * 0.8, 230.0);
        let _ = w.window().dispatch_event_with_result(slint::platform::WindowEvent::PointerMoved { position });
    }),
    ("hour", |w| {
        let _ = w.window().dispatch_event_with_result(slint::platform::WindowEvent::PointerExited);
        w.invoke_choose_bar(19);
    }),
    ("day", |w| w.invoke_choose_bar(24)),
    ("week", |w| {
        w.invoke_choose_bar(-1);
        w.set_bars_kind(1);
    }),
    ("month", |w| w.set_bars_kind(2)),
    ("year", |w| w.set_bars_kind(3)),
    ("year-short", |w| {
        // Totals are kept for three months only.
        w.set_keep(92);
        let bars = w.get_bars();
        (0..9).filter_map(|at| Some((at, bars.row_data(at)?))).for_each(|(at, bar)| bars.set_row_data(at, crate::Bar { down: 0.0, up: 0.0, unknown: true, look: false, ..bar }));
    }),
    ("name", |w| {
        w.set_keep(366);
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
    ("settings-saved", |w| {
        w.set_live(true);
        w.set_kept_shown(true);
    }),
    ("settings-asking", |w| {
        w.set_live(false);
        w.set_kept_shown(false);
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
    // Down to what has ended.
    ("list-ended", |w| {
        w.set_link_scrolled(-760.0);
        w.invoke_see_links();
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
    ("data", |w| {
        w.invoke_close_port();
        w.set_data_by_app(false);
        w.set_data_received(false);
        w.set_data_today(false);
        w.set_view(3);
        w.invoke_refresh();
    }),
    ("data-company", |w| {
        w.invoke_open_data(1);
    }),
    ("data-apps", |w| {
        w.invoke_data_back();
        w.set_data_by_app(true);
        w.set_data_received(true);
        w.set_data_today(true);
        w.invoke_refresh();
    }),
    ("data-rest", |w| w.invoke_open_data(5)),
    ("search-question", |w| {
        w.invoke_data_back();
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
        let first = w.get_items().iter().find(|item| item.kind == 2).map_or(-1, |item| item.app.id);
        menu_of(w, first);
    }),
    ("long-name", |w| {
        w.invoke_close_question();
        let items = w.get_items();
        // In a low window that row is below the edge, and only rows on screen are in the list.
        let Some(at) = items.iter().position(|item| item.app.name == "Chrome") else {
            assert!((w.window().size().height as f32) < 700.0 * w.window().scale_factor(), "Chrome");
            return;
        };
        let mut item = items.row_data(at).unwrap();
        item.app.name = "a_control_and_monitoring_service_with_a_long_name".into();
        let y = 167.0 + item.y;
        items.set_row_data(at, item);
        let _ = w.window().take_snapshot();
        let position = slint::LogicalPosition::new(330.0, y);
        let _ = w.window().dispatch_event_with_result(slint::platform::WindowEvent::PointerMoved { position });
    }),
    ("proof", |w| {
        w.invoke_close_question();
        w.set_open(1);
        prove(w, 0, "Verified", "Windows checked the signature on this file, and the signer is on Alefwall's list.", &[
            ("Signed by", "Example Software, Inc."), ("Confirmed by", "Example Trusted Code Signing CA 2021"), ("Signed on", "18 November 2026"),
            ("File", "C:\\Program Files\\Example\\Application\\example.exe"),
        ]);
    }),
    ("proof-unchecked", |w| prove(w, 1, "Not checked", alefwall_core::verified::Doubt::Replaced.words(), &[("File", "C:\\Users\\Someone\\AppData\\Local\\Example\\app-1.0.9179\\example.exe")])),
    ("proof-long", |w| {
        let (name, path) = ("Long Name ".repeat(20), format!("C:\\{}\\example.exe", "long_folder_without_spaces".repeat(8)));
        prove(w, 2, "Signature not valid", "The file has a signature, but Windows doesn't accept it. The file may have been changed, or its maker's certificate isn't trusted.", &[
            ("Signed by", &name), ("Confirmed by", &name), ("How", "Signed through Windows' own list of files, not in the file itself."), ("File", &path),
        ]);
    }),
    ("save-report", |w| {
        w.invoke_close_question();
        w.set_saving(true);
        w.global::<crate::Theme>().set_asking(true);
    }),
    ("show-menu", |w| {
        w.set_saving(false);
        w.set_open(-1);
        w.invoke_open_drop(3, w.window().size().to_logical(w.window().scale_factor()).width - 160.0, 380.0);
    }),
    ("status-help", |w| {
        w.invoke_close_drop();
        w.invoke_close_question();
        w.set_open(-1);
        PRETEND.set(crate::live::Health::Away);
        w.invoke_refresh();
        w.set_status_helped(true);
    }),
    ("status-fine", |w| {
        PRETEND.set(crate::live::Health::None);
        w.invoke_refresh();
        all_fine(w);
    }),
    ("welcome", |w| {
        w.invoke_delete_history();
        w.set_history_note("".into());
        crate::welcome(w);
    }),
    ("welcome-block", |w| w.set_welcome_block(true)),
];

/// The window with a practice guard, which filters nothing: every click that is for it, what
/// the window says then, and a picture of each. ALEFWALL_TRIAL_GUARD says where the guard is.
#[cfg(feature = "software")]
fn guard() -> Result<(), PlatformError> {
    use slint::platform::Key;
    let scale = number("ALEFWALL_TRIAL_SCALE").unwrap_or(1.0);
    let width = number("ALEFWALL_TRIAL_WIDTHS").unwrap_or(1200.0);
    let height = number("ALEFWALL_TRIAL_HEIGHT").unwrap_or(760.0);
    let (window, traffic) = open(true, from(), Some(&folder()))?;
    window.global::<crate::Theme>().set_motion(false);
    let _ = window.window().dispatch_event_with_result(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale });
    window.window().set_size(PhysicalSize::new((width * scale) as u32, (height * scale) as u32));
    window.show()?;
    let find = |_: &MainWindow, name: &str| items().iter().find(|item| item.app.name.contains(name)).map_or(-1, |item| item.app.id);
    type Step = (&'static str, fn(&MainWindow, &dyn Fn(&MainWindow, &str) -> i32));
    // Turned on, and then the test ends this window as a crash would, or leaves it alone.
    let net: [Step; 3] = [
        ("before", |_, _| {}),
        ("turned on", |w, find| {
            // From the second time on it is marked already.
            if items().iter().any(|item| item.app.marked) {
                w.invoke_turn_on();
            } else {
                w.invoke_close_question();
                w.invoke_flip(find(w, "Chrome"));
                draw(w);
                press(w, Key::Return);
            }
        }),
        ("nobody", |_, _| {}),
    ];
    let steps: [Step; 51] = [
        ("begun off", |w, _| {
            // The mode is only said when nothing else has to be.
            all_fine(w);
            crate::welcome(w);
            w.invoke_begin(false);
        }),
        ("off", |_, _| {}),
        // By pointer, and then by keyboard alone.
        ("asked", |w, find| switch_of(w, find(w, "Chrome"))),
        ("closed", |w, _| {
            press(w, Key::Escape);
            press(w, Key::Menu);
        }),
        // The same from the menu of a row on My data, where it is the last line.
        ("asked on My data", |w, find| {
            w.invoke_close_question();
            w.set_view(3);
            w.set_data_by_app(true);
            w.invoke_refresh();
            menu_of(w, find(w, "Chrome"));
            press(w, Key::UpArrow);
            press(w, Key::Return);
        }),
        ("closed on My data", |w, _| {
            press(w, Key::Escape);
            press(w, Key::Menu);
        }),
        ("chosen", |w, find| {
            w.set_view(0);
            w.invoke_close_question();
            w.invoke_flip(find(w, "Chrome"));
            draw(w);
            press(w, Key::DownArrow);
            press(w, Key::Return);
        }),
        ("details marked", |w, find| w.set_open(find(w, "Chrome"))),
        ("on", |w, _| {
            w.set_open(-1);
            w.invoke_turn_on();
        }),
        ("not yet", |w, _| w.invoke_close_question()),
        ("too soon", |w, _| {
            // A key that is still held from the question before.
            draw(w);
            press(w, Key::Return);
        }),
        ("kept", |w, _| press(w, Key::Return)),
        ("two", |w, find| w.invoke_flip(find(w, "Steam"))),
        ("undoing", |w, _| w.invoke_undo()),
        ("undone", |_, _| {}),
        ("again", |w, _| w.invoke_undo()),
        ("details", |w, find| w.set_open(find(w, "Chrome"))),
        ("fixed", |w, find| w.set_open(find(w, "Windows services"))),
        ("list of blocked", |w, _| {
            w.set_open(-1);
            w.set_filter(1);
        }),
        ("paused", |w, _| {
            w.set_filter(0);
            w.invoke_guard_act();
        }),
        ("resumed", |w, _| w.invoke_guard_act()),
        ("settings", |w, _| w.set_view(2)),
        ("shield", |w, _| w.invoke_flip_shield(0, true)),
        ("shield more", |w, _| w.invoke_flip_shield(2, true)),
        ("shield less", |w, _| w.invoke_flip_shield(2, false)),
        ("shield off", |w, _| w.invoke_flip_shield(0, false)),
        ("saved", |w, _| w.invoke_export_rules()),
        ("forgotten", |w, _| w.invoke_forget_rules()),
        ("loading", |w, _| w.invoke_import_rules()),
        ("loaded", |w, _| {
            w.set_importing(false);
            w.global::<crate::Theme>().set_asking(false);
            w.invoke_add_rules();
        }),
        ("long pause", |w, _| w.invoke_long_pause()),
        ("turned off", |w, _| w.invoke_turn_off()),
        ("unblocking", |w, find| {
            w.set_view(0);
            w.invoke_flip(find(w, "Chrome"));
            w.invoke_flip(find(w, "Steam"));
        }),
        ("allowed", |_, _| {}),
        ("asked again", |w, find| w.invoke_flip(find(w, "Steam"))),
        ("together", |w, _| press(w, Key::Return)),
        ("read", |_, _| {}),
        ("not kept", |w, _| {
            press(w, Key::DownArrow);
            press(w, Key::Return);
        }),
        ("freed", |w, find| {
            w.invoke_flip(find(w, "Steam"));
        }),
        ("begun on", |w, _| {
            crate::welcome(w);
            w.invoke_begin(true);
        }),
        ("kept again", |w, _| {
            draw(w);
            press(w, Key::Return);
        }),
        ("kept at last", |w, _| press(w, Key::Return)),
        // Somebody has chosen already, so it goes away by itself.
        ("not asked", |w, _| {
            crate::welcome(w);
            w.invoke_guard_spoke();
        }),
        // Other devices and one app, with made-up rules.
        ("ports", |w, _| w.set_view(1)),
        ("port", |w, _| port_of(w, "setup_helper")),
        ("stopping", |w, _| w.invoke_change_devices(false)),
        ("stopped", |_, _| {}),
        ("stopped in settings", |w, _| w.set_view(2)),
        ("allowing", |w, _| w.invoke_allow_all_devices()),
        ("allowed again", |_, _| {}),
        ("port again", |w, _| w.set_view(1)),
    ];
    let steps = match env::var("ALEFWALL_TRIAL_NET").as_deref() {
        Ok("look") => net[..1].to_vec(),
        Ok(_) => net.to_vec(),
        Err(_) => steps.to_vec(),
    };
    // The made-up rules may have changed, which only Ports shows.
    let (weak, news) = (window.as_weak(), Timer::default());
    news.start(slint::TimerMode::Repeated, Duration::from_millis(300), move || {
        if let Some(window) = weak.upgrade().filter(|window| window.get_view() == 1) {
            traffic.borrow_mut().listen();
            window.invoke_refresh();
        }
    });
    let weak = window.as_weak();
    std::thread::spawn(move || {
        let mut log = String::new();
        std::thread::sleep(Duration::from_millis(900));
        for (name, step) in steps {
            let _ = weak.upgrade_in_event_loop(move |window| {
                window.set_toast("".into());
                step(&window, &find);
                window.invoke_refresh();
            });
            // Long enough for the approving program, which is started anew each time.
            // Unblocking first waits for another app, so that one question is enough.
            std::thread::sleep(Duration::from_millis(if name == "nobody" { 63_000 } else if name == "stopped" { 7000 } else if name == "too soon" { 700 } else if matches!(name, "kept" | "read" | "kept again") { 1700 } else if matches!(name, "undone" | "allowed" | "together" | "freed" | "stopped" | "allowed again") { 3000 } else { 1200 }));
            let (say, said) = std::sync::mpsc::channel();
            let _ = weak.upgrade_in_event_loop(move |window| {
                let mut log_question = String::new();
                let held: Vec<_> = items().iter().filter(|item| item.app.blocked || item.app.chosen).map(|item| format!("{}{}", item.app.name, if item.app.blocked { "" } else { "?" })).collect();
                let words = [window.get_guard_title(), window.get_guard_note(), window.get_guard_button(), window.get_guard_wait(), window.get_toast(), window.get_import_summary()];
                let id = window.get_menu_app();
                let of = items().iter().find(|item| id >= 0 && item.app.id == id).map(|item| item.app.name.to_string()).unwrap_or_default();
                let row = items().iter().find(|item| item.app.marked).map(|item| item.app.doing.to_string()).unwrap_or_default();
                log_question.push_str(&format!("{name} question: {} | {} | {} | {of} | {row} | {}\n", window.get_block_asking() || window.get_confirming(), window.get_block_name(), window.get_block_text(), window.get_status_button()));
                if window.get_view() == 1 || name.contains("setting") || name.contains("allow") {
                    log_question.push_str(&format!("{name} port: {} | {} | {} | {} | {}\n", window.get_port_link().app, window.get_port_offer(), window.get_port_reach(), window.get_port_offer_note().replace('\n', " "), window.get_stopped_devices()));
                }
                let shield = if window.get_shield_on() { format!(" | shield {:?}", [window.get_shield_search().on, window.get_shield_widgets().on, window.get_shield_feedback().on]) } else { String::new() };
                let _ = say.send(log_question + &format!("{name}: {} | {}{shield}\n{name} status: {} | {} | {}\n", words.join(" | ").replace('\n', " "), held.join(", "), window.get_headline(), window.get_subline(), if window.get_welcome() { "asking" } else { "open" }));
                picture(&window, &name.replace(' ', "-"));
            });
            log += &said.recv_timeout(Duration::from_secs(5)).unwrap_or_default();
            if name == "turned on" {
                fs::write(folder().join("turned-on.txt"), &log).unwrap();
            }
        }
        fs::write(folder().join("guard.txt"), log).unwrap();
        let _ = slint::invoke_from_event_loop(|| slint::quit_event_loop().unwrap());
    });
    slint::run_event_loop()
}

#[cfg(feature = "software")]
fn draw(window: &MainWindow) {
    window.window().take_snapshot().expect("drawing");
    slint::platform::update_timers_and_animations();
    window.window().take_snapshot().expect("drawing");
}

#[cfg(feature = "software")]
fn press(window: &MainWindow, key: slint::platform::Key) {
    let text: slint::SharedString = key.into();
    for event in [slint::platform::WindowEvent::KeyPressed { text: text.clone() }, slint::platform::WindowEvent::KeyReleased { text }] {
        let _ = window.window().dispatch_event_with_result(event);
    }
    draw(window);
}

/// The menu of this app's row on My data, wherever the row is.
#[cfg(feature = "software")]
fn menu_of(window: &MainWindow, app: i32) {
    let size = window.window().size().to_logical(window.window().scale_factor());
    draw(window);
    for y in (150..size.height as i32 - 20).step_by(12) {
        right_click(window, size.width - 200.0, y as f32);
        draw(window);
        if window.get_menu_app() == app {
            return;
        }
        window.invoke_close_question();
        draw(window);
    }
}

/// Opens the first port of this app.
#[cfg(feature = "software")]
fn port_of(window: &MainWindow, name: &str) {
    use slint::Model;
    draw(window);
    if let Some(row) = window.get_port_rows().iter().find(|row| row.kind == 1 && row.name.to_lowercase().replace(' ', "_").contains(name)) {
        window.invoke_choose_port(row.index, 0);
    }
}

/// A click on the switch of this app's row, wherever the row is.
#[cfg(feature = "software")]
fn switch_of(window: &MainWindow, app: i32) {
    use slint::platform::{PointerEventButton, WindowEvent};
    let size = window.window().size().to_logical(window.window().scale_factor());
    let name = items().iter().find(|item| item.app.id == app).map(|item| item.app.name.clone()).unwrap_or_default();
    draw(window);
    for y in (330..size.height as i32 - 20).step_by(6) {
        let (position, button) = (slint::LogicalPosition::new(size.width - 56.0, y as f32), PointerEventButton::Left);
        for event in [WindowEvent::PointerMoved { position }, WindowEvent::PointerPressed { position, button }, WindowEvent::PointerReleased { position, button }] {
            let _ = window.window().dispatch_event_with_result(event);
        }
        draw(window);
        if window.get_block_asking() && window.get_block_name() == name {
            // Back on the same switch, without a click.
            window.invoke_close_question();
            draw(window);
            let _ = window.window().dispatch_event_with_result(WindowEvent::PointerMoved { position });
            draw(window);
            fs::write(folder().join("held.txt"), window.get_list_held().to_string()).unwrap();
            window.invoke_flip(app);
            draw(window);
            return;
        }
        window.invoke_close_question();
        window.set_open(-1);
        draw(window);
    }
}

/// The panel about a signature, with made-up facts.
fn prove(window: &MainWindow, mark: i32, title: &str, words: &str, facts: &[(&str, &str)]) {
    let facts: Vec<_> = facts.iter().map(|&(name, value)| crate::LinkFact { name: name.into(), value: value.into() }).collect();
    let note = if facts.len() > 1 { "This doesn't prove that the file is safe." } else { "" };
    window.set_proof(crate::Proof { title: title.into(), words: words.into(), mark, note: note.into(), certificate: facts.len() > 1, folder: true, facts: slint::ModelRc::new(slint::VecModel::from(facts)) });
    window.set_proving(true);
    window.global::<crate::Theme>().set_asking(true);
}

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
    let (window, traffic) = open(true, from(), None)?;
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
        window.set_welcome(false);
        window.set_welcome_block(false);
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
    let (window, traffic) = open(true, from(), None)?;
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
    let (window, _) = open(true, from(), None)?;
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
        // The start screen: Down to the other choice, Tab to Start, and Escape as if closed.
        let began = Rc::new(RefCell::new(Vec::new()));
        let (weak, all) = (window.as_weak(), began.clone());
        window.on_begin(move |block| {
            all.borrow_mut().push(block);
            crate::end_welcome(&weak.unwrap());
        });
        for keys in [&[Key::DownArrow, Key::Tab, Key::Return][..], &[Key::DownArrow, Key::UpArrow, Key::Tab, Key::Return], &[Key::DownArrow, Key::Escape]] {
            window.set_welcome_block(false);
            crate::welcome(&window);
            for &key in keys {
                window.window().take_snapshot().expect("start");
                slint::platform::update_timers_and_animations();
                press(key.into());
            }
            window.window().take_snapshot().expect("end");
        }
        log += &format!("start screen: {:?} (want true, false, false)\n", began.borrow());
        window.window().take_snapshot().expect("window");
        // Order: Activity, My data, Ports, Settings, Show it, search, the time, its sum, the chart, a note's two,
        // the order, what to show, first app.
        tab();
        tab();
        enter();
        log += &format!("Tab, Tab, Enter: view {} (want 3, My data)\n", window.get_view());
        press(Key::Backtab.into());
        enter();
        log += &format!("Shift+Tab, Enter: view {} (want 0)\n", window.get_view());
        // As between two real key presses.
        let turn = || (0..6).for_each(|_| {
            window.window().take_snapshot().expect("window");
            std::thread::sleep(Duration::from_millis(5));
            slint::platform::update_timers_and_animations();
        });
        (0..4).for_each(|_| tab());
        turn();
        enter();
        turn();
        log += &format!("Show it, Enter: details of {} (want 4)\n", window.get_open());
        window.set_open(-1);
        turn();
        tab();
        press("st".into());
        log += &format!("typed in search: '{}' (want 'st')\n", window.get_query());
        press(Key::Escape.into());
        log += &format!("Escape: '{}' (want '')\n", window.get_query());
        let step = |key: Key| {
            press(key.into());
            turn();
        };
        let steps = |keys: &[Key]| keys.iter().for_each(|&key| step(key));
        use Key::{Backtab, DownArrow as Down, Escape, LeftArrow, Return, Tab, UpArrow as Up};
        steps(&[Tab, Return, Down, Return]);
        log += &format!("Week from the list of times: {} bars, closed {} (want 7, true)\n", window.get_bars().row_count(), window.get_drop() == 0);
        // Past its sum, on the chart.
        steps(&[Tab, Tab, LeftArrow, LeftArrow, Return]);
        log += &format!("Left twice, Enter: bar {}, '{}' (want 4 and a day)\n", window.get_bar_chosen(), window.get_headline());
        step(Return);
        log += &format!("Enter again: bar {} (want -1)\n", window.get_bar_chosen());
        // Past the note's two.
        steps(&[Tab, Tab, Tab, Return, Down, Return]);
        log += &format!("By name: order {} (want 1)\n", window.get_order());
        steps(&[Return, Down, Return]);
        log += &format!("In groups: order {} (want 2)\n", window.get_order());
        steps(&[Tab, Return, Down, Down, Down, Down, Return]);
        log += &format!("Hide verified: {} (want true)\n", window.get_hide_verified());
        steps(&[Return, Up, Up, Return]);
        log += &format!("Again: {} (want false)\n", window.get_hide_verified());
        steps(&[Return, Down, Escape]);
        log += &format!("Escape: list of choices {}, filter {} (want 0, 0)\n", window.get_drop(), window.get_filter());
        steps(&[Return, Up, Return]);
        log += &format!("As a list: {} (want true)\n", window.get_listing());
        step(Return);
        log += &format!("Enter goes back: {} (want false)\n", window.get_listing());
        steps(&[Return, Escape]);
        steps(&[Backtab, Backtab, Backtab, Backtab]);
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
            let mullvad = 5;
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
    let (window, _) = open(false, from(), Some(&folder()))?;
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
    let (window, _) = open(false, from(), Some(&folder()))?;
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

/// Skipping the VPN for one app, by pointer, by keyboard and from the details. The tool is a
/// made-up one, named in ALEFWALL_TRIAL_VPN.
#[cfg(feature = "software")]
fn skips() -> Result<(), PlatformError> {
    use slint::{LogicalPosition, SharedString, platform::{Key, PointerEventButton, WindowEvent}};
    let (window, _) = open(true, from(), Some(&folder()))?;
    window.show()?;
    window.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
    if let Some((w, h)) = env::var("ALEFWALL_TRIAL_SIZE").ok().and_then(|size| size.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))) {
        window.window().set_size(PhysicalSize::new(w, h));
    }
    window.invoke_refresh();
    let weak = window.as_weak();
    let log = Rc::new(RefCell::new(String::new()));
    let draw = |window: &MainWindow| {
        window.window().take_snapshot().expect("drawing");
        slint::platform::update_timers_and_animations();
        window.window().take_snapshot().expect("drawing");
    };
    let press = move |window: &MainWindow, key: Key| {
        let text: SharedString = key.into();
        window.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        window.window().dispatch_event(WindowEvent::KeyReleased { text });
        draw(window);
    };
    let click = move |window: &MainWindow, x: f32, y: f32| {
        let (position, button) = (LogicalPosition::new(x, y), PointerEventButton::Left);
        for event in [WindowEvent::PointerMoved { position }, WindowEvent::PointerPressed { position, button }, WindowEvent::PointerReleased { position, button }] {
            window.window().dispatch_event(event);
        }
        draw(window);
    };
    // Each step, and what it leaves on the screen. The tool gets its time between them.
    let mut steps: std::collections::VecDeque<(&'static str, Box<dyn Fn(&MainWindow)>)> = std::collections::VecDeque::new();
    let menu = move |window: &MainWindow, name: &str| {
        window.invoke_close_question();
        draw(window);
        let item = items().into_iter().find(|item| item.kind == 2 && item.app.name == name).unwrap_or_else(|| panic!("no {name} in {:?}", items().iter().map(|item| (item.kind, item.app.name.to_string())).collect::<Vec<_>>()));
        let size = window.window().size().to_logical(window.window().scale_factor());
        let position = LogicalPosition::new(size.width - 60.0, size.height - 60.0);
        window.window().dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: -(window.get_scrolled() + item.y - 100.0) });
        draw(window);
        // The words are under the name.
        let xs = [if size.width >= 1000.0 { 320.0 } else { 280.0 }];
        for y in (150..size.height as i32 - 20).step_by(4) {
            for x in xs {
                if window.get_menu_app() != item.app.id {
                    click(window, x, y as f32);
                    if window.get_menu_app() != item.app.id && (window.get_menu_app() >= 0 || window.get_skip_asking() || window.get_open() >= 0) {
                        // Another row, or a button on the way.
                        window.invoke_close_question();
                        window.set_open(-1);
                        window.invoke_refresh();
                        draw(window);
                    }
                }
            }
        }
        window.set_open(-1);
        window.invoke_refresh();
        draw(window);
    };
    let is_open = |window: &MainWindow| window.get_menu_app() >= 0;
    assert!(!is_open(&window));
    let details = move |window: &MainWindow, name: &str| {
        window.invoke_close_question();
        window.set_open(items().into_iter().find(|item| item.app.name == name).map_or(-1, |item| item.app.id));
        window.invoke_refresh();
        draw(window);
    };
    steps.push_back(("start", Box::new(draw)));
    steps.push_back(("details-opened", Box::new(move |w| details(w, "Google Chrome"))));
    steps.push_back(("menu-can", Box::new(move |w| menu(w, "Steam"))));
    // The first of its lines has the keyboard.
    steps.push_back(("question", Box::new(move |w| press(w, Key::Return))));
    steps.push_back(("cancelled", Box::new(move |w| press(w, Key::Return))));
    steps.push_back(("menu-again", Box::new(move |w| menu(w, "Steam"))));
    steps.push_back(("question-again", Box::new(move |w| press(w, Key::Return))));
    steps.push_back(("skipped", Box::new(move |w| { press(w, Key::DownArrow); press(w, Key::Return); })));
    steps.push_back(("settings-list", Box::new(move |w| { w.set_view(2); draw(w); })));
    steps.push_back(("settings-all", Box::new(move |w| { w.invoke_use_vpn_for_all(); w.set_view(0); w.invoke_refresh(); draw(w); })));
    steps.push_back(("menu-listed", Box::new(move |w| menu(w, "League of Legends"))));
    steps.push_back(("details-windows", Box::new(move |w| details(w, "Windows PowerShell"))));
    steps.push_back(("details-can", Box::new(move |w| details(w, "Steam"))));
    steps.push_back(("details-listed", Box::new(move |w| details(w, "League of Legends"))));
    steps.push_back(("undone", Box::new(move |w| {
        if w.get_current().skip == 2 { w.invoke_use_vpn(w.get_open()); }
    })));
    // With the keyboard alone: the row's menu has the same choice after "Search the web".
    steps.push_back(("keyboard-menu", Box::new(move |w| {
        w.set_open(-1);
        w.invoke_refresh();
        draw(w);
        for _ in 0..30 {
            press(w, Key::Tab);
            press(w, Key::Menu);
            if w.get_menu_app() >= 0 { break; }
        }
        press(w, Key::DownArrow);
        press(w, Key::DownArrow);
    })));
    steps.push_back(("keyboard-question", Box::new(move |w| press(w, Key::Return))));
    steps.push_back(("keyboard-escape", Box::new(move |w| press(w, Key::Escape))));
    // The same from the My data page.
    steps.push_back(("data-menu", Box::new(move |w| {
        w.set_view(3);
        w.set_data_by_app(true);
        w.invoke_refresh();
        draw(w);
        let size = w.window().size().to_logical(w.window().scale_factor());
        click(w, size.width * 0.7, 200.0);
    })));
    steps.push_back(("data-question", Box::new(move |w| { press(w, Key::DownArrow); press(w, Key::DownArrow); press(w, Key::Return); })));
    steps.push_back(("data-escape", Box::new(move |w| press(w, Key::Escape))));
    steps.push_back(("data-keyboard", Box::new(move |w| {
        for _ in 0..30 {
            press(w, Key::Tab);
            press(w, Key::Menu);
            if w.get_menu_app() >= 0 { break; }
        }
    })));
    steps.push_back(("data-see", Box::new(move |w| press(w, Key::Return))));
    fn go(weak: slint::Weak<MainWindow>, log: Rc<RefCell<String>>, mut steps: std::collections::VecDeque<(&'static str, Box<dyn Fn(&MainWindow)>)>) {
        let window = weak.unwrap();
        let Some((name, step)) = steps.pop_front() else {
            fs::write(folder().join("skips-log.txt"), &*log.borrow()).unwrap();
            slint::quit_event_loop().unwrap();
            return;
        };
        step(&window);
        Timer::single_shot(Duration::from_millis(900), move || {
            let window = weak.unwrap();
            let app = |id: i32| items().into_iter().find(|item| item.app.id == id && id >= 0).map(|item| item.app.name.to_string()).unwrap_or_default();
            *log.borrow_mut() += &format!(
                "{name}: menu of '{}', question {} '{}', dark {}, message '{}', details {} {}\n",
                app(window.get_menu_app()), window.get_skip_asking(), window.get_skip_title(),
                window.global::<crate::Theme>().get_asking(), window.get_toast(), window.get_current().skip, window.get_current().skip_why,
            );
            picture(&window, &format!("skips-{name}"));
            go(weak, log, steps);
        });
    }
    Timer::single_shot(Duration::from_millis(900), move || go(weak, log, steps));
    slint::run_event_loop()
}

/// Goes down a long list with the arrow keys and with Tab, and back up. Rows are made
/// only when they come into view, and the keyboard must not get lost on the way.
#[cfg(feature = "software")]
fn long() -> Result<(), PlatformError> {
    use slint::{SharedString, platform::Key, platform::WindowEvent};
    let (window, _) = open(false, from(), None)?;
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
            log += &format!("opened app {open} with the list at {first}\n");
        }
    });
    slint::run_event_loop()
}

/// Leaves a start unfinished, then takes a picture of the next one.
#[cfg(feature = "software")]
fn safe() -> Result<(), PlatformError> {
    let _ = safety::Opening::begin(&folder());
    let (opening, unfinished) = safety::Opening::begin(&folder());
    let (window, _) = crate::prepare(&folder(), unfinished, from())?;
    window.show()?;
    picture(&window, "safe-start");
    opening.finished();
    Ok(())
}

/// Closing starts the 3-second limit. The sleep stands for a freeze.
#[cfg(feature = "software")]
fn stuck() -> Result<(), PlatformError> {
    let (window, _) = crate::prepare(&folder(), false, from())?;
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
    let (window, _) = open(true, from(), None).expect("window");
    window.show().expect("show");
    type Step = fn(&MainWindow);
    const STEPS: [Step; 10] = [
        |w| w.window().set_size(PhysicalSize::new(760, 560)),
        |w| w.set_open(1),
        |w| w.window().set_size(PhysicalSize::new(1600, 1000)),
        |w| w.set_bars_kind(2),
        |w| w.set_hide_verified(true),
        |w| w.set_view(1),
        |w| w.set_view(3),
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

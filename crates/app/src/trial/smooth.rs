//! Times real frames and real clicks in a real window on the hidden desktop.

use std::{
    cell::RefCell,
    env, fs,
    sync::{Mutex, atomic::{AtomicU32, Ordering}},
    thread,
    time::{Duration, Instant},
};

use slint::{
    ComponentHandle, PlatformError, Weak,
    winit_030::{
        CustomApplicationHandler, EventResult,
        winit::{self, event::WindowEvent, event_loop::ActiveEventLoop},
    },
};
use windows::Win32::{
    Foundation::{HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM},
    System::{Threading::*, WindowsProgramming::QueryProcessCycleTime},
    UI::{Controls::WM_MOUSELEAVE, Shell::{DefSubclassProc, SetWindowSubclass}, WindowsAndMessaging::*},
};

use super::{folder, number};
use crate::{MainWindow, Theme, motion, prepare, visible};

struct Frame {
    due: Instant,
    /// Seconds until the next one is due.
    each: f64,
    begun: Instant,
    drawn: Option<Instant>,
    full: bool,
}

#[derive(Default)]
struct Log {
    window: Weak<MainWindow>,
    on: bool,
    begun: Option<Instant>,
    /// Each new rate and when it began, in seconds.
    rates: Vec<(motion::Rate, f64)>,
    frames: Vec<Frame>,
    drawing: Option<Instant>,
    /// How long each drawing took, whatever it was for.
    drawings: Vec<f64>,
    message: String,
    clicks: Vec<f64>,
}

thread_local! {
    static LOG: RefCell<Log> = RefCell::default();
}
/// When the click that has not shown yet was sent, and how many were sent in all.
/// When the last click was sent, how many there were, and whether they go to other pages.
static CLICK: Mutex<(Option<Instant>, u32, bool)> = Mutex::new((None, 0, false));

/// How often the window was asked to draw too early, and how often it woke at all.
static EARLY: AtomicU32 = AtomicU32::new(0);
static WOKE: AtomicU32 = AtomicU32::new(0);

/// How much work went into each part of the window's thread: how often, and cycles.
static PARTS: Mutex<[(u32, u64); 3]> = Mutex::new([(0, 0); 3]);
const NAMES: [&str; 3] = ["lights", "drawing", "new data"];
/// Lanes with light in them, over all frames.
static LANES: AtomicU32 = AtomicU32::new(0);

/// All cycles so far, noted about once a second.
static NOTED: Mutex<Vec<(Instant, u64)>> = Mutex::new(Vec::new());

fn note_cycles() {
    let mut noted = NOTED.lock().unwrap();
    if noted.last().is_none_or(|last| last.0.elapsed() >= Duration::from_secs(1)) {
        noted.push((Instant::now(), cycles()));
    }
}

/// The most in any ten seconds, or in all of a shorter run.
fn worst() -> f64 {
    let noted = NOTED.lock().unwrap();
    let wide = 10.min(noted.len().saturating_sub(1)).max(1);
    let rate = |two: &[(Instant, u64)]| (two[wide].1 - two[0].1) as f64 / (two[wide].0 - two[0].0).as_secs_f64();
    noted.windows(wide + 1).map(rate).fold(0.0, f64::max)
}

/// Counts the work until it is dropped.
pub struct Part(usize, u64);

fn own_cycles() -> u64 {
    let mut cycles = 0;
    // SAFETY: a question about this thread.
    let _ = unsafe { windows::Win32::System::WindowsProgramming::QueryThreadCycleTime(GetCurrentThread(), &mut cycles) };
    cycles
}

impl Part {
    pub fn of(name: &str) -> Self {
        Self(NAMES.iter().position(|one| *one == name).expect("a part"), own_cycles())
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        if LOG.with_borrow(|log| log.on) {
            let part = &mut PARTS.lock().unwrap()[self.0];
            *part = (part.0 + 1, part.1 + own_cycles() - self.1);
        }
    }
}

/// Why each drawing was made, and when.
static CAUSES: Mutex<Vec<(Instant, String)>> = Mutex::new(Vec::new());
pub fn cause(why: String) {
    if LOG.with_borrow(|log| log.on) {
        CAUSES.lock().unwrap().push((Instant::now(), why));
    }
}

pub fn lit(lanes: usize) {
    if LOG.with_borrow(|log| log.on) {
        LANES.fetch_add(lanes as u32, Ordering::Relaxed);
    }
}

pub fn asked_early() {
    EARLY.fetch_add(1, Ordering::Relaxed);
}

/// Called at each step, with the rate it chose.
pub fn paced(rate: motion::Rate) {
    LOG.with_borrow_mut(|log| {
        if let Some(begun) = log.begun
            && log.rates.last().is_none_or(|last| last.0 != rate)
        {
            log.rates.push((rate, begun.elapsed().as_secs_f64()));
        }
    });
}

/// Called when a frame of the lanes is on its way to the screen.
pub fn stepped(due: Instant, begun: Instant, each: f64, full: bool) {
    LOG.with_borrow_mut(|log| {
        if log.on {
            // The lights are drawn apart from the rest, so a slow computer is slow here too.
            hold_up(log);
            log.frames.push(Frame { due, each, begun, drawn: Some(Instant::now()), full });
        }
    });
}

/// A computer that is far too slow for a while: drawing takes this much longer in the
/// second quarter of the run.
fn hold_up(log: &Log) {
    let Some(ms) = number("ALEFWALL_TRIAL_HOLD_UP") else { return };
    let whole = number("ALEFWALL_TRIAL_SECONDS").unwrap_or(15.0f64);
    let now = log.begun.map_or(0.0, |b| b.elapsed().as_secs_f64()) / whole;
    if (0.15..0.4).contains(&now) {
        thread::sleep(Duration::from_millis(ms));
    }
}

/// Sees each drawing begin and end.
struct Watcher;

impl CustomApplicationHandler for Watcher {
    fn window_event(
        &mut self,
        _: &ActiveEventLoop,
        _: winit::window::WindowId,
        _: Option<&winit::window::Window>,
        _: Option<&slint::Window>,
        event: &WindowEvent,
    ) -> EventResult {
        if matches!(event, WindowEvent::RedrawRequested) {
            LOG.with_borrow_mut(|log| log.drawing = Some(Instant::now()));
        }
        EventResult::Propagate
    }

    fn about_to_wait(&mut self, _: &ActiveEventLoop) -> EventResult {
        WOKE.fetch_add(1, Ordering::Relaxed);
        LOG.with_borrow_mut(|log| {
            let (Some(begun), Some(window)) = (log.drawing.take(), log.window.upgrade()) else { return };
            hold_up(log);
            let now = Instant::now();
            if log.on {
                log.drawings.push((now - begun).as_secs_f64() * 1000.0);
            }
            // A switch that was clicked changes the message, or brings up the VPN question.
            let theme = window.global::<Theme>();
            let mut message = window.get_toast();
            if theme.get_asking() {
                message = "asked".into();
                theme.set_asking(false);
            }
            if CLICK.lock().unwrap().2 {
                message = format!("page {} {}", window.get_view(), window.get_listing()).into();
            }
            // While scrolling, it may land beside a switch and open the details.
            if window.get_open() >= 0 || window.get_link_open() >= 0 {
                message = "opened".into();
                window.set_open(-1);
                window.set_link_open(-1);
                window.invoke_refresh();
            }
            if message != log.message.as_str() {
                log.message = message.into();
                if let Some(sent) = CLICK.lock().unwrap().0.take()
                    && !log.message.is_empty()
                {
                    log.clicks.push((now - sent).as_secs_f64() * 1000.0);
                }
            }
        });
        EventResult::Propagate
    }
}

pub fn run() -> Result<(), PlatformError> {
    like_a_real_desktop();
    crate::backend().with_winit_custom_application_handler(Watcher).select()?;
    let (window, traffic, _) = prepare(&folder(), false, super::from())?;
    // As large as on a whole screen, for example "1920x1009".
    if let Some((w, h)) = env::var("ALEFWALL_TRIAL_SIZE").ok().and_then(|size| size.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))) {
        window.window().set_size(slint::PhysicalSize::new(w, h));
    }
    let _beat = motion::start(&window, traffic);
    window.show()?;
    if number::<u8>("ALEFWALL_TRIAL_LIST").is_some() {
        window.invoke_show_list(true);
    }
    if number::<u8>("ALEFWALL_TRIAL_PORTS").is_some() {
        window.set_view(1);
    }
    if number::<u8>("ALEFWALL_TRIAL_MYDATA").is_some() {
        window.set_view(3);
    }
    LOG.with_borrow_mut(|log| log.window = window.as_weak());
    let this = super::sampler::this_thread();
    let weak = window.as_weak();
    // Another thread plays the person, so that it never waits for the window.
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(3));
        let (tell, told) = std::sync::mpsc::channel();
        let _ = weak.upgrade_in_event_loop(move |window| {
            // A run for hours would only see its own notes grow.
            if !soaks() {
                LOG.with_borrow_mut(|log| (log.on, log.begun) = (true, Some(Instant::now())));
            }
            let handle = visible::handle(window.window()).expect("window");
            // SAFETY: a window of this thread, and the function stays.
            let _ = unsafe { SetWindowSubclass(handle, Some(stays), 2, 0) };
            let _ = tell.send((handle.0 as usize, window.window().scale_factor()));
        });
        let (handle, scale) = told.recv().expect("window");
        let cycles = cycles();
        let begun = Instant::now();
        // It costs time itself, so amounts from such a run don't count.
        if env::var_os("ALEFWALL_ASKS").is_some() {
            // As a screen reader asks for what a window holds, and many other programs do.
            // SAFETY: a question to this process's own window.
            unsafe { SendMessageW(HWND(handle as *mut _), WM_GETOBJECT, None, Some(LPARAM(-25))) };
        }
        let sampler = number::<u8>("ALEFWALL_TRIAL_SAMPLE").map(|_| super::sampler::begin(this));
        let window = HWND(handle as *mut _);
        match env::var("ALEFWALL_TRIAL_ACT").as_deref() {
            Ok("tour") => tour(&weak),
            Ok("heard") => heard(window, &weak),
            _ => person(window, scale, &weak),
        }
        let used = (self::cycles() - cycles) as f64 / begun.elapsed().as_secs_f64();
        if std::env::var_os("ALEFWALL_LIST_MEMORY").is_some() {
            fs::write(folder().join("memory.txt"), super::memory::list()).unwrap();
        }
        if let Some(sampler) = sampler {
            fs::write(folder().join("sampled.txt"), sampler.end()).unwrap();
        }
        let _ = weak.upgrade_in_event_loop(move |window| {
            LOG.with_borrow(|log| report(log, used));
            window.hide().expect("hide");
        });
    });
    window.run()
}

/// Every desktop that people use has Windows' own program for text input. On the hidden one it isn't
/// there, and Windows would load it into this program, with its graphics.
fn like_a_real_desktop() {
    use windows::{Win32::System::{StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_NAME}, Threading::{CreateMutexW, GetCurrentThreadId}}, core::HSTRING};
    #[link(name = "kernel32")]
    unsafe extern "system" { fn ProcessIdToSessionId(process: u32, session: *mut u32) -> i32; }
    let (mut name, mut session) = ([0u16; 128], 0);
    // SAFETY: questions about this process, and a name that nothing on another desktop uses.
    unsafe {
        let desktop = GetThreadDesktop(GetCurrentThreadId()).expect("desktop");
        GetUserObjectInformationW(HANDLE(desktop.0), UOI_NAME, Some(name.as_mut_ptr().cast()), 256, None).expect("its name");
        let name = String::from_utf16_lossy(&name[..name.iter().position(|c| *c == 0).unwrap_or(0)]);
        if name.eq_ignore_ascii_case("default") {
            return;
        }
        ProcessIdToSessionId(std::process::id(), &mut session);
        for kind in ["CtfMonitorInstMutex", "CtfMonitorInitialized."] {
            std::mem::forget(CreateMutexW(None, false, &HSTRING::from(format!("Local\\MSCTF.{kind}{name}{session}"))));
        }
    }
}

/// Whether this is a run of the window for hours, to see what grows. It notes one line every so
/// many seconds, and nothing else.
fn soaks() -> bool {
    number::<u64>("ALEFWALL_TRIAL_SOAK").is_some()
}

/// Private memory, and what the program's own heap holds and has taken, in KB.
fn held() -> String {
    use windows::Win32::System::Memory::{GetProcessHeap, HEAP_SUMMARY, HeapSummary};
    let mut heap = HEAP_SUMMARY { cb: size_of::<HEAP_SUMMARY>() as u32, ..Default::default() };
    // SAFETY: a question about this process's heap.
    unsafe { HeapSummary(GetProcessHeap().expect("heap"), 0, &mut heap) }.as_bool();
    format!("{:>6} private, {:>5} in use, {:>5} taken", crate::safety::usage().private_kb, heap.cbAllocated / 1024, heap.cbCommitted / 1024)
}

fn more() -> String {
    let usage = crate::safety::usage();
    format!("heap {}; handles {} {} {}", held(), usage.handles, usage.gdi, usage.user)
}

/// What a screen reader finds on each page: every part with its kind and its words.
fn heard(window: HWND, weak: &Weak<MainWindow>) {
    use windows::Win32::{System::Com::*, UI::Accessibility::*};
    let mut said = String::new();
    // SAFETY: Windows' own way to ask this process's window, from a thread of its own.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let asker: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).expect("UI Automation");
        for (name, view, list) in [("apps", 0, false), ("list", 0, true), ("ports", 1, false), ("my data", 3, false), ("settings", 2, false)] {
            let _ = weak.upgrade_in_event_loop(move |window| {
                window.set_view(view);
                window.invoke_show_list(list);
            });
            thread::sleep(Duration::from_millis(2_500));
            let all = asker.ElementFromHandle(window).and_then(|root| root.FindAll(TreeScope_Descendants, &asker.CreateTrueCondition()?)).expect("parts");
            let count = all.Length().unwrap_or(0);
            said += &format!("== {name}: {count} parts\n");
            for at in 0..count {
                let Ok(one) = all.GetElement(at) else { continue };
                said += &format!("{} | {}\n", one.CurrentLocalizedControlType().map(|kind| String::from_utf16_lossy(&kind)).unwrap_or_default(), one.CurrentName().map(|name| String::from_utf16_lossy(&name)).unwrap_or_default());
            }
        }
    }
    fs::write(folder().join("heard.txt"), said).unwrap();
}

/// Opens each page and goes back, and notes what is left after each step.
fn tour(weak: &Weak<MainWindow>) {
    let mut said = String::new();
    let mut note = |what: &str| said += &format!("{what:<12} {}\n", held());
    let go = |view: i32, list: bool| {
        let _ = weak.upgrade_in_event_loop(move |window| {
            window.set_view(view);
            window.invoke_show_list(list);
            window.window().request_redraw();
        });
        thread::sleep(Duration::from_millis(2_500));
    };
    note("begin");
    for round in 1..=2 {
        for (name, view, list) in [("ports", 1, false), ("list", 0, true), ("settings", 2, false), ("my data", 3, false)] {
            go(view, list);
            note(name);
            go(0, false);
            note(&format!("  back {round}"));
        }
    }
    fs::write(folder().join("tour.txt"), said).unwrap();
}

fn cycles() -> u64 {
    let mut cycles = 0;
    // SAFETY: a question about this process.
    unsafe { QueryProcessCycleTime(GetCurrentProcess(), &mut cycles) }.expect("cycles");
    cycles
}

/// The real mouse is elsewhere, so Windows says at once that it left. A person's mouse stays.
unsafe extern "system" fn stays(window: HWND, message: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    if message == WM_MOUSELEAVE {
        return LRESULT(0);
    }
    // SAFETY: passed on as it came.
    unsafe { DefSubclassProc(window, message, w, l) }
}

/// Clicks a switch now and then, and scrolls or resizes if asked. Everything goes to our
/// own window only.
fn person(window: HWND, scale: f32, weak: &Weak<MainWindow>) {
    let act = env::var("ALEFWALL_TRIAL_ACT").unwrap_or_default();
    // Only watching may go on for long, to see whether the memory grows.
    let most = if soaks() { 86_400 } else if act == "watch" { 1800 } else { 60 };
    let every = number("ALEFWALL_TRIAL_SOAK").unwrap_or(5u64).max(1);
    let looks = crate::feed::LOOKS.load(Ordering::Relaxed);
    let begun = Instant::now();
    let end = begun + Duration::from_secs(number("ALEFWALL_TRIAL_SECONDS").unwrap_or(15).min(most));
    let mut noted = 0;
    let mut peaks = Vec::with_capacity(4096);
    let send = |message, w: usize, x: i32, y: i32| {
        let place = LPARAM(((y as isize) << 16) | (x as isize & 0xffff));
        // SAFETY: plain mouse messages to this process's window.
        let _ = unsafe { PostMessageW(Some(window), message, WPARAM(w), place) };
    };
    let half = end.saturating_duration_since(Instant::now()) / 2;
    let mut area = RECT::default();
    let mut next = Instant::now();
    let (mut turn, mut pages) = (0u32, 0usize);
    while Instant::now() < end {
        if begun.elapsed().as_secs() / every >= noted {
            let was = fs::read_to_string(folder().join("grows.txt")).ok().filter(|_| noted > 0).unwrap_or_default();
            fs::write(folder().join("grows.txt"), format!("{was}{} s: {} KB; {}; {} looks\n", noted * every, crate::safety::usage().private_kb, more(), crate::feed::LOOKS.load(Ordering::Relaxed) - looks)).unwrap();
            noted += 1;
        }
        if act == "pages" && !soaks() {
            peaks.push((begun.elapsed().as_millis(), pages % 5, held()));
        }
        // SAFETY: Windows writes the size there.
        let _ = unsafe { GetClientRect(window, &mut area) };
        let (x, y) = (area.right - (64.0 * scale) as i32, (257.0 * scale) as i32);
        let up = turn % 80 < 40;
        match act.as_str() {
            // As a hand does it: a few clicks of the wheel a second, and over some rows.
            "hand" => {
                send(WM_MOUSEMOVE, 0, x - 200 - (turn * 13 % 300) as i32, y + (turn * 7 % 240) as i32);
                if turn % 8 == 0 {
                    let by: i16 = if up { -120 } else { 120 };
                    send(WM_MOUSEWHEEL, (by as u16 as usize) << 16, x - 200, y);
                }
            }
            // Half of the time nothing moves any more.
            "rest" if Instant::now() + half > end => {}
            "scroll" | "glide" | "rest" => {
                send(WM_MOUSEMOVE, 0, x - 200, y);
                let by: i16 = if up { -120 } else { 120 };
                send(WM_MOUSEWHEEL, (by as u16 as usize) << 16, x - 200, y);
            }
            "resize" => {
                let part = (if up { turn % 40 } else { 40 - turn % 40 }) as f32;
                let size = |v: f32| (v * scale) as i32;
                let (w, h) = (size(1200.0 + part * 7.0), size(700.0 + part * 4.0));
                let how = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
                // SAFETY: our own window.
                let _ = unsafe { SetWindowPos(window, None, 0, 0, w, h, how) };
            }
            _ => {}
        }
        if act == "pages" && Instant::now() >= next {
            let (view, list) = [(1, false), (0, true), (2, false), (3, false), (0, false)][pages % 5];
            pages += 1;
            next = Instant::now() + Duration::from_millis(630);
            let _ = weak.upgrade_in_event_loop(move |window| {
                let mut click = CLICK.lock().unwrap();
                *click = (Some(Instant::now()), click.1 + 1, true);
                drop(click);
                window.set_view(view);
                window.invoke_show_list(list);
                window.window().request_redraw();
            });
        }
        if !["watch", "hand", "glide", "rest", "pages"].contains(&act.as_str()) && Instant::now() >= next {
            send(WM_MOUSEMOVE, 0, x, y);
            let mut click = CLICK.lock().unwrap();
            *click = (Some(Instant::now()), click.1 + 1, false);
            drop(click);
            send(WM_LBUTTONDOWN, 1, x, y);
            send(WM_LBUTTONUP, 0, x, y);
            // Not in step with the frames.
            next = Instant::now() + Duration::from_millis(230 + u64::from(turn * 7919 % 97));
        }
        turn = turn.wrapping_add(1);
        if !soaks() {
            note_cycles();
        }
        thread::sleep(Duration::from_millis(33));
    }
    if !peaks.is_empty() {
        let all: Vec<String> = peaks.iter().map(|(at, page, held)| format!("{at:>6} {page} {held}")).collect();
        fs::write(folder().join("peaks.txt"), all.join("\n")).unwrap();
    }
    thread::sleep(Duration::from_millis(200));
}

/// Typical, 95 and 99 of 100, and the worst.
fn spread(mut values: Vec<f64>) -> String {
    values.sort_by(f64::total_cmp);
    let Some(worst) = values.last() else { return "none".into() };
    let at = |part: f64| values[((values.len() - 1) as f64 * part).round() as usize];
    format!("{:.1} / {:.1} / {:.1} / {worst:.1}", at(0.5), at(0.95), at(0.99))
}

fn report(log: &Log, cycles: f64) {
    let frames: Vec<_> = log.frames.iter().filter_map(|f| Some((f, f.drawn?))).collect();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    // On time: on its way to the screen before the next one is due.
    let late = |&&(f, drawn): &&(&Frame, Instant)| {
        drawn.saturating_duration_since(f.due).as_secs_f64() > f.each
    };
    let count = frames.len().max(1);
    let lates = frames.iter().filter(late).count();
    let part = |n: usize| 100.0 * n as f64 / count as f64;
    // When each late one was, how late it began, and how long drawing it took.
    let start = log.begun.unwrap_or_else(Instant::now);
    let when: String = frames
        .iter()
        .filter(late)
        .map(|(f, drawn)| {
            let begun = ms(f.begun.saturating_duration_since(f.due));
            format!("{:.2} s: began {begun:.0} ms late, took {:.0} ms\n", (f.begun - start).as_secs_f64(), ms(*drawn - f.begun))
        })
        .collect();
    fs::write(folder().join("late.txt"), when).unwrap();
    let causes: String = CAUSES.lock().unwrap().iter().zip(log.drawings.iter().map(Some).chain(std::iter::repeat(None))).map(|((at, why), took)| format!("{:.3} {why} {took:.1?}\n", (*at - start).as_secs_f64())).collect();
    fs::write(folder().join("causes.txt"), causes).unwrap();
    let gaps = frames.windows(2).map(|w| ms(w[1].1 - w[0].1)).collect();
    let work = frames.iter().map(|(f, drawn)| ms(*drawn - f.begun)).collect();
    let changes = frames.windows(2).filter(|w| w[0].0.full != w[1].0.full).count();
    let rates: String = log.rates.iter().map(|(rate, at)| format!(" {rate:?} from {at:.1} s;")).collect();
    let icons = log.window.upgrade().map(|w| crate::mark::sides(w.window())).unwrap_or_default();
    let seconds = log.begun.map_or(1.0, |begun| begun.elapsed().as_secs_f64());
    let parts: String = PARTS.lock().unwrap().iter().zip(NAMES).map(|((times, cycles), name)| format!("part {name}: {:.1} a second, cycles {:.0};\n", f64::from(*times) / seconds, *cycles as f64 / seconds)).collect();
    let lanes = f64::from(LANES.load(Ordering::Relaxed)) / count as f64;
    let text = format!(
        "{parts}part worst ten seconds, cycles {:.0};\nmoving lanes {lanes:.1}\nframes {}; one every {:.1} ms; on time {:.2} % ({lates} late); at full rate {:.0} %, changed {changes} times\n\
         ms between frames {}\nms for a frame {}\n{} other drawings, ms each {}; asked too early {}, woke {}\n\
         ms from click to drawn {} ({} of {} clicks seen)\nrates{rates}\nicon sizes {icons:?}\ncycles {cycles:.0}",
        worst(),
        frames.len(),
        frames.last().map_or(0.0, |f| f.0.each * 1000.0),
        100.0 - part(lates),
        part(frames.iter().filter(|f| f.0.full).count()),
        spread(gaps),
        spread(work),
        log.drawings.len(),
        spread(log.drawings.clone()),
        EARLY.load(Ordering::Relaxed),
        WOKE.load(Ordering::Relaxed),
        spread(log.clicks.clone()),
        log.clicks.len(),
        CLICK.lock().unwrap().1,
    );
    if let Some(window) = log.window.upgrade() {
        window.global::<Theme>().set_asking(false);
    }
    fs::write(folder().join("smooth.txt"), text).unwrap();
}

/// Keeps every part of the processor busy, below normal priority, for at most a minute.
/// Ends as soon as the stop file exists.
pub fn load() {
    // SAFETY: this process's own priority.
    unsafe { SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS) }.expect("priority");
    let end = Instant::now() + Duration::from_secs(number("ALEFWALL_TRIAL_SECONDS").unwrap_or(20).min(60));
    let stop = env::var_os("ALEFWALL_TRIAL_STOP").expect("a stop file");
    let threads = thread::available_parallelism().map_or(4, usize::from);
    thread::scope(|all| {
        for _ in 0..threads {
            all.spawn(|| {
                let mut n = 1.0f64;
                while Instant::now() < end && !fs::exists(&stop).unwrap_or(true) {
                    for i in 0..3_000_000 {
                        n = (n + f64::from(i)).sqrt();
                    }
                    std::hint::black_box(n);
                }
            });
        }
    });
}

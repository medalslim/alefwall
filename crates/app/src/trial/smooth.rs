//! Times real frames and real clicks in a real window on the hidden desktop.

use std::{
    cell::RefCell,
    env, fs,
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

use slint::{
    BackendSelector, ComponentHandle, PlatformError, Weak,
    winit_030::{
        CustomApplicationHandler, EventResult,
        winit::{self, event::WindowEvent, event_loop::ActiveEventLoop},
    },
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, RECT, WPARAM},
    System::{Threading::*, WindowsProgramming::QueryProcessCycleTime},
    UI::WindowsAndMessaging::*,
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
static CLICK: Mutex<(Option<Instant>, u32)> = Mutex::new((None, 0));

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
    BackendSelector::new().with_winit_custom_application_handler(Watcher).select()?;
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
    LOG.with_borrow_mut(|log| log.window = window.as_weak());
    let weak = window.as_weak();
    // Another thread plays the person, so that it never waits for the window.
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(3));
        let (tell, told) = std::sync::mpsc::channel();
        let _ = weak.upgrade_in_event_loop(move |window| {
            LOG.with_borrow_mut(|log| (log.on, log.begun) = (true, Some(Instant::now())));
            let handle = visible::handle(window.window()).expect("window");
            let _ = tell.send((handle.0 as usize, window.window().scale_factor()));
        });
        let (handle, scale) = told.recv().expect("window");
        let cycles = cycles();
        let begun = Instant::now();
        person(HWND(handle as *mut _), scale);
        let used = (self::cycles() - cycles) as f64 / begun.elapsed().as_secs_f64();
        let _ = weak.upgrade_in_event_loop(move |window| {
            LOG.with_borrow(|log| report(log, used));
            window.hide().expect("hide");
        });
    });
    window.run()
}

fn cycles() -> u64 {
    let mut cycles = 0;
    // SAFETY: a question about this process.
    unsafe { QueryProcessCycleTime(GetCurrentProcess(), &mut cycles) }.expect("cycles");
    cycles
}

/// Clicks a switch now and then, and scrolls or resizes if asked. Everything goes to our
/// own window only.
fn person(window: HWND, scale: f32) {
    let act = env::var("ALEFWALL_TRIAL_ACT").unwrap_or_default();
    let end = Instant::now() + Duration::from_secs(number("ALEFWALL_TRIAL_SECONDS").unwrap_or(15).min(60));
    let send = |message, w: usize, x: i32, y: i32| {
        let place = LPARAM(((y as isize) << 16) | (x as isize & 0xffff));
        // SAFETY: plain mouse messages to this process's window.
        let _ = unsafe { PostMessageW(Some(window), message, WPARAM(w), place) };
    };
    let mut area = RECT::default();
    let mut next = Instant::now();
    let mut turn = 0u32;
    while Instant::now() < end {
        // SAFETY: Windows writes the size there.
        let _ = unsafe { GetClientRect(window, &mut area) };
        let (x, y) = (area.right - (64.0 * scale) as i32, (257.0 * scale) as i32);
        let up = turn % 80 < 40;
        match act.as_str() {
            "scroll" => {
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
        if act != "watch" && Instant::now() >= next {
            send(WM_MOUSEMOVE, 0, x, y);
            let mut click = CLICK.lock().unwrap();
            *click = (Some(Instant::now()), click.1 + 1);
            drop(click);
            send(WM_LBUTTONDOWN, 1, x, y);
            send(WM_LBUTTONUP, 0, x, y);
            // Not in step with the frames.
            next = Instant::now() + Duration::from_millis(230 + u64::from(turn * 7919 % 97));
        }
        turn += 1;
        thread::sleep(Duration::from_millis(33));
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
    let gaps = frames.windows(2).map(|w| ms(w[1].1 - w[0].1)).collect();
    let work = frames.iter().map(|(f, drawn)| ms(*drawn - f.begun)).collect();
    let changes = frames.windows(2).filter(|w| w[0].0.full != w[1].0.full).count();
    let rates: String = log.rates.iter().map(|(rate, at)| format!(" {rate:?} from {at:.1} s;")).collect();
    let icons = log.window.upgrade().map(|w| crate::mark::sides(w.window())).unwrap_or_default();
    let text = format!(
        "frames {}; one every {:.1} ms; on time {:.2} % ({lates} late); at full rate {:.0} %, changed {changes} times\n\
         ms between frames {}\nms for a frame {}\n{} other drawings, ms each {}\n\
         ms from click to drawn {} ({} of {} clicks seen)\nrates{rates}\nicon sizes {icons:?}\ncycles {cycles:.0}",
        frames.len(),
        frames.last().map_or(0.0, |f| f.0.each * 1000.0),
        100.0 - part(lates),
        part(frames.iter().filter(|f| f.0.full).count()),
        spread(gaps),
        spread(work),
        log.drawings.len(),
        spread(log.drawings.clone()),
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

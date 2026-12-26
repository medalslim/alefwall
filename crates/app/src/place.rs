//! Where the window was and how big, and only one window at a time.

use std::{fs, path::Path, time::{Duration, Instant}};

use slint::{LogicalSize, PhysicalPosition, WindowPosition, WindowSize};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WAIT_ABANDONED, WAIT_OBJECT_0, WPARAM},
        Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
        System::Threading::{CreateMutexW, WaitForSingleObject},
        UI::{
            HiDpi::{AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, HSTRING, Owned},
};

use crate::visible::handle;

const FILE: &str = "window.txt";
const USUAL: (f32, f32) = (1200.0, 760.0);
const SMALLEST: (f32, f32) = (760.0, 560.0);

/// The position is in the pixels of all screens together, and the size of the inside is as
/// at 100 % scaling, so that it fits again after the scaling has changed.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    at: (i32, i32),
    size: (f32, f32),
    maximised: bool,
}

/// The part of a screen without the taskbar, and its scaling.
#[derive(Clone, Copy, Debug)]
struct Screen {
    area: RECT,
    scale: f32,
    main: bool,
}

impl Place {
    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split_whitespace();
        let (x, y) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
        let mut side = || parts.next()?.parse::<f32>().ok().filter(|side| (100.0..20_000.0).contains(side));
        let size = (side()?, side()?);
        let maximised = match parts.next()? {
            "maximised" => true,
            "normal" => false,
            _ => return None,
        };
        let near = |n: i32| (-100_000..100_000).contains(&n);
        (near(x) && near(y) && parts.next().is_none()).then_some(Self { at: (x, y), size, maximised })
    }

    fn to_text(self) -> String {
        let kind = if self.maximised { "maximised" } else { "normal" };
        format!("{} {} {:.0} {:.0} {kind}\n", self.at.0, self.at.1, self.size.0, self.size.1)
    }
}

/// Where the window goes on the screens there are now. A place that can't be seen and
/// grabbed well enough gives way to the middle of the main screen.
fn fit(saved: Option<Place>, screens: &[Screen]) -> Option<Place> {
    let room = |screen: &Screen| ((screen.area.right - screen.area.left) as f32 / screen.scale, (screen.area.bottom - screen.area.top) as f32 / screen.scale);
    // Room for the frame and the title as well.
    let sized = |size: (f32, f32), screen: &Screen| {
        let (width, height) = room(screen);
        (size.0.min(width - 16.0).max(SMALLEST.0), size.1.min(height - 40.0).max(SMALLEST.1))
    };
    if let Some(saved) = saved {
        let width = |screen: &Screen| (saved.size.0 * screen.scale) as i32;
        // How much of the title can be grabbed there.
        let seen = |screen: &Screen| {
            let (a, (x, y)) = (screen.area, saved.at);
            let across = (x + width(screen)).min(a.right) - x.max(a.left);
            let down = y >= a.top - 8 && y + (32.0 * screen.scale) as i32 <= a.bottom;
            if down { across } else { 0 }
        };
        let best = screens.iter().max_by_key(|screen| seen(screen))?;
        if seen(best) >= (200.0 * best.scale) as i32 {
            return Some(Place { size: sized(saved.size, best), ..saved });
        }
    }
    let main = screens.iter().find(|screen| screen.main).or(screens.first())?;
    let size = sized(saved.map_or(USUAL, |saved| saved.size), main);
    let middle = |from: i32, to: i32, size: f32| from + (((to - from) as f32 - size * main.scale) / 2.0).max(0.0) as i32;
    let at = (middle(main.area.left, main.area.right, size.0), middle(main.area.top, main.area.bottom, size.1 + 32.0));
    Some(Place { at, size, maximised: saved.is_some_and(|saved| saved.maximised) })
}

fn screens() -> Vec<Screen> {
    unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, all: LPARAM) -> BOOL {
        let mut about = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let (mut dpi, mut same) = (96, 96);
        // SAFETY: `all` is the list below, which outlives the call. Windows fills in the rest.
        unsafe {
            if GetMonitorInfoW(monitor, &mut about).as_bool() && GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same).is_ok() {
                let screen = Screen { area: about.rcWork, scale: dpi as f32 / 96.0, main: about.dwFlags & MONITORINFOF_PRIMARY != 0 };
                (*(all.0 as *mut Vec<Screen>)).push(screen);
            }
        }
        true.into()
    }
    let mut all = Vec::new();
    // SAFETY: the list is only used during the call.
    unsafe { _ = EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut all as isize)) };
    all
}

/// Before the window is shown for the first time.
pub fn restore(window: &slint::Window, folder: &Path) {
    let saved = fs::read_to_string(folder.join(FILE)).ok().and_then(|text| Place::parse(&text));
    if let Some(place) = fit(saved, &screens()) {
        window.set_size(WindowSize::Logical(LogicalSize::new(place.size.0, place.size.1)));
        window.set_position(WindowPosition::Physical(PhysicalPosition::new(place.at.0, place.at.1)));
        window.set_maximized(place.maximised);
    }
}

/// While the window still exists. A minimised or maximised one also has its usual place.
pub fn save(window: &slint::Window, folder: &Path) {
    let place = handle(window).and_then(now);
    if let Some(place) = place {
        let new = folder.join("window.new");
        if fs::write(&new, place.to_text()).is_ok() {
            let _ = fs::rename(new, folder.join(FILE));
        }
    }
}

fn now(window: HWND) -> Option<Place> {
    let mut about = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let mut frame = RECT::default();
    // SAFETY: questions about our own window. Windows fills in what is passed.
    unsafe {
        GetWindowPlacement(window, &mut about).ok()?;
        GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut screen).ok().ok()?;
        let dpi = GetDpiForWindow(window).max(96);
        let style = |which| GetWindowLongW(window, which) as u32;
        AdjustWindowRectExForDpi(&mut frame, WINDOW_STYLE(style(GWL_STYLE)), false, WINDOW_EX_STYLE(style(GWL_EXSTYLE)), dpi).ok()?;
        let (usual, scale) = (about.rcNormalPosition, dpi as f32 / 96.0);
        // Windows counts this from the corner of the work area, not of the screen.
        let at = (usual.left + screen.rcWork.left - screen.rcMonitor.left, usual.top + screen.rcWork.top - screen.rcMonitor.top);
        let size = (
            ((usual.right - usual.left) - (frame.right - frame.left)) as f32 / scale,
            ((usual.bottom - usual.top) - (frame.bottom - frame.top)) as f32 / scale,
        );
        let maximised = about.showCmd == SW_SHOWMAXIMIZED.0 as u32 || about.flags.contains(WPF_RESTORETOMAXIMIZED);
        Some(Place { at, size, maximised })
    }
}

/// Held for as long as this is the one window of this person's session.
pub struct Only(#[allow(dead_code)] Option<Owned<windows::Win32::Foundation::HANDLE>>);

/// None if another window is open and has come to the front, so that this one can go.
pub fn only() -> Option<Only> {
    // "Local" means this sign-in session, so two people can each have a window.
    #[allow(unused_mut)]
    let mut name = String::from(alefwall_core::MUTEX_NAME);
    #[cfg(feature = "trial")]
    name.push_str(&std::env::var("ALEFWALL_TEST_NAME").unwrap_or_else(|_| "-trial".into()));
    // SAFETY: the name lives until after the call, and the handle closes itself.
    let Ok(turn) = (unsafe { CreateMutexW(None, false, &HSTRING::from(name)) }) else { return Some(Only(None)) };
    let turn = unsafe { Owned::new(turn) };
    let start = Instant::now();
    loop {
        // SAFETY: our own handle. The other one may just be closing or opening.
        let got = unsafe { WaitForSingleObject(*turn, 50) };
        if got == WAIT_OBJECT_0 || got == WAIT_ABANDONED {
            return Some(Only(Some(turn)));
        }
        if let Some(window) = other() {
            if bring(window) {
                return None;
            }
            // It hangs. Better a second window than none.
            return Some(Only(None));
        }
        if start.elapsed() > Duration::from_secs(4) {
            return Some(Only(None));
        }
    }
}

/// Asks the open window of the program in this very folder to close, as its X does. For the
/// scripts that add and remove Alefwall.
pub fn close_other() {
    let here = std::env::current_exe().ok();
    if let Some(window) = other()
        && path_of(window).is_some_and(|path| here.is_some_and(|here| here.as_os_str().eq_ignore_ascii_case(path.as_os_str())))
    {
        // SAFETY: a plain message to a window.
        let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

/// The open window of another copy of this program.
fn other() -> Option<HWND> {
    unsafe extern "system" fn look(window: HWND, found: LPARAM) -> BOOL {
        let mut title = [0u16; 16];
        // SAFETY: `found` outlives the call. The rest are questions about a window.
        unsafe {
            // Asking for the title of a hanging window does not wait.
            let length = GetWindowTextW(window, &mut title) as usize;
            if String::from_utf16_lossy(&title[..length]) == "Alefwall" && IsWindowVisible(window).as_bool() && ours(window) {
                *(found.0 as *mut Option<HWND>) = Some(window);
                return false.into();
            }
        }
        true.into()
    }
    let mut found = None;
    // SAFETY: `found` is only used during the call.
    unsafe { _ = EnumWindows(Some(look), LPARAM(&raw mut found as isize)) };
    found
}

/// Only a program with our file name counts, not any window with our title. Windows gives
/// the name from its own list, so the other program is never opened.
fn ours(window: HWND) -> bool {
    path_of(window).and_then(|path| path.file_name().map(|name| name.eq_ignore_ascii_case(alefwall_core::PROGRAM_FILE))) == Some(true)
}

fn path_of(window: HWND) -> Option<std::path::PathBuf> {
    let mut pid = 0;
    // SAFETY: Windows fills in the number.
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    crate::live::program(pid).filter(|_| pid != std::process::id()).map(|path| path.to_path_buf())
}

/// Whether it answered. The person has just started this program, so Windows lets it pass
/// the front on.
fn bring(window: HWND) -> bool {
    // SAFETY: only shows a window of another copy of this program.
    unsafe {
        let answered = SendMessageTimeoutW(window, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 2000, None);
        if answered.0 == 0 {
            return false;
        }
        if IsIconic(window).as_bool() {
            let _ = ShowWindowAsync(window, SW_RESTORE);
        }
        let _ = SetForegroundWindow(window);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(left: i32, top: i32, width: i32, height: i32, scale: f32, main: bool) -> Screen {
        Screen { area: RECT { left, top, right: left + width, bottom: top + height }, scale, main }
    }
    fn place(x: i32, y: i32, width: f32, height: f32) -> Place {
        Place { at: (x, y), size: (width, height), maximised: false }
    }

    #[test]
    fn a_place_that_can_be_seen_stays() {
        let two = [screen(0, 0, 1920, 1040, 1.0, true), screen(-2560, 0, 2560, 1400, 1.5, false)];
        for same in [place(100, 80, 1200.0, 760.0), place(-2400, 50, 900.0, 700.0), place(-8, 0, 1000.0, 700.0), place(1700, 500, 800.0, 600.0)] {
            assert_eq!(fit(Some(same), &two), Some(same));
        }
        let big = Place { maximised: true, ..place(100, 80, 1200.0, 760.0) };
        assert_eq!(fit(Some(big), &two), Some(big), "maximised, with its usual place");
    }

    #[test]
    fn otherwise_it_opens_in_the_middle_of_the_main_screen() {
        let one = [screen(0, 0, 1920, 1040, 1.0, true)];
        let middle = place(360, 124, 1200.0, 760.0);
        assert_eq!(fit(None, &one), Some(middle));
        // A screen that is gone, just a corner, minimised, above the top, under the taskbar.
        for lost in [(-2400, 50), (1850, 100), (-32_000, -32_000), (300, -200), (300, 1030)] {
            assert_eq!(fit(Some(place(lost.0, lost.1, 1200.0, 760.0)), &one), Some(middle), "{lost:?}");
        }
        assert_eq!(fit(None, &[]), None);
    }

    #[test]
    fn it_fits_a_small_screen_and_other_scalings() {
        // 1920 x 1080 at 150 %, and a small laptop.
        let laptop = [screen(0, 0, 1920, 1008, 1.5, true)];
        let found = fit(None, &laptop).unwrap();
        assert_eq!(found.size, (1200.0, 632.0));
        assert!(found.at.0 >= 0 && found.at.1 >= 0);
        assert_eq!(fit(Some(place(0, 0, 3000.0, 3000.0)), &laptop).unwrap().size, (1264.0, 632.0));
        assert_eq!(fit(Some(place(0, 0, 100.0, 100.0)), &laptop).unwrap().size, SMALLEST);
    }

    #[test]
    fn damaged_files_count_as_none() {
        let good = Place { maximised: true, ..place(-5, 20, 1200.0, 760.0) };
        assert_eq!(Place::parse(&good.to_text()), Some(good));
        for bad in ["", "1 2 3", "1 2 NaN 700 normal", "1 2 inf 700 normal", "1 2 900 700 other", "1 2 900 700 normal more", "99999999 2 900 700 normal", "1 2 -900 700 normal", "x y z a b"] {
            assert_eq!(Place::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn windows_tells_about_the_screens() {
        let all = screens();
        assert!(all.iter().filter(|screen| screen.main).count() <= 1);
        assert!(all.iter().all(|screen| screen.scale >= 1.0 && screen.area.right > screen.area.left));
    }
}

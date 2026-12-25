//! Whether anyone can see the window. If not, nothing moves and nothing is redrawn.

use std::time::{Duration, Instant};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::{
    Win32::{
        Foundation::{HWND, RECT},
        Graphics::{
            Dwm::{
                DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWINDOWATTRIBUTE,
                DWM_TIMING_INFO, DwmGetCompositionTimingInfo, DwmGetWindowAttribute,
            },
            Gdi::{
                CombineRgn, CreateRectRgnIndirect, DEVMODEW, DeleteObject, ENUM_CURRENT_SETTINGS,
                EnumDisplaySettingsW, GetMonitorInfoW, HGDIOBJ, MONITOR_DEFAULTTONEAREST,
                MONITORINFOEXW, MonitorFromWindow, NULLREGION, RGN_DIFF,
            },
        },
        System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
        UI::{Input::KeyboardAndMouse::GetActiveWindow, WindowsAndMessaging::*},
    },
    core::{BOOL, PCWSTR},
};

/// Windows' "Animation effects" switch, under Accessibility.
pub fn animations_on() -> bool {
    let mut on = BOOL(1);
    let on_pointer = Some((&raw mut on).cast());
    // SAFETY: Windows writes one BOOL there.
    let asked = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            on_pointer,
            Default::default(),
        )
    };
    asked.is_err() || on.as_bool()
}

/// Whether the person is using this window: it is the active one.
pub fn in_front(window: &slint::Window) -> bool {
    #[cfg(feature = "trial")]
    if let Ok(front) = std::env::var("ALEFWALL_TRIAL_FRONT") {
        return front == "1";
    }
    // SAFETY: a question about this thread's own windows.
    let active = unsafe { GetActiveWindow() };
    !active.is_invalid() && handle(window) == Some(active)
}

/// Whether a click, a key or a turn of the wheel is waiting to be handled.
pub fn input_waiting() -> bool {
    // SAFETY: a question about this thread's own queue. The high half is what waits now.
    unsafe { GetQueueStatus(QS_INPUT) >> 16 != 0 }
}

/// Seconds between two refreshes of the screen the window is on, and, if Windows says, a
/// moment just after one of them.
pub fn screen_beat(window: &slint::Window) -> Option<(f64, Option<Instant>)> {
    let window = handle(window)?;
    let mut screen = MONITORINFOEXW::default();
    screen.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    // SAFETY: Windows fills in both, and each says how long it is.
    unsafe {
        let which = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(which, (&raw mut screen).cast()).ok().ok()?;
        let name = PCWSTR(screen.szDevice.as_ptr());
        EnumDisplaySettingsW(name, ENUM_CURRENT_SETTINGS, &mut mode).ok().ok()?;
    }
    let every = 1.0 / f64::from(mode.dmDisplayFrequency);
    (0.002..=0.05).contains(&every).then(|| (every, last_refresh(every)))
}

/// Windows keeps one beat for all screens. It is of use only if it is this screen's.
fn last_refresh(every: f64) -> Option<Instant> {
    let mut timing = DWM_TIMING_INFO { cbSize: size_of::<DWM_TIMING_INFO>() as u32, ..Default::default() };
    let (mut now, mut second) = (0i64, 0i64);
    // SAFETY: Windows fills in the three values, and the first says how long it is.
    unsafe {
        DwmGetCompositionTimingInfo(HWND::default(), &mut timing).ok()?;
        QueryPerformanceFrequency(&mut second).ok()?;
        QueryPerformanceCounter(&mut now).ok()?;
    }
    let seconds = |ticks: u64| ticks as f64 / second as f64;
    let (last, theirs) = (timing.qpcVBlank, seconds(timing.qpcRefreshPeriod));
    if (theirs / every - 1.0).abs() > 0.02 {
        return None;
    }
    // A little after the refresh, as far back as needed to lie in the past.
    let ago = seconds((now as u64).saturating_sub(last)) + 0.1 * every;
    Instant::now().checked_sub(Duration::from_secs_f64(ago % every))
}

/// Not minimised, on this virtual desktop, and not covered by other windows.
pub fn can_be_seen(window: &slint::Window) -> bool {
    let Some(window) = handle(window) else {
        return true;
    };
    // SAFETY: only questions about windows; the region is freed.
    unsafe { shown(window) && !covered(window) }
}

pub fn handle(window: &slint::Window) -> Option<HWND> {
    let handle = window.window_handle();
    match handle.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut _)),
        _ => None,
    }
}

unsafe fn shown(window: HWND) -> bool {
    unsafe {
        let hidden_by_windows = attribute::<u32>(window, DWMWA_CLOAKED).unwrap_or(0) != 0;
        IsWindowVisible(window).as_bool() && !IsIconic(window).as_bool() && !hidden_by_windows
    }
}

unsafe fn attribute<T: Default>(window: HWND, which: DWMWINDOWATTRIBUTE) -> Option<T> {
    let mut value = T::default();
    let size = size_of::<T>() as u32;
    unsafe { DwmGetWindowAttribute(window, which, (&raw mut value).cast(), size) }.ok()?;
    Some(value)
}

/// Takes every solid window in front away from our area and sees if any is left.
unsafe fn covered(window: HWND) -> bool {
    unsafe {
        let bounds = |w| attribute::<RECT>(w, DWMWA_EXTENDED_FRAME_BOUNDS);
        let Some(ours) = bounds(window) else {
            return false;
        };
        let left = CreateRectRgnIndirect(&ours);
        let mut nothing_left = false;
        let mut front = window;
        for _ in 0..500 {
            let Ok(next) = GetWindow(front, GW_HWNDPREV) else {
                break;
            };
            front = next;
            let style = WINDOW_EX_STYLE(GetWindowLongW(front, GWL_EXSTYLE) as u32);
            let see_through = style.contains(WS_EX_LAYERED) || style.contains(WS_EX_TRANSPARENT);
            if see_through || !shown(front) {
                continue;
            }
            if let Some(theirs) = bounds(front) {
                let theirs = CreateRectRgnIndirect(&theirs);
                nothing_left =
                    CombineRgn(Some(left), Some(left), Some(theirs), RGN_DIFF) == NULLREGION;
                let _ = DeleteObject(HGDIOBJ(theirs.0));
                if nothing_left {
                    break;
                }
            }
        }
        let _ = DeleteObject(HGDIOBJ(left.0));
        nothing_left
    }
}

//! What the window and the icon near the clock share: how the VPN is doing, whether the icon
//! is there, and whether it starts with Windows.

use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};

use alefwall_core::TRAY_FILE;
use alefwall_watch::net;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId, PostMessageW, WM_CLOSE},
    },
    core::{PCWSTR, w},
};

pub mod guarding;
pub mod mullvad;
pub mod vpn;
pub mod start;

/// The kind of window behind the icon. It is never shown.
pub const WINDOW: PCWSTR = w!("Alefwall tray");

/// Where the window and the icon keep their small files. Both run without administrator
/// rights, so this is in the person's profile.
pub fn folder() -> PathBuf {
    let base = env::var_os("LOCALAPPDATA").map_or_else(env::temp_dir, PathBuf::from);
    base.join(alefwall_core::DATA_FOLDER)
}

/// The windows of icons that run from this very file.
fn windows_of(file: &Path) -> Vec<HWND> {
    let (mut found, mut last) = (Vec::new(), None);
    // SAFETY: Windows gives the next one of its own list each time.
    while let Ok(next) = unsafe { FindWindowExW(None, last, WINDOW, None) } {
        if next.is_invalid() || found.len() == 20 {
            break;
        }
        found.push(next);
        last = Some(next);
    }
    found.retain(|&window| program(window).is_some_and(|path| path.as_os_str().eq_ignore_ascii_case(file)));
    found
}

fn program(window: HWND) -> Option<PathBuf> {
    let mut pid = 0;
    // SAFETY: a plain question.
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    net::program(pid)
}

/// Where the program for the icon is, if it came with this copy.
pub fn file(folder: &Path) -> Option<PathBuf> {
    Some(folder.join(TRAY_FILE)).filter(|file| file.is_file())
}

pub fn is_there(file: &Path) -> bool {
    !windows_of(file).is_empty()
}

/// Shows the icon. A second one ends by itself.
pub fn show(file: &Path) -> bool {
    Command::new(file).spawn().is_ok()
}

/// Asks the icon to go, as its own menu would.
pub fn close(file: &Path) {
    for window in windows_of(file) {
        // SAFETY: a plain message to our own program.
        let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

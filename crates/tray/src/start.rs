//! Starting with Windows, for this person only. It uses the same list as other programs, so
//! it also shows in Windows' own settings for startup apps.

use std::path::Path;

use windows::{
    Win32::{
        Foundation::ERROR_SUCCESS,
        System::Registry::{
            HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
        },
    },
    core::{HSTRING, w},
};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Windows notes that a person turned one off in its settings.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

/// Test builds use a list of their own, never the real one.
fn place(key: &str) -> HSTRING {
    if cfg!(any(test, feature = "trial")) {
        format!(r"Software\Alefwall practice {}\{key}", std::process::id()).into()
    } else {
        key.into()
    }
}

fn line(file: &Path) -> String {
    format!("\"{}\"", file.display())
}

fn turned_off_in_windows() -> bool {
    let (mut state, mut length) = ([0u8; 32], 32);
    // SAFETY: the buffer is as long as stated.
    let found = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &place(APPROVED), w!("Alefwall"), RRF_RT_REG_BINARY, None, Some(state.as_mut_ptr().cast()), Some(&mut length))
    };
    // An odd first byte means off.
    found == ERROR_SUCCESS && length > 0 && state[0] & 1 == 1
}

pub fn is_on(file: &Path) -> bool {
    let (mut text, mut length) = ([0u16; 1024], 2048);
    // SAFETY: the buffer is as long as stated.
    let found = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &place(RUN), w!("Alefwall"), RRF_RT_REG_SZ, None, Some(text.as_mut_ptr().cast()), Some(&mut length))
    };
    let text = &text[..(length as usize / 2).saturating_sub(1).min(1023)];
    found == ERROR_SUCCESS && String::from_utf16_lossy(text).eq_ignore_ascii_case(&line(file)) && !turned_off_in_windows()
}

/// Returns whether it worked.
pub fn set(file: &Path, on: bool) -> bool {
    // SAFETY: plain calls about our own two values.
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &place(APPROVED), w!("Alefwall"));
        if on {
            let text: Vec<u16> = line(file).encode_utf16().chain([0]).collect();
            let bytes = size_of_val(text.as_slice()) as u32;
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, &place(RUN), w!("Alefwall"), REG_SZ.0, Some(text.as_ptr().cast()), bytes);
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &place(RUN), w!("Alefwall"));
        }
    }
    is_on(file) == on
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Registry::{REG_BINARY, RegDeleteTreeW};

    #[test]
    fn it_can_be_turned_on_and_off() {
        let (ours, other) = (Path::new(r"C:\Some folder\alefwall-tray.exe"), Path::new(r"C:\Other\alefwall-tray.exe"));
        assert!(!is_on(ours));
        assert!(set(ours, true) && is_on(ours));
        assert!(!is_on(other), "another copy");
        // Turned off in Windows' own settings.
        let off = [3u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        // SAFETY: the bytes are there for the call.
        let _ = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &place(APPROVED), w!("Alefwall"), REG_BINARY.0, Some(off.as_ptr().cast()), 12) };
        assert!(!is_on(ours));
        assert!(set(ours, true) && is_on(ours), "the person asked for it again");
        assert!(set(ours, false) && !is_on(ours));
        let all: HSTRING = format!(r"Software\Alefwall practice {}", std::process::id()).into();
        // SAFETY: only this test's own list.
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &all) };
    }
}

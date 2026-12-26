//! Which app a program belongs to, and which programs are left alone.

use std::{os::windows::ffi::OsStrExt, path::{Path, PathBuf}, sync::OnceLock};

use alefwall_core::diary::short;
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;

pub const WINDOWS_ITSELF: &str = "windows itself";
pub const SERVICES: &str = "windows services";
pub const LOST: &str = "not known";

/// Which app a program belongs to. Windows runs its services in many copies of one
/// program, which are shown as one.
pub fn key(path: Option<&PathBuf>, pid: u32) -> String {
    match path {
        _ if pid == 4 => WINDOWS_ITSELF.into(),
        None => LOST.into(),
        Some(path) if is_service_host(path) => SERVICES.into(),
        Some(path) => short(&same_after_update(path)).into_owned(),
    }
}

/// Windows' own program folder, small letters. Asked once.
fn system() -> &'static str {
    static FOLDER: OnceLock<String> = OnceLock::new();
    FOLDER.get_or_init(|| {
        let mut path = [0; 300];
        // SAFETY: Windows writes at most that many letters and says how many.
        let length = unsafe { GetSystemDirectoryW(Some(&mut path)) } as usize;
        String::from_utf16_lossy(path.get(..length).unwrap_or_default()).to_lowercase()
    })
}

fn is_service_host(path: &Path) -> bool {
    path.to_string_lossy().to_lowercase().strip_prefix(system()) == Some("\\svchost.exe") && !system().is_empty()
}

/// The same app after an update, when its folder is named after its version. Only used to
/// keep one line of history; the signature is always checked for the real file.
fn same_after_update(path: &Path) -> String {
    let part = |part: &std::ffi::OsStr| {
        let part = part.to_string_lossy().to_lowercase();
        let version = part.split(|c: char| !c.is_ascii_digit() && c != '.').any(|p| p.trim_matches('.').contains('.'));
        if version && !part.ends_with(".exe") { "*".into() } else { part }
    };
    debug_assert!(path.as_os_str().encode_wide().count() < 32_768);
    path.iter().map(part).collect::<Vec<_>>().join("\\")
}

/// Games and their anti-cheat. Their files are left alone, not even read.
pub fn hands_off(path: &Path) -> bool {
    let path = path.to_string_lossy().to_lowercase();
    ["riot games", "riot vanguard", "steamapps\\common", "epic games\\", "xboxgames", "easyanticheat", "battleye", "faceit", "ea games", "gog galaxy\\games", "battle.net\\games"]
        .iter()
        .any(|part| path.contains(&format!("\\{part}")))
}

pub fn is_mullvad(path: &str) -> bool {
    path.to_lowercase().contains(":\\program files\\mullvad vpn\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_windows_own_service_host_counts_as_windows() {
        let host = |path: &str| key(Some(&path.into()), 8);
        let real = format!("{}\\svchost.exe", system());
        assert_eq!((host(&real), host(&real.to_uppercase())), (SERVICES.into(), SERVICES.into()));
        for other in ["q:\\windows\\system32\\svchost.exe", "\\\\pc\\c:\\windows\\system32\\svchost.exe", "c:\\x\\svchost.exe"] {
            assert_ne!(host(other), SERVICES, "{other}");
        }
    }

    #[test]
    fn updates_keep_their_history() {
        let discord = |v| same_after_update(Path::new(&format!("C:\\Users\\x\\AppData\\Local\\Discord\\app-{v}\\Discord.exe")));
        assert_eq!(discord("1.0.9100"), discord("1.0.9200"));
        assert_ne!(same_after_update(Path::new("C:\\a\\one.exe")), same_after_update(Path::new("C:\\b\\one.exe")));
        assert!(same_after_update(Path::new("C:\\a\\tool-2.1.exe")).ends_with("tool-2.1.exe"));
    }
}

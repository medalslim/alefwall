//! Which app a program belongs to, and which programs are left alone.

use std::{
    collections::HashMap,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use alefwall_core::{
    diary::short,
    signature::{self, Stamp},
    verified::Signature,
};
use windows::{
    Win32::System::{
        Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
        SystemInformation::GetSystemDirectoryW,
    },
    core::w,
};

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

/// Where Windows installs programs. Only administrators can put anything there. It comes from
/// Windows' own settings, because anyone can change what their environment says.
pub fn program_files() -> Option<&'static Path> {
    static FOLDER: OnceLock<Option<PathBuf>> = OnceLock::new();
    let read = || {
        let (mut text, mut size) = ([0u16; 300], 600u32);
        // SAFETY: the buffer is as long as stated.
        let read = unsafe {
            RegGetValueW(HKEY_LOCAL_MACHINE, w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion"), w!("ProgramFilesDir"), RRF_RT_REG_SZ, None, Some(text.as_mut_ptr().cast()), Some(&mut size))
        };
        let end = text.iter().position(|&c| c == 0)?;
        (read.is_ok() && end > 3).then(|| String::from_utf16_lossy(&text[..end]).into())
    };
    FOLDER.get_or_init(read).as_deref()
}

fn in_mullvads_folder(path: &str) -> bool {
    let Some(folder) = program_files() else { return false };
    let folder = format!("{}\\mullvad vpn\\", folder.to_string_lossy()).to_lowercase();
    path.to_lowercase().strip_prefix(&folder).is_some_and(|rest| !rest.contains(".."))
}

/// Mullvad's own program, in the place where it is installed. Its folder alone proves nothing.
pub fn is_mullvad(path: &str, signature: &Signature) -> bool {
    matches!(signature, Signature::Valid(by) if by == "Mullvad VPN AB") && in_mullvads_folder(path)
}

/// Which running programs are the VPN's own. Each file is checked once, and again when it
/// changes.
#[derive(Default)]
pub struct Own(HashMap<PathBuf, (Stamp, bool)>);

impl Own {
    pub fn is(&mut self, path: &Path) -> bool {
        let text = path.to_string_lossy();
        if !in_mullvads_folder(&text) {
            return false;
        }
        let Some(stamp) = Stamp::of(path) else { return false };
        if let Some((then, own)) = self.0.get(path) && *then == stamp {
            return *own;
        }
        let signature = signature::check(path);
        let own = is_mullvad(&text, &signature) && Stamp::of(path) == Some(stamp);
        // If it couldn't be read, the next look tries again.
        if signature != Signature::Unknown {
            self.0.insert(path.into(), (stamp, own));
        }
        own
    }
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
    fn a_folder_name_does_not_make_a_vpn() {
        let (folder, by) = (program_files().unwrap().to_string_lossy().into_owned(), Signature::Valid("Mullvad VPN AB".into()));
        assert!(is_mullvad(&format!("{folder}\\Mullvad VPN\\resources\\mullvad-daemon.exe"), &by));
        let there = format!("{folder}\\Mullvad VPN\\x.exe");
        for other in [Signature::None, Signature::Bad, Signature::Unknown, Signature::Valid("Somebody".into())] {
            assert!(!is_mullvad(&there, &other), "{other:?}");
        }
        for path in ["q:\\program files\\mullvad vpn\\x.exe", "c:\\users\\a\\c:\\program files\\mullvad vpn\\x.exe", "\\\\pc\\c\\program files\\mullvad vpn\\x.exe", &format!("{folder}\\Mullvad VPN\\..\\Other\\x.exe"), &format!("{folder}\\Mullvad VPN 2\\x.exe")] {
            assert!(!is_mullvad(path, &by), "{path}");
        }
        let mut own = Own::default();
        assert!(!own.is(Path::new(&there)) && !own.is(&std::env::current_exe().unwrap()) && own.0.is_empty());
    }

    #[test]
    fn updates_keep_their_history() {
        let discord = |v| same_after_update(Path::new(&format!("C:\\Users\\x\\AppData\\Local\\Discord\\app-{v}\\Discord.exe")));
        assert_eq!(discord("1.0.9100"), discord("1.0.9200"));
        assert_ne!(same_after_update(Path::new("C:\\a\\one.exe")), same_after_update(Path::new("C:\\b\\one.exe")));
        assert!(same_after_update(Path::new("C:\\a\\tool-2.1.exe")).ends_with("tool-2.1.exe"));
    }
}

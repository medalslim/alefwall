//! Which app a program belongs to, and which programs are left alone.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use alefwall_core::{
    diary::short,
    exact::{is_odd, text},
    programs,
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
        Some(path) => short(&programs::key(&text(path))).into_owned(),
    }
}

/// Windows' own program folder, small letters. Asked once.
fn system() -> &'static str {
    static FOLDER: OnceLock<String> = OnceLock::new();
    FOLDER.get_or_init(|| {
        let mut path = [0; 300];
        // SAFETY: Windows writes at most that many letters and says how many.
        let length = unsafe { GetSystemDirectoryW(Some(&mut path)) } as usize;
        programs::small(&String::from_utf16_lossy(path.get(..length).unwrap_or_default()))
    })
}

/// Windows' own folder.
pub fn windows_folder() -> &'static str {
    system().rsplit_once('\\').map_or("", |(folder, _)| folder)
}

pub fn in_windows_folder(path: &str) -> bool {
    let folder = windows_folder();
    !folder.is_empty() && programs::small(path).strip_prefix(folder).is_some_and(|rest| rest.starts_with('\\'))
}

fn is_service_host(path: &Path) -> bool {
    programs::small(&text(path)).strip_prefix(system()) == Some("\\svchost.exe") && !system().is_empty()
}

/// Games and their anti-cheat. Their files are left alone, not even read.
pub fn hands_off(path: &Path) -> bool {
    let path = text(path).to_lowercase();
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

/// Its place inside this folder of installed programs.
fn place_in(folder: &str, path: &str) -> Option<String> {
    let folder = programs::small(&format!("{}\\{folder}\\", program_files()?.to_string_lossy()));
    programs::small(path).strip_prefix(&folder).filter(|rest| !rest.contains("..") && !is_odd(path)).map(String::from)
}

fn in_mullvads_folder(path: &str) -> bool {
    place_in("mullvad vpn", path).is_some()
}

fn is_meshs_place(path: &str) -> bool {
    place_in("tailscale", path).is_some_and(|rest| rest == "tailscaled.exe")
}

/// The program that wraps the packets of a mesh network, in the place where it is installed.
pub fn is_mesh(path: &str, signature: &Signature) -> bool {
    matches!(signature, Signature::Valid(by) if by == "Tailscale Inc.") && is_meshs_place(path)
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
        in_mullvads_folder(&text(path)) && self.check(path, is_mullvad)
    }

    pub fn is_mesh(&mut self, path: &Path) -> bool {
        is_meshs_place(&text(path)) && self.check(path, is_mesh)
    }

    fn check(&mut self, path: &Path, own: fn(&str, &Signature) -> bool) -> bool {
        let Some(stamp) = Stamp::of(path) else { return false };
        if let Some((then, own)) = self.0.get(path) && *then == stamp {
            return *own;
        }
        let signature = signature::check(path);
        let own = own(&text(path), &signature) && Stamp::of(path) == Some(stamp);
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
    fn letters_are_the_same_only_where_windows_says_so() {
        use windows::Win32::Globalization::{CSTR_EQUAL, CompareStringOrdinal};
        let mut groups = std::collections::HashMap::<String, Vec<char>>::new();
        for c in (1..0x1_0000).filter_map(char::from_u32) {
            groups.entry(programs::small(&c.to_string())).or_default().push(c);
        }
        let text = |c: char| c.encode_utf16(&mut [0; 2]).to_vec();
        // SAFETY: compares two short texts.
        let wrong = |pair: &&[char]| unsafe { CompareStringOrdinal(&text(pair[0]), &text(pair[1]), true) } != CSTR_EQUAL;
        let wrong: Vec<_> = groups.values().flat_map(|group| group.windows(2)).filter(wrong).collect();
        assert!(wrong.is_empty(), "{wrong:x?}");
        assert!(groups.values().filter(|group| group.len() == 2).count() > 500, "and most capitals are known");
    }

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
        let mesh = Signature::Valid("Tailscale Inc.".into());
        assert!(is_mesh(&format!("{folder}\\Tailscale\\tailscaled.exe"), &mesh) && !is_mesh(&format!("{folder}\\Tailscale\\tailscaled.exe"), &by));
        for path in ["\\Tailscale\\x\\tailscaled.exe", "\\Tailscale\\other.exe", "\\Tailscale\\..\\x\\tailscaled.exe", "\\Tailscale.\\tailscaled.exe"] {
            assert!(!is_mesh(&format!("{folder}{path}"), &mesh), "{path}");
        }
        assert!(!is_mesh("C:\\Users\\x\\Tailscale\\tailscaled.exe", &mesh));
        let mut own = Own::default();
        assert!(!own.is(Path::new(&there)) && !own.is(&std::env::current_exe().unwrap()) && own.0.is_empty());
    }
}

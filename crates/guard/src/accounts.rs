//! The people who have a folder of their own on this PC.

use alefwall_rules::{File, small};
use windows::{
    Win32::System::Registry::{HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW},
    core::{HSTRING, PCWSTR, PWSTR},
};

const PROFILES: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList";

/// Each person's number and folder, in small letters.
pub type Homes = fn() -> Vec<(String, String)>;

/// Real people have such numbers. Windows' own accounts and services do not.
fn is_person(sid: &str) -> bool {
    sid.starts_with("S-1-5-21-") || sid.starts_with("S-1-12-1-")
}

pub fn homes() -> Vec<(String, String)> {
    let mut all = HKEY::default();
    let mut found = Vec::new();
    // SAFETY: the buffers are as long as stated, and the key is closed below.
    unsafe {
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(PROFILES), None, KEY_READ, &mut all).is_err() {
            return found;
        }
        for n in 0.. {
            let mut name = [0u16; 256];
            let mut long = name.len() as u32;
            if RegEnumKeyExW(all, n, Some(PWSTR(name.as_mut_ptr())), &mut long, None, None, None, None).is_err() {
                break;
            }
            let mut folder = [0u16; 1024];
            let mut size = size_of_val(&folder) as u32;
            let sid = String::from_utf16_lossy(&name[..long as usize]);
            if is_person(&sid) && RegGetValueW(all, PCWSTR(name.as_ptr()), &HSTRING::from("ProfileImagePath"), RRF_RT_REG_SZ, None, Some(folder.as_mut_ptr().cast()), Some(&mut size)).is_ok() {
                let end = folder.iter().position(|&c| c == 0).unwrap_or(folder.len());
                found.push((sid, small(String::from_utf16_lossy(&folder[..end]).trim_end_matches('\\'))));
            }
        }
        let _ = RegCloseKey(all);
    }
    found
}

/// Whether a file lies in the folder of somebody else than `sid`. If Windows doesn't say which
/// folder is theirs, that goes for the folders of all people.
pub fn is_anothers(file: &File, sid: &str, homes: &[(String, String)]) -> bool {
    let path = small(file.path());
    let inside = |folder: &str| path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('\\'));
    match homes.iter().find(|(who, _)| who == sid) {
        Some((_, own)) if inside(own) => false,
        Some(_) if homes.iter().any(|(who, folder)| who != sid && inside(folder)) => true,
        // Also what is left of somebody whom Windows doesn't know any more.
        Some((_, own)) => own.rsplit_once('\\').is_some_and(|(people, _)| people.contains('\\') && inside(people) && !inside(&format!("{people}\\public"))),
        None => path.get(1..).is_some_and(|rest| rest.starts_with(r":\users\") && !rest.starts_with(r":\users\public\")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whoever_runs_this_test_has_a_folder() {
        let me = alefwall_service::home::me().unwrap();
        let homes = homes();
        let own = &homes.iter().find(|(sid, _)| *sid == me).unwrap().1;
        assert!(own.contains(":\\") && !own.contains('%'));
        assert!(!is_anothers(&File::new(&format!("{own}\\a.exe")).unwrap(), &me, &homes));
    }

    #[test]
    fn only_folders_of_others_are_private() {
        let homes = [("S-1-5-21-1".to_string(), r"c:\users\ann".to_string()), ("S-1-5-21-2".into(), r"d:\people\ben".into())];
        let of = |path: &str, sid: &str| is_anothers(&File::new(path).unwrap(), sid, &homes);
        for (path, anothers) in [
            (r"C:\Users\Ann\a.exe", false), (r"C:\Users\Annabel\a.exe", true), (r"D:\People\Ben\a.exe", true), (r"C:\Users\Public\a.exe", false),
            (r"C:\Program Files\A\a.exe", false), (r"D:\Games\a.exe", false), (r"C:\Users\Gone\a.exe", true),
        ] {
            assert_eq!(of(path, "S-1-5-21-1"), anothers, "{path}");
        }
        assert!(of(r"C:\Users\Ann\a.exe", "S-1-5-21-2") && !of(r"D:\People\Ben\a.exe", "S-1-5-21-2"));
        // Somebody whose folder isn't known sees none of them.
        assert!(of(r"C:\Users\Ann\a.exe", "S-1-5-21-3") && !of(r"C:\Users\Public\a.exe", "S-1-5-21-3") && !of(r"C:\Program Files\a.exe", "S-1-5-21-3"));
    }
}

//! Programs that Windows asks about before they are blocked: Windows' own, and those that protect
//! the PC. Otherwise any program could use Alefwall to cut an antivirus off.

use alefwall_rules::{File, key, small};
use alefwall_service::home;
use windows::{
    Win32::{
        System::Registry::{HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_VALUE_TYPE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW},
        System::Environment::ExpandEnvironmentStringsW,
        UI::Shell::FOLDERID_Windows,
    },
    core::{HSTRING, PCWSTR, PWSTR},
};

const SERVICES: &str = r"SYSTEM\CurrentControlSet\Services";
/// What Windows Security lists: antivirus, firewalls, and protection against spying.
const SECURITY: [&str; 3] = [r"SOFTWARE\Microsoft\Security Center\Provider\Av", r"SOFTWARE\Microsoft\Security Center\Provider\Fw", r"SOFTWARE\Microsoft\Security Center\Provider\As"];
/// In every Windows, also when its service was changed.
const DEFENDER: [&str; 3] = [r":\programdata\microsoft\windows defender\", r":\program files\windows defender\", r":\program files\windows defender advanced threat protection\"];

/// Whether Windows has to ask before this one is blocked. If Windows can't be asked what it
/// protects, that is a yes.
pub fn needs_care(file: &File) -> bool {
    let path = small(file.path());
    let windows = home::folder(&FOLDERID_Windows).and_then(|folder| folder.to_str().map(small));
    if windows.is_none_or(|windows| path.starts_with(&format!("{windows}\\"))) || DEFENDER.iter().any(|folder| path[1..].starts_with(folder)) {
        return true;
    }
    protected().is_none_or(|folders| is_in(file, &folders)) || is_in(file, &listed())
}

/// In one of these folders or below, whatever the version in the folder's name.
fn is_in(file: &File, folders: &[String]) -> bool {
    let key = file.key();
    folders.iter().any(|folder| key.starts_with(folder))
}

/// The folders of all services that Windows itself protects against other programs. Windows
/// does that for an antivirus of any maker.
fn protected() -> Option<Vec<String>> {
    let mut folders = Vec::new();
    each(SERVICES, |all, name| {
        let (mut protected, mut size) = (0u32, 4u32);
        // SAFETY: the number is as long as stated.
        let found = unsafe { RegGetValueW(all, name, &HSTRING::from("LaunchProtected"), RRF_RT_REG_DWORD, None, Some((&raw mut protected).cast()), Some(&mut size)) };
        if found.is_ok() && protected != 0 {
            folders.extend(words(all, name, "ImagePath").and_then(|command| folder_of(&command)));
        }
    })?;
    // Windows has some of its own, so none at all means that it could not be read.
    (!folders.is_empty()).then_some(folders)
}

/// The folders of what Windows Security lists. Not every one of those has a protected service.
/// Only administrators can change that list.
fn listed() -> Vec<String> {
    let mut folders = Vec::new();
    for kind in SECURITY {
        // One that isn't there means that nothing of that kind is.
        let _ = each(kind, |all, name| folders.extend(["PRODUCTEXE", "REPORTINGEXE"].iter().filter_map(|value| folder_of(&words(all, name, value)?))));
    }
    folders
}

/// Calls `look` for every key in this one. None if it can't be opened.
fn each(path: &str, mut look: impl FnMut(HKEY, PCWSTR)) -> Option<()> {
    let mut all = HKEY::default();
    // SAFETY: the name has as much room as stated and lives during the call, and the key is
    // closed below.
    unsafe {
        RegOpenKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(path), None, KEY_READ, &mut all).ok().ok()?;
        for n in 0.. {
            let mut name = [0u16; 256];
            let mut long = name.len() as u32;
            if RegEnumKeyExW(all, n, Some(PWSTR(name.as_mut_ptr())), &mut long, None, None, None, None).is_err() {
                break;
            }
            look(all, PCWSTR(name.as_ptr()));
        }
        let _ = RegCloseKey(all);
    }
    Some(())
}

/// A text there, with folders in place of names such as %ProgramFiles%.
fn words(all: HKEY, name: PCWSTR, value: &str) -> Option<String> {
    let mut text = [0u16; 1024];
    let mut size = size_of_val(&text) as u32;
    // SAFETY: the room is as large as stated.
    unsafe { RegGetValueW(all, name, &HSTRING::from(value), RRF_RT_REG_SZ, None::<*mut REG_VALUE_TYPE>, Some(text.as_mut_ptr().cast()), Some(&mut size)) }.ok().ok()?;
    let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    let text = HSTRING::from_wide(&text[..end]);
    // The list of Windows Security keeps such names as they are.
    let mut whole = [0u16; 1024];
    // SAFETY: the room is as large as the function sees.
    let long = unsafe { ExpandEnvironmentStringsW(&text, Some(&mut whole)) } as usize;
    Some(if (1..=whole.len()).contains(&long) { String::from_utf16_lossy(&whole[..long - 1]) } else { text.to_string_lossy() })
}

/// The folder in a service's command line, in the shape of `File::key`.
fn folder_of(command: &str) -> Option<String> {
    let command = command.trim().trim_start_matches('"');
    let end = command.to_lowercase().find(".exe")?;
    let (folder, _) = command.get(..end)?.rsplit_once('\\')?;
    // Not a whole drive.
    folder.contains('\\').then(|| key(&format!("{folder}\\x")).trim_end_matches('x').into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str) -> File {
        File::new(path).unwrap()
    }

    #[test]
    fn windows_and_its_antivirus_need_care_and_other_apps_do_not() {
        let windows = home::folder(&FOLDERID_Windows).unwrap();
        let windows = windows.to_str().unwrap();
        for path in [format!(r"{windows}\System32\smartscreen.exe"), format!(r"{windows}\explorer.exe"), r"C:\ProgramData\Microsoft\Windows Defender\Platform\4.18.1-0\MsMpEng.exe".into()] {
            assert!(needs_care(&file(&path)), "{path}");
        }
        for path in [r"C:\Apps\a.exe", r"C:\Windowsill\a.exe"] {
            assert!(!needs_care(&file(path)), "{path}");
        }
        assert!(protected().is_some());
    }

    /// Whatever is listed on the PC where this runs: Defender always is, except on servers.
    #[test]
    fn what_windows_security_lists_needs_care() {
        let folders = listed();
        println!("{} folders", folders.len());
        for folder in folders {
            assert!(needs_care(&file(&format!("{}scan.exe", folder.replace('*', "1.2")))), "{folder}");
        }
    }

    #[test]
    fn a_protected_service_covers_its_folder_in_every_version() {
        let folders: Vec<_> = [r#""C:\Program Files\Guard\4.18.2\Service.exe" -k x"#, r"D:\Other\av.exe", r"C:\av.exe", "", r"\SystemRoot\x"].iter().filter_map(|command| folder_of(command)).collect();
        assert_eq!(folders, [r"c:\program files\guard\*\", r"d:\other\"]);
        assert!(is_in(&file(r"C:\Program Files\Guard\4.19.0\sub\Scan.exe"), &folders) && is_in(&file(r"D:\Other\a.exe"), &folders));
        assert!(!is_in(&file(r"C:\Program Files\Guard\a.exe"), &folders) && !is_in(&file(r"D:\Others\a.exe"), &folders));
    }
}

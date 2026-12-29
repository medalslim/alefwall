//! Decides whether a Windows service is ours. Only reads; it changes nothing.

use std::path::{Path, PathBuf};

use alefwall_core::{EARLIER_SERVICE_NAMES, GUARD_NAME, INSTALL_FOLDER, SERVICE_NAME};
use windows::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfigW,
    QueryServiceStatusEx, SC_HANDLE, SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO, SERVICE_QUERY_CONFIG,
    SERVICE_QUERY_STATUS, SERVICE_STATUS_PROCESS, SERVICE_STOPPED, SERVICE_WIN32_OWN_PROCESS,
};
use windows::core::{HRESULT, HSTRING, PCWSTR};

/// Windows error 1060: there is no service with this name.
const NOT_INSTALLED: HRESULT = HRESULT(0x8007_0424_u32 as i32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    Ours,
    NotInstalled,
    SomeoneElse,
}

/// Looks up a service by its exact name. A name that was never ours is refused
/// without looking.
pub fn owner(name: &str) -> windows::core::Result<Owner> {
    if !known(name) {
        return Ok(Owner::SomeoneElse);
    }
    let Some(command) = command_of(name)? else {
        return Ok(Owner::NotInstalled);
    };
    Ok(if is_ours(name, &command, &our_folders()) {
        Owner::Ours
    } else {
        Owner::SomeoneElse
    })
}

/// Whether a service of ours is stopped, or gone.
pub fn is_stopped(name: &str) -> windows::core::Result<bool> {
    Ok(owner(name)? != Owner::SomeoneElse && status_of(name)?.is_none_or(|now| now.dwCurrentState == SERVICE_STOPPED))
}

/// The number of the process of a service of ours, or 0 if it has none for itself.
pub fn process(name: &str) -> windows::core::Result<u32> {
    if owner(name)? != Owner::Ours {
        return Ok(0);
    }
    Ok(status_of(name)?.map_or(0, |now| own_process(&now)))
}

/// Not the number of a process that several services share.
fn own_process(now: &SERVICE_STATUS_PROCESS) -> u32 {
    if now.dwServiceType == SERVICE_WIN32_OWN_PROCESS { now.dwProcessId } else { 0 }
}

fn is_todays(name: &str) -> bool {
    name == SERVICE_NAME || name == GUARD_NAME
}

/// Whether a service with this name is or was ours.
pub fn known(name: &str) -> bool {
    is_todays(name) || EARLIER_SERVICE_NAMES.contains(&name)
}

/// The earlier names could belong to another app, so for those the program must
/// also be inside one of our own folders.
fn is_ours(name: &str, command: &str, folders: &[PathBuf]) -> bool {
    if is_todays(name) {
        return true;
    }
    known(name) && program_of(command).is_some_and(|p| folders.iter().any(|f| inside(p, f)))
}

/// The folder this program is in, and the folder an installed version would use.
fn our_folders() -> Vec<PathBuf> {
    let here = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    let installed = std::env::var_os("ProgramFiles").map(|p| Path::new(&p).join(INSTALL_FOLDER));
    here.into_iter().chain(installed).collect()
}

/// The program in a service's command line, without its options. None if that is
/// not certain; the service is then left alone.
fn program_of(command: &str) -> Option<&str> {
    let command = command.trim();
    let command = command.strip_prefix(r"\??\").unwrap_or(command);
    if let Some(quoted) = command.strip_prefix('"') {
        return quoted.split_once('"').map(|(program, _)| program);
    }
    // Without quotes, Windows tries each space in turn, so a path with spaces is
    // not certain.
    let program = command.split_whitespace().next()?;
    program
        .to_ascii_lowercase()
        .ends_with(".exe")
        .then_some(program)
}

fn inside(program: &str, folder: &Path) -> bool {
    let Some(folder) = folder.to_str() else {
        return false;
    };
    let folder = folder.trim_end_matches('\\').to_lowercase();
    let program = program.to_lowercase();
    // A whole drive is never "our folder", and a path must say exactly where it goes.
    if folder.len() < 4 || program.contains(['/', '%']) || program.split('\\').any(|p| p == "..") {
        return false;
    }
    program
        .strip_prefix(&folder)
        .is_some_and(|rest| rest.starts_with('\\') && rest.ends_with(".exe"))
}

struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

/// None if there is no such service.
fn open(name: &str, rights: u32) -> windows::core::Result<Option<Handle>> {
    // SAFETY: the names live through the calls, and each handle is closed once.
    unsafe {
        let manager = Handle(OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT)?);
        match OpenServiceW(manager.0, &HSTRING::from(name), rights) {
            Ok(service) => Ok(Some(Handle(service))),
            Err(error) if error.code() == NOT_INSTALLED => Ok(None),
            Err(error) => Err(error),
        }
    }
}

fn status_of(name: &str) -> windows::core::Result<Option<SERVICE_STATUS_PROCESS>> {
    let Some(service) = open(name, SERVICE_QUERY_STATUS)? else { return Ok(None) };
    let (mut now, mut needed) = (SERVICE_STATUS_PROCESS::default(), 0);
    // SAFETY: Windows fills exactly this structure, and gets its size.
    unsafe {
        let bytes = std::slice::from_raw_parts_mut((&raw mut now).cast::<u8>(), size_of_val(&now));
        QueryServiceStatusEx(service.0, SC_STATUS_PROCESS_INFO, Some(bytes), &mut needed)?;
    }
    Ok(Some(now))
}

/// The command line Windows would start the service with, or None if there is no
/// such service.
fn command_of(name: &str) -> windows::core::Result<Option<String>> {
    let Some(service) = open(name, SERVICE_QUERY_CONFIG)? else { return Ok(None) };
    unsafe {
        // 8 KB is the most Windows ever returns here. u64 keeps it aligned.
        let mut buffer = [0u64; 1024];
        let config: *mut QUERY_SERVICE_CONFIGW = buffer.as_mut_ptr().cast();
        let mut needed = 0;
        QueryServiceConfigW(
            service.0,
            Some(config),
            size_of_val(&buffer) as u32,
            &mut needed,
        )?;
        let path = (*config).lpBinaryPathName;
        Ok(Some(if path.is_null() {
            String::new()
        } else {
            String::from_utf16_lossy(path.as_wide())
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = r"C:\Users\Someone\Alefwall";
    const INSTALLED: &str = r"C:\Program Files\Alefwall";

    fn ours(name: &str, command: &str) -> bool {
        is_ours(name, command, &[HOME.into(), INSTALLED.into()])
    }

    #[test]
    fn todays_name_is_ours() {
        assert!(ours(
            "Alefwall",
            r#""C:\Program Files\Alefwall\alefwall.exe" --service"#
        ));
        assert!(ours("AlefwallGuard", r#""C:\Program Files\Alefwall\alefwall-guard.exe""#));
    }

    #[test]
    fn earlier_names_count_only_inside_our_folders() {
        for name in ["PortholeFirewall", "Porthole"] {
            assert!(ours(
                name,
                r#""C:\Program Files\Alefwall\service.exe" --run"#
            ));
            assert!(ours(
                name,
                r"C:\Users\Someone\Alefwall\dist\porthole-firewall.exe"
            ));
            assert!(ours(name, r"\??\c:\users\someone\ALEFWALL\service.exe -x"));
            for elsewhere in [
                r#""C:\Program Files\Porthole LAN service\porthole.exe""#,
                r"C:\Program Files\Porthole LAN service\porthole.exe",
                r"C:\Tools\porthole.exe",
                r#""C:\Program Files\Alefwall2\service.exe""#,
                r#""C:\Program Files\Alefwall\..\Porthole LAN service\porthole.exe""#,
                r#""C:\Program Files\Alefwall/../other/porthole.exe""#,
                r#""C:\Other\x.exe" "C:\Program Files\Alefwall\service.exe""#,
                r"C:\Other\x.exe C:\Users\Someone\Alefwall\service.exe",
                r"%ProgramFiles%\Alefwall\service.exe",
                r#""C:\Program Files\Alefwall\service.exe"#,
                r"C:\Program Files\Alefwall\service.exe",
                r"C:\Windows\System32\svchost.exe -k netsvcs",
                "",
            ] {
                assert!(!ours(name, elsewhere), "{name}: {elsewhere}");
            }
        }
    }

    #[test]
    fn other_names_are_never_ours() {
        let command = r#""C:\Program Files\Alefwall\service.exe""#;
        for name in [
            "PortholeLan",
            "portholelan",
            "porthole.exe",
            "porthole0",
            "Porthole LAN service",
            "Porthole virtual LAN",
            "Porthole*",
            "porthole",
            "Alefwall ",
            "Alefwall2",
            "Alefwallguard",
            "AlefwallGuard2",
            "Mullvad",
            "",
        ] {
            assert!(!ours(name, command), "{name}");
            assert_eq!(owner(name).unwrap(), Owner::SomeoneElse, "{name}");
        }
    }

    #[test]
    fn a_whole_drive_is_never_our_folder() {
        for drive in ["", r"C:\", "C:"] {
            assert!(!is_ours("Porthole", r"C:\x\porthole.exe", &[drive.into()]));
        }
    }

    #[test]
    fn reads_a_real_service() {
        // Every Windows has this one. It is only read.
        let command = command_of("EventLog").unwrap().expect("EventLog exists");
        assert!(command.to_lowercase().contains("svchost.exe"), "{command}");
        assert_eq!(command_of("Alefwall-does-not-exist").unwrap(), None);
        let now = status_of("EventLog").unwrap().expect("EventLog exists");
        assert!(now.dwCurrentState != SERVICE_STOPPED && now.dwProcessId > 4);
        assert!(status_of("Alefwall-does-not-exist").unwrap().is_none());
    }

    #[test]
    fn only_a_process_of_its_own_has_a_number_here() {
        let mut now = SERVICE_STATUS_PROCESS { dwServiceType: SERVICE_WIN32_OWN_PROCESS, dwProcessId: 4242, ..Default::default() };
        assert_eq!(own_process(&now), 4242);
        now.dwServiceType = windows::Win32::System::Services::SERVICE_WIN32_SHARE_PROCESS;
        assert_eq!(own_process(&now), 0);
        // Another program's service is never looked at.
        assert_eq!(process("EventLog").unwrap(), 0);
        assert!(!is_stopped("EventLog").unwrap());
    }
}

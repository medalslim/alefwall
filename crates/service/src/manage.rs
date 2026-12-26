//! Adds and removes the service. Run as administrator by our scripts and the installer, and
//! only ever about the one service with our exact name.

use std::{path::{Path, PathBuf}, time::{Duration, Instant}};

use alefwall_core::SERVICE_NAME;
use alefwall_service::{SERVICE_FILE, home, who::Team};
use windows::{
    Win32::{
        Foundation::{ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_NOT_ACTIVE},
        System::Services::*,
    },
    core::{HSTRING, PCWSTR, PWSTR, w},
};

use crate::fence;

pub mod ended {
    pub const WELL: u8 = 0;
    /// The folder is not closed to ordinary programs, or a file is not the tested one.
    pub const NOT_PROTECTED: u8 = 3;
    pub const NOT_ALLOWED: u8 = 4;
    /// A service with our name runs another program.
    pub const NOT_OURS: u8 = 5;
    /// It was added but does not run, so it was taken away again.
    pub const NOT_RUNNING: u8 = 6;
    pub const NOT_REMOVED: u8 = 7;
}

/// How often Windows starts it again after a crash: after 5 seconds, 30 seconds and 5 minutes,
/// and then not again before a day without a crash has passed.
const AGAIN: [u32; 3] = [5_000, 30_000, 300_000];
const FORGET: u32 = 24 * 60 * 60;

struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: opened by us, and closed only here.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

fn command() -> Option<(PathBuf, String)> {
    let path = std::env::current_exe().ok()?;
    let command = format!("\"{}\"", path.display());
    path.file_name().is_some_and(|name| name.eq_ignore_ascii_case(SERVICE_FILE)).then_some((path, command))
}

pub fn install() -> u8 {
    let Some(team) = Team::here() else { return ended::NOT_PROTECTED };
    let Some((_, command)) = command().filter(|_| team.is_whole(SERVICE_FILE)) else { return ended::NOT_PROTECTED };
    if home::root().is_none_or(|root| fence::make_root(&root).is_err()) {
        return ended::NOT_ALLOWED;
    }
    match add(&command) {
        Ok(true) => ended::WELL,
        Ok(false) => ended::NOT_OURS,
        Err(_) => {
            let _ = remove(false);
            ended::NOT_RUNNING
        }
    }
}

/// False if the name belongs to somebody else.
fn add(command: &str) -> windows::core::Result<bool> {
    let name = HSTRING::from(SERVICE_NAME);
    let program = HSTRING::from(command);
    // Windows' account for services with few rights. It is no administrator and has no
    // password, and on the network it is nobody.
    let account = w!("NT AUTHORITY\\LocalService");
    // SAFETY: everything pointed to lives until after the calls.
    unsafe {
        let all = Handle(OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE)?);
        let service = match OpenServiceW(all.0, &name, SERVICE_ALL_ACCESS) {
            Ok(service) => {
                let service = Handle(service);
                if !runs_ours(&service)? {
                    return Ok(false);
                }
                // Also turns it on again after an emergency reset.
                ChangeServiceConfigW(service.0, SERVICE_WIN32_OWN_PROCESS, SERVICE_AUTO_START, SERVICE_ERROR_NORMAL, &program, None, None, None, account, None, &name)?;
                service
            }
            Err(e) if e.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => {
                Handle(CreateServiceW(all.0, &name, &name, SERVICE_ALL_ACCESS, SERVICE_WIN32_OWN_PROCESS, SERVICE_AUTO_START, SERVICE_ERROR_NORMAL, &program, None, None, None, account, None)?)
            }
            Err(e) => return Err(e),
        };
        let mut words: Vec<u16> = "Watches which apps use the internet and how much. It blocks nothing.\0".encode_utf16().collect();
        set(&service, SERVICE_CONFIG_DESCRIPTION, &SERVICE_DESCRIPTIONW { lpDescription: PWSTR(words.as_mut_ptr()) })?;
        // An identity of its own, so that its files are closed to the other services.
        set(&service, SERVICE_CONFIG_SERVICE_SID_INFO, &SERVICE_SID_INFO { dwServiceSidType: SERVICE_SID_TYPE_UNRESTRICTED })?;
        // Passing through folders. Windows takes all other privileges away before it starts.
        let mut few: Vec<u16> = "SeChangeNotifyPrivilege\0\0".encode_utf16().collect();
        set(&service, SERVICE_CONFIG_REQUIRED_PRIVILEGES_INFO, &SERVICE_REQUIRED_PRIVILEGES_INFOW { pmszRequiredPrivileges: PWSTR(few.as_mut_ptr()) })?;
        let mut then: Vec<_> = AGAIN.iter().map(|&delay| SC_ACTION { Type: SC_ACTION_RESTART, Delay: delay }).collect();
        then.push(SC_ACTION { Type: SC_ACTION_NONE, Delay: 0 });
        let after = SERVICE_FAILURE_ACTIONSW { dwResetPeriod: FORGET, cActions: then.len() as u32, lpsaActions: then.as_mut_ptr(), ..Default::default() };
        set(&service, SERVICE_CONFIG_FAILURE_ACTIONS, &after)?;
        match StartServiceW(service.0, None) {
            Err(e) if e.code() != ERROR_SERVICE_ALREADY_RUNNING.to_hresult() => return Err(e),
            _ => {}
        }
        // It has to stay for a moment, not only to begin.
        reaches(&service, SERVICE_RUNNING, Duration::from_secs(15))?;
        std::thread::sleep(Duration::from_secs(2));
        reaches(&service, SERVICE_RUNNING, Duration::from_secs(1))?;
    }
    Ok(true)
}

/// # Safety
/// `to` has to be what Windows expects for `what`, and all it points to has to be alive.
unsafe fn set<T>(service: &Handle, what: SERVICE_CONFIG, to: &T) -> windows::core::Result<()> {
    // SAFETY: the caller's promise.
    unsafe { ChangeServiceConfig2W(service.0, what, Some(std::ptr::from_ref(to).cast())) }
}

/// Stops and deletes it. With `history`, everybody's history goes too.
pub fn remove(history: bool) -> u8 {
    match take_away() {
        Ok(true) => {}
        Ok(false) => return ended::NOT_OURS,
        Err(_) => return ended::NOT_REMOVED,
    }
    #[cfg(not(feature = "trial"))]
    alefwall_counter::session::end_leftover(alefwall_counter::leftover::WATCHER);
    let Some(root) = home::root().filter(|root| history && root.exists()) else { return ended::WELL };
    // Never through a link, and nothing that others put there.
    if fence::is_ours(&root) && std::fs::remove_dir_all(root).is_ok() { ended::WELL } else { ended::NOT_REMOVED }
}

fn take_away() -> windows::core::Result<bool> {
    // SAFETY: plain calls; the handles are closed when dropped.
    unsafe {
        let all = Handle(OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT)?);
        let service = match OpenServiceW(all.0, &HSTRING::from(SERVICE_NAME), SERVICE_QUERY_CONFIG | SERVICE_QUERY_STATUS | SERVICE_STOP | DELETE_IT) {
            Ok(service) => Handle(service),
            Err(e) if e.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => return Ok(true),
            Err(e) => return Err(e),
        };
        if !runs_ours(&service)? {
            return Ok(false);
        }
        let mut status = SERVICE_STATUS::default();
        match ControlService(service.0, SERVICE_CONTROL_STOP, &mut status) {
            Err(e) if e.code() != ERROR_SERVICE_NOT_ACTIVE.to_hresult() => return Err(e),
            _ => reaches(&service, SERVICE_STOPPED, Duration::from_secs(20))?,
        }
        DeleteService(service.0)?;
    }
    Ok(true)
}

/// The right to delete, which Windows names the same for everything.
const DELETE_IT: u32 = 0x1_0000;

fn reaches(service: &Handle, state: SERVICE_STATUS_CURRENT_STATE, within: Duration) -> windows::core::Result<()> {
    let begin = Instant::now();
    loop {
        let mut status = SERVICE_STATUS::default();
        // SAFETY: Windows fills in the numbers.
        unsafe { QueryServiceStatus(service.0, &mut status) }?;
        if status.dwCurrentState == state {
            return Ok(());
        }
        if begin.elapsed() > within {
            return Err(ERROR_SERVICE_NOT_ACTIVE.into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Whether the service runs the program in this very folder.
fn runs_ours(service: &Handle) -> windows::core::Result<bool> {
    // The most Windows ever gives back here. u64 keeps it aligned.
    let mut buffer = [0u64; 1024];
    let config = buffer.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
    // SAFETY: the buffer is as long as stated, and the text lies in it.
    let runs = unsafe {
        QueryServiceConfigW(service.0, Some(config), size_of_val(&buffer) as u32, &mut 0)?;
        (*config).lpBinaryPathName.to_string().unwrap_or_default()
    };
    Ok(command().is_some_and(|(path, command)| is_same(&runs, &command, &path)))
}

fn is_same(runs: &str, command: &str, path: &Path) -> bool {
    runs.eq_ignore_ascii_case(command) || path.to_str().is_some_and(|path| runs.eq_ignore_ascii_case(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_program_in_this_folder_is_ours() {
        let path = Path::new("C:\\Program Files\\Alefwall\\alefwall-service.exe");
        let command = "\"C:\\Program Files\\Alefwall\\alefwall-service.exe\"";
        assert!(is_same(command, command, path) && is_same(&command.to_uppercase(), command, path));
        for other in ["", "C:\\Program Files\\Alefwall", "\"C:\\Other\\alefwall-service.exe\"", "\"C:\\Program Files\\Alefwall\\alefwall-service.exe\" --more"] {
            assert!(!is_same(other, command, path), "{other}");
        }
    }

    #[test]
    fn restarts_are_limited() {
        assert_eq!(AGAIN.len(), 3);
        assert!(AGAIN.iter().all(|&delay| delay >= 5_000) && FORGET >= 86_400);
    }
}

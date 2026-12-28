//! How Windows starts and stops the guard.

use std::{
    ffi::c_void,
    sync::{OnceLock, atomic::{AtomicIsize, Ordering}, mpsc::Sender},
};

use alefwall_core::GUARD_NAME;
use alefwall_guard::link;
use alefwall_service::{home, who::only_administrators_change};
use alefwall_wfp::Windows;
use windows::{
    Win32::{
        Foundation::{ERROR_CALL_NOT_IMPLEMENTED, NO_ERROR},
        System::Services::*,
    },
    core::{HSTRING, PWSTR},
};

use crate::{end_with_any_fault, guard::Guard, install, stopper, work};

static STATUS: AtomicIsize = AtomicIsize::new(0);
static STOP: OnceLock<Sender<()>> = OnceLock::new();

fn tell(state: SERVICE_STATUS_CURRENT_STATE, code: u32) {
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: if state == SERVICE_RUNNING { SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN } else { 0 },
        dwWin32ExitCode: code,
        dwWaitHint: 15_000,
        ..Default::default()
    };
    let handle = SERVICE_STATUS_HANDLE(STATUS.load(Ordering::Relaxed) as *mut c_void);
    // SAFETY: the handle Windows gave this service, which is never closed.
    let _ = unsafe { SetServiceStatus(handle, &status) };
}

unsafe extern "system" fn control(what: u32, _kind: u32, _data: *mut c_void, _mine: *mut c_void) -> u32 {
    match what {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            tell(SERVICE_STOP_PENDING, 0);
            if let Some(stop) = STOP.get() {
                let _ = stop.send(());
            }
        }
        SERVICE_CONTROL_INTERROGATE => {}
        _ => return ERROR_CALL_NOT_IMPLEMENTED.0,
    }
    NO_ERROR.0
}

/// Windows tells the running service what to do. This is where it begins.
pub fn dispatch() -> bool {
    let mut name: Vec<u16> = GUARD_NAME.encode_utf16().chain([0]).collect();
    let table = [SERVICE_TABLE_ENTRYW { lpServiceName: PWSTR(name.as_mut_ptr()), lpServiceProc: Some(main) }, SERVICE_TABLE_ENTRYW::default()];
    // SAFETY: the table and the name stay until the service has ended.
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) }.is_ok()
}

unsafe extern "system" fn main(_count: u32, _args: *mut PWSTR) {
    end_with_any_fault();
    let (give, take) = stopper();
    let _ = STOP.set(give);
    // SAFETY: the function above stays for as long as the program runs.
    let Ok(status) = (unsafe { RegisterServiceCtrlHandlerExW(&HSTRING::from(GUARD_NAME), Some(control), None) }) else { return };
    STATUS.store(status.0 as isize, Ordering::Relaxed);
    tell(SERVICE_START_PENDING, 0);
    // Rules that somebody else could have written are never used.
    let folder = home::root().map(|root| install::folder(&root)).filter(|folder| only_administrators_change(folder));
    let (Some(team), Some(folder), Some(essential), Ok(engine)) = (link::team(), folder, alefwall_guard::essential(), Windows::new()) else {
        return tell(SERVICE_STOPPED, 3);
    };
    let Ok(own) = std::env::current_exe() else { return tell(SERVICE_STOPPED, 3) };
    let way_back = ["alefwall-recovery.exe", "Reset-Alefwall.cmd"].map(|name| own.with_file_name(name)).to_vec();
    let guard = Guard::new(engine, folder.join("rules.json"), essential, install::publisher, alefwall_guard::careful::needs_care).only_with(way_back);
    tell(SERVICE_RUNNING, 0);
    work(team, "SY", guard, &take);
    tell(SERVICE_STOPPED, 0);
}

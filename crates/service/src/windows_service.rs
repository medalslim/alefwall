//! How Windows starts and stops the service.

use std::{ffi::c_void, sync::atomic::{AtomicIsize, Ordering}};

use alefwall_core::SERVICE_NAME;
use alefwall_service::{home, who::Team};
use windows::{
    Win32::{
        Foundation::{ERROR_CALL_NOT_IMPLEMENTED, NO_ERROR},
        System::Services::*,
    },
    core::{HSTRING, PWSTR},
};

use crate::{books::Books, end_with_any_fault, fence, order, orders, watch::Order, work};

static STATUS: AtomicIsize = AtomicIsize::new(0);

fn tell(state: SERVICE_STATUS_CURRENT_STATE, code: u32) {
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: if state == SERVICE_RUNNING { SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN | SERVICE_ACCEPT_SESSIONCHANGE } else { 0 },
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
            order(Order::Stop);
        }
        SERVICE_CONTROL_SESSIONCHANGE => order(Order::People),
        SERVICE_CONTROL_INTERROGATE => {}
        _ => return ERROR_CALL_NOT_IMPLEMENTED.0,
    }
    NO_ERROR.0
}

/// Windows tells the running service what to do. This is where it begins.
pub fn dispatch() -> bool {
    let mut name: Vec<u16> = SERVICE_NAME.encode_utf16().chain([0]).collect();
    let table = [SERVICE_TABLE_ENTRYW { lpServiceName: PWSTR(name.as_mut_ptr()), lpServiceProc: Some(main) }, SERVICE_TABLE_ENTRYW::default()];
    // SAFETY: the table and the name stay until the service has ended.
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) }.is_ok()
}

unsafe extern "system" fn main(_count: u32, _args: *mut PWSTR) {
    end_with_any_fault();
    let orders = orders();
    // SAFETY: the function above stays for as long as the program runs.
    let Ok(status) = (unsafe { RegisterServiceCtrlHandlerExW(&HSTRING::from(SERVICE_NAME), Some(control), None) }) else { return };
    STATUS.store(status.0 as isize, Ordering::Relaxed);
    tell(SERVICE_START_PENDING, 0);
    // The folder has to be the one that was made for us. The service never makes it itself.
    let root = home::root().filter(|root| fence::is_ours(root));
    let (Some(team), Some(root)) = (Team::here(), root) else {
        return tell(SERVICE_STOPPED, 3);
    };
    tell(SERVICE_RUNNING, 0);
    work(team, fence::SERVICE_SID, Books::new(root, |folder, sid| fence::fence_for(folder, sid, fence::SERVICE_SID)), &orders);
    tell(SERVICE_STOPPED, 0);
}

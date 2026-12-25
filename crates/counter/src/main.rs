//! alefwall-counter.exe: tells the window how many bytes each program sends and receives.
//! It sees sizes, never contents. It opens no file, no connection and no other program
//! than the window that started it, and changes nothing but its own counting session.
#![windows_subsystem = "windows"]

use std::{collections::HashMap, os::windows::ffi::OsStringExt, path::PathBuf, process::ExitCode};

use alefwall_core::counting::Amount;
use alefwall_counter::{ended, pipe_name, wire};
use windows::{
    Win32::{
        Foundation::{HANDLE, WAIT_TIMEOUT},
        Storage::FileSystem::{
            CreateFileW, FILE_READ_ATTRIBUTES, FILE_SHARE_NONE, FILE_WRITE_DATA, OPEN_EXISTING, SECURITY_ANONYMOUS,
            SECURITY_SQOS_PRESENT, WriteFile,
        },
        System::{
            Pipes::GetNamedPipeServerProcessId,
            Threading::{
                OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
                QueryFullProcessImageNameW, WaitForSingleObject,
            },
        },
    },
    core::{HSTRING, PWSTR},
};

mod modest;
#[cfg(not(feature = "trial"))]
mod events;
#[cfg(feature = "trial")]
#[path = "made_up.rs"]
mod events;

fn main() -> ExitCode {
    modest::give_up_what_is_not_needed();
    ExitCode::from(run() as u8)
}

fn run() -> i32 {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [window, once] = &args[..] else { return ended::NOT_FROM_A_WINDOW };
    let Ok(window) = window.parse::<u32>() else { return ended::NOT_FROM_A_WINDOW };
    if once.len() != 32 || !once.bytes().all(|b| b.is_ascii_hexdigit()) {
        return ended::NOT_FROM_A_WINDOW;
    }
    let Some((pipe, window)) = reach(window, once) else { return ended::WRONG_WINDOW };
    let mut events = match events::Events::start() {
        Ok(events) => events,
        Err(code) => return code,
    };
    let mut number = 0;
    // Ends with the window, or when it has closed the pipe. Dropping `events` ends the
    // counting session in every case.
    // SAFETY: waits for a handle that stays open.
    while unsafe { WaitForSingleObject(window, 1_000) } == WAIT_TIMEOUT {
        if !events.running() {
            return ended::NO_EVENTS;
        }
        let message = events.message(number);
        // SAFETY: the message stays until the call has ended.
        if unsafe { WriteFile(pipe, Some(&message), None, None) }.is_err() {
            break;
        }
        number = number.wrapping_add(1);
    }
    ended::NORMALLY
}

/// Opens the pipe of the window that started this, and only that: it has to be our own
/// program, in this very folder.
fn reach(window: u32, once: &str) -> Option<(HANDLE, HANDLE)> {
    let access = FILE_WRITE_DATA.0 | FILE_READ_ATTRIBUTES.0;
    // "Anonymous" keeps whoever holds the other end from acting with our rights.
    let how = SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS;
    // SAFETY: plain calls; both handles stay open until the program ends.
    unsafe {
        let pipe = CreateFileW(&HSTRING::from(pipe_name(window, once)), access, FILE_SHARE_NONE, None, OPEN_EXISTING, how, None).ok()?;
        let mut server = 0;
        GetNamedPipeServerProcessId(pipe, &mut server).ok()?;
        (server == window).then_some(())?;
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, window).ok()?;
        let mut path = [0u16; 1024];
        let mut length = path.len() as u32;
        QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut length).ok()?;
        let path = PathBuf::from(std::ffi::OsString::from_wide(&path[..length as usize]));
        let ours = std::env::current_exe().ok()?.with_file_name(events::window_file());
        path.as_os_str().eq_ignore_ascii_case(ours.as_os_str()).then_some((pipe, process))
    }
}

fn message(number: u32, amounts: &HashMap<u32, Amount>, missed: u32) -> Vec<u8> {
    wire::write(number, amounts, missed)
}

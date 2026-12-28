//! Has Windows ask the person about something that was proposed, for the window and the tray icon.

use std::{
    os::windows::{
        io::{AsRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::Path,
    process::Command,
};

use alefwall_counter::window;
use alefwall_rules::File;
use alefwall_service::who::Team;
use windows::{
    Win32::{
        Foundation::{ERROR_CANCELLED, HANDLE, WAIT_OBJECT_0},
        System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize},
        System::Threading::{GetExitCodeProcess, WaitForSingleObject},
        UI::{
            Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
            WindowsAndMessaging::SW_HIDE,
        },
    },
    core::{HSTRING, PCWSTR, w},
};

use crate::GUARD_FILE;

/// How the guard's program ends when the person said no to its own question.
pub const DECLINED: u8 = 10;
/// And when another window lay over the question, so that nobody knows what the person read.
pub const COVERED: u8 = 11;
/// How long a proposal waits for Windows, and then for the person, in seconds.
pub const PATIENCE: u64 = 180;
const NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    Done,
    /// The person said no.
    Refused,
    /// Another window covered the question.
    Covered,
    Failed,
}

pub fn let_windows_ask(team: &Team, number: u32) -> Asked {
    // The very file on our list. Nobody else could have changed it, but asking for
    // administrator rights deserves a second look.
    if !team.is_whole(GUARD_FILE) {
        return Asked::Failed;
    }
    let file = team.folder.join(GUARD_FILE);
    // A test never makes Windows ask. The practice guard takes the word of an ordinary program.
    if cfg!(feature = "trial") {
        let pipe = team.pipe.rsplit('\\').next().unwrap_or_default();
        let answer = Command::new(file).args(["--approve", &number.to_string()]).arg(&team.folder).arg(pipe).creation_flags(NO_WINDOW).status();
        return answer.map_or(Asked::Failed, |answer| ended(answer.code().map(|code| code as u32)));
    }
    match run_as_administrator(&file, &format!("--approve {number}")) {
        Ok(process) => {
            let (process, mut code) = (HANDLE(process.as_raw_handle()), 1);
            // SAFETY: our own handle, which stays open until the end of this block.
            let done = unsafe { WaitForSingleObject(process, (PATIENCE as u32 + 30) * 1000) == WAIT_OBJECT_0 && GetExitCodeProcess(process, &mut code).is_ok() };
            ended(done.then_some(code))
        }
        Err(asked) => asked,
    }
}

/// "Stop other devices connecting" or "Allow again" for one app, or allow all of them. Windows
/// asks each time. The number is how the guard's program ended, if it ran.
pub fn about_devices(team: &Team, what: &str, file: Option<&File>) -> Result<u8, Asked> {
    if !team.is_whole(GUARD_FILE) {
        return Err(Asked::Failed);
    }
    let program = team.folder.join(GUARD_FILE);
    if cfg!(feature = "trial") {
        let answer = Command::new(program).arg(what).args(file.map(File::path)).arg(&team.folder).creation_flags(NO_WINDOW).status();
        return answer.ok().and_then(|answer| u8::try_from(answer.code()?).ok()).ok_or(Asked::Failed);
    }
    // Such a path has no quotes in it and doesn't end with a backslash.
    let process = run_as_administrator(&program, &file.map_or_else(|| what.into(), |file| format!("{what} \"{}\"", file.path())))?;
    let (process, mut code) = (HANDLE(process.as_raw_handle()), 1);
    // SAFETY: our own handle, which stays open until the end of this block.
    let done = unsafe { WaitForSingleObject(process, (PATIENCE as u32 + 90) * 1000) == WAIT_OBJECT_0 && GetExitCodeProcess(process, &mut code).is_ok() };
    if done { u8::try_from(code).map_err(|_| Asked::Failed) } else { Err(Asked::Failed) }
}

fn ended(code: Option<u32>) -> Asked {
    match code {
        Some(0) => Asked::Done,
        Some(code) if code == u32::from(DECLINED) => Asked::Refused,
        Some(code) if code == u32::from(COVERED) => Asked::Covered,
        _ => Asked::Failed,
    }
}

/// Runs one of our own programs with administrator rights, if the person says yes to Windows.
pub fn run_as_administrator(file: &Path, arguments: &str) -> Result<OwnedHandle, Asked> {
    let (file, arguments) = (HSTRING::from(file), HSTRING::from(arguments));
    let mut how = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(arguments.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: everything pointed to lives until after the call, on a thread of its own.
    unsafe {
        let ready = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let started = ShellExecuteExW(&mut how);
        if ready {
            CoUninitialize();
        }
        started.map_err(|e| if e.code() == ERROR_CANCELLED.to_hresult() { Asked::Refused } else { Asked::Failed })?;
        window::process(how.hProcess.0).ok_or(Asked::Failed)
    }
}

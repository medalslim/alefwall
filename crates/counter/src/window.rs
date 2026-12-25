//! The window's side: makes the pipe, has the helper started, and reads its numbers. It
//! never waits on the thread that draws.

use std::{
    ffi::c_void,
    hash::{BuildHasher, Hasher, RandomState},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    time::{Duration, Instant},
};

use alefwall_core::counting::Amount;
use windows::{
    Win32::{
        Foundation::{ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL, LocalFree, WAIT_OBJECT_0},
        Security::{
            Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
            PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
        },
        Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_INBOUND, ReadFile},
        System::{
            IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
            Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_READMODE_MESSAGE,
                PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE, PeekNamedPipe,
            },
            Threading::{CreateEventW, GetExitCodeProcess, GetProcessId, WaitForMultipleObjects},
        },
    },
    core::{HSTRING, w},
};

use crate::{ended, pipe_name, wire};

/// For this person and for administrators, which the helper is. Nobody else, not even to
/// look, and never from another PC.
const WHO: windows::core::PCWSTR = w!("D:P(A;;GA;;;OW)(A;;GA;;;BA)");
/// From the person's yes until the helper has to be there.
const PATIENCE: Duration = Duration::from_secs(10);
/// It writes every second. After this long without a word, something is wrong.
const SILENCE: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The person said no to Windows' question.
    Refused,
    /// It did not start, or did not come.
    NotStarted,
    /// Windows did not let it count.
    NotAllowed,
    /// Another program took the pipe.
    Stranger,
    /// What came was not from our helper as we know it.
    Nonsense,
    /// It has ended or gone quiet.
    Gone,
}

/// A running helper. Dropping this ends it.
pub struct Helper {
    pipe: OwnedHandle,
    ready: OwnedHandle,
    process: OwnedHandle,
    next: u32,
    heard: Instant,
}

fn handle(of: &OwnedHandle) -> HANDLE {
    HANDLE(of.as_raw_handle())
}

fn owned(handle: HANDLE) -> Option<OwnedHandle> {
    // SAFETY: a handle that was just made for us, and that nobody else closes.
    (!handle.is_invalid() && !handle.0.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(handle.0) })
}

/// Makes the pipe, calls `launch` with the helper's two arguments, and waits for that very
/// process to come. Takes as long as the person thinks about Windows' question, so it
/// belongs on a thread of its own.
pub fn start(launch: impl FnOnce(&str) -> Result<OwnedHandle, Trouble>) -> Result<Helper, Trouble> {
    let half = || RandomState::new().build_hasher().finish();
    let (me, once) = (std::process::id(), format!("{:016x}{:016x}", half(), half()));
    let (pipe, ready) = make(&pipe_name(me, &once)).ok_or(Trouble::NotStarted)?;
    let process = launch(&format!("{me} {once}"))?;
    connect(&pipe, &ready, &process)?;
    let mut client = 0;
    // SAFETY: plain questions about our own handles.
    let expected = unsafe {
        let known = GetNamedPipeClientProcessId(handle(&pipe), &mut client).is_ok();
        known && client != 0 && client == GetProcessId(handle(&process))
    };
    if !expected {
        return Err(Trouble::Stranger);
    }
    Ok(Helper { pipe, ready, process, next: 0, heard: Instant::now() })
}

fn make(name: &str) -> Option<(OwnedHandle, OwnedHandle)> {
    let mut who = PSECURITY_DESCRIPTOR::default();
    // SAFETY: Windows makes the description; it is given back below.
    unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(WHO, SDDL_REVISION_1, &mut who, None) }.ok()?;
    let rights = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: who.0,
        bInheritHandle: false.into(),
    };
    // One way only, one of it only, and nobody may have made it before.
    let open = PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED;
    let mode = PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_REJECT_REMOTE_CLIENTS;
    // SAFETY: everything pointed to lives until after the calls.
    unsafe {
        let pipe = owned(CreateNamedPipeW(&HSTRING::from(name), open, mode, 1, 0, 8 * wire::LONGEST as u32, 0, Some(&rights)));
        LocalFree(Some(HLOCAL(who.0)));
        Some((pipe?, owned(CreateEventW(None, true, false, None).ok()?)?))
    }
}

fn connect(pipe: &OwnedHandle, ready: &OwnedHandle, process: &OwnedHandle) -> Result<(), Trouble> {
    let mut work = OVERLAPPED { hEvent: handle(ready), ..Default::default() };
    // SAFETY: `work` stays here until the call has ended or been called off, below.
    unsafe {
        match ConnectNamedPipe(handle(pipe), Some(&mut work)) {
            Ok(()) => return Ok(()),
            Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => return Ok(()),
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {}
            Err(_) => return Err(Trouble::NotStarted),
        }
        let first = WaitForMultipleObjects(&[handle(ready), handle(process)], false, PATIENCE.as_millis() as u32);
        if first == WAIT_OBJECT_0 {
            return Ok(());
        }
        let _ = CancelIoEx(handle(pipe), Some(&work));
        let _ = GetOverlappedResult(handle(pipe), &work, &mut 0, true);
    }
    Err(why(process))
}

/// What the helper's exit code says.
fn why(process: &OwnedHandle) -> Trouble {
    let mut code = 0;
    // SAFETY: a question about our own handle.
    let _ = unsafe { GetExitCodeProcess(handle(process), &mut code) };
    if code as i32 == ended::NOT_ALLOWED { Trouble::NotAllowed } else { Trouble::NotStarted }
}

impl Helper {
    /// All messages that have come since the last time. Never waits for one.
    pub fn news(&mut self) -> Result<Vec<Vec<(u32, Amount)>>, Trouble> {
        let mut news = Vec::new();
        loop {
            let (mut all, mut this) = (0, 0);
            // SAFETY: Windows writes the two numbers.
            let asked = unsafe { PeekNamedPipe(handle(&self.pipe), None, 0, None, Some(&mut all), Some(&mut this)) };
            if asked.is_err() {
                return Err(if self.next == 0 && why(&self.process) == Trouble::NotAllowed { Trouble::NotAllowed } else { Trouble::Gone });
            }
            if all == 0 {
                break;
            }
            let message = self.read(this as usize).ok_or(Trouble::Nonsense)?;
            news.push(wire::read(&message, self.next).ok_or(Trouble::Nonsense)?);
            (self.next, self.heard) = (self.next.wrapping_add(1), Instant::now());
        }
        if self.heard.elapsed() > SILENCE { Err(Trouble::Gone) } else { Ok(news) }
    }

    /// One message that is already there.
    fn read(&self, length: usize) -> Option<Vec<u8>> {
        if length == 0 || length > wire::LONGEST {
            return None;
        }
        let mut message = vec![0; length];
        let mut work = OVERLAPPED { hEvent: handle(&self.ready), ..Default::default() };
        let mut got = 0;
        // SAFETY: the buffer and `work` stay until the call has ended, which is at once.
        unsafe {
            if let Err(e) = ReadFile(handle(&self.pipe), Some(&mut message), None, Some(&mut work))
                && e.code() != ERROR_IO_PENDING.to_hresult()
            {
                return None;
            }
            GetOverlappedResult(handle(&self.pipe), &work, &mut got, true).ok()?;
        }
        (got as usize == length).then_some(message)
    }

    /// For tests: whether the helper has ended within this time.
    pub fn ends_within(self, time: Duration) -> bool {
        let Self { pipe, process, .. } = self;
        drop(pipe);
        // SAFETY: waits for our own handle.
        unsafe { WaitForMultipleObjects(&[handle(&process)], false, time.as_millis() as u32) == WAIT_OBJECT_0 }
    }
}

/// Used by the launchers to hand over a process.
///
/// # Safety
/// The handle must be open, and nobody else may close it.
pub unsafe fn process(raw: *mut c_void) -> Option<OwnedHandle> {
    owned(HANDLE(raw))
}

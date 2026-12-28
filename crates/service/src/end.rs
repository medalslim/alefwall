//! One end of the pipe. Sending and receiving never wait longer than they are told.

use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    time::Duration,
};

use windows::core::HSTRING;
use windows::Win32::{
    Foundation::{ERROR_IO_PENDING, ERROR_MORE_DATA, ERROR_PIPE_CONNECTED, HANDLE, WAIT_OBJECT_0},
    Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile},
    System::{
        IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
        Pipes::{ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE, PeekNamedPipe},
        Threading::{CreateEventW, WaitForSingleObject},
    },
};

use crate::fence::Described;

pub fn handle(of: &OwnedHandle) -> HANDLE {
    HANDLE(of.as_raw_handle())
}

pub fn owned(handle: HANDLE) -> Option<OwnedHandle> {
    // SAFETY: a handle that was just made for us, and that nobody else closes.
    (!handle.is_invalid() && !handle.0.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(handle.0) })
}

/// Bytes that are read at first.
const USUAL: usize = 16 * 1024;

pub struct End {
    pipe: OwnedHandle,
    ready: OwnedHandle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Nothing came in time.
    Late,
    /// The other end is gone, or sent more than it may.
    Broken,
}

/// People who are signed in at this PC may ask, but not make a pipe with this name. Nobody
/// from another PC may do anything.
pub fn rules(owner: &str) -> String {
    format!("D:P(D;;GA;;;NU)(A;;GA;;;{owner})(A;;GA;;;SY)(A;;0x12018b;;;IU)")
}

impl End {
    /// A service's end of a new pipe. `room` is for what it sends and what it gets.
    pub fn make(name: &str, rules: &str, first: bool, most: u32, room: (u32, u32)) -> Option<Self> {
        let described = Described::new(rules).ok()?;
        let mut open = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
        if first {
            // Nobody may have made one with this name before.
            open |= FILE_FLAG_FIRST_PIPE_INSTANCE;
        }
        let mode = PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_REJECT_REMOTE_CLIENTS;
        // SAFETY: the name and the description stay until after the call.
        Self::new(owned(unsafe { CreateNamedPipeW(&HSTRING::from(name), open, mode, most, room.0, room.1, 0, Some(&described.attributes())) })?)
    }

    pub fn new(pipe: OwnedHandle) -> Option<Self> {
        // SAFETY: plain call.
        let ready = owned(unsafe { CreateEventW(None, true, false, None) }.ok()?)?;
        Some(Self { pipe, ready })
    }

    pub fn pipe(&self) -> HANDLE {
        handle(&self.pipe)
    }

    /// All of it, or a fault.
    fn finish(&self, patience: Duration, start: impl FnOnce(&mut OVERLAPPED) -> windows::core::Result<()>) -> Result<usize, Fault> {
        match self.begin(patience, start)? {
            (count, false) => Ok(count),
            (_, true) => Err(Fault::Broken),
        }
    }

    /// Starts something, and waits for its end or calls it off. Gives back how many bytes, and
    /// whether there is more of the message.
    fn begin(&self, patience: Duration, start: impl FnOnce(&mut OVERLAPPED) -> windows::core::Result<()>) -> Result<(usize, bool), Fault> {
        let mut work = OVERLAPPED { hEvent: handle(&self.ready), ..Default::default() };
        let mut late = false;
        let mut count = 0;
        match start(&mut work) {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_MORE_DATA.to_hresult() => {}
            Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => return Ok((0, false)),
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                // SAFETY: our own handles, and `work` stays here until all of it has ended.
                unsafe {
                    if WaitForSingleObject(handle(&self.ready), patience.as_millis() as u32) != WAIT_OBJECT_0 {
                        late = true;
                        let _ = CancelIoEx(self.pipe(), Some(&work));
                    }
                }
            }
            Err(_) => return Err(Fault::Broken),
        }
        // SAFETY: as above. This waits only for what has ended or was called off.
        let ended = unsafe { GetOverlappedResult(self.pipe(), &work, &mut count, true) };
        match ended {
            Ok(()) => Ok((count as usize, false)),
            Err(e) if e.code() == ERROR_MORE_DATA.to_hresult() => Ok((count as usize, true)),
            Err(_) if late => Err(Fault::Late),
            Err(_) => Err(Fault::Broken),
        }
    }

    /// For the service: waits for somebody to come.
    pub fn connect(&self, patience: Duration) -> Result<(), Fault> {
        // SAFETY: `finish` keeps what is pointed to.
        self.finish(patience, |work| unsafe { ConnectNamedPipe(self.pipe(), Some(work)) }).map(|_| ())
    }

    pub fn send(&self, message: &[u8], patience: Duration) -> Result<(), Fault> {
        // SAFETY: the message stays until `finish` is done.
        let sent = self.finish(patience, |work| unsafe { WriteFile(self.pipe(), Some(message), None, Some(work)) })?;
        if sent == message.len() { Ok(()) } else { Err(Fault::Broken) }
    }

    /// One message. A longer one than `longest` counts as broken.
    pub fn receive(&self, longest: usize, patience: Duration) -> Result<Vec<u8>, Fault> {
        // Room for nearly all of them. Memory for the longest is taken only once one is there.
        let mut message = vec![0; longest.min(USUAL)];
        // SAFETY: the buffer stays until `begin` is done.
        let (got, more) = self.begin(patience, |work| unsafe { ReadFile(self.pipe(), Some(&mut message), None, Some(work)) })?;
        message.truncate(got);
        if !more {
            return Ok(message);
        }
        let mut left = 0;
        // SAFETY: only asks how much of this message is left.
        unsafe { PeekNamedPipe(self.pipe(), None, 0, None, None, Some(&mut left)) }.map_err(|_| Fault::Broken)?;
        if left == 0 || got + left as usize > longest {
            return Err(Fault::Broken);
        }
        message.resize(got + left as usize, 0);
        // SAFETY: as above.
        self.finish(patience, |work| unsafe { ReadFile(self.pipe(), Some(&mut message[got..]), None, Some(work)) })?;
        Ok(message)
    }
}

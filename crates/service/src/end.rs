//! One end of the pipe. Sending and receiving never wait longer than they are told.

use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    time::Duration,
};

use windows::Win32::{
    Foundation::{ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE, WAIT_OBJECT_0},
    Storage::FileSystem::{ReadFile, WriteFile},
    System::{
        IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
        Pipes::ConnectNamedPipe,
        Threading::{CreateEventW, WaitForSingleObject},
    },
};

pub fn handle(of: &OwnedHandle) -> HANDLE {
    HANDLE(of.as_raw_handle())
}

pub fn owned(handle: HANDLE) -> Option<OwnedHandle> {
    // SAFETY: a handle that was just made for us, and that nobody else closes.
    (!handle.is_invalid() && !handle.0.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(handle.0) })
}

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

impl End {
    pub fn new(pipe: OwnedHandle) -> Option<Self> {
        // SAFETY: plain call.
        let ready = owned(unsafe { CreateEventW(None, true, false, None) }.ok()?)?;
        Some(Self { pipe, ready })
    }

    pub fn pipe(&self) -> HANDLE {
        handle(&self.pipe)
    }

    /// Starts something, and waits for its end or calls it off. Gives back how many bytes.
    fn finish(&self, patience: Duration, start: impl FnOnce(&mut OVERLAPPED) -> windows::core::Result<()>) -> Result<usize, Fault> {
        let mut work = OVERLAPPED { hEvent: handle(&self.ready), ..Default::default() };
        let mut late = false;
        let mut count = 0;
        match start(&mut work) {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => return Ok(0),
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
            Ok(()) => Ok(count as usize),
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
        let mut message = vec![0; longest];
        // SAFETY: the buffer stays until `finish` is done.
        let got = self.finish(patience, |work| unsafe { ReadFile(self.pipe(), Some(&mut message), None, Some(work)) })?;
        message.truncate(got);
        Ok(message)
    }
}

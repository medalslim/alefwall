//! The side of the window and of the tray icon. It talks to nobody but our own service.

use std::{os::windows::io::OwnedHandle, time::Duration};

use alefwall_core::SERVICE_NAME;
use windows::{
    Win32::{
        Foundation::{ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY},
        Storage::FileSystem::{
            CreateFileW, FILE_FLAG_OVERLAPPED, FILE_GENERIC_READ, FILE_SHARE_NONE, FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA, OPEN_EXISTING,
            SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
        },
        System::{
            Pipes::{GetNamedPipeServerProcessId, PIPE_READMODE_MESSAGE, SetNamedPipeHandleState},
            Services::{
                CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx, SC_HANDLE, SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO,
                SERVICE_QUERY_STATUS, SERVICE_STATUS_PROCESS,
            },
        },
    },
    core::{HSTRING, PCWSTR},
};

use crate::{
    SERVICE_FILE,
    end::{End, owned},
    who::Team,
    wire::{Answer, LONGEST_ANSWER, Links, MOST_BROUGHT, News, PIECE, Question, Status},
};

const PATIENCE: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// It is not there, or not answering.
    Away,
    /// Something else answers in its place.
    Stranger,
    /// What came was not from our service as we know it.
    Nonsense,
}

pub struct Link(End);

/// Whether Windows knows a service with our name.
pub fn installed(name: &str) -> bool {
    service(name).is_some()
}

struct Service(SC_HANDLE);

impl Drop for Service {
    fn drop(&mut self) {
        // SAFETY: opened by us, and closed only here.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

fn service(name: &str) -> Option<Service> {
    // SAFETY: plain questions; both handles are closed when dropped.
    unsafe {
        let all = Service(OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT).ok()?);
        OpenServiceW(all.0, &HSTRING::from(name), SERVICE_QUERY_STATUS).ok().map(Service)
    }
}

/// Whether Windows runs it now.
pub fn runs(name: &str) -> bool {
    service_process(name).is_some()
}

/// The process that Windows runs our service in.
fn service_process(name: &str) -> Option<u32> {
    let service = service(name)?;
    let mut status = SERVICE_STATUS_PROCESS::default();
    // SAFETY: the bytes of a plain structure of numbers.
    let bytes = unsafe { std::slice::from_raw_parts_mut((&raw mut status).cast::<u8>(), size_of::<SERVICE_STATUS_PROCESS>()) };
    // SAFETY: Windows writes at most as many bytes as there are.
    unsafe { QueryServiceStatusEx(service.0, SC_STATUS_PROCESS_INFO, Some(bytes), &mut 0) }.ok()?;
    Some(status.dwProcessId).filter(|&pid| pid != 0)
}

/// Reaches one of our services, and makes sure that it is the one that answers.
pub fn connect(team: &Team, file: &str, service: &str) -> Result<End, Trouble> {
    let pipe = reach(&team.pipe)?;
    let mut server = 0;
    // SAFETY: a question about our own handle.
    unsafe { GetNamedPipeServerProcessId(pipe.pipe(), &mut server) }.map_err(|_| Trouble::Away)?;
    let right = team.knows(server, &[file]) && (!team.guarded || service_process(service) == Some(server));
    if right { Ok(pipe) } else { Err(Trouble::Stranger) }
}

impl Link {
    pub fn open(team: &Team) -> Result<Self, Trouble> {
        connect(team, SERVICE_FILE, SERVICE_NAME).map(Self)
    }

    pub fn ask(&mut self, question: &Question) -> Result<Answer, Trouble> {
        self.0.send(&question.write(), PATIENCE).map_err(|_| Trouble::Away)?;
        let answer = self.0.receive(LONGEST_ANSWER, PATIENCE).map_err(|_| Trouble::Away)?;
        Answer::read(&answer).ok_or(Trouble::Nonsense)
    }

    pub fn status(&mut self) -> Result<Status, Trouble> {
        match self.ask(&Question::Status)? {
            Answer::Status(status) => Ok(status),
            _ => Err(Trouble::Nonsense),
        }
    }

    pub fn news(&mut self) -> Result<News, Trouble> {
        match self.ask(&Question::News)? {
            Answer::News(news) => Ok(news),
            _ => Err(Trouble::Nonsense),
        }
    }

    pub fn links(&mut self, since: (u64, u32)) -> Result<Links, Trouble> {
        match self.ask(&Question::Links(since))? {
            Answer::Links(links) => Ok(links),
            _ => Err(Trouble::Nonsense),
        }
    }

    /// Whether the service did what was asked.
    pub fn done(&mut self, question: &Question) -> Result<bool, Trouble> {
        match self.ask(question)? {
            Answer::Done(well) => Ok(well),
            _ => Err(Trouble::Nonsense),
        }
    }

    /// Hands over the history from before the service: its text and its packed days.
    pub fn bring(&mut self, text: &[u8], days: &[u8]) -> Result<bool, Trouble> {
        for (packed, whole) in [(false, text), (true, days)] {
            if whole.len() > MOST_BROUGHT {
                return Ok(false);
            }
            for (n, piece) in whole.chunks(PIECE).enumerate() {
                let piece = Question::Bring { packed, from: (n * PIECE) as u32, all: whole.len() as u32, bytes: piece.to_vec() };
                if !self.done(&piece)? {
                    return Ok(false);
                }
            }
        }
        self.done(&Question::Brought)
    }
}

fn reach(name: &str) -> Result<End, Trouble> {
    let access = FILE_GENERIC_READ.0 | FILE_WRITE_DATA.0 | FILE_WRITE_ATTRIBUTES.0;
    // The other end may learn who we are, and never act with our rights.
    let how = FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION;
    for _ in 0..10 {
        // SAFETY: plain call.
        match unsafe { CreateFileW(&HSTRING::from(name), access, FILE_SHARE_NONE, None, OPEN_EXISTING, how, None) } {
            Ok(pipe) => {
                let pipe: OwnedHandle = owned(pipe).ok_or(Trouble::Away)?;
                let end = End::new(pipe).ok_or(Trouble::Away)?;
                let mode = PIPE_READMODE_MESSAGE;
                // SAFETY: the number stays until the call has ended.
                unsafe { SetNamedPipeHandleState(end.pipe(), Some(&mode), None, None) }.map_err(|_| Trouble::Away)?;
                return Ok(end);
            }
            // Everybody else's turn. A place is free again soon.
            Err(e) if e.code() == ERROR_PIPE_BUSY.to_hresult() => std::thread::sleep(Duration::from_millis(50)),

            // Ours is open to everybody who is signed in, so this one is somebody else's.
            Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => return Err(Trouble::Stranger),
            Err(_) => return Err(Trouble::Away),
        }
    }
    Err(Trouble::Away)
}

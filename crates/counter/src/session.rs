//! Windows' own network events, as a session that ends with this program. The helper and the
//! service each have one under a name of their own, so neither ends the other's.

use std::{thread::JoinHandle, time::Duration};

use crate::{Dropped, ended, leftover::begin_anew};
use alefwall_core::counting::{PROVIDER, WANTED};
use windows::{
    Win32::{
        Foundation::{ERROR_ACCESS_DENIED, ERROR_SUCCESS, WIN32_ERROR},
        System::Diagnostics::Etw::{
            CONTROLTRACE_HANDLE, CloseTrace, ENABLE_TRACE_PARAMETERS, ENABLE_TRACE_PARAMETERS_VERSION_2, EVENT_FILTER_DESCRIPTOR, EVENT_FILTER_TYPE_EVENT_ID, ControlTraceW, EVENT_CONTROL_CODE_ENABLE_PROVIDER, EVENT_RECORD,
            EVENT_TRACE_CONTROL_QUERY, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE, EnableTraceEx2,
            OpenTraceW, PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_REAL_TIME, PROCESSTRACE_HANDLE, ProcessTrace,
            StartTraceW, TRACE_LEVEL_INFORMATION, WNODE_FLAG_TRACED_GUID,
        },
    },
    core::{HSTRING, PCWSTR, PWSTR},
};

/// Events about IPv4 and IPv6.
const BOTH: u64 = 0x10 | 0x20;

/// What Windows calls for each event. It must be quick.
pub type Take = unsafe extern "system" fn(*mut EVENT_RECORD);

/// How Windows hands the events over. It keeps them until each processor's buffer has come,
/// so the memory that this takes grows with the wait and with the size of the buffers.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// Kilobytes for each buffer, and how many of them there may be.
    pub buffer: u32,
    pub most: u32,
    /// Milliseconds until a buffer is handed over that isn't full.
    pub wait: u32,
    /// Windows leaves out what is not read here.
    pub only_wanted: bool,
}

impl Default for Settings {
    fn default() -> Self {
        // Together 2 MB at most, as with fewer and larger ones, and only few are in use at rest.
        Self { buffer: 16, most: 128, wait: 250, only_wanted: true }
    }
}

/// `FlushTimer` is in milliseconds. From Windows' own header, but not in the crate.
const WAIT_IN_MILLISECONDS: u32 = 0x10;

/// The numbers of the events that are wanted, as Windows takes them.
#[repr(C)]
struct Only {
    filter_in: u8,
    reserved: u8,
    count: u16,
    events: [u16; WANTED.len()],
}

#[repr(C)]
struct Properties {
    of: EVENT_TRACE_PROPERTIES,
    name: [u16; 64],
}

fn properties() -> Properties {
    let mut all = Properties { of: EVENT_TRACE_PROPERTIES::default(), name: [0; 64] };
    all.of.Wnode.BufferSize = size_of::<Properties>() as u32;
    all.of.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    all.of.Wnode.ClientContext = 1;
    all.of.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
    all.of.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
    all
}

fn with(settings: Settings) -> Properties {
    let mut all = properties();
    (all.of.BufferSize, all.of.MinimumBuffers, all.of.MaximumBuffers) = (settings.buffer, 4, settings.most);
    // Whole seconds go the usual way.
    match settings.wait {
        whole if whole % 1_000 == 0 => all.of.FlushTimer = whole / 1_000,
        wait => {
            all.of.LogFileMode |= WAIT_IN_MILLISECONDS;
            all.of.FlushTimer = wait;
        }
    }
    all
}

/// Asks for the events. Without the filter more of them come, and the others are passed over.
fn enable(session: CONTROLTRACE_HANDLE, only_wanted: bool) -> WIN32_ERROR {
    let only = Only { filter_in: 1, reserved: 0, count: WANTED.len() as u16, events: WANTED };
    let mut filter = EVENT_FILTER_DESCRIPTOR { Ptr: (&raw const only) as u64, Size: size_of::<Only>() as u32, Type: EVENT_FILTER_TYPE_EVENT_ID };
    let how = ENABLE_TRACE_PARAMETERS { Version: ENABLE_TRACE_PARAMETERS_VERSION_2, EnableFilterDesc: &mut filter, FilterDescCount: 1, ..Default::default() };
    // SAFETY: everything that is pointed to lives until the end of the call.
    unsafe { EnableTraceEx2(session, &PROVIDER, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, TRACE_LEVEL_INFORMATION as u8, BOTH, 0, 0, only_wanted.then_some(&raw const how)) }
}

/// Ends a session that was left behind, by its exact name.
pub fn end_leftover(name: &str) {
    stop(&HSTRING::from(name));
}

/// Returns how many events were dropped in all, if Windows says.
fn stop(name: &HSTRING) -> Option<u32> {
    let mut properties = properties();
    // SAFETY: the properties are as long as they say.
    let answer = unsafe { ControlTraceW(CONTROLTRACE_HANDLE::default(), name, &raw mut properties.of, EVENT_TRACE_CONTROL_STOP) };
    (answer == ERROR_SUCCESS).then(|| properties.of.EventsLost.saturating_add(properties.of.RealTimeBuffersLost))
}

pub struct Events {
    name: HSTRING,
    session: CONTROLTRACE_HANDLE,
    dropped: Dropped,
    /// All that were dropped, once it has ended.
    at_the_end: Option<u32>,
    reading: Option<(PROCESSTRACE_HANDLE, JoinHandle<()>)>,
}

impl Events {
    pub fn start(name: &str, take: Take) -> Result<Self, i32> {
        Self::start_with(name, take, Settings::default())
    }

    pub fn start_with(name: &str, take: Take, settings: Settings) -> Result<Self, i32> {
        let mut session = CONTROLTRACE_HANDLE::default();
        let name = HSTRING::from(name);
        let begin = || {
            let mut properties = with(settings);
            // SAFETY: the properties are as long as they say.
            unsafe { StartTraceW(&mut session, &name, &raw mut properties.of) }.0
        };
        let answer = begin_anew(begin, || _ = stop(&name), || std::thread::sleep(Duration::from_millis(200)));
        worked(WIN32_ERROR(answer))?;
        // From here on, dropping this ends the session.
        let mut events = Self { name: name.clone(), session, dropped: Dropped::default(), at_the_end: None, reading: None };
        if !settings.only_wanted || enable(session, true) != ERROR_SUCCESS {
            worked(enable(session, false))?;
        }
        let mut from = EVENT_TRACE_LOGFILEW { LoggerName: PWSTR(name.as_ptr().cast_mut()), ..Default::default() };
        from.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        from.Anonymous2.EventRecordCallback = Some(take);
        // SAFETY: Windows only reads the name.
        let reader = unsafe { OpenTraceW(&mut from) };
        if reader.Value == u64::MAX {
            return Err(ended::NO_EVENTS);
        }
        let thread = std::thread::spawn(move || {
            // SAFETY: gives events to `take` until the session ends.
            _ = unsafe { ProcessTrace(&[reader], None, None) };
        });
        events.reading = Some((reader, thread));
        Ok(events)
    }

    /// Whether the session still runs. If somebody else has ended it, zeros must not pass
    /// for "nothing was sent".
    pub fn running(&self) -> bool {
        self.reading.as_ref().is_some_and(|(_, thread)| !thread.is_finished())
    }

    /// Ends the session and waits a moment for what Windows still had.
    pub fn end(&mut self) {
        if self.running() {
            self.at_the_end = stop(&self.name);
        }
        for _ in 0..40 {
            if !self.running() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Windows drops events when they come faster than they are read.
    fn dropped_so_far(&self) -> Option<u32> {
        if self.at_the_end.is_some() {
            return self.at_the_end;
        }
        let mut now = properties();
        // SAFETY: the properties are as long as they say.
        let answer = unsafe { ControlTraceW(self.session, PCWSTR::null(), &raw mut now.of, EVENT_TRACE_CONTROL_QUERY) };
        (answer == ERROR_SUCCESS).then(|| now.of.EventsLost.saturating_add(now.of.RealTimeBuffersLost))
    }

    /// Events dropped since the last time this was asked.
    pub fn missed(&mut self) -> u32 {
        let total = self.dropped_so_far();
        self.dropped.since_last(total)
    }
}

fn worked(answer: WIN32_ERROR) -> Result<(), i32> {
    match answer {
        ERROR_SUCCESS => Ok(()),
        ERROR_ACCESS_DENIED => Err(ended::NOT_ALLOWED),
        _ => Err(ended::NO_EVENTS),
    }
}

impl Drop for Events {
    fn drop(&mut self) {
        // If it was ended from outside, one with our name now belongs to another helper.
        if self.reading.is_none() || self.running() {
            stop(&self.name);
        }
        if let Some((reader, thread)) = self.reading.take() {
            // SAFETY: opened by us, and closed only here.
            _ = unsafe { CloseTrace(reader) };
            let _ = thread.join();
        }
    }
}

//! Windows' own network events, as a session that ends with this program.

use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex, PoisonError},
    thread::JoinHandle,
    time::Duration,
};

use alefwall_core::counting::{Counter, PROVIDER, read_record};
use alefwall_counter::{
    Dropped, ended,
    leftover::{NAME, begin_anew},
};
use windows::{
    Win32::{
        Foundation::{ERROR_ACCESS_DENIED, ERROR_SUCCESS, WIN32_ERROR},
        System::Diagnostics::Etw::{
            CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, EVENT_CONTROL_CODE_ENABLE_PROVIDER, EVENT_RECORD,
            EVENT_TRACE_CONTROL_QUERY, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE, EnableTraceEx2,
            OpenTraceW, PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_REAL_TIME, PROCESSTRACE_HANDLE, ProcessTrace,
            StartTraceW, TRACE_LEVEL_INFORMATION, WNODE_FLAG_TRACED_GUID,
        },
    },
    core::{HSTRING, PCWSTR, PWSTR},
};

/// Events about IPv4 and IPv6.
const BOTH: u64 = 0x10 | 0x20;

static COUNTER: LazyLock<Mutex<Counter>> = LazyLock::new(Mutex::default);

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
    // Kilobytes for each buffer, and a new look each second.
    (all.of.BufferSize, all.of.MinimumBuffers, all.of.MaximumBuffers, all.of.FlushTimer) = (64, 4, 32, 1);
    all.of.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
    all
}

fn stop() {
    let mut properties = properties();
    // SAFETY: the properties are as long as they say.
    let _ = unsafe { ControlTraceW(CONTROLTRACE_HANDLE::default(), &HSTRING::from(NAME), &raw mut properties.of, EVENT_TRACE_CONTROL_STOP) };
}

unsafe extern "system" fn event(record: *mut EVENT_RECORD) {
    // SAFETY: Windows hands over a valid event for as long as this runs.
    if let Some(piece) = unsafe { record.as_ref().and_then(|record| read_record(record)) } {
        COUNTER.lock().unwrap_or_else(PoisonError::into_inner).add(&piece);
    }
}

pub struct Events {
    session: CONTROLTRACE_HANDLE,
    dropped: Dropped,
    reading: Option<(PROCESSTRACE_HANDLE, JoinHandle<()>)>,
}

impl Events {
    pub fn start() -> Result<Self, i32> {
        let mut session = CONTROLTRACE_HANDLE::default();
        let name = HSTRING::from(NAME);
        let begin = || {
            let mut properties = properties();
            // SAFETY: the properties are as long as they say.
            unsafe { StartTraceW(&mut session, &name, &raw mut properties.of) }.0
        };
        let answer = begin_anew(begin, stop, || std::thread::sleep(Duration::from_millis(200)));
        worked(WIN32_ERROR(answer))?;
        // From here on, dropping this ends the session.
        let mut events = Self { session, dropped: Dropped::default(), reading: None };
        // SAFETY: plain call.
        worked(unsafe { EnableTraceEx2(session, &PROVIDER, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, TRACE_LEVEL_INFORMATION as u8, BOTH, 0, 0, None) })?;
        let mut from = EVENT_TRACE_LOGFILEW { LoggerName: PWSTR(name.as_ptr().cast_mut()), ..Default::default() };
        from.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        from.Anonymous2.EventRecordCallback = Some(event);
        // SAFETY: Windows only reads the name.
        let reader = unsafe { OpenTraceW(&mut from) };
        if reader.Value == u64::MAX {
            return Err(ended::NO_EVENTS);
        }
        let thread = std::thread::spawn(move || {
            // SAFETY: gives events to `event` until the session ends.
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

    /// Windows drops events when they come faster than they are read.
    fn dropped_so_far(&self) -> Option<u32> {
        let mut now = properties();
        // SAFETY: the properties are as long as they say.
        let answer = unsafe { ControlTraceW(self.session, PCWSTR::null(), &raw mut now.of, EVENT_TRACE_CONTROL_QUERY) };
        (answer == ERROR_SUCCESS).then(|| now.of.EventsLost.saturating_add(now.of.RealTimeBuffersLost))
    }

    pub fn message(&mut self, number: u32) -> Vec<u8> {
        let amounts: HashMap<_, _> = COUNTER.lock().unwrap_or_else(PoisonError::into_inner).take();
        let missed = self.dropped.since_last(self.dropped_so_far());
        crate::message(number, &amounts, missed)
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
            stop();
        }
        if let Some((reader, thread)) = self.reading.take() {
            // SAFETY: opened by us, and closed only here.
            _ = unsafe { CloseTrace(reader) };
            let _ = thread.join();
        }
    }
}

/// The window's program file.
pub fn window_file() -> String {
    alefwall_core::PROGRAM_FILE.into()
}

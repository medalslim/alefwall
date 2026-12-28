//! Shows what the window's thread is doing during a test: looks a few hundred times a second
//! which functions it is in, and counts them. Only ever for this process itself.

use std::{
    collections::{HashMap, HashSet},
    ffi::CStr,
    fmt::Write,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use windows::Win32::Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE};
use windows::Win32::System::{
    Diagnostics::Debug::*,
    Threading::{GetCurrentProcess, GetCurrentThread, ResumeThread, SuspendThread},
};

#[repr(C, align(16))]
#[derive(Default)]
struct Aligned(CONTEXT);

pub struct Sampler {
    stop: Arc<AtomicBool>,
    work: JoinHandle<Vec<Vec<u64>>>,
}

/// The calling thread, for another one of this program to look at.
pub fn this_thread() -> isize {
    let mut thread = HANDLE::default();
    // SAFETY: a second handle to the calling thread itself.
    unsafe { DuplicateHandle(GetCurrentProcess(), GetCurrentThread(), GetCurrentProcess(), &mut thread, 0, false, DUPLICATE_SAME_ACCESS) }.expect("thread");
    thread.0 as isize
}

/// Looks at this thread until `end`.
pub fn begin(thread: isize) -> Sampler {
    let stop = Arc::new(AtomicBool::new(false));
    let done = stop.clone();
    let work = thread::spawn(move || {
        // Room first: nothing may be asked for while the other thread stands still.
        let mut stacks: Vec<[u64; 160]> = Vec::with_capacity(20_000);
        let mut random = 1u64;
        // SAFETY: a thread of this process, which goes on right after each look.
        unsafe {
            let thread = HANDLE(thread as *mut _);
            while !done.load(Ordering::Relaxed) && stacks.len() < stacks.capacity() {
                thread::sleep(Duration::from_millis(2));
                // The window often wakes at the same tick, so look at some moment after it.
                random = random.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                let wait = Instant::now() + Duration::from_micros(random >> 54);
                while Instant::now() < wait {}
                let mut context = Aligned::default();
                context.0.ContextFlags = CONTEXT_FLAGS(0x0010_000B);
                let mut stack = [0; 160];
                if SuspendThread(thread) == u32::MAX {
                    continue;
                }
                if GetThreadContext(thread, &mut context.0).is_ok() {
                    for (depth, place) in stack.iter_mut().enumerate() {
                        let at = context.0.Rip;
                        if at < 0x10000 {
                            break;
                        }
                        *place = at;
                        let (mut base, mut data, mut frame) = (0, std::ptr::null_mut(), 0);
                        let entry = RtlLookupFunctionEntry(at, &mut base, None);
                        if entry.is_null() && depth > 0 {
                            break;
                        } else if entry.is_null() {
                            // It called nobody, so the way back is right on the stack.
                            context.0.Rip = *(context.0.Rsp as *const u64);
                            context.0.Rsp += 8;
                        } else {
                            let _ = RtlVirtualUnwind(RTL_VIRTUAL_UNWIND_HANDLER_TYPE(0), base, at, entry, &mut context.0, &mut data, &mut frame, None);
                        }
                    }
                }
                ResumeThread(thread);
                stacks.push(stack);
            }
        }
        stacks.into_iter().map(|stack| stack.into_iter().take_while(|&at| at != 0).collect()).collect()
    });
    Sampler { stop, work }
}

impl Sampler {
    /// The functions it was in, and those that were at work themselves, the busiest first.
    pub fn end(self) -> String {
        self.stop.store(true, Ordering::Relaxed);
        let stacks = self.work.join().unwrap_or_default();
        let mut names: HashMap<u64, String> = HashMap::new();
        let mut name = |at: u64| names.entry(at).or_insert_with(|| name_of(at)).clone();
        let (mut within, mut own): (HashMap<String, u32>, HashMap<String, u32>) = Default::default();
        let mut idle = 0;
        for stack in &stacks {
            let all: Vec<_> = stack.iter().map(|&at| name(at)).collect();
            let waits = |name: &String| name.contains("UserGetMessage") || name.contains("UserMsgWaitFor") || name.contains("WaitForSingleObject") || name.contains("WaitForMultipleObjects");
            if all.iter().take(3).any(waits) {
                idle += 1;
                continue;
            }
            all.first().into_iter().for_each(|top| *own.entry(top.clone()).or_default() += 1);
            all.into_iter().collect::<HashSet<_>>().into_iter().for_each(|one| *within.entry(one).or_default() += 1);
        }
        let mut text = format!("{} looks, waiting in {idle}\n", stacks.len());
        // Whole stacks, for a closer look with a script.
        let mut all = String::new();
        for stack in &stacks {
            let line: Vec<_> = stack.iter().map(|&at| name(at)).collect();
            let _ = writeln!(all, "{}", line.join(";"));
        }
        let _ = std::fs::write(super::folder().join("stacks.txt"), all);
        for (title, counts) in [("AT WORK ITSELF", own), ("SOMEWHERE WITHIN", within)] {
            let _ = writeln!(text, "\n{title}");
            let mut counts: Vec<_> = counts.into_iter().collect();
            counts.sort_by_key(|one| std::cmp::Reverse(one.1));
            for (name, count) in counts.into_iter().take(90) {
                let _ = writeln!(text, "{:5.1} %  {name}", f64::from(count) * 100.0 / (stacks.len() - idle).max(1) as f64);
            }
        }
        text
    }
}

fn name_of(at: u64) -> String {
    static READY: std::sync::Once = std::sync::Once::new();
    #[repr(C)]
    struct Room(SYMBOL_INFO, [u8; 4096]);
    // SAFETY: the room is as large as it says, and only this thread asks.
    unsafe {
        READY.call_once(|| {
            // The names lie beside the program. Nothing is asked for elsewhere.
            let folder = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.to_str()?.to_owned())).unwrap_or_default();
            let folder = std::ffi::CString::new(folder).unwrap_or_default();
            SymSetOptions(SYMOPT_UNDNAME | SYMOPT_FAIL_CRITICAL_ERRORS);
            let _ = SymInitialize(GetCurrentProcess(), windows::core::PCSTR(folder.as_ptr().cast()), true);
        });
        let mut room: Room = std::mem::zeroed();
        room.0.SizeOfStruct = size_of::<SYMBOL_INFO>() as u32;
        room.0.MaxNameLen = 1000;
        match SymFromAddr(GetCurrentProcess(), at, None, &mut room.0) {
            Ok(()) => CStr::from_ptr(room.0.Name.as_ptr()).to_string_lossy().into_owned(),
            Err(_) => format!("{at:x}"),
        }
    }
}

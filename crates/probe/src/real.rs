//! For tools/real-check.ps1 only: a service that hands real filters to Windows without the
//! guard, so that an installed Alefwall is left alone. It blocks only the files that it is told.
//! Orders and answers are files in its own folder, where only administrators can write.

use std::{
    ffi::c_void,
    fs,
    path::PathBuf,
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};

use alefwall_engine::{FilterEngine, Plan, Problem};
use alefwall_rules::{Essential, File, Rules, Service};
use alefwall_wfp::Windows;
use windows::{
    Win32::System::Services::*,
    core::{PWSTR, w},
};

/// It ends by itself, and Windows takes its filters away with it.
const LONGEST: Duration = Duration::from_secs(180);
static WORDS: OnceLock<Vec<String>> = OnceLock::new();

unsafe extern "system" fn control(_what: u32, _kind: u32, _data: *mut c_void, _mine: *mut c_void) -> u32 {
    0
}

unsafe extern "system" fn main(_count: u32, _args: *mut PWSTR) {
    let state = |state| SERVICE_STATUS { dwServiceType: SERVICE_WIN32_OWN_PROCESS, dwCurrentState: state, ..Default::default() };
    // SAFETY: the function above stays for as long as the program runs. A service that has its
    // process to itself needs no name here.
    let Ok(status) = (unsafe { RegisterServiceCtrlHandlerExW(w!(""), Some(control), None) }) else { return };
    let _ = unsafe { SetServiceStatus(status, &state(SERVICE_RUNNING)) };
    match WORDS.get().map(|words| words.iter().map(String::as_str).collect::<Vec<_>>()).as_deref() {
        Some(["engine", sid]) => engine(sid),
        Some(["online", name]) => say(name, &format!("{:?}", super::all(super::OUTSIDE.map(super::connect)))),
        _ => {}
    }
    let _ = unsafe { SetServiceStatus(status, &state(SERVICE_STOPPED)) };
}

pub fn dispatch(words: &[&str]) -> bool {
    let _ = WORDS.set(words.iter().map(|word| word.to_string()).collect());
    let mut name = [0u16];
    let table = [SERVICE_TABLE_ENTRYW { lpServiceName: PWSTR(name.as_mut_ptr()), lpServiceProc: Some(main) }, SERVICE_TABLE_ENTRYW::default()];
    // SAFETY: the table and the name stay until the service has ended.
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) }.is_ok()
}

fn beside(name: &str) -> PathBuf {
    std::env::current_exe().expect("Windows knows it").with_file_name(name)
}

/// Whole or not at all, because the other side waits for it.
fn say(name: &str, words: &str) {
    let _ = fs::write(beside("new.txt"), words).and_then(|()| fs::rename(beside("new.txt"), beside(&format!("said-{name}.txt"))));
}

/// Every line of block.txt is a file to block. The program of the other two services is only
/// blocked for the one with this number.
fn plan(sid: &'static str) -> Option<Plan> {
    let mut plan = Plan::new(&Rules::default(), &[], &Essential::new(r"C:\Windows", r"C:\Program Files", r"C:\ProgramData"));
    fs::read_to_string(beside("block.txt")).ok()?.lines().filter_map(File::new).for_each(|file| plan.block_program(file));
    plan.block_service(File::new(beside("alefwall-probe-2.exe").to_str()?)?, Service { name: "AlefwallCheckOne", sid });
    Some(plan)
}

fn engine(sid: &str) {
    let (Some(plan), Ok(mut windows)) = (plan(String::from(sid).leak()), Windows::new()) else { return say("start", "could not start") };
    let since = Instant::now();
    say("start", "ready");
    while since.elapsed() < LONGEST {
        thread::sleep(Duration::from_millis(50));
        let Ok(order) = fs::read_to_string(beside("order.txt")) else { continue };
        let _ = fs::remove_file(beside("order.txt"));
        let words = match order.trim() {
            "block" => format!("{:?}", windows.apply(&plan).map(|failed| failed.len())),
            // The same filters again and again, each time in place of the ones before.
            "time" => {
                let times: Vec<_> = (0..20).map(|_| {
                    let begin = Instant::now();
                    let well = windows.apply(&plan).is_ok_and(|failed| failed.is_empty());
                    if well { begin.elapsed().as_millis() } else { 99_999 }
                }).collect();
                times.iter().max().copied().unwrap_or_default().to_string()
            }
            // Everything was handed over, and then something goes wrong before the end.
            "half" => {
                windows.midway = Some(|| Err(Problem::Windows(1)));
                let said = format!("{:?}", windows.apply(&plan).map(|failed| failed.len()));
                windows.midway = None;
                said
            }
            // What a restart of Windows' filtering service does to us, and to nobody else.
            "lose" => {
                windows.lose();
                format!("{} {:?}", windows.holds(), windows.count().is_err())
            }
            // How many it finds among those of the whole PC, as the guard asks each minute.
            "count" => format!("{:?} {}", windows.count(), windows.answers().is_ok()),
            // Then somebody ends this program by force.
            "crash" => {
                windows.midway = Some(|| {
                    say("crash", "in the middle");
                    thread::sleep(Duration::from_secs(20));
                    Err(Problem::Windows(1))
                });
                format!("{:?}", windows.apply(&plan).map(|failed| failed.len()))
            }
            "end" => return say("end", "ended"),
            _ => "unknown".into(),
        };
        say(order.trim(), &words);
    }
}

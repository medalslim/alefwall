//! Proof that the helper can only count: nothing for connections, files of others,
//! services, programs or filters is in the finished program.
use std::{fs, time::Instant};

use alefwall_core::counting::{Counter, read};

#[test]
fn the_helper_has_nothing_but_counting() {
    let program = fs::read(env!("CARGO_BIN_EXE_alefwall-counter")).unwrap();
    let contains = |text: &str| program.windows(text.len()).any(|w| w.eq_ignore_ascii_case(text.as_bytes()));
    assert!(contains("SetProcessMitigationPolicy"), "the search itself works");
    #[cfg(feature = "trial")]
    assert!(!contains("StartTraceW") && !contains("EnableTraceEx2"), "tests can't start a trace");
    for word in [
        "ws2_32", "winhttp", "wininet", "fwpuclnt", "WinDivert", "CreateServiceW", "OpenSCManager", "ReadProcessMemory",
        "WriteProcessMemory", "CreateRemoteThread", "CreateProcessW", "ShellExecute", "RegSetValue", "RegCreateKey", "DeleteFileW",
    ] {
        assert!(!contains(word), "{word}");
    }
}

#[test]
fn a_million_events_take_little_time() {
    let event: Vec<Vec<u8>> = (1..40u32).map(|pid| [&pid.to_le_bytes()[..], &1400u32.to_le_bytes(), &[203, 0, 113, 9, 192, 0, 2, 1, 1, 0xbb, 0xc0, 0]].concat()).collect();
    let mut counter = Counter::default();
    let begin = Instant::now();
    for n in 0..1_000_000 {
        counter.add(&read(11, &event[n % event.len()]).unwrap());
    }
    let time = begin.elapsed();
    println!("a million events: {time:?}");
    assert_eq!(counter.take().values().map(|a| a.down).sum::<u64>(), 1_400_000_000);
    assert!(time.as_secs() < 5);
}

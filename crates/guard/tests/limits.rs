//! What the guard can not do: see traffic, look into programs, or filter in a test build.

use std::{fs, path::Path};

/// Reading traffic or who talks to whom, changing the firewall or the network, starting or
/// looking into programs. Windows does report what a filter stopped, and a test in the wfp
/// crate makes sure that only the filter's number is read from that.
const NEVER: [&str; 23] = [
    "StartTraceW", "EnableTraceEx", "ProcessTrace", "GetExtendedTcpTable", "GetExtendedUdpTable", "FwpmNetEventCreateEnum", "FwpmNetEventEnum", "FwpmCallout", "FwpsCallout", "WinDivert", "DnsQuery",
    "netsh", "advfirewall", "HNetCfg", "FirewallAPI", "auditpol", "SetTcpEntry", "CreateIpForwardEntry", "ReadProcessMemory", "WriteProcessMemory", "CreateRemoteThread",
    "ShellExecute", "RegSetValue",
];

#[test]
fn it_only_applies_rules() {
    let program = fs::read(env!("CARGO_BIN_EXE_alefwall-guard")).unwrap();
    let contains = |text: &str| {
        let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        [text.as_bytes(), &wide].iter().any(|t| program.windows(t.len()).any(|w| w == *t))
    };
    for word in NEVER {
        assert!(!contains(word), "{word}");
    }
    // The real one can filter, and a test build has no way to.
    assert_eq!(contains("FwpmFilterAdd0"), !cfg!(feature = "trial"));
}

#[test]
fn nothing_but_the_service_makes_the_real_engine() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let users: Vec<_> = fs::read_dir(here).unwrap().map(|entry| entry.unwrap().path()).filter(|path| fs::read_to_string(path).unwrap().contains("alefwall_wfp")).collect();
    assert!(users.len() == 1 && users[0].ends_with("windows_service.rs"), "{users:?}");
}

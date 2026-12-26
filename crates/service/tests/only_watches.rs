//! Proof that the service can only watch: nothing that could block, filter, change a setting
//! or look into other programs is in the finished program or in its code.
use std::{fs, path::Path};

/// Windows' filtering library and its functions, the firewall's, other ways to change the
/// network or what Windows records, and ways into other programs.
const NEVER: [&str; 24] = [
    "fwpuclnt", "Fwpm", "Fwps", "WinDivert", "netsh", "advfirewall", "HNetCfg", "FirewallAPI", "auditpol", "AuditSetSystemPolicy",
    "SetTcpEntry", "SetIfEntry", "CreateIpForwardEntry", "DnsQuery", "DNS-Client", "OpenProcess", "ReadProcessMemory", "WriteProcessMemory",
    "CreateRemoteThread", "TerminateProcess", "CreateProcessW", "ShellExecute", "RegSetValue", "ws2_32",
];
/// Parts that Rust's own library brings along, although our code never uses them.
const FROM_RUST: [&str; 3] = ["TerminateProcess", "CreateProcessW", "ws2_32"];

#[test]
fn the_program_has_nothing_to_filter_with() {
    let program = fs::read(env!("CARGO_BIN_EXE_alefwall-service")).unwrap();
    let contains = |text: &str| {
        let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        [text.as_bytes(), &wide].iter().any(|t| program.windows(t.len()).any(|w| w == *t))
    };
    assert!(contains("RegisterServiceCtrlHandlerExW") || cfg!(feature = "trial"), "the search itself works");
    for word in NEVER.iter().filter(|word| !FROM_RUST.contains(word)) {
        // The names of functions end with a zero. `OpenProcessToken` is another one, which it
        // uses on itself, to give up its rights.
        let word = if *word == "OpenProcess" { "OpenProcess\0" } else { word };
        assert!(!contains(word), "{word}");
    }
    #[cfg(feature = "trial")]
    assert!(!contains("StartTraceW") && !contains("StartServiceCtrlDispatcherW"), "tests can't watch for real");
}

fn code(folder: &Path, all: &mut String) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            code(&path, all);
        } else {
            *all += &fs::read_to_string(path).unwrap_or_default();
        }
    }
}

#[test]
fn the_code_has_nothing_to_filter_with() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut all = String::new();
    for part in [here.to_path_buf(), here.join("../watch")] {
        all += &fs::read_to_string(part.join("Cargo.toml")).unwrap();
        code(&part.join("src"), &mut all);
    }
    for word in NEVER.iter().chain(&["wfp", "WindowsFilteringPlatform"]) {
        assert!(!all.contains(word), "{word}");
    }
    // Only one Windows provider is ever listened to, and it is not the one for site names.
    let session = fs::read_to_string(here.join("../counter/src/session.rs")).unwrap();
    assert_eq!(session.matches("EnableTraceEx2(").count(), 1);
    assert!(session.contains("EnableTraceEx2(session, &PROVIDER, "));
}

/// The list of questions is the whole of what anyone can ask of it.
#[test]
fn nobody_can_ask_it_to_block() {
    let wire = include_str!("../src/wire.rs").replace("\r\n", "\n");
    let questions = wire.split("pub enum Question {").nth(1).unwrap().split("\n}\n").next().unwrap();
    let names: Vec<_> = questions.lines().map(str::trim).filter(|line| line.starts_with(char::is_uppercase)).map(|line| line.split(|c: char| !c.is_alphabetic()).next().unwrap()).collect();
    assert_eq!(names, ["Status", "News", "Save", "Keep", "Accept", "Delete", "Bring", "Brought", "Links"]);
}

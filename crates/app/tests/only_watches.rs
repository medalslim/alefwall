//! Proof that this version can only watch: nothing that could block, filter, trace or ask
//! for administrator rights is in the finished program or in its code.

use std::{fs, path::Path};

/// Windows' filtering library, its tracing, its service manager and its firewall tool.
const NEVER: [&str; 12] = [
    "fwpuclnt", "FwpmEngineOpen", "FwpmFilterAdd", "WinDivert", "StartTrace", "EnableTraceEx",
    "CreateServiceW", "OpenProcess", "ReadProcessMemory", "netsh", "advfirewall", "requireAdministrator",
];

#[test]
fn the_program_has_nothing_to_block_with() {
    let program = fs::read(env!("CARGO_BIN_EXE_alefwall")).unwrap();
    let contains = |text: &str| {
        let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        [text.as_bytes(), &wide].iter().any(|t| program.windows(t.len()).any(|w| w == *t))
    };
    assert!(contains("GetExtendedTcpTable"), "the search itself works");
    for word in NEVER {
        assert!(!contains(word), "{word}");
    }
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
fn the_code_has_nothing_to_block_with() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut all = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    code(&root.join("src"), &mut all);
    code(&root.join("../watch/src"), &mut all);
    for word in NEVER.iter().chain(&["wfp", "WindowsFilteringPlatform", "Fwpm"]) {
        assert!(!all.contains(word), "{word}");
    }
}

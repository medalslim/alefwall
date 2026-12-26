//! Proof that this version can only watch: nothing that could block, filter, trace or ask
//! for administrator rights is in the finished program or in its code.

use std::{
    fs,
    path::{Path, PathBuf},
};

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
    for word in NEVER.iter().chain(&["WinHttpOpen", "InternetOpen", "URLDownload"]) {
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

fn files(folder: &Path, all: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() { files(&path, all) } else { all.push(path) }
    }
}

/// One fixed address, which only the person's own browser opens, and nothing else.
#[test]
fn there_is_one_address_and_one_place_that_opens_it() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut all = Vec::new();
    for folder in ["src", "ui", "../core/src", "../counter/src", "../service/src", "../tray/src", "../watch/src"] {
        files(&root.join(folder), &mut all);
    }
    let (mut addresses, mut openers) = (Vec::new(), Vec::new());
    for path in all {
        let Ok(text) = fs::read_to_string(&path) else { continue };
        // What the tests feed in is no address of the program.
        let text = text.replace('\r', "");
        let text = text.split("#[cfg(test)]\nmod tests").next().unwrap();
        for (at, _) in text.match_indices("://") {
            let begin = text[..at].rfind(|c: char| !c.is_ascii_alphanumeric()).map_or(0, |at| at + 1);
            let end = text[at..].find(['"', '\'', ' ', '\n', ')', '>']).map_or(text.len(), |end| at + end);
            addresses.push(text[begin..end].to_string());
        }
        if text.contains("ShellExecute") {
            openers.push(path.file_name().unwrap().to_string_lossy().into_owned());
        }
        for word in ["InternetOpen", "WinHttp", "URLDownload", "TcpStream", "UdpSocket"] {
            assert!(!text.contains(word), "{word} in {}", path.display());
        }
    }
    // The name of the format that every SVG picture carries.
    addresses.retain(|address| address != "http://www.w3.org/2000/svg");
    openers.sort();
    assert_eq!(addresses, ["https://www.google.com/search?q="]);
    assert_eq!(openers, ["data.rs", "search.rs"], "the question for administrator rights, and the search");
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

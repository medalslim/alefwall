//! What a program file says about itself: its name and who signed it. Read once for each
//! file, and only from disk.
//!
//! A second copy of Alefwall without a window does the reading and then ends. Windows
//! keeps the memory it needs for signatures, and a broken file cannot harm the window.

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    os::windows::{ffi::OsStrExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        mpsc::{Sender, channel},
    },
    thread,
    time::Duration,
};

use crate::safety::{contained, locked};
use alefwall_core::{signature, verified::Signature};
use windows::{
    Win32::{
        Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW},
        System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN},
    },
    core::{HSTRING, PCWSTR, w},
};

#[derive(Clone, Debug, PartialEq)]
pub struct About {
    /// Its own description of itself. Shown only when the signature is valid, because
    /// anyone can write anything there.
    pub name: Option<String>,
    pub signature: Signature,
}

/// Checking a signature reads the whole file.
const LARGEST: u64 = 400 * 1024 * 1024;

/// Games and their anti-cheat. Their files are left alone, not even read.
pub fn hands_off(path: &Path) -> bool {
    let path = path.to_string_lossy().to_lowercase();
    ["riot games", "riot vanguard", "steamapps\\common", "epic games\\", "xboxgames", "easyanticheat", "battleye", "faceit", "ea games", "gog galaxy\\games", "battle.net\\games"]
        .iter()
        .any(|part| path.contains(&format!("\\{part}")))
}

/// Starts the copy that only reads files.
pub const READ_FILES: &str = "--read-files";
/// The longest wait for one file.
const PATIENCE: Duration = Duration::from_secs(60);

/// What the copy does: a path on each line in, an answer on each line out.
pub fn read_for_window() {
    // SAFETY: only makes this copy wait for everything else.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
    let mut paths = String::new();
    let _ = std::io::stdin().take(4 * 1024 * 1024).read_to_string(&mut paths);
    let mut out = std::io::stdout();
    for path in paths.lines() {
        // The window is gone, so nobody needs the rest.
        if writeln!(out, "{}", to_line(&read(Path::new(path)))).and_then(|()| out.flush()).is_err() {
            return;
        }
    }
}

fn to_line(about: &About) -> String {
    let (kind, publisher) = match &about.signature {
        Signature::Valid(publisher) => ("valid", publisher.as_str()),
        Signature::Bad => ("bad", ""),
        Signature::None => ("none", ""),
        Signature::Unknown => ("unknown", ""),
    };
    // Neither may break the line apart.
    let plain = |text: &str| text.replace(char::is_control, " ");
    format!("{kind}\t{}\t{}", plain(publisher), plain(about.name.as_deref().unwrap_or_default()))
}

fn from_line(line: &str) -> About {
    let mut parts = line.trim_end_matches(['\r', '\n']).split('\t');
    let mut next = || parts.next().unwrap_or_default();
    let (kind, publisher, name) = (next(), next(), next());
    let signature = match kind {
        "valid" if !publisher.is_empty() => Signature::Valid(publisher.into()),
        "bad" => Signature::Bad,
        "none" => Signature::None,
        _ => Signature::Unknown,
    };
    let name = matches!(signature, Signature::Valid(_)).then(|| tidy(name)).flatten();
    About { name, signature }
}

/// Has the files read. Tells `found` about each as soon as it is known; those without an
/// answer count as not checked.
fn have_read(paths: &[PathBuf], mut found: impl FnMut(&Path, About)) {
    let mut left = paths.iter();
    let copy = std::env::current_exe().and_then(|program| {
        Command::new(program)
            .arg(READ_FILES)
            .creation_flags(CREATE_NO_WINDOW.0 | BELOW_NORMAL_PRIORITY_CLASS.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
    });
    if let Ok(mut copy) = copy {
        let lines: Vec<_> = paths.iter().map(|path| path.to_string_lossy()).collect();
        if let Some(mut to) = copy.stdin.take() {
            let _ = to.write_all(lines.join("\n").as_bytes());
        }
        let (tell, told) = channel();
        if let Some(from) = copy.stdout.take() {
            thread::spawn(move || BufReader::new(from).lines().map_while(Result::ok).all(|line| tell.send(line).is_ok()));
        }
        while let Ok(line) = told.recv_timeout(PATIENCE) {
            let Some(path) = left.next() else { break };
            found(path, from_line(&line));
        }
        // It has ended by itself, or it hangs.
        let _ = copy.kill();
        let _ = copy.wait();
    }
    left.for_each(|path| found(path, unread()));
}

fn unread() -> About {
    About { name: None, signature: Signature::Unknown }
}

pub struct Files {
    known: Arc<Mutex<HashMap<PathBuf, Option<About>>>>,
    ask: Sender<PathBuf>,
}

impl Files {
    pub fn new() -> Self {
        let known = Arc::<Mutex<HashMap<_, _>>>::default();
        let (ask, asked) = channel::<PathBuf>();
        let mine = known.clone();
        let read = move || {
            // Ends when `ask` is dropped.
            while let Ok(path) = asked.recv() {
                // Those asked for together are read together.
                let mut paths = vec![path];
                while let Ok(path) = asked.recv_timeout(Duration::from_millis(200)) {
                    paths.push(path);
                }
                let found = |path: &Path, about| _ = locked(&mine).insert(path.into(), Some(about));
                if contained(|| have_read(&paths, found)).is_none() {
                    // Not checked is an answer too. Without one, they would be asked for again and again.
                    for path in &paths {
                        locked(&mine).entry(path.clone()).and_modify(|about| _ = about.get_or_insert_with(unread));
                    }
                }
            }
        };
        let _ = thread::Builder::new().name("files".into()).spawn(read);
        Self { known, ask }
    }

    /// What is known so far. The first question has it read, for a later one.
    pub fn about(&self, path: &Path) -> Option<About> {
        if hands_off(path) {
            return Some(About { name: None, signature: Signature::Unknown });
        }
        let mut known = locked(&self.known);
        if let Some(about) = known.get(path) {
            return about.clone();
        }
        known.insert(path.into(), None);
        let _ = self.ask.send(path.into());
        None
    }
}

fn read(path: &Path) -> About {
    let small = path.metadata().is_ok_and(|about| about.len() <= LARGEST);
    let signature = if small { signature::check(path) } else { Signature::Unknown };
    let name = matches!(signature, Signature::Valid(_)).then(|| description(path)).flatten();
    About { name, signature }
}

fn description(path: &Path) -> Option<String> {
    let file = HSTRING::from(path.as_os_str());
    // SAFETY: the buffer is as long as Windows asked for, and the answers point into it.
    unsafe {
        let size = GetFileVersionInfoSizeW(&file, None);
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&file, None, size, data.as_mut_ptr().cast()).ok()?;
        let find = |what: PCWSTR| {
            let (mut at, mut length) = (std::ptr::null_mut(), 0u32);
            VerQueryValueW(data.as_ptr().cast(), what, &mut at, &mut length).as_bool().then_some((at, length))
        };
        let (at, length) = find(w!("\\VarFileInfo\\Translation"))?;
        (length >= 4).then_some(())?;
        let [language, letters] = at.cast::<[u16; 2]>().read_unaligned();
        let what = format!("\\StringFileInfo\\{language:04x}{letters:04x}\\FileDescription");
        let (at, length) = find(PCWSTR(HSTRING::from(what).as_ptr()))?;
        let text = std::slice::from_raw_parts(at.cast::<u16>(), length as usize);
        tidy(&String::from_utf16_lossy(text))
    }
}

/// One short line without anything strange in it.
pub fn tidy(name: &str) -> Option<String> {
    let name = name.split('\0').next().unwrap_or_default();
    let plain: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
    Some(plain.trim().to_string()).filter(|name| !name.is_empty())
}

/// The same app after an update, when its folder is named after its version. Only used to
/// keep one line of history; the signature is always checked for the real file.
pub fn key(path: &Path) -> String {
    let part = |part: &std::ffi::OsStr| {
        let part = part.to_string_lossy().to_lowercase();
        let version = part.split(|c: char| !c.is_ascii_digit() && c != '.').any(|p| p.trim_matches('.').contains('.'));
        if version && !part.ends_with(".exe") { "*".into() } else { part }
    };
    debug_assert!(path.as_os_str().encode_wide().count() < 32_768);
    path.iter().map(part).collect::<Vec<_>>().join("\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_survive_the_way_back() {
        let about = |name: Option<&str>, signature| About { name: name.map(Into::into), signature };
        for same in [
            about(Some("Google Chrome"), Signature::Valid("Google LLC".into())),
            about(None, Signature::Valid("Ünï Co., Ltd.".into())),
            about(None, Signature::Bad),
            about(None, Signature::None),
            about(None, Signature::Unknown),
        ] {
            assert_eq!(from_line(&to_line(&same)), same);
        }
        // A strange name cannot pass as something else.
        let odd = about(Some("a\tb\nvalid\tx"), Signature::Valid("P\tQ".into()));
        assert_eq!(to_line(&odd).lines().count(), 1);
        assert_eq!(from_line(&to_line(&odd)).signature, Signature::Valid("P Q".into()));
        for broken in ["", "valid", "valid\t\tName", "running 5 tests"] {
            assert_eq!(from_line(broken), about(None, Signature::Unknown));
        }
    }

    /// This test program is no Alefwall, so its answers make no sense.
    #[test]
    fn files_without_an_answer_are_not_checked() {
        let mut seen = 0;
        have_read(&["C:\\a.exe".into(), "C:\\b.exe".into()], |_, about| {
            assert_eq!(about, About { name: None, signature: Signature::Unknown });
            seen += 1;
        });
        assert_eq!(seen, 2);
    }
    use std::time::Instant;

    #[test]
    fn game_files_are_never_read() {
        for path in [
            "C:\\Riot Games\\League of Legends\\Game\\League of Legends.exe",
            "C:\\Program Files\\Riot Vanguard\\vgc.exe",
            "D:\\SteamLibrary\\steamapps\\common\\Any\\any.exe",
            "C:\\Program Files (x86)\\EasyAntiCheat\\EasyAntiCheat.exe",
        ] {
            assert!(hands_off(Path::new(path)), "{path}");
            let files = Files::new();
            assert_eq!(files.about(Path::new(path)).unwrap().signature, Signature::Unknown);
            assert!(files.known.lock().unwrap().is_empty(), "never even asked for");
        }
        assert!(!hands_off(Path::new("C:\\Program Files (x86)\\Steam\\steam.exe")));
    }

    #[test]
    fn asking_never_waits() {
        let path = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("explorer.exe");
        let (files, start) = (Files::new(), Instant::now());
        assert_eq!(files.about(&path), None);
        assert!(start.elapsed() < Duration::from_millis(50));
        let about = read(&path);
        assert!(matches!(about.signature, Signature::Valid(_)));
        assert!(about.name.is_some_and(|name| name.contains("Explorer")));
    }

    #[test]
    fn an_unsigned_file_cannot_name_itself() {
        assert_eq!(read(&std::env::current_exe().unwrap()), About { name: None, signature: Signature::None });
    }

    #[test]
    fn updates_keep_their_history() {
        let discord = |v| key(Path::new(&format!("C:\\Users\\x\\AppData\\Local\\Discord\\app-{v}\\Discord.exe")));
        assert_eq!(discord("1.0.9100"), discord("1.0.9200"));
        assert_ne!(key(Path::new("C:\\a\\one.exe")), key(Path::new("C:\\b\\one.exe")));
        assert!(key(Path::new("C:\\a\\tool-2.1.exe")).ends_with("tool-2.1.exe"));
        assert_eq!(tidy("  A\u{7}pp\0rest"), Some("App".into()));
    }
}

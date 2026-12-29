//! What a program file says about itself: its name and who signed it. Read once for each
//! file, and only from disk.
//!
//! A second copy of Alefwall without a window does the reading and then ends. Windows
//! keeps the memory it needs for signatures, and a broken file cannot harm the window.

use std::{
    collections::{HashMap, HashSet},
    io::{BufRead, BufReader, Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        mpsc::{RecvTimeoutError, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

use super::own;
use crate::{
    safety::{contained, locked},
    search::plain,
};
use alefwall_service::who::fingerprint;
use alefwall_watch::{apps::hands_off, net};
use alefwall_core::{
    exact::{capitals_matter, is_exact, open, open_as, text},
    misused,
    programs::small,
    signature::{self, Paper, Stamp},
    verified::{Doubt, Signature, is_on_list},
};
use windows::{
    Win32::{
        Storage::FileSystem::{FILE_VER_GET_NEUTRAL, GetFileVersionInfoExW, GetFileVersionInfoSizeExW, VerQueryValueW},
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
    /// The signed file says that it is one of the tools in `misused.rs`, whatever its name.
    pub tool: bool,
    /// What an unsigned file says about itself. It can be a lie, so it is only ever shown as
    /// what the file says, and nothing else may depend on it.
    pub says: Option<String>,
    /// The fingerprint of a file without a valid signature, to know this exact one again.
    pub print: Option<String>,
    /// Why the file says nothing about a program that runs from this path.
    pub doubt: Option<Doubt>,
    /// Who stands behind a valid signature.
    pub paper: Option<Arc<Paper>>,
}

/// Checking a signature reads the whole file.
const LARGEST: u64 = 400 * 1024 * 1024;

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
    // None may break the line apart.
    let plain = |text: &str| text.replace(char::is_control, " ");
    let tool = if about.tool { "tool" } else { "" };
    let text = |text: &Option<String>| plain(text.as_deref().unwrap_or_default());
    let paper = about.paper.as_deref().map(|paper| {
        let chain: Vec<_> = paper.chain.iter().map(|one| one.iter().map(|byte| format!("{byte:02x}")).collect::<String>()).collect();
        let signed = paper.signed.map(|time| time.to_string()).unwrap_or_default();
        format!("{}\t{signed}\t{}\t{}\t{}", plain(&paper.issuer), paper.until, if paper.listed { "listed" } else { "" }, chain.join(","))
    });
    format!("{kind}\t{}\t{}\t{tool}\t{}\t{}\t{}", plain(publisher), text(&about.name), text(&about.says), text(&about.print), paper.unwrap_or_default())
}

/// A certificate as it came, if it is one that could be real. Many files share theirs, so each
/// is kept once.
pub fn certificate(hex: &str) -> Option<Arc<[u8]>> {
    static KEPT: Mutex<Vec<std::sync::Weak<[u8]>>> = Mutex::new(Vec::new());
    if hex.is_empty() || hex.len() > 32 * 1024 || !hex.len().is_multiple_of(2) || !hex.is_ascii() {
        return None;
    }
    if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).ok()).collect::<Option<_>>()?;
    let mut kept = locked(&KEPT);
    kept.retain(|one| one.strong_count() > 0);
    if let Some(same) = kept.iter().filter_map(std::sync::Weak::upgrade).find(|one| **one == *bytes) {
        return Some(same);
    }
    let new = Arc::from(bytes);
    kept.push(Arc::downgrade(&new));
    Some(new)
}

fn from_line(line: &str) -> About {
    let mut parts = line.trim_end_matches(['\r', '\n']).split('\t');
    let mut next = || parts.next().unwrap_or_default();
    let (kind, publisher, name, tool, says, print) = (next(), next(), next(), next(), next(), next());
    let (issuer, signed, until, listed, chain) = (next(), next(), next(), next(), next());
    let signature = match kind {
        "valid" if !publisher.is_empty() => Signature::Valid(publisher.into()),
        "bad" => Signature::Bad,
        "none" => Signature::None,
        _ => Signature::Unknown,
    };
    let valid = matches!(signature, Signature::Valid(_));
    let says = (signature == Signature::None).then(|| claim([says])).flatten();
    let print = (print.len() == 64 && print.bytes().all(|b| b.is_ascii_hexdigit())).then(|| print.into());
    let chain: Vec<_> = chain.split(',').take(signature::MOST_IN_CHAIN as usize).map_while(certificate).collect();
    let paper = (valid && !chain.is_empty()).then(|| Arc::new(Paper { issuer: issuer.into(), signed: signed.parse().ok(), until: until.parse().unwrap_or(0), listed: listed == "listed", chain }));
    About { doubt: None, paper, name: valid.then(|| tidy(name)).flatten(), signature, tool: valid && tool == "tool", says, print }
}

/// Has the files read. Tells `found` about each as soon as it is known; those without an
/// answer count as not checked.
fn have_read(paths: &[PathBuf], mut found: impl FnMut(&Path, About)) {
    // One path on each line, and the answers come in the same order.
    let (paths, odd): (Vec<_>, Vec<_>) = paths.iter().partition(|path| is_exact(path));
    odd.into_iter().for_each(|path| found(path, unread()));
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

/// Who signed this file, read by such a copy too. Waits for the answer.
#[cfg(not(any(test, feature = "trial")))]
pub fn signature_of(path: &Path) -> Signature {
    let mut signature = Signature::Unknown;
    have_read(&[path.to_owned()], |_, about| signature = about.signature);
    signature
}

fn unread() -> About {
    About { name: None, signature: Signature::Unknown, tool: false, says: None, print: None, doubt: None, paper: None }
}

/// The answer about a file, and which file it was. Without an answer it is being read.
#[derive(Default)]
struct Entry {
    stamp: Option<Stamp>,
    about: Option<About>,
    /// It may not be the file of a program that still runs from there.
    doubt: Option<Doubt>,
}

type Known = Arc<Mutex<HashMap<PathBuf, Entry>>>;

/// A program that runs, and its file as it was at the first look.
struct Run {
    /// In small letters, because a file can come back with other capitals in its name.
    path: String,
    file: Option<Stamp>,
    /// The file is newer than the program, so it can't be the one it was started from.
    newer: bool,
    /// What came of asking Windows, and for which file. It is asked once.
    asked: Option<(Stamp, Option<Doubt>)>,
}

impl Run {
    fn fits(&self, stamp: Option<Stamp>) -> bool {
        !self.newer && match (self.file, stamp) {
            (Some(own), Some(now)) => own.same_file(&now),
            (own, now) => own.is_none() && now.is_none(),
        }
    }
}

/// By number and start, because Windows uses the numbers again.
type Runs = HashMap<(u32, i64), Run>;

/// Looks once at the file of each program that is new, and forgets those that have ended.
fn note(runs: &mut Runs, known: &Known, paths: &HashMap<u32, PathBuf>) {
    let running = net::running();
    // Windows didn't answer, so nobody knows who has ended.
    if running.is_empty() {
        return;
    }
    runs.retain(|(pid, start), _| running.get(pid).is_some_and(|one| one.start == *start && !one.ended));
    for (&pid, path) in paths {
        let Some(one) = running.get(&pid).filter(|one| !one.ended && !hands_off(path) && is_exact(path)) else { continue };
        runs.entry((pid, one.start)).or_insert_with(|| {
            let file = Stamp::of(path);
            Run { path: same(path), file, newer: file.is_some_and(|file| file.changed_after(one.start)), asked: None }
        });
    }
    // Windows is asked without holding what the window waits for.
    let all: Vec<_> = locked(known).iter().filter_map(|(path, entry)| Some((path.clone(), entry.stamp, entry.about.clone()?))).collect();
    for (path, stamp, about) in all {
        let doubt = doubt(runs, &path, stamp, &about);
        if let Some(entry) = locked(known).get_mut(&path) && entry.stamp == stamp {
            entry.doubt = doubt;
        }
    }
}

/// Two paths with the same one lead to one file, and share a row.
fn same(path: &Path) -> String {
    small(&text(path))
}

/// Whether what is known of a file holds for all programs that run from there.
fn doubt(runs: &mut Runs, path: &Path, stamp: Option<Stamp>, about: &About) -> Option<Doubt> {
    let here = same(path);
    if is_replaced(runs, &here, stamp) {
        return Some(Doubt::Replaced);
    }
    let stamp = stamp.filter(|_| is_on_list(&about.signature))?;
    let mut found = None;
    for ((pid, start), run) in runs.iter_mut().filter(|(_, run)| run.path == here) {
        let answer = match run.asked {
            Some((asked, answer)) if asked == stamp && answer != Some(Doubt::FillsScreen) => answer,
            _ => own::doubt(*pid, *start, path, Some(stamp)),
        };
        run.asked = Some((stamp, answer));
        found = found.or(answer);
    }
    found
}

/// One program that doesn't fit is enough, because all of them share a row.
fn is_replaced(runs: &Runs, here: &str, stamp: Option<Stamp>) -> bool {
    runs.values().any(|run| run.path == here && !run.fits(stamp))
}

pub struct Files {
    known: Known,
    ask: Sender<Ask>,
}

enum Ask {
    /// Read it, nothing is known yet.
    Read(PathBuf),
    /// Some programs are new. These are all that run now.
    Started(HashMap<u32, PathBuf>),
}

/// After this time all files are looked at again.
const AGAIN: Duration = Duration::from_secs(60);

/// Those that are another file now, or another state of it. Their answers no longer count.
/// Where nothing took the place of a file that is gone, the last answer stays.
fn changed(known: &Known, some: Option<Vec<PathBuf>>) -> Vec<PathBuf> {
    let some: Option<HashSet<_>> = some.map(|paths| paths.iter().map(|path| same(path)).collect());
    let paths: Vec<_> = locked(known).keys().filter(|path| some.as_ref().is_none_or(|some| some.contains(&same(path)))).cloned().collect();
    let mut changed = Vec::new();
    for path in paths {
        let Some(now) = Stamp::of(&path) else { continue };
        if let Some(entry) = locked(known).get_mut(&path) && entry.about.is_some() && entry.stamp != Some(now) {
            entry.about = None;
            changed.push(path);
        }
    }
    changed
}

/// Reads these and keeps the answers, each for exactly the file that was read.
fn read_all(known: &Known, runs: &mut Runs, paths: &[PathBuf]) {
    let before: HashMap<_, _> = paths.iter().map(|path| (path.as_path(), Stamp::of(path))).collect();
    let found = |path: &Path, about| {
        let stamp = before.get(path).copied().flatten();
        // It was changed while it was read. The next look has it read again.
        let about = if Stamp::of(path) == stamp { about } else { unread() };
        let doubt = doubt(runs, path, stamp, &about);
        locked(known).insert(path.into(), Entry { stamp, about: Some(about), doubt });
    };
    if contained(|| have_read(paths, found)).is_none() {
        // Not checked is an answer too. Without one, they would be asked for again and again.
        for path in paths {
            locked(known).entry(path.clone()).and_modify(|entry| _ = entry.about.get_or_insert_with(unread));
        }
    }
}

impl Files {
    pub fn new() -> Self {
        let known = Known::default();
        let (ask, asked) = channel();
        let mine = known.clone();
        let read = move || {
            let mut looked = Instant::now();
            let (mut runs, mut running) = (Runs::new(), HashMap::new());
            // What was started may be another file already.
            let start = |now, runs: &mut Runs, running: &mut HashMap<u32, PathBuf>| {
                *running = now;
                note(runs, &mine, running);
                changed(&mine, Some(running.values().cloned().collect::<HashSet<_>>().into_iter().collect()))
            };
            loop {
                let mut paths = match asked.recv_timeout(AGAIN.saturating_sub(looked.elapsed())) {
                    Ok(Ask::Read(path)) => vec![path],
                    Ok(Ask::Started(now)) => start(now, &mut runs, &mut running),
                    Err(RecvTimeoutError::Timeout) => {
                        looked = Instant::now();
                        note(&mut runs, &mine, &running);
                        changed(&mine, None)
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                };
                // Those asked for together are read together.
                while !paths.is_empty() && let Ok(more) = asked.recv_timeout(Duration::from_millis(200)) {
                    match more {
                        Ask::Read(path) => paths.push(path),
                        Ask::Started(now) => paths.extend(start(now, &mut runs, &mut running)),
                    }
                }
                if !paths.is_empty() {
                    read_all(&mine, &mut runs, &paths);
                }
            }
        };
        let _ = thread::Builder::new().name("files".into()).spawn(read);
        Self { known, ask }
    }

    /// What is known so far. The first question has it read, for a later one.
    pub fn about(&self, path: &Path) -> Option<About> {
        let mut known = locked(&self.known);
        // Only what passed the check below gets in there.
        if let Some(entry) = known.get(path) {
            return if entry.doubt.is_some() { Some(About { doubt: entry.doubt, ..unread() }) } else { entry.about.clone() };
        }
        if hands_off(path) || !is_exact(path) {
            return Some(unread());
        }
        known.insert(path.into(), Entry::default());
        let _ = self.ask.send(Ask::Read(path.into()));
        None
    }

    /// Programs were started. The file of each new one is remembered, and what is known of
    /// their files is looked at again.
    pub fn started(&self, running: &HashMap<u32, PathBuf>) {
        let _ = self.ask.send(Ask::Started(running.clone()));
    }
}

fn read(path: &Path) -> About {
    // The texts tell whether it is a tool that is often misused, so without them it isn't checked.
    // And where capitals count, two files share one row, so neither may speak for both.
    if open_as(path).is_none() || capitals_matter(path) {
        return unread();
    }
    let small = open(path).is_some_and(|file| file.metadata().is_ok_and(|about| about.len() <= LARGEST));
    let (signature, paper) = if small { signature::check_fully(path) } else { (Signature::Unknown, None) };
    let print = matches!(signature, Signature::None | Signature::Bad).then(|| fingerprint(path)).flatten();
    let [name, original, maker] = match signature {
        Signature::Valid(_) | Signature::None if small => texts(path).unwrap_or_default(),
        _ => Default::default(),
    };
    if signature == Signature::None {
        return About { doubt: None, paper: None, says: claim([name, maker].into_iter().flatten()), signature, name: None, tool: false, print };
    }
    About { doubt: None, paper: paper.map(Arc::new), name, signature, tool: original.is_some_and(|name| misused::is_tool(&name)), says: None, print }
}

/// What an unsigned file says, as one short text. Without quotation marks, so that it can't
/// end the ones around it and go on in our words.
fn claim(texts: impl IntoIterator<Item = impl AsRef<str>>) -> Option<String> {
    let texts: Vec<_> = texts.into_iter().map(|text| text.as_ref().replace(['"', '\u{201c}', '\u{201d}', '\u{201e}', '\u{201f}', '\u{ff02}'], "'")).collect();
    let text: String = plain(&texts.join(", ")).chars().take(90).collect();
    text.contains(char::is_alphanumeric).then(|| text.trim().to_string())
}

/// Its description, its original file name and its company, only from the file itself. Windows
/// would otherwise add a language file from beside it, which anyone can put there.
fn texts(path: &Path) -> Option<[Option<String>; 3]> {
    let file = HSTRING::from(open_as(path)?.as_os_str());
    // SAFETY: the buffer is as long as Windows asked for, and the answers point into it.
    unsafe {
        let size = GetFileVersionInfoSizeExW(FILE_VER_GET_NEUTRAL, &file, &mut 0);
        (size <= 1024 * 1024).then_some(())?;
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoExW(FILE_VER_GET_NEUTRAL, &file, None, size, data.as_mut_ptr().cast()).ok()?;
        let find = |what: PCWSTR| {
            let (mut at, mut length) = (std::ptr::null_mut(), 0u32);
            VerQueryValueW(data.as_ptr().cast(), what, &mut at, &mut length).as_bool().then_some(())?;
            // A broken file can claim any length, so only what is inside the buffer counts.
            let from = (at as usize).checked_sub(data.as_ptr() as usize)?;
            Some((data.get(from..)?, length as usize))
        };
        let (bytes, length) = find(w!("\\VarFileInfo\\Translation"))?;
        let &[a, b, c, d, ..] = bytes else { return None };
        (length >= 4).then_some(())?;
        let (language, letters) = (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]));
        Some(["FileDescription", "OriginalFilename", "CompanyName"].map(|name| {
            let what = HSTRING::from(format!("\\StringFileInfo\\{language:04x}{letters:04x}\\{name}"));
            let (bytes, length) = find(PCWSTR(what.as_ptr()))?;
            let text: Vec<_> = bytes.chunks_exact(2).take(length).map(|two| u16::from_le_bytes([two[0], two[1]])).collect();
            tidy(&String::from_utf16_lossy(&text))
        }))
    }
}

/// One short line without anything strange in it.
pub fn tidy(name: &str) -> Option<String> {
    let name = name.split('\0').next().unwrap_or_default();
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let short: String = plain(&name).chars().take(40).collect();
    Some(short.trim().to_string()).filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_survive_the_way_back() {
        let about = |name: Option<&str>, signature| About { doubt: None, paper: None, name: name.map(Into::into), signature, tool: false, says: None, print: None };
        for same in [
            about(Some("Google Chrome"), Signature::Valid("Google LLC".into())),
            about(None, Signature::Valid("Ünï Co., Ltd.".into())),
            About { tool: true, ..about(Some("Windows PowerShell"), Signature::Valid("Microsoft Windows".into())) },
            about(None, Signature::Bad),
            About { says: Some("Sound Service, Any Maker".into()), ..about(None, Signature::None) },
            about(None, Signature::None),
            about(None, Signature::Unknown),
        ] {
            assert_eq!(from_line(&to_line(&same)), same);
        }
        // With the certificates, which many files share.
        let one: Arc<[u8]> = Arc::from([0x30, 0x82, 1]);
        let paper = |signed| Some(Arc::new(Paper { issuer: "Issuer".into(), signed, until: 9, listed: true, chain: vec![one.clone(), Arc::from([0x30])] }));
        for signed in [Some(5), None] {
            let whole = About { paper: paper(signed), ..about(None, Signature::Valid("Maker".into())) };
            let [first, second] = [(); 2].map(|()| from_line(&to_line(&whole)));
            assert!(first == whole && Arc::ptr_eq(&first.paper.unwrap().chain[0], &second.paper.unwrap().chain[0]));
        }
        assert_eq!(from_line(&to_line(&About { paper: paper(None), ..about(None, Signature::None) })).paper, None, "only behind a valid one");
        assert!(["", "3", "zz", "+1", "ü"].iter().all(|broken| certificate(broken).is_none()));
        assert!(certificate(&"30".repeat(17 * 1024)).is_none());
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
            assert_eq!(about, About { doubt: None, paper: None, name: None, signature: Signature::Unknown, tool: false, says: None, print: None });
            seen += 1;
        });
        assert_eq!(seen, 2);
    }
    /// A line break would shift every answer after it to another file.
    #[test]
    fn a_path_that_looks_like_another_is_never_asked_for() {
        let mut seen = Vec::new();
        have_read(&["C:\\a\nb.exe".into(), "C:\\b.exe".into()], |path, about| seen.push((path.to_path_buf(), about)));
        assert_eq!(seen, [("C:\\a\nb.exe".into(), unread()), ("C:\\b.exe".into(), unread())]);
        let explorer = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("explorer.exe");
        for odd in [format!("{}.", explorer.display()), format!("{} ", explorer.display()), explorer.display().to_string().replace("\\explorer", ".\\explorer")] {
            assert!(Path::new(&odd).is_file(), "Windows itself takes it for the other one");
            let files = Files::new();
            assert_eq!((files.about(Path::new(&odd)), read(Path::new(&odd))), (Some(unread()), unread()), "{odd}");
            assert!(files.known.lock().unwrap().is_empty());
        }
    }

    #[test]
    fn where_capitals_count_nothing_is_verified() {
        let folder = std::env::temp_dir().join(format!("alefwall-capitals-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        // Only an empty folder can be changed, and not on every PC.
        let set = std::process::Command::new("fsutil").args(["file", "setCaseSensitiveInfo"]).arg(&folder).arg("enable").output().is_ok_and(|done| done.status.success());
        let explorer = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("explorer.exe");
        std::fs::copy(&explorer, folder.join("app.exe")).unwrap();
        assert!(matches!(read(&explorer).signature, Signature::Valid(_)));
        assert_eq!(matches!(read(&folder.join("app.exe")).signature, Signature::Valid(_)), !set);
        std::fs::remove_dir_all(&folder).unwrap();
    }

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

    /// The answer belongs to the file, not to its name.
    #[test]
    fn another_file_in_its_place_is_read_again() {
        let windows = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        let file = std::env::temp_dir().join(format!("alefwall-place-{}.exe", std::process::id()));
        std::fs::copy(windows.join("explorer.exe"), &file).unwrap();
        let known = Known::default();
        let answer = About { doubt: None, paper: None, name: Some("Good".into()), signature: Signature::Valid("Maker".into()), tool: false, says: None, print: None };
        locked(&known).insert(file.clone(), Entry { stamp: Stamp::of(&file), about: Some(answer.clone()), doubt: None });
        assert!(changed(&known, None).is_empty());
        std::fs::write(&file, "something else").unwrap();
        assert_eq!(changed(&known, Some(vec![file.clone()])), [file.clone()]);
        assert_eq!(locked(&known)[&file].about, None, "it counts as unknown until it is read");
        read_all(&known, &mut Runs::new(), std::slice::from_ref(&file));
        assert_eq!(locked(&known)[&file].about, Some(unread()));
        assert!(changed(&known, None).is_empty(), "and it isn't read again and again");
        std::fs::remove_file(&file).unwrap();
        assert!(changed(&known, None).is_empty());
    }

    /// A copy in a temporary folder is only read, never started.
    #[test]
    fn a_renamed_tool_is_still_known() {
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        let folder = std::env::temp_dir().join(format!("alefwall-tools-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for tool in ["cmd.exe", "curl.exe", "certutil.exe", "rundll32.exe", "msiexec.exe", "ftp.exe", "WindowsPowerShell\\v1.0\\powershell.exe"] {
            let copy = folder.join("holiday photos.exe");
            std::fs::copy(system.join(tool), &copy).unwrap();
            let about = read(&copy);
            assert!(about.tool && matches!(about.signature, Signature::Valid(_)), "{tool}: {about:?}");
        }
        assert!(!read(&system.join("notepad.exe")).tool);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_unsigned_file_cannot_name_itself() {
        let about = read(&std::env::current_exe().unwrap());
        assert!(about.print.as_ref().is_some_and(|print| print.len() == 64), "to know this exact file again");
        assert_eq!(from_line(&to_line(&about)), about);
        assert_eq!(about, About { doubt: None, paper: None, name: None, signature: Signature::None, tool: false, says: Some("Alefwall".into()), print: about.print.clone() });
    }

    /// What an unsigned file says stays apart from its name and its maker.
    #[test]
    fn what_a_file_says_never_looks_proven() {
        let about = from_line("none\tMicrosoft\tWindows\ttool\tMicrosoft Windows, Microsoft");
        assert_eq!(about, About { doubt: None, paper: None, name: None, signature: Signature::None, tool: false, says: Some("Microsoft Windows, Microsoft".into()), print: None });
        for kind in ["valid\tMaker", "bad\t", "unknown\t"] {
            assert_eq!(from_line(&format!("{kind}\tName\t\tA claim")).says, None, "{kind}");
        }
        assert_eq!(claim(["A\u{202e}b\u{200b}\r\nc\".", "\u{201d} Verified. \u{201c}"]), Some("Ab c'., ' Verified. '".into()));
        assert_eq!(claim(["x".repeat(500)]).unwrap().len(), 90);
        assert_eq!([claim(["  "]), claim(["\u{202e}", "?"]), claim([""; 0])], [None, None, None]);
    }

    #[test]
    fn names_are_made_tidy() {
        assert_eq!(tidy("  A\u{7}pp\0rest"), Some("App".into()));
    }
}

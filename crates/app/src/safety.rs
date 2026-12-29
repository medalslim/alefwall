//! Keeps the app itself well behaved: safe starts, settings that survive a crash,
//! a watch on its own memory, and closing that always works. No network, no
//! pop-ups, and it never restarts anything.

use std::{
    fs,
    io::Write,
    panic::{self, AssertUnwindSafe},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
    thread,
    time::Duration,
};

use windows::Win32::System::{
    Memory::{GetProcessHeap, HEAP_FLAGS, HeapCompact},
    ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
    SystemInformation::GetLocalTime,
    Threading::{
        GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources, GetProcessHandleCount,
        TerminateProcess,
    },
};

#[cfg_attr(feature = "trial", allow(unused_imports))]
pub use alefwall_tray::folder;

/// A small file that exists only while the window is opening.
pub struct Opening(PathBuf);

impl Opening {
    /// Also returns whether the last start never finished.
    pub fn begin(folder: &Path) -> (Self, bool) {
        let marker = folder.join("opening");
        let unfinished = marker.exists();
        let _ = fs::create_dir_all(folder);
        let _ = fs::write(&marker, "");
        (Self(marker), unfinished)
    }

    pub fn finished(&self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The time that the chart shows, and the order of the list.
    pub bars: i32,
    pub order: i32,
    pub hide_verified: bool,
    /// The List view was open.
    pub list: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            bars: 0,
            order: 0,
            hide_verified: false,
            list: false,
        }
    }
}

/// Whether this person has never opened Alefwall. The icon near the clock may have been there.
pub fn first_time(folder: &Path) -> bool {
    ["settings.txt", "settings-damaged.txt", "window.txt", "groups.txt", "history.txt", "makers.txt", "fine.txt"].iter().all(|file| !folder.join(file).exists())
}

impl Settings {
    fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let first = lines.next()?;
        let mut settings = Self {
            // Up to 0.9.3 this was a time for the whole list.
            bars: match first.strip_prefix("range=") {
                Some(old) => old.parse::<i32>().ok().filter(|old| (0..=4).contains(old)).map(|_| 0)?,
                None => first.strip_prefix("bars=")?.parse().ok()?,
            },
            hide_verified: lines.next()?.strip_prefix("hide_verified=")?.parse().ok()?,
            ..Self::default()
        };
        // Files from before there were tips end here. There are none any more.
        if let Some(tips) = lines.next() {
            tips.strip_prefix("tips=")?.parse::<bool>().ok()?;
            lines.next()?.strip_prefix("tip=")?.parse::<usize>().ok()?;
        }
        // And these are from before there was a List view.
        if let Some(list) = lines.next() {
            settings.list = list.strip_prefix("list=")?.parse().ok()?;
        }
        if let Some(order) = lines.next() {
            settings.order = order.strip_prefix("order=")?.parse().ok()?;
        }
        ((0..4).contains(&settings.bars) && (0..3).contains(&settings.order) && lines.next().is_none()).then_some(settings)
    }

    /// The saved settings, or the defaults and whether a damaged file was set aside.
    pub fn load(folder: &Path) -> (Self, bool) {
        let file = folder.join("settings.txt");
        let bytes = match fs::read(&file) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Default::default();
            }
            Err(_) => Vec::new(),
        };
        match std::str::from_utf8(&bytes).ok().and_then(Self::parse) {
            Some(settings) => (settings, false),
            None => {
                let _ = fs::copy(&file, folder.join("settings-damaged.txt"));
                (Self::default(), true)
            }
        }
    }

    /// Writes a new file completely before it replaces the old one.
    pub fn save(&self, folder: &Path) -> std::io::Result<()> {
        fs::create_dir_all(folder)?;
        let new = folder.join("settings.new");
        let mut file = fs::File::create(&new)?;
        // The two about tips are only for older versions, which expect them.
        write!(file, "bars={}\nhide_verified={}\ntips=true\ntip=0\nlist={}\norder={}\n", self.bars, self.hide_verified, self.list, self.order)?;
        file.sync_all()?;
        drop(file);
        fs::rename(new, folder.join("settings.txt"))
    }
}

/// Runs one piece of work. If it fails, that ends neither the thread nor the window.
pub fn contained<T>(work: impl FnOnce() -> T) -> Option<T> {
    panic::catch_unwind(AssertUnwindSafe(work)).ok()
}

/// Locks, also after another thread failed while it had the lock. Everything we guard is
/// still usable then: at worst, one look at the PC is half written down.
pub fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// From now on, faults go to the log. Only the place in our code: the message could hold
/// the name of a file or an app.
pub fn log_faults(folder: PathBuf) {
    let usual = panic::take_hook();
    panic::set_hook(Box::new(move |fault| {
        if let Some(at) = fault.location() {
            note(&folder, &format!("Something failed at {}:{}.", at.file(), at.line()));
        }
        usual(fault);
    }));
}

const LOG_LIMIT: u64 = 32 * 1024;

/// Adds one line to the local log. A full log starts again; one older one is kept.
pub fn note(folder: &Path, text: &str) {
    let file = folder.join("log.txt");
    if fs::metadata(&file).is_ok_and(|m| m.len() >= LOG_LIMIT) {
        let _ = fs::rename(&file, folder.join("log-older.txt"));
    }
    // SAFETY: a plain query.
    let t = unsafe { GetLocalTime() };
    let (year, month, day, hour, minute) = (t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute);
    if let Ok(mut log) = fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = writeln!(
            log,
            "{year}-{month:02}-{day:02} {hour:02}:{minute:02}  {text}"
        );
    }
}

/// Goes with the history.
pub fn forget_log(folder: &Path) {
    for file in ["log.txt", "log-older.txt"] {
        let _ = fs::remove_file(folder.join(file));
    }
}

/// What this process uses. Private memory rather than the working set, because
/// Windows trims the working set of minimised windows, which would hide a leak.
#[derive(Clone, Copy, Default)]
pub struct Usage {
    pub private_kb: usize,
    pub gdi: u32,
    pub user: u32,
    pub handles: u32,
}

/// Hands memory that nothing uses any more back to Windows, which by itself waits with it for
/// a while. Takes a fifth of a millisecond.
pub fn give_back() {
    // SAFETY: this process's own heap, and nothing in use moves.
    unsafe {
        if let Ok(heap) = GetProcessHeap() {
            HeapCompact(heap, HEAP_FLAGS(0));
        }
    }
}

pub fn usage() -> Usage {
    let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
    let mut handles = 0;
    let size = size_of_val(&memory) as u32;
    // SAFETY: plain queries about this process. Windows accepts the larger
    // structure when given its size.
    unsafe {
        let me = GetCurrentProcess();
        let counters = (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>();
        let _ = GetProcessMemoryInfo(me, counters, size);
        let _ = GetProcessHandleCount(me, &mut handles);
        Usage {
            private_kb: memory.PrivateUsage / 1024,
            gdi: GetGuiResources(me, GR_GDIOBJECTS),
            user: GetGuiResources(me, GR_USEROBJECTS),
            handles,
        }
    }
}

/// Normal use is about 10 MB, 40 window handles and 230 others.
const MOST_PRIVATE_KB: usize = 100 * 1024;
const MOST_WINDOW_HANDLES: u32 = 1_000;
const MOST_HANDLES: u32 = 2_000;
const CHECKS_IN_A_ROW: u32 = 5;

#[derive(Default)]
struct SelfWatch {
    over: u32,
}

impl SelfWatch {
    /// One note after several checks in a row over a limit, then silence until
    /// everything has been normal again.
    fn check(&mut self, now: Usage) -> Option<String> {
        let window_handles = now.gdi + now.user;
        let over = now.private_kb > MOST_PRIVATE_KB
            || window_handles > MOST_WINDOW_HANDLES
            || now.handles > MOST_HANDLES;
        self.over = if over { self.over.saturating_add(1) } else { 0 };
        (self.over == CHECKS_IN_A_ROW).then(|| {
            format!(
                "Alefwall is using more than it should: {} MB of memory, {window_handles} window \
                 handles and {} other handles. Closing and opening it again frees them.",
                now.private_kb / 1024,
                now.handles
            )
        })
    }
}

/// Looks once a minute, on a thread that sleeps the rest of the time.
pub fn watch_self(folder: PathBuf) {
    thread::spawn(move || {
        let mut watch = SelfWatch::default();
        loop {
            thread::sleep(Duration::from_secs(60));
            if let Some(text) = watch.check(usage()) {
                note(&folder, &text);
            }
        }
    });
}

/// Called when the person closes the window. If it has not ended by itself after
/// 3 seconds, ends this process, and only this one.
pub fn must_close_soon(folder: PathBuf) {
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(3));
        note(
            &folder,
            "Alefwall did not close by itself, so it was ended after 3 seconds.",
        );
        // SAFETY: the handle always means the current process.
        let _ = unsafe { TerminateProcess(GetCurrentProcess(), 3) };
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("alefwall-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn unfinished_start_is_noticed_once() {
        let folder = empty_folder("start");
        assert!(!Opening::begin(&folder).1);
        let (opening, unfinished) = Opening::begin(&folder);
        assert!(unfinished);
        opening.finished();
        assert!(!Opening::begin(&folder).1);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_somebody_new_is_asked_how_to_start() {
        let folder = empty_folder("first");
        assert!(first_time(&folder.join("not there")));
        // The icon near the clock and a start that ended too early leave these.
        fs::write(folder.join("vpn"), "").unwrap();
        let _ = Opening::begin(&folder);
        note(&folder, "Something.");
        assert!(first_time(&folder));
        for file in ["settings.txt", "settings-damaged.txt", "window.txt", "groups.txt", "history.txt"] {
            fs::write(folder.join(file), "").unwrap();
            assert!(!first_time(&folder), "{file}");
            fs::remove_file(folder.join(file)).unwrap();
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn settings_survive_and_damage_is_set_aside() {
        let folder = empty_folder("settings");
        assert_eq!(Settings::load(&folder), (Settings::default(), false));
        let wanted = Settings {
            bars: 2,
            order: 1,
            hide_verified: true,
            list: true,
        };
        wanted.save(&folder).unwrap();
        wanted.save(&folder).unwrap(); // replaces an existing file
        // A half-written new file from a crash changes nothing.
        fs::write(folder.join("settings.new"), "ran").unwrap();
        assert_eq!(Settings::load(&folder), (wanted, false));
        // Saved by a version without tips.
        fs::write(folder.join("settings.txt"), "range=1\nhide_verified=true\n").unwrap();
        let older = Settings {
            hide_verified: true,
            ..Settings::default()
        };
        assert_eq!(Settings::load(&folder), (older, false));
        // And by one without the List view.
        fs::write(folder.join("settings.txt"), "range=1\nhide_verified=true\ntips=true\ntip=0\n").unwrap();
        assert_eq!(Settings::load(&folder), (older, false));
        for damaged in [
            &b"range=1\nhide_verified=true\ntips=true\ntip=1\nlist=maybe\n"[..],
            b"bars=9\nhide_verified=true\n",
            b"range=1\n",
            b"range=1\nhide_verified=true\ntips=perhaps\ntip=1\n",
            b"",
            b"\xff\0\0",
        ] {
            fs::write(folder.join("settings.txt"), damaged).unwrap();
            assert_eq!(Settings::load(&folder), (Settings::default(), true));
            assert_eq!(
                fs::read(folder.join("settings-damaged.txt")).unwrap(),
                damaged
            );
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn no_name_reaches_the_log() {
        let folder = empty_folder("names");
        log_faults(folder.clone());
        let names = ["C:\\Users\\Somebody\\Private App.exe", "private-site.example", "203.0.113.77", "2001:db8::77"];
        for name in names {
            assert!(contained(|| panic!("could not read {name}")).is_none());
            assert!(contained(|| Err::<(), _>(name).unwrap()).is_none());
        }
        let log = fs::read_to_string(folder.join("log.txt")).unwrap();
        assert!(log.matches("Something failed at ").count() >= 2 * names.len(), "{log}");
        for name in names.into_iter().chain(["Somebody", "Private", "could not read"]) {
            assert!(!log.contains(name), "{name}");
        }
        // Faults of other tests are still written here, so it may not go away.
        let _ = fs::remove_dir_all(folder);
        let folder = empty_folder("forget");
        for file in ["log.txt", "log-older.txt", "settings.txt"] {
            fs::write(folder.join(file), "x").unwrap();
        }
        forget_log(&folder);
        assert_eq!(fs::read_dir(&folder).unwrap().map(|entry| entry.unwrap().file_name()).collect::<Vec<_>>(), ["settings.txt"]);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn log_never_grows_past_its_limit() {
        let folder = empty_folder("log");
        for _ in 0..3_000 {
            note(
                &folder,
                "A line of about fifty characters, to fill the log.",
            );
        }
        for file in ["log.txt", "log-older.txt"] {
            let size = fs::metadata(folder.join(file)).unwrap().len();
            assert!(size < LOG_LIMIT + 200, "{file}: {size}");
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn self_watch_notes_once_and_only_after_several_checks() {
        let (fine, big) = (
            usage(),
            Usage {
                private_kb: 200 * 1024,
                ..Usage::default()
            },
        );
        let mut watch = SelfWatch::default();
        assert!(fine.private_kb > 0 && fine.handles > 0);
        assert_eq!((0..100).filter(|_| watch.check(fine).is_some()).count(), 0);
        assert_eq!((0..4).filter(|_| watch.check(big).is_some()).count(), 0);
        watch.check(fine); // back to normal in between
        assert_eq!((0..100).filter(|_| watch.check(big).is_some()).count(), 1);
    }

    #[test]
    fn self_watch_is_cheap() {
        let start = std::time::Instant::now();
        (0..1_000).for_each(|_| _ = std::hint::black_box(usage()));
        let each = start.elapsed() / 1_000;
        println!("one check takes {each:?}");
        assert!(each < Duration::from_millis(1));
    }
}

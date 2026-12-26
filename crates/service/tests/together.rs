//! The service and those who talk to it, as real programs in a practice folder, with made-up
//! events and without administrator rights. This test's own program, copied there under the
//! window's name, plays the window. Needs the feature `trial`.
#![cfg(feature = "trial")]

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicU32, Ordering},
    thread::sleep,
    time::{Duration, Instant},
};

use alefwall_core::diary::Diary;
use alefwall_service::{
    CLIENTS, LIST_FILE, SERVICE_FILE,
    end::{End, owned},
    link::{Link, Trouble},
    who::{Team, fingerprint},
    wire::{LONGEST_QUESTION, Question},
};
use alefwall_watch::kept::local_minute;
use windows::{
    Win32::{
        Storage::FileSystem::{CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE, FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA, FILE_GENERIC_READ, OPEN_EXISTING, PIPE_ACCESS_DUPLEX},
        System::Pipes::{CreateNamedPipeW, PIPE_READMODE_MESSAGE, PIPE_TYPE_MESSAGE},
    },
    core::HSTRING,
};

const SOON: Duration = Duration::from_secs(8);

/// A practice folder with our programs and a list of their fingerprints.
struct Practice {
    folder: PathBuf,
    pipe: String,
    service: Option<Child>,
}

impl Practice {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("alefwall-practice-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let folder = env::temp_dir().join(&name);
        fs::create_dir_all(&folder).unwrap();
        let folder = PathBuf::from(folder.canonicalize().unwrap().to_str().unwrap().trim_start_matches("\\\\?\\"));
        fs::copy(env!("CARGO_BIN_EXE_alefwall-service"), folder.join(SERVICE_FILE)).unwrap();
        CLIENTS.iter().for_each(|file| _ = fs::copy(env::current_exe().unwrap(), folder.join(file)).unwrap());
        let practice = Self { folder, pipe: name, service: None };
        practice.list();
        practice
    }

    fn list(&self) {
        let line = |file: &&str| format!("{} *{file}\n", fingerprint(&self.folder.join(file)).unwrap());
        fs::write(self.folder.join(LIST_FILE), [SERVICE_FILE].iter().chain(&CLIENTS).map(line).collect::<String>()).unwrap();
    }

    fn start(&mut self, how: &str) {
        let mut command = Command::new(self.folder.join(SERVICE_FILE));
        command.args(["--practice".as_ref(), self.folder.as_os_str(), self.pipe.as_ref()]).env("ALEFWALL_SERVICE_TEST", how);
        self.service = Some(command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
        let begin = Instant::now();
        while !there(&self.pipe) {
            assert!(begin.elapsed() < SOON, "it did not begin");
            sleep(Duration::from_millis(30));
        }
    }

    /// Closes its input, as if Windows told it to stop.
    fn stop(&mut self) -> Option<i32> {
        let mut service = self.service.take()?;
        drop(service.stdin.take());
        let begin = Instant::now();
        while begin.elapsed() < SOON {
            if let Some(code) = service.try_wait().unwrap() {
                return code.code();
            }
            sleep(Duration::from_millis(30));
        }
        service.kill().unwrap();
        None
    }

    fn kill(&mut self) {
        let mut service = self.service.take().unwrap();
        service.kill().unwrap();
        service.wait().unwrap();
    }

    /// Has the copy with this name play one part. Its own checks decide.
    fn play(&self, file: &str, part: &str) -> bool {
        self.command(file, part).status().unwrap().success()
    }

    fn command(&self, file: &str, part: &str) -> Command {
        let mut command = Command::new(self.folder.join(file));
        command.args(["--exact", "play", "--nocapture"]).env("ALEFWALL_PLAY", part).env("ALEFWALL_PIPE", &self.pipe).env("ALEFWALL_FOLDER", &self.folder);
        command
    }

    fn history(&self) -> PathBuf {
        let people = self.folder.join("data").join("people");
        fs::read_dir(people).unwrap().next().unwrap().unwrap().path().join("history.txt")
    }
}

impl Drop for Practice {
    fn drop(&mut self) {
        let _ = self.stop();
        // Its files may take a moment to be let go.
        for _ in 0..20 {
            if fs::remove_dir_all(&self.folder).is_ok() {
                break;
            }
            sleep(Duration::from_millis(100));
        }
    }
}

fn there(pipe: &str) -> bool {
    fs::read_dir("\\\\.\\pipe\\").unwrap().flatten().any(|entry| entry.file_name() == pipe)
}

fn team(folder: &Path, pipe: &str) -> Team {
    Team::practice(folder.into(), format!(r"\\.\pipe\{pipe}"))
}

/// The bare pipe, without any of our checks.
fn raw(pipe: &str) -> End {
    let access = FILE_GENERIC_READ.0 | FILE_WRITE_DATA.0 | FILE_WRITE_ATTRIBUTES.0;
    let name = HSTRING::from(format!(r"\\.\pipe\{pipe}"));
    // SAFETY: plain call.
    let pipe = unsafe { CreateFileW(&name, access, FILE_SHARE_NONE, None, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, None) }.unwrap();
    End::new(owned(pipe).unwrap()).unwrap()
}

/// Whether it answers this message.
fn answers(end: &End, message: &[u8]) -> bool {
    end.send(message, SOON).is_ok() && end.receive(1 << 20, SOON).is_ok()
}

/// Not a test of its own: what the copies with our programs' names do.
#[test]
fn play() {
    let Ok(part) = env::var("ALEFWALL_PLAY") else { return };
    let (pipe, folder) = (env::var("ALEFWALL_PIPE").unwrap(), PathBuf::from(env::var_os("ALEFWALL_FOLDER").unwrap()));
    let open = || Link::open(&team(&folder, &pipe));
    match part.as_str() {
        "status only" => {
            assert!(open().unwrap().status().is_ok());
            for more in [Question::News, Question::Save, Question::Keep(8), Question::Accept("a".into()), Question::Delete, Question::Brought, Question::Links((0, 0))] {
                let end = raw(&pipe);
                assert!(answers(&end, &Question::Status.write()) && !answers(&end, &more.write()), "{more:?}");
            }
        }
        "talk" | "drops" | "denied" => {
            let mut link = open().unwrap();
            assert!(link.done(&Question::Save).unwrap());
            sleep(Duration::from_millis(2_600));
            let status = link.status().unwrap();
            assert_eq!((status.events, status.missed, status.saves), (part != "denied", part == "drops", true));
            let news = link.news().unwrap();
            assert_eq!((news.counting, news.missed), (part != "denied", part == "drops"));
            if part == "denied" {
                assert!(news.programs.iter().all(|program| program.amount == Default::default()), "never made-up zeros");
                return;
            }
            let program = &news.programs[0];
            assert!(news.seconds >= 2 && program.opened >= 2 && program.amount.down == u64::from(program.opened) * 3_000);
            assert_eq!(Path::new(&program.path), folder.join(SERVICE_FILE));
            assert!(link.done(&Question::Save).unwrap());
        }
        "bring" => {
            let mut old = Diary::default();
            for back in (0..300).rev() {
                let then = local_minute() - back * 1440;
                old.open(then, true);
                (0..400).for_each(|app| _ = old.mark(&format!("app {app}"), &format!("C:\\{app}.exe"), "App", then - app));
                old.count("app 7", then, 3, 4);
            }
            old.trim(local_minute(), alefwall_core::diary::MOST_BYTES);
            let mut link = open().unwrap();
            assert!(!link.status().unwrap().brought);
            assert!(link.bring(old.text().as_bytes(), &old.packed()).unwrap());
            assert!(link.status().unwrap().brought);
            assert!(!link.bring(old.text().as_bytes(), &old.packed()).unwrap(), "only once");
        }
        "delete" => {
            let mut link = open().unwrap();
            assert!(link.done(&Question::Delete).unwrap() && link.status().unwrap().brought);
        }
        "nonsense" => {
            let whole = Question::Status.write();
            for bad in [&b"x"[..], b"", b"ALQ1", b"ALQ1\x09", &[&whole[..], &[0]].concat(), &vec![b'A'; LONGEST_QUESTION + 1], &vec![0; 1 << 20]] {
                let end = raw(&pipe);
                let begin = Instant::now();
                assert!(!answers(&end, bad), "{} bytes", bad.len());
                assert!(begin.elapsed() < SOON);
                // The same after a right one.
                let end = raw(&pipe);
                assert!(answers(&end, &whole) && !answers(&end, bad), "{} bytes", bad.len());
            }
            // Silence is no right to stay.
            let end = raw(&pipe);
            assert_eq!(end.receive(9, Duration::from_secs(4)), Err(alefwall_service::end::Fault::Broken));
            assert!(open().unwrap().status().is_ok(), "it still answers");
        }
        "often" => {
            let mut link = open().unwrap();
            let count = (0..2_000).take_while(|_| link.news().is_ok()).count();
            assert!((60..200).contains(&count), "{count}");
            let mut many: Vec<_> = (0..4).map(|_| open().unwrap()).collect();
            many.iter_mut().for_each(|link| _ = link.status().unwrap());
            assert!(open().and_then(|mut link| link.status()).is_err(), "a fifth of the same person");
            many.pop();
            sleep(Duration::from_millis(300));
            assert!(open().unwrap().status().is_ok());
        }
        "turned away" => assert_eq!(open().and_then(|mut link| link.status()).err(), Some(Trouble::Away)),
        "fake service" => assert_eq!(open().err(), Some(Trouble::Stranger)),
        other => panic!("{other}"),
    }
}

#[test]
fn the_icon_only_learns_how_the_service_is() {
    let mut practice = Practice::new();
    practice.start("");
    assert!(practice.play(CLIENTS[1], "status only"));
}

#[test]
fn the_window_gets_its_numbers_and_the_history_is_kept() {
    let mut practice = Practice::new();
    practice.start("");
    assert!(practice.play(CLIENTS[0], "talk"));
    assert_eq!(practice.stop(), Some(0));
    let (diary, damaged) = Diary::load(&practice.history());
    let apps: Vec<_> = diary.apps().map(|(_, page)| page.name.clone()).collect();
    assert_eq!((apps, damaged), (vec!["alefwall-service".into()], false));
}

#[test]
fn dropped_and_missing_events_are_told() {
    for how in ["drops", "denied"] {
        let mut practice = Practice::new();
        practice.start(how);
        assert!(practice.play(CLIENTS[0], how), "{how}");
    }
}

#[test]
fn a_stranger_gets_no_answer() {
    let mut practice = Practice::new();
    practice.start("");
    // This very test, which lies elsewhere.
    let mut link = Link::open(&team(&practice.folder, &practice.pipe)).unwrap();
    assert_eq!(link.status(), Err(Trouble::Away));
    // The right folder with another name, and the right name with one byte more.
    fs::copy(env::current_exe().unwrap(), practice.folder.join("other.exe")).unwrap();
    assert!(practice.play("other.exe", "turned away"));
    let mut changed = fs::read(env::current_exe().unwrap()).unwrap();
    changed.push(0);
    fs::write(practice.folder.join(CLIENTS[0]), changed).unwrap();
    assert!(practice.play(CLIENTS[0], "turned away"));
    assert!(practice.play(CLIENTS[1], "status only"), "the other one is as it was");
}

#[test]
fn a_fake_service_is_recognised() {
    let mut practice = Practice::new();
    // Somebody was faster and has the name. The window looks who it is.
    let name = HSTRING::from(format!(r"\\.\pipe\{}", practice.pipe));
    // SAFETY: plain call.
    let fake = owned(unsafe { CreateNamedPipeW(&name, PIPE_ACCESS_DUPLEX, PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE, 4, 999, 999, 0, None) }).unwrap();
    assert!(practice.play(CLIENTS[0], "fake service"));
    drop(fake);
    // The real place, but not the tested file.
    let service = practice.folder.join(SERVICE_FILE);
    let mut changed = fs::read(&service).unwrap();
    changed.push(0);
    fs::write(&service, changed).unwrap();
    practice.start("");
    assert!(practice.play(CLIENTS[0], "fake service"));
}

#[test]
fn damaged_and_oversized_messages_end_only_that_talk() {
    let mut practice = Practice::new();
    practice.start("");
    assert!(practice.play(CLIENTS[0], "nonsense"));
    assert_eq!(practice.stop(), Some(0));
}

#[test]
fn asking_too_often_or_with_too_many_ends_it() {
    let mut practice = Practice::new();
    practice.start("");
    assert!(practice.play(CLIENTS[0], "often"));
}

#[test]
fn the_old_history_comes_over_and_stays_deleted() {
    let mut practice = Practice::new();
    practice.start("");
    assert!(practice.play(CLIENTS[0], "bring"));
    let (diary, _) = Diary::load(&practice.history());
    assert!(diary.apps().count() >= 400);
    assert!(diary.sums("app 7", local_minute(), 300, 1).iter().filter(|day| day.sent == 3).count() >= 299);
    assert!(practice.play(CLIENTS[0], "delete"));
    assert_eq!(practice.stop(), Some(0));
    assert!(Diary::load(&practice.history()).0.page("app 7").is_none());
}

#[test]
fn a_killed_service_comes_back_with_its_history() {
    let mut practice = Practice::new();
    practice.start("");
    assert!(practice.play(CLIENTS[0], "talk"));
    practice.kill();
    assert!(!there(&practice.pipe));
    practice.start("");
    assert!(practice.play(CLIENTS[0], "talk"));
    practice.kill();
    assert_eq!(Diary::load(&practice.history()).0.apps().count(), 1);
    // Somebody changed the file in the meantime: it is set aside, and a new one begins.
    let file = practice.history();
    fs::write(&file, "not a history").unwrap();
    practice.start("");
    assert!(practice.play(CLIENTS[0], "talk"));
    assert_eq!(practice.stop(), Some(0));
    assert_eq!(fs::read_to_string(file.with_extension("damaged")).unwrap(), "not a history");
    assert_eq!(Diary::load(&file).0.apps().count(), 1);
}

#[test]
fn a_fault_ends_the_whole_service() {
    let mut practice = Practice::new();
    practice.start("crash");
    let begin = Instant::now();
    let mut service = practice.service.take().unwrap();
    while begin.elapsed() < SOON {
        if let Some(code) = service.try_wait().unwrap() {
            // Not 0, so Windows counts it as a crash and starts the service again.
            assert_eq!(code.code(), Some(70));
            return;
        }
        sleep(Duration::from_millis(50));
    }
    service.kill().unwrap();
    panic!("it went on");
}

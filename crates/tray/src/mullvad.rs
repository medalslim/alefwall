//! Mullvad's own command-line tool, asked for what the network cards can't tell: whether its
//! kill switch is stopping everything, and which apps it leaves out. Only `status` and
//! `split-tunnel get` are ever used, which change nothing.

use std::{
    io::Read,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{RecvTimeoutError, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

use alefwall_core::programs::small;
use alefwall_watch::apps::program_files;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

use crate::vpn::Vpn;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub vpn: Vpn,
    /// Which programs it lets go around the VPN. None if it didn't say.
    pub split: Option<Split>,
}

/// Its split tunneling: the programs on its list skip the VPN while it is on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Split {
    pub on: bool,
    pub apps: Vec<String>,
}

impl Split {
    pub fn has(&self, path: &str) -> bool {
        let path = small(path);
        self.apps.iter().any(|app| small(app) == path)
    }
}

/// How long it may stay "connecting" before that counts as blocking.
const PATIENCE: Duration = Duration::from_secs(15);

pub fn tool() -> Option<PathBuf> {
    let tool = program_files()?.join("Mullvad VPN/resources/mullvad.exe");
    tool.is_file().then_some(tool)
}

/// Its window, for a button that opens it.
pub fn app() -> Option<PathBuf> {
    let app = program_files()?.join("Mullvad VPN/Mullvad VPN.exe");
    (tool().is_some() && app.is_file()).then_some(app)
}

/// Runs one of the two questions, without a window and for four seconds at most.
fn ask(question: &[&str]) -> Option<String> {
    let mut child = Command::new(tool()?)
        .args(question)
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let answer = thread::spawn(move || {
        let mut text = String::new();
        out.by_ref().take(256 * 1024).read_to_string(&mut text).ok().map(|_| text)
    });
    let end = Instant::now() + Duration::from_secs(4);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return answer.join().ok()?.filter(|_| status.success()),
            Ok(None) if Instant::now() < end => thread::sleep(Duration::from_millis(15)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// The first text with this name in Mullvad's answer.
fn field<'a>(json: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = json.split_once(&format!("\"{name}\""))?;
    let rest = rest.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    rest.split('"').next()
}

fn read_status(json: &str) -> Vpn {
    let locked = json.replace(' ', "").contains("\"locked_down\":true");
    match field(json, "state") {
        Some("connected") => Vpn::On,
        Some("connecting" | "disconnecting") => Vpn::Connecting,
        Some("error") => Vpn::Blocking,
        Some("disconnected") if locked => Vpn::Blocking,
        Some("disconnected") => Vpn::Off,
        _ => Vpn::Unknown,
    }
}

/// None if it isn't the answer to `split-tunnel get`.
pub fn read_split(text: &str) -> Option<Split> {
    let state = |line: &str| match line.to_lowercase().replace(' ', "").rsplit_once("state:")?.1 {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    };
    let paths = text.lines().map(str::trim).filter(|line| line.get(1..3) == Some(":\\"));
    Some(Split { on: text.lines().find_map(state)?, apps: paths.map(String::from).collect() })
}

/// Keeps the newest answer. The questions run on their own thread.
pub struct Mullvad {
    newest: Arc<Mutex<Status>>,
    wake: Sender<()>,
}

fn ask_all() -> Status {
    let mut status = Status { vpn: Vpn::Missing, ..Status::default() };
    if tool().is_some() {
        status.vpn = ask(&["status", "--json"]).map_or_else(Default::default, |json| read_status(&json));
        status.split = ask(&["split-tunnel", "get"]).and_then(|text| read_split(&text));
    }
    status
}

impl Mullvad {
    pub fn new(watched: fn() -> bool) -> Self {
        let first = if tool().is_some() { Vpn::Unknown } else { Vpn::Missing };
        let newest = Arc::new(Mutex::new(Status { vpn: first, ..Status::default() }));
        let (wake, woken) = channel();
        let mine = newest.clone();
        let look = move || {
            let mut waiting_since = None;
            loop {
                let mut status = ask_all();
                if status.vpn == Vpn::Connecting {
                    let since = *waiting_since.get_or_insert_with(Instant::now);
                    if since.elapsed() >= PATIENCE {
                        status.vpn = Vpn::Blocking;
                    }
                } else {
                    waiting_since = None;
                }
                let next = match status.vpn {
                    Vpn::Connecting => 5,
                    _ if !watched() => 300,
                    Vpn::On | Vpn::Missing => 60,
                    Vpn::Blocking => 5,
                    Vpn::Off | Vpn::Unknown | Vpn::Part => 20,
                };
                *mine.lock().unwrap_or_else(PoisonError::into_inner) = status;
                if woken.recv_timeout(Duration::from_secs(next)) == Err(RecvTimeoutError::Disconnected) {
                    return;
                }
                // Several changes at once need one answer, once it has settled.
                thread::sleep(Duration::from_millis(400));
                while woken.try_recv().is_ok() {}
            }
        };
        let _ = thread::Builder::new().name("mullvad".into()).stack_size(256 * 1024).spawn(look);
        Self { newest, wake }
    }

    pub fn newest(&self) -> Status {
        self.newest.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// A network connection came or went, so ask again now.
    pub fn something_changed(&self) {
        let _ = self.wake.send(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_state() {
        let state = read_status;
        let on = "{\n \"state\": \"connected\",\n \"details\": {\"endpoint\": {\"tunnel_interface\": \"Mullvad\"}}}";
        assert_eq!(state(on), Vpn::On);
        assert_eq!(state("{\"state\":\"connecting\",\"details\":null}"), Vpn::Connecting);
        assert_eq!(state("{\"state\":\"error\"}"), Vpn::Blocking);
        assert_eq!(state("{\"state\":\"disconnected\",\"details\":{\"locked_down\": true}}"), Vpn::Blocking);
        assert_eq!(state("{\"state\":\"disconnected\",\"details\":{\"locked_down\":false}}"), Vpn::Off);
        for odd in ["", "{}", "{\"state\": 5}", "{\"state\":\"new thing\"}"] {
            assert_eq!(state(odd), Vpn::Unknown);
        }
    }

    #[test]
    fn reads_the_list_and_whether_it_is_on() {
        let list = |state| read_split(&format!("Split tunneling state: {state}\nExcluded applications:\n    C:\\Games\\A b.exe\nother\n"));
        for on in [true, false] {
            let split = list(if on { "on" } else { "off" }).unwrap();
            assert_eq!(split, Split { on, apps: vec!["C:\\Games\\A b.exe".into()] });
            assert!(split.has("c:\\games\\a B.exe") && !split.has("c:\\games\\b.exe"));
        }
        for odd in ["", "ä:\\", "C:\\a.exe"] {
            assert_eq!(read_split(odd), None);
        }
        assert_eq!(list("maybe"), None);
    }

    /// The rule for this file, checked on its own text.
    #[test]
    fn only_asks_harmless_questions() {
        let code = include_str!("mullvad.rs").split("#[cfg(test)]").next().unwrap();
        assert_eq!(code.matches("ask(&[").count(), 2);
        assert!(code.contains("ask(&[\"status\", \"--json\"])") && code.contains("ask(&[\"split-tunnel\", \"get\"])"));
        assert_eq!(code.matches("Command::new").count(), 1);
    }
}

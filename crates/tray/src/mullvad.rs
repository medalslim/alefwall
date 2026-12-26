//! Asks Mullvad how it is doing, with its own command-line tool. Only `status` and
//! `split-tunnel get` are ever used, which change nothing.

use std::{
    env,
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

use windows::Win32::System::Threading::CREATE_NO_WINDOW;

/// The VPN's state, read from Mullvad and never changed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Vpn {
    Missing,
    /// Installed, but it did not answer.
    #[default]
    Unknown,
    Off,
    Connecting,
    /// Mullvad stops all traffic until it is connected again.
    Blocking,
    On,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub vpn: Vpn,
    /// The name of its network card.
    pub tunnel: String,
    /// Programs that Mullvad lets go around the VPN, in small letters.
    pub skipping: Vec<String>,
}

/// How long it may stay "connecting" before that counts as blocking.
const PATIENCE: Duration = Duration::from_secs(15);

fn tool() -> Option<PathBuf> {
    let tool = PathBuf::from(env::var_os("ProgramFiles")?).join("Mullvad VPN/resources/mullvad.exe");
    tool.is_file().then_some(tool)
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

fn read_status(json: &str) -> (Vpn, String) {
    let locked = json.replace(' ', "").contains("\"locked_down\":true");
    let vpn = match field(json, "state") {
        Some("connected") => Vpn::On,
        Some("connecting" | "disconnecting") => Vpn::Connecting,
        Some("error") => Vpn::Blocking,
        Some("disconnected") if locked => Vpn::Blocking,
        Some("disconnected") => Vpn::Off,
        _ => Vpn::Unknown,
    };
    (vpn, field(json, "tunnel_interface").unwrap_or_default().into())
}

fn read_skipping(text: &str) -> Vec<String> {
    let on = text.lines().any(|line| line.to_lowercase().replace(' ', "").ends_with("state:on"));
    let paths = text.lines().map(str::trim).filter(|line| line.get(1..3) == Some(":\\"));
    if on { paths.map(str::to_lowercase).collect() } else { Vec::new() }
}

/// Keeps the newest answer. The questions run on their own thread.
pub struct Mullvad {
    newest: Arc<Mutex<Status>>,
    wake: Sender<()>,
}

fn ask_all() -> Status {
    let mut status = Status { vpn: Vpn::Missing, ..Status::default() };
    if tool().is_some() {
        (status.vpn, status.tunnel) = ask(&["status", "--json"]).map_or_else(Default::default, |json| read_status(&json));
        status.skipping = ask(&["split-tunnel", "get"]).map_or_else(Vec::new, |text| read_skipping(&text));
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
                    Vpn::Off | Vpn::Unknown => 20,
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
        let state = |json| read_status(json).0;
        let on = "{\n \"state\": \"connected\",\n \"details\": {\"endpoint\": {\"tunnel_interface\": \"Mullvad\"}}}";
        assert_eq!(read_status(on), (Vpn::On, "Mullvad".into()));
        assert_eq!(state("{\"state\":\"connecting\",\"details\":null}"), Vpn::Connecting);
        assert_eq!(state("{\"state\":\"error\"}"), Vpn::Blocking);
        assert_eq!(state("{\"state\":\"disconnected\",\"details\":{\"locked_down\": true}}"), Vpn::Blocking);
        assert_eq!(state("{\"state\":\"disconnected\",\"details\":{\"locked_down\":false}}"), Vpn::Off);
        for odd in ["", "{}", "{\"state\": 5}", "{\"state\":\"new thing\"}"] {
            assert_eq!(state(odd), Vpn::Unknown);
        }
    }

    #[test]
    fn reads_the_list_only_when_it_is_on() {
        let list = |state| format!("Split tunneling state: {state}\nExcluded applications:\n    C:\\Games\\A b.exe\nother\n");
        assert_eq!(read_skipping(&list("on")), ["c:\\games\\a b.exe"]);
        assert!(read_skipping(&list("off")).is_empty());
        assert!(read_skipping("ä:\\").is_empty());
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

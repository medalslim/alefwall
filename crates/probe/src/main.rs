//! Only for tests with real filters, and never part of a release. As itself it is the harmless
//! program that gets blocked: it opens a connection, sends nothing and closes it again. With
//! `open` it keeps a few open, and asks for the time and for an empty page on them. Under
//! the tray icon's name it gives the guard the same orders that the icon does.
//! Exit codes: 0 online or done, 1 no answer, 2 wrong option, 3 stopped by a filter.

#[cfg(feature = "real-check")]
mod real;

use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream, UdpSocket},
    process::ExitCode,
    thread,
    time::{Duration, Instant},
};

use alefwall_guard::{
    link::{Link, team},
    wire::{App, Big, Order, Reply},
};
use alefwall_recovery::{Engine, Kind, OUR_PROVIDER};
use alefwall_rules::{File, Mode};
use alefwall_service::{fence, home};

/// Public name servers that everybody may ask, of two companies.
const OUTSIDE: [&str; 2] = ["1.1.1.1:443", "9.9.9.9:443"];
/// Windows' number for "a filter said no".
const FORBIDDEN: i32 = 10013;
const NAME: &str = "Alefwall test program";
const PATIENCE: Duration = Duration::from_secs(4);

#[derive(Debug, PartialEq)]
enum Went {
    Online,
    Stopped,
    NoAnswer,
}

fn all(tries: impl IntoIterator<Item = Result<(), std::io::Error>>) -> Went {
    let mut went = Went::NoAnswer;
    for one in tries {
        match one {
            Ok(()) => return Went::Online,
            Err(e) if e.raw_os_error() == Some(FORBIDDEN) => went = Went::Stopped,
            Err(_) => {}
        }
    }
    went
}

fn connect(to: &str) -> Result<(), std::io::Error> {
    TcpStream::connect_timeout(&to.parse::<SocketAddr>().expect("written above"), PATIENCE).map(drop)
}

/// Public servers for web pages and for the time. Whatever blocks UDP blocks HTTP/3 too.
const PAGES: [&str; 2] = ["1.1.1.1:80", "[2606:4700:4700::1111]:80"];
const CLOCKS: [&str; 2] = ["162.159.200.1:123", "[2606:4700:f1::1]:123"];
/// No answer for so long at the end means that it was stopped.
const SILENT: Duration = Duration::from_secs(8);

/// One connection: sends something, and says whether an answer came.
type Asking = Box<dyn FnMut() -> bool + Send>;

fn page(to: &str) -> Option<Asking> {
    let mut on = TcpStream::connect_timeout(&to.parse().ok()?, PATIENCE).ok()?;
    on.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let ask = b"HEAD / HTTP/1.1\r\nHost: 1.1.1.1\r\nConnection: keep-alive\r\n\r\n";
    Some(Box::new(move || on.write_all(ask).is_ok() && on.read(&mut [0; 4096]).is_ok_and(|bytes| bytes > 0)))
}

fn clock(to: &str) -> Option<Asking> {
    let on = UdpSocket::bind(if to.starts_with('[') { "[::]:0" } else { "0.0.0.0:0" }).ok()?;
    on.connect(to).ok()?;
    on.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut ask = [0; 48];
    ask[0] = 0x1b;
    Some(Box::new(move || on.send(&ask).is_ok() && on.recv(&mut [0; 128]).is_ok()))
}

/// Uses a connection for so long. An idle one is used at the start and near the end only.
fn watch(open: Option<Asking>, idle: bool, whole: Duration) -> &'static str {
    let Some(mut ask) = open else { return "none" };
    if !ask() {
        return "none";
    }
    let (since, mut last) = (Instant::now(), Instant::now());
    while since.elapsed() < whole {
        thread::sleep(Duration::from_secs(1));
        if (!idle || since.elapsed() + SILENT / 2 > whole) && ask() {
            last = Instant::now();
        }
    }
    if last.elapsed() < SILENT { "went-on" } else { "stopped" }
}

/// Connections that are open before the block comes: busy and idle, old and new addresses.
fn open(seconds: u64) -> ExitCode {
    let whole = Duration::from_secs(seconds);
    let mut all = Vec::new();
    for (at, version) in ["4", "6"].iter().enumerate() {
        all.push((format!("page{version}"), thread::spawn(move || watch(page(PAGES[at]), false, whole))));
        all.push((format!("idle{version}"), thread::spawn(move || watch(page(PAGES[at]), true, whole))));
        all.push((format!("clock{version}"), thread::spawn(move || watch(clock(CLOCKS[at]), false, whole))));
    }
    let said: Vec<_> = all.into_iter().map(|(name, one)| format!("{name}={}", one.join().unwrap_or("none"))).collect();
    println!("{}", said.join(" "));
    ExitCode::SUCCESS
}

/// What the guard says was stopped lately.
fn tried() -> ExitCode {
    match team().ok_or(()).and_then(|team| Link::open(&team).and_then(|mut link| link.ask(&Order::Stopped)).map_err(drop)) {
        Ok(Reply::Stopped(all)) => all.iter().for_each(|one| println!("{} {}", one.name, one.times)),
        _ => return ExitCode::from(1),
    }
    ExitCode::SUCCESS
}

fn order(order: &Order) -> ExitCode {
    let Some(team) = team() else { return ExitCode::from(1) };
    match Link::open(&team).and_then(|mut link| link.ask(order)) {
        Ok(Reply::Status(status)) => println!("{:?} {:?} {} {:?}", status.state, status.mode, status.blocks, status.notice),
        Ok(Reply::Done) => println!("done"),
        Ok(Reply::Number { number, .. }) => println!("{number}"),
        other => {
            println!("{other:?}");
            return ExitCode::from(1);
        }
    }
    ExitCode::SUCCESS
}

/// Everything in Windows' filtering that is not ours, one in each line, to compare later.
fn others() -> ExitCode {
    match Engine::open().and_then(|engine| engine.list_all()) {
        Ok(all) => {
            for object in all.iter().filter(|object| object.provider != Some(OUR_PROVIDER)) {
                println!("{:?}\t{:?}\t{:?}\t{}", object.kind, object.key, object.provider, object.name.replace(['\r', '\n', '\t'], " "));
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}

/// Whether a list of rights lets in Windows itself, administrators and one service, and nobody else.
fn is_locked(rights: &str) -> bool {
    let who: Vec<_> = rights.split('(').skip(1).filter_map(|one| one.trim_end().strip_suffix(')')).map(|one| one.rsplit(';').next().unwrap_or_default()).collect();
    rights.starts_with("O:SYD:P") && who.len() == 3 && who.iter().all(|who| ["SY", "BA"].contains(who) || who.starts_with("S-1-5-80-"))
        && ["SY", "BA"].iter().all(|must| who.contains(must)) && rights.matches("(A;").count() == 3
}

/// The numbers of our filters, or an attempt to delete those. The first is for administrators.
fn keys(delete: &[&str]) -> ExitCode {
    let engine = match Engine::open() {
        Ok(engine) => engine,
        Err(e) => {
            println!("{}", e.code);
            return ExitCode::from(1);
        }
    };
    if !delete.is_empty() {
        let said: Vec<_> = delete.iter().map(|key| u128::from_str_radix(key, 16).map_or(0, |key| engine.delete_filter(key)).to_string()).collect();
        println!("{}", said.join(" "));
        return ExitCode::SUCCESS;
    }
    match engine.list_all() {
        Ok(all) => {
            let mut keys: Vec<_> = all.iter().filter(|object| object.provider == Some(OUR_PROVIDER) && object.kind == Kind::Filter).map(|object| format!("{:032x}", object.key.to_u128())).collect();
            keys.sort();
            println!("{}", keys.join(" "));
            ExitCode::SUCCESS
        }
        Err(e) => {
            println!("{}", e.code);
            ExitCode::from(1)
        }
    }
}

/// Who may touch what is ours in Windows, as Windows itself says.
fn locks() -> ExitCode {
    let asked = Engine::open().and_then(|engine| {
        let all = engine.list_all()?;
        all.iter().filter(|object| object.provider == Some(OUR_PROVIDER)).map(|object| engine.rights(object)).collect::<Result<Vec<_>, _>>()
    });
    match asked {
        Ok(all) => {
            let open: Vec<_> = all.iter().filter(|rights| !is_locked(rights)).collect();
            println!("{} locked, {} open {}", all.len() - open.len(), open.len(), open.first().map_or("", |rights| rights));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}

/// Whether adding the guard would leave the folder with the histories as it is.
fn root() -> ExitCode {
    println!("{}", match home::root() {
        Some(root) if !root.exists() => "missing",
        Some(root) if fence::is_ours(&root) => "ours",
        _ => "not ours",
    });
    ExitCode::SUCCESS
}

/// An order about one program.
fn about(path: &str, make: impl FnOnce(File) -> Order) -> ExitCode {
    File::new(path).map_or(ExitCode::from(2), |file| order(&make(file)))
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["try"] => {
            let went = all(OUTSIDE.map(connect));
            println!("{went:?}");
            ExitCode::from(match went { Went::Online => 0, Went::Stopped => 3, Went::NoAnswer => 1 })
        }
        ["open", seconds] => seconds.parse().map_or(ExitCode::from(2), open),
        ["tried"] => tried(),
        // Its file may be renamed while it waits.
        ["late", seconds] => {
            thread::sleep(Duration::from_secs(seconds.parse().unwrap_or(1)));
            println!("{:?}", all(OUTSIDE.map(connect)));
            ExitCode::SUCCESS
        }
        ["others"] => others(),
        ["locks"] => locks(),
        ["keys"] => keys(&[]),
        ["delete", ref keys @ ..] if !keys.is_empty() => self::keys(keys),
        #[cfg(feature = "real-check")]
        ["service", ref words @ ..] => ExitCode::from(u8::from(!real::dispatch(words))),
        ["status"] => order(&Order::Status),
        ["root"] => root(),
        ["block", path] => about(path, |file| Order::Block { apps: vec![App { name: NAME.into(), file }], sure: false }),
        ["forget", path] => about(path, |file| Order::Forget { file }),
        ["unblock", path] => about(path, |file| Order::Propose(Big::Unblock { apps: vec![App { name: NAME.into(), file }] })),
        ["ask-first"] => order(&Order::TurnOn { mode: Mode::AskFirst }),
        // The tests know that all is well, or the guard would turn itself off after a minute.
        ["on"] => {
            let done = order(&Order::TurnOn { mode: Mode::BlockChosen });
            let _ = team().map(|team| Link::open(&team).and_then(|mut link| link.ask(&Order::Confirm)));
            done
        }
        ["pause"] => order(&Order::Propose(Big::Pause)),
        ["resume"] => order(&Order::Resume),
        _ => ExitCode::from(2),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_counts_as_stopped_only_after_it_worked() {
        let whole = Duration::from_millis(10);
        assert_eq!(watch(None, false, whole), "none");
        assert_eq!(watch(Some(Box::new(|| false)), false, whole), "none");
        assert_eq!(watch(Some(Box::new(|| true)), true, whole), "went-on");
    }

    #[test]
    fn a_lock_lets_in_nobody_else() {
        let three = "(A;;0xf07ff;;;SY)(A;;0xf07ff;;;BA)(A;;0xf07ff;;;S-1-5-80-1-2-3-4-5)";
        assert!(is_locked(&format!("O:SYD:P{three}")));
        for open in [format!("O:SYD:{three}"), format!("O:SYD:P{three}(A;;CC;;;WD)"), "O:SYD:P(A;;0xf07ff;;;SY)".into(), "O:SYD:NO_ACCESS_CONTROL".into(), String::new()] {
            assert!(!is_locked(&open), "{open}");
        }
    }

    #[test]
    fn a_missing_answer_is_not_called_blocked() {
        let no = |code| Err(std::io::Error::from_raw_os_error(code));
        assert_eq!(all([no(10060), no(10051)]), Went::NoAnswer);
        assert_eq!(all([no(10060), no(FORBIDDEN)]), Went::Stopped);
        assert_eq!(all([no(FORBIDDEN), Ok(())]), Went::Online);
        assert!(OUTSIDE.iter().all(|to| to.parse::<SocketAddr>().is_ok()));
    }
}

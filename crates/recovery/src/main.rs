//! Emergency reset. Lists Alefwall's own firewall objects, or removes them.
//! Exit codes: 0 done, 1 failed, 2 wrong option, 3 partly done. For --service:
//! 0 ours, 1 could not tell, 4 not installed, 5 belongs to something else. For --knows:
//! 0 yes, 5 no, and 2 from a version that is too old to know. For --stopped: 0 yes, 5 no,
//! 1 could not tell. For --end: 0 ended, 5 nothing of its own to end, 1 could not.

use std::{thread::sleep, time::Duration};

use alefwall_recovery::{
    Engine, Kind, Object, WfpError, is_elevated, mark::{self, Mark}, ours,
    service::{Owner, end, is_stopped, known, owner},
};

const HELP: &str = "Usage: alefwall-recovery [--remove | --reset | --service NAME | --stopped NAME | --end NAME | --knows NAME]
  (no option)  List Alefwall's own firewall rules. Changes nothing.
  --remove     Remove them. Needs administrator approval.
  --reset      The same, and blocking stays off until it is turned on again.
  --service    Say whether a Windows service is ours. Changes nothing.
  --stopped    Say whether that service has stopped. Changes nothing.
  --end        End the process of that service, if it is ours and doesn't stop by itself.
  --knows      Say whether this version knows a service of that name.";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => list(),
        ["--remove"] => remove(false),
        ["--reset"] => remove(true),
        ["--knows", name] => std::process::exit(if known(name) { 0 } else { 5 }),
        ["--service", name] => std::process::exit(match owner(name) {
            Ok(Owner::Ours) => 0,
            Ok(Owner::NotInstalled) => 4,
            Ok(Owner::SomeoneElse) => 5,
            Err(_) => 1,
        }),
        ["--stopped", name] => std::process::exit(match is_stopped(name) {
            Ok(true) => 0,
            Ok(false) => 5,
            Err(_) => 1,
        }),
        ["--end", name] => std::process::exit(match end(name) {
            Ok(true) => 0,
            Ok(false) => 5,
            Err(_) => 1,
        }),
        _ => {
            eprintln!("{HELP}");
            std::process::exit(2);
        }
    };
    match result {
        Ok(code) => std::process::exit(code),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}

fn show(object: &Object) {
    let kind = match object.kind {
        Kind::Filter => "Filter  ",
        Kind::SubLayer => "Sublayer",
        Kind::Provider => "Provider",
    };
    println!("  {kind}  {:?}  {}", object.key, object.name);
}

fn list() -> Result<i32, WfpError> {
    let mine = ours(Engine::open()?.list_all()?);
    if mine.is_empty() {
        println!("No Alefwall firewall rules were found.");
    } else {
        println!("Alefwall firewall rules found: {}", mine.len());
        mine.iter().for_each(show);
    }
    if !is_elevated() {
        println!("Without administrator approval, Windows may hide some rules from this list.");
    }
    println!("Nothing was changed.");
    Ok(0)
}

/// How long a guard that still runs may take to see the mark, in seconds.
const PATIENCE: u32 = 15;

/// With `reset` a guard also turns itself off: now if it runs, and otherwise when it starts.
fn remove(reset: bool) -> Result<i32, WfpError> {
    if !is_elevated() {
        eprintln!("Removing rules needs administrator approval. Nothing was changed.");
        return Ok(1);
    }
    let mark = if reset { mark::leave(mark::folder().as_deref()) } else { Mark::NoGuard };
    if mark == Mark::Failed {
        println!("Alefwall could not be told to stay off, so its next start may turn blocking on again.");
    }
    let failed = if mark == Mark::Failed { 3 } else { 0 };
    let mut outcome = Engine::open()?.remove_ours();
    // Windows may keep the rules of a guard that still runs. That one takes them away itself.
    for _ in 0..PATIENCE {
        if mark != Mark::Left || outcome.is_ok() {
            break;
        }
        sleep(Duration::from_secs(1));
        outcome = Engine::open()?.remove_ours();
    }
    let outcome = outcome?;
    if outcome.removed.is_empty() && outcome.in_use.is_empty() {
        println!("There were no Alefwall firewall rules to remove. Nothing was changed.");
        return Ok(failed);
    }
    println!("Alefwall firewall rules removed: {}", outcome.removed.len());
    outcome.removed.iter().for_each(show);
    if outcome.in_use.is_empty() {
        return Ok(failed);
    }
    println!("Left in place because something else still uses them:");
    outcome.in_use.iter().for_each(show);
    Ok(3)
}

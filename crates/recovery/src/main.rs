//! Emergency reset. Lists Alefwall's own firewall objects, or removes them.
//! Exit codes: 0 done, 1 failed, 2 wrong option, 3 partly done. For --service:
//! 0 ours, 1 could not tell, 4 not installed, 5 belongs to something else.

use alefwall_recovery::{
    Engine, Kind, Object, WfpError, is_elevated, ours,
    service::{Owner, owner},
};

const HELP: &str = "Usage: alefwall-recovery [--remove | --service NAME]
  (no option)  List Alefwall's own firewall rules. Changes nothing.
  --remove     Remove them. Needs administrator approval.
  --service    Say whether a Windows service is ours. Changes nothing.";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => list(),
        ["--remove"] => remove(),
        ["--service", name] => std::process::exit(match owner(name) {
            Ok(Owner::Ours) => 0,
            Ok(Owner::NotInstalled) => 4,
            Ok(Owner::SomeoneElse) => 5,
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

fn remove() -> Result<i32, WfpError> {
    if !is_elevated() {
        eprintln!("Removing rules needs administrator approval. Nothing was changed.");
        return Ok(1);
    }
    let outcome = Engine::open()?.remove_ours()?;
    if outcome.removed.is_empty() && outcome.in_use.is_empty() {
        println!("There were no Alefwall firewall rules to remove. Nothing was changed.");
        return Ok(0);
    }
    println!("Alefwall firewall rules removed: {}", outcome.removed.len());
    outcome.removed.iter().for_each(show);
    if outcome.in_use.is_empty() {
        return Ok(0);
    }
    println!("Left in place because something else still uses them:");
    outcome.in_use.iter().for_each(show);
    Ok(3)
}

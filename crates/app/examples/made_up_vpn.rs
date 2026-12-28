//! A made-up VPN tool for the tests. It writes down how it was called and keeps its settings
//! in a file beside itself. It touches nothing else.

use std::{fs, io::Write};

fn main() {
    let exe = std::env::current_exe().unwrap();
    let file = |name: &str| exe.with_file_name(name);
    let call: Vec<String> = std::env::args().skip(1).collect();
    let mut calls = fs::File::options().create(true).append(true).open(file("calls.txt")).unwrap();
    writeln!(calls, "{}", call.join("\t")).unwrap();

    let mood = fs::read_to_string(file("mood.txt")).unwrap_or_default();
    let state = fs::read_to_string(file("state.txt")).unwrap_or_default();
    let mut lines = state.lines().map(String::from);
    let (mut on, mut apps) = (lines.next().as_deref() == Some("on"), lines.collect::<Vec<_>>());
    let call: Vec<&str> = call.iter().map(String::as_str).collect();
    let fail = || std::process::exit(1);
    match call[..] {
        ["split-tunnel", "get"] if mood == "mute" => fail(),
        ["split-tunnel", "get"] => {
            println!("Split tunneling state: {}\nExcluded applications:", if on { "on" } else { "off" });
            apps.iter().for_each(|app| println!("    {app}"));
            return;
        }
        _ if mood == "lies" => return,
        _ if mood == "no" => fail(),
        ["split-tunnel", "set", _] if mood == "no set" => fail(),
        ["split-tunnel", "app", "remove", _] if mood == "stuck" => fail(),
        ["split-tunnel", "set", "on"] if mood == "stuck" => fail(),
        ["split-tunnel", "app", "add", path] => apps.push(path.into()),
        ["split-tunnel", "app", "remove", path] => apps.retain(|app| app != path),
        ["split-tunnel", "set", to] => on = to == "on",
        _ => fail(),
    }
    let all: String = [if on { "on" } else { "off" }].into_iter().chain(apps.iter().map(String::as_str)).map(|line| format!("{line}\n")).collect();
    fs::write(file("state.txt"), all).unwrap();
}

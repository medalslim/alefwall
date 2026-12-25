//! Runs a copy of Reset-Alefwall.cmd with every Windows tool replaced by a stand-in
//! that only writes down what it was asked. Nothing real is stopped or changed.

use std::{
    env, fs,
    process::{Command, Stdio},
};

/// `owners`: what the recovery program answers for our three names, in order.
/// Returns what the script asked the tools to do, what it printed and its exit code.
fn run(test: &str, owners: [i32; 3], stubborn: bool) -> (String, String, i32) {
    let folder = env::temp_dir().join(format!("alefwall-reset-{}-{test}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let here = folder.to_str().unwrap();
    let write = |name: &str, text: &str| {
        fs::write(folder.join(name), text.replace('\n', "\r\n")).unwrap();
    };

    let mut script = include_str!("../../../Reset-Alefwall.cmd")
        .replace("\r\n", "\n")
        .replace(r"%SystemRoot%\System32", here)
        .replace(r"%~dp0alefwall-recovery.exe", r"%~dp0tool.cmd")
        .replace("\"%TOOL%\" --", "call \"%TOOL%\" --")
        .replace(r"%SYS%\sc.exe queryex", r"%SYS%\sc.cmd queryex");
    for tool in ["fltmc", "sc", "ping", "taskkill"] {
        script = script.replace(
            &format!("\"%SYS%\\{tool}.exe\""),
            &format!("call \"%SYS%\\{tool}.cmd\""),
        );
    }
    // The only real program left is the permission prompt, which must not be reached.
    let script = script.replace("-Verb RunAs", "-WhatIf");
    assert!(!script.contains("System32"));
    assert_eq!(script.matches(".exe\"").count(), 1, "{script}");
    write("reset.cmd", &script);

    write("fltmc.cmd", "@exit /b 0\n");
    write("ping.cmd", "@exit /b 0\n");
    let log = "@echo off\n>>\"%~dp0log.txt\" echo";
    write(
        "taskkill.cmd",
        &format!("{log} taskkill %*\n>\"%~dp0stopped\" echo x\n"),
    );
    let stop = if stubborn {
        ""
    } else {
        "if \"%1\"==\"stop\" >\"%~dp0stopped\" echo x\n"
    };
    write(
        "sc.cmd",
        &format!(
            "{}{stop}if not \"%1\"==\"queryex\" exit /b 0\n\
             set S=4\nif exist \"%~dp0stopped\" set S=1\n\
             echo SERVICE_NAME: x\necho  TYPE : 10 OWN\necho  STATE : %S% NOW\necho  (flags)\n\
             echo  A : 0\necho  B : 0\necho  C : 0\necho  D : 0\necho  PID : 4242\n",
            "@echo off\nif not \"%1\"==\"queryex\" >>\"%~dp0log.txt\" echo sc %*\n"
        ),
    );
    let [a, b, c] = owners;
    write(
        "tool.cmd",
        &format!(
            "{log} tool %*\nif \"%~2\"==\"Alefwall\" exit /b {a}\n\
             if \"%~2\"==\"PortholeFirewall\" exit /b {b}\nif \"%~2\"==\"Porthole\" exit /b {c}\n\
             exit /b 0\n"
        ),
    );

    let output = Command::new("cmd")
        .arg("/c")
        .arg(folder.join("reset.cmd"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let log = fs::read_to_string(folder.join("log.txt")).unwrap_or_default();
    let _ = fs::remove_dir_all(&folder);
    let changes = log
        .lines()
        .filter(|line| !line.starts_with("tool --service"))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(log.matches("tool --service").count(), 3, "{log}");
    let printed = String::from_utf8_lossy(&output.stdout).into_owned();
    (changes, printed, output.status.code().unwrap())
}

#[test]
fn nothing_installed_changes_no_service() {
    let (changes, printed, code) = run("none", [4, 4, 4], false);
    assert_eq!((changes.as_str(), code), ("tool --remove", 0), "{printed}");
}

#[test]
fn another_programs_service_is_left_alone() {
    let (changes, printed, code) = run("others", [4, 5, 5], false);
    assert_eq!((changes.as_str(), code), ("tool --remove", 0), "{printed}");
    assert_eq!(printed.matches("left alone").count(), 2);
}

#[test]
fn an_unclear_service_is_left_alone_and_reported() {
    let (changes, printed, code) = run("unclear", [4, 1, 4], false);
    assert_eq!((changes.as_str(), code), ("tool --remove", 1), "{printed}");
}

#[test]
fn only_our_service_is_turned_off() {
    let (changes, printed, code) = run("ours", [4, 0, 5], false);
    assert_eq!(
        changes,
        "sc config \"PortholeFirewall\" start= disabled\nsc stop \"PortholeFirewall\"\ntool --remove",
        "{printed}"
    );
    assert_eq!(code, 0, "{printed}");
}

#[test]
fn a_stuck_service_is_ended_by_number() {
    let (changes, printed, code) = run("stuck", [0, 4, 4], true);
    assert_eq!(
        changes,
        "sc config \"Alefwall\" start= disabled\nsc stop \"Alefwall\"\n\
         taskkill /F /PID 4242\ntool --remove",
        "{printed}"
    );
    assert_eq!(code, 0, "{printed}");
}

//! Runs a copy of Reset-Alefwall.cmd with every Windows tool replaced by a stand-in
//! that only writes down what it was asked. Nothing real is stopped or changed.

use std::{
    env, fs,
    process::{Command, Stdio},
};

/// `owners`: what the recovery program answers for our four names, in order.
/// Returns what the script asked the tools to do, what it printed and its exit code.
fn run(test: &str, owners: [i32; 4], stubborn: bool) -> (String, String, i32) {
    run_with(test, owners, stubborn, Safe::Missing, true)
}

/// The copy under Program Files. `Broken` passes the check of its rights but can't run,
/// `Old` doesn't know the guard, and `Before` can't say whether a service has stopped.
/// `AllOld` is none, and an old tool in this folder.
#[derive(Clone, Copy, PartialEq)]
enum Safe {
    Missing,
    Fine,
    Broken,
    Old,
    Before,
    AllOld,
}

fn run_with(test: &str, owners: [i32; 4], stubborn: bool, safe: Safe, admin: bool) -> (String, String, i32) {
    run_all(test, owners, stubborn, safe, admin, None)
}

/// `devices`: how the guard's program ends when it is to turn rules of Windows Firewall on again.
fn run_all(test: &str, owners: [i32; 4], stubborn: bool, safe: Safe, admin: bool, devices: Option<i32>) -> (String, String, i32) {
    let folder = env::temp_dir().join(format!("alefwall-reset-{}-{test}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let here = folder.to_str().unwrap();
    let write = |name: &str, text: &str| {
        fs::write(folder.join(name), text.replace('\n', "\r\n")).unwrap();
    };

    let mut script = include_str!("../../../Reset-Alefwall.cmd")
        .replace("\r\n", "\n")
        // The stand-ins are found where Windows' own tools would be.
        .replace("set \"SYS=%__APPDIR__:~0,-1%\"\nset \"ComSpec=%SYS%\\cmd.exe\"\n", &format!("set \"SYS={here}\"\n"))
        .replace("set \"SystemRoot=%SYS:~0,-9%\"\nset \"windir=%SystemRoot%\"\n", "")
        .replace(r"%~dp0alefwall-recovery.exe", r"%~dp0tool.cmd")
        .replace(r"%~dp0alefwall-guard.exe", r"%~dp0guard.cmd")
        .replace(r"%SAFE%\alefwall-guard.exe", r"%SAFE%\guard.cmd")
        .replace("\"%GUARD%\" --", "call \"%GUARD%\" --")
        .replace(r"%ProgramFiles%\Alefwall", &format!(r"{here}\safe"))
        .replace(r#""%SAFE%\alefwall-recovery.exe" --"#, r#"call "%SAFE%\tool.cmd" --"#)
        .replace(r"%SAFE%\alefwall-recovery.exe", r"%SAFE%\tool.cmd")
        .replace(r#""%SYS%\WindowsPowerShell\v1.0\powershell.exe""#, r#"call "%SYS%\powershell.cmd""#)
        .replace("\"%TOOL%\" --", "call \"%TOOL%\" --").replace("\"%TOOL%\" %ACTION%", "call \"%TOOL%\" %ACTION%");
    for tool in ["fltmc", "sc", "ping", "taskkill", "logman"] {
        script = script.replace(
            &format!("\"%SYS%\\{tool}.exe\""),
            &format!("call \"%SYS%\\{tool}.cmd\""),
        );
    }
    // No real program is left, and so no permission prompt.
    assert!(!script.contains("System32") && script.matches("__APPDIR__").count() == 2 && !script.replacen("%__APPDIR__%cmd.exe\"", "", 1).contains(".exe\""), "{script}");
    write("reset.cmd", &script);

    write("fltmc.cmd", if admin { "@exit /b 0\n" } else { "@exit /b 1\n" });
    // Asked once about the rights and, without administrator rights, once to go on with them.
    write(
        "powershell.cmd",
        &format!(
            "@echo off\nif exist \"%~dp0asked\" (>>\"%~dp0log.txt\" echo administrator runs %RUN%) & exit /b 0\n\
             >\"%~dp0asked\" echo x\nexit /b {}\n",
            i32::from(matches!(safe, Safe::Missing | Safe::AllOld))
        ),
    );
    write("ping.cmd", "@exit /b 0\n");
    let log = "@echo off\n>>\"%~dp0log.txt\" echo";
    write(
        "taskkill.cmd",
        &format!("{log} taskkill %*\n>\"%~dp0stopped\" echo x\n"),
    );
    write("logman.cmd", &format!("{log} logman %*\n"));
    let stop = if stubborn {
        ""
    } else {
        "if \"%1\"==\"stop\" >\"%~dp0stopped\" echo x\n"
    };
    write(
        "sc.cmd",
        &format!(
            "{log} sc %*\n{stop}exit /b 0\n"
        ),
    );
    let [guard, a, b, c] = owners;
    // What it says about a service that is ours: stopped or not, and the number of its process.
    let tool = |name: &str, log: &str, place: &str, stopped: &str| {
        format!(
            "@if \"%~1\"==\"--stopped\" {stopped}\n@if \"%~1\"==\"--stopped\" if exist \"%~dp0{place}stopped\" (exit /b 0) else (exit /b 5)\n\
             @if \"%~1\"==\"--process\" exit /b 4242\n{log} {name} %*\nif \"%~2\"==\"AlefwallGuard\" exit /b {guard}\nif \"%~2\"==\"Alefwall\" exit /b {a}\n\
             if \"%~2\"==\"PortholeFirewall\" exit /b {b}\nif \"%~2\"==\"Porthole\" exit /b {c}\n\
             exit /b 0\n"
        )
    };
    let knows = if safe == Safe::AllOld { 2 } else { 0 };
    write("tool.cmd", &format!("@if \"%~1\"==\"--knows\" exit /b {knows}\n{}", tool("tool", log, "", "rem")));
    if !matches!(safe, Safe::Missing | Safe::AllOld) {
        fs::create_dir_all(folder.join("safe")).unwrap();
        let knows = match safe { Safe::Broken => 9, Safe::Old => 2, _ => 0 };
        let log = "@echo off\n>>\"%~dp0..\\log.txt\" echo";
        if let Some(code) = devices {
            write("safe\\guard.cmd", &format!("{log} safe guard %*\nexit /b {code}\n"));
        }
        write("safe\\tool.cmd", &format!("@if \"%~1\"==\"--knows\" exit /b {knows}\n{}", tool("safe tool", log, "..\\", if safe == Safe::Before { "exit /b 2" } else { "rem" })));
    }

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
        .filter(|line| !line.contains("tool --service"))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(log.matches("tool --service").count(), if admin { 4 } else { 0 }, "{log}");
    let printed = String::from_utf8_lossy(&output.stdout).into_owned();
    (changes, printed, output.status.code().unwrap())
}

#[test]
fn nothing_installed_changes_no_service() {
    let (changes, printed, code) = run("none", [4, 4, 4, 4], false);
    assert_eq!((changes.as_str(), code), ("tool --reset", 0), "{printed}");
}

#[test]
fn another_programs_service_is_left_alone() {
    let (changes, printed, code) = run("others", [4, 4, 5, 5], false);
    assert_eq!((changes.as_str(), code), ("tool --reset", 0), "{printed}");
    assert_eq!(printed.matches("left alone").count(), 2);
}

#[test]
fn an_unclear_service_is_left_alone_and_reported() {
    let (changes, printed, code) = run("unclear", [4, 4, 1, 4], false);
    assert_eq!((changes.as_str(), code), ("tool --reset", 1), "{printed}");
}

#[test]
fn only_our_service_is_turned_off() {
    let (changes, printed, code) = run("ours", [4, 4, 0, 5], false);
    assert_eq!(
        changes,
        "sc config \"PortholeFirewall\" start= disabled\nsc stop \"PortholeFirewall\"\ntool --reset",
        "{printed}"
    );
    assert_eq!(code, 0, "{printed}");
}

#[test]
fn a_stuck_service_is_ended_by_number() {
    let (changes, printed, code) = run("stuck", [4, 0, 4, 4], true);
    assert_eq!(
        changes,
        "sc config \"Alefwall\" start= disabled\nsc stop \"Alefwall\"\n\
         taskkill /F /PID 4242\nlogman stop \"Alefwall watcher\" -ets\ntool --reset",
        "{printed}"
    );
    assert_eq!(code, 0, "{printed}");
}

#[test]
fn a_frozen_guard_is_ended_before_its_filters_go() {
    let (changes, printed, code) = run("frozen", [0, 0, 4, 4], true);
    // The stand-in counts as stopped after the first one was ended.
    assert_eq!(
        changes,
        "sc config \"AlefwallGuard\" start= disabled\nsc stop \"AlefwallGuard\"\ntaskkill /F /PID 4242\n\
         sc config \"Alefwall\" start= disabled\nsc stop \"Alefwall\"\nlogman stop \"Alefwall watcher\" -ets\ntool --reset",
        "{printed}"
    );
    assert_eq!(code, 0, "{printed}");
}

#[test]
fn the_protected_copy_does_the_work_if_there_is_one() {
    let (changes, printed, code) = run_with("safe", [4, 4, 0, 4], false, Safe::Fine, true);
    assert_eq!(
        changes,
        "sc config \"PortholeFirewall\" start= disabled\nsc stop \"PortholeFirewall\"\nsafe tool --reset",
        "{printed}"
    );
    assert_eq!(code, 0, "{printed}");
    assert!(printed.contains("This uses the protected copy in "));
}

#[test]
fn rules_that_were_turned_off_go_on_again_after_ours_are_gone() {
    for (code, says, not) in [(0, "may connect again", "may still be off"), (12, "SUCCESS", "Windows Firewall:"), (16, "may still be off", "may connect again"), (-1, "may still be off", "may connect again")] {
        let (changes, printed, end) = run_all(&format!("devices{code}"), [4, 4, 4, 4], false, Safe::Fine, true, Some(code));
        assert_eq!((changes.as_str(), end), ("safe tool --reset\nsafe guard --allow-all-devices", 0), "{printed}");
        assert!(printed.contains(says) && !printed.contains(not) && printed.contains("SUCCESS"), "{code}: {printed}");
    }
}

#[test]
fn without_a_working_protected_copy_it_goes_on_as_before() {
    for (test, safe) in [("nosafe", Safe::Missing), ("broken", Safe::Broken), ("old", Safe::Old), ("before", Safe::Before)] {
        let (changes, printed, code) = run_with(test, [4, 4, 4, 4], false, safe, true);
        assert_eq!((changes.as_str(), code), ("tool --reset", 0), "{printed}");
        assert!(printed.contains("There is no protected copy"), "{printed}");
    }
}

#[test]
fn a_tool_that_is_too_old_removes_the_rules_and_says_so() {
    let (changes, printed, code) = run_with("allold", [5, 4, 4, 4], false, Safe::AllOld, true);
    assert_eq!((changes.as_str(), code), ("tool --remove", 1), "{printed}");
    assert!(printed.contains("too old") && !printed.contains("SUCCESS"), "{printed}");
}

#[test]
fn only_the_protected_copy_gets_administrator_rights() {
    let (changes, printed, code) = run_with("ask", [4, 4, 4, 4], false, Safe::Fine, false);
    assert!(changes.starts_with("administrator runs ") && changes.ends_with(r"\safe\Reset-Alefwall.cmd"), "{changes} {printed}");
    assert_eq!(code, 0, "{printed}");
    let (changes, printed, code) = run_with("asknosafe", [4, 4, 4, 4], false, Safe::Missing, false);
    assert!(changes.ends_with(r"\reset.cmd") && !changes.contains(r"\safe\"), "{changes} {printed}");
    assert_eq!(code, 0, "{printed}");
}

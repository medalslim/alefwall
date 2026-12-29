//! Runs a copy of Reset-Alefwall.cmd with every Windows tool replaced by a stand-in
//! that only writes down what it was asked. Nothing real is stopped or changed.

use std::{
    env, fs,
    os::windows::process::CommandExt,
    process::{Command, Stdio},
};

/// `owners`: what the recovery program answers for our four names, in order.
/// Returns what the script asked the tools to do, what it printed and its exit code.
fn run(test: &str, owners: [i32; 4], stubborn: bool) -> (String, String, i32) {
    run_with(test, owners, stubborn, Safe::Missing, true)
}

/// The copy under Program Files. `Broken` passes the check of its rights but can't run,
/// `Old` doesn't know the guard, and `Before` can't end a service that is stuck.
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
    run_all(test, owners, stubborn, safe, admin, None, None)
}

/// `setting`: one of the person's own. `devices`: how the guard's program ends when it is to turn rules of Windows Firewall on again.
fn run_all(test: &str, owners: [i32; 4], stubborn: bool, safe: Safe, admin: bool, devices: Option<i32>, setting: Option<&str>) -> (String, String, i32) {
    // A person's settings for cmd.exe can turn these around, and it mustn't matter.
    let [usual, other] = ["/e:on /v:off", "/e:off /v:on"].map(|how| run_in(how, test, owners, stubborn, safe, admin, devices, setting));
    assert_eq!(usual, other);
    usual
}

/// Always in a folder whose name has everything that means something to cmd.exe.
#[allow(clippy::too_many_arguments)]
fn run_in(how: &str, test: &str, owners: [i32; 4], stubborn: bool, safe: Safe, admin: bool, devices: Option<i32>, setting: Option<&str>) -> (String, String, i32) {
    let folder = env::temp_dir().join(format!("alefwall-reset-{} (1) & x !{test}", std::process::id()));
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
    for tool in ["fltmc", "sc", "ping", "logman"] {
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
            "@echo off\nif exist \"%~dp0asked\" (>>\"%~dp0log.txt\" echo administrator runs \"%RUN%\") & exit /b 0\n\
             >\"%~dp0asked\" echo x\nexit /b {}\n",
            i32::from(matches!(safe, Safe::Missing | Safe::AllOld))
        ),
    );
    write("ping.cmd", "@exit /b 0\n");
    let log = "@echo off\n>>\"%~dp0log.txt\" echo";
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
    // What it says about a service that is ours, and that it ends one.
    let tool = |name: &str, log: &str, place: &str, end: &str| {
        format!(
            "@if \"%~1\"==\"--stopped\" if exist \"%~dp0{place}stopped\" (exit /b 0) else (exit /b 5)\n\
             @if \"%~1\"==\"--end\" if \"%~2\"==\"\" exit /b {end}\n{log} {name} %*\n\
             if \"%~1\"==\"--end\" (>\"%~dp0{place}stopped\" echo x) & exit /b 0\nif \"%~2\"==\"AlefwallGuard\" exit /b {guard}\nif \"%~2\"==\"Alefwall\" exit /b {a}\n\
             if \"%~2\"==\"PortholeFirewall\" exit /b {b}\nif \"%~2\"==\"Porthole\" exit /b {c}\n\
             exit /b 0\n"
        )
    };
    let knows = if safe == Safe::AllOld { 2 } else { 0 };
    write("tool.cmd", &format!("@if \"%~1\"==\"--knows\" exit /b {knows}\n{}", tool("tool", log, "", "5")));
    if !matches!(safe, Safe::Missing | Safe::AllOld) {
        fs::create_dir_all(folder.join("safe")).unwrap();
        let knows = match safe { Safe::Broken => 9, Safe::Old => 2, _ => 0 };
        let log = "@echo off\n>>\"%~dp0..\\log.txt\" echo";
        if let Some(code) = devices {
            write("safe\\guard.cmd", &format!("{log} safe guard %*\nexit /b {code}\n"));
        }
        write("safe\\tool.cmd", &format!("@if \"%~1\"==\"--knows\" exit /b {knows}\n{}", tool("safe tool", log, "..\\", if safe == Safe::Before { "2" } else { "5" })));
    }

    let output = Command::new("cmd")
        .envs(setting.map(|name| (name, "1")))
        .raw_arg(format!("{how} /d /s /c \"\"{here}\\reset.cmd\"\""))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let log = fs::read_to_string(folder.join("log.txt")).unwrap_or_default();
    let asked = folder.join("asked").exists();
    let _ = fs::remove_dir_all(&folder);
    assert!(output.stderr.is_empty(), "{}", String::from_utf8_lossy(&output.stderr));
    let other = setting.is_some_and(|name| !name.starts_with("DOTNET_"));
    assert_eq!(asked, !(admin && other), "whether PowerShell was started");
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
fn a_stuck_service_is_ended() {
    let (changes, printed, code) = run("stuck", [4, 0, 4, 4], true);
    assert_eq!(
        changes,
        "sc config \"Alefwall\" start= disabled\nsc stop \"Alefwall\"\n\
         tool --end \"Alefwall\"\nlogman stop \"Alefwall watcher\" -ets\ntool --reset",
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
        "sc config \"AlefwallGuard\" start= disabled\nsc stop \"AlefwallGuard\"\ntool --end \"AlefwallGuard\"\n\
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
        let (changes, printed, end) = run_all(&format!("devices{code}"), [4, 4, 4, 4], false, Safe::Fine, true, Some(code), None);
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
fn a_setting_it_does_not_know_never_stops_the_reset() {
    for (test, setting, tool) in [("complus", "COMPLUS_Test", "tool"), ("cor", "cor_x", "tool"), ("domain", "APPDOMAIN_MANAGER_X", "tool"), ("known", "DOTNET_Test", "safe tool")] {
        let (changes, printed, code) = run_all(test, [4, 0, 4, 4], true, Safe::Fine, true, None, Some(setting));
        let end = format!("{tool} --end \"Alefwall\"\nlogman stop \"Alefwall watcher\" -ets\n{tool} --reset");
        assert!(changes.ends_with(&end) && code == 0 && printed.contains("SUCCESS"), "{changes}\n{printed}");
    }
    // Before Windows asks, nothing has administrator rights yet.
    let (changes, printed, code) = run_all("asksetting", [4, 4, 4, 4], false, Safe::Fine, false, None, Some("COMPLUS_Test"));
    assert!(changes.starts_with("administrator runs ") && code == 0, "{changes} {printed}");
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
    assert!(changes.starts_with("administrator runs ") && changes.ends_with("\\safe\\Reset-Alefwall.cmd\""), "{changes} {printed}");
    assert_eq!(code, 0, "{printed}");
    let (changes, printed, code) = run_with("asknosafe", [4, 4, 4, 4], false, Safe::Missing, false);
    assert!(changes.ends_with("\\reset.cmd\"") && !changes.contains(r"\safe\"), "{changes} {printed}");
    assert_eq!(code, 0, "{printed}");
}

/// The script's own line that asks Windows, only without the asking, and hidden.
#[test]
fn the_administrator_part_starts_in_a_folder_with_any_name() {
    let folder = env::temp_dir().join(format!("alefwall-start-{} (1) & x", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let line = include_str!("../../../Reset-Alefwall.cmd").lines().find(|line| line.contains("-Verb RunAs")).unwrap();
    let line = line.replace("-Verb RunAs", "-WindowStyle Hidden -Wait");
    assert!(!line.contains("RunAs"));
    fs::write(folder.join("start.cmd"), format!("@echo off\r\nset \"SYS=%SystemRoot%\\System32\"\r\nset \"RUN=%~dp0target.cmd\"\r\n{}\r\n", line.replace("%SYS%", "%SystemRoot%\\System32"))).unwrap();
    // Only with command extensions is this name something else than its own text.
    fs::write(folder.join("target.cmd"), "@>\"%~dp0ran\" echo %CMDEXTVERSION%\r\n").unwrap();
    let done = Command::new("cmd").raw_arg(format!("/d /s /c \"\"{}\\start.cmd\"\"", folder.to_str().unwrap())).stdin(Stdio::null()).output().unwrap();
    let ran = fs::read_to_string(folder.join("ran")).unwrap_or_default();
    let _ = fs::remove_dir_all(&folder);
    assert!(done.status.success() && ran.trim() == "2", "{ran} {}", String::from_utf8_lossy(&done.stderr));
}

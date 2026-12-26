//! Runs a copy of Reset-Alefwall.cmd with every Windows tool replaced by a stand-in
//! that only writes down what it was asked. Nothing real is stopped or changed.

use std::{
    env, fs,
    process::{Command, Stdio},
};

/// `owners`: what the recovery program answers for our three names, in order.
/// Returns what the script asked the tools to do, what it printed and its exit code.
fn run(test: &str, owners: [i32; 3], stubborn: bool) -> (String, String, i32) {
    run_with(test, owners, stubborn, Safe::Missing, true)
}

/// The copy under Program Files. `Broken` passes the check of its rights but can't run.
#[derive(Clone, Copy, PartialEq)]
enum Safe {
    Missing,
    Fine,
    Broken,
}

fn run_with(test: &str, owners: [i32; 3], stubborn: bool, safe: Safe, admin: bool) -> (String, String, i32) {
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
        .replace(r"%ProgramFiles%\Alefwall", &format!(r"{here}\safe"))
        .replace(r#""%SAFE%\alefwall-recovery.exe" --help"#, r#"call "%SAFE%\tool.cmd" --help"#)
        .replace(r"%SAFE%\alefwall-recovery.exe", r"%SAFE%\tool.cmd")
        .replace(r#""%SYS%\WindowsPowerShell\v1.0\powershell.exe""#, r#"call "%SYS%\powershell.cmd""#)
        .replace("\"%TOOL%\" --", "call \"%TOOL%\" --")
        .replace(r"%SYS%\sc.exe queryex", r"%SYS%\sc.cmd queryex");
    for tool in ["fltmc", "sc", "ping", "taskkill", "logman"] {
        script = script.replace(
            &format!("\"%SYS%\\{tool}.exe\""),
            &format!("call \"%SYS%\\{tool}.cmd\""),
        );
    }
    // No real program is left, and so no permission prompt.
    assert!(!script.contains("System32") && !script.contains(".exe\""), "{script}");
    write("reset.cmd", &script);

    write("fltmc.cmd", if admin { "@exit /b 0\n" } else { "@exit /b 1\n" });
    // Asked once about the rights and, without administrator rights, once to go on with them.
    write(
        "powershell.cmd",
        &format!(
            "@echo off\nif exist \"%~dp0asked\" (>>\"%~dp0log.txt\" echo administrator runs %RUN%) & exit /b 0\n\
             >\"%~dp0asked\" echo x\nexit /b {}\n",
            i32::from(safe == Safe::Missing)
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
            "{}{stop}if not \"%1\"==\"queryex\" exit /b 0\n\
             set S=4\nif exist \"%~dp0stopped\" set S=1\n\
             echo SERVICE_NAME: x\necho  TYPE : 10 OWN\necho  STATE : %S% NOW\necho  (flags)\n\
             echo  A : 0\necho  B : 0\necho  C : 0\necho  D : 0\necho  PID : 4242\n",
            "@echo off\nif not \"%1\"==\"queryex\" >>\"%~dp0log.txt\" echo sc %*\n"
        ),
    );
    let [a, b, c] = owners;
    let tool = |name: &str, log: &str| {
        format!(
            "{log} {name} %*\nif \"%~2\"==\"Alefwall\" exit /b {a}\n\
             if \"%~2\"==\"PortholeFirewall\" exit /b {b}\nif \"%~2\"==\"Porthole\" exit /b {c}\n\
             exit /b 0\n"
        )
    };
    write("tool.cmd", &tool("tool", log));
    if safe != Safe::Missing {
        fs::create_dir_all(folder.join("safe")).unwrap();
        let help = if safe == Safe::Broken { 9 } else { 2 };
        let log = "@echo off\n>>\"%~dp0..\\log.txt\" echo";
        write("safe\\tool.cmd", &format!("@if \"%~1\"==\"--help\" exit /b {help}\n{}", tool("safe tool", log)));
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
    assert_eq!(log.matches("tool --service").count(), if admin { 3 } else { 0 }, "{log}");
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
         taskkill /F /PID 4242\nlogman stop \"Alefwall watcher\" -ets\ntool --remove",
        "{printed}"
    );
    assert_eq!(code, 0, "{printed}");
}

#[test]
fn the_protected_copy_does_the_work_if_there_is_one() {
    let (changes, printed, code) = run_with("safe", [4, 0, 4], false, Safe::Fine, true);
    assert_eq!(
        changes,
        "sc config \"PortholeFirewall\" start= disabled\nsc stop \"PortholeFirewall\"\nsafe tool --remove",
        "{printed}"
    );
    assert_eq!(code, 0, "{printed}");
    assert!(printed.contains("This uses the protected copy in "));
}

#[test]
fn without_a_working_protected_copy_it_goes_on_as_before() {
    for (test, safe) in [("nosafe", Safe::Missing), ("broken", Safe::Broken)] {
        let (changes, printed, code) = run_with(test, [4, 4, 4], false, safe, true);
        assert_eq!((changes.as_str(), code), ("tool --remove", 0), "{printed}");
        assert!(printed.contains("There is no protected copy"), "{printed}");
    }
}

#[test]
fn only_the_protected_copy_gets_administrator_rights() {
    let (changes, printed, code) = run_with("ask", [4, 4, 4], false, Safe::Fine, false);
    assert!(changes.starts_with("administrator runs ") && changes.ends_with(r"\safe\Reset-Alefwall.cmd"), "{changes} {printed}");
    assert_eq!(code, 0, "{printed}");
    let (changes, printed, code) = run_with("asknosafe", [4, 4, 4], false, Safe::Missing, false);
    assert!(changes.ends_with(r"\reset.cmd") && !changes.contains(r"\safe\"), "{changes} {printed}");
    assert_eq!(code, 0, "{printed}");
}

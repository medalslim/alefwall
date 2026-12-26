//! The copy without a window that reads program files, asked like the window asks it.

use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn answers_line_by_line() {
    let windows = std::env::var("SystemRoot").unwrap();
    let mut copy = Command::new(env!("CARGO_BIN_EXE_alefwall"))
        .arg("--read-files")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let asked = format!("{windows}\\explorer.exe\n{}\nC:\\not here\\at all.exe", env!("CARGO_BIN_EXE_alefwall"));
    copy.stdin.take().unwrap().write_all(asked.as_bytes()).unwrap();
    let out = copy.wait_with_output().unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines.len(), 3);
    assert!(lines[0].starts_with("valid\tMicrosoft") && lines[0].contains("Explorer"), "{}", lines[0]);
    // What an unsigned file says comes last, never as its name or maker.
    assert!(lines[1].starts_with("none\t\t\t\t") && lines[1].contains("Alefwall"), "{}", lines[1]);
    assert!(lines[2].starts_with("unknown") || lines[2].starts_with("none"), "{}", lines[2]);
}

#[test]
fn icons_come_back_in_order() {
    let windows = std::env::var("SystemRoot").unwrap();
    let mut copy = Command::new(env!("CARGO_BIN_EXE_alefwall")).arg("--read-icons").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let asked = format!("36\tC:\\not here.exe\nnonsense\n9999\t{windows}\\explorer.exe\n20\t{windows}\\explorer.exe\n16\tC:\\Riot Games\\a.exe\n");
    copy.stdin.take().unwrap().write_all(asked.as_bytes()).unwrap();
    let out = copy.wait_with_output().unwrap();
    assert!(out.status.success());
    assert_eq!(out.stdout.len(), 5 + 20 * 20 * 4);
    assert_eq!((&out.stdout[..4], out.stdout.last()), (&[0, 0, 0, 1][..], Some(&0)));
}

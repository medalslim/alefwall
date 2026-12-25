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
    assert_eq!(lines[1], "none\t\t\t");
    assert!(lines[2].starts_with("unknown") || lines[2].starts_with("none"), "{}", lines[2]);
}

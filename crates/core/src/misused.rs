//! Tools that come with Windows and that attackers like to use, because every PC has them
//! and they are signed. They are always shown. That does not make one of them bad.

use crate::verified::Signature;

const TOOLS: [&str; 23] = [
    "bitsadmin", "certreq", "certutil", "cmd", "cscript", "curl", "finger", "ftp", "hh", "installutil", "msbuild", "mshta", "msiexec",
    "powershell", "pwsh", "regasm", "regsvcs", "regsvr32", "rundll32", "ssh", "tftp", "wmic", "wscript",
];

/// Whether a file name is one of them. Also for the name inside a file, which can end in
/// `.mui`, or in `.dll` for PowerShell 7.
pub fn is_tool(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    let name = name.strip_suffix(".mui").unwrap_or(&name);
    let plain = [".exe", ".dll"].iter().find_map(|end| name.strip_suffix(end)).unwrap_or(name);
    TOOLS.contains(&plain)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Real,
    /// Microsoft's file under another file name.
    Renamed,
    /// Only the file name fits.
    Named,
    /// The file name fits, and the file is not checked.
    Unchecked,
}

/// `inside`: the name that the file itself carries is one of them. It counts only with a
/// valid signature, because anyone can write anything there.
pub fn tool(file: &str, inside: bool, signature: &Signature) -> Option<Tool> {
    let (named, valid) = (is_tool(file), matches!(signature, Signature::Valid(_)));
    let microsoft = matches!(signature, Signature::Valid(by) if by == "Microsoft Corporation" || by == "Microsoft Windows" || by == "Microsoft Windows Publisher");
    match (named, inside && valid) {
        (true, true) if microsoft => Some(Tool::Real),
        (false, true) if microsoft => Some(Tool::Renamed),
        (true, _) if *signature == Signature::Unknown => Some(Tool::Unchecked),
        (false, false) => None,
        _ => Some(Tool::Named),
    }
}

impl Tool {
    /// For the list, where a line has room for about 18 letters.
    pub fn short(self) -> &'static str {
        match self {
            Self::Real => "Can be misused",
            Self::Renamed => "Renamed tool",
            Self::Named => "Not Windows' own",
            Self::Unchecked => "Tool, not checked",
        }
    }

    /// For the details.
    pub fn title(self) -> &'static str {
        match self {
            Self::Real => "Windows tool that attackers sometimes misuse",
            Self::Renamed => "Windows tool with another name",
            Self::Named | Self::Unchecked => "Named like a Windows tool",
        }
    }

    pub fn why(self) -> &'static str {
        match self {
            Self::Real => "It comes with Windows, and many programs use it. That alone isn't a problem. If you don't know why it's online, find out what started it.",
            Self::Renamed => "This is one of Windows' own tools, but its file has a different name. Attackers sometimes do that, and so do some programs.",
            Self::Named => "It has the name of a Windows tool, but it isn't Microsoft's file. Some programs bring their own copy. Check that you know where it came from.",
            Self::Unchecked => "It has the name of a Windows tool, but its file isn't checked, so Alefwall can't tell whether it's the real one.",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn found_by_the_signed_file_and_by_name() {
        let windows = Signature::Valid("Microsoft Windows".into());
        assert_eq!(tool("PowerShell.exe", true, &windows), Some(Tool::Real));
        assert_eq!(tool("pwsh.exe", true, &Signature::Valid("Microsoft Corporation".into())), Some(Tool::Real));
        assert_eq!(tool("update.exe", true, &windows), Some(Tool::Renamed));
        assert_eq!(tool("notepad.exe", false, &windows), None);
        // Another file of Microsoft's under the name of a tool.
        assert_eq!(tool("cmd.exe", false, &windows), Some(Tool::Named));
        assert_eq!(tool("curl.exe", true, &Signature::Valid("Someone Else".into())), Some(Tool::Named));
        assert_eq!(tool("curl.exe", true, &Signature::Valid("Microsoft Windowsill Ltd".into())), Some(Tool::Named));
        for signature in [Signature::None, Signature::Bad] {
            assert_eq!(tool("powershell.exe", true, &signature), Some(Tool::Named));
            assert_eq!(tool("other.exe", true, &signature), None, "anyone can write a name into a file");
        }
        assert_eq!(tool("cmd.exe", false, &Signature::Unknown), Some(Tool::Unchecked));
    }

    #[test]
    fn names() {
        for name in ["cmd.exe", "CMD.EXE", "Cmd.Exe.MUI", "pwsh.dll", "curl", "RUNDLL32.EXE"] {
            assert!(is_tool(name), "{name}");
        }
        for name in ["", "cmder.exe", "mycmd.exe", "curl.exe.exe", "svchost.exe"] {
            assert!(!is_tool(name), "{name}");
        }
    }
}

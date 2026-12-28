//! Programs that are never blocked, so that nobody can lock themselves out.

use crate::{File, small};

/// Windows' own network services (addresses, names, time, updates) run in the first of these.
const WINDOWS: [&str; 6] = ["svchost.exe", "lsass.exe", "services.exe", "wininit.exe", "winlogon.exe", "dashost.exe"];
/// What keeps the PC safe and up to date, beside the services above: Defender and Windows Update.
/// Only Windows and administrators can write in System32 and in the folders below, so another
/// program can't pass for one of these.
const PROTECTS: [&str; 7] = ["securityhealthservice.exe", "smartscreen.exe", "sihclient.exe", "upfc.exe", "usoclient.exe", "mousocoreworker.exe", "wuauclt.exe"];
/// Under Windows, Program Files and ProgramData.
const UPDATE: &str = r"uus\";
const DEFENDER: [&str; 2] = [r"windows defender\", r"windows defender advanced threat protection\"];
const PLATFORM: &str = r"microsoft\windows defender\platform\";
/// Under Program Files. The VPN's daemon carries everybody's traffic, and its helpers start it.
const VPN: [&str; 5] = [
    r"mullvad vpn\mullvad vpn.exe",
    r"mullvad vpn\resources\mullvad-daemon.exe",
    r"mullvad vpn\resources\mullvad.exe",
    r"mullvad vpn\resources\openvpn.exe",
    r"mullvad vpn\resources\mullvad-problem-report.exe",
];
const OURS: &str = r"alefwall\";

/// Where Windows and installed programs are on this PC.
#[derive(Clone, Debug)]
pub struct Essential {
    windows: String,
    programs: String,
    data: String,
}

impl Essential {
    pub fn new(windows: &str, programs: &str, data: &str) -> Self {
        let folder = |path: &str| format!("{}\\", small(path.trim_end_matches('\\')));
        Self { windows: folder(windows), programs: folder(programs), data: folder(data) }
    }

    /// By the whole path. A program with the same name elsewhere is not one of them.
    pub fn has(&self, file: &File) -> bool {
        let path = small(file.path());
        let installed = |rest: &str| VPN.contains(&rest) || rest.strip_prefix(OURS).is_some_and(|name| !name.contains('\\'));
        self.system(&path).is_some_and(|name| WINDOWS.contains(&name)) || path.strip_prefix(&self.programs).is_some_and(installed) || self.protects(file)
    }

    /// Whether it is a part of Defender or Windows Update.
    pub fn protects(&self, file: &File) -> bool {
        let path = small(file.path());
        self.system(&path).is_some_and(|name| PROTECTS.contains(&name))
            || path.strip_prefix(&self.windows).is_some_and(|rest| rest.starts_with(UPDATE))
            || path.strip_prefix(&self.programs).is_some_and(|rest| DEFENDER.iter().any(|folder| rest.starts_with(folder)))
            || path.strip_prefix(&self.data).is_some_and(|rest| rest.starts_with(PLATFORM))
    }

    /// Windows' own folder and the one for programs, in small letters and with their last `\`.
    pub(crate) fn windows(&self) -> &str {
        &self.windows
    }

    pub(crate) fn programs(&self) -> &str {
        &self.programs
    }

    /// The program that Windows' services share.
    pub fn services(&self) -> Option<File> {
        File::new(&format!(r"{}system32\svchost.exe", self.windows))
    }

    fn system<'a>(&self, path: &'a str) -> Option<&'a str> {
        path.strip_prefix(&self.windows)?.strip_prefix("system32\\")
    }

    /// All of them that have a fixed place.
    pub fn files(&self) -> impl Iterator<Item = File> {
        let windows = WINDOWS.iter().chain(&PROTECTS).map(|name| format!(r"{}system32\{name}", self.windows));
        let ours = ["alefwall.exe", "alefwall-guard.exe", "alefwall-service.exe", "alefwall-tray.exe", "alefwall-recovery.exe"].map(|name| format!("{}{OURS}{name}", self.programs));
        windows.chain(VPN.iter().map(|name| format!("{}{name}", self.programs))).chain(ours).filter_map(|path| File::new(&path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_in_their_own_folders() {
        let essential = Essential::new(r"D:\Windows\", r"D:\Program Files", r"D:\ProgramData");
        assert_eq!(essential.files().count(), 23);
        assert!(essential.files().all(|file| essential.has(&file)));
        for other in [r"C:\Windows\System32\svchost.exe", r"D:\Windows\svchost.exe", r"D:\Windows\System32\curl.exe", r"D:\Program Files\Mullvad VPN\resources\other.exe", r"D:\Program Files\Alefwall\x\alefwall.exe"] {
            assert!(!essential.has(&File::new(other).unwrap()), "{other}");
        }
    }

    #[test]
    fn defender_and_updates_are_known_by_their_place() {
        let essential = Essential::new(r"C:\Windows", r"C:\Program Files", r"C:\ProgramData");
        for (path, protects) in [
            (r"C:\ProgramData\Microsoft\Windows Defender\Platform\4.18.1-0\MsMpEng.exe", true),
            (r"c:\program files\WINDOWS DEFENDER\NisSrv.exe", true),
            (r"C:\Program Files\Windows Defender Advanced Threat Protection\MsSense.exe", true),
            (r"C:\Windows\UUS\amd64\MoUsoCoreWorker.exe", true),
            (r"C:\Windows\System32\UsoClient.exe", true),
            (r"C:\Users\Me\Windows Defender\MsMpEng.exe", false),
            (r"C:\ProgramData\Windows Defender\Platform\MsMpEng.exe", false),
            (r"C:\Program Files\Windows Defender Free\MsMpEng.exe", false),
            (r"C:\Windows\Temp\UsoClient.exe", false),
            (r"C:\Windows\System32\svchost.exe", false),
        ] {
            let file = File::new(path).unwrap();
            assert_eq!(essential.protects(&file), protects, "{path}");
            assert!(!protects || essential.has(&file));
        }
    }
}

//! Identifiers shared by every part of Alefwall.
//!
//! NEVER change these values once a version that creates WFP objects has been
//! used: the emergency reset finds Alefwall's objects only by the provider key.

pub mod companies;
pub mod conflicts;
pub mod counting;
pub mod diary;
pub mod exact;
pub mod explain;
pub mod groups;
pub mod history;
pub mod hours;
pub mod inbound;
pub mod misused;
pub mod parts;
pub mod patient;
pub mod notices;
pub mod often;
pub mod ports;
pub mod programs;
pub mod signature;
pub mod usual;
pub mod verified;
pub mod places;
pub mod ways;
pub mod years;

/// Key of Alefwall's WFP provider. Everything Alefwall creates must carry it.
pub const PROVIDER_KEY: u128 = 0x9a429356_2049_4d34_abe2_25b73854998c;

/// Key of Alefwall's WFP sublayer.
pub const SUBLAYER_KEY: u128 = 0x3b689159_f5be_40c3_af3c_ab174823bd47;

// Always match these names exactly, never by how they begin.

/// The program file.
pub const PROGRAM_FILE: &str = "alefwall.exe";

/// The small icon beside the clock.
pub const TRAY_FILE: &str = "alefwall-tray.exe";

/// The Windows service.
pub const SERVICE_NAME: &str = "Alefwall";

/// The second service, which only applies the rules.
pub const GUARD_NAME: &str = "AlefwallGuard";

/// What the service was going to be called before. Another app is called Porthole,
/// so the reset acts on these only if the program is in one of our own folders.
pub const EARLIER_SERVICE_NAMES: [&str; 2] = ["PortholeFirewall", "Porthole"];

/// Folder for an installed version, inside `%ProgramFiles%`.
pub const INSTALL_FOLDER: &str = "Alefwall";

/// Folder for everybody's history, inside `%ProgramData%`. Only the service writes there.
pub const DATA_FOLDER: &str = "Alefwall";
/// In there, the folder of the guard, which only administrators and Windows get into.
pub const GUARD_FOLDER: &str = "guard";
/// The emergency reset leaves an empty file with this name there. The guard then turns itself off.
pub const RESET_MARK: &str = "was-reset";

/// How the window and the tray icon talk to the service.
pub const PIPE_NAME: &str = r"\\.\pipe\Alefwall";

/// How they talk to the guard.
pub const GUARD_PIPE: &str = r"\\.\pipe\AlefwallGuard";

/// Keeps a second copy of the window from opening.
pub const MUTEX_NAME: &str = r"Local\Alefwall";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_touches_only_our_exact_services() {
        let script = include_str!("../../../Reset-Alefwall.cmd").replace("\r\n", "\n");
        let names: Vec<_> = script
            .split("call :service ")
            .skip(1)
            .map(|rest| rest.lines().next().unwrap())
            .collect();
        assert_eq!(names, ["AlefwallGuard", "Alefwall", "PortholeFirewall", "Porthole"]);
        assert_eq!(names[..2], [GUARD_NAME, SERVICE_NAME]);
        assert_eq!(names[2..], EARLIER_SERVICE_NAMES);

        // It asks whether the service is ours before anything that changes it.
        let asks = script.find("--service \"%SERVICE%\"").expect("check");
        for command in ["sc.exe\" config ", "sc.exe\" stop ", "--end \"%SERVICE%\""] {
            assert!(asks < script.find(command).expect(command));
        }
        // Windows' service tool is only ever given that one checked name.
        for rest in script.split("sc.exe").skip(1) {
            let name = rest
                .trim_start_matches('"')
                .split_whitespace()
                .nth(1)
                .map(|n| n.trim_end_matches("')"));
            assert_eq!(name, Some("\"%SERVICE%\""));
        }
        // Only the tool ends a process, after it has checked whose it is.
        assert!(!script.to_lowercase().contains("taskkill"));
    }

    /// A person's own settings have no say in what runs as administrator.
    #[test]
    fn no_settings_for_cmd_reach_an_administrator_part() {
        let files = [
            include_str!("../../../Reset-Alefwall.cmd"), include_str!("../../../Add-Alefwall.cmd"), include_str!("../../../Remove-Alefwall.cmd"),
            include_str!("../../../tools/program-files.ps1"), include_str!("../../../tools/installer.iss"),
        ];
        let mut starts = 0;
        for (n, file) in files.iter().enumerate() {
            for line in file.lines().map(|line| line.trim().to_lowercase()).filter(|line| !["rem ", "#", ";", "{"].iter().any(|start| line.starts_with(start))) {
                assert!(!line.contains("for /f") && !line.contains("{cmd}"), "{line}");
                assert!(n > 2 || !line.contains('|'), "{line}");
                for (at, _) in line.match_indices("/c ").chain(line.match_indices("/k ")) {
                    assert!(line[..at].ends_with("/e:on /v:off /d /s "), "{line}");
                    starts += 1;
                }
            }
        }
        assert_eq!(starts, 2, "the reset, and adding and removing");
        // Both leave out the same settings for .NET.
        let lists = [("for %%v in (", files[0]), ("$NetSettings = ", files[3])].map(|(start, file)| {
            let line = file.lines().find_map(|line| line.strip_prefix(start)).expect(start);
            line.split([' ', ',', '\'', ')']).map(str::trim).filter(|word| word.contains('_')).collect::<Vec<_>>()
        });
        let names = [
            "COR_ENABLE_PROFILING", "COR_PROFILER", "COR_PROFILER_PATH", "COR_PROFILER_PATH_32", "COR_PROFILER_PATH_64",
            "COMPLUS_Version", "COMPLUS_InstallRoot", "COMPLUS_DefaultVersion", "COMPLUS_BuildFlavor", "COMPLUS_ShimHookLibrary",
            "COMPLUS_JitName", "COMPLUS_AltJit", "COMPLUS_AltJitName", "APPDOMAIN_MANAGER_ASM", "APPDOMAIN_MANAGER_TYPE",
        ];
        assert_eq!(lists, [names, names]);
        assert!(files[0].contains("(COR_ COMPLUS_ APPDOMAIN_MANAGER_)") && files[3].contains("$NetStarts = 'COR_', 'COMPLUS_', 'APPDOMAIN_MANAGER_'"));
    }

    /// Such as "Alefwall (1) & x": a bracket would end a block, and what follows an & would run.
    #[test]
    fn a_folder_with_any_name_breaks_no_script() {
        for script in [include_str!("../../../Reset-Alefwall.cmd"), include_str!("../../../Add-Alefwall.cmd"), include_str!("../../../Remove-Alefwall.cmd"), include_str!("../../../build.cmd"), include_str!("../../../test.cmd")] {
            for line in script.lines().filter(|line| !line.starts_with("rem ")) {
                for path in ["%~", "%RUN%", "%SELF%", "%TOOL%", "%GUARD%", "%SAFE%", "%SYS%", "%__APPDIR__", "%SystemRoot%", "%ProgramFiles%", "%USERPROFILE%", "%PATH%", "%CD%", "%windir%"] {
                    for (at, _) in line.match_indices(path) {
                        assert_eq!(line[..at].matches('"').count() % 2, 1, "not in quotes: {line}");
                    }
                }
            }
        }
    }

    #[test]
    fn keys_never_change() {
        assert_eq!(PROVIDER_KEY, 0x9a429356_2049_4d34_abe2_25b73854998c);
        assert_eq!(SUBLAYER_KEY, 0x3b689159_f5be_40c3_af3c_ab174823bd47);
    }

    #[test]
    fn reset_explains_itself_before_windows_asks() {
        let script = include_str!("../../../Reset-Alefwall.cmd");
        let explained = script
            .find("Windows asks for permission to run this as administrator")
            .expect("explanation");
        let waits = explained + script[explained..].find("pause").expect("pause");
        assert!(waits < script.find("-Verb RunAs").expect("prompt"));
    }

    #[test]
    fn build_makes_the_named_program() {
        let script = include_str!("../../../build.cmd");
        assert!(script.contains(&format!("dist\\{PROGRAM_FILE}")));
    }

    #[test]
    fn keys_are_real_and_different() {
        assert_ne!(PROVIDER_KEY, 0);
        assert_ne!(SUBLAYER_KEY, 0);
        assert_ne!(PROVIDER_KEY, SUBLAYER_KEY);
    }
}

//! A program's file, and when two files are the same app.

pub use alefwall_core::programs::{app as key, small};
use serde::{Deserialize, Serialize};

const LONGEST: usize = 1024;

/// A full path on a drive of this PC, such as `C:\Folder\app.exe`. Windows does not care about
/// capitals, so two that differ only in those are equal.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct File(String);

impl File {
    /// None for anything that is not one plain program file: other PCs, devices, detours and
    /// second streams in a file. Nor for a path with a letter that couldn't be read, because
    /// that leads nowhere, and a rule for it would only look like one.
    pub fn new(path: &str) -> Option<Self> {
        let (drive, rest) = path.split_once(":\\")?;
        let plain = drive.len() == 1
            && drive.starts_with(|c: char| c.is_ascii_alphabetic())
            && path.chars().count() <= LONGEST
            && small(rest).ends_with(".exe")
            && rest.split('\\').all(|part| {
                !part.is_empty() && !part.ends_with(['.', ' ']) && !part.contains(['/', ':', '*', '?', '"', '<', '>', '|']) && !part.chars().any(|c| c.is_control() || c == char::REPLACEMENT_CHARACTER)
            });
        plain.then(|| Self(path.into()))
    }

    pub fn path(&self) -> &str {
        &self.0
    }

    /// What the app is called in the list of rules.
    pub fn key(&self) -> String {
        key(&self.0)
    }

    pub fn same_app(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}

impl PartialEq for File {
    fn eq(&self, other: &Self) -> bool {
        small(&self.0) == small(&other.0)
    }
}

impl Eq for File {}

impl TryFrom<String> for File {
    type Error = &'static str;

    fn try_from(path: String) -> Result<Self, Self::Error> {
        Self::new(&path).ok_or("not a program file on this PC")
    }
}

impl From<File> for String {
    fn from(file: File) -> Self {
        file.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_store_app_is_known_by_its_package() {
        let file = |folder: &str| File::new(&format!(r"C:\Program Files\WindowsApps\{folder}\app\App.exe")).unwrap();
        let app = file("Maker.Talk_1.2.0.0_x64__8wekyb3d8bbwe");
        assert!(app.same_app(&file("Maker.Talk_1.10.7.0_arm64__8wekyb3d8bbwe")), "its next version");
        for other in ["Maker.Mail_1.2.0.0_x64__8wekyb3d8bbwe", "Maker.Talk_1.2.0.0_x64__abcdefghjkmnp", "Maker.Talk.2.0_1.2.0.0_x64__8wekyb3d8bbwe"] {
            assert!(!app.same_app(&file(other)), "{other}");
        }
    }

    #[test]
    fn letters_that_only_look_alike_are_not_the_same() {
        for (one, other) in [("Talk", "Tal\u{212A}"), ("\u{e5}pp", "\u{212B}pp"), ("\u{3c9}", "\u{2126}")] {
            let file = |name| File::new(&format!(r"C:\Apps\{name}\a.exe")).unwrap();
            assert!(file(one) != file(other) && !file(one).same_app(&file(other)), "{other}");
        }
        assert_eq!(small("GRÖßE \u{1F600} ÅÉ"), "größe \u{1F600} åé");
    }

    #[test]
    fn only_plain_program_files() {
        for good in [r"C:\a.exe", r"d:\Some folder\Größe\app 2.EXE", r"C:\Apps\app-1.0.9\x.exe"] {
            assert!(File::new(good).is_some(), "{good}");
        }
        for bad in [
            "", "a.exe", r"\\server\share\a.exe", r"\\?\C:\a.exe", r"C:a.exe", r"C:\a.dll", r"C:\..\a.exe", r"C:\x\.\a.exe", r"C:\x\\a.exe", "C:\\x/a.exe", r"C:\a.exe:b.exe",
            r"C:\*\a.exe", "C:\\x\n\\a.exe", "C:\\x\0.exe", "C:\\x\u{FFFD}\\a.exe", r"CC:\a.exe", r"C:\x \a.exe", r"C:\a.exe.", r"C:\",
        ] {
            assert!(File::new(bad).is_none(), "{bad:?}");
        }
        assert!(File::new(&format!("C:\\{}.exe", "a".repeat(LONGEST))).is_none());
    }

    #[test]
    fn versions_are_one_app_and_other_folders_are_not() {
        let file = |path| File::new(path).unwrap();
        let app = file(r"C:\Talk\app-1.0.1\Talk.exe");
        assert!(app.same_app(&file(r"c:\talk\APP-2.3\talk.exe")) && app != file(r"C:\Talk\app-1.0.2\Talk.exe"));
        assert!(!app.same_app(&file(r"C:\Other\app-1.0.1\Talk.exe")));
        assert!(!app.same_app(&file(r"C:\Talk\app-1.0.1\Update.exe")));
        // Side by side, and not the same.
        assert!(!app.same_app(&file(r"C:\Talk\beta-1.0.1\Talk.exe")));
        assert!(file(r"C:\x\v1.2.3-beta\a.exe").same_app(&file(r"C:\x\v1.2.4\a.exe")));
        for (path, same) in [(r"C:\x\1.2\a.exe", r"c:\x\*\a.exe"), (r"C:\x\Größe.1.2\a.exe", r"c:\x\größe.*\a.exe"), (r"C:\x\a.b\a.exe", r"c:\x\a.b\a.exe"), (r"C:\x\Office16\a.exe", r"c:\x\office16\a.exe")] {
            assert_eq!(key(path), same);
        }
        assert!(!file(r"C:\x\tool-1.0.exe").same_app(&file(r"C:\x\tool-2.0.exe")), "a version in the file's own name");
    }
}

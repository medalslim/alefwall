//! Opens a program's file by exactly the path that Windows gave for it. Opened the ordinary way,
//! some paths are changed first, and then another file answers.

use std::{
    ffi::{OsStr, OsString},
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};

/// Stands for a letter that is broken or can't be shown.
const BROKEN: char = '\u{fffd}';

/// Said wherever such a program is shown.
pub const ODD: &str = "Its path is made to look like another one, so its file wasn't checked.";

/// The path as text, always on one line.
pub fn text(path: &Path) -> String {
    // Nearly all of them, and there can be thousands in each look.
    if let Some(plain) = path.to_str().filter(|path| path.is_ascii() && !path.bytes().any(|byte| byte.is_ascii_control())) {
        return plain.into();
    }
    char::decode_utf16(path.as_os_str().encode_wide()).map(|c| c.ok().filter(|c| !c.is_control()).unwrap_or(BROKEN)).collect()
}

/// It could be taken for another path, by Windows or by a person.
pub fn is_odd(path: &str) -> bool {
    let (mut colons, mut before) = (0, b'\\');
    for &byte in path.as_bytes() {
        if matches!(byte, b'/' | ..b' ' | 127) || byte == b'\\' && matches!(before, b'.' | b' ') {
            return true;
        }
        colons += u32::from(byte == b':');
        before = byte;
    }
    let stream = colons > 1 && path.as_bytes().get(1) == Some(&b':');
    stream || matches!(before, b'.' | b' ') || !path.is_ascii() && path.contains(|c: char| c == BROKEN || c.is_control())
}

/// The path that opens this very file and no other. None if there is none.
pub fn open_as(path: &Path) -> Option<PathBuf> {
    let whole = text(path);
    if is_odd(&whole) {
        return None;
    }
    let drive = matches!(whole.as_bytes(), [letter, b':', b'\\', ..] if letter.is_ascii_alphabetic());
    let (start, rest): (&str, &OsStr) = if drive { ("\\\\?\\", path.as_os_str()) } else { ("\\\\?\\UNC\\", whole.strip_prefix("\\\\").filter(|rest| !rest.starts_with(['?', '.', '\\']))?.as_ref()) };
    let mut exact = OsString::from(start);
    exact.push(rest);
    Some(exact.into())
}

#[cfg(test)]
mod tests {
    use std::{fs, os::windows::ffi::OsStringExt};

    use super::*;
    use crate::{signature::{self, Stamp}, verified::Signature};

    #[test]
    fn a_path_that_looks_like_another_is_noticed() {
        for fine in ["C:\\Program Files (x86)\\Größe 1.2\\a b.exe", "C:\\.tools\\a", "\\\\pc\\share\\a.exe", "\\Device\\Mup\\pc\\a.exe", "System", ""] {
            assert!(!is_odd(fine), "{fine}");
        }
        for odd in ["C:\\Windows.\\a.exe", "C:\\x \\a.exe", "C:\\x\\a.exe.", "C:\\x\\a.exe ", "C:\\x\\..\\a.exe", "C:\\x\\a.exe:b.exe", "C:\\x/a.exe", "C:\\x\\a\nb.exe", "C:\\x\\a\u{fffd}.exe", "C:\\x\\a\u{85}.exe"] {
            assert!(is_odd(odd) && open_as(odd.as_ref()).is_none(), "{odd:?}");
        }
        let broken = OsString::from_wide(&[0x43, 0x3a, 0x5c, 0xd800, 0x61]);
        assert!(is_odd(&text(broken.as_ref())) && open_as(broken.as_ref()).is_none());
        assert_eq!(text("C:\\a\tb\u{7f}\\Größe\u{85}.exe".as_ref()), "C:\\a\u{fffd}b\u{fffd}\\Größe\u{fffd}.exe");
        assert_eq!(text("C:\\a\tb\u{7f}.exe".as_ref()), "C:\\a\u{fffd}b\u{fffd}.exe");
        let as_is = |path: &str| open_as(path.as_ref()).map(|path| path.into_os_string().into_string().unwrap());
        assert_eq!(as_is("C:\\a\\b.exe").as_deref(), Some("\\\\?\\C:\\a\\b.exe"));
        assert_eq!(as_is("\\\\pc\\share\\b.exe").as_deref(), Some("\\\\?\\UNC\\pc\\share\\b.exe"));
        // Opened as they are, these would begin in some folder of this drive.
        for other in ["\\Device\\HarddiskVolume9\\a.exe", "a.exe", "C:a.exe", "\\\\?\\C:\\a.exe", "\\\\.\\pipe\\a", ""] {
            assert_eq!(as_is(other), None, "{other}");
        }
    }

    /// Our own small program beside a signed one, in a temporary folder. Nothing is started.
    #[test]
    fn another_files_signature_is_never_shown() {
        let folder = std::env::temp_dir().join(format!("alefwall-exact-{}", std::process::id()));
        fs::create_dir_all(folder.join("app")).unwrap();
        let there = |name: &str| PathBuf::from(format!("{}\\{name}", folder.display()));
        let just = |path: &Path| PathBuf::from(format!("\\\\?\\{}", path.display()));
        let signed = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("explorer.exe");
        let ours = std::env::current_exe().unwrap();
        for name in ["test.exe", "app\\test.exe"] {
            fs::copy(&signed, there(name)).unwrap();
            assert!(matches!(signature::check(&there(name)), Signature::Valid(_)));
        }
        fs::create_dir(just(&there("app."))).unwrap();
        let odd = ["test.exe.", "test.exe ", "app.\\test.exe"].map(there);
        for path in &odd {
            fs::copy(&ours, just(path)).unwrap();
            // Opened the ordinary way, Windows gives the other file.
            assert_eq!(fs::metadata(path).unwrap().len(), fs::metadata(&signed).unwrap().len(), "{path:?}");
            assert_eq!((signature::check(path), Stamp::of(path)), (Signature::Unknown, None), "{path:?}");
        }
        for path in &odd {
            fs::remove_file(just(path)).unwrap();
        }
        fs::remove_dir(just(&there("app."))).unwrap();
        fs::remove_dir_all(&folder).unwrap();
    }
}

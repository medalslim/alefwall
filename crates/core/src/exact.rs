//! Opens a program's file by exactly the path that Windows gave for it. Opened the ordinary way,
//! some paths are changed first, and then another file answers.

use std::{
    fs::File,
    os::windows::{ffi::OsStrExt, io::{AsRawHandle, FromRawHandle}},
    path::{Path, PathBuf},
};

use windows::{
    Wdk::{
        Foundation::OBJECT_ATTRIBUTES,
        Storage::FileSystem::{FILE_DIRECTORY_FILE, FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_SYNCHRONOUS_IO_NONALERT, NTCREATEFILE_CREATE_OPTIONS, NtCreateFile, NtOpenSymbolicLinkObject, NtQuerySymbolicLinkObject},
    },
    Win32::{
        Foundation::{CloseHandle, HANDLE, OBJ_CASE_INSENSITIVE, UNICODE_STRING},
        Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_ACCESS_RIGHTS, FILE_CASE_SENSITIVE_INFO, FILE_NAME_OPENED, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_MODE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileCaseSensitiveInfo,
            GETFINALPATHNAMEBYHANDLE_FLAGS, GetFileInformationByHandle, GetFileInformationByHandleEx, GetFinalPathNameByHandleW, SYNCHRONIZE, VOLUME_NAME_NT,
        },
        System::IO::IO_STATUS_BLOCK,
    },
    core::PWSTR,
};

use crate::programs::small;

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

enum Place<'a> {
    /// A drive letter with its colon, and what follows it.
    Drive(&'a str, &'a str),
    Network(&'a str),
}

fn place(path: &str) -> Option<Place<'_>> {
    match path.as_bytes() {
        _ if is_odd(path) => None,
        [letter, b':', b'\\', ..] if letter.is_ascii_alphabetic() => Some(Place::Drive(&path[..2], &path[2..])),
        _ => path.strip_prefix("\\\\").filter(|rest| !rest.starts_with(['?', '.', '\\'])).map(Place::Network),
    }
}

/// Whether a file could be opened by this path. It isn't looked for.
pub fn is_exact(path: &Path) -> bool {
    place(&text(path)).is_some()
}

/// Windows' own name for a drive such as `C:`, from the list that only administrators change.
/// Each account has another list before it, which its programs can change.
pub fn device(drive: &str) -> Option<String> {
    let (mut name, mut link) = (wide(&format!("\\GLOBAL??\\{drive}")), HANDLE::default());
    let mut found = [0u16; 512];
    let mut target = UNICODE_STRING { Length: 0, MaximumLength: size_of_val(&found) as u16, Buffer: PWSTR(found.as_mut_ptr()) };
    // SAFETY: the names outlive the calls, and the buffer is as long as stated.
    let read = unsafe {
        named(&mut name, |about| NtOpenSymbolicLinkObject(&mut link, 1, about).is_ok())?.then_some(())?;
        let read = NtQuerySymbolicLinkObject(link, &mut target, None).is_ok();
        let _ = CloseHandle(link);
        read
    };
    let length = usize::from(target.Length) / 2;
    // A letter can also stand for a folder. No program's name begins with that.
    read.then(|| String::from_utf16(&found[..length]).ok()).flatten().filter(|name| name.starts_with("\\Device\\"))
}

/// Opens this very file for reading, or nothing. Not one behind a link or a redirected drive.
pub fn open(path: &Path) -> Option<File> {
    open_for(path, 0x8000_0000, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
}

pub fn open_for(path: &Path, access: u32, share: FILE_SHARE_MODE) -> Option<File> {
    reach(&text(path), access, share, FILE_NON_DIRECTORY_FILE)
}

fn reach(path: &str, access: u32, share: FILE_SHARE_MODE, kind: NTCREATEFILE_CREATE_OPTIONS) -> Option<File> {
    let (name, real) = match place(path)? {
        Place::Drive(drive, rest) => (format!("\\GLOBAL??\\{path}"), Some(device(drive)? + rest)),
        Place::Network(rest) => (format!("\\Device\\Mup\\{rest}"), None),
    };
    let (mut name, mut file, mut done) = (wide(&name), HANDLE::default(), IO_STATUS_BLOCK::default());
    // Windows doesn't let anyone wait for the folder of the Store apps, and a question about a
    // folder needs no waiting.
    let (wait, how) = if kind == FILE_DIRECTORY_FILE { (0, Default::default()) } else { (SYNCHRONIZE.0, FILE_SYNCHRONOUS_IO_NONALERT) };
    let access = FILE_ACCESS_RIGHTS(access | FILE_READ_ATTRIBUTES.0 | wait);
    let options = how | kind;
    // SAFETY: everything outlives the call, and the new handle belongs to `File` alone.
    let file = unsafe {
        named(&mut name, |about| NtCreateFile(&mut file, access, about, &mut done, None, Default::default(), share, FILE_OPEN, options, None, 0).is_ok())?.then_some(())?;
        File::from_raw_handle(file.0)
    };
    real.is_none_or(|real| opened(&file).is_some_and(|opened| small(&opened) == small(&real))).then_some(file)
}

/// Where an open file really is, from Windows itself.
fn opened(file: &File) -> Option<String> {
    let mut name = vec![0; 32 * 1024];
    let how = GETFINALPATHNAMEBYHANDLE_FLAGS(VOLUME_NAME_NT.0 | FILE_NAME_OPENED.0);
    // SAFETY: the handle is open, and Windows gets the buffer with its length.
    let length = unsafe { GetFinalPathNameByHandleW(HANDLE(file.as_raw_handle()), &mut name, how) } as usize;
    String::from_utf16(name.get(..length).filter(|name| !name.is_empty())?).ok()
}

/// The path to hand to the parts of Windows that open files by themselves. None if it leads to
/// another file than `open`.
pub fn open_as(path: &Path) -> Option<PathBuf> {
    let file = open_for(path, 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)?;
    let same = PathBuf::from(match place(&text(path))? {
        Place::Drive(..) => format!("\\\\?\\{}", text(path)),
        Place::Network(rest) => format!("\\\\?\\UNC\\{rest}"),
    });
    let other = std::os::windows::fs::OpenOptionsExt::access_mode(&mut File::options(), FILE_READ_ATTRIBUTES.0).open(&same).ok()?;
    (number(&file)? == number(&other)?).then_some(same)
}

/// Whether another program could lie beside this one under a name that differs only in
/// capitals. Unclear counts as yes.
pub fn capitals_matter(path: &Path) -> bool {
    let whole = text(path);
    let Some(Place::Drive(_, rest)) = place(&whole) else { return true };
    let folders = rest.match_indices('\\').map(|(at, _)| &whole[..2 + at.max(1)]);
    folders.into_iter().any(|folder| {
        let mut about = FILE_CASE_SENSITIVE_INFO::default();
        let size = size_of_val(&about) as u32;
        let folder = reach(folder, FILE_READ_ATTRIBUTES.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, FILE_DIRECTORY_FILE);
        // SAFETY: the handle is open, and the buffer is of the kind and size that Windows is told.
        folder.is_none_or(|folder| unsafe { GetFileInformationByHandleEx(HANDLE(folder.as_raw_handle()), FileCaseSensitiveInfo, (&raw mut about).cast(), size) }.is_err() || about.Flags & 1 != 0)
    })
}

/// No two files have the same at one time.
fn number(file: &File) -> Option<[u32; 3]> {
    let mut about = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open, and the buffer is of the kind that Windows is told.
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut about).ok()? };
    Some([about.dwVolumeSerialNumber, about.nFileIndexHigh, about.nFileIndexLow])
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// Calls `with` with a name in Windows' own form. None if it is too long for one.
fn named<T>(name: &mut [u16], with: impl FnOnce(&OBJECT_ATTRIBUTES) -> T) -> Option<T> {
    let length = u16::try_from(size_of_val(name)).ok()?;
    let name = UNICODE_STRING { Length: length, MaximumLength: length, Buffer: PWSTR(name.as_mut_ptr()) };
    Some(with(&OBJECT_ATTRIBUTES { Length: size_of::<OBJECT_ATTRIBUTES>() as u32, ObjectName: &name, Attributes: OBJ_CASE_INSENSITIVE, ..Default::default() }))
}

#[cfg(test)]
mod tests {
    use std::{ffi::OsString, fs, os::windows::ffi::OsStringExt};

    use super::*;
    use crate::{signature::{self, Stamp}, verified::Signature};

    #[test]
    fn store_apps_are_no_special_case() {
        let programs = PathBuf::from(std::env::var_os("ProgramFiles").unwrap());
        assert!(!capitals_matter(&programs.join("any.exe")));
        if programs.join("WindowsApps").exists() {
            assert!(!capitals_matter(&programs.join("WindowsApps").join("any.exe")));
        }
        assert!(capitals_matter(&programs.join("no such folder").join("any.exe")), "unclear");
    }

    #[test]
    fn a_path_that_looks_like_another_is_noticed() {
        for fine in ["C:\\Program Files (x86)\\Größe 1.2\\a b.exe", "C:\\.tools\\a", "\\\\pc\\share\\a.exe", "\\Device\\Mup\\pc\\a.exe", "System", ""] {
            assert!(!is_odd(fine), "{fine}");
        }
        for odd in ["C:\\Windows.\\a.exe", "C:\\x \\a.exe", "C:\\x\\a.exe.", "C:\\x\\a.exe ", "C:\\x\\..\\a.exe", "C:\\x\\a.exe:b.exe", "C:\\x/a.exe", "C:\\x\\a\nb.exe", "C:\\x\\a\u{fffd}.exe", "C:\\x\\a\u{85}.exe"] {
            assert!(is_odd(odd) && !is_exact(odd.as_ref()), "{odd:?}");
        }
        let broken = OsString::from_wide(&[0x43, 0x3a, 0x5c, 0xd800, 0x61]);
        assert!(is_odd(&text(broken.as_ref())) && !is_exact(broken.as_ref()));
        assert_eq!(text("C:\\a\tb\u{7f}\\Größe\u{85}.exe".as_ref()), "C:\\a\u{fffd}b\u{fffd}\\Größe\u{fffd}.exe");
        assert_eq!(text("C:\\a\tb\u{7f}.exe".as_ref()), "C:\\a\u{fffd}b\u{fffd}.exe");
        assert!(is_exact("C:\\a\\b.exe".as_ref()) && is_exact("\\\\pc\\share\\b.exe".as_ref()));
        // Opened as they are, these would begin in some folder of this drive.
        for other in ["\\Device\\HarddiskVolume9\\a.exe", "a.exe", "C:a.exe", "\\\\?\\C:\\a.exe", "\\\\.\\pipe\\a", ""] {
            assert!(!is_exact(other.as_ref()) && open(other.as_ref()).is_none(), "{other}");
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
            // This is what made it possible.
            assert_eq!(fs::metadata(path).unwrap().len(), fs::metadata(&signed).unwrap().len(), "{path:?}");
            assert_eq!((signature::check(path), Stamp::of(path)), (Signature::Unknown, None), "{path:?}");
        }
        for path in &odd {
            fs::remove_file(just(path)).unwrap();
        }
        fs::remove_dir(just(&there("app."))).unwrap();
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_link_to_another_folder_is_not_followed() {
        let folder = std::env::temp_dir().join(format!("alefwall-link-{}", std::process::id()));
        fs::create_dir_all(folder.join("app")).unwrap();
        fs::write(folder.join("app\\test.exe"), "abc").unwrap();
        let link = folder.join("link");
        assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).args([&link, &folder.join("app")]).output().unwrap().status.success());
        assert!(open(&folder.join("app\\test.exe")).is_some() && open_as(&folder.join("APP\\Test.exe")).is_some());
        assert!(link.join("test.exe").is_file() && open(&link.join("test.exe")).is_none() && open_as(&link.join("test.exe")).is_none());
        assert!(open(&folder.join("app")).is_none(), "a folder is no program");
        assert!(!capitals_matter(&folder.join("app\\test.exe")) && capitals_matter(&folder.join("gone\\test.exe")) && capitals_matter(&link.join("test.exe")));
        // Windows only does this where its Linux part was once turned on, or for an administrator.
        let set = |to: &str| std::process::Command::new("fsutil").args(["file", "setCaseSensitiveInfo"]).arg(folder.join("app")).arg(to).output().is_ok_and(|done| done.status.success());
        fs::remove_file(folder.join("app\\test.exe")).unwrap();
        if set("enable") {
            assert!(capitals_matter(&folder.join("app\\test.exe")) && !capitals_matter(&folder.join("test.exe")));
        } else {
            eprintln!("NOT TESTED: this PC doesn't let us make such a folder");
        }
        fs::remove_dir(&link).unwrap();
        fs::remove_dir_all(&folder).unwrap();
    }

    #[link(name = "ntdll", kind = "raw-dylib")]
    unsafe extern "system" {
        fn NtCreateDirectoryObject(folder: *mut HANDLE, access: u32, about: *const OBJECT_ATTRIBUTES) -> i32;
        fn NtCreateSymbolicLinkObject(link: *mut HANDLE, access: u32, about: *const OBJECT_ATTRIBUTES, target: *const UNICODE_STRING) -> i32;
        fn NtSetInformationProcess(process: HANDLE, what: i32, value: *const HANDLE, size: u32) -> i32;
    }

    /// Gives this one process its own list of drives, in which two names lead to `folder`. The
    /// list is gone when the process ends, and no other one ever sees it.
    fn redirect(folder: &str) {
        let about = OBJECT_ATTRIBUTES { Length: size_of::<OBJECT_ATTRIBUTES>() as u32, ..Default::default() };
        let mut list = HANDLE::default();
        // SAFETY: everything outlives the calls. -1 stands for this process.
        unsafe {
            assert_eq!(NtCreateDirectoryObject(&mut list, 0xf_000f, &about), 0);
            // Windows takes note of a drive only when the list is already in use.
            assert_eq!(NtSetInformationProcess(HANDLE(-1isize as _), 23, &list, 8), 0);
            for name in ["C:", "GLOBALROOT"] {
                let (mut name, mut target) = (wide(name), wide(folder));
                let target = UNICODE_STRING { Length: size_of_val(&target[..]) as u16, MaximumLength: size_of_val(&target[..]) as u16, Buffer: PWSTR(target.as_mut_ptr()) };
                let mut link = HANDLE::default();
                let made = named(&mut name, |about| NtCreateSymbolicLinkObject(&mut link, 0xf_0001, &OBJECT_ATTRIBUTES { RootDirectory: list, ..*about }, &target));
                assert_eq!(made, Some(0));
            }
        }
    }

    #[test]
    #[ignore = "started by the next one, in a process of its own"]
    fn with_drives_of_its_own() {
        let folder = PathBuf::from(std::env::var_os("ALEFWALL_TEST_FOLDER").unwrap());
        let (ours, theirs) = (folder.join("app\\ours.exe"), folder.join("app\\theirs.exe"));
        let size = |file: Option<File>| file.and_then(|file| file.metadata().ok()).map(|about| about.len());
        let (one, other) = (size(open(&ours)).unwrap(), size(open(&theirs)).unwrap());
        let (stamp, device) = (Stamp::of(&ours), device("C:"));
        assert_eq!(signature::check(&ours), Signature::None);
        assert!(matches!(signature::check(&theirs), Signature::Valid(_)));
        redirect(&format!("{}{}\\fake", device.as_ref().unwrap(), &folder.to_str().unwrap()[2..]));
        // Windows' ordinary way now finds the other file, for both.
        assert_eq!((fs::metadata(&ours).unwrap().len(), fs::metadata(&theirs).unwrap().len()), (other, one));
        assert_eq!((size(open(&ours)), size(open(&theirs))), (Some(one), Some(other)));
        assert_eq!((super::device("C:"), Stamp::of(&ours)), (device, stamp));
        // Windows' own list of signatures may be out of reach now, but the files don't swap.
        assert!(matches!(signature::check(&ours), Signature::None | Signature::Unknown));
        assert!(matches!(signature::check(&theirs), Signature::Valid(_) | Signature::Unknown));
        assert_eq!((open_as(&ours), open_as(&theirs)), (None, None), "Windows would read another file");
    }

    #[test]
    fn a_redirected_drive_never_shows_another_file() {
        let folder = std::env::temp_dir().join(format!("alefwall-drive-{}", std::process::id()));
        let fake = PathBuf::from(format!("{}\\fake{}\\app", folder.display(), &folder.to_str().unwrap()[2..]));
        let signed = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("explorer.exe");
        let me = std::env::current_exe().unwrap();
        fs::create_dir_all(&fake).unwrap();
        fs::create_dir_all(folder.join("app")).unwrap();
        for (from, to) in [(&me, folder.join("app\\ours.exe")), (&signed, folder.join("app\\theirs.exe")), (&signed, fake.join("ours.exe")), (&me, fake.join("theirs.exe"))] {
            fs::copy(from, to).unwrap();
        }
        let done = std::process::Command::new(&me).args(["--exact", "exact::tests::with_drives_of_its_own", "--ignored", "--nocapture"]).env("ALEFWALL_TEST_FOLDER", &folder).output().unwrap();
        fs::remove_dir_all(&folder).unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
        assert!(String::from_utf8_lossy(&done.stdout).contains("1 passed"));
    }
}

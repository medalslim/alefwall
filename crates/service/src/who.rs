//! Who is at the other end of the pipe. It has to be one of our own programs: in this very
//! folder, which only administrators can change, and with the fingerprint from our list.

use std::{
    fs::File,
    io::Read,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use alefwall_core::{PIPE_NAME, exact::open_for};
use alefwall_watch::net;
use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, HLOCAL, LocalFree},
        Security::{
            ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, Authorization::{ConvertSidToStringSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT},
            DACL_SECURITY_INFORMATION, GetAce, INHERIT_ONLY_ACE, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
        },
        Security::Cryptography::{BCRYPT_HASH_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptHashData},
        Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ},
        System::SystemServices::{ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE},
    },
    core::{HSTRING, PWSTR},
};

use crate::LIST_FILE;

/// Windows itself, administrators, and the part of Windows that installs its updates.
const TRUSTED: [&str; 3] = ["S-1-5-18", "S-1-5-32-544", "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464"];
/// Rights to change something: write or add, delete, change the rights, take over, and the
/// general ones for writing or everything.
const CHANGE: u32 = 0x2 | 0x4 | 0x10 | 0x40 | 0x100 | 0x1_0000 | 0x4_0000 | 0x8_0000 | 0x1000_0000 | 0x4000_0000;
/// What lets others move, rename or take over what lies in a folder. To add something new there
/// isn't enough for that.
const MOVE: u32 = 0x40 | 0x1_0000 | 0x4_0000 | 0x8_0000 | 0x1000_0000 | 0x4000_0000;
/// Our programs are far smaller.
const LARGEST: u64 = 200 * 1024 * 1024;

/// Our programs, where they lie, and the pipe they meet at.
#[derive(Clone, Debug)]
pub struct Team {
    pub folder: PathBuf,
    pub pipe: String,
    /// Whether the folder has to be closed to ordinary programs. Only tests do without.
    pub guarded: bool,
}

impl Team {
    pub fn here() -> Option<Self> {
        let folder = std::env::current_exe().ok()?.parent()?.to_path_buf();
        Some(Self { folder, pipe: PIPE_NAME.into(), guarded: true })
    }

    #[cfg(feature = "trial")]
    pub fn practice(folder: PathBuf, pipe: String) -> Self {
        Self { folder, pipe, guarded: false }
    }

    /// Whether this process runs one of these files of ours, unchanged.
    pub fn knows(&self, pid: u32, files: &[&str]) -> bool {
        let Some(path) = net::program(pid) else { return false };
        let same = |file: &&&str| path.as_os_str().eq_ignore_ascii_case(self.folder.join(file).as_os_str());
        files.iter().find(same).is_some_and(|file| self.is_whole(file))
    }

    /// Whether a file of ours is the one on the list, and out of others' reach.
    pub fn is_whole(&self, file: &str) -> bool {
        let (path, list) = (self.folder.join(file), self.folder.join(LIST_FILE));
        if self.guarded && ![&self.folder, &path, &list].iter().all(|path| only_administrators_change(path)) {
            return false;
        }
        let expected = std::fs::read_to_string(list).ok().and_then(|list| listed(&list, file));
        expected.is_some_and(|expected| fingerprint(&path) == Some(expected))
    }
}

/// The fingerprint of one file in the list.
fn listed(list: &str, file: &str) -> Option<String> {
    let mut found = list.lines().filter_map(|line| {
        let (print, name) = line.split_once(' ')?;
        let right = print.len() == 64 && print.bytes().all(|b| b.is_ascii_hexdigit());
        (right && name.strip_prefix('*').unwrap_or(name.trim_start()) == file).then(|| print.to_lowercase())
    });
    // Twice the same name would leave it open which one counts.
    found.next().filter(|_| found.next().is_none())
}

/// SHA-256 of the whole file, in small letters. None if it is too large to be read as a whole,
/// because what lies behind could change unnoticed.
pub fn fingerprint(path: &Path) -> Option<String> {
    fingerprint_up_to(path, LARGEST)
}

fn fingerprint_up_to(path: &Path, largest: u64) -> Option<String> {
    let file = open_for(path, 0x8000_0000, FILE_SHARE_READ)?;
    let mut file = file.take(largest + 1);
    let mut hash = BCRYPT_HASH_HANDLE::default();
    let mut print = [0; 32];
    // SAFETY: the hash is made here, and given back below in every case.
    unsafe {
        BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut hash, None, None, 0).ok().ok()?;
        let mut buffer = vec![0; 64 * 1024];
        let mut add = || loop {
            match file.read(&mut buffer).ok()? {
                0 if file.limit() == 0 => return None,
                0 => return BCryptFinishHash(hash, &mut print, 0).ok().ok(),
                count => BCryptHashData(hash, &buffer[..count], 0).ok().ok()?,
            }
        };
        let done = add();
        let _ = BCryptDestroyHash(hash);
        done?;
    }
    Some(print.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Whether only administrators and Windows can change this file or folder. A link counts as
/// no, and so does everything unclear.
pub fn only_administrators_change(path: &Path) -> bool {
    only_these_change(path, &[])
}

/// Whether only administrators and Windows can put another file at this path. Whoever can move
/// any of the folders above it could do that too.
pub fn only_administrators_replace(path: &Path) -> bool {
    let above: Vec<_> = path.ancestors().skip(1).filter(|folder| folder.file_name().is_some()).collect();
    let Some((folder, higher)) = above.split_first() else { return false };
    only_administrators_change(path) && only_administrators_change(folder) && higher.iter().all(|folder| nobody_may(folder, &[], MOVE))
}

/// The same, with others who may.
pub fn only_these_change(path: &Path, others: &[&str]) -> bool {
    nobody_may(path, others, CHANGE)
}

fn nobody_may(path: &Path, others: &[&str], what_not: u32) -> bool {
    let link = File::options()
        .access_mode(0x80)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
        .and_then(|file| file.metadata())
        .map(|about| std::os::windows::fs::MetadataExt::file_attributes(&about) & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0);
    if link.unwrap_or(true) {
        return false;
    }
    let (mut owner, mut rules) = (PSID::default(), std::ptr::null_mut::<ACL>());
    let mut all = PSECURITY_DESCRIPTOR::default();
    // SAFETY: Windows makes the description; `owner` and `rules` point into it, and it is
    // given back after they were read.
    unsafe {
        let what = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
        let asked = GetNamedSecurityInfoW(&HSTRING::from(path), SE_FILE_OBJECT, what, Some(&mut owner), None, Some(&mut rules), None, &mut all);
        let closed = asked == ERROR_SUCCESS && trusted(owner, &[]) && !rules.is_null() && closed(rules, others, what_not);
        LocalFree(Some(HLOCAL(all.0)));
        closed
    }
}

/// # Safety
/// The list must be a valid one.
unsafe fn closed(rules: *const ACL, others: &[&str], what_not: u32) -> bool {
    // SAFETY: the caller's promise, and Windows gives only entries that are there.
    unsafe {
        (0..u32::from((*rules).AceCount)).all(|at| {
            let mut entry = std::ptr::null_mut();
            if GetAce(rules, at, &mut entry).is_err() {
                return false;
            }
            let head = &*entry.cast::<ACE_HEADER>();
            if u32::from(head.AceFlags) & INHERIT_ONLY_ACE.0 != 0 || u32::from(head.AceType) == ACCESS_DENIED_ACE_TYPE {
                return true;
            }
            if u32::from(head.AceType) != ACCESS_ALLOWED_ACE_TYPE {
                return false;
            }
            let allows = &*entry.cast::<ACCESS_ALLOWED_ACE>();
            allows.Mask & what_not == 0 || trusted(PSID((&raw const allows.SidStart).cast_mut().cast()), others)
        })
    }
}

/// # Safety
/// It must be a valid one or null.
unsafe fn trusted(sid: PSID, others: &[&str]) -> bool {
    // SAFETY: the caller's promise.
    unsafe { text(sid) }.is_some_and(|sid| TRUSTED.iter().chain(others).any(|one| *one == sid))
}

/// A person's or group's number in Windows, as text.
///
/// # Safety
/// It must be a valid one or null.
pub unsafe fn text(sid: PSID) -> Option<String> {
    if sid.0.is_null() {
        return None;
    }
    let mut out = PWSTR::null();
    // SAFETY: Windows makes the text, and it is given back after it was read.
    unsafe {
        ConvertSidToStringSidW(sid, &mut out).ok()?;
        let text = out.to_string().ok();
        LocalFree(Some(HLOCAL(out.0.cast())));
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_read_strictly() {
        let (a, b) = ("a".repeat(64), "B".repeat(64));
        let list = format!("{a} *one.exe\n{b}  two.exe\nshort *three.exe\n{a} *four.exe\n{b} *four.exe\n");
        assert_eq!(listed(&list, "one.exe"), Some(a));
        assert_eq!(listed(&list, "two.exe"), Some(b.to_lowercase()));
        for none in ["three.exe", "four.exe", "five.exe", "ne.exe", ""] {
            assert_eq!(listed(&list, none), None, "{none}");
        }
    }

    #[test]
    fn fingerprints_are_the_usual_ones() {
        let file = std::env::temp_dir().join(format!("alefwall-print-{}", std::process::id()));
        std::fs::write(&file, "abc").unwrap();
        assert_eq!(fingerprint(&file).as_deref(), Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
        assert_eq!(fingerprint_up_to(&file, 3), fingerprint(&file));
        assert_eq!(fingerprint_up_to(&file, 2), None, "never of a part only");
        assert!(!only_administrators_change(&file), "a person's own file");
        assert!(!only_administrators_replace(&file));
        let windows = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        assert!(only_administrators_replace(&windows.join("System32\\svchost.exe")));
        // Anyone may make folders in here, and nobody can move Windows' own.
        let shared = std::path::PathBuf::from(std::env::var_os("ProgramData").unwrap());
        assert!(!only_administrators_change(&shared) && nobody_may(&shared, &[], MOVE));
        assert!(!nobody_may(&std::env::temp_dir(), &[], MOVE));
        std::fs::remove_file(&file).unwrap();
        assert_eq!(fingerprint(&file), None);
        assert!(!only_administrators_change(&file));
    }

    #[test]
    fn windows_own_files_are_out_of_reach() {
        for path in ["C:\\Program Files\\Common Files", "C:\\Windows\\System32\\notepad.exe"] {
            assert!(only_administrators_change(Path::new(path)), "{path}");
        }
        assert!(!only_administrators_change(Path::new("C:\\Users\\Public")));
        assert!(!only_administrators_change(Path::new("C:\\ProgramData")), "everyone may add folders there");
    }
}

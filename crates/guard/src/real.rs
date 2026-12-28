//! Where a program's file really is. Links and short names can make one file look like another,
//! and the guard opens nothing that lies on another PC.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use alefwall_core::patient;
use alefwall_rules::File;
use windows::{Win32::Storage::FileSystem::GetDriveTypeW, core::HSTRING};

/// Links on the way to one file.
const MOST_LINKS: usize = 8;
/// What Windows calls drives that can be taken out, built-in ones, and ones in memory.
const DRIVES_HERE: [u32; 3] = [2, 3, 6];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Missing,
    /// It can't be looked at, or that takes too long.
    Unreadable,
    /// It leads somewhere else than to a file on this PC.
    Refused,
}

impl From<io::Error> for Why {
    fn from(e: io::Error) -> Self {
        if e.kind() == io::ErrorKind::NotFound { Self::Missing } else { Self::Unreadable }
    }
}

pub fn real(file: &File) -> Result<File, Why> {
    let mine = file.clone();
    patient::look(file.path(), move || find(&mine)).unwrap_or(Err(Why::Unreadable))
}

fn find(file: &File) -> Result<File, Why> {
    let path = walk(file.path())?;
    if !fs::symlink_metadata(&path)?.is_file() {
        return Err(Why::Refused);
    }
    // Now only short names and capitals are left to be put right.
    let path = fs::canonicalize(path)?;
    path.to_str().and_then(|path| path.strip_prefix(r"\\?\")).and_then(File::new).ok_or(Why::Refused)
}

/// Fine if this folder, or what links in its path lead to, lies on this PC.
pub fn is_here(folder: &str) -> Result<(), Why> {
    let mine = folder.to_string();
    patient::look(folder, move || walk(&mine).map(drop)).unwrap_or(Err(Why::Unreadable))
}

/// Goes from folder to folder and follows links by itself, so that Windows is never sent to
/// another PC.
fn walk(path: &str) -> Result<PathBuf, Why> {
    let (mut at, mut todo) = split(path)?;
    let mut links = 0;
    while let Some(part) = todo.pop() {
        if part == ".." {
            at.pop();
            continue;
        }
        // Windows would leave these out and take another folder.
        if part.ends_with(['.', ' ']) {
            return Err(Why::Refused);
        }
        let next = at.join(part);
        if !fs::symlink_metadata(&next)?.is_symlink() {
            at = next;
            continue;
        }
        links += 1;
        let to = fs::read_link(&next)?;
        let to = to.to_str().filter(|_| links <= MOST_LINKS).ok_or(Why::Refused)?;
        let whole = to.strip_prefix(r"\\?\").or_else(|| to.strip_prefix(r"\??\"));
        let to = whole.unwrap_or(to);
        if whole.is_some() || to.contains(':') {
            let (root, mut more) = split(to)?;
            at = root;
            todo.append(&mut more);
        } else if to.starts_with(['\\', '/']) {
            return Err(Why::Refused);
        } else {
            todo.extend(parts(to));
        }
    }
    Ok(at)
}

/// The drive, and the parts after it with the first one last.
fn split(path: &str) -> Result<(PathBuf, Vec<String>), Why> {
    let (drive, rest) = path.split_once(":\\").filter(|(drive, _)| drive.len() == 1 && drive.starts_with(|c: char| c.is_ascii_alphabetic())).ok_or(Why::Refused)?;
    let root = format!("{drive}:\\");
    // SAFETY: plain call.
    let kind = unsafe { GetDriveTypeW(&HSTRING::from(root.as_str())) };
    if kind == 1 {
        return Err(Why::Missing);
    }
    if !DRIVES_HERE.contains(&kind) {
        return Err(Why::Refused);
    }
    Ok((Path::new(&root).into(), parts(rest)))
}

fn parts(path: &str) -> Vec<String> {
    path.split(['\\', '/']).filter(|part| !part.is_empty() && *part != ".").map(Into::into).rev().collect()
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    #[test]
    fn a_link_does_not_hide_what_it_leads_to() {
        let folder = std::env::temp_dir().join(format!("alefwall-real-{}", std::process::id()));
        fs::create_dir_all(folder.join("app")).unwrap();
        fs::write(folder.join(r"app\a.exe"), "x").unwrap();
        let junction = |name: &str, to: &str| {
            let done = Command::new("cmd").args(["/c", "mklink", "/J"]).arg(folder.join(name)).arg(to).output().unwrap();
            assert!(done.status.success(), "{done:?}");
        };
        let file = |path: &str| File::new(folder.join(path).to_str().unwrap()).unwrap();
        junction("windows", r"C:\Windows\System32");
        junction("app-link", folder.join("app").to_str().unwrap());
        junction("round", folder.join("round").to_str().unwrap());
        assert_eq!(real(&file(r"windows\svchost.exe")), Ok(File::new(r"C:\Windows\System32\svchost.exe").unwrap()));
        let app = real(&file(r"app\a.exe")).unwrap();
        assert_eq!((real(&file(r"APP-LINK\A.exe")), real(&app)), (Ok(app.clone()), Ok(app)));
        assert_eq!(real(&file(r"round\a.exe")), Err(Why::Refused));
        assert_eq!(real(&file(r"app\none.exe")), Err(Why::Missing));
        // Where a link leads to a folder "app.", Windows would open "app" beside it.
        for odd in ["app.", "app ", "app. ."] {
            assert_eq!(walk(folder.join(odd).join("a.exe").to_str().unwrap()), Err(Why::Refused), "{odd}");
        }
        // By the drive's long name. Read as a folder beside the link, it could be a decoy.
        let said = Command::new("mountvol").args([&folder.to_str().unwrap()[..3], "/L"]).output().unwrap();
        let volume = String::from_utf8_lossy(&said.stdout).trim().to_string();
        assert!(volume.starts_with(r"\\?\Volume{"), "{said:?}");
        junction("volume", &format!("{volume}{}", &folder.join("app").to_str().unwrap()[3..]));
        assert_eq!((fs::read(folder.join(r"volume\a.exe")).unwrap(), real(&file(r"volume\a.exe"))), (b"x".to_vec(), Err(Why::Refused)));
        for name in ["windows", "app-link", "round", "volume"] {
            // Only the link itself.
            fs::remove_dir(folder.join(name)).unwrap();
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn nothing_leads_to_another_pc_or_a_device() {
        for to in [r"\\server\share\a.exe", r"\\?\UNC\server\a.exe", r"\\?\Volume{1}\a.exe", r"\\.\pipe\a.exe", r"C:a.exe", "a.exe"] {
            assert_eq!(split(to).err(), Some(Why::Refused), "{to}");
        }
    }
}

//! The mark that tells the guard about an emergency reset.

use std::{
    ffi::c_void,
    fs::{self, File},
    io::ErrorKind,
    path::{Path, PathBuf},
};

use alefwall_core::{DATA_FOLDER, GUARD_FOLDER, RESET_MARK};
use windows::Win32::{
    System::Com::CoTaskMemFree,
    UI::Shell::{FOLDERID_ProgramData, KF_FLAG_DEFAULT, SHGetKnownFolderPath},
};

/// Our data folder, asked from Windows and not from the environment.
pub fn folder() -> Option<PathBuf> {
    // SAFETY: Windows makes the text, and it is given back below.
    unsafe {
        let text = SHGetKnownFolderPath(&FOLDERID_ProgramData, KF_FLAG_DEFAULT, None).ok()?;
        let path = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast::<c_void>()));
        path.map(|path| Path::new(&path).join(DATA_FOLDER))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Left,
    /// There was never a guard, so nobody needs it.
    NoGuard,
    Failed,
}

/// Leaves the mark if there is a guard's folder. An empty file, never through a link and never
/// over anything.
pub fn leave(data: Option<&Path>) -> Mark {
    let Some(data) = data else { return Mark::Failed };
    let guards = data.join(GUARD_FOLDER);
    // For a link this is not a folder.
    for folder in [data, &guards] {
        match fs::symlink_metadata(folder) {
            Ok(about) if about.is_dir() => {}
            Err(e) if e.kind() == ErrorKind::NotFound => return Mark::NoGuard,
            _ => return Mark::Failed,
        }
    }
    match File::create_new(guards.join(RESET_MARK)) {
        Ok(_) => Mark::Left,
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Mark::Left,
        Err(_) => Mark::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_left_only_for_a_guard() {
        let data = std::env::temp_dir().join(format!("alefwall-mark-{}", std::process::id()));
        fs::create_dir_all(&data).unwrap();
        assert_eq!([leave(None), leave(Some(&data)), leave(Some(&data.join("missing")))], [Mark::Failed, Mark::NoGuard, Mark::NoGuard]);
        assert_eq!(fs::read_dir(&data).unwrap().count(), 0);
        let guards = data.join(GUARD_FOLDER);
        fs::write(&guards, "").unwrap();
        assert_eq!(leave(Some(&data)), Mark::Failed, "no folder");
        fs::remove_file(&guards).unwrap();
        fs::create_dir(&guards).unwrap();
        fs::write(guards.join("rules.json"), "x").unwrap();
        assert_eq!([leave(Some(&data)), leave(Some(&data))], [Mark::Left; 2]);
        assert_eq!(fs::read(guards.join(RESET_MARK)).unwrap(), b"");
        assert_eq!(fs::read(guards.join("rules.json")).unwrap(), b"x");
        fs::remove_dir_all(data).unwrap();
        assert!(folder().is_some_and(|folder| folder.ends_with(DATA_FOLDER)));
    }
}

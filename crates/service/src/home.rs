//! Where the histories are, and which one is whose.

use std::{ffi::c_void, path::{Path, PathBuf}};

use alefwall_core::DATA_FOLDER;
use windows::core::GUID;
use windows::Win32::{
    Foundation::HANDLE,
    Security::{GetTokenInformation, TOKEN_USER, TokenUser},
    System::Com::CoTaskMemFree,
    UI::Shell::{FOLDERID_ProgramData, KF_FLAG_DEFAULT, SHGetKnownFolderPath},
};

use crate::who;

/// The folder for all of it. Only the installing part makes it, as an administrator.
pub fn root() -> Option<PathBuf> {
    folder(&FOLDERID_ProgramData).map(|path| path.join(DATA_FOLDER))
}

/// Where Windows says that one of its folders is.
pub fn folder(which: &GUID) -> Option<PathBuf> {
    // SAFETY: Windows makes the text, and it is given back below.
    unsafe {
        let text = SHGetKnownFolderPath(which, KF_FLAG_DEFAULT, None).ok()?;
        let path = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast::<c_void>()));
        path.map(PathBuf::from)
    }
}

/// The history of one person.
pub fn history(root: &Path, sid: &str) -> PathBuf {
    root.join("people").join(sid).join("history.txt")
}

/// There when the history from before the service was taken over, or was deleted.
pub fn brought(history: &Path) -> PathBuf {
    history.with_file_name("brought")
}

/// How Windows names the rights of the program that asks (GetCurrentProcessToken).
const MINE: HANDLE = HANDLE(-4isize as *mut c_void);

/// The person this program runs for.
pub fn me() -> Option<String> {
    let mut buffer = [0u64; 32];
    // SAFETY: the buffer is as long as stated, and the number is read while it is there.
    unsafe {
        let to = buffer.as_mut_ptr().cast::<c_void>();
        GetTokenInformation(MINE, TokenUser, Some(to), size_of_val(&buffer) as u32, &mut 0).ok()?;
        who::text((*to.cast::<TOKEN_USER>()).User.Sid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everybody_has_a_place_of_their_own() {
        let me = me().unwrap();
        assert!(me.starts_with("S-1-"));
        let root = root().unwrap();
        assert!(root.ends_with(DATA_FOLDER));
        assert_ne!(history(&root, &me), history(&root, "S-1-5-21-1"));
    }
}

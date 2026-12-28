//! The folders that hold the histories, and who may do what in them.

use std::{fs, io, os::windows::io::FromRawHandle, path::Path};

use crate::who::only_these_change;
use windows::{
    Win32::{
        Foundation::{GENERIC_WRITE, HLOCAL, LocalFree},
        Security::{
            Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
            PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
        },
        Storage::FileSystem::{CREATE_NEW, CreateDirectoryW, CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_MODE},
    },
    core::HSTRING,
};

/// The service's own identity. Windows makes it from the name, so it is the same on every PC,
/// and no other service has it.
pub const SERVICE_SID: &str = "S-1-5-80-3581695161-2587440002-94234777-1878517386-2239334467";

/// Administrators and Windows may do everything, the service may write. Nobody else gets in.
fn rules(writer: &str) -> String {
    format!("D:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;OICI;0x1301bf;;;{writer})")
}

/// As the owner and the group.
const ADMINISTRATORS: &str = "O:BAG:BA";

/// `rights` in Windows' own short form.
pub struct Described(PSECURITY_DESCRIPTOR);

impl Described {
    pub fn new(rights: &str) -> io::Result<Self> {
        let mut all = PSECURITY_DESCRIPTOR::default();
        // SAFETY: Windows makes the description; it is given back when dropped.
        unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(&HSTRING::from(rights), SDDL_REVISION_1, &mut all, None) }?;
        Ok(Self(all))
    }

    pub fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: self.0.0, bInheritHandle: false.into() }
    }
}

impl Drop for Described {
    fn drop(&mut self) {
        // SAFETY: made by Windows for us, and given back only here.
        unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

fn make(folder: &Path, rights: &str) -> io::Result<()> {
    let described = Described::new(rights)?;
    // SAFETY: the description stays until after the call.
    unsafe { CreateDirectoryW(&HSTRING::from(folder), Some(&described.attributes())) }?;
    Ok(())
}

/// Everybody may add folders to ProgramData, so one with our name could be somebody else's. It
/// is then moved aside, and never used.
pub fn make_root(root: &Path) -> io::Result<()> {
    if fs::symlink_metadata(root).is_ok() {
        if is_ours(root) {
            return make_people(root, ADMINISTRATORS, SERVICE_SID);
        }
        let aside = (1..100).map(|n| root.with_extension(format!("not-ours-{n}"))).find(|path| fs::symlink_metadata(path).is_err());
        fs::rename(root, aside.ok_or(io::ErrorKind::AlreadyExists)?)?;
    }
    make(root, &format!("{ADMINISTRATORS}{}", rules(SERVICE_SID)))?;
    make_people(root, ADMINISTRATORS, SERVICE_SID)
}

/// Made by an administrator, so it belongs to one, and not to the account that our service
/// shares with others.
fn make_people(root: &Path, owner: &str, writer: &str) -> io::Result<()> {
    let people = root.join("people");
    if people.is_dir() { Ok(()) } else { make(&people, &format!("{owner}{}", rules(writer))) }
}

/// Whether nobody but administrators and our service could have put something there.
pub fn is_ours(root: &Path) -> bool {
    [root.to_path_buf(), root.join("people")].iter().all(|folder| only_these_change(folder, &[SERVICE_SID]))
}

/// The guard's folder, which only administrators and Windows get into.
pub fn make_guards(folder: &Path) -> io::Result<()> {
    if folder.is_dir() { Ok(()) } else { make(folder, &format!("{ADMINISTRATORS}D:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)")) }
}

/// What Alefwall turned off in Windows Firewall. Everybody may read it, as they may read those
/// rules, and only administrators and Windows can write it.
pub fn make_open(folder: &Path) -> io::Result<()> {
    if folder.is_dir() { Ok(()) } else { make(folder, &format!("{ADMINISTRATORS}D:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;OICI;FR;;;BU)")) }
}

/// A new file in it, or an emptied old one. It belongs to the administrators and not to the person
/// who happened to say yes, because an owner may always change who can write.
pub fn make_file(path: &Path) -> io::Result<fs::File> {
    let described = Described::new(&format!("{ADMINISTRATORS}D:P(A;;FA;;;BA)(A;;FA;;;SY)(A;;FR;;;BU)"))?;
    let _ = fs::remove_file(path);
    // SAFETY: the description stays until after the call, and the handle is given to one owner.
    unsafe {
        let file = CreateFileW(&HSTRING::from(path), GENERIC_WRITE.0, FILE_SHARE_MODE(0), Some(&described.attributes()), CREATE_NEW, FILE_FLAGS_AND_ATTRIBUTES(0), None)?;
        Ok(fs::File::from_raw_handle(file.0))
    }
}

/// One person's folder, which that person may read and `writer` may write.
pub fn fence_for(folder: &Path, sid: &str, writer: &str) -> io::Result<()> {
    // The service runs in an account that other services use too, and what it makes belongs to
    // that account. "OW" takes from an owner the right to change who may read.
    if folder.is_dir() { Ok(()) } else { make(folder, &format!("{}(A;OICI;FR;;;{sid})(A;OICI;RC;;;OW)", rules(writer))) }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::os::windows::fs::OpenOptionsExt;

    use windows::Win32::UI::Shell::IsUserAnAdmin;

    /// READ_CONTROL, WRITE_DAC, and what it takes to open a folder.
    const READ_RIGHTS: u32 = 0x2_0000;
    const CHANGE_RIGHTS: u32 = 0x4_0000;
    const FOLDERS: u32 = 0x200_0000;

    #[test]
    fn a_persons_folder_is_closed_to_others() {
        let me = crate::home::me().unwrap();
        let root = std::env::temp_dir().join(format!("alefwall-fence-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let folder = root.join("people").join(&me);
        make_people(&root, "", &me).unwrap();
        (0..2).for_each(|_| fence_for(&folder, &me, &me).unwrap());
        // Written, replaced and deleted, as a history is.
        let (file, new) = (folder.join("history.txt"), folder.join("history.new"));
        for text in ["one", "two"] {
            fs::write(&new, text).unwrap();
            fs::rename(&new, &file).unwrap();
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
        }
        fs::remove_file(file).unwrap();
        // It belongs to whoever made it, and still they can't change who may read it. Only an
        // administrator can, which is what GitHub runs the tests as.
        let ask = |right: u32| fs::OpenOptions::new().access_mode(right).custom_flags(FOLDERS).open(&folder).is_ok();
        // SAFETY: a plain question.
        let administrator = unsafe { IsUserAnAdmin() }.as_bool();
        assert!(ask(READ_RIGHTS));
        assert_eq!(ask(CHANGE_RIGHTS), administrator);
        // In this test the folder belongs to a person, so it is not one the service would use.
        assert!(!is_ours(&root));
        fs::remove_dir_all(root).unwrap();
    }
}

//! Lists of rights, in the one piece that Windows' filters want.

use alefwall_engine::Problem;
use windows::{
    Win32::{
        Foundation::{HLOCAL, LocalFree},
        Security::{ACL, Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1}, GetSecurityDescriptorControl, GetSecurityDescriptorDacl, GetSecurityDescriptorLength, IsValidSecurityDescriptor, PSECURITY_DESCRIPTOR, SE_SELF_RELATIVE},
    },
    core::{BOOL, HSTRING},
};

/// The guard's own account, which Windows makes from the service's name.
const GUARD: &str = "S-1-5-80-3080701112-2001929187-435937290-818419187-2100996329";
/// Windows itself, administrators and the guard may do everything, and nobody else anything.
/// The P keeps rights from being added from above. Administrators must stay: the emergency
/// reset and the removal are theirs.
const OURS: &str = "O:SYG:SYD:P(A;;0xf07ff;;;SY)(A;;0xf07ff;;;BA)(A;;0xf07ff;;;";

pub struct List(Vec<u8>);

impl List {
    /// Who may see, change and delete what we have in Windows.
    pub fn ours() -> Result<Self, Problem> {
        Self::new(&format!("{OURS}{GUARD})"))
    }

    /// Only this account gets in. In a filter, Windows asks whether the program that connects would.
    pub fn only_for(sid: &str) -> Result<Self, Problem> {
        Self::new(&format!("O:SYG:SYD:(A;;CC;;;{sid})"))
    }

    fn new(text: &str) -> Result<Self, Problem> {
        let (mut list, mut size) = (PSECURITY_DESCRIPTOR::default(), 0);
        // SAFETY: Windows makes the list and says how long it is. It is copied before it is given back.
        let copy = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(&HSTRING::from(text), SDDL_REVISION_1, &mut list, Some(&mut size)).map_err(|e| Problem::Windows(e.code().0 as u32))?;
            let copy = std::slice::from_raw_parts(list.0.cast::<u8>(), size as usize).to_vec();
            LocalFree(Some(HLOCAL(list.0)));
            copy
        };
        let list = Self(copy);
        if list.is_whole() { Ok(list) } else { Err(Problem::Windows(INVALID_LIST)) }
    }

    /// In one piece, and with at least one entry. Without a list Windows would let everybody in.
    fn is_whole(&self) -> bool {
        let list = self.get();
        let (mut control, mut version) = (0, 0);
        let (mut there, mut by_default, mut rights) = (BOOL(0), BOOL(0), std::ptr::null_mut::<ACL>());
        // SAFETY: Windows made the list. The entries are only looked at if they are there.
        unsafe {
            IsValidSecurityDescriptor(list).as_bool()
                && GetSecurityDescriptorLength(list) as usize == self.0.len()
                && GetSecurityDescriptorControl(list, &mut control, &mut version).is_ok()
                && control & SE_SELF_RELATIVE.0 != 0
                && GetSecurityDescriptorDacl(list, &mut there, &mut rights, &mut by_default).is_ok()
                && there.as_bool()
                && rights.as_ref().is_some_and(|rights| rights.AceCount > 0)
        }
    }

    /// Never null.
    pub fn get(&self) -> PSECURITY_DESCRIPTOR {
        PSECURITY_DESCRIPTOR(self.0.as_ptr().cast_mut().cast())
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }
}

const INVALID_LIST: u32 = 1338;

#[cfg(test)]
mod tests {
    use alefwall_core::GUARD_NAME;
    use windows::{core::PWSTR, Win32::{
        Foundation::{CloseHandle, HANDLE},
        Security::{Authorization::ConvertSidToStringSidW, LookupAccountNameW, SID_NAME_USE, AccessCheck, CreateWellKnownSid, DuplicateToken, GENERIC_MAPPING, GetTokenInformation, PRIVILEGE_SET, PSID, SECURITY_MAX_SID_SIZE, SecurityIdentification, TOKEN_DUPLICATE, TOKEN_LINKED_TOKEN, TOKEN_QUERY, TokenLinkedToken, WinBuiltinAdministratorsSid, CheckTokenMembership},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    }};

    use super::*;

    const DELETE: u32 = 0x1_0000;
    const CHANGE_RIGHTS: u32 = 0x4_0000;
    const READ: u32 = 0x80;
    const ALL: u32 = 0xF_07FF;

    /// Asks Windows, without touching any filter.
    fn may(who: HANDLE, right: u32, list: &List) -> bool {
        let map = GENERIC_MAPPING { GenericRead: READ, GenericWrite: DELETE, GenericExecute: READ, GenericAll: ALL };
        let (mut used, mut size) = (PRIVILEGE_SET::default(), size_of::<PRIVILEGE_SET>() as u32);
        let (mut given, mut yes) = (0, BOOL(0));
        unsafe { AccessCheck(list.get(), who, right, &map, Some(&mut used), &mut size, &mut given, &mut yes).unwrap() };
        yes.as_bool()
    }

    fn is_administrator(who: HANDLE) -> bool {
        let (mut sid, mut size, mut yes) = ([0u64; 9], SECURITY_MAX_SID_SIZE, BOOL(0));
        let sid = PSID(sid.as_mut_ptr().cast());
        unsafe {
            CreateWellKnownSid(WinBuiltinAdministratorsSid, None, Some(sid), &mut size).unwrap();
            CheckTokenMembership(Some(who), sid, &mut yes).unwrap();
        }
        yes.as_bool()
    }

    #[test]
    fn only_administrators_and_windows_may_touch_what_is_ours() {
        let list = List::ours().unwrap();
        let (mut mine, mut me, mut linked, mut size) = (HANDLE::default(), HANDLE::default(), TOKEN_LINKED_TOKEN::default(), 0);
        unsafe {
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE, &mut mine).unwrap();
            DuplicateToken(mine, SecurityIdentification, &mut me).unwrap();
        }
        let elevated = is_administrator(me);
        for right in [READ, DELETE, CHANGE_RIGHTS, ALL] {
            assert_eq!(may(me, right, &list), elevated, "{right:x}");
        }
        // The same person after Windows' prompt, which is how the emergency reset runs.
        let asked = unsafe { GetTokenInformation(mine, TokenLinkedToken, Some((&raw mut linked).cast()), size_of::<TOKEN_LINKED_TOKEN>() as u32, &mut size) };
        if !elevated && asked.is_ok() && is_administrator(linked.LinkedToken) {
            for right in [READ, DELETE, CHANGE_RIGHTS, ALL] {
                assert!(may(linked.LinkedToken, right, &list), "{right:x}");
            }
            println!("checked as an administrator too");
        }
        unsafe {
            for one in [mine, me, linked.LinkedToken] {
                if !one.is_invalid() {
                    CloseHandle(one).unwrap();
                }
            }
        }
    }

    #[test]
    fn a_list_is_never_missing_or_empty() {
        assert!(List::ours().unwrap().is_whole() && List::only_for("S-1-5-18").unwrap().is_whole());
        // No list at all, one that is null, and one without entries.
        for text in ["O:SYG:SY", "O:SYG:SYD:NO_ACCESS_CONTROL", "O:SYG:SYD:"] {
            assert_eq!(List::new(text).err(), Some(Problem::Windows(INVALID_LIST)), "{text}");
        }
        assert!(List::only_for("nobody").is_err() && List::new("").is_err());
        // Cut off.
        let mut short = List::ours().unwrap().into_bytes();
        short.truncate(short.len() - 4);
        assert!(!List(short).is_whole());
    }

    #[test]
    fn the_guards_account_is_the_one_windows_makes_from_its_name() {
        let (mut sid, mut long, mut domain, mut wide, mut kind, mut text) = ([0u64; 16], 128, [0u16; 128], 128, SID_NAME_USE::default(), PWSTR::null());
        // SAFETY: both rooms are as large as stated, and the text is copied before it is given back.
        unsafe {
            // Windows knows it only where the guard was added.
            if LookupAccountNameW(None, &HSTRING::from(format!(r"NT SERVICE\{GUARD_NAME}")), Some(PSID(sid.as_mut_ptr().cast())), &mut long, Some(PWSTR(domain.as_mut_ptr())), &mut wide, &mut kind).is_ok() {
                ConvertSidToStringSidW(PSID(sid.as_mut_ptr().cast()), &mut text).unwrap();
                assert_eq!(text.to_string().unwrap(), GUARD);
                LocalFree(Some(HLOCAL(text.0.cast())));
                println!("Windows gives it the same number");
            }
        }
        assert!(OURS.starts_with("O:SYG:SYD:P(") && OURS.matches("(A;;0xf07ff;;;").count() == 3);
    }
}

//! Gives up, right at the start, everything that counting does not need.

use std::ffi::c_void;

use windows::Win32::{
    Foundation::HANDLE,
    Security::{
        AdjustTokenPrivileges, GetTokenInformation, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_REMOVED, TOKEN_ADJUST_PRIVILEGES,
        TOKEN_PRIVILEGES, TOKEN_QUERY, TokenPrivileges,
    },
    System::{
        Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode},
        Threading::{
            GetCurrentProcess, OpenProcessToken, PROCESS_MITIGATION_POLICY, ProcessChildProcessPolicy, ProcessDynamicCodePolicy,
            ProcessExtensionPointDisablePolicy, ProcessImageLoadPolicy, ProcessSignaturePolicy, SetProcessMitigationPolicy,
        },
    },
};

/// Passing through folders, which every program may do.
const TRAVERSE: u32 = 23;

pub fn give_up_what_is_not_needed() {
    let forbid = |policy: PROCESS_MITIGATION_POLICY, flags: u32| {
        // SAFETY: each of these policies is one number of flags. An older Windows says no,
        // and then it goes on without that one.
        let _ = unsafe { SetProcessMitigationPolicy(policy, (&raw const flags).cast::<c_void>(), 4) };
    };
    // Starting programs, making new code, being extended by others, loading libraries that
    // are not Microsoft's or that lie on another PC or in a folder for downloads.
    forbid(ProcessChildProcessPolicy, 1);
    forbid(ProcessDynamicCodePolicy, 1);
    forbid(ProcessExtensionPointDisablePolicy, 1);
    forbid(ProcessSignaturePolicy, 1);
    forbid(ProcessImageLoadPolicy, 0b111);
    // SAFETY: plain calls about this process; the buffer is as long and as aligned as stated.
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token).is_err() {
            return;
        }
        let mut buffer = [0u32; 1024];
        let start = buffer.as_mut_ptr().cast::<c_void>();
        if GetTokenInformation(token, TokenPrivileges, Some(start), size_of_val(&buffer) as u32, &mut 0).is_ok() {
            let count = buffer[0] as usize;
            let list = start.cast::<TOKEN_PRIVILEGES>();
            let first = (&raw mut (*list).Privileges).cast::<LUID_AND_ATTRIBUTES>();
            for one in std::slice::from_raw_parts_mut(first, count.min(300)) {
                if (one.Luid.LowPart, one.Luid.HighPart) != (TRAVERSE, 0) {
                    one.Attributes = SE_PRIVILEGE_REMOVED;
                }
            }
            let _ = AdjustTokenPrivileges(token, false, Some(list), 0, None, None);
        }
    }
}

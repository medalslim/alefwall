//! Who is signed in, and in whose session each program runs. Windows tells both from its own
//! lists, so no program is opened.

use std::{collections::HashMap, ffi::c_void};

use alefwall_service::who;
use windows::{
    Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation},
    Win32::{
        Foundation::{HANDLE, STATUS_INFO_LENGTH_MISMATCH},
        Security::{GetTokenInformation, LookupAccountNameW, PSID, RevertToSelf, SID_NAME_USE, SidTypeUser, TOKEN_INFORMATION_CLASS, TOKEN_USER, TokenIsAppContainer, TokenSessionId, TokenUser},
        System::{
            Pipes::ImpersonateNamedPipeClient,
            RemoteDesktop::{WTS_CONNECTSTATE_CLASS, WTS_INFO_CLASS, WTS_SESSION_INFOW, WTSActive, WTSDisconnected, WTSDomainName, WTSEnumerateSessionsW, WTSFreeMemory, WTSQuerySessionInformationW, WTSUserName},
            WindowsProgramming::SYSTEM_PROCESS_INFORMATION,
        },
    },
    core::{HSTRING, PWSTR},
};

/// The session of every running program.
pub fn sessions() -> HashMap<u32, u32> {
    let mut size = 512 * 1024u32;
    for _ in 0..5 {
        let mut buffer = vec![0u64; size as usize / 8];
        // SAFETY: the buffer is as long as stated.
        let answer = unsafe { NtQuerySystemInformation(SystemProcessInformation, buffer.as_mut_ptr().cast(), size, &mut size) };
        if answer == STATUS_INFO_LENGTH_MISMATCH {
            size += 64 * 1024;
            continue;
        }
        if answer.is_err() {
            break;
        }
        let bytes = buffer.len() * 8;
        let (mut all, mut at) = (HashMap::new(), 0);
        while at + size_of::<SYSTEM_PROCESS_INFORMATION>() <= bytes {
            // SAFETY: it lies inside the buffer, and Windows aligns each entry.
            let one = unsafe { &*buffer.as_ptr().byte_add(at).cast::<SYSTEM_PROCESS_INFORMATION>() };
            all.insert(one.UniqueProcessId.0 as usize as u32, one.SessionId);
            match one.NextEntryOffset as usize {
                0 => break,
                next => at += next,
            }
        }
        return all;
    }
    HashMap::new()
}

/// Who is signed in, by session. A session that Windows says nothing about is left out until
/// its person opens Alefwall.
pub fn signed_in() -> HashMap<u32, String> {
    let mut all = HashMap::new();
    let (mut first, mut count) = (std::ptr::null_mut::<WTS_SESSION_INFOW>(), 0);
    // SAFETY: Windows makes the list, and it is given back after it was read.
    unsafe {
        if WTSEnumerateSessionsW(None, 0, 1, &mut first, &mut count).is_err() || first.is_null() {
            return all;
        }
        for one in std::slice::from_raw_parts(first, count as usize) {
            let here: WTS_CONNECTSTATE_CLASS = one.State;
            if (here == WTSActive || here == WTSDisconnected) && one.SessionId != 0
                && let Some(sid) = person(one.SessionId)
            {
                all.insert(one.SessionId, sid);
            }
        }
        WTSFreeMemory(first.cast());
    }
    all
}

fn person(session: u32) -> Option<String> {
    let ask = |what: WTS_INFO_CLASS| {
        let (mut text, mut bytes) = (PWSTR::null(), 0);
        // SAFETY: Windows makes the text, and it is given back after it was read.
        unsafe {
            WTSQuerySessionInformationW(None, session, what, &mut text, &mut bytes).ok()?;
            let said = text.to_string().ok();
            WTSFreeMemory(text.0.cast());
            said.filter(|said| !said.is_empty())
        }
    };
    let (name, domain) = (ask(WTSUserName)?, ask(WTSDomainName)?);
    let name = HSTRING::from(format!("{domain}\\{name}"));
    let (mut sid, mut sid_size) = ([0u32; 32], 128);
    let (mut place, mut place_size) = ([0u16; 256], 256);
    let mut kind = SID_NAME_USE::default();
    // SAFETY: both buffers are as long as stated.
    unsafe {
        let to = PSID(sid.as_mut_ptr().cast());
        LookupAccountNameW(None, &name, Some(to), &mut sid_size, Some(PWSTR(place.as_mut_ptr())), &mut place_size, &mut kind).ok()?;
        (kind == SidTypeUser).then(|| who::text(to))?
    }
}

/// The person at the other end of a pipe that has already sent something, and their session.
/// Programs that Windows keeps in a box of their own are nobody.
pub fn at_the_other_end(pipe: HANDLE) -> Option<(String, u32)> {
    // SAFETY: plain calls about this thread.
    unsafe {
        ImpersonateNamedPipeClient(pipe).ok()?;
        let answer = asked_as_them();
        if RevertToSelf().is_err() {
            // This thread must not go on as somebody else.
            std::process::exit(71);
        }
        answer
    }
}

/// How Windows names what a thread borrowed (GetCurrentThreadToken). It may always be asked
/// about, and there is no answer if nothing was borrowed.
const BORROWED: HANDLE = HANDLE(-5isize as *mut c_void);

fn asked_as_them() -> Option<(String, u32)> {
    let mut buffer = [0u64; 32];
    // SAFETY: the buffer is as long as stated, and each answer is read before the next question.
    unsafe {
        let mut ask = |what: TOKEN_INFORMATION_CLASS| {
            let to = buffer.as_mut_ptr().cast::<c_void>();
            GetTokenInformation(BORROWED, what, Some(to), size_of_val(&buffer) as u32, &mut 0).ok().map(|()| to)
        };
        if *ask(TokenIsAppContainer)?.cast::<u32>() != 0 {
            return None;
        }
        let session = *ask(TokenSessionId)?.cast::<u32>();
        let person = who::text((*ask(TokenUser)?.cast::<TOKEN_USER>()).User.Sid)?;
        Some((person, session))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_test_runs_in_the_session_of_its_person() {
        assert_eq!(asked_as_them(), None, "this thread is only itself");
        let me = sessions()[&std::process::id()];
        assert_eq!(sessions().get(&4), Some(&0), "Windows itself");
        let sid = signed_in().get(&me).cloned();
        assert!(sid.is_some_and(|sid| crate::books::is_person(&sid)));
    }
}

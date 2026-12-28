//! Who is signed in, and in whose session each program runs. Windows tells both from its own
//! lists, so no program is opened.

use std::collections::HashMap;

use alefwall_service::who;
use alefwall_watch::net::running;
use windows::{
    Win32::{
        Security::{LookupAccountNameW, PSID, SID_NAME_USE, SidTypeUser},
        System::{
            RemoteDesktop::{WTS_CONNECTSTATE_CLASS, WTS_INFO_CLASS, WTS_SESSION_INFOW, WTSActive, WTSDisconnected, WTSDomainName, WTSEnumerateSessionsW, WTSFreeMemory, WTSQuerySessionInformationW, WTSUserName},
        },
    },
    core::{HSTRING, PWSTR},
};

/// The session of every running program.
pub fn sessions() -> HashMap<u32, u32> {
    running().into_iter().map(|(pid, one)| (pid, one.session)).collect()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_test_runs_in_the_session_of_its_person() {
        let me = sessions()[&std::process::id()];
        assert_eq!(sessions().get(&4), Some(&0), "Windows itself");
        let sid = signed_in().get(&me).cloned();
        assert!(sid.is_some_and(|sid| crate::books::is_person(&sid)));
    }
}

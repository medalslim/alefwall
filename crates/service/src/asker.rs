//! Who is at the other end of a pipe, as Windows says.

use std::ffi::c_void;

use windows::Win32::{
    Foundation::HANDLE,
    Security::{GetTokenInformation, IsWellKnownSid, RevertToSelf, TOKEN_GROUPS, TOKEN_INFORMATION_CLASS, TOKEN_USER, TokenElevation, TokenGroups, TokenIsAppContainer, TokenSessionId, TokenUser, WinBuiltinAdministratorsSid},
    System::Pipes::ImpersonateNamedPipeClient,
};

use crate::who;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asker {
    pub sid: String,
    pub session: u32,
    /// Runs with administrator rights, so Windows has asked for them.
    pub approved: bool,
    /// The account is one of an administrator, also while Windows hasn't asked. Then a click on
    /// Yes would be enough, and no password.
    pub administrator: bool,
}

/// The person at the other end of a pipe that has already sent something. Programs that
/// Windows keeps in a box of their own are nobody.
pub fn at_the_other_end(pipe: HANDLE) -> Option<Asker> {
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

fn asked_as_them() -> Option<Asker> {
    let mut buffer = [0u64; 32];
    // SAFETY: the buffer is as long as stated, and each answer is read before the next question.
    unsafe {
        let mut ask = |what: TOKEN_INFORMATION_CLASS| {
            let to = buffer.as_mut_ptr().cast::<c_void>();
            // Windows wants exactly as much room as a number needs, but more for the person.
            let room = if what == TokenUser { size_of_val(&buffer) } else { 4 };
            GetTokenInformation(BORROWED, what, Some(to), room as u32, &mut 0).ok().map(|()| to)
        };
        if *ask(TokenIsAppContainer)?.cast::<u32>() != 0 {
            return None;
        }
        let session = *ask(TokenSessionId)?.cast::<u32>();
        let approved = *ask(TokenElevation)?.cast::<u32>() != 0;
        let sid = who::text((*ask(TokenUser)?.cast::<TOKEN_USER>()).User.Sid)?;
        Some(Asker { sid, session, approved, administrator: approved || is_administrators(BORROWED) })
    }
}

/// Windows keeps this group in the list of an administrator's ordinary programs, only marked as
/// not to be used. An ordinary account doesn't have it at all.
fn is_administrators(who: HANDLE) -> bool {
    let mut size = 0;
    // SAFETY: the first question is only how much room is needed. The buffer has that much, and
    // the list says itself how long it is.
    unsafe {
        let _ = GetTokenInformation(who, TokenGroups, None, 0, &mut size);
        let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
        if buffer.is_empty() || GetTokenInformation(who, TokenGroups, Some(buffer.as_mut_ptr().cast()), size, &mut size).is_err() {
            return false;
        }
        let all = buffer.as_ptr().cast::<TOKEN_GROUPS>();
        let first = (&raw const (*all).Groups).cast::<windows::Win32::Security::SID_AND_ATTRIBUTES>();
        (0..(*all).GroupCount as usize).any(|n| IsWellKnownSid((*first.add(n)).Sid, WinBuiltinAdministratorsSid).as_bool())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_thread_is_only_itself() {
        assert_eq!(asked_as_them(), None);
    }
}

//! The guard's own question. Windows only says that a program of ours wants administrator
//! rights. What for could be something that another program proposed, so this says exactly
//! what, and "No" is what Enter does.

use std::{sync::atomic::{AtomicBool, AtomicU32, Ordering}, thread, time::Duration};

use alefwall_guard::{
    ask::{COVERED, DECLINED, PATIENCE},
    wire::{Asks, Question},
};
use alefwall_rules::{File, Shield};
use windows::{
    Win32::{
        Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM, RECT},
        Graphics::{Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute}, Gdi::IntersectRect},
        Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_STATISTICS, TokenElevation, TokenStatistics},
        System::{
            Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS},
            Threading::{GetCurrentProcess, GetCurrentThreadId, GetProcessTimes, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION},
        },
        UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, EnumThreadWindows, GW_HWNDNEXT, GetClassNameW, GetTopWindow, GetWindow, GetWindowRect, GetWindowThreadProcessId, HWND_TOPMOST, IDYES, IsWindowVisible, MB_DEFBUTTON2, MB_ICONWARNING, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW, SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
            SetWindowPos, ShowWindow,
            WINDOW_EX_STYLE, WS_POPUP,
        },
    },
    core::{BOOL, HSTRING, w},
};

/// Lines of paths on one page, and about how many letters fit in a line.
const LINES: usize = 24;
const WIDE: usize = 40;
/// How often to look whether another window lies over the question, and how many times one may.
/// A single time can be chance, such as a message that just comes up.
const LOOKS: Duration = Duration::from_millis(40);
const CHANCE: u32 = 3;
const UNASKED: &str = "If you didn't just ask for this in Alefwall, choose No.";

pub const REMOVE: &str = "Remove Alefwall's guard from this PC?\n\nNothing will be blocked any more.";

/// Somebody or something has decided. Whoever is first counts, so what was begun after a Yes is
/// never cut short.
static ANSWERED: AtomicBool = AtomicBool::new(false);

/// Whether the person wants all of it. More than fits on one page is asked page by page, so
/// nothing can hide behind "and others".
pub fn wanted(question: &Question) -> bool {
    // It lasts 5 minutes and names no app, so Windows' question is enough.
    question.what == Asks::Pause || yes(pages(question))
}

pub fn yes(pages: Vec<String>) -> bool {
    // By then the proposal is too old, so an open question would promise what can't be done.
    thread::spawn(|| {
        thread::sleep(Duration::from_secs(PATIENCE - 5));
        if !ANSWERED.swap(true, Ordering::Relaxed) {
            std::process::exit(i32::from(DECLINED));
        }
    });
    // SAFETY: it only gives a number.
    let thread = unsafe { GetCurrentThreadId() };
    thread::spawn(move || watch(thread));
    // SAFETY: plain calls. The texts live until the person has answered.
    let yes = unsafe {
        // We were started hidden, so that no black window appears. Windows applies that to the
        // first window, so that is one with nothing in it.
        if let Ok(first) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WS_POPUP, 0, 0, 0, 0, None, None, None, None) {
            let _ = ShowWindow(first, SW_SHOWNORMAL);
            let _ = DestroyWindow(first);
        }
        !pages.is_empty() && pages.into_iter().all(|page| {
            let text = HSTRING::from(format!("{page}\n\n{UNASKED}"));
            MessageBoxW(None, &text, w!("Alefwall"), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_SETFOREGROUND | MB_TOPMOST) == IDYES
        })
    };
    !ANSWERED.swap(true, Ordering::Relaxed) && yes
}

/// Another program can't press our buttons, but it could draw other words over ours that let
/// every click through. So nothing may lie over the question, from its first moment on.
fn watch(thread: u32) {
    static COVERS: AtomicU32 = AtomicU32::new(0);
    loop {
        thread::sleep(LOOKS);
        let Some(ours) = question(thread) else { continue };
        if !covered(ours) {
            continue;
        }
        if COVERS.fetch_add(1, Ordering::Relaxed) >= CHANCE {
            if !ANSWERED.swap(true, Ordering::Relaxed) {
                std::process::exit(i32::from(COVERED));
            }
            return;
        }
        // Some programs always want to be in front, and mean no harm. Those stay behind now.
        // SAFETY: our own window, or an error.
        let _ = unsafe { SetWindowPos(ours, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
    }
}

fn is_ours(window: HWND) -> bool {
    let mut pid = 0;
    // SAFETY: a question about a window. One that is gone has no process.
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid == std::process::id()
}

/// The question, by the thread that shows it. No other program has windows there. None between
/// two pages, and before the first.
fn question(thread: u32) -> Option<HWND> {
    unsafe extern "system" fn look(window: HWND, found: LPARAM) -> BOOL {
        let mut class = [0u16; 16];
        // SAFETY: `found` is the place below, for as long as this runs.
        unsafe {
            let long = GetClassNameW(window, &mut class) as usize;
            if IsWindowVisible(window).as_bool() && String::from_utf16_lossy(&class[..long]) == "#32770" {
                *(found.0 as *mut Option<HWND>) = Some(window);
                return false.into();
            }
        }
        true.into()
    }
    let mut found = None;
    // SAFETY: as above. That it was ended early counts as an error here, and is none.
    let _ = unsafe { EnumThreadWindows(thread, Some(look), LPARAM(&raw mut found as isize)) };
    found
}

fn covered(ours: HWND) -> bool {
    // Windows come and go while this looks, so it may take a few times. Nobody can hide by making
    // it fail each time, because that counts too.
    (0..5).find_map(|_| lies_over(ours)).unwrap_or(true)
}

/// From the front down to ours. None if ours wasn't reached.
fn lies_over(ours: HWND) -> Option<bool> {
    // SAFETY: plain questions about windows. Each answer has the size that is stated.
    unsafe {
        let mut mine = RECT::default();
        if GetWindowRect(ours, &mut mine).is_err() {
            // Just answered.
            return Some(false);
        }
        let mut next = GetTopWindow(None);
        // Far more than there ever are, because the order can change meanwhile.
        for _ in 0..5000 {
            let at = next.ok()?;
            if at == ours {
                return Some(false);
            }
            let (mut its, mut both, mut hidden) = (RECT::default(), RECT::default(), 0u32);
            let there = IsWindowVisible(at).as_bool() && !is_ours(at) && GetWindowRect(at, &mut its).is_ok() && IntersectRect(&mut both, &mine, &its).as_bool();
            // Windows keeps some that count as visible and are not drawn.
            if there && !(DwmGetWindowAttribute(at, DWMWA_CLOAKED, (&raw mut hidden).cast(), 4).is_ok() && hidden != 0) {
                return Some(true);
            }
            next = GetWindow(at, GW_HWNDNEXT);
        }
        None
    }
}

fn apps(count: u32) -> String {
    if count == 1 { "1 blocked app".into() } else { format!("{count} blocked apps") }
}

fn pages(question: &Question) -> Vec<String> {
    let Question { what, blocked, frees, blocks } = question;
    match what {
        Asks::TurnOff => vec![format!("Turn Alefwall off?\n\nNothing will be blocked until you turn it on again. You have {}.", apps(*blocked))],
        Asks::Pause => vec!["Pause Alefwall for 5 minutes?\n\nNothing will be blocked meanwhile.".into()],
        Asks::PauseFor { minutes } => vec![format!("Pause Alefwall for {minutes} minutes?\n\nNothing will be blocked meanwhile. You have {}.", apps(*blocked))],
        Asks::Wipe => vec![format!("Delete all your rules?\n\nYou have {}, and none of them stays blocked.", apps(*blocked))],
        Asks::Export => vec!["Save a copy of your rules?\n\nThe file names the apps that you chose, and where they are on this PC.".into()],
        Asks::Unshield(parts) => vec![format!("Turn off {}?\n\n{}\n\nWindows can send or load this again.", if parts.reports { "the privacy shield" } else { "this part of the privacy shield" }, shielded(*parts))],
        Asks::Unblock => listed("Let this go online again, with all its versions?", frees),
        Asks::Block => listed("Block this for everyone on this PC?\n\nWithout it, Windows, your protection or your VPN may stop working.", blocks),
        Asks::BlockApp => listed("Block this for everyone on this PC?", blocks),
        Asks::TurnOn => vec!["Turn Alefwall on for everyone on this PC?\n\nThe apps that were chosen are blocked then.".into()],
        Asks::Resume => vec!["End the pause for everyone on this PC?\n\nThe apps that were chosen are blocked again then.".into()],
        Asks::Shield(parts) => vec![format!("Block this for everyone on this PC?\n\n{}\n\nThis turns Alefwall on.", shielded(*parts))],
        Asks::Import(all) => {
            let mut pages = vec![format!("Add the rules from this file?\n\nNew: {}. Changed: {}. Allowed to go online: {}.", all.new, all.changed, all.allows)];
            pages.extend(listed("The file lets this go online again:", frees));
            pages.extend(listed("The file blocks this. It's part of Windows, protects your PC, or belongs to a VPN:", blocks));
            pages
        }
    }
}

fn shielded(parts: Shield) -> String {
    let all = [(parts.reports, "Diagnostic data and error reports"), (parts.search, "Web results in Start search"), (parts.widgets, "Widgets"), (parts.feedback, "Feedback Hub")];
    all.iter().filter(|(on, _)| *on).map(|(_, name)| *name).collect::<Vec<_>>().join("\n")
}

pub fn listed(title: &str, files: &[File]) -> Vec<String> {
    let (mut lists, mut left) = (Vec::<Vec<String>>::new(), 0);
    for file in files {
        let path = plain(file.path());
        // And an empty one after it, so that it is clear where the next one begins.
        let lines = path.chars().count().div_ceil(WIDE) + 1;
        if lists.is_empty() || lines > left {
            lists.push(Vec::new());
            left = LINES;
        }
        left = left.saturating_sub(lines);
        lists.last_mut().expect("just added").push(path);
    }
    let all = lists.len();
    lists.into_iter().enumerate().map(|(at, list)| {
        let of = if all > 1 { format!(" ({} of {all})", at + 1) } else { String::new() };
        format!("{title}{of}\n\n{}", list.join("\n\n"))
    }).collect()
}

/// Signs that nobody sees can turn the letters of a name around, so that it reads as another one.
pub fn plain(path: &str) -> String {
    let unseen = |c| matches!(c, '\u{AD}' | '\u{61C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{E0000}'..='\u{E0FFF}');
    path.chars().map(|c| if unseen(c) { '\u{25A1}' } else { c }).collect()
}

/// Whether this program runs with administrator rights.
pub fn is_administrator() -> bool {
    // SAFETY: Windows' own name for this process.
    unsafe { elevated(GetCurrentProcess()) }
}

/// Whether the program that started this one already has the same administrator rights, such as
/// the installer. Then there is nothing left to ask. After Windows' question it is still the
/// program that wanted it, and that one hasn't.
pub fn started_by_an_administrator() -> bool {
    parent().is_some_and(|pid| {
        // SAFETY: the handles are ours, and are closed here.
        unsafe {
            let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
            // A later process can have the same number.
            let older = began(process).zip(began(GetCurrentProcess())).is_some_and(|(then, now)| then <= now);
            // Nor may it be just any program of Windows that got the number of one that ended.
            let answer = older && elevated(process) && sign_in(process).is_some_and(|theirs| Some(theirs) == sign_in(GetCurrentProcess()));
            let _ = CloseHandle(process);
            answer
        }
    })
}

fn parent() -> Option<u32> {
    // SAFETY: the list is ours, and is closed here.
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut one = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = None;
        let mut more = Process32FirstW(all, &mut one).is_ok();
        while more && found.is_none() {
            found = (one.th32ProcessID == std::process::id()).then_some(one.th32ParentProcessID);
            more = Process32NextW(all, &mut one).is_ok();
        }
        let _ = CloseHandle(all);
        found
    }
}

/// # Safety
/// It must be a valid handle to a process.
unsafe fn began(process: HANDLE) -> Option<u64> {
    let [mut began, mut a, mut b, mut c] = [FILETIME::default(); 4];
    // SAFETY: the caller's promise, and four places for four answers.
    unsafe { GetProcessTimes(process, &mut began, &mut a, &mut b, &mut c) }.ok()?;
    Some(u64::from(began.dwHighDateTime) << 32 | u64::from(began.dwLowDateTime))
}

/// Windows' number for the sign-in that a program belongs to. The rights of an administrator have
/// one of their own.
///
/// # Safety
/// It must be a valid handle to a process.
unsafe fn sign_in(process: HANDLE) -> Option<(i32, u32)> {
    let (mut token, mut answer) = (HANDLE::default(), TOKEN_STATISTICS::default());
    // SAFETY: the caller's promise. The answer has the size that is stated.
    unsafe {
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let asked = GetTokenInformation(token, TokenStatistics, Some((&raw mut answer).cast()), size_of::<TOKEN_STATISTICS>() as u32, &mut 0);
        let _ = CloseHandle(token);
        asked.ok()?;
    }
    Some((answer.AuthenticationId.HighPart, answer.AuthenticationId.LowPart))
}

/// # Safety
/// It must be a valid handle to a process.
unsafe fn elevated(process: HANDLE) -> bool {
    let (mut token, mut answer) = (HANDLE::default(), TOKEN_ELEVATION::default());
    // SAFETY: the caller's promise. The answer has the size that is stated.
    unsafe {
        if OpenProcessToken(process, TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let asked = GetTokenInformation(token, TokenElevation, Some((&raw mut answer).cast()), size_of::<TOKEN_ELEVATION>() as u32, &mut 0);
        let _ = CloseHandle(token);
        asked.is_ok() && answer.TokenIsElevated != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(count: usize, long: usize) -> Vec<File> {
        (0..count).map(|n| File::new(&format!("C:\\{}\\{n}.exe", "a".repeat(long))).unwrap()).collect()
    }

    #[test]
    fn every_app_is_named_on_some_page() {
        for (count, long) in [(1, 5), (12, 5), (13, 5), (100, 5), (30, 200), (3, 1000)] {
            let files = files(count, long);
            let pages = pages(&Question { what: Asks::Unblock, blocked: 1, frees: files.clone(), blocks: Vec::new() });
            assert!(files.iter().all(|file| pages.iter().filter(|page| page.lines().any(|line| line == file.path())).count() == 1));
            assert!(pages.iter().all(|page| page.lines().skip(2).map(|line| line.len().div_ceil(WIDE).max(1)).sum::<usize>() <= LINES + 2));
        }
        assert!(!yes(Vec::new()), "a question about nothing");
    }

    #[test]
    fn names_can_not_be_turned_around() {
        let file = File::new("C:\\a\u{202E}gpj.exe").unwrap();
        assert!(listed("x", &[file])[0].ends_with("C:\\a\u{25A1}gpj.exe"));
    }

    #[test]
    fn whoever_started_this_test_is_known() {
        assert!(parent().is_some());
        // SAFETY: Windows' own name for this process.
        assert!(unsafe { began(GetCurrentProcess()).is_some() && sign_in(GetCurrentProcess()).is_some() });
    }
}

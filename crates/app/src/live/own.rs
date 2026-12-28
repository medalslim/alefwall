//! Whether a running program came from the file whose signature was checked. The only place
//! in Alefwall that opens the programs in its list, with the right to ask about them and no
//! other: their memory can't be read with it, and nothing can be changed.
//!
//! Each program is asked about once, and only if "Verified" would be shown. Where only
//! administrators can change the file there is nothing to ask. Games, programs with an
//! anti-cheat beside them and programs that fill the screen are left alone.

use std::{fs::File, os::windows::io::AsRawHandle, path::Path};

use alefwall_core::{exact::open_for, signature::Stamp, verified::Doubt};
use alefwall_service::who::{only_administrators_change, only_administrators_replace};
use alefwall_watch::apps::{hands_off, program_files};
use windows::{
    Wdk::System::Threading::{NtQueryInformationProcess, PROCESSINFOCLASS},
    Win32::{
        Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM, RECT, STATUS_SUCCESS},
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromWindow},
        Storage::FileSystem::{FILE_EXECUTE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE},
        System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_INFORMATION},
        UI::WindowsAndMessaging::{EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible},
    },
    core::BOOL,
};

/// "Is this the file that you run from?" Microsoft doesn't describe this question, so only the
/// one expected answer counts as a yes.
const RUNS_FROM: PROCESSINFOCLASS = PROCESSINFOCLASS(44);

/// Turns the question off for good. Then only the times of the file and of the program count.
const ASKS: bool = true;

/// Folders and files that come with an anti-cheat.
const ANTI_CHEAT: [&str; 10] =
    ["EasyAntiCheat", "EasyAntiCheat_EOS", "BattlEye", "GameGuard", "XignCode", "XIGNCODE3", "AntiCheatExpert", "PunkBuster", "EQU8", "start_protected_game.exe"];

/// Folders where the programs of many makers lie side by side.
const SHARED: [&str; 12] =
    ["local", "locallow", "roaming", "appdata", "programs", "temp", "programdata", "users", "program files", "program files (x86)", "downloads", "desktop"];

/// None if the signature of this file holds for the program.
pub fn doubt(pid: u32, start: i64, path: &Path, checked: Option<Stamp>) -> Option<Doubt> {
    if !ASKS || !may_ask(path) || is_out_of_reach(path) {
        return None;
    }
    if maybe_a_game(path) {
        return Some(Doubt::LeftAlone);
    }
    if fills_a_screen(pid) {
        return Some(Doubt::FillsScreen);
    }
    let file = open_for(path, FILE_EXECUTE.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE);
    // The file that was checked, and not one that has come since.
    let same = file.filter(|file| checked.is_some() && Stamp::of_open(file) == checked);
    if same.is_some_and(|file| runs_from(pid, start, &file)) { None } else { Some(Doubt::Unconfirmed) }
}

/// A test asks only about its own programs, never about what a person has open.
fn may_ask(path: &Path) -> bool {
    if !cfg!(any(test, feature = "trial")) {
        return true;
    }
    let temp = std::env::temp_dir();
    let ours = path.strip_prefix(&temp).ok().and_then(|rest| rest.iter().next()).is_some_and(|first| first.to_string_lossy().starts_with("alefwall-"));
    ours || std::env::current_exe().is_ok_and(|me| me == path)
}

fn runs_from(pid: u32, start: i64, file: &File) -> bool {
    // SAFETY: the handle is checked, lives until the end, and is closed once. Windows reads one
    // handle from the pointer.
    unsafe {
        let Ok(program) = OpenProcess(PROCESS_QUERY_INFORMATION, false, pid) else { return false };
        let mut times = [FILETIME::default(); 4];
        let [begin, end, kernel, user] = &mut times;
        let known = GetProcessTimes(program, begin, end, kernel, user).is_ok();
        // Windows uses the numbers again.
        let same = known && i64::from(times[0].dwHighDateTime) << 32 | i64::from(times[0].dwLowDateTime) == start;
        let mut file = HANDLE(file.as_raw_handle());
        let yes = same && NtQueryInformationProcess(program, RUNS_FROM, (&raw mut file).cast(), size_of::<HANDLE>() as u32, std::ptr::null_mut()) == STATUS_SUCCESS;
        let _ = CloseHandle(program);
        yes
    }
}

/// Whether only administrators can put another file here. Anything unclear counts as no.
fn is_out_of_reach(path: &Path) -> bool {
    let Some(programs) = program_files() else { return false };
    // On other drives anyone may be allowed to move the folders at the top.
    if path.components().next() != programs.components().next() {
        return false;
    }
    // Store apps lie here. Windows doesn't even let a person look at the rights.
    if path.starts_with(programs.join("WindowsApps")) {
        return only_administrators_change(programs);
    }
    only_administrators_replace(path)
}

fn maybe_a_game(path: &Path) -> bool {
    let is_one = |folder: &Path, names: &[&str]| folder.file_name().is_some_and(|name| names.iter().any(|one| name.eq_ignore_ascii_case(one)));
    // The program itself often lies a few folders below. The drive itself has no name.
    let above = || path.ancestors().skip(1).filter(|folder| folder.file_name().is_some());
    let own = || above().take(4).take_while(|folder| !is_one(folder, &SHARED) && !folder.parent().is_some_and(|users| is_one(users, &["users"])));
    hands_off(path) || above().any(|folder| is_one(folder, &["games", "steamlibrary", "gog games", "ubisoft", "rockstar games"])) || own().any(|folder| ANTI_CHEAT.iter().any(|name| folder.join(name).exists()))
}

/// Whether one of its windows covers a whole screen, as games do.
fn fills_a_screen(pid: u32) -> bool {
    struct Search {
        pid: u32,
        found: bool,
    }
    unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
        // SAFETY: Windows gives back the pointer from below, which lives until the end.
        let search = unsafe { &mut *(search.0 as *mut Search) };
        let (mut pid, mut place, mut screen) = (0, RECT::default(), MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() });
        // SAFETY: each is only a question about a window, with a buffer of the right kind.
        let known = unsafe {
            GetWindowThreadProcessId(window, Some(&mut pid));
            pid == search.pid
                && IsWindowVisible(window).as_bool()
                && GetWindowRect(window, &mut place).is_ok()
                && GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONULL), &mut screen).as_bool()
        };
        let all = screen.rcMonitor;
        search.found |= known && place.left <= all.left && place.top <= all.top && place.right >= all.right && place.bottom >= all.bottom;
        BOOL::from(!search.found)
    }
    let mut search = Search { pid, found: false };
    // SAFETY: the pointer is used only while this call runs. An early end counts as an error.
    let _ = unsafe { EnumWindows(Some(look), LPARAM((&raw mut search) as isize)) };
    search.found
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn only_folders_of_windows_need_no_question() {
        let windows = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        assert!(is_out_of_reach(&windows.join("explorer.exe")) && is_out_of_reach(&windows.join("System32\\svchost.exe")));
        assert!(!is_out_of_reach(&std::env::current_exe().unwrap()), "a person's own folder");
        assert!(!is_out_of_reach(&windows.join("not there.exe")));
    }

    #[test]
    fn tests_ask_only_about_their_own_programs() {
        assert!(may_ask(&std::env::current_exe().unwrap()));
        assert!(may_ask(&std::env::temp_dir().join("alefwall-1\\a.exe")));
        for path in ["C:\\Users\\x\\AppData\\Local\\Some\\a.exe", "D:\\a.exe"] {
            assert!(!may_ask(Path::new(path)) && doubt(std::process::id(), 0, Path::new(path), None).is_none());
        }
        assert!(!may_ask(&std::env::temp_dir().join("other\\a.exe")));
    }

    #[test]
    fn games_are_left_alone() {
        let root = std::env::temp_dir().join(format!("alefwall-games-{}", std::process::id()));
        let file = root.join("app").join("bin").join("app.exe");
        std::fs::create_dir_all(root.join("app").join("bin")).unwrap();
        assert!(!maybe_a_game(&file));
        // One in a shared folder belongs to somebody else.
        let other = root.join("Local");
        std::fs::create_dir_all(other.join("BattlEye")).unwrap();
        assert!(!maybe_a_game(&other.join("Talk").join("talk.exe")) && maybe_a_game(&other.join("BattlEye").join("BattlEye").join("a.exe")));
        std::fs::create_dir(root.join("app").join("easyanticheat")).unwrap();
        assert!(maybe_a_game(&file));
        assert_eq!(doubt(std::process::id(), 0, &file, None), Some(Doubt::LeftAlone));
        std::fs::remove_dir_all(root).unwrap();
        for path in ["D:\\Games\\Any\\any.exe", "C:\\Riot Games\\Any\\any.exe"] {
            assert!(maybe_a_game(Path::new(path)), "{path}");
        }
        assert!(!maybe_a_game(Path::new("D:\\Tools\\Games.exe")));
    }

    #[test]
    fn a_wrong_start_or_another_file_is_no_yes() {
        let (me, path) = (std::process::id(), std::env::current_exe().unwrap());
        let start = alefwall_watch::net::running()[&me].start;
        let open = |path: &Path| open_for(path, FILE_EXECUTE.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).unwrap();
        assert!(runs_from(me, start, &open(&path)));
        assert!(!runs_from(me, start + 1, &open(&path)), "another program had this number");
        let other = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("explorer.exe");
        assert!(!runs_from(me, start, &open(&other)));
        assert!(!runs_from(4, 0, &open(&path)), "Windows itself can't be asked");
        assert_eq!(doubt(me, start, &path, Stamp::of(&path)), None);
        assert_eq!(doubt(me, start, &path, Stamp::of(&other)), Some(Doubt::Unconfirmed));
        assert_eq!(doubt(me, start, &path, None), Some(Doubt::Unconfirmed));
    }
}

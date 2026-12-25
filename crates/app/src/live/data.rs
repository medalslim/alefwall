//! "Count data per app": starts the small helper when the person asks for it, and takes its
//! numbers. The window itself never runs as administrator.

use std::{
    collections::HashMap,
    env,
    fs::OpenOptions,
    os::windows::{fs::OpenOptionsExt, io::OwnedHandle},
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
};

use alefwall_core::counting::Amount;
use alefwall_counter::{
    HELPER_FILE,
    window::{self, Helper, Trouble},
};
use windows::{
    Win32::{
        Foundation::ERROR_CANCELLED,
        Storage::FileSystem::{DELETE, FILE_ADD_FILE, FILE_FLAG_BACKUP_SEMANTICS, FILE_WRITE_DATA, WRITE_DAC},
        System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree, CoUninitialize},
        UI::{
            Shell::{
                FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
                SHGetKnownFolderPath, ShellExecuteExW,
            },
            WindowsAndMessaging::SW_HIDE,
        },
    },
    core::{HSTRING, PCWSTR, w},
};

#[derive(Default)]
enum State {
    #[default]
    Off,
    /// Windows is asking the person, or the helper is on its way.
    Asking,
    On(Helper),
    Ended(Trouble),
}

/// Shared by the switch in Settings and the thread that looks.
#[derive(Clone, Default)]
pub struct Counting(Arc<Mutex<State>>);

/// What has been counted since the last time, and in how many seconds.
#[derive(Default)]
pub struct Counted {
    pub on: bool,
    /// Windows dropped some events, so the amounts are too low.
    pub missed: bool,
    pub seconds: usize,
    pub amounts: HashMap<u32, Amount>,
}

impl Counting {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The person said yes to the line that explains it.
    pub fn start(&self) {
        let mut state = self.state();
        if matches!(*state, State::Asking | State::On(_)) || !can_start() {
            return;
        }
        *state = State::Asking;
        drop(state);
        let mine = self.clone();
        let run = move || {
            let result = window::start(launch);
            let mut state = mine.state();
            // Stopped in the meantime: dropping the helper ends it.
            if matches!(*state, State::Asking) {
                *state = result.map_or_else(State::Ended, State::On);
            }
        };
        if thread::Builder::new().name("ask".into()).spawn(run).is_err() {
            *self.state() = State::Ended(Trouble::NotStarted);
        }
    }

    pub fn stop(&self) {
        *self.state() = State::Off;
    }

    pub fn is_on(&self) -> bool {
        matches!(*self.state(), State::On(_) | State::Asking)
    }

    /// One plain line for Settings.
    pub fn words(&self) -> &'static str {
        match &*self.state() {
            State::Off => "How much each app sends and receives",
            State::Asking => "Windows is asking you",
            State::On(_) => "On until you close Alefwall",
            State::Ended(Trouble::Refused) => "Off, because you said no. That's fine",
            State::Ended(Trouble::Gone) => "It stopped. You can start it again",
            State::Ended(Trouble::NotAllowed) => "Windows didn't allow it",
            State::Ended(Trouble::NotStarted) => "It couldn't start",
            State::Ended(Trouble::Stranger | Trouble::Nonsense) => "Stopped for safety: another program interfered",
        }
    }

    pub fn take(&self) -> Counted {
        let mut state = self.state();
        let State::On(helper) = &mut *state else { return Counted::default() };
        match helper.news() {
            Ok(messages) => {
                let mut counted = Counted { on: true, seconds: messages.len(), ..Counted::default() };
                counted.missed = messages.iter().any(|message| message.missed > 0);
                for (pid, amount) in messages.into_iter().flat_map(|message| message.amounts) {
                    let sum = counted.amounts.entry(pid).or_default();
                    sum.down = sum.down.saturating_add(amount.down);
                    sum.up = sum.up.saturating_add(amount.up);
                }
                counted
            }
            Err(trouble) => {
                *state = State::Ended(trouble);
                Counted::default()
            }
        }
    }
}

/// Whether the helper lies where ordinary programs can't swap it: beside this program, in
/// a folder under Program Files that this very program may not write to either.
pub fn can_start() -> bool {
    let Some(folder) = env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_owned)) else { return false };
    program_files().is_some_and(|safe| folder.starts_with(&safe) && folder != Path::new(&safe)) && out_of_reach(&folder)
}

fn out_of_reach(folder: &Path) -> bool {
    let helper = folder.join(HELPER_FILE);
    let may = |path: &Path, right: u32| {
        // Opening asks Windows and changes nothing.
        OpenOptions::new().access_mode(right).custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0).open(path).is_ok()
    };
    let safe = |path: &Path, write: u32| [write, DELETE.0, WRITE_DAC.0].iter().all(|&right| !may(path, right));
    helper.is_file() && safe(folder, FILE_ADD_FILE.0) && safe(&helper, FILE_WRITE_DATA.0)
}

fn program_files() -> Option<String> {
    // SAFETY: Windows makes the text, and it is given back below.
    unsafe {
        let text = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None).ok()?;
        let path = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        path
    }
}

/// Has Windows ask the person, and starts the helper if they say yes.
fn launch(arguments: &str) -> Result<OwnedHandle, Trouble> {
    let file = env::current_exe().map_err(|_| Trouble::NotStarted)?.with_file_name(HELPER_FILE);
    let (file, arguments) = (HSTRING::from(file.as_path()), HSTRING::from(arguments));
    let mut how = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(arguments.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: everything pointed to lives until after the call, on a thread of its own.
    unsafe {
        let ready = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let started = ShellExecuteExW(&mut how);
        if ready {
            CoUninitialize();
        }
        started.map_err(|e| if e.code() == ERROR_CANCELLED.to_hresult() { Trouble::Refused } else { Trouble::NotStarted })?;
        window::process(how.hProcess.0).ok_or(Trouble::NotStarted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tests run from a folder that this person can write to, so nothing here can ever
    /// make Windows ask.
    #[test]
    fn never_starts_from_a_folder_that_others_can_change() {
        assert!(!can_start());
        let counting = Counting::default();
        counting.start();
        assert!(!counting.is_on());
        assert!(!counting.take().on);

        let folder = env::temp_dir().join(format!("alefwall-place-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(HELPER_FILE), "not a program").unwrap();
        assert!(!out_of_reach(&folder));
        std::fs::remove_dir_all(folder).unwrap();
        assert!(program_files().unwrap().contains(":\\"));
    }
}

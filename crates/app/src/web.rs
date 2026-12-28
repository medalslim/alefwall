//! Apps that go online through Windows' shared web program, such as Teams. Blocking the app
//! doesn't stop that program, so the list has to say so.

use std::collections::{BTreeMap, HashMap};

use alefwall_rules::File;
use alefwall_watch::net::program;
use windows::Win32::{
    Foundation::CloseHandle,
    System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS},
};

const SHARED: &str = "msedgewebview2.exe";

/// The web program that each running app started, by the app's key. It ends with its app, so
/// the number of the one that started it is still that app's.
pub fn users() -> BTreeMap<String, File> {
    let file = |pid| program(pid).and_then(|path| File::new(path.to_str()?));
    started(&running()).into_iter().filter_map(|(web, app)| Some((file(app)?.key(), file(web)?))).collect()
}

/// The web programs and who started each. They also start more of themselves, which don't count.
fn started(all: &HashMap<u32, (u32, bool)>) -> Vec<(u32, u32)> {
    all.iter().filter(|(_, (by, web))| *web && all.get(by).is_some_and(|(_, web)| !web)).map(|(pid, (by, _))| (*pid, *by)).collect()
}

/// Every program's number, who started it, and whether it has the web program's name.
fn running() -> HashMap<u32, (u32, bool)> {
    let mut all = HashMap::new();
    let mut one = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    // SAFETY: the entry states its own size, and the list is closed after it was read.
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return all };
        let mut more = Process32FirstW(list, &mut one).is_ok();
        while more {
            let end = one.szExeFile.iter().position(|unit| *unit == 0).unwrap_or(one.szExeFile.len());
            let web = String::from_utf16_lossy(&one.szExeFile[..end]).eq_ignore_ascii_case(SHARED);
            all.insert(one.th32ProcessID, (one.th32ParentProcessID, web));
            more = Process32NextW(list, &mut one).is_ok();
        }
        let _ = CloseHandle(list);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_app_that_started_it_counts() {
        // An app, its web program, a part of that, and one whose starter is gone.
        let all = HashMap::from([(1, (0, false)), (2, (1, true)), (3, (2, true)), (4, (99, true))]);
        assert_eq!(started(&all), [(2, 1)]);
    }

    #[test]
    fn this_program_is_running() {
        let me = std::process::id();
        assert_eq!(running().get(&me).map(|(_, web)| *web), Some(false));
    }
}

//! Which Windows services run in which process, from the list that Windows gives anyone.

use std::collections::HashMap;

use windows::{
    Win32::{
        Foundation::ERROR_MORE_DATA,
        System::Services::{CloseServiceHandle, ENUM_SERVICE_STATUS_PROCESSW, EnumServicesStatusExW, OpenSCManagerW, SC_ENUM_PROCESS_INFO, SC_MANAGER_ENUMERATE_SERVICE, SERVICE_ACTIVE, SERVICE_WIN32},
    },
    core::PCWSTR,
};

/// The most that Windows gives in one part.
const PART: usize = 256 * 1024;
/// More parts than this have no end.
const MOST_PARTS: usize = 16;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Service {
    /// The short name that rules and programs use.
    pub name: String,
    /// The one people see in Windows.
    pub title: String,
}

/// Those that run, by process number. Empty if Windows doesn't tell.
pub fn services() -> HashMap<u32, Vec<Service>> {
    let mut names: HashMap<u32, Vec<Service>> = HashMap::new();
    // In eights, because Windows puts structures with pointers there.
    let mut room = vec![0u64; PART / 8];
    // SAFETY: the buffer is as long as stated, its texts are read before it is used again,
    // and the handle is closed. Only the right to list is asked for.
    unsafe {
        let Ok(manager) = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ENUMERATE_SERVICE) else { return names };
        let (mut needed, mut count, mut from) = (0, 0, 0);
        for _ in 0..MOST_PARTS {
            let bytes = std::slice::from_raw_parts_mut(room.as_mut_ptr().cast::<u8>(), PART);
            let done = EnumServicesStatusExW(manager, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_ACTIVE, Some(bytes), &mut needed, &mut count, Some(&mut from), PCWSTR::null());
            if done.as_ref().is_err_and(|error| error.code() != ERROR_MORE_DATA.to_hresult()) {
                break;
            }
            let found = std::slice::from_raw_parts(room.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(), count as usize);
            for service in found {
                if let (Ok(name), Ok(title)) = (service.lpServiceName.to_string(), service.lpDisplayName.to_string()) {
                    names.entry(service.ServiceStatusProcess.dwProcessId).or_default().push(Service { name, title });
                }
            }
            if done.is_ok() || count == 0 {
                break;
            }
        }
        let _ = CloseServiceHandle(manager);
    }
    names.remove(&0);
    names.values_mut().for_each(|names| names.sort_by_key(|service| service.title.to_lowercase()));
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_names_its_services() {
        let names = services();
        assert!(names.len() > 10, "{}", names.len());
        assert!(names.values().flatten().all(|service| !service.name.is_empty() && !service.title.is_empty()));
    }
}

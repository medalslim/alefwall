//! Windows Firewall's own rules. They are read from the registry, where Windows keeps them, and
//! turned on or off by Windows itself, each by its exact name. Nothing here can add, delete or
//! rewrite one.



use alefwall_service::home;
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS},
        System::{
            Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, EOAC_NONE, RPC_C_AUTHN_LEVEL_PKT_PRIVACY, RPC_C_IMP_LEVEL_IMPERSONATE},
            Registry::{HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegEnumValueW, RegOpenKeyExW},
            Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE},
            Variant::{VARIANT, VT_BSTR, VariantClear},
            Wmi::{IWbemClassObject, IWbemLocator, IWbemServices, WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_WBEM_COMPLETE, WBEM_GENERIC_FLAG_TYPE, WbemLocator},
        },
        UI::Shell::{FOLDERID_ProgramData, FOLDERID_ProgramFiles, FOLDERID_ProgramFilesCommon, FOLDERID_ProgramFilesX86, FOLDERID_Windows},
    },
    core::{BSTR, HSTRING, PWSTR, w},
};

use crate::inward::{Raw, Wall};

pub const RULES: &str = r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules";
/// Milliseconds for one answer of Windows.
const PATIENCE: i32 = 10_000;

/// "%SystemRoot%\x" with the real folder, asked from Windows and not from the environment. Others
/// can be different ones for Windows Firewall.
pub fn folders(path: &str) -> String {
    let mut parts = path.splitn(3, '%');
    let (Some(""), Some(name), Some(rest)) = (parts.next(), parts.next(), parts.next()) else { return path.into() };
    let which = match name.to_ascii_lowercase().as_str() {
        "systemroot" | "windir" | "systemdrive" => &FOLDERID_Windows,
        "programfiles" => &FOLDERID_ProgramFiles,
        "programfiles(x86)" => &FOLDERID_ProgramFilesX86,
        "commonprogramfiles" => &FOLDERID_ProgramFilesCommon,
        "programdata" => &FOLDERID_ProgramData,
        _ => return path.into(),
    };
    let folder = home::folder(which).and_then(|folder| folder.to_str().map(String::from));
    match folder {
        Some(windows) if name.eq_ignore_ascii_case("systemdrive") => windows.get(..2).map_or_else(|| path.into(), |drive| format!("{drive}{rest}")),
        Some(folder) => folder + rest,
        None => path.into(),
    }
}

/// The same rule with the folders of its program written out.
pub fn written_out(text: &str) -> String {
    text.split('|').map(|part| part.strip_prefix("App=").map_or_else(|| part.into(), |path| format!("App={}", folders(path)))).collect::<Vec<_>>().join("|")
}

/// The one of this PC.
#[derive(Default)]
pub struct Windows {
    services: Option<IWbemServices>,
}

impl Wall for Windows {
    fn rules(&self) -> Option<Vec<Raw>> {
        read()
    }

    fn switch(&mut self, id: &str, on: bool) -> bool {
        if self.services.is_none() {
            self.services = connect().ok();
        }
        self.services.as_ref().is_some_and(|services| switch(services, id, on).is_ok())
    }
}

/// All of them, or None.
fn read() -> Option<Vec<Raw>> {
    let mut key = HKEY::default();
    // SAFETY: the name lives until after the call. Only the right to read is asked for.
    match unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(RULES), None, KEY_READ, &mut key) } {
        ERROR_SUCCESS => {}
        ERROR_FILE_NOT_FOUND => return Some(Vec::new()),
        _ => return None,
    }
    let (mut all, mut whole) = (Vec::new(), false);
    let (mut name, mut text) = (vec![0u16; 16_384], vec![0u16; 32_768]);
    for at in 0.. {
        let (mut length, mut size, mut kind) = (name.len() as u32, (text.len() * 2) as u32, 0);
        // SAFETY: both buffers are as long as stated.
        match unsafe { RegEnumValueW(key, at, Some(PWSTR(name.as_mut_ptr())), &mut length, None, Some(&mut kind), Some(text.as_mut_ptr().cast()), Some(&mut size)) } {
            ERROR_SUCCESS => {}
            done => {
                whole = done == ERROR_NO_MORE_ITEMS;
                break;
            }
        }
        if REG_VALUE_TYPE(kind) == REG_SZ {
            let text = String::from_utf16_lossy(&text[..size as usize / 2]);
            all.push(Raw { id: String::from_utf16_lossy(&name[..length as usize]), text: text.trim_end_matches('\0').into() });
        }
    }
    // SAFETY: it was opened here.
    let _ = unsafe { RegCloseKey(key) };
    whole.then_some(all)
}

fn connect() -> windows::core::Result<IWbemServices> {
    // SAFETY: plain calls to Windows' own objects, on the thread that uses them.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
        let services = locator.ConnectServer(&BSTR::from(r"ROOT\StandardCimv2"), &BSTR::new(), &BSTR::new(), &BSTR::new(), 0, &BSTR::new(), None)?;
        CoSetProxyBlanket(&services, RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE, None, RPC_C_AUTHN_LEVEL_PKT_PRIVACY, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE)?;
        Ok(services)
    }
}

/// The rule with exactly this name, if there is just one.
fn find(services: &IWbemServices, id: &str) -> windows::core::Result<IWbemClassObject> {
    let none = || windows::core::Error::from(ERROR_FILE_NOT_FOUND);
    let name = id.replace('\\', "\\\\").replace('\'', "\\'");
    let words = format!("SELECT * FROM MSFT_NetFirewallRule WHERE InstanceID = '{name}'");
    // SAFETY: the texts live until after the call, and there is room for each answer.
    unsafe {
        let found = services.ExecQuery(&BSTR::from("WQL"), &BSTR::from(words), WBEM_FLAG_FORWARD_ONLY, None)?;
        CoSetProxyBlanket(&found, RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE, None, RPC_C_AUTHN_LEVEL_PKT_PRIVACY, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE)?;
        let mut two: [Option<IWbemClassObject>; 2] = [None, None];
        let mut count = 0;
        // Fewer than asked for is no error, and just what is wanted here.
        found.Next(PATIENCE, &mut two, &mut count).ok()?;
        let [Some(one), None] = two else { return Err(none()) };
        if word(&one, w!("InstanceID"))? == id { Ok(one) } else { Err(none()) }
    }
}

fn word(object: &IWbemClassObject, name: windows::core::PCWSTR) -> windows::core::Result<String> {
    let mut value = VARIANT::default();
    // SAFETY: the value is ours, only a text is read as one, and it is given back below.
    unsafe {
        object.Get(name, 0, &mut value, None, None)?;
        let inner = &value.Anonymous.Anonymous;
        let text = if inner.vt == VT_BSTR { String::from_utf16_lossy(&inner.Anonymous.bstrVal) } else { String::new() };
        let _ = VariantClear(&mut value);
        Ok(text)
    }
}

fn switch(services: &IWbemServices, id: &str, on: bool) -> windows::core::Result<()> {
    let rule = find(services, id)?;
    let path = word(&rule, w!("__PATH"))?;
    let what = BSTR::from(if on { "Enable" } else { "Disable" });
    // SAFETY: the texts live until after the call.
    unsafe { services.ExecMethod(&BSTR::from(path), &what, WBEM_GENERIC_FLAG_TYPE(WBEM_FLAG_RETURN_WBEM_COMPLETE.0), None, None, None, None) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_written_out() {
        let root = std::env::var("SystemRoot").unwrap();
        assert_eq!(folders("%SystemRoot%\\a.exe").to_lowercase(), format!("{root}\\a.exe").to_lowercase());
        assert_eq!(folders("%systemdrive%\\a.exe"), format!("{}\\a.exe", &root[..2]));
        for same in ["C:\\100%\\a.exe", "%nobody%\\a.exe", "%LOCALAPPDATA%\\a.exe", "System", "%"] {
            assert_eq!(folders(same), same);
        }
    }

    /// Reads this PC's own rules and changes none. Nothing about them is written down.
    #[test]
    fn windows_finds_a_rule_by_its_exact_name() {
        let rules = Windows::default().rules().expect("rules");
        assert!(rules.len() > 20);
        let services = connect().expect("Windows' own list");
        let one = rules.iter().find(|rule| rule.id.starts_with("CoreNet-")).expect("one of Windows' own");
        assert!(word(&find(&services, &one.id).expect("the rule"), w!("__PATH")).unwrap().contains("MSFT_NetFirewallRule"));
        for none in ["no such rule", "x' OR InstanceID LIKE '%", "x\\"] {
            assert!(find(&services, none).is_err(), "{none}");
        }
    }
}

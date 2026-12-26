//! Reads Windows Firewall's rules, and never changes one. Only while the Ports page is on
//! screen. A second copy of Alefwall does it and then ends, because Windows needs a lot of
//! memory for the names of its rules.

use std::{
    collections::HashMap,
    io::{Read, Write},
    net::IpAddr,
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    sync::{Arc, Mutex, mpsc::channel},
    thread,
    time::Duration,
};

use alefwall_core::inbound::{Place, Rule, Wall};
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, FILETIME},
        NetworkManagement::IpHelper::{ConvertInterfaceGuidToLuid, FreeMibTable, GetUnicastIpAddressTable},
        Networking::{
            NetworkListManager::{INetworkConnection, INetworkListManager, NLM_NETWORK_CATEGORY_DOMAIN_AUTHENTICATED, NLM_NETWORK_CATEGORY_PRIVATE, NetworkListManager},
            WinSock::{AF_INET, AF_INET6, AF_UNSPEC, IpDadStatePreferred},
        },
        System::{
            Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx},
            Registry::{HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ, REG_VALUE_TYPE, RRF_RT_REG_DWORD, RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegGetValueW, RegOpenKeyExW, RegQueryInfoKeyW},
            Threading::CREATE_NO_WINDOW,
        },
        UI::Shell::SHLoadIndirectString,
    },
    core::{GUID, HSTRING, PWSTR},
};

use super::names;
use crate::safety::{contained, locked};

/// Starts the copy that only reads the rules.
pub const READ_RULES: &str = "--read-rules";
const PATIENCE: Duration = Duration::from_secs(10);
const LARGEST: u64 = 16 * 1024 * 1024;

const POLICY: &str = "SYSTEM\\CurrentControlSet\\Services\\SharedAccess\\Parameters\\FirewallPolicy";
/// What a company sets for its PCs.
const COMPANY: &str = "SOFTWARE\\Policies\\Microsoft\\WindowsFirewall";
const NETWORKS: &str = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\NetworkList\\Profiles";
/// Domain, private and public, as in `inbound::KINDS`.
const KINDS: [&str; 3] = ["DomainProfile", "StandardProfile", "PublicProfile"];
/// The rules that people and programs on this PC make, those for Store apps, and those of
/// a company or school.
fn lists() -> [(&'static str, String); 4] {
    [("here", format!("{POLICY}\\FirewallRules")), ("policy", format!("{POLICY}\\RestrictedServices\\AppIso\\FirewallRules")), ("policy", format!("{POLICY}\\Mdm\\FirewallRules")), ("policy", format!("{COMPANY}\\FirewallRules"))]
}

struct Key(HKEY);

impl Key {
    /// None if there is no such key, and an error if it can't be read.
    fn open(path: &str) -> windows::core::Result<Option<Self>> {
        let mut key = HKEY::default();
        // SAFETY: the name lives until after the call. Only the right to read is asked for.
        match unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(path), None, KEY_READ, &mut key) } {
            ERROR_SUCCESS => Ok(Some(Self(key))),
            ERROR_FILE_NOT_FOUND => Ok(None),
            error => Err(error.to_hresult().into()),
        }
    }

    fn changed(&self) -> u64 {
        let mut time = FILETIME::default();
        // SAFETY: only the time is asked for.
        let _ = unsafe { RegQueryInfoKeyW(self.0, None, None, None, None, None, None, None, None, None, None, Some(&mut time)) };
        u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime)
    }

    fn keys(&self) -> Vec<String> {
        let mut all = Vec::new();
        for at in 0..1000 {
            let (mut name, mut length) = ([0u16; 256], 256);
            // SAFETY: the buffer is as long as stated.
            if unsafe { RegEnumKeyExW(self.0, at, Some(PWSTR(name.as_mut_ptr())), &mut length, None, None, None, None) } != ERROR_SUCCESS {
                break;
            }
            all.push(String::from_utf16_lossy(&name[..length as usize]));
        }
        all
    }

    /// All its texts by name, and whether there is anything else among them. An error if one can't
    /// be read, because a rule would be missing.
    fn texts(&self) -> windows::core::Result<(Vec<(String, String)>, bool)> {
        let (mut all, mut other) = (Vec::new(), false);
        let (mut name, mut text) = (vec![0u16; 16_384], vec![0u16; 32_768]);
        for at in 0.. {
            let (mut length, mut size, mut kind) = (name.len() as u32, (text.len() * 2) as u32, 0);
            // SAFETY: both buffers are as long as stated.
            let done = unsafe { RegEnumValueW(self.0, at, Some(PWSTR(name.as_mut_ptr())), &mut length, None, Some(&mut kind), Some(text.as_mut_ptr().cast()), Some(&mut size)) };
            if done.0 == 259 {
                break;
            }
            done.ok()?;
            if REG_VALUE_TYPE(kind) == REG_SZ {
                let text = String::from_utf16_lossy(&text[..size as usize / 2]);
                all.push((String::from_utf16_lossy(&name[..length as usize]), text.trim_end_matches('\0').into()));
            } else {
                other = true;
            }
        }
        Ok((all, other))
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: it was opened here.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn number(path: &str, name: &str) -> Option<u32> {
    let (mut value, mut size) = (0u32, 4);
    // SAFETY: the value is as long as stated, and only numbers are taken.
    let read = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, &HSTRING::from(path), &HSTRING::from(name), RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut size)) };
    (read == ERROR_SUCCESS).then_some(value)
}

/// What the copy does: everything in lines, and "end" only if nothing is missing.
pub fn read_for_window() {
    let _ = contained(|| {
        if let Some(text) = write() {
            let _ = std::io::stdout().write_all(text.as_bytes());
        }
    });
}

fn write() -> Option<String> {
    // Without its service, Windows Firewall does nothing, whatever its rules say.
    if !names::services().values().flatten().any(|service| service.name.eq_ignore_ascii_case("mpssvc")) {
        return None;
    }
    let mut out = String::new();
    for (at, kind) in KINDS.iter().enumerate() {
        let (here, company) = (format!("{POLICY}\\{kind}"), format!("{COMPANY}\\{kind}"));
        // It may say that the rules made on this PC don't count.
        if number(&company, "AllowLocalPolicyMerge") == Some(0) {
            return None;
        }
        let value = |name: &str| number(&company, name).or_else(|| number(&here, name));
        let set = [value("EnableFirewall")? != 0, value("DoNotAllowExceptions").is_some_and(|v| v != 0), value("DefaultInboundAction") == Some(0)];
        out += &format!("kind\t{at}\t{}\n", set.map(|on| if on { "1" } else { "0" }).concat());
    }
    for (kind, addresses) in networks()? {
        let addresses: Vec<_> = addresses.iter().map(IpAddr::to_string).collect();
        out += &format!("network\t{kind}\t{}\n", addresses.join(","));
    }
    let mut known = HashMap::new();
    for (place, path) in lists() {
        let Some(key) = Key::open(&path).ok()? else { continue };
        let (texts, other) = key.texts().ok()?;
        let mut unread = other;
        for (id, text) in texts {
            match Rule::read(&id, Place::Here, &text) {
                Ok(Some(_)) => out += &format!("rule\t{place}\t{}\t{}\n", line(&id), line(&plain(&text, &mut known))),
                // Most are off or for going out.
                Ok(None) => {}
                Err(_) => unread = true,
            }
        }
        if unread {
            out += "unread\n";
        }
    }
    Some(out + "end\n")
}

fn line(text: &str) -> String {
    text.replace(char::is_control, " ")
}

/// The same rule with its folders and its name written out.
fn plain(text: &str, known: &mut HashMap<String, String>) -> String {
    let parts = text.split('|').filter(|part| !part.starts_with("Desc=") && !part.starts_with("EmbedCtxt="));
    let parts: Vec<_> = parts.map(|part| match part.split_once('=') {
        Some(("App", path)) => format!("App={}", folders(path)),
        Some(("Name", name)) if name.starts_with('@') => format!("Name={}", known.entry(name.into()).or_insert_with(|| words(name).unwrap_or_default()).replace('|', " ")),
        _ => part.into(),
    }).collect();
    parts.join("|")
}

/// "%SystemRoot%\x" with the real folder. Others can be different ones for Windows Firewall.
fn folders(path: &str) -> String {
    const SAME: [&str; 7] = ["SystemRoot", "windir", "SystemDrive", "ProgramFiles", "ProgramFiles(x86)", "CommonProgramFiles", "ProgramData"];
    let mut parts = path.splitn(3, '%');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(""), Some(name), Some(rest)) if SAME.iter().any(|same| same.eq_ignore_ascii_case(name)) => std::env::var(name).map_or_else(|_| path.into(), |folder| folder + rest),
        _ => path.into(),
    }
}

/// The text behind "@file.dll,-1".
fn words(name: &str) -> Option<String> {
    let mut text = [0u16; 512];
    // SAFETY: the buffer is as long as stated.
    unsafe { SHLoadIndirectString(&HSTRING::from(name), &mut text, None) }.ok()?;
    let end = text.iter().position(|c| *c == 0)?;
    Some(String::from_utf16_lossy(&text[..end])).filter(|text| !text.is_empty() && !text.starts_with('@'))
}

/// The networks this PC is in, by kind. Windows treats one it doesn't know as public.
fn networks() -> Option<Vec<(usize, Vec<IpAddr>)>> {
    let mut kinds: HashMap<u64, usize> = HashMap::new();
    // SAFETY: plain questions to Windows' own list of networks, on this copy's only thread.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
        let manager: INetworkListManager = CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL).ok()?;
        let all = manager.GetNetworkConnections().ok()?;
        loop {
            let mut next: [Option<INetworkConnection>; 1] = [None];
            let mut count = 0;
            if all.Next(&mut next, Some(&mut count)).is_err() || count == 0 {
                break;
            }
            let Some(connection) = next[0].take() else { break };
            let (network, card): (_, GUID) = (connection.GetNetwork().ok()?, connection.GetAdapterId().ok()?);
            let mut luid = Default::default();
            if ConvertInterfaceGuidToLuid(&card, &mut luid).is_ok() {
                kinds.insert(luid.Value, match network.GetCategory().ok()? {
                    NLM_NETWORK_CATEGORY_DOMAIN_AUTHENTICATED => 0,
                    NLM_NETWORK_CATEGORY_PRIVATE => 1,
                    _ => 2,
                });
            }
        }
    }
    let mut networks: HashMap<u64, Vec<IpAddr>> = HashMap::new();
    for (card, address) in addresses()? {
        networks.entry(card).or_default().push(address);
    }
    Some(networks.into_iter().map(|(card, addresses)| (kinds.get(&card).copied().unwrap_or(2), addresses)).collect())
}

/// The addresses of this PC, each with its card.
fn addresses() -> Option<Vec<(u64, IpAddr)>> {
    let mut all = Vec::new();
    // SAFETY: Windows makes the table, and it is given back below. Which kind of address a
    // row has is looked at before it is read.
    unsafe {
        let mut table = std::ptr::null_mut();
        GetUnicastIpAddressTable(AF_UNSPEC, &mut table).ok().ok()?;
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        for row in rows.iter().filter(|row| row.DadState == IpDadStatePreferred) {
            let address: IpAddr = match row.Address.si_family {
                AF_INET => u32::from_be(row.Address.Ipv4.sin_addr.S_un.S_addr).to_be_bytes().into(),
                AF_INET6 => row.Address.Ipv6.sin6_addr.u.Byte.into(),
                _ => continue,
            };
            if !address.is_loopback() {
                all.push((row.InterfaceLuid.Value, address));
            }
        }
        FreeMibTable(table.cast());
    }
    Some(all)
}

/// Something else as soon as a rule, a setting or a network may have changed.
type Stamp = (Vec<u64>, Vec<(u64, IpAddr)>);

fn stamp() -> Stamp {
    let paths = lists().into_iter().map(|(_, path)| path).chain(KINDS.iter().flat_map(|kind| [format!("{POLICY}\\{kind}"), format!("{COMPANY}\\{kind}")]));
    let changed = |path: &str| Key::open(path).ok().flatten().map_or(0, |key| key.changed());
    let mut times: Vec<_> = paths.map(|path| changed(&path)).collect();
    let networks = Key::open(NETWORKS).ok().flatten().map(|key| key.keys()).unwrap_or_default();
    times.extend(networks.iter().map(|name| changed(&format!("{NETWORKS}\\{name}"))));
    (times, addresses().unwrap_or_default())
}

/// What is known of the rules at this moment.
#[derive(Clone, Default)]
pub enum Known {
    /// They are being read for the first time.
    #[default]
    Reading,
    /// They couldn't be read.
    Nothing,
    Rules(Arc<Wall>),
}

/// Keeps the rules as they are now. Dropped with the page.
#[derive(Default)]
pub struct Rules {
    known: Arc<Mutex<Known>>,
    stamp: Option<Stamp>,
    busy: Arc<Mutex<()>>,
}

impl Rules {
    pub fn look(&mut self) -> Known {
        // One reading at a time. The next look sees what changed meanwhile.
        if let Ok(free) = self.busy.try_lock() {
            drop(free);
            let now = stamp();
            if self.stamp.as_ref() != Some(&now) {
                self.stamp = Some(now);
                let (known, busy) = (self.known.clone(), self.busy.clone());
                let read = move || {
                    let _busy = locked(&busy);
                    let wall = contained(have_read).flatten();
                    *locked(&known) = wall.map_or(Known::Nothing, |wall| Known::Rules(Arc::new(wall)));
                };
                if thread::Builder::new().name("rules".into()).spawn(read).is_err() {
                    *locked(&self.known) = Known::Nothing;
                }
            }
        }
        locked(&self.known).clone()
    }
}

/// The test program can't start itself as a copy, so it reads them itself.
fn have_read() -> Option<Wall> {
    if cfg!(test) {
        return Wall::from_lines(write()?.lines());
    }
    let program = std::env::current_exe().ok()?;
    let mut copy = Command::new(program).arg(READ_RULES).creation_flags(CREATE_NO_WINDOW.0).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let from = copy.stdout.take()?;
    let (tell, told) = channel();
    thread::spawn(move || {
        let mut text = String::new();
        let read = from.take(LARGEST).read_to_string(&mut text);
        let _ = tell.send(read.map(|_| text));
    });
    let text = told.recv_timeout(PATIENCE);
    // It has ended by itself, or it hangs.
    let _ = copy.kill();
    let _ = copy.wait();
    Wall::from_lines(text.ok()?.ok()?.lines())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On this PC's own rules, but nothing about them is written down.
    #[test]
    fn the_rules_of_this_pc_can_be_read_without_rights() {
        let text = write().expect("rules");
        let wall = Wall::from_lines(text.lines()).expect("whole");
        assert!(wall.rules.len() > 20 && !wall.networks.is_empty() && !wall.unread);
        assert!(wall.rules.iter().all(|rule| rule.program.as_ref().is_none_or(|program| !program.contains('%'))));
        assert!(wall.rules.iter().filter(|rule| rule.name.starts_with('@')).count() == 0);
        assert_eq!(stamp(), stamp());
    }

    #[test]
    fn folders_and_names_are_written_out() {
        let root = std::env::var("SystemRoot").unwrap();
        assert_eq!(folders("%SystemRoot%\\a.exe"), format!("{root}\\a.exe"));
        for same in ["C:\\100%\\a.exe", "%nobody%\\a.exe", "%LOCALAPPDATA%\\a.exe", "System", "%"] {
            assert_eq!(folders(same), same);
        }
        let text = plain("v2.33|Name=a|Desc=long|App=System|\u{7}", &mut HashMap::new());
        assert_eq!(line(&text), "v2.33|Name=a|App=System| ");
    }
}

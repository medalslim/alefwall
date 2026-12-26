//! Who is connected, from the lists that Windows gives to any program. Nothing is opened,
//! looked into or stopped.

use std::{
    collections::HashMap,
    ffi::c_void,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::PathBuf,
};

use windows::{
    Wdk::System::SystemInformation::{NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS},
    Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, HANDLE, UNICODE_STRING},
        NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp},
        Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC},
        Storage::FileSystem::QueryDosDeviceW,
    },
    core::{HSTRING, PWSTR},
};

use crate::flows::{Ends, Listed, State};

/// An open connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Link {
    pub pid: u32,
    pub local: IpAddr,
    pub local_port: u16,
    pub remote: IpAddr,
    pub port: u16,
}

impl Link {
    fn leaves(&self) -> bool {
        !self.remote.is_loopback() && !self.remote.is_unspecified() && self.remote != self.local
    }
}

/// One of the four lists, as whole numbers of four bytes.
fn list(ask: impl Fn(Option<*mut c_void>, *mut u32) -> u32) -> Option<Vec<u32>> {
    let mut size = 16 * 1024u32;
    // It can grow between two questions.
    for _ in 0..5 {
        let mut buffer = vec![0u32; size as usize / 4 + 1];
        size = buffer.len() as u32 * 4;
        match ask(Some(buffer.as_mut_ptr().cast()), &mut size) {
            0 => return Some(buffer),
            code if code == ERROR_INSUFFICIENT_BUFFER.0 => size += 4096,
            _ => return None,
        }
    }
    None
}

fn rows<const N: usize>(list: &[u32]) -> impl Iterator<Item = &[u32; N]> {
    let count = list.first().map_or(0, |&n| n as usize);
    list.get(1..).unwrap_or_default().as_chunks::<N>().0.iter().take(count)
}

fn four(n: u32) -> IpAddr {
    Ipv4Addr::from(n.to_le_bytes()).into()
}
fn six(n: &[u32]) -> IpAddr {
    let mut bytes = [0; 16];
    for (to, from) in bytes.chunks_exact_mut(4).zip(n) {
        to.copy_from_slice(&from.to_le_bytes());
    }
    // An old-style address in new-style clothes is shown as what it is.
    Ipv6Addr::from(bytes).to_canonical()
}
/// Ports are stored with their two bytes the other way round.
fn port(n: u32) -> u16 {
    (n as u16).swap_bytes()
}

const ESTABLISHED: u32 = 5;

/// All open TCP connections that leave this PC.
pub fn links() -> Option<Vec<Link>> {
    Some(open()?.into_iter().filter(Link::leaves).collect())
}

/// The addresses of this PC itself.
pub fn mine() -> std::collections::HashSet<IpAddr> {
    let mut all = std::collections::HashSet::new();
    let mut table = std::ptr::null_mut();
    // SAFETY: Windows makes the table, and it is read before it is freed.
    unsafe {
        if GetUnicastIpAddressTable(AF_UNSPEC, &mut table).is_ok() {
            let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
            all.extend(rows.iter().map(|row| address(row)));
            FreeMibTable(table.cast());
        }
    }
    all
}

/// Everything in Windows' lists of TCP, also what is only beginning or ending, and which
/// programs wait at which ports. Pairs that stay on this PC are left out.
pub fn listed() -> Option<Listed> {
    const LISTENING: u32 = 2;
    let ask = |family: u32| {
        // SAFETY: the buffer is as long as stated.
        list(|to, size| unsafe { GetExtendedTcpTable(to, size, false, family, TCP_TABLE_OWNER_PID_ALL, 0) })
    };
    let (old, new) = (ask(AF_INET.0.into())?, ask(AF_INET6.0.into())?);
    let old = rows::<6>(&old).map(|r| (r[0], old_link(r)));
    let new = rows::<14>(&new).map(|r| (r[12], new_link(r)));
    let mut listed = Listed::default();
    for (state, link) in old.chain(new) {
        let state = match state {
            LISTENING => {
                listed.waiting.insert((link.pid, link.local_port));
                continue;
            }
            3 | 4 => State::Connecting,
            ESTABLISHED => State::Open,
            6..=10 => State::Closing,
            // Over, and kept by Windows for a while with no program.
            _ => continue,
        };
        if link.leaves() {
            let Link { pid, local, local_port, remote, port } = link;
            listed.links.push((Ends { pid, udp: false, local, local_port, remote, port }, state));
        }
    }
    Some(listed)
}

fn old_link(r: &[u32; 6]) -> Link {
    Link { local: four(r[1]), local_port: port(r[2]), remote: four(r[3]), port: port(r[4]), pid: r[5] }
}
fn new_link(r: &[u32; 14]) -> Link {
    Link { local: six(&r[0..4]), local_port: port(r[5]), remote: six(&r[6..10]), port: port(r[11]), pid: r[13] }
}

fn open() -> Option<Vec<Link>> {
    let ask = |family: u32| {
        // SAFETY: the buffer is as long as stated.
        list(|to, size| unsafe { GetExtendedTcpTable(to, size, false, family, TCP_TABLE_OWNER_PID_CONNECTIONS, 0) })
    };
    let (old, new) = (ask(AF_INET.0.into())?, ask(AF_INET6.0.into())?);
    let old = rows::<6>(&old).filter(|r| r[0] == ESTABLISHED).map(old_link);
    let new = rows::<14>(&new).filter(|r| r[12] == ESTABLISHED).map(new_link);
    Some(old.chain(new).collect())
}

/// Programs with an open UDP port. Windows does not say whether it is being used.
pub fn udp() -> Option<Vec<u32>> {
    let ask = |family: u32| {
        // SAFETY: the buffer is as long as stated.
        list(|to, size| unsafe { GetExtendedUdpTable(to, size, false, family, UDP_TABLE_OWNER_PID, 0) })
    };
    let (old, new) = (ask(AF_INET.0.into())?, ask(AF_INET6.0.into())?);
    let old = rows::<3>(&old).filter(|r| !four(r[0]).is_loopback()).map(|r| r[2]);
    let new = rows::<7>(&new).filter(|r| !six(&r[0..4]).is_loopback()).map(|r| r[6]);
    let mut pids: Vec<_> = old.chain(new).collect();
    pids.sort_unstable();
    pids.dedup();
    Some(pids)
}

/// A port that waits for others: a TCP port that listens, or an open UDP port.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Door {
    pub pid: u32,
    pub udp: bool,
    pub address: IpAddr,
    pub port: u16,
}

/// All of them. Windows does not say whether an open UDP port is being used.
pub fn doors() -> Option<Vec<Door>> {
    // SAFETY: in both, the buffer is as long as stated.
    let tcp = |family: u32| list(|to, size| unsafe { GetExtendedTcpTable(to, size, false, family, TCP_TABLE_OWNER_PID_LISTENER, 0) });
    let udp = |family: u32| list(|to, size| unsafe { GetExtendedUdpTable(to, size, false, family, UDP_TABLE_OWNER_PID, 0) });
    let (old, new) = (AF_INET.0.into(), AF_INET6.0.into());
    let (tcp_old, tcp_new, udp_old, udp_new) = (tcp(old)?, tcp(new)?, udp(old)?, udp(new)?);
    let listens = |link: Link| Door { pid: link.pid, udp: false, address: link.local, port: link.local_port };
    let mut all: Vec<_> = rows::<6>(&tcp_old).map(|r| listens(old_link(r))).collect();
    all.extend(rows::<14>(&tcp_new).map(|r| listens(new_link(r))));
    all.extend(rows::<3>(&udp_old).map(|r| Door { pid: r[2], udp: true, address: four(r[0]), port: port(r[1]) }));
    all.extend(rows::<7>(&udp_new).map(|r| Door { pid: r[6], udp: true, address: six(&r[0..4]), port: port(r[5]) }));
    Some(all)
}

/// In a home or office network, or this very link.
pub fn is_nearby(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(a) => a.is_private() || a.is_link_local() || a.is_multicast() || a.is_broadcast(),
        IpAddr::V6(a) => a.is_unique_local() || a.is_unicast_link_local() || a.is_multicast(),
    }
}

/// One program's file.
pub fn program(pid: u32) -> Option<PathBuf> {
    Paths::new().of(pid)
}

/// Finds the program file behind a process number. Windows tells from its own list, so
/// the process itself is never opened. That matters for games and their anti-cheat.
pub struct Paths {
    drives: Vec<(String, String)>,
}

impl Paths {
    pub fn new() -> Self {
        let device = |letter: char| {
            let drive = format!("{letter}:");
            let mut name = [0u16; 512];
            // SAFETY: the buffer is as long as stated.
            let length = unsafe { QueryDosDeviceW(&HSTRING::from(&drive), Some(&mut name)) };
            let end = name.iter().position(|&c| c == 0)?;
            (length > 0).then(|| (String::from_utf16_lossy(&name[..end]) + "\\", drive + "\\"))
        };
        Self { drives: ('A'..='Z').filter_map(device).collect() }
    }

    pub fn of(&self, pid: u32) -> Option<PathBuf> {
        #[repr(C)]
        struct Ask {
            pid: HANDLE,
            name: UNICODE_STRING,
        }
        const PROCESS_ID_INFORMATION: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(88);
        let mut text = [0u16; 1024];
        let mut ask = Ask {
            pid: HANDLE(pid as usize as *mut c_void),
            name: UNICODE_STRING {
                Length: 0,
                MaximumLength: size_of_val(&text) as u16,
                Buffer: PWSTR(text.as_mut_ptr()),
            },
        };
        // SAFETY: Windows writes the name into `text`, which is as long as stated.
        let answer = unsafe {
            let size = size_of::<Ask>() as u32;
            NtQuerySystemInformation(PROCESS_ID_INFORMATION, (&raw mut ask).cast(), size, std::ptr::null_mut())
        };
        let name = text.get(..usize::from(ask.name.Length) / 2)?;
        (answer.is_ok() && !name.is_empty()).then(|| self.usual(&String::from_utf16_lossy(name)))
    }

    /// `\Device\HarddiskVolume3\x.exe` as `C:\x.exe`.
    fn usual(&self, name: &str) -> PathBuf {
        let drive = self.drives.iter().find_map(|(device, drive)| Some((name.strip_prefix(device)?, drive)));
        drive.map_or_else(|| name.into(), |(rest, drive)| PathBuf::from(format!("{drive}{rest}")))
    }
}

/// # Safety
/// The row must come from Windows, so that its kind of address is right.
unsafe fn address(row: &MIB_UNICASTIPADDRESS_ROW) -> IpAddr {
    // SAFETY: as promised by the caller.
    unsafe {
        match row.Address.si_family {
            AF_INET => Ipv4Addr::from(row.Address.Ipv4.sin_addr.S_un.S_addr.to_le_bytes()).into(),
            _ => Ipv6Addr::from(row.Address.Ipv6.sin6_addr.u.Byte).into(),
        }
    }
}

/// What the network cards have carried since they started, and the tunnel's addresses.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cards {
    pub down: u64,
    pub up: u64,
    /// Goes up or down with each connection that comes or goes, a VPN's included.
    pub active: usize,
    pub tunnel: Vec<IpAddr>,
}

/// Counts real network cards only. A VPN's own card carries the same data again.
pub fn cards(tunnel: &str) -> Option<Cards> {
    const HARDWARE: u8 = 1;
    const FILTER: u8 = 2;
    let mut cards = Cards::default();
    let mut index = None;
    // SAFETY: Windows makes both tables, and they are read before they are freed.
    unsafe {
        let mut table = std::ptr::null_mut();
        GetIfTable2(&mut table).ok().ok()?;
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        for row in rows.iter().filter(|row| row.OperStatus == IfOperStatusUp) {
            let flags = row.InterfaceAndOperStatusFlags._bitfield;
            if flags & FILTER != 0 {
                continue;
            }
            cards.active += 1;
            if flags & HARDWARE != 0 {
                cards.down += row.InOctets;
                cards.up += row.OutOctets;
            }
            let end = row.Alias.iter().position(|&c| c == 0).unwrap_or(0);
            if !tunnel.is_empty() && String::from_utf16_lossy(&row.Alias[..end]) == tunnel {
                index = Some(row.InterfaceIndex);
            }
        }
        FreeMibTable(table.cast());
        let mut table = std::ptr::null_mut();
        if index.is_some() && GetUnicastIpAddressTable(AF_UNSPEC, &mut table).is_ok() {
            let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
            for row in rows.iter().filter(|row| Some(row.InterfaceIndex) == index) {
                cards.tunnel.push(address(row));
            }
            FreeMibTable(table.cast());
        }
    }
    Some(cards)
}

/// Whether a VPN's own network card is up. What it carries is also counted for the apps
/// that sent it.
pub fn tunnel_is_up() -> bool {
    // Virtual cards as VPNs make them, and dial-up. Those of virtual PCs say they are Ethernet.
    const KINDS: [u32; 2] = [53, 23];
    let mut table = std::ptr::null_mut();
    // SAFETY: Windows makes the table, and it is read before it is freed.
    unsafe {
        if GetIfTable2(&mut table).ok().is_err() {
            return false;
        }
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        let up = rows.iter().any(|row| row.OperStatus == IfOperStatusUp && KINDS.contains(&row.Type));
        FreeMibTable(table.cast());
        up
    }
}

/// Counts how many of these are new since the last look, for each program.
#[derive(Default)]
pub struct News(std::collections::HashSet<Link>);

impl News {
    pub fn since(&mut self, links: &[Link]) -> HashMap<u32, usize> {
        let now = links.iter().copied().collect();
        let mut new = HashMap::new();
        // Everything is new at the first look, which says nothing.
        if !self.0.is_empty() {
            for link in links.iter().filter(|link| !self.0.contains(link)) {
                *new.entry(link.pid).or_default() += 1;
            }
        }
        self.0 = now;
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, UdpSocket};

    #[test]
    fn reads_addresses_and_ports_the_right_way_round() {
        let table = [2, 5, 0x0100000a, 0x5000, 0x097100cb, 0xbb01, 42, 1, 0, 0, 0, 0, 7, 99];
        let found: Vec<_> = rows::<6>(&table).collect();
        assert_eq!(found.len(), 2, "never past the stated number");
        assert_eq!(four(found[0][3]).to_string(), "203.0.113.9");
        assert_eq!((port(found[0][4]), port(found[0][2])), (443, 80));
        assert_eq!(rows::<6>(&[9, 1, 2]).count(), 0, "a cut-off list");
        assert_eq!(six(&[0, 0, 0xffff0000, 0x097100cb]).to_string(), "203.0.113.9");
    }

    #[test]
    fn finds_our_own_port_and_program() {
        let me = std::process::id();
        assert!(!udp().unwrap().contains(&me));
        let _open = UdpSocket::bind("0.0.0.0:0").unwrap();
        assert!(udp().unwrap().contains(&me));
        let path = Paths::new().of(me).unwrap();
        assert_eq!(path.canonicalize().unwrap(), std::env::current_exe().unwrap().canonicalize().unwrap());
        assert_eq!(Paths::new().of(3), None, "never a real number");
    }

    /// Both kinds of addresses, in connections of this test with itself.
    #[test]
    fn both_kinds_of_connections_are_seen() {
        let me = std::process::id();
        for address in ["127.0.0.1:0", "[::1]:0"] {
            let here = TcpListener::bind(address).unwrap();
            let there = std::net::TcpStream::connect(here.local_addr().unwrap()).unwrap();
            let (from, to) = (there.local_addr().unwrap(), there.peer_addr().unwrap());
            let seen = open().unwrap().iter().any(|l| (l.pid, l.local, l.local_port, l.remote, l.port) == (me, from.ip(), from.port(), to.ip(), to.port()));
            assert!(seen, "{address}");
        }
    }

    #[test]
    fn talking_to_itself_is_not_online() {
        let here = TcpListener::bind("127.0.0.1:0").unwrap();
        let _there = std::net::TcpStream::connect(here.local_addr().unwrap()).unwrap();
        assert!(links().unwrap().iter().all(|l| l.pid != std::process::id()));
    }

    /// The list with everything holds whatever the list of open ones has. Connections come and
    /// go between two questions, so it may take a few tries.
    #[test]
    fn nothing_that_is_open_is_missing_from_the_whole_list() {
        let same = (0..20).any(|_| {
            let all: std::collections::HashSet<_> = listed().unwrap().links.into_iter().map(|(ends, _)| (ends.pid, ends.local, ends.local_port, ends.remote, ends.port)).collect();
            links().unwrap().iter().all(|l| all.contains(&(l.pid, l.local, l.local_port, l.remote, l.port)))
        });
        assert!(same);
        let here = TcpListener::bind("127.0.0.1:0").unwrap();
        assert!(listed().unwrap().waiting.contains(&(std::process::id(), here.local_addr().unwrap().port())));
        assert!(mine().iter().any(|address| address.is_loopback()));
    }

    #[test]
    fn cards_only_count_up() {
        let (a, b) = (cards("").unwrap(), cards("no such card").unwrap());
        assert!(b.down >= a.down && b.up >= a.up && b.tunnel.is_empty());
    }

    #[test]
    fn only_later_connections_are_new() {
        let link = |port| Link { pid: 5, local: four(1), local_port: port, remote: four(2), port: 443 };
        let mut news = News::default();
        assert!(news.since(&[link(1)]).is_empty());
        assert_eq!(news.since(&[link(1), link(2), link(3)])[&5], 2);
        assert!(news.since(&[link(3)]).is_empty());
    }
}

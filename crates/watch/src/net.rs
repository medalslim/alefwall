//! Who is connected, from the lists that Windows gives to any program. Nothing is opened,
//! looked into or stopped.

use std::{
    collections::HashMap,
    ffi::{OsString, c_void},
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    os::windows::ffi::OsStringExt,
    path::PathBuf,
};

use windows::{
    Wdk::System::SystemInformation::{NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS, SystemProcessInformation},
    Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, HANDLE, STATUS_INFO_LENGTH_MISMATCH, UNICODE_STRING},
        NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp},
        Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC},
        System::WindowsProgramming::SYSTEM_PROCESS_INFORMATION,
    },
    core::PWSTR,
};

use alefwall_core::exact::device;

use crate::flows::{Ends, Listed, State, Unread};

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

/// The lists of old-style and new-style addresses. Each may fail on its own.
type Both = [Option<Vec<u32>>; 2];

fn both(ask: impl Fn(u32) -> Option<Vec<u32>>) -> Both {
    [AF_INET, AF_INET6].map(|family| ask(family.0.into()))
}

fn tcp(what: TCP_TABLE_CLASS) -> Both {
    // SAFETY: the buffer is as long as stated.
    both(|family| list(|to, size| unsafe { GetExtendedTcpTable(to, size, false, family, what, 0) }))
}

fn open_udp() -> Both {
    // SAFETY: the buffer is as long as stated.
    both(|family| list(|to, size| unsafe { GetExtendedUdpTable(to, size, false, family, UDP_TABLE_OWNER_PID, 0) }))
}

fn failed(both: &Both) -> [bool; 2] {
    [both[0].is_none(), both[1].is_none()]
}

fn all<const N: usize>(list: &Option<Vec<u32>>) -> impl Iterator<Item = &[u32; N]> {
    rows(list.as_deref().unwrap_or_default())
}

/// All open TCP connections that leave this PC, as far as they could be read.
pub fn links() -> (Vec<Link>, Unread) {
    let lists = tcp(TCP_TABLE_OWNER_PID_CONNECTIONS);
    (open(&lists).filter(Link::leaves).collect(), Unread::of(&failed(&lists)))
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
pub fn listed() -> Listed {
    sort(&tcp(TCP_TABLE_OWNER_PID_ALL))
}

fn sort(lists: &Both) -> Listed {
    const LISTENING: u32 = 2;
    let old = all::<6>(&lists[0]).map(|r| (r[0], old_link(r)));
    let new = all::<14>(&lists[1]).map(|r| (r[12], new_link(r)));
    let mut listed = Listed { failed: failed(lists), ..Listed::default() };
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
    listed
}

fn old_link(r: &[u32; 6]) -> Link {
    Link { local: four(r[1]), local_port: port(r[2]), remote: four(r[3]), port: port(r[4]), pid: r[5] }
}
fn new_link(r: &[u32; 14]) -> Link {
    Link { local: six(&r[0..4]), local_port: port(r[5]), remote: six(&r[6..10]), port: port(r[11]), pid: r[13] }
}

fn open(lists: &Both) -> impl Iterator<Item = Link> {
    let old = all::<6>(&lists[0]).filter(|r| r[0] == ESTABLISHED).map(old_link);
    old.chain(all::<14>(&lists[1]).filter(|r| r[12] == ESTABLISHED).map(new_link))
}

/// Programs with an open UDP port. Windows does not say whether it is being used.
pub fn udp() -> (Vec<u32>, Unread) {
    let lists = open_udp();
    let old = all::<3>(&lists[0]).filter(|r| !four(r[0]).is_loopback()).map(|r| r[2]);
    let new = all::<7>(&lists[1]).filter(|r| !six(&r[0..4]).is_loopback()).map(|r| r[6]);
    let mut pids: Vec<_> = old.chain(new).collect();
    pids.sort_unstable();
    pids.dedup();
    (pids, Unread::of(&failed(&lists)))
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
pub fn doors() -> (Vec<Door>, Unread) {
    doors_in(&tcp(TCP_TABLE_OWNER_PID_LISTENER), &open_udp())
}

fn doors_in(tcp: &Both, udp: &Both) -> (Vec<Door>, Unread) {
    let listens = |link: Link| Door { pid: link.pid, udp: false, address: link.local, port: link.local_port };
    let mut doors: Vec<_> = all::<6>(&tcp[0]).map(|r| listens(old_link(r))).collect();
    doors.extend(all::<14>(&tcp[1]).map(|r| listens(new_link(r))));
    doors.extend(all::<3>(&udp[0]).map(|r| Door { pid: r[2], udp: true, address: four(r[0]), port: port(r[1]) }));
    doors.extend(all::<7>(&udp[1]).map(|r| Door { pid: r[6], udp: true, address: six(&r[0..4]), port: port(r[5]) }));
    (doors, Unread::of(&[failed(tcp), failed(udp)].concat()))
}

/// In a home or office network, or this very link.
pub fn is_nearby(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(a) => a.is_private() || a.is_link_local() || a.is_multicast() || a.is_broadcast(),
        IpAddr::V6(a) => a.is_unique_local() || a.is_unicast_link_local() || a.is_multicast(),
    }
}

/// A running program, as Windows lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Running {
    pub session: u32,
    /// When it started. Windows uses process numbers again, but not together with this.
    pub start: i64,
    /// Windows still lists a program that has ended while another one holds on to it.
    pub ended: bool,
    /// The number of the one that opened it. Another one may have that number now.
    pub parent: u32,
}

/// Every running program, from Windows' own list. Empty if Windows doesn't say.
pub fn running() -> HashMap<u32, Running> {
    /// Where the start is, which the public description of this entry only calls reserved.
    const START: usize = 32;
    let mut size = 512 * 1024u32;
    for _ in 0..5 {
        let mut buffer = vec![0u64; size as usize / 8];
        // SAFETY: the buffer is as long as stated.
        let answer = unsafe { NtQuerySystemInformation(SystemProcessInformation, buffer.as_mut_ptr().cast(), size, &mut size) };
        if answer == STATUS_INFO_LENGTH_MISMATCH {
            size += 64 * 1024;
            continue;
        }
        if answer.is_err() {
            break;
        }
        let bytes = buffer.len() * 8;
        let (mut all, mut at) = (HashMap::new(), 0);
        while at + size_of::<SYSTEM_PROCESS_INFORMATION>() <= bytes {
            // SAFETY: both lie inside the buffer, and Windows aligns each entry.
            let (one, start) = unsafe {
                let entry = buffer.as_ptr().byte_add(at);
                (&*entry.cast::<SYSTEM_PROCESS_INFORMATION>(), *entry.byte_add(START).cast::<i64>())
            };
            all.insert(one.UniqueProcessId.0 as usize as u32, Running { session: one.SessionId, start, ended: one.NumberOfThreads == 0, parent: one.Reserved2 as usize as u32 });
            match one.NextEntryOffset as usize {
                0 => break,
                next => at += next,
            }
        }
        return all;
    }
    HashMap::new()
}

/// One program's file.
pub fn program(pid: u32) -> Option<PathBuf> {
    Paths::new().of(pid)
}

/// Finds the program file behind a process number. Windows tells from its own list, so
/// the process itself is never opened. That matters for games and their anti-cheat.
pub struct Paths {
    drives: Vec<(Vec<u16>, String)>,
}

impl Paths {
    pub fn new() -> Self {
        let drive = |letter: char| {
            let drive = format!("{letter}:");
            let name = device(&drive)? + "\\";
            Some((name.encode_utf16().collect(), drive + "\\"))
        };
        Self { drives: ('A'..='Z').filter_map(drive).collect() }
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
        (answer.is_ok() && !name.is_empty()).then(|| self.usual(name))
    }

    /// `\Device\HarddiskVolume3\x.exe` as `C:\x.exe`.
    fn usual(&self, name: &[u16]) -> PathBuf {
        let drive = self.drives.iter().find_map(|(device, drive)| Some((name.strip_prefix(&device[..])?, drive)));
        // Never put right, because a letter that is broken makes it another file.
        let (start, rest) = drive.map_or(("", name), |(rest, drive)| (drive.as_str(), rest));
        let mut path = OsString::from(start);
        path.push(OsString::from_wide(rest));
        path.into()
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

/// What the network cards have carried since they started.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cards {
    pub down: u64,
    pub up: u64,
    /// Goes up or down with each connection that comes or goes, a VPN's included.
    pub active: usize,
}

/// Hands over each network card that is up, without the filters that lie on top of them.
pub(crate) fn each_card(mut with: impl FnMut(&MIB_IF_ROW2)) -> Option<()> {
    const FILTER: u8 = 2;
    let mut table = std::ptr::null_mut();
    // SAFETY: Windows makes the table, and it is read before it is freed.
    unsafe {
        GetIfTable2(&mut table).ok().ok()?;
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        rows.iter().filter(|row| row.OperStatus == IfOperStatusUp && row.InterfaceAndOperStatusFlags._bitfield & FILTER == 0).for_each(&mut with);
        FreeMibTable(table.cast());
    }
    Some(())
}

/// Counts real network cards only. A VPN's own card carries the same data again.
pub fn cards() -> Option<Cards> {
    const HARDWARE: u8 = 1;
    let mut cards = Cards::default();
    each_card(|row| {
        cards.active += 1;
        if row.InterfaceAndOperStatusFlags._bitfield & HARDWARE != 0 {
            cards.down += row.InOctets;
            cards.up += row.OutOctets;
        }
    })?;
    Some(cards)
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

    /// A copy of this test program does nothing for a while, so that it can be looked at.
    #[test]
    #[ignore = "started by the next one"]
    fn waits() {
        std::thread::sleep(std::time::Duration::from_secs(20));
    }

    /// Windows itself opens another file for these two paths, but it says rightly what runs.
    #[test]
    fn a_running_program_keeps_its_exact_path() {
        use alefwall_core::exact::{is_exact, is_odd, open, text};
        let folder = std::env::temp_dir().join(format!("alefwall-runs-{}", std::process::id()));
        let just = |name: &str| PathBuf::from(format!("\\\\?\\{}{name}", folder.display()));
        std::fs::create_dir_all(just("\\app.")).unwrap();
        for name in ["\\test.exe", "\\test.exe.", "\\app.\\test.exe"] {
            std::fs::copy(std::env::current_exe().unwrap(), just(name)).unwrap();
            let mut runs = std::process::Command::new(just(name)).args(["--exact", "net::tests::waits", "--ignored"]).stdout(std::process::Stdio::null()).spawn().unwrap();
            let path = program(runs.id());
            let size = path.as_deref().and_then(open).and_then(|file| file.metadata().ok()).map(|about| about.len());
            runs.kill().unwrap();
            runs.wait().unwrap();
            let path = path.unwrap();
            assert!(text(&path).to_lowercase().ends_with(name), "{path:?}");
            assert_eq!((is_odd(&text(&path)), is_exact(&path), size.is_some()), (name != "\\test.exe", name == "\\test.exe", name == "\\test.exe"));
        }
        for name in ["\\test.exe", "\\test.exe.", "\\app.\\test.exe"] {
            // It takes a moment until Windows lets go of a program that has ended.
            let gone = || (0..50).any(|_| std::fs::remove_file(just(name)).is_ok() || { std::thread::sleep(std::time::Duration::from_millis(50)); false });
            assert!(gone(), "{name}");
        }
        std::fs::remove_dir(just("\\app.")).unwrap();
        std::fs::remove_dir(&folder).unwrap();
    }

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
    fn a_list_that_fails_does_not_take_the_other_with_it() {
        let old = Some(vec![2, 2, 0, 0x5000, 0, 0, 42, 5, 0x0100000a, 0x5000, 0x097100cb, 0xbb01, 42]);
        let half = sort(&[old.clone(), None]);
        assert_eq!((half.links.len(), half.waiting.len(), half.failed), (1, 1, [false, true]));
        assert_eq!(open(&[old.clone(), None]).count(), 1);
        let udp = Some(vec![1, 0, 0x5000, 42]);
        let count = |tcp: Both, udp: Both| { let (doors, unread) = doors_in(&tcp, &udp); (doors.len(), unread) };
        let empty = || Some(vec![0]);
        assert_eq!(count([empty(), None], [udp.clone(), empty()]), (1, Unread::Some));
        assert_eq!(count([None, None], [None, None]), (0, Unread::All));
        assert_eq!(count([empty(), empty()], [udp, empty()]), (1, Unread::Nothing));
    }

    #[test]
    fn finds_our_own_port_and_program() {
        let me = std::process::id();
        assert!(!udp().0.contains(&me));
        let _open = UdpSocket::bind("0.0.0.0:0").unwrap();
        assert!(udp().0.contains(&me));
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
            let seen = open(&tcp(TCP_TABLE_OWNER_PID_CONNECTIONS)).any(|l| (l.pid, l.local, l.local_port, l.remote, l.port) == (me, from.ip(), from.port(), to.ip(), to.port()));
            assert!(seen, "{address}");
        }
    }

    #[test]
    fn talking_to_itself_is_not_online() {
        let here = TcpListener::bind("127.0.0.1:0").unwrap();
        let _there = std::net::TcpStream::connect(here.local_addr().unwrap()).unwrap();
        assert!(links().0.iter().all(|l| l.pid != std::process::id()));
    }

    /// The list with everything holds whatever the list of open ones has. Connections come and
    /// go between two questions, so it may take a few tries.
    #[test]
    fn nothing_that_is_open_is_missing_from_the_whole_list() {
        let same = (0..20).any(|_| {
            let all: std::collections::HashSet<_> = listed().links.into_iter().map(|(ends, _)| (ends.pid, ends.local, ends.local_port, ends.remote, ends.port)).collect();
            links().0.iter().all(|l| all.contains(&(l.pid, l.local, l.local_port, l.remote, l.port)))
        });
        assert!(same);
        let here = TcpListener::bind("127.0.0.1:0").unwrap();
        assert!(listed().waiting.contains(&(std::process::id(), here.local_addr().unwrap().port())));
        assert!(mine().iter().any(|address| address.is_loopback()));
    }

    #[test]
    fn cards_only_count_up() {
        let (a, b) = (cards().unwrap(), cards().unwrap());
        assert!(b.down >= a.down && b.up >= a.up);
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

//! Whether a VPN carries this PC's traffic, whoever makes it. The answer comes from the
//! network cards and from the way Windows would take, never from a list of brands.

use std::{
    collections::{HashMap, HashSet},
    ffi::c_void,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::PathBuf,
    sync::{
        Once, OnceLock,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
};

use windows::{
    Win32::{
        NetworkManagement::IpHelper::*,
        Foundation::HANDLE,
        Networking::WinSock::{ADDRESS_FAMILY, AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_INET},
        System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
    },
    core::{GUID, HSTRING},
};

use alefwall_core::counting::Amount;

use crate::{
    flows::{Ends, Heard},
    net::is_nearby,
};

/// A network card that is up.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    pub index: u32,
    /// Windows' number for what sort of card it is.
    pub kind: u32,
    /// One of Windows' own bridges between old and new addresses, which is no VPN.
    pub bridge: bool,
    /// The name of its driver and what it calls itself, in small letters.
    pub driver: String,
    pub name: String,
    pub addresses: Vec<IpAddr>,
}

/// Where Windows would send things.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ways {
    /// The card for public addresses, two old-style ones and two new-style ones.
    pub old: [Option<u32>; 2],
    pub new: [Option<u32>; 2],
    /// Cards with a way out of their own.
    pub out: Vec<u32>,
    /// Single addresses with a way of their own, and its card.
    pub single: Vec<(IpAddr, u32)>,
}

/// How much of the traffic goes through a VPN.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Carries {
    #[default]
    Unknown,
    /// No VPN has a card that is up.
    Nothing,
    Some,
    All,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub carries: Carries,
    /// This PC's addresses inside VPNs.
    pub addresses: Vec<IpAddr>,
    /// WireGuard's driver sends the packets itself, so they count as Windows'.
    pub in_windows: bool,
    /// VPNs whose packets are sent by some program.
    pub by_programs: usize,
    /// Where those programs send them, if there is a way made just for that.
    pub servers: Vec<IpAddr>,
}

const ETHERNET: u32 = 6;
const DIALLED: u32 = 23;
const VIRTUAL: u32 = 53;
const TUNNEL: u32 = 131;

impl Card {
    fn is_vpn(&self, ways: &Ways) -> bool {
        let virtual_pc = ["vmsmp", "vmsp", "vmnet", "vbox", "vmswitch"].iter().any(|part| self.driver.contains(part));
        match self.kind {
            _ if self.bridge || virtual_pc => false,
            VIRTUAL | TUNNEL => true,
            // The internet itself can be dialled too. A VPN needs another card with a way out.
            DIALLED => ways.out.iter().any(|&card| card != self.index),
            ETHERNET => self.driver.starts_with("tap") || self.driver.starts_with("ovpn") || self.name.starts_with("tap-win") || self.name.starts_with("openvpn data"),
            _ => false,
        }
    }
}

/// Puts the cards and the ways together.
pub fn find(cards: &[Card], ways: &Ways) -> Found {
    let vpns: Vec<_> = cards.iter().filter(|card| card.is_vpn(ways)).collect();
    if vpns.is_empty() {
        return Found { carries: Carries::Nothing, ..Found::default() };
    }
    let inside = |card: &u32| vpns.iter().any(|vpn| vpn.index == *card);
    // Addresses that lead nowhere can't go around the VPN either.
    let taken: Vec<_> = ways.old.iter().chain(&ways.new).flatten().collect();
    let through = taken.iter().filter(|card| inside(card)).count();
    let carries = match taken.len() {
        0 => Carries::Unknown,
        all if all == through => Carries::All,
        _ => Carries::Some,
    };
    let in_windows = vpns.iter().filter(|vpn| vpn.driver == "wireguard").count();
    let servers = ways.single.iter().filter(|(address, card)| !inside(card) && !is_nearby(*address) && !address.is_loopback());
    Found {
        carries,
        addresses: vpns.iter().flat_map(|vpn| vpn.addresses.iter().copied()).collect(),
        in_windows: in_windows > 0,
        by_programs: vpns.len() - in_windows,
        servers: servers.map(|(address, _)| *address).collect(),
    }
}

/// The programs that send what the VPN carries. Their amounts were counted already, for the
/// apps that sent it in the first place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Carriers {
    pub pids: HashSet<u32>,
    /// There is a VPN whose program can't be found with certainty.
    pub unsure: bool,
}

/// Finds them. It remembers for as long as the VPN stays the same.
#[derive(Default)]
pub struct Search {
    of: Found,
    /// Every running program that contacted a VPN's server from outside the VPN.
    to: HashMap<IpAddr, HashMap<u32, PathBuf>>,
    /// Servers that one of the VPN's programs was seen with.
    reached: HashSet<IpAddr>,
}

impl Search {
    /// `seen` is what programs sent: their number, this PC's address and the other one.
    /// `known` are running programs that belong to a VPN for certain. `path` tells which
    /// program has a number now, because Windows uses numbers again.
    pub fn look(&mut self, found: &Found, seen: impl Iterator<Item = (u32, IpAddr, IpAddr)>, known: &[u32], path: impl Fn(u32) -> Option<PathBuf>) -> Carriers {
        if self.of != *found {
            *self = Self { of: found.clone(), ..Self::default() };
        }
        if found.by_programs > 0 && !found.servers.is_empty() {
            for all in self.to.values_mut() {
                all.retain(|pid, program| path(*pid).as_ref() == Some(program));
            }
            for (pid, local, remote) in seen {
                if found.servers.contains(&remote) && !found.addresses.contains(&local) && let Some(program) = path(pid) {
                    self.to.entry(remote).or_default().insert(pid, program);
                }
            }
        }
        let known = if matches!(found.carries, Carries::Nothing) { &[] } else { known };
        // If two programs went there, nobody can tell which one is the VPN, so neither is left
        // out.
        let mut pids = HashSet::new();
        let mut doubt = false;
        for all in self.to.values().filter(|all| !all.keys().any(|pid| known.contains(pid))) {
            doubt |= all.len() > 1;
            pids.extend(all.keys());
        }
        if doubt || pids.len() > found.by_programs {
            pids.clear();
            doubt = true;
        }
        // The known one can be the VPN whose packets Windows sends itself.
        let sure = pids.len() + usize::from(!known.is_empty() && !found.in_windows);
        let unsure = doubt || found.by_programs > sure;
        pids.extend(known);
        if found.in_windows {
            pids.insert(4);
        }
        Carriers { pids, unsure }
    }

    /// Takes out of the amounts what these programs sent to the VPN's servers and got from them.
    /// The rest is their own, such as Windows' shared folders. `flows` is what each connection
    /// moved in the same time. Returns whether some of it was in no connection. That is left out
    /// too, because nobody can tell what it was.
    pub fn leave_out(&mut self, carriers: &Carriers, amounts: &mut HashMap<u32, Amount>, flows: &HashMap<Ends, Heard>) -> bool {
        let of = &self.of;
        let outside = |ends: &Ends| carriers.pids.contains(&ends.pid) && !of.addresses.contains(&ends.local);
        let servers = flows.keys().filter(|ends| outside(ends) && of.servers.contains(&ends.remote));
        self.reached.extend(servers.map(|ends| ends.remote));
        // Some VPNs send their packets without telling Windows of a way to the server. Then
        // it can be any public address.
        let known = self.reached.len() >= (of.by_programs + usize::from(of.in_windows)).max(1);
        let carried = |ends: &Ends| {
            let there = if known { of.servers.contains(&ends.remote) } else { !is_nearby(ends.remote) };
            // WireGuard in Windows uses only UDP.
            outside(ends) && there && (ends.pid != 4 || ends.udp)
        };
        let mut unclear = false;
        for pid in &carriers.pids {
            let Some(all) = amounts.remove(pid) else { continue };
            let (mut told, mut own) = (Amount::default(), Amount::default());
            for (ends, heard) in flows.iter().filter(|(ends, _)| ends.pid == *pid) {
                told.join(heard.amount);
                if !carried(ends) {
                    own.join(heard.amount);
                }
            }
            unclear |= all.down > told.down || all.up > told.up;
            if own != Amount::default() {
                amounts.insert(*pid, own);
            }
        }
        unclear
    }
}

/// Goes up when Windows says that a card or a way changed.
static CHANGES: AtomicU32 = AtomicU32::new(0);
static TOLD: AtomicBool = AtomicBool::new(false);
static WAKE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Runs `wake` at each change, on a thread of Windows. Only the first caller gets this.
pub fn on_change(wake: impl Fn() + Send + Sync + 'static) {
    let _ = WAKE.set(Box::new(wake));
    listen();
}

fn changed() {
    CHANGES.fetch_add(1, Ordering::Relaxed);
    if let Some(wake) = WAKE.get() {
        wake();
    }
}

/// Asks Windows to say when something changes, for as long as the program runs.
fn listen() {
    static ONCE: Once = Once::new();
    unsafe extern "system" fn card(_: *const c_void, _: *const MIB_IPINTERFACE_ROW, _: MIB_NOTIFICATION_TYPE) {
        changed();
    }
    unsafe extern "system" fn way(_: *const c_void, _: *const MIB_IPFORWARD_ROW2, _: MIB_NOTIFICATION_TYPE) {
        changed();
    }
    ONCE.call_once(|| {
        let (mut cards, mut ways) = (HANDLE::default(), HANDLE::default());
        // SAFETY: both functions are part of the program and use nothing they are given.
        let asked = unsafe {
            NotifyIpInterfaceChange(AF_UNSPEC, Some(card), None, 0, &mut cards).is_ok()
                && NotifyRouteChange2(AF_UNSPEC, Some(way), std::ptr::null(), 0, &mut ways).is_ok()
        };
        TOLD.store(asked, Ordering::Relaxed);
    });
}

/// Reads all of it from Windows. Asking for a way sends nothing.
#[derive(Default)]
pub struct Looker {
    last: Option<(u32, Found)>,
    looks: u32,
    drivers: HashMap<u128, String>,
}

impl Looker {
    /// Reads again only after a change, and now and then in case one was missed.
    pub fn look(&mut self) -> Found {
        const AGAIN: u32 = 60;
        listen();
        let changes = CHANGES.load(Ordering::Relaxed);
        self.looks += 1;
        if let Some((then, found)) = &self.last
            && *then == changes && TOLD.load(Ordering::Relaxed) && self.looks < AGAIN
        {
            return found.clone();
        }
        let found = self.read();
        (self.last, self.looks) = (Some((changes, found.clone())), 0);
        found
    }

    fn read(&mut self) -> Found {
        let Some(mut cards) = self.cards() else { return Found::default() };
        // Most PCs have no such card, and then there is nothing else to ask.
        let maybe = |card: &Card| card.is_vpn(&Ways { out: vec![u32::MAX], ..Ways::default() });
        if !cards.iter().any(maybe) {
            return find(&cards, &Ways::default());
        }
        let Some(ways) = ways() else { return Found::default() };
        for (index, address) in addresses() {
            cards.iter_mut().filter(|card| card.index == index).for_each(|card| card.addresses.push(address));
        }
        find(&cards, &ways)
    }

    fn cards(&mut self) -> Option<Vec<Card>> {
        let text = |text: &[u16]| String::from_utf16_lossy(&text[..text.iter().position(|&c| c == 0).unwrap_or(0)]).to_lowercase();
        let mut cards = Vec::new();
        crate::net::each_card(|row| {
            let id = row.InterfaceGuid;
            let driver = self.drivers.entry(id.to_u128()).or_insert_with(|| driver(&id)).clone();
            cards.push(Card { index: row.InterfaceIndex, kind: row.Type, bridge: row.TunnelType.0 != 0, driver, name: text(&row.Description), addresses: Vec::new() });
        })?;
        Some(cards)
    }
}

/// The name of a card's driver, from Windows' own notes about its cards.
fn driver(id: &GUID) -> String {
    let read = |key: String, name: &str| {
        let (mut text, mut size) = ([0u16; 300], 600u32);
        // SAFETY: the buffer is as long as stated.
        let read = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(text.as_mut_ptr().cast()), Some(&mut size)) };
        let end = text.iter().position(|&c| c == 0)?;
        read.is_ok().then(|| String::from_utf16_lossy(&text[..end]))
    };
    let system = "SYSTEM\\CurrentControlSet";
    let device = read(format!("{system}\\Control\\Network\\{{4D36E972-E325-11CE-BFC1-08002BE10318}}\\{{{id:?}}}\\Connection"), "PnPInstanceId");
    device.and_then(|device| read(format!("{system}\\Enum\\{device}"), "Service")).unwrap_or_default().to_lowercase()
}

fn addresses() -> Vec<(u32, IpAddr)> {
    let mut all = Vec::new();
    let mut table = std::ptr::null_mut();
    // SAFETY: Windows makes the table, and it is read before it is freed.
    unsafe {
        if GetUnicastIpAddressTable(AF_UNSPEC, &mut table).is_ok() {
            let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
            all.extend(rows.iter().filter_map(|row| Some((row.InterfaceIndex, plain(&row.Address)?))));
            FreeMibTable(table.cast());
        }
    }
    all
}

fn plain(address: &SOCKADDR_INET) -> Option<IpAddr> {
    // SAFETY: the family says which of the two it is.
    unsafe {
        match address.si_family {
            AF_INET => Some(Ipv4Addr::from(address.Ipv4.sin_addr.S_un.S_addr.to_le_bytes()).into()),
            AF_INET6 => Some(Ipv6Addr::from(address.Ipv6.sin6_addr.u.Byte).into()),
            _ => None,
        }
    }
}

/// Ordinary public addresses, one in each half, because some VPNs take the halves apart.
const OLD: [Ipv4Addr; 2] = [Ipv4Addr::new(23, 1, 1, 1), Ipv4Addr::new(185, 1, 1, 1)];
const NEW: [Ipv6Addr; 2] = [Ipv6Addr::new(0x2600, 0, 0, 0, 0, 0, 0, 1), Ipv6Addr::new(0x2a00, 0, 0, 0, 0, 0, 0, 1)];

fn way(to: IpAddr) -> Option<u32> {
    let mut address = SOCKADDR_INET::default();
    match to {
        IpAddr::V4(to) => {
            address.Ipv4.sin_family = AF_INET;
            address.Ipv4.sin_addr.S_un.S_addr = u32::from_le_bytes(to.octets());
        }
        IpAddr::V6(to) => {
            address.Ipv6.sin6_family = AF_INET6;
            address.Ipv6.sin6_addr.u.Byte = to.octets();
        }
    }
    let (mut row, mut source) = (MIB_IPFORWARD_ROW2::default(), SOCKADDR_INET::default());
    // SAFETY: a question only, with buffers of the right kinds.
    let answer = unsafe { GetBestRoute2(None, 0, None, &address, 0, &mut row, &mut source) };
    answer.is_ok().then_some(row.InterfaceIndex)
}

fn ways() -> Option<Ways> {
    let mut ways = Ways { old: OLD.map(|to| way(to.into())), new: NEW.map(|to| way(to.into())), ..Ways::default() };
    let mut table = std::ptr::null_mut();
    // SAFETY: Windows makes the table, and it is read before it is freed.
    unsafe {
        GetIpForwardTable2(ADDRESS_FAMILY(AF_UNSPEC.0), &mut table).ok().ok()?;
        for row in std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize) {
            let (Some(to), Some(next)) = (plain(&row.DestinationPrefix.Prefix), plain(&row.NextHop)) else { continue };
            let whole = if to.is_ipv4() { 32 } else { 128 };
            match row.DestinationPrefix.PrefixLength {
                0 => ways.out.push(row.InterfaceIndex),
                // Without a next stop it is only this PC's own address.
                length if length == whole && !next.is_unspecified() => ways.single.push((to, row.InterfaceIndex)),
                _ => {}
            }
        }
        FreeMibTable(table.cast());
    }
    Some(ways)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAN: u32 = 5;
    const VPN: u32 = 9;

    fn card(index: u32, kind: u32, driver: &str, name: &str) -> Card {
        let address = [10, 0, index as u8, 2].into();
        Card { index, kind, bridge: false, driver: driver.into(), name: name.to_lowercase(), addresses: vec![address] }
    }
    fn lan() -> Card {
        card(LAN, ETHERNET, "e1i68x64", "Intel Ethernet")
    }
    /// Old-style and new-style traffic by these cards. The home card always has a way out.
    fn by(old: u32, new: Option<u32>) -> Ways {
        Ways { old: [Some(old); 2], new: [new; 2], out: vec![LAN], single: Vec::new() }
    }
    fn carries(vpn: Card, ways: &Ways) -> Carries {
        find(&[lan(), vpn], ways).carries
    }

    fn program(pid: u32) -> Option<PathBuf> {
        Some(format!("C:\\{pid}.exe").into())
    }

    #[test]
    fn every_kind_of_vpn_is_found() {
        for vpn in [
            card(VPN, VIRTUAL, "wireguard", "Some Tunnel"),
            card(VPN, VIRTUAL, "wintun", "Another Tunnel"),
            card(VPN, DIALLED, "", "Work"),
            card(VPN, TUNNEL, "", "Work IKEv2"),
            card(VPN, ETHERNET, "tap0901", "TAP-Windows Adapter V9"),
            card(VPN, ETHERNET, "", "TAP-Windows Adapter V9"),
            card(VPN, VIRTUAL, "ovpn-dco", "OpenVPN Data Channel Offload"),
            card(VPN, ETHERNET, "ovpn-dco", "OpenVPN Data Channel Offload"),
        ] {
            assert_eq!(carries(vpn.clone(), &by(VPN, Some(VPN))), Carries::All, "{vpn:?}");
            assert_eq!(carries(vpn.clone(), &by(VPN, None)), Carries::All, "no new-style internet at all: {vpn:?}");
            assert_eq!(carries(vpn.clone(), &by(VPN, Some(LAN))), Carries::Some, "new-style goes around it: {vpn:?}");
            assert_eq!(carries(vpn, &by(LAN, Some(LAN))), Carries::Some);
        }
    }

    #[test]
    fn a_shared_network_is_only_some_until_it_is_the_way_out() {
        let shared = || card(VPN, VIRTUAL, "wintun", "Tailscale Tunnel");
        assert_eq!(carries(shared(), &by(LAN, None)), Carries::Some);
        assert_eq!(carries(shared(), &by(VPN, Some(VPN))), Carries::All);
    }

    #[test]
    fn half_of_the_addresses_is_not_all() {
        let ways = Ways { old: [Some(VPN), Some(LAN)], ..by(VPN, None) };
        assert_eq!(carries(card(VPN, VIRTUAL, "wintun", ""), &ways), Carries::Some);
        assert_eq!(carries(card(VPN, VIRTUAL, "wintun", ""), &Ways::default()), Carries::Unknown, "no internet at all");
    }

    #[test]
    fn virtual_pcs_and_windows_own_bridges_are_no_vpn() {
        for other in [
            card(VPN, ETHERNET, "vmsmp", "Hyper-V Virtual Ethernet Adapter"),
            card(VPN, VIRTUAL, "vmsmp", "Hyper-V Virtual Ethernet Adapter"),
            card(VPN, ETHERNET, "vmnetadapter", "VMware Virtual Ethernet Adapter for VMnet8"),
            card(VPN, ETHERNET, "vboxnetadp", "VirtualBox Host-Only Ethernet Adapter"),
            Card { bridge: true, ..card(VPN, TUNNEL, "tunnel", "Teredo Tunneling Pseudo-Interface") },
            card(VPN, 71, "netwtw14", "Wi-Fi"),
        ] {
            assert_eq!(carries(other.clone(), &by(LAN, None)), Carries::Nothing, "{other:?}");
        }
    }

    #[test]
    fn a_dialled_internet_line_is_no_vpn() {
        let line = card(VPN, DIALLED, "", "Broadband");
        let ways = Ways { out: vec![VPN], ..by(VPN, None) };
        assert_eq!(carries(line.clone(), &ways), Carries::Nothing);
        // And a VPN on top of such a line is one.
        let both = [line, card(12, VIRTUAL, "wireguard", "")];
        let found = find(&both, &Ways { out: vec![VPN, 12], ..by(12, None) });
        assert_eq!(found.carries, Carries::All);
    }

    /// The service, the window and the history all take this one answer.
    #[test]
    fn what_is_left_out_follows_the_vpn_through_all_its_states() {
        let mut search = Search::default();
        let mut left_out = |cards: &[Card], ways: &Ways| {
            let mut pids: Vec<_> = search.look(&find(cards, ways), std::iter::empty(), &[50], program).pids.into_iter().collect();
            pids.sort();
            pids
        };
        let vpn = || card(VPN, VIRTUAL, "wireguard", "");
        assert!(left_out(&[lan()], &by(LAN, None)).is_empty(), "off: its program counts like any other");
        assert_eq!(left_out(&[lan(), vpn()], &by(VPN, None)), [4, 50], "on");
        assert_eq!(left_out(&[lan(), vpn()], &by(LAN, None)), [4, 50], "for some traffic");
        assert!(left_out(&[lan()], &by(LAN, None)).is_empty(), "its card is gone while it connects again");
        assert_eq!(left_out(&[lan(), vpn()], &by(VPN, None)), [4, 50], "and is back");
        let other = card(VPN, VIRTUAL, "vmsmp", "Hyper-V Virtual Ethernet Adapter");
        assert!(left_out(&[lan(), other], &by(LAN, None)).is_empty(), "a virtual card that is no VPN");
    }

    #[test]
    fn two_at_once_count_together() {
        let cards = [lan(), card(VPN, VIRTUAL, "wireguard", ""), card(12, VIRTUAL, "wintun", "")];
        let found = find(&cards, &by(VPN, Some(12)));
        assert_eq!((found.carries, found.addresses.len(), found.in_windows, found.by_programs), (Carries::All, 2, true, 1));
    }

    #[test]
    fn the_program_that_carries_it_is_found_or_said_to_be_unknown() {
        let server: IpAddr = [203, 0, 113, 7].into();
        let (home, inside): (IpAddr, IpAddr) = ([10, 0, 5, 2].into(), [10, 0, 9, 2].into());
        let ways = Ways { single: vec![(server, LAN)], ..by(VPN, None) };
        let open = find(&[lan(), card(VPN, ETHERNET, "tap0901", "")], &ways);
        assert_eq!(open.servers, [server]);
        let mut search = Search::default();
        assert_eq!(search.look(&open, [(50, inside, server)].into_iter(), &[], program), Carriers { pids: HashSet::new(), unsure: true });
        let sure = Carriers { pids: [50].into(), unsure: false };
        assert_eq!(search.look(&open, [(50, home, server), (60, inside, [8, 8, 8, 8].into())].into_iter(), &[], program), sure);
        assert_eq!(search.look(&open, std::iter::empty(), &[], program), sure, "it stays known in a quiet second");
        assert!(Search::default().look(&open, [(50, home, server), (60, home, server)].into_iter(), &[], program).unsure, "two go there");
        // Without a way of its own nobody can tell, unless the program is known.
        let no_way = Found { servers: Vec::new(), ..open };
        assert!(search.look(&no_way, [(50, home, server)].into_iter(), &[], program).unsure);
        assert_eq!(search.look(&no_way, std::iter::empty(), &[70], program), Carriers { pids: [70].into(), unsure: false });
        // WireGuard's own driver sends as Windows itself.
        let wire = find(&[lan(), card(VPN, VIRTUAL, "wireguard", "")], &by(VPN, None));
        assert_eq!(search.look(&wire, std::iter::empty(), &[], program), Carriers { pids: [4].into(), unsure: false });
        assert_eq!(search.look(&Found { carries: Carries::Nothing, ..Found::default() }, std::iter::empty(), &[70], program), Carriers::default());
    }

    #[test]
    fn only_what_goes_to_the_vpns_server_is_left_out() {
        let [server, far, folder, home, inside]: [IpAddr; 5] = ["203.0.113.7", "198.51.100.4", "10.0.5.9", "10.0.5.2", "10.0.9.2"].map(|end| end.parse().unwrap());
        let flow = |pid, udp, local, remote, down| (Ends { pid, udp, local, local_port: 1, remote, port: 2 }, Heard { amount: Amount { down, up: down / 10 }, ..Heard::default() });
        let amounts = |found: &Found, known: &[u32], flows: &[(Ends, Heard)], more: u64| {
            let flows: HashMap<_, _> = flows.iter().copied().collect();
            let mut amounts = HashMap::<u32, Amount>::new();
            flows.iter().for_each(|(ends, heard)| amounts.entry(ends.pid).or_default().join(heard.amount));
            amounts.values_mut().for_each(|amount| amount.down += more);
            let mut search = Search::default();
            let carriers = search.look(found, flows.keys().map(|ends| (ends.pid, ends.local, ends.remote)), known, program);
            let unclear = search.leave_out(&carriers, &mut amounts, &flows);
            let mut left: Vec<_> = amounts.into_iter().map(|(pid, amount)| (pid, amount.down)).collect();
            left.sort();
            (left, unclear)
        };
        // WireGuard in Windows, and a shared folder by Windows itself.
        let wire = Found { carries: Carries::All, addresses: vec![inside], in_windows: true, by_programs: 0, servers: vec![server] };
        let all = [flow(4, true, home, server, 700), flow(4, false, home, folder, 300), flow(60, false, inside, far, 650)];
        assert_eq!(amounts(&wire, &[], &all, 0), (vec![(4, 300), (60, 650)], false));
        assert_eq!(amounts(&Found { servers: Vec::new(), ..wire.clone() }, &[], &all, 0), (vec![(4, 300), (60, 650)], false), "the server is not known");
        // The VPN's program also asks for news, around the VPN and through it.
        let own = [flow(4, true, home, server, 700), flow(70, false, home, far, 20), flow(70, false, inside, far, 5)];
        assert_eq!(amounts(&wire, &[70], &own, 0), (vec![(70, 25)], false));
        assert_eq!(amounts(&wire, &[70], &own[1..], 0), (vec![(70, 5)], false), "until the server was seen, it may be the VPN");
        // A program that carries it.
        let open = Found { in_windows: false, by_programs: 1, ..wire.clone() };
        assert_eq!(amounts(&open, &[], &[flow(50, false, home, server, 700), flow(50, false, home, far, 300)], 0), (vec![(50, 300)], false));
        // More bytes than the connections had.
        assert_eq!(amounts(&wire, &[], &all[..2], 1_000), (vec![(4, 300)], true));
        // Without a VPN everything counts.
        let nothing = Found { carries: Carries::Nothing, ..Found::default() };
        assert_eq!(amounts(&nothing, &[70], &own, 0), (vec![(4, 700), (70, 25)], false));
    }

    /// Any program can contact the VPN's server, so doing it alone for a second proves little.
    #[test]
    fn a_second_program_there_makes_it_unsure_for_good() {
        let server: IpAddr = [203, 0, 113, 7].into();
        let home: IpAddr = [10, 0, 5, 2].into();
        let found = find(&[lan(), card(VPN, ETHERNET, "tap0901", "")], &Ways { single: vec![(server, LAN)], ..by(VPN, None) });
        let there = |pid: u32| [(pid, home, server)].into_iter();
        let nobody = || std::iter::empty();
        let unsure = Carriers { pids: HashSet::new(), unsure: true };
        let sure = |pid: u32| Carriers { pids: [pid].into(), unsure: false };
        let mut search = Search::default();
        assert_eq!(search.look(&found, there(50), &[], program), sure(50));
        assert_eq!(search.look(&found, there(666), &[], program), unsure, "in a second in which the VPN was quiet");
        assert_eq!(search.look(&found, there(50), &[], program), unsure);
        assert_eq!(search.look(&found, nobody(), &[], program), unsure);
        // The other one ends.
        let without = |gone: u32| move |pid: u32| program(pid).filter(|_| pid != gone);
        assert_eq!(search.look(&found, nobody(), &[], without(666)), sure(50));
        // The VPN's program ends, and Windows gives its number to another one.
        let another = |_: u32| Some(PathBuf::from("C:\\another.exe"));
        assert_eq!(search.look(&found, nobody(), &[], another), unsure);
        assert_eq!(search.look(&found, nobody(), &[], program), unsure, "and it stays forgotten");
        // Where the VPN's own program is known, others there change nothing.
        search.look(&found, there(70), &[70], program);
        assert_eq!(search.look(&found, there(666), &[70], program), sure(70));
        // Two servers, but only one VPN.
        let far: IpAddr = [203, 0, 113, 8].into();
        let two = Found { servers: vec![server, far], ..found };
        assert_eq!(search.look(&two, [(50, home, server), (666, home, far)].into_iter(), &[], program), unsure);
    }

    /// On the PC it runs on. It only has to answer, and the same way twice.
    #[test]
    fn windows_answers() {
        let mut looker = Looker::default();
        let first = looker.look();
        assert!(first.carries != Carries::Unknown || !first.addresses.is_empty());
        assert_eq!(first.carries == Carries::Nothing, first.addresses.is_empty() && first.by_programs == 0 && !first.in_windows);
        assert!(TOLD.load(Ordering::Relaxed), "Windows says when something changes");
        println!("a VPN carries {:?}; in Windows {}, by programs {}", first.carries, first.in_windows, first.by_programs);
    }
}

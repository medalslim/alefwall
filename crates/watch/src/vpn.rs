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

use alefwall_core::{
    companies,
    counting::Amount,
    diary::Day,
    places,
    ways::{self, Ways as Went},
};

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
    /// Cards with ways to all of the internet, old-style or new-style, in one piece or in many.
    pub whole: Vec<u32>,
    /// The same for old-style alone, and for new-style alone.
    pub each: [Vec<u32>; 2],
    /// Single addresses with a way of their own, and its card.
    pub single: Vec<(IpAddr, u32)>,
    /// Ways that lead to private addresses, each by its start and length, and their cards.
    pub near: Vec<(IpAddr, u8, u32)>,
}

/// How much of the traffic goes through a VPN.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Carries {
    #[default]
    Unknown,
    /// No VPN for the internet has a card that is up.
    Nothing,
    Some,
    All,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub carries: Carries,
    /// This PC's addresses inside VPNs.
    pub addresses: Vec<IpAddr>,
    /// The same in tunnels that lead only to some networks, such as a person's own devices or
    /// an office. Nothing goes around those.
    pub private: Vec<IpAddr>,
    /// WireGuard's driver sends the packets itself, so they count as Windows'.
    pub in_windows: bool,
    /// VPNs whose packets are sent by some program.
    pub by_programs: usize,
    /// Where those programs send them, if there is a way made just for that.
    pub servers: Vec<IpAddr>,
    /// Two of them want all of the internet of the same style. Windows gives it to one, and
    /// many VPNs let nothing pass that doesn't go through themselves.
    pub two: bool,
    pub home: Home,
}

/// How to tell the home network from private addresses at the far end of a tunnel.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Home {
    /// Windows didn't say.
    #[default]
    Unread,
    /// There is no tunnel, so every private address is at home.
    All,
    Some {
        /// This PC's addresses on its normal cards.
        addresses: Vec<IpAddr>,
        /// Ways to private addresses, and whether they leave through a normal card.
        ways: Vec<(IpAddr, u8, bool)>,
    },
}

/// Where the other end of a connection is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Near {
    /// Somewhere on the internet.
    Far,
    /// In the home or office network, however many there are behind the router.
    Home,
    /// A private address at the far end of the VPN.
    Within,
    /// The same in a tunnel that leads only to some networks, or one of the person's own devices.
    Private,
    /// A private address, but nothing shows which way it goes.
    Unsure,
}

impl Home {
    /// `vpn` and `private` are this PC's addresses inside tunnels. An address alone proves
    /// nothing: the same one can be at home or behind a VPN.
    pub fn near(&self, vpn: &[IpAddr], private: &[IpAddr], local: IpAddr, remote: IpAddr) -> Near {
        let own = among_own(vpn, local, remote) || private.contains(&local) && (is_nearby(remote) || is_mesh(remote));
        match self {
            _ if own => Near::Private,
            _ if !is_nearby(remote) => Near::Far,
            _ if vpn.contains(&local) => Near::Within,
            Self::All => Near::Home,
            // The connection really leaves from there.
            Self::Some { addresses, .. } if addresses.contains(&local) || stays_beside(remote) => Near::Home,
            Self::Some { ways, .. } if leads_home(ways, remote) => Near::Home,
            Self::Some { .. } | Self::Unread => Near::Unsure,
        }
    }
}

/// No router passes these on.
fn stays_beside(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(a) => a.is_link_local() || a.is_multicast() || a.is_broadcast(),
        IpAddr::V6(a) => a.is_unicast_link_local() || a.is_multicast(),
    }
}

/// Windows takes the most exact way. If several are as exact, all of them have to lead home.
fn leads_home(ways: &[(IpAddr, u8, bool)], to: IpAddr) -> bool {
    let there = || ways.iter().filter(|(start, length, _)| holds(*start, *length, to));
    let exact = there().map(|(_, length, _)| *length).max();
    exact.is_some() && there().filter(|(_, length, _)| Some(*length) == exact).all(|(_, _, home)| *home)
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

impl Found {
    pub fn near(&self, local: IpAddr, remote: IpAddr) -> Near {
        self.home.near(&self.addresses, &self.private, local, remote)
    }
}

/// Puts the cards and the ways together.
pub fn find(cards: &[Card], ways: &Ways) -> Found {
    let tunnels: Vec<_> = cards.iter().filter(|card| card.is_vpn(ways)).collect();
    if tunnels.is_empty() {
        return Found { carries: Carries::Nothing, home: Home::All, ..Found::default() };
    }
    let normal = |index: u32| cards.iter().any(|card| card.index == index) && !tunnels.iter().any(|one| one.index == index);
    let mut home = Vec::new();
    ways.near.iter().for_each(|&(start, length, card)| home.push((start, length, normal(card))));
    home.sort_unstable();
    home.dedup();
    let home = Home::Some { addresses: cards.iter().filter(|card| normal(card.index)).flat_map(|card| card.addresses.iter().copied()).collect(), ways: home };
    let (vpns, others): (Vec<_>, Vec<_>) = tunnels.iter().partition(|card| ways.whole.contains(&card.index));
    let addresses = |cards: &[&Card]| cards.iter().flat_map(|card| card.addresses.iter().copied()).collect();
    let private = addresses(&others);
    if vpns.is_empty() {
        // It leads to a part of the internet, or there is none. Then nobody can tell.
        let mut taken = ways.old.iter().chain(&ways.new).flatten().peekable();
        let unclear = taken.peek().is_none() || taken.any(|card| others.iter().any(|other| other.index == *card));
        return Found { carries: if unclear { Carries::Unknown } else { Carries::Nothing }, private, home, ..Found::default() };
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
    let two = ways.each.iter().any(|whole| vpns.iter().filter(|vpn| whole.contains(&vpn.index)).count() > 1);
    let servers = ways.single.iter().filter(|(address, card)| !tunnels.iter().any(|one| one.index == *card) && !is_nearby(*address) && !address.is_loopback());
    Found {
        carries,
        addresses: addresses(&vpns),
        private,
        in_windows: in_windows > 0,
        by_programs: vpns.len() - in_windows,
        servers: servers.map(|(address, _)| *address).collect(),
        two,
        home,
    }
}

/// Addresses that a mesh network gives to a person's own devices. Internet lines can have such
/// a first kind too, so by itself it proves nothing.
pub fn is_mesh(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(a) => a.octets()[0] == 100 && a.octets()[1] & 0xc0 == 64,
        IpAddr::V6(a) => a.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

/// Between a person's own devices in a mesh network, also while that is the way to the internet.
/// `tunnel` are this PC's addresses inside VPNs.
pub fn among_own(tunnel: &[IpAddr], local: IpAddr, remote: IpAddr) -> bool {
    is_mesh(remote) && is_mesh(local) && tunnel.contains(&local)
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
    /// Connections of the last look that carried a VPN.
    carried: HashSet<Ends>,
    /// Seconds for which to say that data went through a private network. It lasts a while, so
    /// that the words don't come and go.
    private_for: u8,
    /// The VPN's programs at the last look.
    pids: HashSet<u32>,
    /// The programs of a mesh network, known for certain.
    mesh: Vec<u32>,
    /// What they may still have sent and got for others, and the most of that in a second.
    wrapping: Wrapping,
    /// How it was until just now, for the second in which it changed.
    before: Option<(Found, HashSet<u32>)>,
}

/// Down and up. Below nothing if the tunnel's own packets were seen before what is in them.
#[derive(Clone, Copy, Default)]
struct Wrapping {
    left: [i64; 2],
    most: [i64; 2],
}

impl Wrapping {
    /// Windows tells of both within a few seconds.
    const SECONDS: i64 = 3;
    /// What each packet gets: its own cover, and the addresses and numbers that were in none
    /// of the amounts before.
    const COVER: i64 = 84;

    /// `inside` is what went through the tunnel, in so many `pieces`, and `own` what its program moved outside of
    /// it. Returns how much of that was only the wrapping. The rest is the program's own.
    fn take(&mut self, inside: Amount, pieces: [u32; 2], own: Amount) -> Amount {
        let bytes = |all: u64| i64::try_from(all).unwrap_or(i64::MAX) / 64;
        let inside = [bytes(inside.down) * 64, bytes(inside.up) * 64];
        let mut take = [0, 0];
        for (way, own) in [own.down, own.up].into_iter().enumerate() {
            // Most packets ask for an answer, which has a cover too. A large piece is many packets.
            let may = inside[way] + (inside[way] / 8).max(i64::from(pieces[way]) * Self::COVER) + inside[1 - way] / 16;
            self.most[way] = may.max(self.most[way] / 2);
            let room = self.most[way] * Self::SECONDS;
            let left = (self.left[way] + may).min(room);
            take[way] = i64::try_from(own).unwrap_or(i64::MAX).min(left + room).max(0);
            self.left[way] = left - take[way];
        }
        Amount { down: take[0] as u64, up: take[1] as u64 }
    }
}

impl Search {
    /// Running programs that belong to a mesh network for certain. They wrap what others send
    /// to the person's own devices, or to everywhere.
    pub fn know_mesh(&mut self, pids: Vec<u32>) {
        self.mesh = pids;
    }

    /// `seen` is what programs sent: their number, this PC's address and the other one.
    /// `known` are running programs that belong to a VPN for certain. `path` tells which
    /// program has a number now, because Windows uses numbers again.
    pub fn look(&mut self, found: &Found, seen: impl Iterator<Item = (u32, IpAddr, IpAddr)>, known: &[u32], path: impl Fn(u32) -> Option<PathBuf>) -> Carriers {
        // Another address at home is no other VPN.
        if self.of.home != found.home {
            self.of.home.clone_from(&found.home);
        }
        if self.of != *found {
            let old = std::mem::take(self);
            *self = Self { of: found.clone(), before: Some((old.of, old.pids)), mesh: old.mesh, wrapping: old.wrapping, ..Self::default() };
        }
        if found.by_programs > 0 && !found.servers.is_empty() {
            for all in self.to.values_mut() {
                all.retain(|pid, program| path(*pid).as_ref() == Some(program));
            }
            for (pid, local, remote) in seen {
                if found.servers.contains(&remote) && !found.addresses.contains(&local) && !self.mesh.contains(&pid) && let Some(program) = path(pid) {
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
        let meshed = !self.mesh.is_empty() && found.addresses.iter().any(|address| is_mesh(*address));
        let sure = pids.len() + usize::from(!known.is_empty() && !found.in_windows) + usize::from(meshed);
        let unsure = doubt || found.by_programs > sure;
        pids.extend(known);
        if meshed {
            pids.extend(&self.mesh);
        }
        if found.in_windows {
            pids.insert(4);
        }
        self.pids.clone_from(&pids);
        Carriers { pids, unsure }
    }

    /// Takes out of the amounts what these programs sent to the VPN's servers and got from them.
    /// The rest is their own, such as Windows' shared folders. `flows` is what each connection
    /// moved in the same time. Returns whether some of it was in no connection. That is left out
    /// too, because nobody can tell what it was.
    pub fn leave_out(&mut self, carriers: &Carriers, amounts: &mut HashMap<u32, Amount>, flows: &HashMap<Ends, Heard>) -> bool {
        // Such a tunnel's own greetings are smaller than this.
        const WORTH: u64 = 10_000;
        let sure = |local: IpAddr| !self.mesh.is_empty() && is_mesh(local);
        let private = flows.iter().filter(|(ends, _)| self.of.private.contains(&ends.local) && !sure(ends.local));
        let moved: u64 = private.map(|(_, heard)| heard.amount.down.saturating_add(heard.amount.up)).fold(0, u64::saturating_add);
        self.private_for = if moved >= WORTH { 60 } else { self.private_for.saturating_sub(1) };
        let of = &self.of;
        let outside = |ends: &Ends| carriers.pids.contains(&ends.pid) && !self.mesh.contains(&ends.pid) && !of.addresses.contains(&ends.local);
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
        // The amounts of the second in which the VPN changed are partly from before.
        let before = self.before.take();
        let carried = |ends: &Ends| {
            let old = before.as_ref().is_some_and(|(of, pids)| {
                let there = of.servers.contains(&ends.remote) || of.servers.is_empty() && !is_nearby(ends.remote);
                pids.contains(&ends.pid) && ends.udp && there && !of.addresses.contains(&ends.local)
            });
            old || carried(ends)
        };
        let mut unclear = false;
        let mut carrying = HashSet::new();
        // The same data counts for the app inside the tunnel and for the program that wraps it.
        // Only as much as was inside is left out, so that nothing can hide behind it.
        let tunnel = |address: IpAddr| {
            let now = [Some(of), before.as_ref().map(|(of, _)| of)];
            is_mesh(address) && now.into_iter().flatten().any(|of| of.addresses.contains(&address) || of.private.contains(&address))
        };
        let mut own = Amount::default();
        let mut wrappers = Vec::new();
        for pid in &self.mesh {
            let Some(all) = amounts.get(pid) else { continue };
            let mut within = Amount::default();
            for (ends, heard) in flows.iter().filter(|(ends, _)| ends.pid == *pid) {
                if tunnel(ends.local) { within.join(heard.amount) } else { _ = carrying.insert(*ends) }
            }
            let without = Amount { down: all.down.saturating_sub(within.down), up: all.up.saturating_sub(within.up) };
            own.join(without);
            wrappers.push((*pid, without));
        }
        if !self.mesh.is_empty() {
            let mut all = Heard::default();
            for (_, heard) in flows.iter().filter(|(ends, _)| tunnel(ends.local)) {
                all.amount.join(heard.amount);
                all.join_pieces(heard.pieces);
            }
            let mut take = self.wrapping.take(all.amount, all.pieces, own);
            for (pid, without) in wrappers {
                let part = Amount { down: without.down.min(take.down), up: without.up.min(take.up) };
                (take.down, take.up) = (take.down - part.down, take.up - part.up);
                let all = amounts.get_mut(&pid).expect("it was there");
                (all.down, all.up) = (all.down - part.down, all.up - part.up);
                if *all == Amount::default() {
                    amounts.remove(&pid);
                }
            }
        }
        let all: HashSet<u32> = carriers.pids.iter().chain(before.iter().flat_map(|(_, pids)| pids)).copied().filter(|pid| !self.mesh.contains(pid)).collect();
        for pid in &all {
            let Some(all) = amounts.remove(pid) else { continue };
            let (mut told, mut own) = (Amount::default(), Amount::default());
            for (ends, heard) in flows.iter().filter(|(ends, _)| ends.pid == *pid) {
                told.join(heard.amount);
                if carried(ends) {
                    carrying.insert(*ends);
                } else {
                    own.join(heard.amount);
                }
            }
            unclear |= all.down > told.down || all.up > told.up;
            if own != Amount::default() {
                amounts.insert(*pid, own);
            }
        }
        self.carried = carrying;
        unclear
    }

    /// Whether data went through a private network lately. The app that sent it and the program
    /// that runs the tunnel both count it, and nobody can tell for certain which program that is.
    pub fn in_private(&self) -> bool {
        self.private_for > 0
    }

    /// Which way each program's data went, to be asked after `leave_out` with the same amounts.
    pub fn ways(&self, carriers: &Carriers, amounts: &HashMap<u32, Amount>, flows: &HashMap<Ends, Heard>) -> HashMap<u32, Went> {
        let of = &self.of;
        let moved = |amount: Amount| Day { sent: amount.up, received: amount.down, ..Day::default() };
        let only = |way: usize, amount: Amount| { let mut ways = Went::default(); ways[way] = moved(amount); ways };
        if matches!(of.carries, Carries::Nothing) {
            return amounts.iter().map(|(&pid, &amount)| (pid, only(ways::OPEN, amount))).collect();
        }
        let known = !matches!(of.carries, Carries::Unknown) && !of.addresses.is_empty();
        // Only behind a mesh program that is known for certain. Any other tunnel to a part of the
        // network could lead anywhere.
        let meshed = |local: IpAddr| if self.mesh.is_empty() || !is_mesh(local) { ways::UNCLEAR } else { ways::PRIVATE };
        let mut all: HashMap<u32, Went> = HashMap::new();
        for (ends, heard) in flows.iter().filter(|(ends, _)| known && !self.carried.contains(ends)) {
            let way = match of.near(ends.local, ends.remote) {
                Near::Private => meshed(ends.local),
                _ if of.addresses.contains(&ends.local) => ways::THROUGH,
                _ if of.private.contains(&ends.local) => meshed(ends.local),
                Near::Home => ways::HOME,
                Near::Within | Near::Unsure => ways::UNCLEAR,
                // It may be the VPN itself, whose data counts for the apps already.
                Near::Far if carriers.unsure => ways::UNCLEAR,
                Near::Far => ways::AROUND,
            };
            all.entry(ends.pid).or_default()[way].add(moved(heard.amount));
        }
        let split = |(&pid, &amount): (&u32, &Amount)| {
            let mut ways = all.remove(&pid).unwrap_or_default();
            let (told, whole) = (ways::sum(&ways), moved(amount));
            // The connections can't have moved more than their program.
            if told.sent > whole.sent || told.received > whole.received {
                return (pid, only(ways::UNCLEAR, amount));
            }
            ways[ways::UNCLEAR].add(Day { sent: whole.sent - told.sent, received: whole.received - told.received, ..whole });
            (pid, ways)
        };
        amounts.iter().map(split).collect()
    }

    /// Between which program and place data went, in the words of `places.rs`. To be asked
    /// after `leave_out` too. What can't be told for certain is left out.
    pub fn places(&self, carriers: &Carriers, amounts: &HashMap<u32, Amount>, flows: &HashMap<Ends, Heard>) -> Vec<(u32, &'static str, Amount)> {
        let of = &self.of;
        let some_vpn = !matches!(of.carries, Carries::Nothing);
        if some_vpn && (matches!(of.carries, Carries::Unknown) || of.addresses.is_empty()) {
            return Vec::new();
        }
        let mut all: HashMap<(u32, &'static str), Amount> = HashMap::new();
        let mut told: HashMap<u32, Amount> = HashMap::new();
        for (ends, heard) in flows.iter().filter(|(ends, heard)| heard.amount != Amount::default() && !self.carried.contains(ends)) {
            let within = of.private.contains(&ends.local) || some_vpn && of.addresses.contains(&ends.local);
            let near = of.near(ends.local, ends.remote);
            let place = match companies::of(ends.remote) {
                _ if near == Near::Home => places::HOME,
                // The far end of a tunnel is no device at home, whatever its address.
                _ if near != Near::Far => places::UNKNOWN,
                // It may be the VPN itself, whose data counts for the apps already.
                _ if some_vpn && !within && carriers.unsure => continue,
                Some(company) => company.name,
                None => places::UNKNOWN,
            };
            all.entry((ends.pid, place)).or_default().join(heard.amount);
            told.entry(ends.pid).or_default().join(heard.amount);
        }
        // The connections can't have moved more than their program.
        let fits = |pid: &u32| amounts.get(pid).is_some_and(|whole| told[pid].up <= whole.up && told[pid].down <= whole.down);
        all.into_iter().filter(|((pid, _), _)| fits(pid)).map(|((pid, place), amount)| (pid, place, amount)).collect()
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

/// Public addresses all over the internet, to see how much of it a card leads to. Some VPNs
/// have one way for everything, others two halves or dozens of pieces without the home networks.
fn probes(old: bool) -> impl Iterator<Item = IpAddr> {
    let public = |first: &u8| ![10, 100, 127, 169, 172, 192, 198].contains(first);
    let four = (1..=223u8).filter(public).map(|first| IpAddr::from([first, 1, 1, 1]));
    let six = [0x2001, 0x2400, 0x2600, 0x2800, 0x2a00, 0x2c00].map(|first| IpAddr::from([first, 0x4000, 0, 0, 0, 0, 0, 1]));
    four.filter(move |_| old).chain(six.into_iter().filter(move |_| !old))
}

/// A few pieces may be missing, because some are left out on purpose.
fn is_whole(there: usize, old: bool) -> bool {
    there * 10 >= probes(old).count() * 9
}

/// Whether an address belongs to a network that is written as its start and a length.
fn holds(start: IpAddr, length: u8, address: IpAddr) -> bool {
    let same = |a: u128, b: u128, bits: u32| length == 0 || u32::from(length) <= bits && (a ^ b) >> (bits - u32::from(length)) == 0;
    match (start, address) {
        (IpAddr::V4(a), IpAddr::V4(b)) => same(u32::from(a).into(), u32::from(b).into(), 32),
        (IpAddr::V6(a), IpAddr::V6(b)) => same(a.into(), b.into(), 128),
        _ => false,
    }
}

/// Whether some private address lies on this way.
fn leads_near(start: IpAddr, length: u8) -> bool {
    const PRIVATE: [(IpAddr, u8); 4] = [
        (IpAddr::V4(Ipv4Addr::new(10, 0, 0, 0)), 8), (IpAddr::V4(Ipv4Addr::new(172, 16, 0, 0)), 12),
        (IpAddr::V4(Ipv4Addr::new(192, 168, 0, 0)), 16), (IpAddr::V6(Ipv6Addr::new(0xfc00, 0, 0, 0, 0, 0, 0, 0)), 7),
    ];
    PRIVATE.iter().any(|&(first, bits)| holds(start, length, first) || holds(first, bits, start))
}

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
    let mut covered: HashMap<(u32, bool), HashSet<usize>> = HashMap::new();
    let mut ways = Ways { old: OLD.map(|to| way(to.into())), new: NEW.map(|to| way(to.into())), ..Ways::default() };
    let mut table = std::ptr::null_mut();
    // SAFETY: Windows makes the table, and it is read before it is freed.
    unsafe {
        GetIpForwardTable2(ADDRESS_FAMILY(AF_UNSPEC.0), &mut table).ok().ok()?;
        for row in std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize) {
            let (Some(to), Some(next)) = (plain(&row.DestinationPrefix.Prefix), plain(&row.NextHop)) else { continue };
            let whole = if to.is_ipv4() { 32 } else { 128 };
            let length = row.DestinationPrefix.PrefixLength;
            let there = covered.entry((row.InterfaceIndex, to.is_ipv4())).or_default();
            there.extend(probes(to.is_ipv4()).enumerate().filter(|(_, probe)| holds(to, length, *probe)).map(|(at, _)| at));
            if leads_near(to, length) {
                ways.near.push((to, length, row.InterfaceIndex));
            }
            match length {
                0 => ways.out.push(row.InterfaceIndex),
                // Without a next stop it is only this PC's own address.
                length if length == whole && !next.is_unspecified() => ways.single.push((to, row.InterfaceIndex)),
                _ => {}
            }
        }
        FreeMibTable(table.cast());
    }
    ways.each = [true, false].map(|style| covered.iter().filter(|((_, old), there)| *old == style && is_whole(there.len(), style)).map(|((card, _), _)| *card).collect());
    ways.whole = covered.iter().filter(|((_, old), there)| is_whole(there.len(), *old)).map(|((card, _), _)| *card).collect();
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
        // A card that takes everything has a way to everything.
        Ways { old: [Some(old); 2], new: [new; 2], out: vec![LAN], whole: [Some(old), new].into_iter().flatten().collect(), each: [vec![old], new.into_iter().collect()], single: Vec::new(), near: Vec::new() }
    }
    fn carries(vpn: Card, ways: &Ways) -> Carries {
        find(&[lan(), vpn], ways).carries
    }

    fn at_home(address: IpAddr) -> Home {
        Home::Some { addresses: vec![address], ways: Vec::new() }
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
            let beaten = Ways { whole: vec![LAN, VPN], ..by(LAN, Some(LAN)) };
            assert_eq!(carries(vpn.clone(), &beaten), Carries::Some, "it has a way out that only chosen apps take: {vpn:?}");
            assert_eq!(carries(vpn, &by(LAN, Some(LAN))), Carries::Nothing, "it leads only to some networks");
        }
    }

    #[test]
    fn a_private_network_is_no_vpn_until_it_is_the_way_out() {
        let shared = || card(VPN, VIRTUAL, "wintun", "Tailscale Tunnel");
        assert_eq!(carries(shared(), &by(LAN, None)), Carries::Nothing);
        let found = find(&[lan(), shared()], &by(LAN, None));
        assert_eq!((found.addresses.len(), found.private, found.by_programs), (0, shared().addresses, 0));
        // Together with a VPN for everything, only that one counts.
        let both = find(&[lan(), shared(), card(12, VIRTUAL, "wireguard", "")], &by(12, Some(12)));
        assert_eq!((both.carries, both.addresses.len(), both.private, both.by_programs), (Carries::All, 1, shared().addresses, 0));
        assert_eq!(carries(shared(), &by(VPN, Some(VPN))), Carries::All);
    }

    #[test]
    fn half_of_the_addresses_is_not_all() {
        let ways = Ways { old: [Some(VPN), Some(LAN)], ..by(LAN, None) };
        assert_eq!(carries(card(VPN, VIRTUAL, "wintun", ""), &ways), Carries::Unknown, "a part of the internet");
        let six = Ways { new: [Some(VPN); 2], whole: vec![LAN, VPN], ..by(LAN, None) };
        assert_eq!(carries(card(VPN, VIRTUAL, "wintun", ""), &six), Carries::Some, "new-style only");
        assert_eq!(carries(card(VPN, VIRTUAL, "wintun", ""), &Ways::default()), Carries::Unknown, "no internet at all");
    }

    /// The cards of a PC with a VPN that is off, a private network that is on, two ways out and
    /// virtual PCs.
    #[test]
    fn a_vpn_that_is_off_is_off_although_a_private_network_is_on() {
        let cards = [
            lan(),
            card(6, 71, "netwtw14", "Wi-Fi"),
            card(7, ETHERNET, "vmnetadapter", "VMware Virtual Ethernet Adapter for VMnet1"),
            card(8, ETHERNET, "vmnetadapter", "VMware Virtual Ethernet Adapter for VMnet8"),
            card(VPN, VIRTUAL, "wintun", "Private Tunnel"),
        ];
        let off = Ways { out: vec![LAN, 6], whole: vec![LAN, 6], ..by(LAN, None) };
        let found = find(&cards, &off);
        assert_eq!((found.carries, found.addresses.len(), found.private.len()), (Carries::Nothing, 0, 1));
        // And with the VPN on.
        let with: Vec<_> = cards.into_iter().chain([card(12, VIRTUAL, "wireguard", "")]).collect();
        let found = find(&with, &Ways { out: vec![LAN, 6, 12], whole: vec![LAN, 6, 12], ..by(12, None) });
        assert_eq!((found.carries, found.addresses.len(), found.private.len()), (Carries::All, 1, 1));
    }

    #[test]
    fn everything_can_come_in_pieces() {
        let whole = |pieces: &[(&str, u8)], old: bool| {
            let there = probes(old).filter(|probe| pieces.iter().any(|(start, length)| holds(start.parse().unwrap(), *length, *probe))).count();
            is_whole(there, old)
        };
        assert!(whole(&[("0.0.0.0", 0)], true) && whole(&[("::", 0)], false));
        assert!(whole(&[("0.0.0.0", 1), ("128.0.0.0", 1)], true) && whole(&[("::", 1), ("8000::", 1)], false));
        assert!(whole(&[("2000::", 3)], false));
        assert!(!whole(&[("0.0.0.0", 1)], true) && !whole(&[("128.0.0.0", 1)], true), "one half");
        // All but the home networks.
        let but = [("0.0.0.0", 5), ("8.0.0.0", 7), ("11.0.0.0", 8), ("12.0.0.0", 6), ("16.0.0.0", 4), ("32.0.0.0", 3), ("64.0.0.0", 2), ("128.0.0.0", 3), ("160.0.0.0", 5), ("168.0.0.0", 6), ("173.0.0.0", 8), ("174.0.0.0", 7), ("176.0.0.0", 4), ("193.0.0.0", 8), ("194.0.0.0", 7), ("196.0.0.0", 6), ("200.0.0.0", 5), ("208.0.0.0", 4)];
        assert!(whole(&but, true));
        assert!(!whole(&[("100.64.0.0", 10), ("10.0.0.0", 8), ("23.0.0.0", 8)], true) && !whole(&[("fd00::", 8)], false));
        assert!(!whole(&[("0.0.0.0", 0)], false), "old-style says nothing about new-style");
    }

    #[test]
    fn a_private_network_is_neither_through_nor_around() {
        let [far, peer, home, own, inside]: [IpAddr; 5] = ["198.51.100.4", "100.64.0.9", "10.0.5.2", "100.64.0.2", "10.0.9.2"].map(|end| end.parse().unwrap());
        let flow = |pid, local, remote| (Ends { pid, udp: true, local, local_port: 1, remote, port: 2 }, Heard { amount: Amount { down: 10, up: 1 }, ..Heard::default() });
        let flows = HashMap::from([flow(60, own, peer), flow(61, home, far), flow(62, inside, far)]);
        let ask = |found: Found| {
            let mut amounts: HashMap<_, _> = flows.iter().map(|(ends, heard)| (ends.pid, heard.amount)).collect();
            let mut search = Search::default();
            let carriers = search.look(&found, std::iter::empty(), &[], program);
            search.leave_out(&carriers, &mut amounts, &flows);
            let ways = search.ways(&carriers, &amounts, &flows);
            let place = search.places(&carriers, &amounts, &flows).into_iter().find(|(pid, ..)| *pid == 60).map(|(_, place, _)| place);
            ([60, 61, 62].map(|pid| ways[&pid].iter().position(|way| way.received > 0).unwrap()), place)
        };
        let private = Found { carries: Carries::Nothing, private: vec![own], ..Found::default() };
        assert_eq!(ask(private.clone()), ([ways::OPEN; 3], Some(places::UNKNOWN)), "no VPN");
        let on = Found { carries: Carries::All, addresses: vec![inside], in_windows: true, ..private };
        assert_eq!(ask(on), ([ways::UNCLEAR, ways::AROUND, ways::THROUGH], Some(places::UNKNOWN)));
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
        let some = Ways { whole: vec![LAN, VPN], ..by(LAN, None) };
        assert_eq!(left_out(&[lan(), vpn()], &some), [4, 50], "for some traffic");
        assert!(left_out(&[lan(), vpn()], &by(LAN, None)).is_empty(), "only to a private network");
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

    /// A tunnel in many pieces took the old-style internet, and the exit of a private network,
    /// which also wants it, only got the new-style one.
    #[test]
    fn two_that_want_the_same_internet_are_told_from_ordinary_pairs() {
        let (wire, mesh) = (|| card(VPN, VIRTUAL, "wireguard", ""), || card(12, VIRTUAL, "wintun", "Tailscale Tunnel"));
        let two = |cards: &[Card], each: [&[u32]; 2], old, new| {
            let each = each.map(<[u32]>::to_vec);
            find(cards, &Ways { whole: each.concat(), each, ..by(old, new) }).two
        };
        let both = [lan(), wire(), mesh()];
        assert!(two(&both, [&[VPN, 12], &[12]], VPN, Some(12)));
        assert!(!two(&both, [&[LAN, VPN], &[VPN]], VPN, Some(VPN)), "a private network without an exit");
        assert!(!two(&both, [&[LAN, 12], &[12]], 12, Some(12)), "a tunnel to an office");
        assert!(!two(&both, [&[VPN], &[12]], VPN, Some(12)), "one for each style, as some VPNs do it");
        assert!(!two(&[lan(), wire()], [&[LAN, VPN], &[LAN, VPN]], VPN, Some(VPN)), "a VPN beside the ordinary line");
        assert!(!two(&[lan(), mesh()], [&[LAN], &[]], LAN, None), "an unused one");
        let pc = card(VPN, VIRTUAL, "vmsmp", "Hyper-V Virtual Ethernet Adapter");
        assert!(!two(&[lan(), pc, mesh()], [&[LAN, VPN, 12], &[]], 12, None), "a virtual PC's card");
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
        assert_eq!(search.look(&Found { carries: Carries::Nothing, home: Home::All, ..Found::default() }, std::iter::empty(), &[70], program), Carriers::default());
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
        let wire = Found { carries: Carries::All, addresses: vec![inside], in_windows: true, by_programs: 0, servers: vec![server], home: at_home(home), ..Found::default() };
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
        let nothing = Found { carries: Carries::Nothing, home: Home::All, ..Found::default() };
        assert_eq!(amounts(&nothing, &[70], &own, 0), (vec![(4, 700), (70, 25)], false));
    }

    /// Two home networks behind one router, each kind of VPN, and private addresses inside of it.
    #[test]
    fn home_is_what_leaves_through_a_normal_card() {
        let ip = |text: &str| text.parse::<IpAddr>().unwrap();
        let (me, mesh_me, vpn_me) = (ip("192.168.1.9"), IpAddr::from(OWN), ip("10.0.9.2"));
        let (near, second, inside, peer, far) = (ip("192.168.1.20"), ip("192.168.20.20"), ip("10.64.0.1"), ip("100.64.0.9"), ip("198.51.100.4"));
        let lan = |address| Card { addresses: vec![address], ..lan() };
        let vpn = || card(VPN, VIRTUAL, "wireguard", "");
        let mesh = || Card { addresses: vec![OWN.into()], ..card(12, VIRTUAL, "wintun", "Mesh Tunnel") };
        // Windows' list: home, and all the rest through the router and through a tunnel if one is on.
        let ways = |out: u32, more: &[(&str, u8, u32)]| {
            let mut near = vec![(ip("192.168.1.0"), 24, LAN), (ip("0.0.0.0"), 0, LAN), (ip("224.0.0.0"), 4, LAN), (ip("224.0.0.0"), 4, out)];
            if out != LAN { near.push((ip("0.0.0.0"), 0, out)); }
            near.extend(more.iter().map(|(start, length, card)| (ip(start), *length, *card)));
            Ways { near, ..by(out, None) }
        };
        let of = |found: &Found, local, remote| found.near(local, remote);

        for found in [find(&[lan(me)], &Ways::default()), find(&[lan(me)], &ways(LAN, &[]))] {
            assert_eq!([near, second, far].map(|to| of(&found, me, to)), [Near::Home, Near::Home, Near::Far], "no VPN");
        }
        let alone = find(&[lan(me), mesh()], &ways(LAN, &[("100.64.0.0", 10, 12)]));
        assert_eq!([near, second, far].map(|to| of(&alone, me, to)), [Near::Home, Near::Home, Near::Far], "only a mesh");
        assert_eq!((of(&alone, mesh_me, peer), of(&alone, mesh_me, second)), (Near::Private, Near::Private), "another network that the mesh leads to");

        // The VPN's own app beside a mesh, and the mesh as the way out.
        let app = find(&[lan(me), vpn(), mesh()], &ways(VPN, &[]));
        let exit = find(&[lan(me), mesh()], &ways(12, &[]));
        for (found, tunnel) in [(&app, vpn_me), (&exit, mesh_me)] {
            assert_eq!(of(found, me, near), Near::Home);
            assert_eq!([second, inside, near].map(|to| of(found, tunnel, to)), [Near::Within; 3], "whatever the address looks like");
            assert_eq!(of(found, me, second), Near::Home, "an app that skips the VPN reaches it");
            assert_eq!((of(found, me, far), of(found, tunnel, far)), (Near::Far, Near::Far));
            // This PC's own address isn't known, or it is an old one.
            for local in [ip("0.0.0.0"), ip("192.168.7.7")] {
                assert_eq!(of(found, local, near), Near::Home, "its own way leads there");
                assert_eq!([second, inside].map(|to| of(found, local, to)), [Near::Unsure; 2]);
                assert_eq!([ip("224.0.0.251"), ip("255.255.255.255"), ip("169.254.1.1"), ip("fe80::1"), ip("ff02::fb")].map(|to| of(found, local, to)), [Near::Home; 5]);
            }
        }
        assert_eq!((of(&app, mesh_me, peer), of(&exit, mesh_me, peer)), (Near::Private, Near::Private));

        // The second network gets a way of its own past the VPN, and then one into it.
        let past = find(&[lan(me), vpn()], &ways(VPN, &[("192.168.20.0", 24, LAN)]));
        assert_eq!(of(&past, ip("0.0.0.0"), second), Near::Home);
        for into in [&[("192.168.0.0", 16, LAN), ("192.168.20.0", 24, VPN)][..], &[("192.168.20.0", 24, LAN), ("192.168.20.0", 24, VPN)]] {
            assert_eq!(of(&find(&[lan(me), vpn()], &ways(VPN, into)), ip("0.0.0.0"), second), Near::Unsure);
        }

        // The router gives out other addresses.
        let new = ip("10.0.3.50");
        let moved = find(&[lan(new), vpn()], &Ways { near: vec![(ip("10.0.3.0"), 24, LAN)], ..by(VPN, None) });
        assert_eq!((of(&moved, new, ip("10.0.3.9")), of(&moved, me, ip("10.0.3.9")), of(&moved, me, near)), (Near::Home, Near::Home, Near::Unsure));
        // Windows said nothing.
        assert_eq!((of(&Found::default(), me, near), of(&Found::default(), me, far)), (Near::Unsure, Near::Far));
    }

    #[test]
    fn another_address_at_home_forgets_nothing_about_the_vpn() {
        let (server, home): (IpAddr, IpAddr) = ([203, 0, 113, 7].into(), [10, 0, 5, 2].into());
        let found = find(&[lan(), card(VPN, ETHERNET, "tap0901", "")], &Ways { single: vec![(server, LAN)], ..by(VPN, None) });
        let mut search = Search::default();
        let sure = search.look(&found, [(50, home, server)].into_iter(), &[], program);
        assert!(!sure.unsure);
        let moved = find(&[Card { addresses: vec![[192, 168, 20, 7].into()], ..lan() }, card(VPN, ETHERNET, "tap0901", "")], &Ways { single: vec![(server, LAN)], ..by(VPN, None) });
        assert_ne!(moved, found);
        assert_eq!(search.look(&moved, std::iter::empty(), &[], program), sure);
        assert_eq!(search.of.home, moved.home);
    }

    #[test]
    fn only_ways_to_private_addresses_are_kept() {
        let ip = |text: &str| text.parse::<IpAddr>().unwrap();
        for (start, length, want) in [("0.0.0.0", 0, true), ("192.168.20.0", 24, true), ("128.0.0.0", 1, true), ("10.1.2.3", 32, true), ("172.31.0.0", 16, true), ("fd00::", 8, true), ("::", 0, true), ("172.32.0.0", 16, false), ("8.0.0.0", 7, false), ("100.64.0.0", 10, false), ("2000::", 3, false)] {
            assert_eq!(leads_near(ip(start), length), want, "{start}/{length}");
        }
    }

    /// Any program can contact the VPN's server, so doing it alone for a second proves little.
    #[test]
    fn every_byte_goes_one_way() {
        let [server, far, folder, home, inside]: [IpAddr; 5] = ["203.0.113.7", "198.51.100.4", "10.0.5.9", "10.0.5.2", "10.0.9.2"].map(|end| end.parse().unwrap());
        let flow = |pid, local, remote, down| (Ends { pid, udp: true, local, local_port: 1, remote, port: 2 }, Heard { amount: Amount { down, up: down / 10 }, ..Heard::default() });
        let flows = HashMap::from([flow(50, home, server, 9_000), flow(50, home, far, 20), flow(60, inside, far, 5_000), flow(60, home, folder, 700), flow(61, home, far, 300)]);
        let on = Found { carries: Carries::All, addresses: vec![inside], in_windows: false, by_programs: 1, servers: vec![server], home: at_home(home), ..Found::default() };
        let ask = |found: &Found, more: u64, unsure: bool| {
            let mut amounts = HashMap::<u32, Amount>::new();
            flows.iter().for_each(|(ends, heard)| amounts.entry(ends.pid).or_default().join(heard.amount));
            // Something that no connection tells of.
            amounts.insert(70, Amount { down: more, up: 0 });
            let mut search = Search::default();
            let mut carriers = search.look(found, flows.keys().map(|ends| (ends.pid, ends.local, ends.remote)), &[50], program);
            search.leave_out(&carriers, &mut amounts, &flows);
            carriers.unsure |= unsure;
            let ways = search.ways(&carriers, &amounts, &flows);
            for (pid, amount) in &amounts {
                assert_eq!(ways::sum(&ways[pid]), Day { sent: amount.up, received: amount.down, ..Day::default() });
            }
            assert_eq!(ways.len(), amounts.len());
            ways.into_iter().map(|(pid, ways)| (pid, ways.map(|one| one.received))).collect::<HashMap<_, _>>()
        };
        let got = ask(&on, 40, false);
        assert_eq!((got[&60], got[&61], got[&70]), ([5_000, 0, 0, 700, 0, 0], [0, 300, 0, 0, 0, 0], [0, 0, 0, 0, 40, 0]));
        assert_eq!(got[&50], [0, 20, 0, 0, 0, 0], "the tunnel itself isn't counted again");
        assert_eq!(ask(&on, 0, true)[&61], [0, 0, 0, 0, 300, 0], "it may be a VPN");
        assert_eq!(ask(&Found { carries: Carries::Nothing, home: Home::All, ..Found::default() }, 40, false)[&60], [0, 0, 5_700, 0, 0, 0]);
        assert_eq!(ask(&Found::default(), 40, false)[&60], [0, 0, 0, 0, 5_700, 0]);
        let moved = Found { home: at_home("10.0.5.3".parse().unwrap()), ..on.clone() };
        assert_eq!(ask(&moved, 0, false)[&60], [5_000, 0, 0, 0, 700, 0], "nothing shows that the folder is at home");
        assert_eq!(ask(&Found { addresses: Vec::new(), ..on }, 40, false)[&60], [0, 0, 0, 0, 5_700, 0]);
    }

    /// A download, second by second, while the VPN comes and goes beside a private network.
    #[test]
    fn a_download_counts_once_while_the_vpn_comes_and_goes() {
        let [server, far, home, inside, private, peer]: [IpAddr; 6] = ["203.0.113.7", "198.51.100.4", "10.0.5.2", "10.0.9.2", "100.64.0.2", "100.64.0.9"].map(|end| end.parse().unwrap());
        let flow = |pid, udp, local, remote, down| (Ends { pid, udp, local, local_port: 1, remote, port: 2 }, Heard { amount: Amount { down, up: 0 }, ..Heard::default() });
        let off = Found { carries: Carries::Nothing, private: vec![private], ..Found::default() };
        let on = Found { carries: Carries::All, addresses: vec![inside], in_windows: true, servers: vec![server], ..off.clone() };
        let open = vec![flow(60, false, home, far, 1_000)];
        let wrapped = vec![flow(60, false, inside, far, 1_000), flow(4, true, home, server, 1_050)];
        let mut search = Search::default();
        let mut second = |found: &Found, flows: &[(Ends, Heard)]| {
            let flows: HashMap<_, _> = flows.iter().copied().collect();
            let mut amounts = HashMap::<u32, Amount>::new();
            flows.iter().for_each(|(ends, heard)| amounts.entry(ends.pid).or_default().join(heard.amount));
            let carriers = search.look(found, flows.keys().map(|ends| (ends.pid, ends.local, ends.remote)), &[], program);
            search.leave_out(&carriers, &mut amounts, &flows);
            let ways = search.ways(&carriers, &amounts, &flows);
            let told: u64 = ways.values().map(|ways| ways::sum(ways).received).sum();
            let sum: u64 = amounts.values().map(|amount| amount.down).sum();
            assert_eq!(told, sum, "the hours hold the same as the apps");
            (sum, carriers.unsure)
        };
        assert_eq!(second(&off, &open), (1_000, false), "off");
        assert_eq!(second(&on, &wrapped), (1_000, false), "the first second");
        assert_eq!(second(&on, &wrapped), (1_000, false), "on");
        // Windows says that it's gone at the end of a second in which it still carried data.
        assert_eq!(second(&off, &wrapped), (1_000, false), "it drops");
        assert_eq!(second(&off, &open), (1_000, false), "off again");
        let other = Found { servers: vec![far], ..on.clone() };
        let moved = vec![flow(60, false, inside, peer, 1_000), flow(4, true, home, server, 1_050)];
        assert_eq!(second(&on, &wrapped), (1_000, false), "on again");
        assert_eq!(second(&other, &moved), (1_000, false), "it goes to another server");
    }

    #[test]
    fn it_says_so_only_while_a_private_network_carries_something() {
        let [private, peer, home, far]: [IpAddr; 4] = ["100.64.0.2", "100.64.0.9", "10.0.5.2", "198.51.100.4"].map(|end| end.parse().unwrap());
        let found = Found { carries: Carries::Nothing, private: vec![private], ..Found::default() };
        let mut search = Search::default();
        let mut second = |local, remote, down| {
            let amount = Amount { down, up: 0 };
            let flows = HashMap::from([(Ends { pid: 60, udp: false, local, local_port: 1, remote, port: 2 }, Heard { amount, ..Heard::default() })]);
            let carriers = search.look(&found, std::iter::empty(), &[], program);
            search.leave_out(&carriers, &mut HashMap::from([(60, amount)]), &flows);
            search.in_private()
        };
        assert!(!second(home, far, 1 << 30), "beside it");
        assert!(!second(private, peer, 900), "only a greeting");
        assert!(second(private, peer, 50_000));
        assert_eq!((0..100).filter(|_| second(home, far, 1 << 30)).count(), 59, "and a minute longer");
    }

    const OWN: [u8; 4] = [100, 64, 0, 2];

    /// A mesh network, a VPN, the home network and a tunnel to an office, in all the ways they can meet.
    #[test]
    fn a_mesh_network_is_a_vpn_only_as_the_way_out() {
        let mesh = || Card { addresses: vec![OWN.into(), "fd7a:115c:a1e0::2".parse().unwrap()], ..card(VPN, VIRTUAL, "wintun", "Mesh Tunnel") };
        let vpn = || card(12, VIRTUAL, "wireguard", "");
        let pieces = |whole: &[u32], ways: Ways| Ways { out: vec![LAN], whole: whole.to_vec(), ..ways };
        let sum = |found: Found| (found.carries, found.addresses.len(), found.private.len(), found.by_programs, found.in_windows);
        assert_eq!(sum(find(&[lan(), mesh()], &by(LAN, Some(LAN)))), (Carries::Nothing, 0, 2, 0, false), "without an exit");
        assert_eq!(sum(find(&[lan(), mesh()], &by(VPN, Some(VPN)))), (Carries::All, 2, 0, 1, false), "with one");
        // The home network keeps its own way, and the home card still leads out.
        assert_eq!(sum(find(&[lan(), mesh()], &pieces(&[LAN, VPN], by(VPN, Some(VPN))))), (Carries::All, 2, 0, 1, false), "and the home network beside it");
        assert_eq!(sum(find(&[lan(), mesh(), vpn()], &by(12, Some(12)))), (Carries::All, 1, 2, 0, true), "a VPN, and the mesh for own devices");
        assert_eq!(sum(find(&[lan(), mesh(), vpn()], &pieces(&[LAN, VPN, 12], by(VPN, Some(VPN))))), (Carries::All, 3, 0, 1, true), "both for everything");
        assert_eq!(sum(find(&[lan(), vpn()], &by(12, None))), (Carries::All, 1, 0, 0, true), "plain, for everything");
        assert_eq!(sum(find(&[lan(), vpn()], &by(LAN, None))), (Carries::Nothing, 0, 1, 0, false), "plain, for some networks");
        // The exit goes off and on while the card stays.
        let mut search = Search::default();
        search.know_mesh(vec![90]);
        for (exit, wraps) in [(false, vec![]), (true, vec![90]), (false, vec![]), (true, vec![90])] {
            let way = if exit { VPN } else { LAN };
            let carriers = search.look(&find(&[lan(), mesh()], &by(way, Some(way))), std::iter::empty(), &[], program);
            assert_eq!(carriers, Carriers { pids: wraps.into_iter().collect(), unsure: false });
        }
        // An unknown program behind the same card is still said to be unknown.
        search.know_mesh(Vec::new());
        assert!(search.look(&find(&[lan(), mesh()], &by(VPN, Some(VPN))), std::iter::empty(), &[], program).unsure);
    }

    #[test]
    fn own_devices_are_told_from_the_internet_behind_an_exit() {
        let ip = |text: &str| text.parse::<IpAddr>().unwrap();
        let tunnel = [IpAddr::from(OWN), ip("fd7a:115c:a1e0::2")];
        assert!(among_own(&tunnel, OWN.into(), ip("100.127.255.9")) && among_own(&tunnel, tunnel[1], ip("fd7a:115c:a1e0:ab::9")));
        for (local, remote) in [("100.64.0.2", "198.51.100.4"), ("100.64.0.2", "100.128.0.1"), ("100.64.0.2", "100.63.0.1"), ("100.64.0.3", "100.64.0.9"), ("10.0.5.2", "100.64.0.9"), ("100.64.0.2", "fd00::9")] {
            assert!(!among_own(&tunnel, ip(local), ip(remote)), "{local} {remote}");
        }
        let on = Found { carries: Carries::All, addresses: tunnel.to_vec(), by_programs: 1, home: at_home(ip("10.0.5.2")), ..Found::default() };
        let flow = |pid, local: &str, remote: &str| (Ends { pid, udp: true, local: ip(local), local_port: 1, remote: ip(remote), port: 2 }, Heard { amount: Amount { down: 9, up: 0 }, ..Heard::default() });
        let flows = HashMap::from([flow(60, "100.64.0.2", "198.51.100.4"), flow(61, "100.64.0.2", "100.64.0.9"), flow(62, "10.0.5.2", "10.0.5.9"), flow(63, "10.0.5.2", "198.51.100.4")]);
        let amounts = flows.iter().map(|(ends, heard)| (ends.pid, heard.amount)).collect();
        let mut search = Search::default();
        search.know_mesh(vec![90]);
        let carriers = search.look(&on, std::iter::empty(), &[], program);
        let ways = search.ways(&carriers, &amounts, &flows);
        assert_eq!([60, 61, 62, 63].map(|pid| ways[&pid].iter().position(|way| way.received > 0).unwrap()), [ways::THROUGH, ways::PRIVATE, ways::HOME, ways::AROUND]);
        // Without the mesh's own program it could be any tunnel that only looks like one.
        search.know_mesh(Vec::new());
        assert!(search.ways(&carriers, &amounts, &flows)[&61][ways::UNCLEAR].received > 0);
        // A mesh beside another VPN.
        let beside = Found { carries: Carries::All, addresses: vec![ip("10.0.9.2")], private: tunnel.to_vec(), in_windows: true, home: at_home(ip("10.0.5.2")), ..Found::default() };
        for (mesh, want) in [(vec![90], ways::PRIVATE), (vec![], ways::UNCLEAR)] {
            search.know_mesh(mesh);
            let carriers = search.look(&beside, std::iter::empty(), &[], program);
            assert!(search.ways(&carriers, &amounts, &flows)[&61][want].received > 0);
        }
    }

    /// Remote Desktop to this PC through a mesh, while that is the way to the internet too: many
    /// small packets both ways, whose cover is large beside them.
    #[test]
    fn a_remote_desktop_through_a_mesh_is_never_unclear() {
        let [peer, home, away]: [IpAddr; 3] = [[100, 64, 0, 9], [10, 0, 5, 2], [10, 0, 5, 9]].map(IpAddr::from);
        let found = Found { carries: Carries::All, addresses: vec![OWN.into()], by_programs: 1, ..Found::default() };
        let mut search = Search::default();
        search.know_mesh(vec![90]);
        let (mut all, mut counted) = (Went::default(), 0);
        for turn in 0..120u32 {
            // Now and then the picture changes.
            let (count, size) = if turn % 10 == 0 { (400, 1_100) } else { (150, 140) };
            let flow = |pid, udp, local: IpAddr, remote, many: [u32; 2], bytes: [u32; 2]| {
                let amount = Amount { down: u64::from(many[0] * bytes[0]), up: u64::from(many[1] * bytes[1]) };
                (Ends { pid, udp, local, local_port: 3389, remote, port: 2 }, Heard { amount, pieces: many, ..Heard::default() })
            };
            let flows = HashMap::from([
                flow(60, true, OWN.into(), peer, [80, count], [60, size]),
                flow(60, false, OWN.into(), peer, [5, 5], [50, 90]),
                flow(90, true, home, away, [85, count + 5], [60 + 70, size + 70]),
            ]);
            let mut amounts = HashMap::new();
            flows.iter().for_each(|(ends, heard)| amounts.entry(ends.pid).or_insert(Amount::default()).join(heard.amount));
            counted += amounts[&60].down + amounts[&60].up;
            let carriers = search.look(&found, flows.keys().map(|ends| (ends.pid, ends.local, ends.remote)), &[], program);
            assert!(!search.leave_out(&carriers, &mut amounts, &flows));
            search.ways(&carriers, &amounts, &flows).values().for_each(|ways| ways::join(&mut all, ways));
        }
        assert_eq!((all[ways::PRIVATE].bytes(), ways::sum(&all).bytes()), (counted, counted), "{all:?}");
    }

    /// A stream from another own device, second by second. Windows' events come in parcels, so what
    /// was wrapped and its wrapping are often told in different seconds.
    #[test]
    fn a_stream_through_a_mesh_counts_once() {
        let [peer, home, there, far]: [IpAddr; 4] = [[100, 64, 0, 9], [10, 0, 5, 2], [203, 0, 113, 8], [198, 51, 100, 4]].map(IpAddr::from);
        const SECOND: u64 = 19_000_000;
        // From another device to this PC, and from this PC to another device.
        for (sends, exit, inside_of, outside_at) in [false, true].into_iter().flat_map(|sends| [(sends, false, peer, there), (sends, true, far, there), (sends, true, peer, [10, 0, 5, 9].into())]) {
            let found = if exit { Found { carries: Carries::All, addresses: vec![OWN.into()], by_programs: 1, ..Found::default() } } else { Found { carries: Carries::Nothing, private: vec![OWN.into()], ..Found::default() } };
            let mut search = Search::default();
            search.know_mesh(vec![90]);
            let flow = |pid, local: IpAddr, remote, much, little| {
                let (down, up) = if sends { (little, much) } else { (much, little) };
                (Ends { pid, udp: true, local, local_port: 1, remote, port: 2 }, Heard { amount: Amount { down, up }, ..Heard::default() })
            };
            let main = |amount: Amount| if sends { amount.up } else { amount.down };
            let mut second = |app: u64, wrapped: u64, own: u64| {
                let flows = HashMap::from([flow(60, OWN.into(), inside_of, app, app / 200), flow(90, home, outside_at, wrapped * 107 / 100 + own, wrapped / 100)]);
                let mut amounts: HashMap<u32, Amount> = flows.iter().map(|(ends, heard)| (ends.pid, heard.amount)).collect();
                let carriers = search.look(&found, flows.keys().map(|ends| (ends.pid, ends.local, ends.remote)), &[], program);
                assert!(!search.leave_out(&carriers, &mut amounts, &flows) && !carriers.unsure && !search.in_private());
                let ways = search.ways(&carriers, &amounts, &flows);
                let told: u64 = ways.values().map(|ways| { let sum = ways::sum(ways); if sends { sum.sent } else { sum.received } }).sum();
                assert_eq!(told, amounts.values().map(|amount| main(*amount)).sum::<u64>(), "the hours hold the same as the apps");
                assert!(search.places(&carriers, &amounts, &flows).iter().all(|(pid, ..)| *pid != 90));
                (amounts.get(&60).map_or(0, |amount| main(*amount)), amounts.get(&90).map_or(0, |amount| main(*amount)))
            };
            for turn in 0..60 {
                // Up to a third comes a second early or late.
                let shift = [0, SECOND / 3, 0, SECOND / 4][turn % 4];
                let (app, wrapped) = if turn % 2 == 0 { (SECOND, SECOND) } else { (SECOND + shift, SECOND - shift) };
                assert_eq!(second(app, wrapped, 0), (app, 0), "{turn}");
            }
            // More than went through the tunnel is the program's own, and it shows.
            let more: u64 = (0..60).map(|_| second(SECOND, SECOND, SECOND).1).sum();
            assert!(more > 50 * SECOND, "{more}");
            // Nothing in the tunnel: soon nothing of it is left out any more.
            let alone: u64 = (0..60).map(|_| second(0, 0, 1_000_000).1).sum();
            assert!(alone > 55_000_000, "{alone}");
        }
    }

    #[test]
    fn a_program_that_only_looks_like_a_mesh_hides_nothing() {
        let found = Found { carries: Carries::Nothing, private: vec![OWN.into()], ..Found::default() };
        let flow = |pid, local: [u8; 4], remote: [u8; 4]| (Ends { pid, udp: true, local: local.into(), local_port: 1, remote: remote.into(), port: 2 }, Heard { amount: Amount { down: 1_000_000, up: 0 }, ..Heard::default() });
        let flows = HashMap::from([flow(60, OWN, [100, 64, 0, 9]), flow(91, [10, 0, 5, 2], [203, 0, 113, 8])]);
        let mut amounts: HashMap<u32, Amount> = flows.iter().map(|(ends, heard)| (ends.pid, heard.amount)).collect();
        let (mut search, all) = (Search::default(), amounts.clone());
        let carriers = search.look(&found, std::iter::empty(), &[], program);
        search.leave_out(&carriers, &mut amounts, &flows);
        assert!(amounts == all && search.in_private(), "and the line that says so stays");
    }

    #[test]
    fn places_never_count_a_tunnel_twice() {
        let [server, far, folder, home, inside, resolver]: [IpAddr; 6] = ["203.0.113.7", "198.51.100.4", "10.0.5.9", "10.0.5.2", "10.0.9.2", "10.0.9.1"].map(|end| end.parse().unwrap());
        let known: IpAddr = "8.8.8.8".parse().unwrap();
        let name = companies::of(known).expect("in the list").name;
        let flow = |pid, local, remote, down| (Ends { pid, udp: true, local, local_port: 1, remote, port: 2 }, Heard { amount: Amount { down, up: down / 10 }, ..Heard::default() });
        let flows = HashMap::from([flow(50, home, server, 9_000), flow(60, inside, known, 5_000), flow(60, inside, resolver, 30), flow(60, home, folder, 700), flow(61, home, far, 300), flow(61, home, known, 40)]);
        let on = Found { carries: Carries::All, addresses: vec![inside], in_windows: false, by_programs: 1, servers: vec![server], home: at_home(home), ..Found::default() };
        let ask = |found: &Found, unsure: bool, less: u64| {
            let mut amounts = HashMap::<u32, Amount>::new();
            flows.iter().for_each(|(ends, heard)| amounts.entry(ends.pid).or_default().join(heard.amount));
            amounts.get_mut(&61).unwrap().down -= less;
            let mut search = Search::default();
            let mut carriers = search.look(found, flows.keys().map(|ends| (ends.pid, ends.local, ends.remote)), &[50], program);
            search.leave_out(&carriers, &mut amounts, &flows);
            carriers.unsure |= unsure;
            let mut places: Vec<_> = search.places(&carriers, &amounts, &flows).into_iter().map(|(pid, place, amount)| (pid, place, amount.down)).collect();
            places.sort_unstable();
            places
        };
        let sorted = |mut all: Vec<(u32, &'static str, u64)>| { all.sort_unstable(); all };
        let within = [(60, places::HOME, 700), (60, places::UNKNOWN, 30), (60, name, 5_000)];
        let around = [(61, places::UNKNOWN, 300), (61, name, 40)];
        assert_eq!(ask(&on, false, 0), sorted([&within[..], &around[..]].concat()));
        assert_eq!(ask(&on, true, 0), sorted(within.to_vec()), "it may be a VPN");
        assert_eq!(ask(&on, false, 1), sorted(within.to_vec()), "more than the program moved");
        assert!(ask(&Found::default(), false, 0).is_empty(), "nobody knows whether there is a VPN");
        let off = ask(&Found { carries: Carries::Nothing, home: Home::All, ..Found::default() }, false, 0);
        assert!(off.contains(&(50, places::UNKNOWN, 9_000)) && off.contains(&(60, places::HOME, 730)));
    }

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
        assert!(first.carries != Carries::Nothing || first.addresses.is_empty() && first.by_programs == 0 && !first.in_windows);
        assert!(first.home != Home::Unread, "it knows what is at home");
        assert!(TOLD.load(Ordering::Relaxed), "Windows says when something changes");
        println!("a VPN carries {:?}; in Windows {}, by programs {}; private networks {}", first.carries, first.in_windows, first.by_programs, first.private.len());
    }
}

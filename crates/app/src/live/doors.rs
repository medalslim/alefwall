//! Which ports are open on this PC, for whom, and which are used to connect out. Read only
//! while the Ports page is on screen, only in memory, and never written down.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    net::IpAddr,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

use alefwall_core::ports::usual;
use alefwall_watch::{
    apps::{SERVICES, key},
    flows::Unread,
    net::Door,
};

use super::{
    About, Look,
    lines::{Who, who},
    names,
};
use crate::book::World;

static READING: AtomicBool = AtomicBool::new(false);

/// Whether the Ports page is on screen.
pub fn reading(on: bool) {
    READING.store(on, Ordering::Relaxed);
}

pub fn is_reading() -> bool {
    READING.load(Ordering::Relaxed)
}

/// Windows takes ports from here on for programs that only want to send. An open UDP port up
/// here is nothing special.
const FOR_SENDING: u16 = 49_152;
/// Seconds between two questions about which services run in which process.
const ASK_SERVICES: f64 = 5.0;

/// One port number of one app, whatever address and kind it is open with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Port {
    pub number: u16,
    pub tcp: bool,
    pub udp: bool,
    pub addresses: BTreeSet<IpAddr>,
    pub pids: BTreeSet<u32>,
    pub services: Vec<String>,
    /// No verified maker, and no usual use for this port either.
    pub look: bool,
}

/// An app and its open ports.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Opener {
    pub who: Who,
    pub ports: Vec<Port>,
    pub look: bool,
}

/// A port on the other side, and how many apps connect to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Used {
    pub number: u16,
    pub apps: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ports {
    /// Open to other devices too.
    pub network: Vec<Opener>,
    /// Open to this PC only.
    pub here: Vec<Opener>,
    pub used: Vec<Used>,
    /// What couldn't be read of the open ports, and of the connections.
    pub unread: [Unread; 2],
}

#[derive(Default)]
pub struct Reader {
    services: HashMap<u32, Vec<String>>,
    asked: Option<f64>,
}

impl Reader {
    pub(super) fn read(&mut self, doors: &[Door], unread: Unread, look: &Look, world: &World, about: impl Fn(&Path) -> Option<About>) -> Ports {
        let host = |pid: &u32| key(look.paths.get(pid), *pid) == SERVICES;
        let nameless = doors.iter().any(|door| host(&door.pid) && !self.services.contains_key(&door.pid));
        if nameless && self.asked.is_none_or(|then| look.time - then >= ASK_SERVICES) {
            self.services = names::services();
            self.asked = Some(look.time);
        }
        Ports { unread: [unread, look.unread], ..put_together(doors, look, world, &self.services, about) }
    }
}

pub(super) fn put_together(doors: &[Door], look: &Look, world: &World, services: &HashMap<u32, Vec<String>>, about: impl Fn(&Path) -> Option<About>) -> Ports {
    // By reach, then by app, then by number.
    let mut sides: [BTreeMap<String, BTreeMap<u16, Port>>; 2] = Default::default();
    let mut paths: HashMap<String, Option<&Path>> = HashMap::new();
    let app = |pid: u32| (key(look.paths.get(&pid), pid), look.paths.get(&pid).map(|path| path.as_path()));
    for door in doors {
        let (key, path) = app(door.pid);
        let side = &mut sides[usize::from(door.address.is_loopback())];
        let port = side.entry(key.clone()).or_default().entry(door.port).or_default();
        port.number = door.port;
        port.tcp |= !door.udp;
        port.udp |= door.udp;
        port.addresses.insert(door.address);
        if port.pids.insert(door.pid) {
            let names = services.get(&door.pid).filter(|_| key == SERVICES);
            port.services.extend(names.into_iter().flatten().cloned());
        }
        paths.entry(key).or_insert(path);
    }
    let mut whos: HashMap<String, Who> = HashMap::new();
    for (key, path) in paths {
        let name = world.app(&key).map(|at| world.apps[at].name.as_str());
        whos.insert(key.clone(), who(key, path, name, Vec::new(), &about));
    }
    let [network, here] = sides;
    let openers = |side: BTreeMap<String, BTreeMap<u16, Port>>, warns: bool| {
        let mut openers: Vec<_> = side.into_iter().map(|(key, ports)| {
            let who = whos[&key].clone();
            let unsigned = matches!(who.signed, "Not signed" | "Not valid");
            let mut ports: Vec<_> = ports.into_values().collect();
            for port in &mut ports {
                let waits = port.tcp || port.number < FOR_SENDING;
                port.look = warns && unsigned && waits && usual(port.number).is_none();
            }
            ports.sort_by_key(|port| (!port.look, port.number));
            let look = ports.iter().any(|port| port.look);
            Opener { who, ports, look }
        }).collect();
        openers.sort_by(|a, b| b.look.cmp(&a.look).then_with(|| a.who.sort.cmp(&b.who.sort)).then_with(|| a.who.key.cmp(&b.who.key)));
        openers
    };
    // Nothing outside this PC can reach the second kind, so it never warns.
    let (network, here) = (openers(network, true), openers(here, false));
    let mut used: HashMap<u16, HashSet<String>> = HashMap::new();
    for link in &look.links {
        used.entry(link.port).or_default().insert(app(link.pid).0);
    }
    // The other side of a connection that came in has a number that means nothing.
    let waiting: HashSet<_> = doors.iter().filter(|door| !door.udp).map(|door| (door.pid, door.port)).collect();
    let inward: HashSet<_> = look.links.iter().filter(|link| waiting.contains(&(link.pid, link.local_port))).map(|link| link.port).collect();
    let outward: HashSet<_> = look.links.iter().filter(|link| !waiting.contains(&(link.pid, link.local_port))).map(|link| link.port).collect();
    used.retain(|port, _| !inward.contains(port) || outward.contains(port));
    let mut used: Vec<_> = used.into_iter().map(|(number, apps)| Used { number, apps: apps.len() }).collect();
    used.sort_by_key(|used| (usize::MAX - used.apps, used.number));
    Ports { network, here, used, unread: Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alefwall_core::verified::Signature;
    use alefwall_watch::net::Link;
    use std::path::PathBuf;

    fn door(pid: u32, udp: bool, address: &str, port: u16) -> Door {
        Door { pid, udp, address: address.parse().unwrap(), port }
    }

    fn about(path: &Path) -> Option<About> {
        let signature = if path.to_string_lossy().contains("signed") { Signature::Valid("Maker".into()) } else { Signature::None };
        Some(About { name: Some(path.file_stem().unwrap().to_string_lossy().into()), signature, tool: false, says: None })
    }

    fn read(doors: &[Door], look: &Look) -> Ports {
        put_together(doors, look, &World::default(), &HashMap::from([(9, vec!["DNS Client".into()])]), about)
    }

    fn look() -> Look {
        let paths = [(1, "C:\\signed.exe"), (2, "C:\\other.exe"), (9, "C:\\Windows\\System32\\svchost.exe")];
        Look { paths: paths.map(|(pid, path)| (pid, PathBuf::from(path))).into(), ..Look::default() }
    }

    #[test]
    fn old_and_new_addresses_are_one_port_and_loopback_is_apart() {
        let doors = [door(1, false, "0.0.0.0", 445), door(1, false, "::", 445), door(1, true, "192.168.1.5", 445), door(1, false, "127.0.0.1", 9000), door(1, false, "::1", 9000), door(9, true, "::", 5353)];
        let ports = read(&doors, &look());
        assert_eq!((ports.network.len(), ports.here.len()), (2, 1));
        let app = ports.network.iter().find(|opener| opener.who.name == "signed").unwrap();
        assert_eq!((app.ports.len(), app.ports[0].addresses.len(), app.ports[0].tcp, app.ports[0].udp), (1, 3, true, true));
        assert_eq!(ports.here[0].ports[0].addresses.len(), 2);
        let services = ports.network.iter().find(|opener| opener.who.name == "Windows services").unwrap();
        assert_eq!(services.ports[0].services, ["DNS Client"]);
    }

    #[test]
    fn it_warns_only_when_two_signs_come_together() {
        let warns = |doors: &[Door]| read(doors, &look()).network.iter().any(|opener| opener.look);
        assert!(!warns(&[door(1, false, "::", 4444)]), "signed, with an unusual port");
        assert!(!warns(&[door(2, false, "::", 445)]), "unsigned, with a usual port");
        assert!(!warns(&[door(2, true, "::", 53_000)]), "Windows gave it this one for sending");
        assert!(!warns(&[door(7, false, "::", 4444)]), "it ended meanwhile, so nothing is known");
        assert!(warns(&[door(2, false, "::", 4444)]));
        let both = read(&[door(1, false, "::", 1), door(2, false, "::", 4444), door(2, false, "::", 80), door(2, false, "127.0.0.1", 4445)], &look());
        assert_eq!(both.network[0].who.name, "other", "first");
        assert_eq!(both.network[0].ports[0].number, 4444);
        assert!(!both.here[0].look);
    }

    #[test]
    fn hundreds_of_ports_and_programs_that_ended_are_no_trouble() {
        let doors: Vec<_> = (0..900).map(|n| door(1, n % 2 == 0, "::", 50_000 + n)).chain((20..40).map(|pid| door(pid, false, "::", 6000 + pid as u16))).collect();
        let ports = read(&doors, &look());
        assert_eq!(ports.network.len(), 2);
        let count = |name: &str| ports.network.iter().find(|opener| opener.who.name == name).unwrap().ports.len();
        assert_eq!((count("signed"), count("Unknown program")), (900, 20));
    }

    #[test]
    fn ports_used_to_connect_out_are_counted_by_app() {
        let link = |pid, local_port, port| Link { pid, local: [192, 0, 2, 1].into(), local_port, remote: [203, 0, 113, 1].into(), port };
        let mut look = look();
        look.links = vec![link(1, 1000, 443), link(1, 1001, 443), link(2, 1002, 443), link(2, 1003, 53), link(1, 445, 60_123)];
        let ports = read(&[door(1, false, "::", 445)], &look);
        assert_eq!(ports.used, [Used { number: 443, apps: 2 }, Used { number: 53, apps: 1 }], "the one that came in is left out");
    }
}

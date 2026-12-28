//! Which ports are open on this PC, for whom, and which are used to connect out. Read only
//! while the Ports page is on screen, only in memory, and never written down.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    net::IpAddr,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use alefwall_core::exact::{is_odd, text};
use alefwall_core::inbound::{self, Answer, Place, Reach, Wall, Why};
use alefwall_watch::{
    apps::{SERVICES, WINDOWS_ITSELF, key},
    flows::Unread,
    net::Door,
};

use super::{
    About, Look,
    lines::{Who, who},
    names::{self, Service},
    rules::{Known, Rules},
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

/// Seconds between two questions about which services run in which process.
const ASK_SERVICES: f64 = 5.0;

/// The parts of the page, from the top.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Part {
    /// Windows Firewall lets other devices in.
    Open,
    /// Nobody knows whether it does.
    #[default]
    Unclear,
    /// It keeps them out.
    Kept,
    /// Only this PC can reach it, whatever the rules say.
    Here,
}

pub const PARTS: [Part; 4] = [Part::Open, Part::Unclear, Part::Kept, Part::Here];

/// A rule that decides about a port.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cause {
    pub id: String,
    pub name: String,
    /// It is for this program alone. The others count for other programs too.
    pub tied: bool,
    pub limited: bool,
    /// A company or Windows itself keeps it, so it isn't changed here.
    pub fixed: bool,
}

/// One port number of one app, for TCP or for UDP, whatever address it is open with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Port {
    pub number: u16,
    pub udp: bool,
    pub addresses: BTreeSet<IpAddr>,
    pub pids: BTreeSet<u32>,
    pub services: Vec<String>,
    pub why: Why,
    pub causes: BTreeSet<Cause>,
    /// The kinds of network that this is true for.
    pub kinds: BTreeSet<usize>,
}

/// An app and its open ports in one part of the page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Opener {
    pub part: Part,
    pub who: Who,
    pub ports: Vec<Port>,
    /// The fingerprint of its file, if that isn't signed.
    pub print: Option<String>,
    /// Another device is connected to it at the moment.
    pub used: bool,
}

impl Opener {
    /// It isn't signed, and other devices may connect to it. An unusual port alone, or no
    /// signature alone, is nothing to tell.
    pub fn is_open_and_unsigned(&self) -> bool {
        self.part == Part::Open && matches!(self.who.signed, "Not signed" | "Not valid")
    }
}

/// A port on the other side, and how many apps connect to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Used {
    pub number: u16,
    pub apps: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ports {
    /// By part, then by name.
    pub openers: Vec<Opener>,
    pub used: Vec<Used>,
    /// What couldn't be read of the open ports, and of the connections.
    pub unread: [Unread; 2],
    /// Windows Firewall's rules could be read.
    pub ruled: bool,
}

#[derive(Default)]
pub struct Reader {
    services: HashMap<u32, Vec<Service>>,
    /// The processes that were there when Windows was asked for the services.
    known: HashSet<u32>,
    asked: Option<f64>,
    rules: Rules,
    /// What the rules said, as long as they and the services are the same.
    wall: Option<Arc<Wall>>,
    answers: Answers,
}

/// By program, process, UDP or not, address and port.
type Answers = HashMap<(Option<String>, u32, bool, IpAddr, u16), Answer>;

impl Reader {
    /// None until the rules were read for the first time.
    pub(super) fn read(&mut self, doors: &[Door], unread: Unread, look: &Look, world: &World, about: impl Fn(&Path) -> Option<About>) -> Option<Ports> {
        let new = doors.iter().any(|door| !self.known.contains(&door.pid));
        if new && self.asked.is_none_or(|then| look.time - then >= ASK_SERVICES) {
            self.services = names::services();
            self.known = doors.iter().map(|door| door.pid).collect();
            self.asked = Some(look.time);
            self.answers.clear();
        }
        let wall = match self.rules.look() {
            Known::Reading => return None,
            Known::Nothing => None,
            Known::Rules(wall) => Some(wall),
        };
        if wall.as_ref().map(Arc::as_ptr) != self.wall.as_ref().map(Arc::as_ptr) {
            self.answers.clear();
            self.wall.clone_from(&wall);
        }
        Some(Ports { unread: [unread, look.unread], ..put_together(doors, wall.as_deref(), look, world, &self.services, &mut self.answers, about) })
    }
}

pub(super) fn put_together(doors: &[Door], wall: Option<&Wall>, look: &Look, world: &World, services: &HashMap<u32, Vec<Service>>, answers: &mut Answers, about: impl Fn(&Path) -> Option<About>) -> Ports {
    let mut before = std::mem::take(answers);
    // By part and app, then TCP before UDP, then by number.
    let mut sides: BTreeMap<(Part, String), BTreeMap<(bool, u16), Port>> = BTreeMap::new();
    let mut paths: HashMap<String, Option<&Path>> = HashMap::new();
    let app = |pid: u32| (key(look.paths.get(&pid), pid), look.paths.get(&pid).map(|path| path.as_path()));
    let mut short: HashMap<u32, Vec<String>> = HashMap::new();
    for door in doors {
        let (key, path) = app(door.pid);
        let mine = services.get(&door.pid).map(Vec::as_slice).unwrap_or_default();
        let answer = match wall {
            _ if door.address.is_loopback() => Answer::default(),
            None => Answer::default(),
            Some(wall) => {
                let names = short.entry(door.pid).or_insert_with(|| mine.iter().map(|service| service.name.clone()).collect());
                // Whether a rule means such a path, nobody can tell.
                let text = path.map(text).filter(|path| !is_odd(path));
                let program = if key == WINDOWS_ITSELF { Some("System") } else { text.as_deref() };
                let same = (program.map(String::from), door.pid, door.udp, door.address, door.port);
                let answer = before.remove(&same).or_else(|| answers.get(&same).cloned()).unwrap_or_else(|| wall.answer(&inbound::Door { program, services: names, hosts: key == SERVICES, udp: door.udp, address: door.address, port: door.port }));
                answers.insert(same, answer.clone());
                answer
            }
        };
        let part = match answer.reach {
            _ if door.address.is_loopback() => Part::Here,
            Reach::Open => Part::Open,
            Reach::Unclear => Part::Unclear,
            Reach::Kept => Part::Kept,
        };
        let port = sides.entry((part, key.clone())).or_default().entry((door.udp, door.port)).or_default();
        (port.number, port.udp, port.why) = (door.port, door.udp, answer.why);
        port.addresses.insert(door.address);
        port.kinds.extend(answer.kinds);
        port.causes.extend(wall.into_iter().flat_map(|wall| answer.rules.iter().map(|at| &wall.rules[*at])).map(|rule| Cause {
            id: rule.id.clone(),
            name: rule.name.clone(),
            tied: rule.is_tied(),
            limited: rule.limited,
            fixed: rule.place != Place::Here,
        }));
        if port.pids.insert(door.pid) && key == SERVICES {
            port.services.extend(mine.iter().map(|service| service.title.clone()));
        }
        paths.entry(key).or_insert(path);
    }
    let mut whos: HashMap<String, (Who, Option<String>)> = HashMap::new();
    for (key, path) in paths {
        let name = world.app(&key).map(|at| world.apps[at].name.as_str());
        let print = path.and_then(&about).and_then(|about| about.print);
        whos.insert(key.clone(), (who(key, path, name, Vec::new(), &about), print));
    }
    let waiting: HashSet<_> = doors.iter().filter(|door| !door.udp).map(|door| (door.pid, door.port)).collect();
    let reached: HashSet<_> = look.links.iter().filter(|link| waiting.contains(&(link.pid, link.local_port))).map(|link| app(link.pid).0).collect();
    let mut openers: Vec<_> = sides.into_iter().map(|((part, key), ports)| {
        let (who, print) = whos[&key].clone();
        Opener { part, who, ports: ports.into_values().collect(), print, used: reached.contains(&key) }
    }).collect();
    openers.sort_by(|a, b| a.part.cmp(&b.part).then_with(|| a.who.sort.cmp(&b.who.sort)).then_with(|| a.who.key.cmp(&b.who.key)));
    let mut used: HashMap<u16, HashSet<String>> = HashMap::new();
    for link in &look.links {
        used.entry(link.port).or_default().insert(app(link.pid).0);
    }
    // The other side of a connection that came in has a number that means nothing.
    let inward: HashSet<_> = look.links.iter().filter(|link| waiting.contains(&(link.pid, link.local_port))).map(|link| link.port).collect();
    let outward: HashSet<_> = look.links.iter().filter(|link| !waiting.contains(&(link.pid, link.local_port))).map(|link| link.port).collect();
    used.retain(|port, _| !inward.contains(port) || outward.contains(port));
    let mut used: Vec<_> = used.into_iter().map(|(number, apps)| Used { number, apps: apps.len() }).collect();
    used.sort_by_key(|used| (usize::MAX - used.apps, used.number));
    Ports { openers, used, unread: Default::default(), ruled: wall.is_some() }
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
        Some(About { doubt: None, paper: None, name: Some(path.file_stem().unwrap().to_string_lossy().into()), signature, tool: false, says: None, print: None })
    }

    fn wall(rules: &[&str]) -> Wall {
        let head = "kind\t0\t100\nkind\t1\t100\nkind\t2\t100\nnetwork\t1\t192.168.1.5\n";
        let rules: String = rules.iter().enumerate().map(|(at, rule)| format!("rule\there\tr{at}\tv2.33|Active=TRUE|Dir=In|Name=Rule {at}|{rule}|\n")).collect();
        Wall::from_lines((head.to_owned() + &rules + "end").lines()).unwrap()
    }

    fn read(doors: &[Door], rules: Option<&[&str]>, look: &Look) -> Ports {
        let services = HashMap::from([(9, vec![Service { name: "Dnscache".into(), title: "DNS Client".into() }])]);
        // A second time everything comes from what was kept.
        let (wall, mut answers) = (rules.map(wall), Answers::new());
        let mut all = || put_together(doors, wall.as_ref(), look, &World::default(), &services, &mut answers, about);
        let first = all();
        assert_eq!(first, all());
        first
    }

    fn look() -> Look {
        let paths = [(1, "C:\\signed.exe"), (2, "C:\\other.exe"), (9, "C:\\Windows\\System32\\svchost.exe")];
        Look { paths: paths.map(|(pid, path)| (pid, PathBuf::from(path))).into(), ..Look::default() }
    }

    /// Part, name, and the numbers.
    fn short(ports: &Ports) -> Vec<(Part, &str, Vec<u16>)> {
        ports.openers.iter().map(|opener| (opener.part, opener.who.name.as_str(), opener.ports.iter().map(|port| port.number).collect())).collect()
    }

    #[test]
    fn the_rules_decide_in_which_part_a_port_is() {
        let doors = [door(1, false, "0.0.0.0", 445), door(1, false, "::", 445), door(1, true, "192.168.1.5", 445), door(1, false, "127.0.0.1", 9000), door(9, true, "0.0.0.0", 5353), door(2, false, "0.0.0.0", 80)];
        let rules = ["Action=Allow|Protocol=6|App=C:\\signed.exe", "Action=Allow|Protocol=17|LPort=5353|App=c:\\windows\\system32\\svchost.exe|Svc=Dnscache"];
        let ports = read(&doors, Some(&rules), &look());
        assert_eq!(short(&ports), [
            (Part::Open, "signed", vec![445]), (Part::Open, "Windows services", vec![5353]),
            (Part::Kept, "other", vec![80]), (Part::Kept, "signed", vec![445]), (Part::Here, "signed", vec![9000]),
        ]);
        let port = &ports.openers[0].ports[0];
        assert_eq!((port.addresses.len(), port.causes.len(), port.causes.first().unwrap().tied), (2, 1, true));
        assert_eq!(ports.openers[1].ports[0].services, ["DNS Client"]);
        assert!(!ports.openers[1].ports[0].causes.first().unwrap().tied, "a service shares its program with others");
    }

    #[test]
    fn without_the_rules_it_says_so() {
        let ports = read(&[door(1, false, "::", 80), door(2, false, "::1", 81)], None, &look());
        assert_eq!(short(&ports), [(Part::Unclear, "signed", vec![80]), (Part::Here, "other", vec![81])]);
        assert!(!ports.ruled && !ports.openers.iter().any(Opener::is_open_and_unsigned));
    }

    #[test]
    fn it_warns_only_when_two_signs_come_together() {
        let warns = |pid: u32, address: &str, rule: &str| read(&[door(pid, false, address, 445)], Some(&[rule]), &look()).openers.iter().any(Opener::is_open_and_unsigned);
        assert!(warns(2, "::", "Action=Allow"), "a known port doesn't make it better");
        assert!(!warns(1, "::", "Action=Allow"), "signed");
        assert!(!warns(2, "::", "Action=Block"), "kept in");
        assert!(!warns(2, "::", "Action=Allow|IF={x}"), "not clear");
        assert!(!warns(2, "127.0.0.1", "Action=Allow"), "this PC only");
        assert!(!warns(7, "::", "Action=Allow"), "it ended meanwhile, so nothing is known");
    }

    #[test]
    fn hundreds_of_ports_and_programs_that_ended_are_no_trouble() {
        let doors: Vec<_> = (0..900).map(|n| door(1, n % 2 == 0, "::", 50_000 + n)).chain((20..40).map(|pid| door(pid, false, "::", 6000 + pid as u16))).collect();
        let ports = read(&doors, None, &look());
        let count = |name: &str| ports.openers.iter().find(|opener| opener.who.name == name).unwrap().ports.len();
        assert_eq!((ports.openers.len(), count("signed"), count("Unknown program")), (2, 900, 20));
    }

    #[test]
    fn ports_used_to_connect_out_are_counted_by_app() {
        let link = |pid, local_port, port| Link { pid, local: [192, 0, 2, 1].into(), local_port, remote: [203, 0, 113, 1].into(), port };
        let mut look = look();
        look.links = vec![link(1, 1000, 443), link(1, 1001, 443), link(2, 1002, 443), link(2, 1003, 53), link(1, 445, 60_123)];
        let ports = read(&[door(1, false, "::", 445)], None, &look);
        assert_eq!(ports.used, [Used { number: 443, apps: 2 }, Used { number: 53, apps: 1 }], "the one that came in is left out");
    }
}

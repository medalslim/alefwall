//! What Windows Firewall's rules say about a port that is open on this PC. Only texts are
//! read here. Nothing is asked, and no connection is ever tried, so an answer is about
//! these rules alone.

use std::net::IpAddr;

use crate::exact::is_odd;

/// The kinds of network Windows tells apart, by their place in `Wall::kinds`.
pub const KINDS: [&str; 3] = ["Domain", "Private", "Public"];
const PUBLIC: usize = 2;
/// Windows gives ports from here on to programs that didn't ask for a certain one.
const DYNAMIC: u16 = 49_152;
const MOST_RULES: usize = 20_000;

/// Where a rule is kept. Only the first can be changed on this PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Here,
    Policy,
}

#[derive(Clone, Debug, PartialEq)]
enum Span {
    Ports(u16, u16),
    /// TCP ports that Windows hands out for this, so nobody else knows which.
    HandedOut,
    /// A word that isn't understood here.
    Unknown,
}

/// It may be a rule that is on, but nobody can tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unreadable;

/// One rule for connections that come in, and that is turned on.
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    /// Its exact name in the registry.
    pub id: String,
    pub place: Place,
    /// What Windows calls it in its own list.
    pub name: String,
    pub allow: bool,
    /// Empty for all kinds of network.
    kinds: Vec<usize>,
    tcp: Option<bool>,
    other: bool,
    ports: Vec<Span>,
    pub program: Option<String>,
    /// Its path is written in a way that only Windows can follow.
    winding: bool,
    pub service: Option<String>,
    package: Option<Option<String>>,
    local: Vec<Option<(IpAddr, IpAddr)>>,
    /// Which of the two kinds of address the other side may have. Both if it doesn't say.
    remote: Option<[bool; 2]>,
    /// It is for some devices only.
    pub limited: bool,
    /// It has a condition that isn't understood here.
    unsure: bool,
}

impl Rule {
    /// Reads a rule as Windows keeps it. None for one that is off, for going out or without
    /// ports, and an error if that can't be told.
    pub fn read(id: &str, place: Place, text: &str) -> Result<Option<Self>, Unreadable> {
        let mut parts = text.split('|');
        let mut rule = Self {
            id: id.into(), place, name: String::new(), allow: true, kinds: Vec::new(), tcp: None, other: false, ports: Vec::new(),
            program: None, winding: false, service: None, package: None, local: Vec::new(), remote: None, limited: false, unsure: false,
        };
        rule.unsure = !parts.next().is_some_and(|first| first.starts_with("v2."));
        let (mut active, mut inward, mut action) = (None, None, false);
        let (mut platform, mut or_newer) = (false, false);
        for part in parts.filter(|part| !part.is_empty()) {
            let Some((what, value)) = part.split_once('=') else {
                rule.unsure = true;
                continue;
            };
            match what {
                "Active" => active = one_of(value, "true", "false"),
                "Dir" => inward = one_of(value, "in", "out"),
                "Action" => {
                    action = true;
                    rule.allow = !value.eq_ignore_ascii_case("block");
                    // Let in only if the other side proves who it is.
                    rule.unsure |= !["block", "allow"].contains(&value.to_ascii_lowercase().as_str());
                }
                "Profile" => match KINDS.iter().position(|kind| kind.eq_ignore_ascii_case(value)) {
                    Some(kind) => rule.kinds.push(kind),
                    None => rule.unsure = true,
                },
                "Protocol" => match value {
                    "6" => rule.tcp = Some(true),
                    "17" => rule.tcp = Some(false),
                    "256" => {}
                    _ => rule.other = true,
                },
                "Name" => rule.name = value.into(),
                "App" => {
                    rule.winding = value.contains(['~', '%']) || value.contains("..") || is_odd(value);
                    rule.program = Some(value.to_lowercase());
                }
                "Svc" => rule.service = Some(value.to_lowercase()),
                "PFN" => rule.package = Some(Some(value.to_lowercase())),
                "AppPkgId" => rule.package = rule.package.or(Some(None)),
                "LA4" | "LA6" => rule.local.push(span(value)),
                "RA4" | "RA42" | "RA6" | "RA62" => {
                    rule.remote.get_or_insert_default()[usize::from(what.starts_with("RA6"))] = true;
                    rule.limited = true;
                }
                "Platform" => platform = true,
                "Platform2" => or_newer = value == "GTEQ",
                "Desc" | "EmbedCtxt" | "Edge" | "Defer" => {}
                _ if what.starts_with("ICMP") => {}
                _ if what.starts_with("LPort") => rule.ports.push(ports(value)),
                _ if what.starts_with("RPort") || what.starts_with("TTK") => rule.limited = true,
                _ => rule.unsure = true,
            }
        }
        // For one version of Windows only.
        rule.unsure |= platform && !or_newer;
        match (active, inward) {
            (Some(false), _) | (_, Some(false)) => Ok(None),
            (Some(true), Some(true)) if action => Ok(Some(rule).filter(|rule| !rule.other)),
            _ => Err(Unreadable),
        }
    }

    /// It is for this program alone, and for nothing else.
    pub fn is_tied(&self) -> bool {
        self.program.as_deref().is_some_and(|program| program != "system") && self.service.is_none() && self.package.is_none()
    }

    /// It lets others in to this program, is for it alone, and can be changed on this PC.
    pub fn lets_in_to(&self, file: &str) -> bool {
        self.allow && self.place == Place::Here && self.is_tied() && !is_odd(file) && self.program.as_ref().is_some_and(|program| self.is_for(program, &file.to_lowercase()) == Fit::Yes)
    }

    fn is_for(&self, program: &str, file: &str) -> Fit {
        if !self.winding {
            return Fit::from(file == program);
        }
        // Wherever the path leads, the file at its end keeps its name.
        let name = program.rsplit(['\\', '/']).next().unwrap_or_default();
        let sure = !name.is_empty() && !name.contains(['~', '%']) && !is_odd(name);
        if sure && file.rsplit('\\').next() != Some(name) { Fit::No } else { Fit::Maybe }
    }

    fn fits(&self, door: &Door, kind: usize, addresses: &[IpAddr]) -> Fit {
        if !self.kinds.is_empty() && !self.kinds.contains(&kind) || self.tcp.is_some_and(|tcp| tcp == door.udp) {
            return Fit::No;
        }
        let mut fit = if self.unsure { Fit::Maybe } else { Fit::Yes };
        if !self.ports.is_empty() {
            let one = |span: &Span| match *span {
                Span::Ports(from, to) if (from..=to).contains(&door.port) => Fit::Yes,
                Span::HandedOut if !door.udp && door.port >= DYNAMIC => Fit::Maybe,
                Span::Unknown => Fit::Maybe,
                _ => Fit::No,
            };
            fit = fit.min(self.ports.iter().map(one).max().unwrap_or(Fit::No));
        }
        if let Some(program) = &self.program {
            fit = fit.min(door.program.as_ref().map_or(Fit::Maybe, |file| self.is_for(program, &file.to_lowercase())));
        }
        if let Some(service) = &self.service {
            let known = door.services.iter().any(|name| name.to_lowercase() == *service);
            fit = fit.min(match door.services.len() {
                // A process of Windows' own services whose names couldn't be read.
                0 => if door.hosts { Fit::Maybe } else { Fit::No },
                _ if service == "*" => Fit::Yes,
                1 => Fit::from(known),
                // The port belongs to one of them, and Windows doesn't say to which.
                _ => if known { Fit::Maybe } else { Fit::No },
            });
        }
        if let Some(package) = &self.package {
            fit = fit.min(match (package, door.package()) {
                (_, None) => Fit::No,
                (Some(name), Some(mine)) => Fit::from(*name == mine),
                (None, Some(_)) => Fit::Maybe,
            });
        }
        // An open port at "::" can be for old addresses too.
        let both = door.address.is_ipv6() && door.address.is_unspecified();
        if !self.local.is_empty() {
            let here: Vec<_> = if door.address.is_unspecified() { addresses.iter().filter(|a| both || a.is_ipv4() == door.address.is_ipv4()).copied().collect() } else { vec![door.address] };
            let one = |span: &Option<(IpAddr, IpAddr)>| span.map_or(Fit::Maybe, |(from, to)| Fit::from(here.iter().any(|a| a.is_ipv4() == from.is_ipv4() && (from..=to).contains(a))));
            fit = fit.min(self.local.iter().map(one).max().unwrap_or(Fit::No));
        }
        if let Some([old, new]) = self.remote {
            fit = fit.min(match () {
                _ if both => if new { Fit::Yes } else { Fit::Maybe },
                _ => Fit::from(if door.address.is_ipv4() { old } else { new }),
            });
        }
        fit
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    No,
    Maybe,
    Yes,
}

impl From<bool> for Fit {
    fn from(yes: bool) -> Self {
        if yes { Self::Yes } else { Self::No }
    }
}

/// Whether a rule, as Windows keeps it, is turned on.
pub fn is_on(text: &str) -> bool {
    text.split('|').any(|part| part.eq_ignore_ascii_case("Active=TRUE"))
}

/// The same text as if it were turned on.
pub fn turned_on(text: &str) -> String {
    text.split('|').map(|part| if part.to_ascii_lowercase().starts_with("active=") { "Active=TRUE" } else { part }).collect::<Vec<_>>().join("|")
}

/// Whether both say the same, apart from being on or off.
pub fn is_same(one: &str, other: &str) -> bool {
    let parts = |text: &str| {
        let whole = turned_on(text);
        // The first part is only the kind of writing.
        let mut parts: Vec<String> = whole.split('|').skip(1).filter(|part| !part.is_empty()).map(String::from).collect();
        parts.sort_unstable();
        parts
    };
    parts(one) == parts(other)
}

/// Its protocol, ports and kinds of network in a few words.
pub fn about(text: &str) -> String {
    let all = |what: &str| text.split('|').filter_map(|part| part.split_once('=')).filter(|(name, _)| name.starts_with(what)).map(|(_, value)| value).collect::<Vec<_>>();
    let ports = all("LPort");
    let kind = match all("Protocol")[..] {
        ["6"] => "TCP",
        ["17"] => "UDP",
        _ => "all kinds",
    };
    let networks = all("Profile").join(" and ").to_lowercase();
    let ports = if ports.is_empty() { "every port".into() } else { format!("port {}", ports.join(", ")) };
    format!("{kind}, {ports}, {} networks", if networks.is_empty() { "all" } else { &networks })
}

fn one_of(value: &str, yes: &str, no: &str) -> Option<bool> {
    if value.eq_ignore_ascii_case(yes) { Some(true) } else { value.eq_ignore_ascii_case(no).then_some(false) }
}

fn ports(text: &str) -> Span {
    match text {
        "RPC-EPMap" => return Span::Ports(135, 135),
        "IPHTTPSIn" | "IPTLSIn" => return Span::Ports(443, 443),
        "RPC" => return Span::HandedOut,
        _ => {}
    }
    let (from, to) = text.split_once('-').unwrap_or((text, text));
    match (from.parse(), to.parse()) {
        (Ok(from), Ok(to)) => Span::Ports(from, to),
        _ => Span::Unknown,
    }
}

/// One address, a first and a last one, or one with a mask or its length.
fn span(text: &str) -> Option<(IpAddr, IpAddr)> {
    if let Some((from, to)) = text.split_once('-') {
        return Some((from.parse().ok()?, to.parse().ok()?));
    }
    let Some((base, mask)) = text.split_once('/') else {
        let one = text.parse().ok()?;
        return Some((one, one));
    };
    match base.parse().ok()? {
        IpAddr::V4(base) => {
            let mask = match mask.parse::<u32>() {
                Ok(bits @ 0..=32) => u32::MAX.checked_shl(32 - bits).unwrap_or(0),
                _ => mask.parse::<std::net::Ipv4Addr>().ok()?.to_bits(),
            };
            let from = base.to_bits() & mask;
            Some((IpAddr::V4(from.into()), IpAddr::V4((from | !mask).into())))
        }
        IpAddr::V6(base) => {
            let bits = mask.parse::<u32>().ok().filter(|bits| *bits <= 128)?;
            let mask = u128::MAX.checked_shl(128 - bits).unwrap_or(0);
            let from = base.to_bits() & mask;
            Some((IpAddr::V6(from.into()), IpAddr::V6((from | !mask).into())))
        }
    }
}

/// An open port, and all that is known about who opened it.
#[derive(Clone, Debug)]
pub struct Door<'a> {
    /// The whole path, or "System" for Windows itself. None if it isn't known.
    pub program: Option<&'a str>,
    /// The short names of the services in this process.
    pub services: &'a [String],
    /// It is a process that Windows' services run in.
    pub hosts: bool,
    pub udp: bool,
    pub address: IpAddr,
    pub port: u16,
}

impl Door<'_> {
    /// The family name of the Store app it belongs to, from its folder.
    fn package(&self) -> Option<String> {
        let path = self.program?.to_lowercase();
        let folder = path.split_once("\\windowsapps\\")?.1.split('\\').next()?;
        let (name, maker) = (folder.split('_').next()?, folder.rsplit('_').next()?);
        (name != maker).then(|| format!("{name}_{maker}"))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Reach {
    /// The rules let other devices in.
    Open,
    /// They couldn't be read, or give no clear answer.
    #[default]
    Unclear,
    /// They keep other devices out.
    Kept,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Why {
    /// The rules in `rules`.
    Rules,
    /// Windows Firewall is off for this kind of network.
    Off,
    /// It lets everything in that no rule stops.
    LetsAllIn,
    /// It keeps everything out, whatever the rules say.
    KeepsAllOut,
    /// No rule lets it in.
    NoRule,
    #[default]
    NotKnown,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub reach: Reach,
    pub why: Why,
    /// The places in `Wall::rules` of those that decide.
    pub rules: Vec<usize>,
    /// The kinds of network it is true for.
    pub kinds: Vec<usize>,
}

/// How Windows Firewall is set for one kind of network.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Kind {
    pub on: bool,
    pub no_exceptions: bool,
    pub lets_all_in: bool,
}

/// A network this PC is in now.
#[derive(Clone, Debug, PartialEq)]
pub struct Network {
    pub kind: usize,
    pub addresses: Vec<IpAddr>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wall {
    pub kinds: [Kind; 3],
    pub networks: Vec<Network>,
    pub rules: Vec<Rule>,
    /// There are rules that couldn't be read, and any of them could decide.
    pub unread: bool,
}

impl Wall {
    /// From the lines that the reading copy writes. None unless they are all there.
    pub fn from_lines<'a>(lines: impl IntoIterator<Item = &'a str>) -> Option<Self> {
        let (mut wall, mut kinds, mut whole) = (Self::default(), 0, false);
        for line in lines {
            let parts: Vec<_> = line.splitn(4, '\t').collect();
            match parts[..] {
                ["kind", at, set] => {
                    let set = set.as_bytes();
                    let is = |at: usize| set.get(at) == Some(&b'1');
                    *wall.kinds.get_mut(at.parse::<usize>().ok()?)? = Kind { on: is(0), no_exceptions: is(1), lets_all_in: is(2) };
                    kinds += 1;
                }
                ["network", kind, addresses] => {
                    let kind = kind.parse().ok().filter(|kind| *kind < KINDS.len())?;
                    wall.networks.push(Network { kind, addresses: addresses.split(',').filter_map(|a| a.parse().ok()).collect() });
                }
                ["rule", place, id, text] => {
                    if wall.rules.len() == MOST_RULES {
                        return None;
                    }
                    let place = if place == "here" { Place::Here } else { Place::Policy };
                    match Rule::read(id, place, text) {
                        Ok(rule) => wall.rules.extend(rule),
                        Err(Unreadable) => wall.unread = true,
                    }
                }
                ["unread"] => wall.unread = true,
                ["end"] => whole = true,
                _ => return None,
            }
        }
        (whole && kinds == KINDS.len()).then_some(wall)
    }

    pub fn answer(&self, door: &Door) -> Answer {
        // Without a network it is as Windows treats a new one.
        let none = [Network { kind: PUBLIC, addresses: vec![door.address] }];
        let networks = if self.networks.is_empty() { &none } else { &self.networks[..] };
        let there = |network: &&Network| match door.address {
            address if address.is_unspecified() => address.is_ipv6() || network.addresses.is_empty() || network.addresses.iter().any(IpAddr::is_ipv4),
            address => network.addresses.contains(&address),
        };
        let mut best = Answer::default();
        let mut found = false;
        for network in networks.iter().filter(there) {
            let one = self.in_network(door, network);
            // One network that lets it in is enough.
            if !found || one.reach < best.reach {
                best = one;
            } else if one.reach == best.reach {
                best.rules.extend(one.rules);
                best.kinds.extend(one.kinds);
            }
            found = true;
        }
        best.rules.sort_unstable();
        best.rules.dedup();
        best.kinds.sort_unstable();
        best.kinds.dedup();
        best
    }

    fn in_network(&self, door: &Door, network: &Network) -> Answer {
        let set = self.kinds[network.kind];
        let answer = |reach, why, rules| Answer { reach, why, rules, kinds: vec![network.kind] };
        if !set.on {
            return answer(Reach::Open, Why::Off, Vec::new());
        }
        if set.no_exceptions {
            return answer(Reach::Kept, Why::KeepsAllOut, Vec::new());
        }
        let find = |allow: bool, fit: Fit| -> Vec<usize> {
            let fits = |rule: &Rule| rule.allow == allow && rule.fits(door, network.kind, &network.addresses) == fit;
            self.rules.iter().enumerate().filter(|(_, rule)| fits(rule)).map(|(at, _)| at).collect()
        };
        // One that blocks wins. If it is for some devices only, others still get in.
        let blocks: Vec<_> = find(false, Fit::Yes).into_iter().filter(|at| !self.rules[*at].limited).collect();
        if !blocks.is_empty() {
            return answer(Reach::Kept, Why::Rules, blocks);
        }
        if self.unread {
            return answer(Reach::Unclear, Why::NotKnown, Vec::new());
        }
        let (maybe_blocks, allows) = (find(false, Fit::Maybe), find(true, Fit::Yes));
        let lets_in = set.lets_all_in || !allows.is_empty();
        match find(true, Fit::Maybe) {
            _ if lets_in && !maybe_blocks.is_empty() => answer(Reach::Unclear, Why::Rules, maybe_blocks),
            _ if !allows.is_empty() => answer(Reach::Open, Why::Rules, allows),
            _ if lets_in => answer(Reach::Open, Why::LetsAllIn, allows),
            maybe if !maybe.is_empty() => answer(Reach::Unclear, Why::Rules, maybe),
            _ => answer(Reach::Kept, Why::NoRule, Vec::new()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TALK: &str = "C:\\Program Files\\Talk\\talk.exe";
    const HOST: &str = "C:\\Windows\\System32\\svchost.exe";

    fn wall(rules: &[&str]) -> Wall {
        let on = Kind { on: true, ..Kind::default() };
        Wall {
            kinds: [on; 3],
            networks: vec![Network { kind: 1, addresses: ["192.168.1.5", "fe80::5"].map(|a| a.parse().unwrap()).into() }],
            rules: rules.iter().enumerate().filter_map(|(at, text)| Rule::read(&format!("r{at}"), Place::Here, &format!("v2.33|Active=TRUE|Dir=In|Name=Rule|{text}|")).unwrap()).collect(),
            unread: false,
        }
    }

    fn door(program: &str, udp: bool, port: u16) -> Door<'_> {
        Door { program: Some(program), services: &[], hosts: program == HOST, udp, address: [0; 4].into(), port }
    }

    fn reach(rules: &[&str], door: &Door) -> Reach {
        wall(rules).answer(door).reach
    }

    #[test]
    fn a_rule_is_the_same_on_or_off_and_never_with_another_word() {
        let on = "v2.33|Action=Allow|Active=TRUE|Dir=In|Protocol=17|Profile=Private|Profile=Public|LPort=80|App=C:\\a.exe|Name=A|";
        let off = on.replace("TRUE", "FALSE").replace("v2.33", "v2.34");
        assert!(is_on(on) && !is_on(&off) && is_same(on, &off) && is_on(&turned_on(&off)));
        for other in [on.replace("=80", "=81"), on.replace("a.exe", "b.exe"), on.replace("Profile=Public|", ""), on.replace("Allow", "Block"), format!("{on}RA4=192.0.2.1|")] {
            assert!(!is_same(on, &other), "{other}");
        }
        assert_eq!(about(on), "UDP, port 80, private and public networks");
        assert_eq!(about("v2.33|App=x|"), "all kinds, every port, all networks");
    }

    #[test]
    fn only_a_programs_own_rules_let_in_to_it() {
        let lets = |text: &str, place| Rule::read("r", place, &format!("v2.33|Active=TRUE|Dir=In|{text}|")).unwrap().is_some_and(|rule| rule.lets_in_to("C:\\Apps\\A.exe"));
        assert!(lets("Action=Allow|App=c:\\apps\\a.exe", Place::Here));
        assert!(!lets("Action=Allow|App=c:\\apps\\a.exe", Place::Policy));
        for text in ["Action=Block|App=c:\\apps\\a.exe", "Action=Allow", "Action=Allow|App=c:\\apps\\b.exe", "Action=Allow|App=c:\\apps\\a.exe|Svc=x", "Action=Allow|App=c:\\apps\\a.exe|PFN=x_y", "Action=Allow|App=c:\\apps\\x\\..\\a.exe", "Action=Allow|App=%x%\\a.exe"] {
            assert!(!lets(text, Place::Here), "{text}");
        }
    }

    #[test]
    fn a_rule_must_fit_in_every_way() {
        let rule = "Action=Allow|Protocol=6|Profile=Private|LPort=80|LPort=8000-8010|App=C:\\Program Files\\talk\\TALK.exe";
        assert_eq!(reach(&[rule], &door(TALK, false, 80)), Reach::Open);
        assert_eq!(reach(&[rule], &door(TALK, false, 8010)), Reach::Open);
        assert_eq!(reach(&[rule], &door(TALK, false, 8011)), Reach::Kept, "another port");
        assert_eq!(reach(&[rule], &door(TALK, true, 80)), Reach::Kept, "UDP");
        assert_eq!(reach(&[rule], &door("C:\\talk.exe", false, 80)), Reach::Kept, "another program");
        assert_eq!(reach(&[&rule.replace("Private", "Public")], &door(TALK, false, 80)), Reach::Kept, "another kind of network");
        assert_eq!(reach(&[], &door(TALK, false, 80)), Reach::Kept);
        let answer = wall(&[rule]).answer(&door(TALK, false, 80));
        assert_eq!((answer.why, answer.rules, answer.kinds), (Why::Rules, vec![0], vec![1]));
    }

    #[test]
    fn a_path_that_only_windows_can_follow_is_not_known() {
        let rule = |path: &str| format!("Action=Allow|Protocol=6|App={path}");
        for path in ["C:\\PROGRA~1\\Talk\\talk.exe", "%nobody%\\Talk\\talk.exe", "C:/Program Files/Talk/talk.exe", "C:\\Program Files\\x\\..\\Talk\\talk.exe", "C:\\Program Files\\Talk.\\talk.exe"] {
            assert_eq!(reach(&[&rule(path)], &door(TALK, false, 80)), Reach::Unclear, "{path}");
            assert_eq!(reach(&[&rule(path)], &door(HOST, false, 80)), Reach::Kept, "{path}: a file with another name");
            assert_eq!(reach(&["Action=Allow|Protocol=6", &rule(path).replace("Allow", "Block")], &door(TALK, false, 80)), Reach::Unclear, "{path}");
        }
        for path in ["C:\\Talk\\TALKTO~1.EXE", "%nobody%", "C:\\Talk\\.."] {
            assert_eq!(reach(&[&rule(path)], &door(HOST, false, 80)), Reach::Unclear, "{path}: it can be any file");
        }
    }

    #[test]
    fn a_rule_that_cannot_be_read_is_not_forgotten() {
        let read = |text: &str| Rule::read("r", Place::Here, text).map(|rule| rule.is_some());
        assert_eq!(read("v2.33|Active=true|Dir=IN|Action=allow|"), Ok(true), "capitals make no difference");
        for off in ["v2.33|Active=FALSE|Dir=In|", "v2.33|Active=TRUE|Dir=Out|Action=Block|", "v2.33|Active=TRUE|Dir=In|Action=Allow|Protocol=1|", "v2.33|Active=false|x"] {
            assert_eq!(read(off), Ok(false), "{off}");
        }
        for broken in ["", "v2.33|", "v2.33|Active=1|Dir=In|Action=Allow|", "v2.33|Active=TRUE|Dir=In|", "v2.33|Dir=In|Action=Allow|", "v2.33|Active=TRUE|Action=Allow|"] {
            assert_eq!(read(broken), Err(Unreadable), "{broken}");
        }
        let start = "kind\t0\t100\nkind\t1\t100\nkind\t2\t100\n";
        let allow = "rule\there\ta\tv2.33|Active=TRUE|Dir=In|Action=Allow|Protocol=6|\n";
        for lost in ["unread\n", "rule\there\tb\tv2.33|Active=maybe|\n"] {
            let wall = Wall::from_lines(format!("{start}{allow}{lost}end").lines()).unwrap();
            assert_eq!([false, true].map(|udp| wall.answer(&door(TALK, udp, 80)).reach), [Reach::Unclear; 2], "it could let in or keep out");
        }
        let block = allow.replace("Allow", "Block");
        assert_eq!(Wall::from_lines(format!("{start}{block}unread\nend").lines()).unwrap().answer(&door(TALK, false, 80)).reach, Reach::Kept, "one that blocks wins in any case");
    }

    #[test]
    fn a_rule_that_blocks_wins() {
        let (allow, block) = ("Action=Allow|Protocol=6|LPort=80", "Action=Block|Protocol=6");
        assert_eq!(reach(&[allow, block], &door(TALK, false, 80)), Reach::Kept);
        assert_eq!(reach(&[allow, "Action=Block|Protocol=17"], &door(TALK, false, 80)), Reach::Open);
        assert_eq!(reach(&[allow, "Action=Block|Protocol=6|RA4=10.0.0.1"], &door(TALK, false, 80)), Reach::Open, "for one device only");
        assert_eq!(reach(&[allow, "Action=Block|Protocol=6|IF={x}"], &door(TALK, false, 80)), Reach::Unclear);
        assert_eq!(reach(&["Action=Block|Protocol=6|IF={x}"], &door(TALK, false, 80)), Reach::Kept, "either way");
    }

    #[test]
    fn a_rule_for_a_port_counts_for_every_program_and_isnt_tied() {
        let wall = wall(&["Action=Allow|Protocol=17|LPort=5353", "Action=Allow|App=c:\\program files\\talk\\talk.exe"]);
        assert_eq!(wall.answer(&door("C:\\other.exe", true, 5353)).reach, Reach::Open);
        assert_eq!(wall.answer(&door(TALK, true, 5353)).rules, [0, 1]);
        assert_eq!((wall.rules[0].is_tied(), wall.rules[1].is_tied()), (false, true));
    }

    #[test]
    fn services_are_matched_by_their_short_name() {
        let rule = "Action=Allow|Protocol=6|App=C:\\Windows\\system32\\svchost.exe|Svc=TermService";
        let of = |services: &[&str]| {
            let services: Vec<_> = services.iter().map(|name| name.to_string()).collect();
            reach(&[rule], &Door { services: &services, ..door(HOST, false, 3389) })
        };
        assert_eq!(of(&["termservice"]), Reach::Open);
        assert_eq!(of(&["Dnscache"]), Reach::Kept);
        assert_eq!(of(&["Dnscache", "TermService"]), Reach::Unclear, "it isn't known whose port it is");
        assert_eq!(of(&[]), Reach::Unclear, "their names couldn't be read");
        assert_eq!(reach(&["Action=Allow|Svc=*"], &door(TALK, false, 1)), Reach::Kept);
    }

    #[test]
    fn store_apps_are_matched_by_their_family() {
        let app = "C:\\Program Files\\WindowsApps\\Maker.Talk_1.2.0.0_x64__8wekyb3d8bbwe\\Talk.exe";
        assert_eq!(reach(&["Action=Allow|PFN=Maker.Talk_8wekyb3d8bbwe|AppPkgId=S-1-15-2-1"], &door(app, false, 1)), Reach::Open);
        assert_eq!(reach(&["Action=Allow|AppPkgId=S-1-15-2-1|PFN=Maker.Other_8wekyb3d8bbwe"], &door(app, false, 1)), Reach::Kept);
        assert_eq!(reach(&["Action=Allow|AppPkgId=S-1-15-2-1"], &door(app, false, 1)), Reach::Unclear);
        assert_eq!(reach(&["Action=Allow|AppPkgId=S-1-15-2-1"], &door(TALK, false, 1)), Reach::Kept);
    }

    #[test]
    fn addresses_of_this_pc_and_of_others_count() {
        let at = |address: &str| Door { address: address.parse().unwrap(), ..door(TALK, false, 80) };
        let local = ["Action=Allow|LA4=192.168.1.0/255.255.255.0"];
        assert_eq!(reach(&local, &at("192.168.1.5")), Reach::Open);
        assert_eq!(reach(&local, &at("0.0.0.0")), Reach::Open);
        assert_eq!(reach(&["Action=Allow|LA4=10.0.0.0/8"], &at("0.0.0.0")), Reach::Kept);
        assert_eq!(reach(&["Action=Allow|LA4=192.168.1.1-192.168.1.4"], &at("0.0.0.0")), Reach::Kept);
        assert_eq!(reach(&["Action=Allow|LA6=fe80::/64"], &at("fe80::5")), Reach::Open);
        assert_eq!(reach(&["Action=Allow|LA4=somewhere"], &at("0.0.0.0")), Reach::Unclear);
        let subnet = ["Action=Allow|RA4=LocalSubnet"];
        assert_eq!(reach(&subnet, &at("0.0.0.0")), Reach::Open);
        assert_eq!(reach(&subnet, &at("fe80::5")), Reach::Kept, "it is for old addresses only");
        assert_eq!(reach(&subnet, &at("::")), Reach::Unclear);
        assert_eq!(reach(&[], &at("10.9.9.9")), Reach::Unclear, "no network has this address");
    }

    #[test]
    fn what_isnt_understood_is_unclear_and_never_a_yes() {
        for odd in ["LPort=RPC", "LPort=Ply2Disc", "New=thing", "nonsense", "Platform=2:6:1", "IFType=Wireless"] {
            assert_eq!(reach(&[&format!("Action=Allow|{odd}")], &door(TALK, odd != "LPort=RPC", 50_000)), Reach::Unclear, "{odd}");
        }
        assert_eq!(reach(&["Action=ByPass"], &door(TALK, false, 1)), Reach::Unclear);
        assert_eq!(reach(&["Action=Allow|App=c:\\a.exe"], &Door { program: None, ..door(TALK, false, 1) }), Reach::Unclear);
        assert_eq!(reach(&["Action=Allow|Platform=2:6:1|Platform2=GTEQ"], &door(TALK, false, 1)), Reach::Open);
        assert_eq!(reach(&["Action=Allow|LPort=RPC"], &door(TALK, false, 80)), Reach::Kept);
        assert_eq!(reach(&["Action=Allow|Protocol=1|ICMP4=8:*"], &door(TALK, false, 1)), Reach::Kept);
    }

    #[test]
    fn the_settings_for_each_kind_of_network_count() {
        let mut wall = wall(&["Action=Allow|Profile=Public"]);
        let talk = door(TALK, false, 1);
        assert_eq!(wall.answer(&talk).reach, Reach::Kept);
        wall.networks.push(Network { kind: 2, addresses: vec!["10.0.0.2".parse().unwrap()] });
        assert_eq!((wall.answer(&talk).reach, wall.answer(&talk).kinds), (Reach::Open, vec![2]), "one that lets it in is enough");
        wall.kinds[2].no_exceptions = true;
        assert_eq!(wall.answer(&talk).reach, Reach::Kept);
        wall.kinds[1].lets_all_in = true;
        assert_eq!(wall.answer(&talk).why, Why::LetsAllIn);
        wall.kinds[1] = Kind::default();
        assert_eq!((wall.answer(&talk).reach, wall.answer(&talk).why), (Reach::Open, Why::Off));
    }

    #[test]
    fn half_a_list_is_none() {
        let whole = "kind\t0\t100\nkind\t1\t100\nkind\t2\t110\nnetwork\t1\t192.168.1.5,fe80::1\nrule\there\tid\tv2.33|Action=Allow|Active=TRUE|Dir=In|Name=A\nrule\tpolicy\tb\tv2.33|Action=Block|Active=TRUE|Dir=In|\nend";
        let wall = Wall::from_lines(whole.lines()).unwrap();
        assert_eq!((wall.rules.len(), wall.networks[0].addresses.len(), wall.kinds[2].no_exceptions), (2, 2, true));
        assert_eq!((wall.rules[0].name.as_str(), wall.rules[1].place), ("A", Place::Policy));
        for bad in [whole.trim_end_matches("end"), &whole[14..], &whole.replace("network\t1", "network\t9"), ""] {
            assert_eq!(Wall::from_lines(bad.lines()), None);
        }
    }
}

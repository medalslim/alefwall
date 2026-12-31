//! Every connection, ready for the List view. Only made while someone looks at it, only in
//! memory, and never written down.

use alefwall_watch::flows::Unread;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    net::IpAddr,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use alefwall_core::{
    exact::{ODD, is_odd, text},
    companies::{self, Company},
    counting::Amount,
    verified::{Doubt, Signature, in_words},
};
use alefwall_service::wire::Links;
use alefwall_watch::{
    apps::{LOST, SERVICES, WINDOWS_ITSELF, hands_off, is_mullvad, key},
    flows::{Ends, Flows, Listed, MOST, State},
    vpn::Near,
};

use super::{About, Look, identity, names};
use crate::book::{Route, Vpn, World};

/// Whether the List view is on screen. Nobody asks for connections otherwise.
static LISTING: AtomicBool = AtomicBool::new(false);

pub fn listing(on: bool) {
    LISTING.store(on, Ordering::Relaxed);
}

pub fn is_listing() -> bool {
    LISTING.load(Ordering::Relaxed)
}

/// Seconds that a row stays after its connection ended.
const STAYS: f64 = 60.0;
/// Seconds between two questions about which services run in which process.
const ASK_SERVICES: f64 = 5.0;

/// The program behind a connection, shared by all its rows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Who {
    /// The app it belongs to in the other view.
    pub key: String,
    /// It is the VPN's own program.
    pub vpn: bool,
    pub name: String,
    pub icon: String,
    pub maker: String,
    pub path: String,
    pub signed: &'static str,
    /// The Windows services that share this process.
    pub services: Vec<String>,
    /// Why it can't be told what this is. Empty if it can.
    pub doubt: &'static str,
    /// The name and all else that a search looks through, in small letters.
    pub sort: String,
    pub words: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub id: u32,
    pub ends: Ends,
    pub inward: Option<bool>,
    /// The minute on this PC's clock.
    pub began: u64,
    pub seen_begin: bool,
    pub state: State,
    /// None as long as nothing counts them.
    pub amount: Option<Amount>,
    pub who: Arc<Who>,
    pub company: Option<Company>,
    /// Whether it stays in the person's own network, or in a tunnel.
    pub near: Near,
    pub route: Route,
}

const NO_OWNER: &str = "The owner of this address isn't in Alefwall's own list, and Alefwall doesn't look it up online.";
const NO_WAY: &str = "This is a private address. Nothing shows whether it's in your own network or behind a VPN.";

impl Line {
    /// Why this can't be fully identified, in full sentences. Empty if it can.
    pub fn doubts(&self) -> Vec<&'static str> {
        let no_owner = match self.near {
            Near::Unsure => NO_WAY,
            Near::Far if self.company.is_none() => NO_OWNER,
            _ => "",
        };
        [self.who.doubt, no_owner].into_iter().filter(|why| !why.is_empty()).collect()
    }

    pub fn known(&self) -> bool {
        self.who.doubt.is_empty() && match self.near { Near::Far => self.company.is_some(), near => near != Near::Unsure }
    }

    pub fn ended(&self) -> bool {
        self.state == State::Ended
    }
}

/// All connections of one look.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lines {
    pub all: Vec<Arc<Line>>,
    /// Connections that there was no room for.
    pub lost: u64,
    /// There may be more than those.
    pub crowded: bool,
    /// What of Windows' own list couldn't be read.
    pub unread: Unread,
    /// Windows dropped some events, so something may be missing.
    pub missed: bool,
    /// UDP and amounts are in it. They need the service.
    pub whole: bool,
}

struct Raw {
    id: u32,
    ends: Ends,
    inward: Option<bool>,
    began: u64,
    seen_begin: bool,
    state: State,
    amount: Amount,
    path: Option<Arc<str>>,
    ended: f64,
    /// As it was before it ended, because the ways can change afterwards.
    route: Option<(Route, Near)>,
    line: Option<Arc<Line>>,
}

/// Collects the rows, from the service or, without one, from Windows' own list.
#[derive(Default)]
pub struct Table {
    rows: BTreeMap<u32, Raw>,
    pub since: (u64, u32),
    whos: HashMap<(u32, Option<Arc<str>>), Arc<Who>>,
    services: HashMap<u32, Vec<String>>,
    asked: Option<f64>,
    own: Flows,
    lost: u64,
    crowded: bool,
    unread: Unread,
    missed: bool,
    whole: bool,
}

impl Lines {
    /// Why something may not be in here, if anything is known to be missing.
    pub fn gap(&self) -> Option<String> {
        Some(match (self.unread, self.lost) {
            (Unread::All, _) => "Windows couldn't list the connections".into(),
            (Unread::Some, _) => "Only part of the list could be read".into(),
            (_, 0) if self.crowded => "The list is full, so some are missing".into(),
            (_, 0) if self.missed => "Windows dropped some events, so a few may be missing".into(),
            (_, 0) => return None,
            (_, lost) => format!("The list is full, so {}{lost} are missing", if self.crowded { "at least " } else { "" }),
        })
    }
}

impl Table {
    /// A part of what the service has.
    pub(super) fn take(&mut self, links: Links, look: &Look) {
        (self.since, self.lost, self.whole) = (links.upto, links.lost, links.counting);
        (self.crowded, self.unread) = (links.crowded, links.unread);
        self.missed |= links.missed;
        let paths: Vec<Arc<str>> = links.paths.iter().map(|path| path.as_str().into()).collect();
        for row in links.rows {
            let path = row.path.and_then(|at| paths.get(usize::from(at)).cloned());
            let began = look.minute.saturating_sub(links.now.saturating_sub(row.began) / 60);
            self.put(Raw { id: row.id, ends: row.ends, inward: row.inward, began, seen_begin: row.seen_begin, state: row.state, amount: row.amount, path, ended: look.time, route: None, line: None });
        }
    }

    /// Without a service: what Windows lists right now. It has no UDP and no amounts.
    pub(super) fn look(&mut self, listed: &Listed, look: &Look) {
        let time = look.time as u64;
        self.own.write(time, &HashMap::new(), Some(listed));
        self.unread = Unread::of(&listed.failed);
        self.own.name(&look.paths, &HashMap::new());
        let new = |row: &&alefwall_watch::flows::Flow| (row.changed, row.id) > self.since;
        let mut rows: Vec<_> = self.own.rows().filter(new).cloned().collect();
        rows.sort_unstable_by_key(|row| (row.changed, row.id));
        (self.lost, self.whole) = (self.own.lost(), false);
        for row in rows {
            self.since = (row.changed, row.id);
            let path = row.path.map(|path| text(&path).into());
            let began = look.minute.saturating_sub(time.saturating_sub(row.began) / 60);
            self.put(Raw { id: row.id, ends: row.ends, inward: row.inward, began, seen_begin: row.seen_begin, state: row.state, amount: row.amount, path, ended: look.time, route: None, line: None });
        }
    }

    fn put(&mut self, new: Raw) {
        match self.rows.get_mut(&new.id) {
            // What stays is kept, so that the minute it began never moves.
            Some(old) if old.ends == new.ends => {
                if old.state != State::Ended {
                    old.ended = new.ended;
                }
                (old.inward, old.state, old.amount) = (new.inward, new.state, new.amount);
                old.path = new.path.or(old.path.take());
            }
            _ => _ = self.rows.insert(new.id, new),
        }
    }

    fn tidy(&mut self, look: &Look) {
        self.rows.retain(|_, row| row.state != State::Ended || look.time - row.ended <= STAYS);
        // The service has dropped as many of these to make room.
        let over = self.rows.len().saturating_sub(MOST);
        let first: Vec<_> = self.rows.values().filter(|row| row.state == State::Ended).map(|row| row.id).take(over).collect();
        first.iter().for_each(|id| _ = self.rows.remove(id));
    }

    /// How many connections to the internet each process has through the VPN and around it.
    pub(super) fn ways(&mut self, look: &Look) -> HashMap<u32, [usize; 2]> {
        self.tidy(look);
        let mut ways = HashMap::new();
        for ends in self.rows.values().filter(|row| row.state != State::Ended && look.goes_out(row.ends.local, row.ends.remote)).map(|row| &row.ends) {
            ways.entry(ends.pid).or_insert([0; 2])[usize::from(!look.tunnel.contains(&ends.local))] += 1;
        }
        ways
    }

    pub(super) fn write(&mut self, look: &Look, world: &World, about: impl Fn(&Path) -> Option<About>) -> Lines {
        self.tidy(look);
        for row in self.rows.values_mut().filter(|row| row.path.is_none() && row.state != State::Ended) {
            row.path = look.paths.get(&row.ends.pid).map(|path| text(path).into());
        }
        let host = |row: &Raw| row.path.as_ref().is_some_and(|path| key(Some(&PathBuf::from(&**path)), row.ends.pid) == SERVICES);
        let nameless = self.rows.values().any(|row| row.state != State::Ended && host(row) && !self.services.contains_key(&row.ends.pid));
        if nameless && self.asked.is_none_or(|then| look.time - then >= ASK_SERVICES) {
            self.services = names::services().into_iter().map(|(pid, all)| (pid, all.into_iter().map(|service| service.title).collect())).collect();
            self.asked = Some(look.time);
        }

        let mut places: HashMap<&str, usize> = world.apps.iter().enumerate().map(|(at, app)| (app.key.as_str(), at)).collect();
        places.extend(world.parts.iter().map(|(key, &at)| (key.as_str(), at)));
        let mut old = std::mem::take(&mut self.whos);
        let (mut whos, mut lines) = (HashMap::new(), Vec::with_capacity(self.rows.len()));
        for row in self.rows.values_mut() {
            let pid = row.ends.pid;
            let who = whos.entry((pid, row.path.clone())).or_insert_with_key(|name| {
                let before = old.remove(name);
                let path = row.path.as_deref().map(PathBuf::from);
                let key = key(path.as_ref(), pid);
                let app = places.get(key.as_str()).map(|&at| world.apps[at].name.as_str());
                // They ended with their process, but their names still hold.
                let services = match self.services.get(&pid) {
                    _ if key != SERVICES => Vec::new(),
                    None => before.as_ref().map(|who| who.services.clone()).unwrap_or_default(),
                    Some(names) => names.clone(),
                };
                let new = who(key, path.as_deref(), app, services, &about);
                before.filter(|before| **before == new).unwrap_or_else(|| Arc::new(new))
            });
            if row.state != State::Ended || row.route.is_none() {
                let near = look.near(row.ends.local, row.ends.remote);
                row.route = Some((route(&row.ends, near, who, look), near));
            }
            let (route, near) = row.route.unwrap_or((Route::Unknown, Near::Unsure));
            let line = Line {
                id: row.id,
                ends: row.ends,
                inward: row.inward,
                began: row.began,
                seen_begin: row.seen_begin,
                state: row.state,
                amount: self.whole.then_some(row.amount),
                who: who.clone(),
                company: match &row.line {
                    Some(line) => line.company,
                    None if near != Near::Far => None,
                    None => companies::of(row.ends.remote),
                },
                near,
                route,
            };
            if row.line.as_deref() != Some(&line) {
                row.line = Some(Arc::new(line));
            }
            lines.extend(row.line.clone());
        }
        self.whos = whos;
        Lines { all: lines, lost: self.lost, crowded: self.crowded, unread: self.unread, missed: self.missed, whole: self.whole }
    }

    /// Programs whose files are needed for the names.
    pub fn pids(&self) -> HashSet<u32> {
        self.rows.values().filter(|row| row.path.is_none() && row.state != State::Ended).map(|row| row.ends.pid).collect()
    }
}

pub(super) fn who(key: String, path: Option<&Path>, app: Option<&str>, services: Vec<String>, about: &impl Fn(&Path) -> Option<About>) -> Who {
    let text = path.map(text).unwrap_or_default();
    let odd = is_odd(&text);
    let about = path.map(about);
    let checking = matches!(about, Some(None));
    let about = about.flatten();
    let (name, maker, signature) = identity(&key, &text, about.as_ref(), checking, app);
    let own = !odd && path.is_some_and(hands_off);
    let doubt = match &signature {
        _ if odd => ODD,
        _ if about.as_ref().is_some_and(|about| about.doubt.is_some()) => about.as_ref().and_then(|about| about.doubt).map_or("", Doubt::words),
        _ if key == WINDOWS_ITSELF || checking || own => "",
        _ if key == LOST => "Windows didn't say which program this is. It may have ended too quickly.",
        Signature::None => "The program isn't signed, so nobody vouches for who made it.",
        Signature::Bad => "The program's signature isn't valid. The file may have been changed.",
        Signature::Unknown => "The program's file couldn't be checked.",
        Signature::Valid(_) => "",
    };
    // The real services say more than "Windows services".
    let name = match &services[..] {
        [] => name,
        [one] => one.clone(),
        [one, more @ ..] => format!("{one} and {} more", more.len()),
    };
    let signed = match () {
        _ if key == WINDOWS_ITSELF => "Part of Windows",
        _ if own => "Not checked, because game files are left alone",
        _ if checking => "Checking",
        _ => in_words(&signature),
    };
    let icon = match key.as_str() {
        WINDOWS_ITSELF | SERVICES => "Windows Update".into(),
        _ if own || odd => String::new(),
        _ => text.clone(),
    };
    let sort = name.to_lowercase();
    let words = [name.as_str(), &maker, &text, signed, &services.join(" "), if key == SERVICES { "Windows services" } else { "" }].join(" ").to_lowercase();
    let vpn = is_mullvad(&text, &signature);
    Who { key, vpn, name, icon, maker, path: text, signed, services, doubt, sort, words }
}

/// How one connection goes. Its own address tells whether the VPN carries it.
fn route(ends: &Ends, near: Near, who: &Who, look: &Look) -> Route {
    let inside = |address: &IpAddr| look.tunnel.contains(address);
    match look.status.vpn {
        _ if look.is_private(ends.local, ends.remote) => Route::Private,
        Vpn::On | Vpn::Part if inside(&ends.local) => Route::Through,
        _ if near == Near::Home => Route::Near,
        _ if near == Near::Unsure => Route::Unknown,
        Vpn::Missing | Vpn::Off => Route::Open,
        // The VPN's own packets are sent by Windows itself or by the VPN's program.
        Vpn::On | Vpn::Part if who.vpn || look.carriers.pids.contains(&ends.pid) && (ends.pid != 4 || ends.udp) => Route::Itself,
        Vpn::On | Vpn::Part if !look.tunnel.is_empty() => Route::Around,
        _ => Route::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alefwall_core::counting::Amount;
    use alefwall_service::wire::Row;
    use alefwall_watch::vpn::Home;

    fn row(id: u32, pid: u32, state: State) -> Row {
        let ends = Ends { pid, udp: false, local: [10, 64, 0, 2].into(), local_port: id as u16, remote: [142, 250, 1, 1].into(), port: 443 };
        Row { id, ends, inward: Some(false), began: 5, seen_begin: true, state, amount: Amount { down: 7, up: 1 }, path: Some(0) }
    }

    fn write(table: &mut Table, look: &Look) -> Lines {
        table.write(look, &World::default(), |_| Some(About { doubt: None, paper: None, name: Some("App".into()), signature: Signature::Valid("Maker".into()), tool: false, says: None, print: None }))
    }

    #[test]
    fn it_says_what_is_missing_and_only_if_something_is() {
        let gap = |lines: Lines| lines.gap().unwrap_or_default();
        assert_eq!(gap(Lines::default()), "");
        assert_eq!(gap(Lines { lost: 7, ..Lines::default() }), "The list is full, so 7 are missing");
        assert_eq!(gap(Lines { lost: 7, crowded: true, ..Lines::default() }), "The list is full, so at least 7 are missing");
        assert_eq!(gap(Lines { unread: Unread::Some, lost: 7, ..Lines::default() }), "Only part of the list could be read");
        assert_eq!(gap(Lines { unread: Unread::All, ..Lines::default() }), "Windows couldn't list the connections");
    }

    #[test]
    fn it_counts_what_goes_through_and_around() {
        let look = Look { home: Home::Some { addresses: vec![[192, 168, 1, 5].into()], ways: Vec::new() }, tunnel: vec![[10, 64, 0, 2].into()], ..Look::default() };
        let mut table = Table::default();
        let mut around = row(2, 8, State::Open);
        (around.ends.udp, around.ends.local) = (true, [192, 168, 1, 5].into());
        let mut near = around;
        (near.id, near.ends.remote) = (3, [192, 168, 1, 20].into());
        let ended = Row { id: 4, state: State::Ended, ..around };
        table.take(Links { rows: vec![row(1, 8, State::Open), around, near, ended, row(5, 9, State::Open)], ..Links::default() }, &look);
        assert_eq!(table.ways(&look), HashMap::from([(8, [1, 1]), (9, [1, 0])]));
    }

    /// The same tunnel leads to the internet and to the person's own devices.
    #[test]
    fn own_devices_stay_private_behind_an_exit() {
        let to = |local: [u8; 4], remote: [u8; 4], id| { let mut row = row(id, 8, State::Open); (row.ends.local, row.ends.remote) = (local.into(), remote.into()); row };
        let own = [100, 64, 0, 2];
        let rows = vec![to(own, [100, 64, 0, 9], 1), to(own, [198, 51, 100, 4], 2), to([192, 168, 1, 2], [192, 168, 1, 20], 3), to([192, 168, 1, 2], [198, 51, 100, 4], 4)];
        let look = Look { home: Home::Some { addresses: vec![[192, 168, 1, 2].into()], ways: Vec::new() }, tunnel: vec![own.into()], status: super::super::Status { vpn: Vpn::On, ..Default::default() }, ..Look::default() };
        let mut table = Table::default();
        table.take(Links { rows, counting: true, paths: vec!["C:\\a.exe".into()], ..Links::default() }, &look);
        let mut routes: Vec<_> = write(&mut table, &look).all.iter().map(|line| (line.id, line.route)).collect();
        routes.sort_by_key(|one| one.0);
        assert_eq!(routes, [(1, Route::Private), (2, Route::Through), (3, Route::Near), (4, Route::Around)]);
    }

    /// The same private address at home, behind the VPN, and where nobody can tell.
    #[test]
    fn a_private_address_is_at_home_only_if_it_leaves_there() {
        let to = |local: [u8; 4], id| { let mut row = row(id, 8, State::Open); (row.ends.local, row.ends.remote) = (local.into(), [192, 168, 20, 9].into()); row };
        let rows = vec![to([192, 168, 1, 2], 1), to([10, 64, 0, 2], 2), to([192, 168, 7, 7], 3)];
        let look = Look { home: Home::Some { addresses: vec![[192, 168, 1, 2].into()], ways: Vec::new() }, tunnel: vec![[10, 64, 0, 2].into()], status: super::super::Status { vpn: Vpn::On, ..Default::default() }, ..Look::default() };
        let mut table = Table::default();
        table.take(Links { rows, counting: true, paths: vec!["C:\\a.exe".into()], ..Links::default() }, &look);
        let told = |all: &Lines| { let mut told: Vec<_> = all.all.iter().map(|line| (line.id, line.route, crate::list::to(line), line.doubts().contains(&NO_WAY))).collect(); told.sort_by_key(|one| one.0); told };
        let want = [(1, Route::Near, "Your network".to_string(), false), (2, Route::Through, "Inside your VPN".into(), false), (3, Route::Unknown, "Can't tell".into(), true)];
        assert_eq!(told(&write(&mut table, &look)), want);
        assert_eq!(table.ways(&look)[&8], [1, 0], "home says nothing about the VPN");
        // What has ended keeps what it was, whatever changes afterwards.
        table.rows.values_mut().for_each(|row| row.state = State::Ended);
        let off = Look { home: Home::All, ..Look::default() };
        assert_eq!(told(&write(&mut table, &off)), want);
    }

    #[test]
    fn a_private_network_is_no_vpn() {
        let inside = |local: [u8; 4], remote: [u8; 4], id| { let mut row = row(id, 8, State::Open); (row.ends.local, row.ends.remote) = (local.into(), remote.into()); row };
        let rows = vec![inside([100, 64, 0, 2], [100, 64, 0, 9], 1), inside([192, 168, 1, 2], [198, 51, 100, 4], 2)];
        for (vpn, tunnel, other) in [(Vpn::Off, vec![], Route::Open), (Vpn::Missing, vec![], Route::Open), (Vpn::On, vec![[10, 64, 0, 2].into()], Route::Around), (Vpn::Unknown, vec![], Route::Unknown)] {
            let look = Look { home: Home::All, tunnel, private: vec![[100, 64, 0, 2].into()], status: super::super::Status { vpn, ..Default::default() }, ..Look::default() };
            let mut table = Table::default();
            table.take(Links { rows: rows.clone(), counting: true, paths: vec!["C:\\a.exe".into()], ..Links::default() }, &look);
            let mut routes: Vec<_> = write(&mut table, &look).all.iter().map(|line| (line.id, line.route)).collect();
            routes.sort_by_key(|one| one.0);
            assert_eq!(routes, [(1, Route::Private), (2, other)], "{vpn:?}");
            assert_eq!(table.ways(&look)[&8].iter().sum::<usize>(), 1, "it says nothing about the VPN");
        }
    }

    #[test]
    fn rows_come_change_and_go_a_minute_after_they_end() {
        let look = |time| Look { time, minute: 100, tunnel: vec![[10, 64, 0, 2].into()], status: super::super::Status { vpn: Vpn::On, ..Default::default() }, ..Look::default() };
        let links = |rows| Links { now: 65, counting: true, paths: vec!["C:\\a.exe".into()], rows, ..Links::default() };
        let mut table = Table::default();
        table.take(links(vec![row(1, 8, State::Open), row(2, 8, State::Open)]), &look(1.0));
        let first = write(&mut table, &look(1.0));
        assert_eq!((first.all.len(), first.all[0].began, first.all[0].route), (2, 99, Route::Through));
        assert!(Arc::ptr_eq(&first.all[0].who, &first.all[1].who), "said once for both");
        // The VPN goes off, and the first one ends before that is noticed.
        table.take(links(vec![row(1, 8, State::Ended)]), &look(2.0));
        let mut off = look(3.0);
        (off.status.vpn, off.tunnel) = (Vpn::Off, Vec::new());
        let second = write(&mut table, &off);
        assert!(second.all[0].ended());
        assert_eq!((second.all[0].route, second.all[1].route), (Route::Through, Route::Open), "what has ended keeps its words");
        assert_eq!(write(&mut table, &look(61.0)).all.len(), 2);
        assert_eq!(write(&mut table, &look(63.0)).all.len(), 1);
    }

    #[test]
    fn a_program_without_a_name_gets_its_own_honest_row() {
        let mut table = Table::default();
        table.take(Links { rows: vec![Row { path: None, ..row(1, 9, State::Open) }], ..Links::default() }, &Look::default());
        assert_eq!(table.pids(), [9].into());
        let lines = write(&mut table, &Look::default());
        assert_eq!(lines.all[0].who.name, "Unknown program");
        assert!(!lines.all[0].known() && lines.all[0].doubts()[0].contains("Windows didn't say"));
    }

    #[test]
    fn without_a_service_windows_own_list_is_shown() {
        let ends = row(1, 9, State::Open).ends;
        let listed = Listed { links: vec![(ends, State::Open)], ..Listed::default() };
        let mut table = Table::default();
        table.look(&listed, &Look::default());
        let lines = write(&mut table, &Look::default());
        assert_eq!((lines.all.len(), lines.all[0].amount, lines.whole), (1, None, false));
    }
}

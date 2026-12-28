//! Connects the Ports page with what `live/doors.rs` found. Only rows in view are put into words.

use std::{
    cell::RefCell,
    collections::{BTreeSet, HashSet},
    rc::Rc,
    time::Duration,
};

use alefwall_core::{
    inbound::{KINDS, Why},
    ports::{use_of, usual},
    verified::Signature,
};
use alefwall_watch::flows::Unread;
use slint::{ComponentHandle, Model, ModelRc, Timer, VecModel};

use crate::{
    LinkFact, LinkRow, MainWindow, PortNumber, PortRow, Shared,
    book::World,
    connections::Connections,
    inward::Devices,
    live::{
        doors::{self, Cause, Opener, PARTS, Part, Port, Ports},
        lines,
        notes::SharedFine,
    },
    safety::locked,
    search,
};

/// One row, from the top. Openers by their place.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Row {
    Heading(Part),
    /// Nothing in this part.
    Nothing(Part),
    App(usize),
    /// What apps connect to, which folds.
    Outward,
    NothingUsed,
    Used(usize),
}

fn heading(part: Part) -> (&'static str, &'static str) {
    match part {
        Part::Open => ("Other devices may connect", "Windows Firewall lets them in. Your VPN or another firewall may still stop them."),
        Part::Unclear => ("Open to your network", "It isn't known whether Windows Firewall lets other devices in."),
        Part::Kept => ("Kept in by Windows Firewall", "Open, but Windows Firewall keeps other devices out."),
        Part::Here => ("Only this PC", "Nothing outside this PC can reach these."),
    }
}

const OUTWARD: &str = "What your apps connect to right now";
const LOWEST: f32 = 40.0;
/// One line of numbers, and one of small text.
const LINE: f32 = 28.0;
const SMALL: f32 = 18.0;
/// From here on Windows picks the number, another one each time.
const PICKED: u16 = 49_152;

/// Names a port for good: the part, the app, and TCP or UDP with the number.
type Name = (Part, String, bool, u16);

/// What a slot shows. The numbers are compared here, because a list inside a row can't be.
#[derive(Clone, Default, PartialEq)]
struct Shown {
    row: PortRow,
    numbers: Vec<PortNumber>,
}

pub struct Page {
    ports: Ports,
    rows: Vec<Row>,
    /// Where each row begins, and where the last one ends.
    tops: Vec<f32>,
    slots: Rc<VecModel<PortRow>>,
    shown: Vec<Shown>,
    /// Which row each slot has, while nothing but the place in the list changes.
    placed: Vec<Option<usize>>,
    facts: Rc<VecModel<LinkFact>>,
    /// Apps whose numbers are all shown.
    unfolded: HashSet<(Part, String)>,
    outward: bool,
    /// How many numbers fit in a line, and whether they are below the name.
    fit: usize,
    narrow: bool,
    fine: SharedFine,
    devices: Rc<Devices>,
    /// What the details are about. It stays there after the port is closed.
    open: Option<(Name, Opener, Port)>,
}

type Mine = Rc<RefCell<Page>>;

impl Page {
    pub fn new(window: &MainWindow, fine: SharedFine, devices: Rc<Devices>) -> Mine {
        let (slots, facts) = (Rc::<VecModel<_>>::default(), Rc::<VecModel<_>>::default());
        window.set_port_rows(ModelRc::from(slots.clone()));
        window.set_port_facts(ModelRc::from(facts.clone()));
        Rc::new(RefCell::new(Self {
            ports: Ports::default(), rows: Vec::new(), tops: Vec::new(), slots, shown: Vec::new(), placed: Vec::new(), facts, unfolded: HashSet::new(),
            outward: false, fit: 0, narrow: false, fine, devices, open: None,
        }))
    }

    /// Forgets the words of its rows while another page is on screen. What they say stays, so
    /// the page is there at once when someone comes back.
    pub fn leave(&mut self) {
        self.slots.clear();
        (self.shown, self.placed) = Default::default();
    }

    pub fn show(&mut self, window: &MainWindow, world: &World) {
        let new = world.ports.as_ref().is_some_and(|ports| **ports != self.ports);
        if let Some(ports) = world.ports.as_ref().filter(|_| new) {
            self.ports = Ports::clone(ports);
            // What needs a look comes first.
            let fine = locked(&self.fine);
            self.ports.openers.sort_by_key(|opener| (opener.part, !warns(&fine, opener)));
        }
        window.set_ports_ready(world.ports.is_some());
        self.arrange(window);
        self.write(window);
        self.details(window, world);
    }

    fn arrange(&mut self, window: &MainWindow) {
        (self.fit, self.narrow) = (window.get_ports_fit().max(2) as usize, window.get_ports_narrow());
        let mut rows = Vec::new();
        for part in PARTS {
            let mut apps = self.ports.openers.iter().enumerate().filter(|(_, opener)| opener.part == part).map(|(at, _)| Row::App(at)).peekable();
            match part {
                // Without the rules there is one part for all of them.
                Part::Open | Part::Kept if !self.ports.ruled => continue,
                Part::Unclear if apps.peek().is_none() && self.ports.ruled => continue,
                _ => rows.push(Row::Heading(part)),
            }
            if apps.peek().is_none() {
                rows.push(Row::Nothing(part));
            }
            rows.extend(apps);
        }
        rows.push(Row::Outward);
        if self.outward && self.ports.used.is_empty() {
            rows.push(Row::NothingUsed);
        }
        rows.extend((0..self.ports.used.len()).filter(|_| self.outward).map(Row::Used));
        self.tops = vec![0.0];
        for row in &rows {
            self.tops.push(self.tops[self.tops.len() - 1] + self.height(*row));
        }
        self.rows = rows;
    }

    fn height(&self, row: Row) -> f32 {
        match row {
            Row::Heading(_) => 72.0,
            Row::Outward => 64.0,
            Row::App(at) => {
                let opener = &self.ports.openers[at];
                let lines = self.numbers(opener).last().map_or(1, |last| last.line + 1);
                let left = 40.0 + if self.warns(opener) { SMALL } else { 0.0 };
                let right = lines as f32 * LINE + SMALL;
                16.0 + if self.narrow { left + right } else { left.max(right) }
            }
            _ => LOWEST,
        }
    }

    fn warns(&self, opener: &Opener) -> bool {
        warns(&locked(&self.fine), opener)
    }

    /// The numbers of one app with "TCP" and "UDP" before them, all on one line until
    /// someone wants to see the rest.
    fn numbers(&self, opener: &Opener) -> Vec<PortNumber> {
        let all = self.unfolded.contains(&(opener.part, opener.who.key.clone()));
        let mut cells: Vec<PortNumber> = Vec::new();
        let mut last = None;
        for (at, port) in opener.ports.iter().enumerate() {
            let kind = kind(port.udp);
            if last != Some(port.udp) {
                cells.push(PortNumber { kind: 0, text: kind.into(), at: -1, ..PortNumber::default() });
                last = Some(port.udp);
            }
            cells.push(PortNumber {
                kind: 1,
                text: port.number.to_string().into(),
                label: format!("{kind} port {}, {}", port.number, known(port).unwrap_or(NOT_LISTED)).into(),
                at: at as i32,
                chosen: self.is_open(opener, port),
                ..PortNumber::default()
            });
        }
        if cells.len() > self.fit {
            let more = |text: String, label: &str| PortNumber { kind: 2, text: text.into(), label: label.into(), at: -1, ..PortNumber::default() };
            if all {
                cells.push(more("Less".into(), "Show fewer ports"));
            } else {
                // Two places, because the words are longer than a number.
                cells.truncate(self.fit.saturating_sub(2).max(2));
                if cells.last().is_some_and(|cell| cell.kind == 0) {
                    cells.pop();
                }
                let shown = cells.iter().filter(|cell| cell.kind == 1).count();
                cells.push(more(format!("{} more", opener.ports.len() - shown), "Show all ports"));
            }
        }
        let mut picks = 0;
        for (at, cell) in cells.iter_mut().enumerate() {
            (cell.line, cell.column) = ((at / self.fit) as i32, (at % self.fit) as i32);
            cell.pick = if cell.kind == 0 { -1 } else { picks };
            picks += i32::from(cell.kind != 0);
        }
        cells
    }

    /// Fills the rows in view. A row stays in its slot while it is there, and one that is
    /// the same as before isn't written again.
    fn write(&mut self, window: &MainWindow) {
        self.placed.clear();
        self.scroll(window);
    }

    /// Puts only those rows into words that have come into view.
    fn scroll(&mut self, window: &MainWindow) {
        window.set_ports_height(self.tops.last().copied().unwrap_or(0.0));
        window.set_ports_count(self.rows.len() as i32);
        let count = (window.get_ports_seen() / LOWEST).ceil().max(0.0) as usize + 4;
        let none = Shown { row: PortRow { index: -1, ..PortRow::default() }, numbers: Vec::new() };
        if self.shown.len() != count {
            self.shown = vec![none.clone(); count];
            self.slots.set_vec(vec![none.row.clone(); count]);
            self.placed.clear();
        }
        self.placed.resize(count, None);
        let first = self.tops.partition_point(|top| *top <= -window.get_ports_scrolled()).saturating_sub(2);
        for index in first..first + count {
            if self.placed[index % count].replace(index) == Some(index) {
                continue;
            }
            let new = self.rows.get(index).map_or_else(|| none.clone(), |row| self.words(index, *row));
            let slot = index % count;
            if self.shown[slot] != new {
                let row = PortRow { numbers: ModelRc::new(VecModel::from(new.numbers.clone())), ..new.row.clone() };
                self.slots.set_row_data(slot, row);
                self.shown[slot] = new;
            }
        }
    }

    fn words(&self, index: usize, row: Row) -> Shown {
        let mut words = PortRow { index: index as i32, y: self.tops[index], height: self.tops[index + 1] - self.tops[index], ..PortRow::default() };
        let mut numbers = Vec::new();
        match row {
            Row::Heading(part) => {
                let (name, note) = heading(part);
                let note = if self.ports.unread[0] == Unread::Some { "Only part of the list could be read." } else { note };
                (words.kind, words.name, words.note) = (0, name.into(), note.into());
                words.spoken = format!("{name}. {note}").into();
            }
            Row::Nothing(_) | Row::NothingUsed => {
                let say = match (self.ports.unread[usize::from(row == Row::NothingUsed)], row) {
                    (Unread::Nothing, _) => "None right now",
                    (Unread::Some, _) => "None found",
                    (Unread::All, Row::NothingUsed) => "Windows couldn't list the connections",
                    (Unread::All, _) => "Windows couldn't list the ports",
                };
                (words.kind, words.name, words.spoken) = (3, say.into(), say.into());
            }
            Row::App(at) => {
                let opener = &self.ports.openers[at];
                words.kind = 1;
                (words.icon, words.name, words.note) = (opener.who.icon.as_str().into(), opener.who.name.as_str().into(), opener.who.maker.as_str().into());
                words.usual = uses(opener).into();
                if self.warns(opener) {
                    words.why = WARNING.into();
                }
                numbers = self.numbers(opener);
                words.picks = numbers.last().map_or(0, |last| last.pick + 1);
                let count = opener.ports.len();
                let ports = if count == 1 { "1 port".into() } else { format!("{count} ports") };
                words.spoken = format!("{}, {}. {ports}, {}. {}", words.name, words.note, words.usual, words.why).trim_end().into();
            }
            Row::Outward => {
                (words.kind, words.name, words.folds, words.unfolded) = (5, OUTWARD.into(), true, self.outward);
                words.spoken = OUTWARD.into();
            }
            Row::Used(at) => {
                let used = &self.ports.used[at];
                words.kind = 4;
                (words.port, words.usual) = (used.number.to_string().into(), first_big(usual(used.number).unwrap_or(NOT_LISTED)).into());
                words.note = if used.apps == 1 { "1 app".into() } else { format!("{} apps", used.apps).into() };
                words.spoken = format!("Port {}, {}, {}", used.number, words.usual, words.note).into();
            }
        }
        Shown { row: words, numbers }
    }

    fn is_open(&self, opener: &Opener, port: &Port) -> bool {
        self.open.as_ref().is_some_and(|((part, key, udp, number), ..)| (*part, key, *udp, *number) == (opener.part, &opener.who.key, port.udp, port.number))
    }

    /// `pick` counts the things to press in a row, and below 0 it is the row itself.
    fn choose(&mut self, index: usize, pick: i32) {
        let at = match self.rows.get(index) {
            Some(Row::Outward) => {
                self.outward = !self.outward;
                return;
            }
            Some(Row::App(at)) => *at,
            _ => return,
        };
        let opener = &self.ports.openers[at];
        let numbers = self.numbers(opener);
        let Some(cell) = numbers.iter().find(|cell| cell.pick == pick.max(0)) else { return };
        if cell.kind == 2 {
            let name = (opener.part, opener.who.key.clone());
            if !self.unfolded.remove(&name) {
                self.unfolded.insert(name);
            }
            return;
        }
        let port = opener.ports[cell.at as usize].clone();
        self.open = if self.is_open(opener, &port) { None } else { Some(((opener.part, opener.who.key.clone(), port.udp, port.number), opener.clone(), port)) };
    }

    fn details(&mut self, window: &MainWindow, world: &World) {
        window.set_port_open(self.open.is_some());
        let Some(((part, key, udp, number), ..)) = &self.open else { return };
        // The newest that is known about it. When a rule changed, it is in another part.
        let same = |opener: &&Opener| opener.who.key == *key && opener.ports.iter().any(|port| (port.udp, port.number) == (*udp, *number));
        let openers = &self.ports.openers;
        let now = openers.iter().find(|opener| opener.part == *part && same(opener)).or_else(|| openers.iter().find(|opener| same(opener) && (opener.part == Part::Here) == (*part == Part::Here)));
        let now = now.and_then(|opener| Some((opener.clone(), opener.ports.iter().find(|port| (port.udp, port.number) == (*udp, *number))?.clone())));
        let closed = now.is_none() && self.ports.unread[0] == Unread::Nothing;
        if let Some((opener, port)) = now {
            self.open = Some(((opener.part, key.clone(), *udp, *number), opener, port));
        }
        let Some((_, opener, port)) = &self.open else { return };
        window.set_port_link(LinkRow { icon: opener.who.icon.as_str().into(), app: opener.who.name.as_str().into(), ..LinkRow::default() });
        window.set_port_maker(opener.who.maker.as_str().into());
        window.set_port_doubt(opener.who.doubt.into());
        window.set_port_warns(self.warns(opener));
        window.set_port_known(opener.is_open_and_unsigned() && locked(&self.fine).covers(&opener.who.key, print(opener), &marks(opener)));
        window.set_port_can_know(!print(opener).is_empty());
        window.set_port_title(format!("{} port {}", kind(port.udp), port.number).into());
        window.set_port_use(first_big(known(port).unwrap_or(NOT_LISTED)).into());
        window.set_port_reach(reach(opener.part, port).into());
        let (offer, note) = self.devices.offer(opener, port, self.ports.unread[1]);
        window.set_port_offer(offer as i32);
        window.set_port_offer_note(note.into());
        window.set_port_has_app(world.app(&opener.who.key).is_some());
        let facts: Vec<_> = facts(opener, port, closed).into_iter().skip(2).map(|(name, value)| LinkFact { name: name.into(), value: value.into() }).collect();
        if !facts.iter().cloned().eq(self.facts.iter()) {
            self.facts.set_vec(facts);
        }
    }

    /// The program that the details are about.
    pub fn file(&self) -> Option<alefwall_rules::File> {
        alefwall_rules::File::new(&self.open.as_ref()?.1.who.path)
    }

    /// "I know this app" for the one in the details, or not any more.
    fn know(&mut self, yes: bool) {
        let Some((_, opener, _)) = &self.open else { return };
        locked(&self.fine).set(&opener.who.key, print(opener), &marks(opener), yes);
    }
}

const NOT_LISTED: &str = "not in our list";
const WARNING: &str = "No signature, and other devices may connect to it.";

fn warns(fine: &crate::live::notes::Fine, opener: &Opener) -> bool {
    opener.is_open_and_unsigned() && !fine.covers(&opener.who.key, print(opener), &marks(opener))
}

fn print(opener: &Opener) -> &str {
    opener.print.as_deref().unwrap_or_default()
}

/// The open ports of an app, as they are kept with "I know this app". Those that Windows
/// picks are another number each time, so they count as one.
fn marks(opener: &Opener) -> BTreeSet<String> {
    let mark = |port: &Port| {
        let kind = if port.udp { "u" } else { "t" };
        if port.number >= PICKED { format!("{kind}+") } else { format!("{kind}{}", port.number) }
    };
    opener.ports.iter().map(mark).collect()
}

fn kind(udp: bool) -> &'static str {
    if udp { "UDP" } else { "TCP" }
}

fn known(port: &Port) -> Option<&'static str> {
    use_of(port.number, port.udp)
}

fn first_big(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

/// What the ports of an app are known for, each use once.
fn uses(opener: &Opener) -> String {
    let mut uses: Vec<_> = Vec::new();
    for one in opener.ports.iter().filter_map(known) {
        if !uses.contains(&one) {
            uses.push(one);
        }
    }
    first_big(&if uses.is_empty() { NOT_LISTED.into() } else { uses.join(", ") })
}

/// Who can reach it, in a sentence or two. Never more than the rules say.
fn reach(part: Part, port: &Port) -> String {
    let kinds = || {
        let kinds: Vec<_> = port.kinds.iter().map(|at| KINDS[*at].to_lowercase()).collect();
        format!("{} networks", kinds.join(" and "))
    };
    match (part, port.why) {
        (Part::Here, _) => "Nothing outside this PC can reach it.".into(),
        (Part::Open, Why::Off) => format!("Windows Firewall is off for {}, so it stops nobody.", kinds()),
        (Part::Open, Why::LetsAllIn) => format!("Windows Firewall lets everything in on {}.", kinds()),
        (Part::Open, _) if port.causes.iter().all(|cause| cause.limited) => format!("Windows Firewall lets some devices in on {}, for example those in your own network.", kinds()),
        (Part::Open, _) => format!("Windows Firewall lets other devices in on {}.", kinds()),
        (Part::Kept, Why::KeepsAllOut) => format!("Windows Firewall keeps everything out on {}.", kinds()),
        (Part::Kept, Why::Rules) => "A rule of Windows Firewall blocks other devices.".into(),
        (Part::Kept, _) => "No rule of Windows Firewall lets other devices in.".into(),
        (Part::Unclear, Why::Rules) => "A rule of Windows Firewall may count for this port, but that isn't certain.".into(),
        (Part::Unclear, _) => "Windows Firewall's rules couldn't be read for this port.".into(),
    }
}

/// "Its name", and for whom it counts.
fn rule(cause: &Cause) -> String {
    let name = if cause.name.is_empty() { "A rule without a name" } else { &cause.name };
    format!("{name} ({})", if cause.tied { "for this app only" } else { "counts for other apps too" })
}

/// All that is known about one open port.
fn facts(opener: &Opener, port: &Port, closed: bool) -> Vec<(&'static str, String)> {
    let who = &opener.who;
    let list = |mut all: Vec<String>| {
        all.dedup();
        all.join(", ")
    };
    let address = |address: &std::net::IpAddr| if address.is_unspecified() { "Every address of this PC".into() } else { address.to_string() };
    let mut facts = vec![
        ("Program", who.name.clone()),
        ("Publisher", who.maker.clone()),
        ("Port", format!("{} {}", kind(port.udp), port.number)),
    ];
    if !port.causes.is_empty() {
        let name = match opener.part {
            Part::Open => "Let in by",
            Part::Kept => "Blocked by",
            _ => "Unclear rule",
        };
        facts.push((name, port.causes.iter().map(rule).collect::<Vec<_>>().join("\n")));
    }
    facts.extend([
        ("Listens at", list(port.addresses.iter().map(address).collect())),
        ("Signature", who.signed.into()),
        ("File", if who.path.is_empty() { "Not known".into() } else { who.path.clone() }),
        ("Process number", list(port.pids.iter().map(u32::to_string).collect())),
    ]);
    if !port.services.is_empty() {
        facts.push(("Windows services", port.services.join(", ")));
    }
    if port.udp {
        facts.push(("Good to know", "Windows doesn't say whether an open UDP port is in use".into()));
    }
    if closed {
        facts.push(("State", "Closed since".into()));
    }
    facts
}

/// Answers the clicks. `refresh` brings the whole window up to date.
pub fn answer(window: &MainWindow, mine: &Mine, connections: &Rc<RefCell<Connections>>, traffic: &Shared, refresh: impl Fn() + Clone + 'static) {
    let (weak, page) = (window.as_weak(), mine.clone());
    window.on_see_ports(move || {
        if let Some(window) = weak.upgrade() {
            let mut page = page.borrow_mut();
            if (page.fit, page.narrow) != (window.get_ports_fit().max(2) as usize, window.get_ports_narrow()) {
                page.arrange(&window);
                page.placed.clear();
            }
            page.scroll(&window);
        }
    });
    let (page, again) = (mine.clone(), refresh.clone());
    window.on_choose_port(move |index, pick| {
        page.borrow_mut().choose(usize::try_from(index).unwrap_or(usize::MAX), pick);
        again();
    });
    let (page, again) = (mine.clone(), refresh.clone());
    window.on_close_port(move || {
        page.borrow_mut().open = None;
        again();
    });
    let (page, again) = (mine.clone(), refresh.clone());
    window.on_know_port(move |yes| {
        page.borrow_mut().know(yes);
        again();
    });
    let (weak, page) = (window.as_weak(), mine.clone());
    window.on_search_port(move || {
        // Only offered for a file without a valid signature, so there is no maker to add.
        let file = page.borrow().open.as_ref().map(|(_, opener, _)| opener.who.path.clone()).unwrap_or_default();
        let words = search::words(file.rsplit('\\').next().unwrap_or_default(), &Signature::None);
        if let Some(window) = weak.upgrade() {
            window.invoke_search_words(words.into());
        }
    });
    let (weak, page, connections) = (window.as_weak(), mine.clone(), connections.clone());
    window.on_copy_port(move || {
        let (Some(window), page) = (weak.upgrade(), page.borrow()) else { return };
        if let Some((_, opener, port)) = &page.open {
            let facts = facts(opener, port, false);
            connections.borrow().copy(&window, crate::list::text(facts.iter().map(|(name, value)| (*name, value.as_str()))));
        }
    });
    let (weak, page, seen) = (window.as_weak(), mine.clone(), traffic.clone());
    window.on_show_app_of_port(move || {
        let Some(window) = weak.upgrade() else { return };
        let key = page.borrow().open.as_ref().map(|((_, key, ..), ..)| key.clone());
        if let Some(at) = key.and_then(|key| seen.borrow().world().app(&key)) {
            window.set_view(0);
            window.set_query("".into());
            window.invoke_show_list(false);
            window.set_open(at as i32);
            window.invoke_refresh();
        }
    });
    let (weak, seen) = (window.as_weak(), traffic.clone());
    window.on_read_ports(move |on| {
        // Connections are only listed while they are on screen, too.
        if let Some(window) = weak.upgrade() {
            lines::listing(window.get_view() == 0 && window.get_listing());
        }
        if doors::is_reading() == on {
            return;
        }
        doors::reading(on);
        refresh();
        for wait in if on { &[60, 200, 500, 1000][..] } else { &[] } {
            // They are asked for now, and shown as soon as they are there.
            seen.borrow().hurry();
            let (seen, weak) = (seen.clone(), weak.clone());
            Timer::single_shot(Duration::from_millis(*wait), move || {
                seen.borrow_mut().listen();
                if let Some(window) = weak.upgrade() {
                    window.invoke_refresh();
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::lines::Who;

    fn opener(ports: &[(u16, bool)]) -> Opener {
        let who = Who { key: "a".into(), signed: "Not signed", ..Who::default() };
        Opener { used: false, part: Part::Open, who, ports: ports.iter().map(|&(number, udp)| Port { number, udp, ..Port::default() }).collect(), print: Some("f".repeat(64)) }
    }

    #[test]
    fn a_known_app_is_quiet_until_it_opens_a_new_port() {
        let mut fine = crate::live::notes::Fine::default();
        let app = opener(&[(80, false), (50_001, true)]);
        assert!(warns(&fine, &app));
        fine.set("a", print(&app), &marks(&app), true);
        assert!(!warns(&fine, &app));
        assert!(!warns(&fine, &opener(&[(80, false), (61_000, true)])), "Windows picked another one");
        assert!(warns(&fine, &opener(&[(80, false), (81, false)])));
        assert!(warns(&fine, &opener(&[(80, true)])), "UDP is another door");
        assert!(warns(&fine, &Opener { print: Some("e".repeat(64)), ..app.clone() }), "the file changed");
        assert!(warns(&fine, &Opener { print: None, ..app.clone() }));
        assert!(!warns(&fine, &Opener { part: Part::Kept, print: None, ..app }));
    }

    #[test]
    fn uses_are_named_once_and_never_guessed() {
        assert_eq!(uses(&opener(&[(8700, true), (8701, true), (8800, true)])), "Dante audio control");
        assert_eq!(uses(&opener(&[(4710, false), (1, false)])), "Often used by Universal Audio mixer");
        assert_eq!(uses(&opener(&[(4711, false)])), "Not in our list");
    }

    #[test]
    fn the_words_never_say_more_than_the_rules() {
        let port = Port { kinds: [1].into(), causes: [Cause { id: "x".into(), name: "Rule".into(), tied: false, limited: true, fixed: false }].into(), why: Why::Rules, ..Port::default() };
        assert!(reach(Part::Open, &port).contains("some devices in on private networks"));
        assert!(reach(Part::Unclear, &port).contains("isn't certain"));
        let app = Opener { ports: vec![port.clone()], ..opener(&[]) };
        assert!(facts(&app, &port, false).contains(&("Let in by", "Rule (counts for other apps too)".into())));
        for part in PARTS {
            assert!(!format!("{:?} {}", heading(part), reach(part, &port)).to_lowercase().contains("test"));
        }
    }
}

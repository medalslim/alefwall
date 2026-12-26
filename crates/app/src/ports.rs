//! Connects the Ports page with what `live/doors.rs` found. Only rows in view are put into words.

use alefwall_watch::flows::Unread;
use std::{cell::RefCell, collections::HashSet, rc::Rc, time::Duration};

use alefwall_core::ports::usual;
use slint::{ComponentHandle, Model, ModelRc, Timer, VecModel};

use crate::{
    LinkFact, LinkRow, MainWindow, PortRow, Shared,
    book::World,
    connections::Connections,
    live::{
        doors::{self, Opener, Port, Ports},
        lines,
    },
};

/// One row, from the top. Openers and ports by their place.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Row {
    Heading(usize),
    /// Nothing in this part.
    Nothing(usize),
    /// An app, or with one port only that port.
    App { here: bool, at: usize },
    Port { here: bool, at: usize, port: usize },
    Used(usize),
}

impl Row {
    fn height(self) -> f32 {
        match self {
            Self::Heading(0) => 58.0,
            Self::Heading(_) => 78.0,
            Self::App { .. } => 52.0,
            Self::Port { .. } | Self::Used(_) | Self::Nothing(_) => 40.0,
        }
    }
}

const HEADINGS: [(&str, &str); 3] = [
    ("Open to your network", "Other devices at home may reach these. Not tested from the internet."),
    ("Open to this PC only", "Nothing outside this PC can reach these."),
    ("Used to connect out", "What your apps connect to right now."),
];
const LOWEST: f32 = 40.0;

/// Names a port for good: the side, the app and the number.
type Name = (bool, String, u16);

pub struct Page {
    ports: Ports,
    rows: Vec<Row>,
    /// Where each row begins, and where the last one ends.
    tops: Vec<f32>,
    slots: Rc<VecModel<PortRow>>,
    facts: Rc<VecModel<LinkFact>>,
    /// Apps whose ports are all shown.
    unfolded: HashSet<(bool, String)>,
    /// What the details are about. It stays there after the port is closed.
    open: Option<(Name, Opener, Port)>,
}

type Mine = Rc<RefCell<Page>>;

impl Page {
    pub fn new(window: &MainWindow) -> Mine {
        let (slots, facts) = (Rc::<VecModel<_>>::default(), Rc::<VecModel<_>>::default());
        window.set_port_rows(ModelRc::from(slots.clone()));
        window.set_port_facts(ModelRc::from(facts.clone()));
        Rc::new(RefCell::new(Self { ports: Ports::default(), rows: Vec::new(), tops: Vec::new(), slots, facts, unfolded: HashSet::new(), open: None }))
    }

    pub fn show(&mut self, window: &MainWindow, world: &World) {
        if let Some(ports) = &world.ports && **ports != self.ports {
            self.ports = Ports::clone(ports);
        }
        window.set_ports_ready(world.ports.is_some());
        self.arrange();
        self.write(window);
        self.details(window, world);
    }

    fn side(&self, here: bool) -> &[Opener] {
        if here { &self.ports.here } else { &self.ports.network }
    }

    /// What couldn't be read for this part of the page.
    fn unread(&self, part: usize) -> Unread {
        self.ports.unread[usize::from(part == 2)]
    }

    fn arrange(&mut self) {
        let mut rows = Vec::new();
        for here in [false, true] {
            rows.push(Row::Heading(usize::from(here)));
            let side = self.side(here);
            if side.is_empty() {
                rows.push(Row::Nothing(usize::from(here)));
            }
            for (at, opener) in side.iter().enumerate() {
                rows.push(Row::App { here, at });
                if opener.ports.len() > 1 && self.unfolded.contains(&(here, opener.who.key.clone())) {
                    rows.extend((0..opener.ports.len()).map(|port| Row::Port { here, at, port }));
                }
            }
        }
        rows.push(Row::Heading(2));
        if self.ports.used.is_empty() {
            rows.push(Row::Nothing(2));
        }
        rows.extend((0..self.ports.used.len()).map(Row::Used));
        self.tops = vec![0.0];
        for row in &rows {
            self.tops.push(self.tops[self.tops.len() - 1] + row.height());
        }
        self.rows = rows;
    }

    /// Fills the rows in view. A row stays in its slot while it is there.
    fn write(&self, window: &MainWindow) {
        window.set_ports_height(self.tops.last().copied().unwrap_or(0.0));
        window.set_ports_count(self.rows.len() as i32);
        let count = (window.get_ports_seen() / LOWEST).ceil().max(0.0) as usize + 4;
        let none = PortRow { index: -1, ..PortRow::default() };
        while self.slots.row_count() < count {
            self.slots.push(none.clone());
        }
        while self.slots.row_count() > count {
            self.slots.remove(self.slots.row_count() - 1);
        }
        let first = self.tops.partition_point(|top| *top <= -window.get_ports_scrolled()).saturating_sub(2);
        for index in first..first + count {
            let row = self.rows.get(index).map_or_else(|| none.clone(), |row| self.words(index, *row));
            let slot = index % count;
            if self.slots.row_data(slot).as_ref() != Some(&row) {
                self.slots.set_row_data(slot, row);
            }
        }
    }

    fn words(&self, index: usize, row: Row) -> PortRow {
        let mut words = PortRow { index: index as i32, y: self.tops[index], height: row.height(), ..PortRow::default() };
        match row {
            Row::Heading(at) => {
                let note = if self.unread(at) == Unread::Some { "Only part of the list could be read." } else { HEADINGS[at].1 };
                (words.kind, words.name, words.note) = (0, HEADINGS[at].0.into(), note.into());
                words.spoken = format!("{}. {note}", HEADINGS[at].0).into();
            }
            Row::Nothing(at) => {
                let say = match (self.unread(at), at) {
                    (Unread::Nothing, _) => "None right now",
                    (Unread::Some, _) => "None found",
                    (Unread::All, 2) => "Windows couldn't list the connections",
                    (Unread::All, _) => "Windows couldn't list the ports",
                };
                (words.kind, words.name, words.spoken) = (3, say.into(), say.into());
            }
            Row::App { here, at } => {
                let opener = &self.side(here)[at];
                words.kind = 1;
                (words.icon, words.name, words.note) = (opener.who.icon.as_str().into(), opener.who.name.as_str().into(), opener.who.maker.as_str().into());
                match &opener.ports[..] {
                    [port] => {
                        (words.port, words.usual) = (port.number.to_string().into(), use_of(port.number).into());
                        words.chosen = self.is_open(here, opener, port);
                    }
                    ports => {
                        words.many = true;
                        words.usual = format!("{} ports", ports.len()).into();
                        words.unfolded = self.unfolded.contains(&(here, opener.who.key.clone()));
                    }
                }
                if opener.look {
                    words.why = "Its maker is unknown and its port is unusual.".into();
                }
                words.spoken = format!("{}, {}, {} {}. {}", words.name, words.note, if words.many { "" } else { "port" }, format!("{} {}", words.port, words.usual).trim(), words.why).into();
            }
            Row::Port { here, at, port } => {
                let opener = &self.side(here)[at];
                let port = &opener.ports[port];
                words.kind = 2;
                (words.port, words.usual) = (port.number.to_string().into(), use_of(port.number).into());
                (words.warn, words.chosen) = (port.look, self.is_open(here, opener, port));
                words.spoken = format!("Port {}, {}", port.number, words.usual).into();
            }
            Row::Used(at) => {
                let used = &self.ports.used[at];
                words.kind = 4;
                (words.port, words.usual) = (used.number.to_string().into(), use_of(used.number).into());
                words.note = if used.apps == 1 { "1 app".into() } else { format!("{} apps", used.apps).into() };
                words.spoken = format!("Port {}, {}, {}", used.number, words.usual, words.note).into();
            }
        }
        words
    }

    fn is_open(&self, here: bool, opener: &Opener, port: &Port) -> bool {
        self.open.as_ref().is_some_and(|((side, key, number), ..)| (*side, key, *number) == (here, &opener.who.key, port.number))
    }

    fn choose(&mut self, index: usize) {
        let (here, at, port) = match self.rows.get(index) {
            Some(&Row::App { here, at }) if self.side(here)[at].ports.len() > 1 => {
                let name = (here, self.side(here)[at].who.key.clone());
                if !self.unfolded.remove(&name) {
                    self.unfolded.insert(name);
                }
                return;
            }
            Some(&Row::App { here, at }) => (here, at, 0),
            Some(&Row::Port { here, at, port }) => (here, at, port),
            _ => return,
        };
        let opener = self.side(here)[at].clone();
        let port = opener.ports[port].clone();
        self.open = if self.is_open(here, &opener, &port) { None } else { Some(((here, opener.who.key.clone(), port.number), opener, port)) };
    }

    fn details(&mut self, window: &MainWindow, world: &World) {
        window.set_port_open(self.open.is_some());
        let Some(((here, key, number), ..)) = &self.open else { return };
        // The newest that is known about it.
        let now = self.side(*here).iter().find(|opener| opener.who.key == *key);
        let now = now.and_then(|opener| Some((opener.clone(), opener.ports.iter().find(|port| port.number == *number)?.clone())));
        let (name, closed) = ((*here, key.clone(), *number), now.is_none() && self.unread(0) == Unread::Nothing);
        if let Some((opener, port)) = now {
            self.open = Some((name, opener, port));
        }
        let Some(((here, ..), opener, port)) = &self.open else { return };
        window.set_port_link(LinkRow { icon: opener.who.icon.as_str().into(), app: opener.who.name.as_str().into(), ..LinkRow::default() });
        window.set_port_maker(opener.who.maker.as_str().into());
        window.set_port_doubt(opener.who.doubt.into());
        window.set_port_has_app(world.app(&opener.who.key).is_some());
        let facts = facts(*here, opener, port, closed);
        let facts: Vec<_> = facts.into_iter().skip(2).map(|(name, value)| LinkFact { name: name.into(), value: value.into() }).collect();
        if !facts.iter().cloned().eq(self.facts.iter()) {
            self.facts.set_vec(facts);
        }
    }
}

fn use_of(port: u16) -> &'static str {
    usual(port).unwrap_or("No usual use")
}

/// All that is known about one open port.
fn facts(here: bool, opener: &Opener, port: &Port, closed: bool) -> Vec<(&'static str, String)> {
    let who = &opener.who;
    let list = |mut all: Vec<String>| {
        all.dedup();
        all.join(", ")
    };
    let address = |address: &std::net::IpAddr| if address.is_unspecified() { "Every address of this PC".into() } else { address.to_string() };
    let mut facts = vec![
        ("Program", who.name.clone()),
        ("Publisher", who.maker.clone()),
        ("Port", port.number.to_string()),
        ("Usual use", use_of(port.number).into()),
        ("Open to", if here { "This PC only" } else { "Your network" }.into()),
        ("Listens at", list(port.addresses.iter().map(address).collect())),
        ("Type", match (port.tcp, port.udp) { (true, true) => "TCP and UDP", (_, true) => "UDP", _ => "TCP" }.into()),
        ("Signature", who.signed.into()),
        ("File", if who.path.is_empty() { "Not known".into() } else { who.path.clone() }),
        ("Process number", list(port.pids.iter().map(u32::to_string).collect())),
    ];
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
            page.borrow().write(&window);
        }
    });
    let (page, again) = (mine.clone(), refresh.clone());
    window.on_choose_port(move |index| {
        page.borrow_mut().choose(usize::try_from(index).unwrap_or(usize::MAX));
        again();
    });
    let (page, again) = (mine.clone(), refresh.clone());
    window.on_close_port(move || {
        page.borrow_mut().open = None;
        again();
    });
    let (weak, page, connections) = (window.as_weak(), mine.clone(), connections.clone());
    window.on_copy_port(move || {
        let (Some(window), page) = (weak.upgrade(), page.borrow()) else { return };
        if let Some(((here, ..), opener, port)) = &page.open {
            let facts = facts(*here, opener, port, false);
            connections.borrow().copy(&window, crate::list::text(facts.iter().map(|(name, value)| (*name, value.as_str()))));
        }
    });
    let (weak, page, seen) = (window.as_weak(), mine.clone(), traffic.clone());
    window.on_show_app_of_port(move || {
        let Some(window) = weak.upgrade() else { return };
        let key = page.borrow().open.as_ref().map(|((_, key, _), ..)| key.clone());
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
        for wait in if on { &[60, 200, 500][..] } else { &[] } {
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

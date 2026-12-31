//! The List view: which connections are shown, in which order, and in what words. Only the
//! rows in view are put into words.

use std::{cell::RefCell, cmp::Ordering, collections::HashMap, fmt::Write, rc::Rc, sync::Arc};

use alefwall_core::ports;
use alefwall_watch::{flows::{self, State}, vpn::Near};

use crate::{
    book::Route,
    live::{land, lines::{Line, Lines}},
};

/// The height of a row.
pub const ROW: f32 = 28.0;
/// Rows that the list can grow to while the pointer is over it.
const MOST_HELD: usize = flows::MOST;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Column {
    Way,
    #[default]
    App,
    To,
    Address,
    Port,
    Kind,
    Vpn,
    Down,
    Up,
    Began,
    State,
}

impl Column {
    /// As in the headings of main.slint, from the left.
    pub const ALL: [Self; 11] = [Self::Way, Self::App, Self::To, Self::Address, Self::Port, Self::Kind, Self::Vpn, Self::Down, Self::Up, Self::Began, Self::State];

    /// The first click on a number shows the largest first.
    fn begins_down(self) -> bool {
        matches!(self, Self::Down | Self::Up | Self::Began)
    }
}

/// What stands in one place of the list.
#[derive(Clone)]
pub enum Place {
    Line(Arc<Line>),
    /// The heading of the rows below it, and how many these are.
    Heading(&'static str, usize),
}

impl Place {
    pub fn line(&self) -> Option<&Arc<Line>> {
        match self {
            Self::Line(line) => Some(line),
            Self::Heading(..) => None,
        }
    }

    pub fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Line(a), Self::Line(b)) => Arc::ptr_eq(a, b),
            (Self::Heading(a, many), Self::Heading(b, more)) => (a, many) == (b, more),
            _ => false,
        }
    }
}

const ENDED: &str = "Just ended";
const NEW: &str = "New";

#[derive(Default)]
pub struct List {
    lines: Arc<Lines>,
    shown: Vec<Arc<Line>>,
    /// Before which of those a heading stands, from the top.
    headings: Vec<(usize, &'static str)>,
    pub sort: Column,
    pub down: bool,
    query: Vec<String>,
    unknown_only: bool,
    /// The pointer is over the list, so nothing moves.
    paused: bool,
}

impl List {
    /// The places in the list, headings included.
    pub fn count(&self) -> usize {
        self.shown.len() + self.headings.len()
    }

    pub fn place(&self, at: usize) -> Option<Place> {
        let mut above = 0;
        for (nth, &(line, name)) in self.headings.iter().enumerate() {
            if at == line + nth {
                let end = self.headings.get(nth + 1).map_or(self.shown.len(), |next| next.0);
                return Some(Place::Heading(name, end - line));
            }
            above += usize::from(at > line + nth);
        }
        self.shown.get(at - above).cloned().map(Place::Line)
    }

    /// Where the headings stand, or -1.
    pub fn headings(&self) -> [i32; 2] {
        [0, 1].map(|nth| self.headings.get(nth).map_or(-1, |heading| (heading.0 + nth) as i32))
    }

    /// How many are open, and how many of these can't be fully identified.
    pub fn counts(&self) -> (usize, usize) {
        let open = self.lines.all.iter().filter(|line| !line.ended());
        open.fold((0, 0), |(all, unknown), line| (all + 1, unknown + usize::from(!line.known())))
    }

    pub fn lines(&self) -> &Lines {
        &self.lines
    }

    pub fn find(&self, id: u32) -> Option<&Arc<Line>> {
        self.lines.all.iter().find(|line| line.id == id)
    }

    /// Takes in new data. While paused, rows change in place, new ones come at the end, and
    /// none goes away.
    pub fn take(&mut self, lines: &Arc<Lines>) {
        if Arc::ptr_eq(&self.lines, lines) {
            return;
        }
        self.lines = lines.clone();
        if !self.paused {
            return self.arrange();
        }
        let mut new: HashMap<u32, &Arc<Line>> = lines.all.iter().map(|line| (line.id, line)).collect();
        for row in &mut self.shown {
            if let Some(line) = new.remove(&row.id) {
                *row = line.clone();
            }
        }
        let mut text = String::new();
        let mut new: Vec<_> = new.into_values().filter(|line| wanted(line, self.unknown_only, &self.query, &mut text)).cloned().collect();
        new.sort_unstable_by_key(|line| line.id);
        // The rest comes when the pointer leaves. Taking rows away would move the others.
        new.truncate(MOST_HELD.saturating_sub(self.shown.len()));
        // They haven't ended, so they don't belong to the rows above them.
        if !new.is_empty() && self.headings.last().is_some_and(|last| last.1 == ENDED) {
            self.headings.push((self.shown.len(), NEW));
        }
        self.shown.extend(new);
    }

    pub fn search(&mut self, query: &str, unknown_only: bool) {
        let query: Vec<_> = query.to_lowercase().split_whitespace().map(String::from).collect();
        if (&query, unknown_only) != (&self.query, self.unknown_only) {
            (self.query, self.unknown_only) = (query, unknown_only);
            self.arrange();
        }
    }

    /// A second click on the same column turns the order round.
    pub fn sort_by(&mut self, column: Column) {
        self.down = if self.sort == column { !self.down } else { column.begins_down() };
        self.sort = column;
        self.arrange();
    }

    pub fn pause(&mut self, paused: bool) {
        if self.paused && !paused {
            self.paused = false;
            self.arrange();
        }
        self.paused = paused;
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    fn arrange(&mut self) {
        let mut text = String::new();
        self.shown = self.lines.all.iter().filter(|line| wanted(line, self.unknown_only, &self.query, &mut text)).cloned().collect();
        let (by, down) = (self.sort, self.down);
        self.shown.sort_unstable_by(|a, b| {
            let order = compare(by, a, b);
            // The rest of the order stays the same, so that rows never trade places by chance.
            let order = (if down { order.reverse() } else { order }).then_with(|| a.who.sort.cmp(&b.who.sort)).then(a.id.cmp(&b.id));
            a.ended().cmp(&b.ended()).then(order)
        });
        let open = self.shown.partition_point(|line| !line.ended());
        self.headings = if open < self.shown.len() { vec![(open, ENDED)] } else { Vec::new() };
    }
}

fn compare(by: Column, a: &Line, b: &Line) -> Ordering {
    let bytes = |line: &Line, down: bool| line.amount.map(|amount| if down { amount.down } else { amount.up });
    // Names before those without one.
    let company = |line: &Line| (line.company.is_none(), line.company);
    match by {
        Column::Way => a.inward.cmp(&b.inward),
        Column::App => a.who.sort.cmp(&b.who.sort),
        Column::To => (a.near, company(a)).cmp(&(b.near, company(b))),
        Column::Address => a.ends.remote.cmp(&b.ends.remote),
        Column::Port => a.ends.port.cmp(&b.ends.port),
        Column::Kind => a.ends.udp.cmp(&b.ends.udp),
        Column::Vpn => vpn(a).cmp(vpn(b)),
        Column::Down => bytes(a, true).cmp(&bytes(b, true)),
        Column::Up => bytes(a, false).cmp(&bytes(b, false)),
        Column::Began => (a.began, a.id).cmp(&(b.began, b.id)),
        Column::State => a.state.cmp(&b.state),
    }
}

fn wanted(line: &Line, unknown_only: bool, query: &[String], text: &mut String) -> bool {
    if unknown_only && line.known() {
        return false;
    }
    if query.is_empty() {
        return true;
    }
    text.clear();
    let ends = &line.ends;
    let _ = write!(text, "{} {} {} {} {} ", ends.remote, ends.port, ends.local, ends.local_port, ends.pid);
    for part in [&usual(ends.port), way(line), kind(line), vpn(line), state(line)] {
        // These hold no letters that change in length.
        text.extend(part.chars().map(|c| c.to_ascii_lowercase()));
        text.push(' ');
    }
    if let Some(company) = line.company {
        text.extend(company.name.chars().flat_map(char::to_lowercase));
        text.push(' ');
        text.push_str(&country(company.land).1);
    }
    query.iter().all(|word| line.who.words.contains(word) || text.contains(word))
}

type Names = HashMap<&'static str, (Rc<str>, Rc<str>)>;

/// A country in the language of Windows, and in small letters. Each is asked for once.
fn country(code: Option<&'static str>) -> (Rc<str>, Rc<str>) {
    thread_local! { static KNOWN: RefCell<Names> = RefCell::default(); }
    let Some(code) = code else { return ("".into(), "".into()) };
    KNOWN.with_borrow_mut(|known| {
        let name = || {
            let name = land(code);
            (name.as_str().into(), name.to_lowercase().into())
        };
        known.entry(code).or_insert_with(name).clone()
    })
}

/// "secure web", or nothing.
pub fn usual(port: u16) -> &'static str {
    ports::usual(port).unwrap_or_default()
}

pub fn way(line: &Line) -> &'static str {
    match line.inward {
        Some(true) => "Incoming",
        Some(false) => "Outgoing",
        None => "Not known",
    }
}

pub fn kind(line: &Line) -> &'static str {
    if line.ends.udp { "UDP" } else { "TCP" }
}

pub fn vpn(line: &Line) -> &'static str {
    match line.route {
        Route::Open => "No VPN",
        Route::Through if line.ended() => "Was through VPN",
        Route::Around if line.ended() => "Was around the VPN",
        route => route.words(),
    }
}

pub fn state(line: &Line) -> &'static str {
    match line.state {
        State::Connecting => "Connecting",
        State::Open => "Open",
        State::Closing => "Closing",
        State::Ended => "Ended",
    }
}

/// "Google, United States"
pub fn to(line: &Line) -> String {
    match line.company {
        _ if line.near != Near::Far => crate::live::whose(line.near).into(),
        None => "Owner not known".into(),
        Some(company) => match &*country(company.land).0 {
            "" => company.name.into(),
            land => format!("{}, {land}", company.name),
        },
    }
}

/// "443 secure web"
pub fn port(line: &Line) -> String {
    format!("{} {}", line.ends.port, usual(line.ends.port)).trim_end().into()
}

pub fn bytes(line: &Line, down: bool) -> String {
    match line.amount {
        None => "–".into(),
        Some(amount) => match if down { amount.down } else { amount.up } {
            0 => "0".into(),
            bytes @ ..1000 => format!("{bytes} B"),
            bytes => crate::sample::amount(bytes as f64 / 1000.0, 1),
        },
    }
}

/// The time on the clock, or how many days ago.
pub fn began(line: &Line, now: u64) -> String {
    match now / 1440 - (line.began / 1440).min(now / 1440) {
        0 => format!("{:02}:{:02}", line.began / 60 % 24, line.began % 60),
        1 => "Yesterday".into(),
        days => format!("{days} days ago"),
    }
}

/// All that is known, one fact in each line. Shown in the details and copied as it is.
pub fn facts(line: &Line, now: u64) -> Vec<(&'static str, String)> {
    let (who, ends) = (&line.who, &line.ends);
    let or = |text: &str, other: &str| if text.is_empty() { other.to_string() } else { text.to_string() };
    let mut facts = vec![
        ("Program", who.name.clone()),
        ("Publisher", who.maker.clone()),
        ("Signature", who.signed.into()),
        ("File", or(&who.path, "Not known")),
        ("Process number", ends.pid.to_string()),
    ];
    if !who.services.is_empty() {
        facts.push(("Windows services", who.services.join(", ")));
    }
    let port_use = match usual(ends.port) {
        usual if usual.is_empty() => format!("{}, usual use not known", ends.port),
        usual => format!("{}, usually {usual}", ends.port),
    };
    let from = if line.seen_begin { "" } else { ", or earlier" };
    facts.extend([
        ("Direction", way(line).into()),
        ("Company", to(line)),
        ("Address", ends.remote.to_string()),
        ("Port", port_use),
        ("This PC's end", format!("{} port {}", ends.local, ends.local_port)),
        ("Type", kind(line).into()),
        ("VPN", vpn(line).into()),
        ("Data down", bytes(line, true)),
        ("Data up", bytes(line, false)),
        ("Started", began(line, now) + from),
        ("State", state(line).into()),
    ]);
    facts.extend(line.doubts().into_iter().map(|why| ("Not identified", why.into())));
    facts
}

/// Facts as text for the clipboard. A name can hold anything, so each stays on its line.
pub fn text<'a>(facts: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let line = |(name, value): (&str, &str)| format!("{name}: {}\r\n", value.replace(char::is_control, " "));
    facts.into_iter().map(line).collect()
}

/// What a screen reader says for a row.
pub fn spoken(line: &Line, now: u64) -> String {
    let amount = if line.amount.is_some() { format!(", {} down, {} up", bytes(line, true), bytes(line, false)) } else { String::new() };
    let doubt = if line.known() { "" } else { ". Not identified" };
    format!("{}, {}, {}, {}, port {}, {}, {}{amount}, {}, started {}{doubt}", line.who.name, way(line), to(line), line.ends.remote, port(line), kind(line), vpn(line), state(line), began(line, now))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::{self, lines::Who};
    use alefwall_core::{companies::Company, counting::Amount};
    use alefwall_watch::flows::Ends;

    fn line(id: u32, app: &str, port: u16) -> Line {
        let who = Who { key: app.into(), name: app.into(), sort: app.to_lowercase(), words: app.to_lowercase(), signed: "Verified", ..Who::default() };
        Line {
            id,
            ends: Ends { pid: id, udp: false, local: [192, 0, 2, 1].into(), local_port: 5000, remote: [203, 0, 113, id as u8].into(), port },
            inward: Some(false),
            began: 1440 * 30 + 605,
            seen_begin: true,
            state: State::Open,
            amount: Some(Amount { down: 1_000 * u64::from(id), up: 5 }),
            who: Arc::new(who),
            company: Some(Company { name: "Example Networks", land: Some("DE") }),
            near: Near::Far,
            route: Route::Through,
        }
    }

    fn lines(all: &[Line]) -> Arc<Lines> {
        Arc::new(Lines { all: all.iter().cloned().map(Arc::new).collect(), whole: true, ..Lines::default() })
    }

    fn ids(list: &List) -> Vec<u32> {
        list.shown.iter().map(|line| line.id).collect()
    }

    /// The numbers of the rows, and the headings between them.
    fn seen(list: &List) -> Vec<String> {
        let all: Vec<_> = (0..).map_while(|at| list.place(at)).collect();
        assert_eq!(all.len(), list.count());
        let headings = all.iter().enumerate().filter(|(_, place)| place.line().is_none()).map(|(at, _)| at as i32);
        assert_eq!(headings.chain([-1, -1]).take(2).collect::<Vec<_>>(), list.headings());
        all.iter().map(|place| match place { Place::Line(line) => line.id.to_string(), Place::Heading(name, many) => format!("{name} {many}") }).collect()
    }

    #[test]
    fn what_has_ended_stands_below_the_rest() {
        let ended = |id, app| Line { state: State::Ended, ..line(id, app, 443) };
        let mut list = List::default();
        list.take(&lines(&[ended(1, "a"), line(2, "b", 443), ended(3, "c"), line(4, "d", 443)]));
        assert_eq!(seen(&list), ["2", "4", "Just ended 2", "1", "3"]);
        for column in Column::ALL {
            for _ in 0..2 {
                list.sort_by(column);
                assert!(list.shown[..2].iter().all(|line| !line.ended()), "{column:?}");
            }
        }
        list.sort_by(Column::Down);
        assert_eq!(seen(&list), ["4", "2", "Just ended 2", "3", "1"], "in the same order");
        // While someone points at it, new ones get a heading of their own.
        list.pause(true);
        list.take(&lines(&[line(2, "b", 443), ended(4, "d"), line(5, "e", 443)]));
        assert_eq!(seen(&list), ["4", "2", "Just ended 2", "3", "1", "New 1", "5"]);
        list.take(&lines(&[line(2, "b", 443), line(5, "e", 443), line(6, "f", 443)]));
        assert_eq!(seen(&list), ["4", "2", "Just ended 2", "3", "1", "New 2", "5", "6"]);
        list.pause(false);
        assert_eq!(seen(&list), ["6", "5", "2"]);
        list.take(&lines(&[ended(1, "a")]));
        assert_eq!(seen(&list), ["Just ended 1", "1"]);
        assert_eq!(list.counts().0, 0);
        let said = spoken(&list.shown[0], 0);
        assert!(["Was through VPN", "Ended", "started"].iter().all(|word| said.contains(word)));
    }

    #[test]
    fn every_column_sorts_and_a_second_click_turns_it_round() {
        let mut list = List::default();
        list.take(&lines(&[line(3, "beta", 80), line(1, "Alpha", 443), line(2, "gamma", 53)]));
        assert_eq!(ids(&list), [1, 3, 2]);
        list.sort_by(Column::App);
        assert_eq!(ids(&list), [2, 3, 1]);
        list.sort_by(Column::Down);
        assert_eq!(ids(&list), [3, 2, 1], "the largest first");
        list.sort_by(Column::Port);
        assert_eq!(ids(&list), [2, 3, 1]);
        for column in Column::ALL {
            list.sort_by(column);
            assert_eq!(list.shown.len(), 3);
        }
    }

    #[test]
    fn nothing_moves_or_goes_while_someone_points_at_it() {
        let mut list = List::default();
        list.take(&lines(&[line(1, "b", 1), line(2, "c", 1)]));
        list.pause(true);
        let ended = Line { state: State::Ended, ..line(2, "c", 1) };
        list.take(&lines(&[ended, line(4, "a", 1), line(3, "a", 1)]));
        assert_eq!(ids(&list), [1, 2, 3, 4]);
        assert!(list.shown[1].ended(), "but it does show what happened");
        list.pause(false);
        assert_eq!(ids(&list), [3, 4, 2]);
        // Not without end, and what was there stays.
        list.pause(true);
        for turn in 1..=2 {
            let many: Vec<_> = (0..MOST_HELD as u32).map(|n| line(turn * 100_000 + n, "a", 1)).collect();
            list.take(&lines(&many));
        }
        assert_eq!((list.shown.len(), &ids(&list)[..3]), (MOST_HELD, &[3, 4, 2][..]));
        list.pause(false);
        assert!(list.shown.iter().all(|line| line.id >= 200_000));
    }

    #[test]
    fn search_works_on_every_column() {
        let mut list = List::default();
        let udp = Line { ends: Ends { udp: true, ..line(2, "x", 53).ends }, route: Route::Around, state: State::Closing, ..line(2, "Other", 53) };
        list.take(&lines(&[line(1, "Player", 443), udp]));
        for (query, want) in [("play", 1), ("203.0.113.1", 1), ("443", 1), ("secure WEB", 1), ("udp", 2), ("around", 2), ("closing", 2), ("other example", 2), ("site names", 2)] {
            list.search(query, false);
            assert_eq!(ids(&list), [want], "{query}");
        }
        list.search("example networks", false);
        assert_eq!(ids(&list).len(), 2);
        list.search("nobody", false);
        assert!(ids(&list).is_empty());
    }

    #[test]
    fn what_is_not_identified_is_counted_found_and_explained() {
        let mut list = List::default();
        let near = Line { company: None, near: Near::Home, ..line(1, "Printer", 9100) };
        let far = Line { company: None, ..line(2, "Known", 443) };
        let ended = Line { state: State::Ended, ..far.clone() };
        list.take(&lines(&[near, far, Line { id: 3, ..ended }]));
        assert_eq!(list.counts(), (2, 1));
        list.search("", true);
        assert_eq!(ids(&list), [2, 3]);
        let facts = facts(&list.shown[0], 0);
        assert!(facts.iter().any(|(name, why)| *name == "Not identified" && why.contains("owner")));
    }

    #[test]
    fn copied_text_has_one_fact_in_each_line() {
        let mut one = line(1, "App", 443);
        Arc::make_mut(&mut one.who).name = "Two\r\nlines".into();
        let facts = facts(&one, one.began + 10);
        let text = text(facts.iter().map(|(name, value)| (*name, value.as_str())));
        assert_eq!(text.lines().count(), facts.len());
        assert!(text.starts_with("Program: Two  lines\r\n") && text.contains("Port: 443, usually secure web\r\n") && text.contains("Started: 10:05\r\n"), "{text}");
    }

    #[test]
    fn the_made_up_window_has_every_kind_of_row() {
        let world = live::pretend(crate::book::Vpn::On, true);
        let mut list = List::default();
        list.take(world.lines.as_ref().unwrap());
        let find = |name: &str| list.shown.iter().find(|line| line.who.name.contains(name)).unwrap_or_else(|| panic!("{name}")).clone();
        assert_eq!((vpn(&find("Steam")), vpn(&find("League"))), ("Through VPN", "Around the VPN"));
        assert_eq!(vpn(&find("Spooler")), "Own network");
        assert_eq!(find("setup_helper").doubts().len(), 2, "no signature, and nobody we know");
        assert!(find("League").known(), "game files are left alone, which is no doubt");
        assert!(list.counts().1 > 0);
    }
}

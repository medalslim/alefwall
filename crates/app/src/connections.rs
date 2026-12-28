//! Connects the List view with what `list.rs` arranges.

use alefwall_watch::flows::Unread;
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc, time::Duration};

use alefwall_watch::kept::local_minute;
use slint::{ComponentHandle, Model, ModelRc, Timer, TimerMode, VecModel};

use crate::{
    LinkFact, LinkRow, MainWindow, Shared, Theme,
    book::{App, Route, State, World},
    list::{self, Column, List, Place, ROW},
    live::lines::{self, Line},
    report, visible,
};

pub struct Connections {
    list: List,
    slots: Rc<VecModel<LinkRow>>,
    facts: Rc<VecModel<LinkFact>>,
    /// What each slot was written from.
    written: RefCell<Vec<Option<Written>>>,
    /// What the details are about. It stays there after its row is gone.
    open: Option<Arc<Line>>,
    /// Takes the message away after a while.
    fade: Timer,
}

/// Where in the list, what stands there, and the minute.
type Written = (usize, Place, u64);
type Mine = Rc<RefCell<Connections>>;

impl Connections {
    pub fn new(window: &MainWindow) -> Mine {
        let (slots, facts) = (Rc::<VecModel<_>>::default(), Rc::<VecModel<_>>::default());
        window.set_links(ModelRc::from(slots.clone()));
        window.set_link_facts(ModelRc::from(facts.clone()));
        Rc::new(RefCell::new(Self { list: List::default(), slots, facts, written: RefCell::default(), open: None, fade: Timer::default() }))
    }

    /// Forgets the words of its rows while something else is on screen.
    pub fn leave(&self) {
        self.slots.clear();
        *self.written.borrow_mut() = Vec::new();
    }

    /// Brings the view up to date.
    pub fn show(&mut self, window: &MainWindow, world: &World) {
        let Some(lines) = &world.lines else {
            window.set_headline("Connections".into());
            window.set_subline("Looking at your PC".into());
            window.set_link_empty("".into());
            return;
        };
        self.list.take(lines);
        self.list.search(&window.get_query(), window.get_unknown_only());
        let (open, unknown) = self.list.counts();
        window.set_unknown_count(unknown as i32);
        window.set_headline(if open == 1 { "1 connection".into() } else { format!("{open} connections") }.into());
        window.set_link_empty(match () {
            _ if !window.get_query().trim().is_empty() => "Nothing matches.",
            _ if window.get_unknown_only() => "Everything is identified.",
            _ => match self.list.lines().unread {
                Unread::Nothing => "No connections right now.",
                Unread::Some => "None found. Only part of the list could be read.",
                Unread::All => "Windows couldn't list the connections.",
            },
        }.into());
        self.rows(window);
        self.words(window);
        self.details(window, world);
    }

    /// The line under the headline.
    fn words(&self, window: &MainWindow) {
        let lines = self.list.lines();
        let unknown = window.get_unknown_count();
        let line = match () {
            _ if self.list.paused() => format!("{unknown} not identified. The order waits while you point at the list"),
            _ if let Some(gap) = lines.gap() => format!("{unknown} not identified. {gap}"),
            _ if !lines.whole => format!("{unknown} not identified. UDP and data need the Alefwall service"),
            _ => format!("{unknown} not identified"),
        };
        window.set_subline(line.into());
    }

    /// Puts the rows in view into words. A row stays in the same slot while it is in view, so
    /// that scrolling changes only what comes in.
    fn rows(&self, window: &MainWindow) {
        window.set_link_count(self.list.count() as i32);
        let [first, second] = self.list.headings();
        window.set_link_heading(first);
        window.set_link_heading_2(second);
        let count = (window.get_link_seen() / ROW).ceil().max(0.0) as usize + 4;
        while self.slots.row_count() < count {
            self.slots.push(LinkRow { index: -1, id: -1, ..LinkRow::default() });
        }
        while self.slots.row_count() > count {
            self.slots.remove(self.slots.row_count() - 1);
        }
        let first = ((-window.get_link_scrolled() / ROW).floor().max(0.0) as usize).saturating_sub(2);
        let (theme, now) = (window.global::<Theme>(), local_minute());
        let mut written = self.written.borrow_mut();
        written.resize(count, None);
        for index in first..first + count {
            let was = &mut written[index % count];
            let place = self.list.place(index);
            let same = was.as_ref().zip(place.as_ref()).is_some_and(|(was, place)| was.0 == index && was.1.same(place) && was.2 == now);
            if same {
                continue;
            }
            let row = match &place {
                Some(Place::Line(line)) => row(line, index, now, &theme),
                Some(Place::Heading(name, many)) => LinkRow {
                    index: index as i32,
                    id: -1,
                    heading: format!("{name}  {many}").into(),
                    spoken: format!("{name}, {many}").into(),
                    ..LinkRow::default()
                },
                None => LinkRow { index: -1, id: -1, ..LinkRow::default() },
            };
            *was = place.map(|place| (index, place, now));
            let slot = index % count;
            if self.slots.row_data(slot).as_ref() != Some(&row) {
                self.slots.set_row_data(slot, row);
            }
        }
    }

    fn details(&mut self, window: &MainWindow, world: &World) {
        let id = window.get_link_open();
        if id < 0 {
            self.open = None;
            return;
        }
        if let Some(line) = self.list.find(id as u32) {
            self.open = Some(line.clone());
        }
        let Some(line) = &self.open else { return window.set_link_open(-1) };
        window.set_link(row(line, 0, local_minute(), &window.global::<Theme>()));
        window.set_link_maker(line.who.maker.as_str().into());
        window.set_link_doubt(line.doubts().join("\n").into());
        window.set_link_has_app(world.app(&line.who.key).is_some());
        let facts = list::facts(line, local_minute()).into_iter().filter(|(name, _)| !matches!(*name, "Program" | "Publisher" | "Not identified"));
        let facts: Vec<_> = facts.map(|(name, value)| LinkFact { name: name.into(), value: value.into() }).collect();
        for (at, fact) in facts.iter().enumerate() {
            match self.facts.row_data(at) {
                Some(old) if old == *fact => {}
                Some(_) => self.facts.set_row_data(at, fact.clone()),
                None => self.facts.push(fact.clone()),
            }
        }
        while self.facts.row_count() > facts.len() {
            self.facts.remove(self.facts.row_count() - 1);
        }
    }

    /// Copies text and says so for a moment.
    pub fn copy(&self, window: &MainWindow, text: String) {
        #[cfg(not(feature = "trial"))]
        window.invoke_put_on_clipboard(text.into());
        // The real clipboard belongs to the person, also during tests.
        #[cfg(feature = "trial")]
        crate::trial::copied(text);
        self.say(window, "Details copied");
    }

    /// A message that goes away by itself.
    pub fn say(&self, window: &MainWindow, words: &str) {
        window.set_toast_undo(false);
        window.set_toast(words.into());
        let weak = window.as_weak();
        self.fade.start(TimerMode::SingleShot, Duration::from_secs(3), move || {
            if let Some(window) = weak.upgrade().filter(|window| !window.get_toast_undo()) {
                window.set_toast("".into());
            }
        });
    }
}

fn row(line: &Line, index: usize, now: u64, theme: &Theme) -> LinkRow {
    LinkRow {
        index: index as i32,
        id: line.id as i32,
        icon: line.who.icon.as_str().into(),
        app: line.who.name.as_str().into(),
        way: line.inward.map_or(2, i32::from),
        to: list::to(line).into(),
        address: line.ends.remote.to_string().into(),
        port: list::port(line).into(),
        r#type: if line.ends.udp { "UDP" } else { "TCP" }.into(),
        vpn: list::vpn(line).into(),
        vpn_ink: match line.route {
            Route::Through | Route::Itself => theme.get_good(),
            Route::Around => theme.get_around(),
            _ => theme.get_unknown(),
        },
        down: list::bytes(line, true).into(),
        up: list::bytes(line, false).into(),
        began: list::began(line, now).into(),
        state: list::state(line).into(),
        ended: line.ended(),
        unknown: !line.known(),
        spoken: list::spoken(line, now).into(),
        heading: "".into(),
    }
}

/// What "Copy details" gives for an app.
fn app_text(app: &App, group: &str) -> String {
    let signed = app.signature_text();
    let mut facts = vec![
        ("Program", app.name.as_str()),
        ("Publisher", &app.maker),
        ("Signature", &signed),
        ("File", &app.file),
        ("Group", group),
        ("Probably", &app.explained.what),
        ("VPN", app.route.words()),
    ];
    if app.key.contains('\\') {
        facts[3].1 = &app.icon;
    }
    let claim = app.claim();
    if !claim.is_empty() {
        facts.push(("Note", &claim));
    }
    let mut text = list::text(facts.into_iter().filter(|(_, value)| !value.is_empty()));
    for place in &app.places {
        let address = place.address.replace('\n', ", ");
        text += &list::text([("Connects to", format!("{}. {}. {address}", place.what, place.port).as_str())]);
    }
    text
}

/// "Save report": asks for a folder, and then writes the two files.
pub fn answer_save(window: &MainWindow, mine: &Mine, traffic: &Shared, state: impl Fn() -> State + 'static) {
    let (weak, seen) = (window.as_weak(), traffic.clone());
    window.on_save_report(move || {
        let Some(window) = weak.upgrade() else { return };
        // The connections are only listed when someone wants them.
        lines::listing(true);
        seen.borrow().hurry();
        let (weak, owner) = (window.as_weak(), visible::handle(window.window()).map_or(0, |window| window.0 as usize));
        let ask = move || {
            #[cfg(not(feature = "trial"))]
            let folder = report::ask_folder(owner, None);
            #[cfg(feature = "trial")]
            let folder = crate::trial::ask_folder(owner);
            let path = folder.map(|folder| folder.to_string_lossy().into_owned()).unwrap_or_default();
            let _ = weak.upgrade_in_event_loop(move |window| window.invoke_folder_chosen(path.into()));
        };
        if std::thread::Builder::new().name("folder".into()).spawn(ask).is_err() {
            lines::listing(window.get_listing());
        }
    });
    let state = Rc::new(state);
    let (weak, mine, seen) = (window.as_weak(), mine.clone(), traffic.clone());
    window.on_folder_chosen(move |path| {
        let Some(window) = weak.upgrade() else { return };
        if path.is_empty() {
            return lines::listing(window.get_listing());
        }
        write_soon(weak.clone(), mine.clone(), seen.clone(), state.clone(), path.as_str().into(), 30);
    });
}

/// Writes as soon as the connections are there, or without them after a few seconds.
fn write_soon(weak: slint::Weak<MainWindow>, mine: Mine, seen: Shared, state: Rc<dyn Fn() -> State>, folder: PathBuf, turns: u32) {
    let Some(window) = weak.upgrade() else { return };
    seen.borrow_mut().listen();
    let world = seen.borrow().world();
    if world.lines.is_none() && turns > 0 {
        return Timer::single_shot(Duration::from_millis(100), move || write_soon(weak, mine, seen, state, folder, turns - 1));
    }
    lines::listing(window.get_listing());
    let when = report::Moment::now();
    let page = report::page(&world, &state(), [&window.get_vpn_name(), &window.get_vpn_note()], &when);
    let sheet = world.lines.as_ref().map(|lines| report::sheet(lines, local_minute()));
    let place = folder.file_name().map_or_else(|| folder.display().to_string(), |name| name.to_string_lossy().into_owned());
    let words = match report::save(&folder, &when, &page, sheet.as_deref()) {
        Ok(_) => format!("Report saved in {place}"),
        Err(_) => "The report couldn't be saved there".into(),
    };
    mine.borrow().say(&window, &words);
}

/// Answers the clicks. `refresh` brings the whole window up to date.
pub fn answer(window: &MainWindow, mine: &Mine, traffic: &Shared, group: impl Fn(&World, usize) -> &'static str + 'static, refresh: impl Fn() + Clone + 'static) {
    let turn = |change: fn(&mut Connections, &MainWindow, i32)| {
        let (weak, mine) = (window.as_weak(), mine.clone());
        move |value| {
            if let Some(window) = weak.upgrade() {
                change(&mut mine.borrow_mut(), &window, value);
            }
        }
    };
    let (weak, again, seen) = (window.as_weak(), refresh.clone(), traffic.clone());
    window.on_show_list(move |on| {
        let Some(window) = weak.upgrade() else { return };
        window.set_listing(on);
        window.set_link_open(-1);
        lines::listing(on);
        again();
        if on {
            // It is asked for now, and shown as soon as it is there.
            seen.borrow().hurry();
            for wait in [60, 200, 500] {
                let (seen, again) = (seen.clone(), again.clone());
                Timer::single_shot(Duration::from_millis(wait), move || {
                    seen.borrow_mut().listen();
                    again();
                });
            }
        }
    });
    let sort = turn(|mine, window, column| {
        let Some(&column) = usize::try_from(column).ok().and_then(|at| Column::ALL.get(at)) else { return };
        mine.list.sort_by(column);
        window.set_link_sort(Column::ALL.iter().position(|one| *one == mine.list.sort).unwrap_or(1) as i32);
        window.set_link_down(mine.list.down);
        window.set_link_scrolled(0.0);
        mine.rows(window);
    });
    window.on_sort_links(sort);
    let look = turn(|mine, window, _| mine.rows(window));
    window.on_see_links(move || look(0));
    let hold = turn(|mine, window, on| {
        mine.list.pause(on == 1);
        mine.rows(window);
        if window.get_listing() {
            mine.words(window);
        }
    });
    window.on_hold_links(move |on| hold(i32::from(on)));
    let choose = turn(|mine, window, index| {
        let Some(Place::Line(line)) = usize::try_from(index).ok().and_then(|at| mine.list.place(at)) else { return };
        let id = line.id as i32;
        window.set_link_open(if window.get_link_open() == id { -1 } else { id });
    });
    let again = refresh.clone();
    window.on_choose_link(move |index| {
        choose(index);
        again();
    });
    window.on_copy_link(turn(|mine, window, index| {
        let line = match usize::try_from(index) {
            Ok(at) => mine.list.place(at).and_then(|place| place.line().cloned()),
            Err(_) => mine.open.clone(),
        };
        if let Some(line) = line {
            let facts = list::facts(&line, local_minute());
            mine.copy(window, list::text(facts.iter().map(|(name, value)| (*name, value.as_str()))));
        }
    }));
    let (weak, mine2, seen) = (window.as_weak(), mine.clone(), traffic.clone());
    window.on_copy_app(move || {
        let Some(window) = weak.upgrade() else { return };
        let world = seen.borrow().world();
        let Some((at, app)) = usize::try_from(window.get_open()).ok().and_then(|open| Some((open, world.apps.get(open)?))) else { return };
        mine2.borrow().copy(&window, app_text(app, group(&world, at)));
    });
    let (weak, mine, seen) = (window.as_weak(), mine.clone(), traffic.clone());
    window.on_show_app_of_link(move || {
        let Some(window) = weak.upgrade() else { return };
        let world = seen.borrow().world();
        let key = mine.borrow().open.as_ref().map(|line| line.who.key.clone());
        if let Some(at) = key.and_then(|key| world.app(&key)) {
            window.set_query("".into());
            window.invoke_show_list(false);
            window.set_open(at as i32);
            refresh();
        }
    });
}

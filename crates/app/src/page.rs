//! Puts the Apps page together: the chart, what is worth a look, and the apps.

use std::{collections::BTreeSet, rc::Rc, time::Instant};

use alefwall_core::{diary::Day, groups::Group, hours::Span, misused::Tool, verified::Signature};
use alefwall_watch::{flows::Unread, kept::History};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::{
    AppRow, Bar, Glass, Item, MainWindow, Place, Shared, Shield, Theme, Worry,
    bars::{self, Past},
    book::{self, App, Entry, Filter, Note, Route, State, What, World},
    glass::Tone,
    lanes,
    live::notes::SharedFine,
    order::{By, Order},
    safety::locked,
    sample, when,
};

/// More notes than this would fill the page. The rest come up when these are gone.
const NOTES: usize = 5;
const NARROW: f32 = 148.0;
const BESIDE: f32 = 80.0;

pub struct Page {
    /// Everything in the list, and in the window what is in view of it.
    items: Vec<Item>,
    rows: Rc<VecModel<Item>>,
    order: Order,
    pub past: Past,
    /// Notes that the person has just called fine, until the next look knows it too.
    settled: Vec<(String, bool)>,
    /// What the details say is worth a look, and about which app.
    worries: (i32, Vec<Note>),
    fine: Option<SharedFine>,
    began: Instant,
}

/// The demo's VPN can be off too, for its card about that.
fn route(app: &App, demo: bool, vpn: Shield) -> Route {
    match vpn {
        Shield::Off if demo => Route::Open,
        Shield::Look | Shield::Blocked if demo => Route::Unknown,
        _ => app.route,
    }
}

/// An app that is worth a look is amber, whichever way it goes. One that nobody can vouch for
/// is never green.
fn tone(app: &App, group: Group, flagged: bool, by: By, route: Route) -> Tone {
    match route {
        _ if flagged || app.tool.is_some() && app.reaches_out => Tone::Look,
        _ if group == Group::Unsure && by == By::Groups => Tone::Look,
        _ if group == Group::Unsure || tag(app) != "" => Tone::Unknown,
        Route::Unknown => Tone::Unknown,
        Route::Open | Route::Near => Tone::Open,
        Route::Through | Route::Itself => Tone::Through,
        Route::Around => Tone::Around,
    }
}

/// Why nobody can say who made it.
fn tag(app: &App) -> &'static str {
    use alefwall_watch::apps::{SERVICES, WINDOWS_ITSELF};
    match app.signature {
        _ if [WINDOWS_ITSELF, SERVICES].contains(&&*app.key) => "",
        Signature::Valid(_) => "",
        Signature::None => "No signature",
        Signature::Bad => "Signature not valid",
        // Games are left alone, and their group says enough.
        Signature::Unknown if app.group == Group::Unsure => "Not checked",
        Signature::Unknown => "",
    }
}

fn is_uploads(note: &Note) -> bool {
    matches!(note.what, What::Uploads(_))
}

impl Page {
    pub fn new(rows: Rc<VecModel<Item>>, history: Option<History>, fine: Option<SharedFine>) -> Self {
        Self { items: Vec::new(), rows, order: Order::default(), past: Past::new(history), settled: Vec::new(), worries: (-1, Vec::new()), fine, began: Instant::now() }
    }

    /// The person looked at a note and it is fine.
    pub fn settle(&mut self, app: &App, uploads: bool) {
        self.settled.push((app.key.clone(), uploads));
        if let Some(fine) = self.fine.as_ref().filter(|_| !uploads) {
            locked(fine).set(&app.key, &app.print, &Default::default(), true);
        }
    }

    /// The person doesn't know this app any more.
    pub fn unsettle(&mut self, app: &App) {
        self.settled.retain(|(key, uploads)| *uploads || *key != app.key);
        if let Some(fine) = &self.fine {
            locked(fine).set(&app.key, &app.print, &Default::default(), false);
        }
    }

    pub fn forget(&mut self) {
        self.fine.iter().for_each(|fine| locked(fine).forget());
        self.past.again();
    }

    /// Gives the window the rows in view, with one more on both sides for Tab to go to, and the
    /// one that is to get the keyboard.
    pub fn see(&self, window: &MainWindow) {
        let (top, seen, wanted) = (-window.get_scrolled(), window.get_list_seen(), window.get_focus_row());
        let near = |item: &&Item| item.index == wanted || item.y + item.height > top - BESIDE && item.y < top + seen + BESIDE;
        put(&self.rows, &self.items.iter().filter(near).collect::<Vec<_>>());
    }

    /// Another order takes effect at once.
    pub fn sort_again(&mut self) {
        self.order.again();
    }

    pub fn fill(&mut self, window: &MainWindow, state: &State, folded: &BTreeSet<Group>, traffic: &Shared, world: &World) {
        let demo = world.live.is_none();
        let theme = window.global::<Theme>();
        let by = match window.get_order() {
            1 => By::Name,
            2 => By::Groups,
            _ => By::Busiest,
        };
        // The row with the keyboard says so again before the next time.
        let held = window.get_list_held() || window.get_list_keyed();
        window.set_list_keyed(false);
        window.set_list_ask(window.get_list_ask().wrapping_add(1));
        self.order.sort(world, by, held, self.began.elapsed().as_secs_f64(), |app| state.blocks(app));

        let there = |settled: &(String, bool)| world.notes.iter().any(|note| world.apps[note.app].key == settled.0 && is_uploads(note) == settled.1);
        if !world.apps.is_empty() {
            self.settled.retain(there);
        }
        let settled = &self.settled;
        let open = |note: &&Note| {
            let app = &world.apps[note.app];
            !state.hides(app) && !settled.iter().any(|(key, uploads)| *key == app.key && *uploads == is_uploads(note))
        };
        let notes: Vec<_> = world.notes.iter().filter(open).collect();
        let flagged = |app: usize| notes.iter().find(|note| note.app == app);
        let can = |note: &Note| is_uploads(note) || demo || !world.apps[note.app].print.is_empty();

        let kind = window.get_bars_kind().clamp(0, bars::SPANS as i32 - 1) as usize;
        self.past.look(kind, world);
        self.draw_bars(window, &notes, kind);

        // The texts that only the details show are left out for the list. With hundreds of apps
        // they would be written anew each second for nobody.
        let row = |i: usize, details: bool| {
            let only = |text: &str| if details { text.into() } else { SharedString::default() };
            let (app, blocked) = (&world.apps[i], state.blocks(&world.apps[i]));
            let badge = app.tool.filter(|_| app.reaches_out);
            let route = route(app, demo, window.get_vpn());
            // Which way it is set to go is true at any time, the rest only now.
            let known = !blocked && (app.skips_vpn || app.power != [0.0; 2] || app.reaches_out || route == Route::Itself);
            AppRow {
                id: i as i32,
                name: app.name.as_str().into(),
                icon_key: app.icon.as_str().into(),
                maker: only(&app.maker),
                doing: match window.get_vpn() {
                    _ if !demo => &app.doing,
                    _ if blocked && app.key != sample::HELPER => "Stopped by you",
                    Shield::Off if app.key == sample::MULLVAD => "Your VPN, off",
                    Shield::Look if app.key == sample::MULLVAD => "Your VPN, reconnecting",
                    _ => &app.doing,
                }
                .into(),
                to: app.to.as_str().into(),
                land: app.land.as_str().into(),
                amount: app.amount.as_str().into(),
                down: app.both.as_ref().map_or("", |both| &both[0]).into(),
                up: app.both.as_ref().map_or("", |both| &both[1]).into(),
                today: if app.used == "–" { "" } else { &app.used }.into(),
                blocked,
                route: if known { route.words() } else { "" }.into(),
                route_ink: match route {
                    _ if tag(app) != "" => theme.get_unknown(),
                    Route::Through | Route::Itself => theme.get_good(),
                    Route::Around => theme.get_around(),
                    Route::Open | Route::Near | Route::Unknown => theme.get_unknown(),
                },
                file: only(&app.file),
                // The menu only asks whether there is something.
                search: if details { app.search_note().into() } else { app.search_note().get(..1).unwrap_or_default().into() },
                claim: if details { app.claim().into() } else { SharedString::default() },
                signature: if details { app.signature_text().into() } else { SharedString::default() },
                vpn: match (&app.vpn, window.get_vpn()) {
                    _ if !details => "",
                    (Some(vpn), _) => vpn,
                    (_, Shield::Off) if !blocked => "VPN is off",
                    _ => sample::vpn_text(world, state, i),
                }
                .into(),
                hidden: state.hides(app),
                group: world.group(i, state) as i32,
                what: only(&app.explained.what),
                why: only(&app.explained.why),
                tag: if by == By::Groups { "" } else { tag(app) }.into(),
                warning: match (flagged(i), badge) {
                    (Some(note), _) => &note.title,
                    (_, Some(tool)) => tool.short(),
                    _ => "",
                }
                .into(),
                tool_title: only(badge.map_or("", Tool::title)),
                tool_why: only(badge.map_or("", Tool::why)),
                mixed: app.mixed,
            }
        };

        let filter = match window.get_filter() {
            1 => Filter::Blocked,
            2 => Filter::Hidden,
            _ => Filter::All,
        };
        let (query, verified) = (window.get_query(), window.get_hide_verified());
        let searching = !query.trim().is_empty();
        let lists = [&self.order.active, &self.order.earlier, &self.order.quiet];
        let count = |filter, verified| lists.into_iter().flatten().filter(|&&app| world.wanted(app, "", filter, verified, state)).count() as i32;
        let hidden = world.order.iter().filter(|&&app| world.apps[app].ever && state.hides(&world.apps[app])).count() as i32;
        let all = count(Filter::All, false);
        let counts = [all, count(Filter::Blocked, false), hidden];
        // A new list, even with the same numbers, would draw the buttons again.
        if !window.get_counts().iter().eq(counts) {
            window.set_counts(ModelRc::new(VecModel::from(counts.to_vec())));
        }
        window.set_verified_count(all - count(Filter::All, true));

        let pick = |all: &[usize]| all.iter().copied().filter(|&app| world.wanted(app, &query, filter, verified, state)).collect::<Vec<_>>();
        // A search, and the list of hidden apps, also find those that did nothing for days.
        let everything = searching || filter != Filter::All;
        let rest = || {
            let mut rest: Vec<_> = world.order.iter().copied().filter(|app| world.apps[*app].ever && !lists.iter().any(|list| list.contains(app))).collect();
            rest.sort_by_key(|&app| std::cmp::Reverse(world.apps[app].last));
            pick(&rest)
        };
        let mut entries = vec![Entry::Chart];
        if let Some(span) = self.past.chosen {
            if self.past.whole() == Some(span) && kind < 2 && !everything {
                let news = world.news(state, kind + 1);
                entries.extend((!news.is_empty()).then(|| Entry::Words(["New today", "New this week"][kind].into(), news)));
            }
            entries.push(Entry::Section { title: "Most data first".into(), lanes: false });
            entries.extend(self.past.who.iter().filter(|(app, _)| world.wanted(*app, &query, filter, verified, state)).map(|&(app, moved)| Entry::Share(app, moved)));
        } else {
            if !everything && !notes.is_empty() {
                let title = if notes.len() > NOTES { format!("Worth a look ({})", notes.len()) } else { "Worth a look".into() };
                entries.push(Entry::Section { title, lanes: false });
                entries.extend((0..notes.len().min(NOTES)).map(Entry::Note));
            }
            if by == By::Groups {
                let mut shown = pick(&world.order);
                shown.retain(|&app| if everything { world.apps[app].ever } else { world.apps[app].shown || state.blocks(&world.apps[app]) });
                if !shown.is_empty() {
                    entries.push(Entry::Section { title: String::new(), lanes: true });
                }
                entries.extend(world.grouped(&shown, searching, folded, state));
            } else {
                let [active, mut earlier, quiet] = lists.map(|list| pick(list));
                if everything {
                    earlier.extend(rest());
                }
                if !active.is_empty() {
                    entries.push(Entry::Section { title: "Active now".into(), lanes: true });
                    entries.extend(active.into_iter().map(Entry::App));
                }
                if !earlier.is_empty() {
                    entries.push(Entry::Section { title: "Earlier".into(), lanes: false });
                    entries.extend(earlier.into_iter().map(Entry::Short));
                }
                if !quiet.is_empty() {
                    let shown = everything || window.get_quiet_shown();
                    entries.push(Entry::Fold { count: quiet.len(), shown });
                    entries.extend(quiet.into_iter().filter(|_| shown).map(Entry::Short));
                }
            }
        }
        if entries.iter().all(|entry| matches!(entry, Entry::Chart | Entry::Section { .. } | Entry::Note(_))) {
            let words = match filter {
                _ if searching => "No app with that name.",
                Filter::Blocked => "Nothing is blocked.",
                Filter::Hidden => "Nothing is hidden.",
                _ if self.past.chosen.is_some() => "No amounts from that time.",
                _ => "No app is online.",
            };
            entries.push(Entry::Words(String::new(), vec![words.into()]));
        }

        // Only rows that are there: those that are folded away are not drawn.
        let mut open = Vec::new();
        let (mut y, mut tops, mut items) = (0.0, Vec::new(), Vec::new());
        let most = self.past.who.iter().map(|(_, moved)| moved.bytes()).fold(0, u64::saturating_add).max(1);
        for entry in &entries {
            let height = if matches!(entry, Entry::Note(_)) && window.get_narrow() { NARROW } else { entry.height() };
            let mut item = Item { y, height, app: AppRow { id: -1, ..AppRow::default() }, ..Item::default() };
            match entry {
                Entry::Chart => {}
                Entry::Heading { group, apps, folded } => {
                    item.kind = 1;
                    item.group = *group as i32;
                    item.title = group.name().into();
                    item.folded = *folded;
                    item.look = *group == Group::Unsure;
                    let count = if *apps == 1 { "1 app".into() } else { format!("{apps} apps") };
                    item.note = if item.look { format!("{count}, worth a look") } else { count }.into();
                }
                Entry::App(app) => {
                    item.kind = 2;
                    item.app = row(*app, false);
                    open.push(*app);
                    tops.push(y);
                }
                Entry::Section { title, lanes } => (item.kind, item.title, item.look) = (3, title.into(), *lanes),
                Entry::Note(at) => {
                    let note = notes[*at];
                    item.kind = 4;
                    item.app = row(note.app, false);
                    item.title = format!("{}. {}", note.title, when::ago(note.minute, world.minute)).into();
                    item.note = note.words.as_str().into();
                    (item.uploads, item.can) = (is_uploads(note), can(note));
                }
                Entry::Short(app) => {
                    item.kind = 5;
                    item.app = row(*app, false);
                    let of = &world.apps[*app];
                    item.note = match of.last {
                        Some(last) => when::ago(last, world.minute),
                        None if of.online => "Open but quiet".into(),
                        None => "Not online".into(),
                    }
                    .into();
                }
                Entry::Share(app, moved) => {
                    item.kind = 6;
                    item.app = row(*app, false);
                    item.title = sample::some(moved.received as f64 / 1000.0, 1).into();
                    item.note = sample::some(moved.sent as f64 / 1000.0, 1).into();
                    item.share = (moved.bytes() as f64 / most as f64) as f32;
                    item.look = flagged(*app).is_some_and(|note| self.past.chosen.is_some_and(|span| bars::holds(span, note.minute)));
                }
                Entry::Fold { count, shown } => {
                    item.kind = 7;
                    item.folded = !shown;
                    item.title = format!("{count} {}open but quiet", if entries.iter().any(|entry| matches!(entry, Entry::App(_) | Entry::Short(_))) { "more " } else { "" }).into();
                }
                Entry::Words(title, lines) => (item.kind, item.title, item.note) = (8, title.into(), lines.join("\n").into()),
            }
            y += item.height;
            items.push(item);
        }
        // Where the arrow keys go from each: past everything that only stands there.
        let stops: Vec<_> = (0..items.len()).filter(|&at| !matches!(items[at].kind, 3 | 4 | 8)).collect();
        for (at, item) in items.iter_mut().enumerate() {
            let next = stops.partition_point(|&stop| stop <= at);
            item.index = at as i32;
            item.after = stops.get(next).map_or(at, |&stop| stop) as i32;
            let above = stops.partition_point(|&stop| stop < at);
            item.before = above.checked_sub(1).map_or(at, |above| stops[above]) as i32;
        }

        let moving = window.get_lively() && theme.get_motion();
        let tones = world.apps.iter().enumerate().map(|(i, app)| tone(app, world.group(i, state), flagged(i).is_some(), by, route(app, demo, window.get_vpn())));
        traffic.borrow_mut().dye(tones);
        traffic.borrow_mut().show(&open, state, moving);
        traffic.borrow_mut().place(tops);
        lanes::new_list();
        #[cfg(feature = "trial")]
        crate::trial::listed(&items);
        self.items = items;
        window.set_list_height(y);
        self.see(window);
        self.say(window, state, world, kind);

        let chosen = window.get_open();
        if let Some(open) = usize::try_from(chosen).ok().filter(|&i| i < world.apps.len()) {
            window.set_current(row(open, true));
            let app = &world.apps[open];
            window.set_current_known(self.fine.as_ref().is_some_and(|fine| locked(fine).has(&app.key, &app.print)));
            let place = |place: &book::Place| Place {
                what: place.what.as_str().into(),
                r#where: place.place.as_str().into(),
                share: place.share,
                port: place.port.as_str().into(),
                address: place.address.as_str().into(),
            };
            let places: Vec<_> = app.places.iter().map(place).collect();
            // The same ones are left as they are, or the panel would be made anew each second.
            if !window.get_places().iter().eq(places.iter().cloned()) {
                window.set_places(ModelRc::new(VecModel::from(places)));
            }
            let mine: Vec<Note> = notes.iter().filter(|note| note.app == open).map(|note| Note::clone(note)).collect();
            if self.worries != (chosen, mine.clone()) {
                let worry = |note: &Note| Worry {
                    title: note.title.as_str().into(),
                    words: note.words.as_str().into(),
                    uploads: is_uploads(note),
                    can: can(note),
                    days: match &note.what {
                        What::Uploads(days) => ModelRc::new(VecModel::from(days.clone())),
                        What::New | What::Odd => ModelRc::default(),
                    },
                };
                window.set_worries(ModelRc::new(VecModel::from(mine.iter().map(worry).collect::<Vec<_>>())));
                self.worries = (chosen, mine);
            }
        }
    }

    fn draw_bars(&self, window: &MainWindow, notes: &[&Note], kind: usize) {
        let past = &self.past;
        let (down, up) = past.most();
        let all = (down as f64 + up as f64).max(1.0);
        let part = |bytes: u64| (bytes as f64 / all) as f32;
        let bar = |bar: &bars::Bar| {
            let look = notes.iter().any(|note| bars::holds(bar.span, note.minute));
            Bar {
                down: bar.moved.map_or(0.0, |moved| part(moved.received)),
                up: bar.moved.map_or(0.0, |moved| part(moved.sent)),
                unknown: bar.moved.is_none(),
                look: look && bar.moved.is_some(),
                label: bar.label.as_str().into(),
                text: format!("{}: {}{}", bar.name, bar.moved.map_or("not recorded".into(), bars::words), if look { ". Worth a look" } else { "" }).into(),
            }
        };
        let drawn: Vec<_> = past.all.iter().map(bar).collect();
        if !window.get_bars().iter().eq(drawn.iter().cloned()) {
            window.set_bars(ModelRc::new(VecModel::from(drawn)));
        }
        window.set_bar_chosen(match past.chosen {
            None => -1,
            span if span == past.whole() => past.all.len() as i32,
            // One that has left the chart since is still listed.
            Some(span) => past.all.iter().position(|bar| bar.span == span).map_or(-2, |at| at as i32),
        });
        window.set_bars_base(if down == 0 && up == 0 { 0.7 } else { part(down) });
        let most = |bytes: u64| if bytes < 1_000 { String::new() } else { bars::bytes(bytes) };
        window.set_bars_down(most(down).into());
        window.set_bars_up(most(up).into());
        window.set_bars_total(format!("{}: {}", LAST[kind], past.sum().map_or("not recorded".into(), bars::words)).into());
    }

    /// The title and the line under it.
    fn say(&self, window: &MainWindow, state: &State, world: &World, kind: usize) {
        let live = world.live.as_ref();
        let (title, line) = if let Some(span) = self.past.chosen {
            let sum = self.past.who.iter().fold(Day::default(), |mut sum, (_, moved)| {
                sum.add(*moved);
                sum
            });
            let whole = self.past.whole() == Some(span);
            let name = self.past.all.iter().find(|bar| bar.span == span).map(|bar| bar.name.clone());
            let missed = if live.is_some_and(|live| live.missed[kind + 1]) { ". Some traffic was missed, so it may be more" } else { "" };
            (if whole { LAST[kind].into() } else { name.unwrap_or_else(|| name_of(span)) }, bars::words(sum) + missed)
        } else {
            let line = match live {
                None => String::new(),
                Some(live) if live.total.is_empty() => "Looking at your PC".into(),
                Some(live) if live.unread == Unread::All => format!("Windows couldn't list the connections. Whole PC: {}", live.total),
                Some(live) if live.unread == Unread::Some => format!("Only part of the connections could be read. Whole PC: {}", live.total),
                Some(live) if live.missed[0] => format!("Some traffic was missed. Whole PC: {}", live.total),
                Some(live) if live.twice => format!("With this VPN, amounts may be counted twice. Whole PC: {}", live.total),
                Some(live) => format!("Whole PC: {}", live.total),
            };
            let active = self.order.active.iter().filter(|&&app| !state.blocks(&world.apps[app])).count();
            (world.headline(active, state), line)
        };
        window.set_headline(title.into());
        window.set_subline(line.into());
        window.set_measure(world.measure().into());
        window.set_counting_now(live.is_some_and(|live| live.counting));
    }
}

const LAST: [&str; bars::SPANS] = ["Last 24 hours", "Last 7 days", "Last 30 days", "Last 12 months"];

fn name_of(span: Span) -> String {
    match span {
        Span::Hour(hour) | Span::Hours(hour, _) => format!("{} to {}", when::clock(u64::from(hour) * 60), when::clock(u64::from(hour + 1) * 60)),
        Span::Days(day, _) => format!("{} {}", when::weekday(day), when::day(day, false)),
    }
}

/// Which row it is, however its words change.
fn same(old: &Item, new: &Item) -> bool {
    let of = |item: &Item| (item.kind, item.group, item.app.id, item.uploads);
    of(old) == of(new) && (old.kind != 3 || old.title == new.title)
}

/// Only what came or went is made anew. The rest changes in place, which keeps the keyboard
/// focus, also when a group is folded or the list goes by.
fn put(rows: &VecModel<Item>, items: &[&Item]) {
    for at in (0..rows.row_count()).rev() {
        if rows.row_data(at).is_some_and(|old| !items.iter().any(|item| same(&old, item))) {
            rows.remove(at);
        }
    }
    for (at, &item) in items.iter().enumerate() {
        match (at..rows.row_count()).find(|&old| rows.row_data(old).is_some_and(|old| same(&old, item))) {
            Some(old) if old == at => {
                if rows.row_data(at).as_ref() != Some(item) {
                    rows.set_row_data(at, item.clone());
                }
                continue;
            }
            // It changed places.
            Some(old) => _ = rows.remove(old),
            None => {}
        }
        rows.insert(at, item.clone());
    }
    (items.len()..rows.row_count()).rev().for_each(|at| _ = rows.remove(at));
}

/// Answers what the person does on the page.
pub fn answer(window: &MainWindow, page: &Rc<std::cell::RefCell<Page>>, traffic: &Shared, history: Option<History>, again: impl Fn() + Clone + 'static) {
    let _ = window.global::<Glass>();
    let (weak, mine) = (window.as_weak(), page.clone());
    window.on_see_apps(move || {
        // While the page is being filled, it does this itself.
        if let (Some(window), Ok(page)) = (weak.upgrade(), mine.try_borrow()) {
            page.see(&window);
        }
    });
    let (mine, then) = (page.clone(), again.clone());
    window.on_choose_bar(move |bar| {
        let mut page = mine.borrow_mut();
        page.past.choose(usize::try_from(bar).ok());
        page.sort_again();
        drop(page);
        then();
    });
    let (mine, seen, then) = (page.clone(), traffic.clone(), again.clone());
    window.on_this_is_fine(move |app, uploads| {
        let world = seen.borrow().world();
        let Some(app) = usize::try_from(app).ok().and_then(|app| world.apps.get(app)) else { return };
        if let Some(kept) = history.as_ref().filter(|_| uploads) {
            locked(kept).accept(&app.key);
        }
        mine.borrow_mut().settle(app, uploads);
        then();
    });
    let (mine, seen, weak) = (page.clone(), traffic.clone(), window.as_weak());
    window.on_not_known(move || {
        let world = seen.borrow().world();
        let open = weak.upgrade().and_then(|window| usize::try_from(window.get_open()).ok());
        if let Some(app) = open.and_then(|open| world.apps.get(open)) {
            mine.borrow_mut().unsettle(app);
        }
        again();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_nobody_vouches_for_is_never_green() {
        let world = sample::first();
        let helper = world.apps.iter().find(|app| app.key == sample::HELPER).unwrap();
        for by in [By::Busiest, By::Name, By::Groups] {
            for flagged in [false, true] {
                for group in [Group::Unsure, Group::Games] {
                    assert!(!matches!(tone(helper, group, flagged, by, Route::Through), Tone::Through | Tone::Around));
                }
                let signed = tone(&world.apps[0], Group::Games, flagged, by, Route::Through);
                assert_eq!(signed == Tone::Look, flagged);
            }
        }
        assert_eq!((tag(helper), tag(&world.apps[0])), ("No signature", ""));
    }
}

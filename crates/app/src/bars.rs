//! The bars on top of the Apps page: how much came and went in each hour, day or month, and
//! which apps it was.

use std::sync::TryLockError;

use alefwall_core::{
    diary::Day,
    hours::Span,
    often,
    ways::{self, Ways},
};
use alefwall_watch::kept::History;

use crate::{book::{Route, World}, sample, when};

/// Which bars: 24 hours, a week, a month or a year.
pub const SPANS: usize = 4;

/// One bar, before it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub span: Span,
    /// None if nothing was recorded then.
    pub moved: Option<Day>,
    /// Which way it went, if that was recorded. Then it is all of `moved`.
    pub ways: Option<Ways>,
    /// What stands under it, or nothing.
    pub label: String,
    pub name: String,
}

/// What the page shows of the past.
pub struct Past {
    history: Option<History>,
    pub all: Vec<Bar>,
    /// A VPN was used in the last days, so which way things went is worth a colour.
    pub vpn: bool,
    made: Option<(usize, u64)>,
    /// The time whose apps are listed. None is now.
    pub chosen: Option<Span>,
    /// Those apps, the most first.
    pub who: Vec<(usize, Day)>,
    told: Option<(Span, u64)>,
    /// For which minute and app, and the words about it.
    often: (u64, String, String),
}

/// The bars up to minute `now`, the newest last.
fn spans(kind: usize, now: u64) -> Vec<(Span, String, String)> {
    let (hour, today) = ((now / 60) as u32, (now / 1440) as u32);
    let day = |back: u32| today.saturating_sub(back);
    match kind {
        0 => (0..24).rev().map(|back| {
            let at = hour.saturating_sub(back);
            let clock = |hour: u32| when::clock(u64::from(hour) * 60);
            let label = match back {
                0 => "Now".into(),
                // Next to "Now" there is no room for another one.
                3.. if at % 6 == 0 => clock(at),
                _ => String::new(),
            };
            (Span::Hour(at), label, format!("{} to {}", clock(at), clock(at + 1)))
        }).collect(),
        1 | 2 => (0..if kind == 1 { 7 } else { 30 }).rev().map(|back| {
            let at = day(back);
            let label = match back {
                0 => "Today".into(),
                _ if kind == 1 => when::weekday(at)[..3].into(),
                _ if back % 7 == 0 => when::day(at, true),
                _ => String::new(),
            };
            (Span::Days(at, at + 1), label, format!("{} {}", when::weekday(at), when::day(at, false)))
        }).collect(),
        _ => (0..12).rev().map(|back| {
            let (from, to) = when::month(today, back);
            let (name, year) = when::month_name(from);
            (Span::Days(from, to), if back % 3 == 0 { name[..3].into() } else { String::new() }, format!("{name} {year}"))
        }).collect(),
    }
}

/// All of the bars as one stretch of time.
fn whole(all: &[Bar]) -> Option<Span> {
    match (all.first()?.span, all.last()?.span) {
        (Span::Hour(from), Span::Hour(to)) => Some(Span::Hours(from, to + 1)),
        (Span::Days(from, _), Span::Days(_, to)) => Some(Span::Days(from, to)),
        _ => None,
    }
}

/// Makes them add up to all that moved. What was counted before the ways were, or while they
/// couldn't be saved, went nobody knows how.
fn fill(mut went: Ways, moved: Day) -> Option<Ways> {
    let told = ways::sum(&went);
    if told.bytes() == 0 {
        return None;
    }
    went[ways::UNCLEAR].add(Day { sent: moved.sent.saturating_sub(told.sent), received: moved.received.saturating_sub(told.received), ..Day::default() });
    Some(went)
}

/// A share in whole numbers, or None for nothing at all.
pub fn percent(part: u64, all: u64) -> Option<String> {
    let (bytes, all) = (u128::from(part), u128::from(all));
    match (bytes * 200).checked_div(all)?.div_ceil(2) {
        _ if bytes == 0 => None,
        100 if bytes < all => Some("over 99%".into()),
        _ if bytes * 100 < all => Some("under 1%".into()),
        share => Some(format!("{share}%")),
    }
}

/// How much went each way, a line for each. The largest first would jump, so the order is fixed.
pub fn split(went: &Ways) -> Vec<String> {
    const NAMES: [&str; ways::WAYS] = ["Through your VPN", "Around your VPN", "With the VPN off", "In your home network", "Can't tell", "Through your private network"];
    ways::ORDER.into_iter().filter(|&way| went[way].bytes() > 0).map(|way| format!("{}: {}", NAMES[way], words(went[way]))).collect()
}

/// "1.2 GB down, 30 MB up".
pub fn words(moved: Day) -> String {
    match (moved.received, moved.sent) {
        (0, 0) => "nothing".into(),
        (down, up) => format!("{} down, {} up", bytes(down), bytes(up)),
    }
}

pub fn bytes(bytes: u64) -> String {
    sample::amount(bytes as f64 / 1000.0, 1)
}

impl Past {
    pub fn new(history: Option<History>) -> Self {
        Self { history, all: Vec::new(), vpn: false, made: None, chosen: None, who: Vec::new(), told: None, often: Default::default() }
    }

    /// Reads the history again when a minute has passed or something else is asked for.
    /// Returns whether the bars are new.
    pub fn look(&mut self, kind: usize, world: &World) -> bool {
        let Some(history) = &self.history else { return false };
        // If it is being saved right now, the next look is soon enough: nothing here may wait.
        let history = match history.try_lock() {
            Ok(history) => history,
            Err(TryLockError::Poisoned(history)) => history.into_inner(),
            Err(TryLockError::WouldBlock) => return false,
        };
        let new = self.made != Some((kind, world.minute));
        if new {
            let spans = spans(kind, world.minute);
            let only: Vec<_> = spans.iter().map(|(span, ..)| *span).collect();
            let (moved, went) = (history.diary.bars(&only), history.diary.ways(&only));
            self.vpn = history.diary.knows_a_vpn();
            self.all = spans.into_iter().zip(moved.into_iter().zip(went)).map(|((span, label, name), (moved, went))| Bar { span, moved, ways: moved.and_then(|moved| fill(went, moved)), label, name }).collect();
            self.made = Some((kind, world.minute));
        }
        if let Some(span) = self.chosen.filter(|&span| self.told != Some((span, world.minute))) {
            let mut who: Vec<(usize, Day)> = Vec::new();
            for (key, moved) in history.diary.who(span) {
                let Some(app) = world.app(key) else { continue };
                match who.iter_mut().find(|(known, _)| *known == app) {
                    Some((_, sum)) => sum.add(moved),
                    None => who.push((app, moved)),
                }
            }
            who.sort_by_key(|(_, moved)| std::cmp::Reverse(moved.bytes()));
            (self.who, self.told) = (who, Some((span, world.minute)));
        }
        new
    }

    /// Shows the apps of one bar, of all of them, or of now again.
    pub fn choose(&mut self, bar: Option<usize>) {
        let span = match bar {
            Some(bar) if bar < self.all.len() => Some(self.all[bar].span),
            Some(_) => whole(&self.all),
            None => None,
        };
        self.chosen = if span == self.chosen { None } else { span };
    }

    /// The history has changed in another way than by time passing.
    pub fn again(&mut self) {
        (self.made, self.told) = (None, None);
        self.often = Default::default();
    }

    /// "Goes online about every 12 hours.", or nothing. Read once a minute, and only for the app
    /// whose details are open.
    pub fn often(&mut self, key: &str, minute: u64) -> &str {
        if self.often.0 != minute || self.often.1 != key {
            let Some(Ok(history)) = self.history.as_ref().map(|history| history.try_lock()) else {
                return if self.often.1 == key { &self.often.2 } else { "" };
            };
            let words = history.diary.often(key, minute).map(|often| format!("Goes online {}.", often::words(often)));
            drop(history);
            self.often = (minute, key.into(), words.unwrap_or_default());
        }
        &self.often.2
    }

    pub fn whole(&self) -> Option<Span> {
        whole(&self.all)
    }

    /// Everything that the bars show.
    pub fn sum(&self) -> Option<Day> {
        self.all.iter().filter_map(|bar| bar.moved).reduce(|mut sum, one| {
            sum.add(one);
            sum
        })
    }

    /// Which way the data of the chosen time went, as far as that was recorded.
    pub fn split(&self) -> Vec<String> {
        let Some(span) = self.chosen.filter(|_| self.vpn) else { return Vec::new() };
        let all = self.whole() == Some(span);
        let mut sum = Ways::default();
        for ways in self.all.iter().filter(|bar| all || bar.span == span).filter_map(|bar| bar.ways) {
            sum.iter_mut().zip(ways).for_each(|(sum, one)| sum.add(one));
        }
        split(&sum)
    }

    /// The most that came and that went in one bar, for the one scale of both.
    pub fn most(&self) -> (u64, u64) {
        let most = |of: fn(&Day) -> u64| self.all.iter().filter_map(|bar| bar.moved.as_ref().map(of)).max().unwrap_or_default();
        (most(|day| day.received), most(|day| day.sent))
    }
}

/// Whether a minute lies in this stretch.
pub fn holds(span: Span, minute: u64) -> bool {
    let (hour, day) = ((minute / 60) as u32, (minute / 1440) as u32);
    match span {
        Span::Hour(at) => at == hour,
        Span::Hours(from, to) => (from..to).contains(&hour),
        Span::Days(from, to) => (from..to).contains(&day),
    }
}

/// A made-up year for the demo and for tests.
pub fn made_up(world: &World) -> History {
    use alefwall_core::diary::Diary;
    let mut diary = Diary::default();
    let apps: Vec<_> = world.order.iter().map(|&at| &world.apps[at]).collect();
    // Most apps are small, and evenings and weekends are busy.
    let moved = |at: usize, hour: u64| {
        let wave = ((hour * 7 + at as u64 * 13) % 11) as f64 / 10.0;
        let evening = if (17..23).contains(&(hour % 24)) { 3.0 } else if (1..7).contains(&(hour % 24)) { 0.05 } else { 1.0 };
        let share = 1.0 / (1.0 + at as f64 * at as f64);
        ((wave + 0.1) * evening * share * 900e6) as u64
    };
    let hour = world.minute / 60;
    for back in (0..300 * 24).rev().filter(|back| *back < 24 * 8 || back % 24 == 0) {
        let minute = (hour - back) * 60;
        for (at, app) in apps.iter().enumerate() {
            let bytes = moved(at, hour - back);
            diary.mark(&app.key, &app.file, &app.name, minute);
            diary.count(&app.key, minute, bytes / 12, bytes);
            if back < 24 * 8 {
                // One app goes around the VPN, it was off for some hours, some went between own devices, and a little is unclear.
                let way = match (hour - back) % 24 {
                    9 | 10 => ways::OPEN,
                    _ if app.route == Route::Around => ways::AROUND,
                    13 => ways::UNCLEAR,
                    20 if at == 1 => ways::HOME,
                    15 | 20 if at == 2 => ways::PRIVATE,
                    16 => ways::PRIVATE,
                    _ => ways::THROUGH,
                };
                let mut went = Ways::default();
                went[way] = Day { sent: bytes / 12, received: bytes, ..Day::default() };
                diary.went(minute, &went);
            }
        }
        // Older days are packed as it goes, or a year of them all would need room at once.
        if back % (24 * 10) == 0 {
            diary.trim(minute, alefwall_core::diary::MOST_BYTES);
        }
    }
    diary.trim(world.minute, alefwall_core::diary::MOST_BYTES);
    let mut kept = alefwall_watch::kept::Kept::nowhere();
    kept.diary = diary;
    std::sync::Arc::new(std::sync::Mutex::new(kept))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 155_592 * 1440 + 15 * 60 + 20;

    #[test]
    fn every_span_has_its_bars_and_names() {
        let of = |kind| spans(kind, NOW);
        assert_eq!([0, 1, 2, 3].map(|kind| of(kind).len()), [24, 7, 30, 12]);
        let hours = of(0);
        assert_eq!((hours[23].1.as_str(), hours[22].1.as_str()), ("Now", ""));
        assert_eq!(hours[23].2, format!("{} to {}", when::clock(900), when::clock(960)));
        assert_eq!(hours.iter().filter(|(_, label, _)| !label.is_empty()).count(), 5);
        assert_eq!((of(1)[6].1.as_str(), of(1)[5].1.as_str(), of(1)[6].2.as_str()), ("Today", "Wed", "Thursday 31 December"));
        assert_eq!((of(2)[29].1.as_str(), of(2)[22].1.as_str()), ("Today", "24 Dec"));
        assert_eq!((of(3)[11].2.as_str(), of(3)[11].1.as_str(), of(3)[0].1.as_str()), ("December 2026", "Dec", ""));
        // They follow each other without a gap.
        for kind in 1..4 {
            assert!(of(kind).windows(2).all(|two| matches!((two[0].0, two[1].0), (Span::Days(_, to), Span::Days(from, _)) if from == to)));
        }
    }

    #[test]
    fn the_ways_of_a_bar_add_up_to_it() {
        let day = |sent, received| Day { sent, received, ..Day::default() };
        let mut went_ways = Ways::default();
        assert_eq!(fill(went_ways, day(1, 2)), None, "not recorded");
        (went_ways[ways::THROUGH], went_ways[ways::AROUND]) = (day(0, 870), day(0, 130));
        let mut larger = Ways::default();
        (larger[ways::THROUGH], larger[ways::AROUND]) = (day(20_000_000, 870_000_000), day(0, 130_000));
        assert_eq!(split(&larger), ["Through your VPN: 870 MB down, 20 MB up", "Around your VPN: 130 KB down, 0 KB up"]);
        let filled = fill(went_ways, day(50, 1_050)).unwrap();
        assert_eq!((ways::sum(&filled), filled[ways::UNCLEAR]), (day(50, 1_050), day(50, 50)));
        assert_eq!(fill(went_ways, day(0, 900)).unwrap()[ways::UNCLEAR], Day::default(), "never less than nothing");
        assert_eq!(split(&filled).len(), 3);
        assert!(split(&Ways::default()).is_empty());
    }

    #[test]
    fn the_split_of_a_chosen_bar_is_all_of_it() {
        let mut world = World::clone(&sample::first());
        world.minute = NOW;
        let mut past = Past::new(Some(made_up(&world)));
        past.look(0, &world);
        assert!(past.split().is_empty(), "nothing is chosen");
        for bar in [20, 24] {
            past.choose(Some(bar));
            assert!(!past.split().is_empty(), "{bar}");
        }
        past.vpn = false;
        assert!(past.split().is_empty(), "without a VPN there is only one way");
    }

    #[test]
    fn how_often_is_read_once_a_minute_and_for_the_open_app() {
        let mut kept = alefwall_watch::kept::Kept::nowhere();
        for back in (0..4 * 1440).rev() {
            kept.diary.mark("pc", "", "PC", NOW - back);
            if back % 720 == 60 {
                kept.diary.mark("a", "", "A", NOW - back);
            }
        }
        let history: History = std::sync::Arc::new(std::sync::Mutex::new(kept));
        let mut past = Past::new(Some(history.clone()));
        assert_eq!(past.often("a", NOW), "Goes online about every 12 hours.");
        assert_eq!(past.often("pc", NOW), "", "always online");
        assert_eq!(past.often("a", NOW), "Goes online about every 12 hours.");
        history.lock().unwrap().diary.clear();
        assert_ne!(past.often("a", NOW), "", "not read again in this minute");
        let busy = history.lock().unwrap();
        assert_ne!(past.often("a", NOW + 1), "", "it doesn't wait, and the line doesn't flicker");
        assert_eq!(past.often("pc", NOW + 1), "", "never the words about another app");
        drop(busy);
        assert_eq!(past.often("a", NOW + 1), "");
        assert_eq!(Past::new(None).often("a", NOW), "");
    }

    #[test]
    fn a_bar_shows_its_apps_and_goes_back_to_now() {
        let mut world = World::clone(&sample::first());
        world.minute = NOW;
        let mut past = Past::new(Some(made_up(&world)));
        assert!(past.look(0, &world) && !past.look(0, &world), "read once a minute");
        assert!(past.all.iter().all(|bar| bar.moved.is_some_and(|moved| moved.bytes() > 0)));
        past.choose(Some(20));
        past.look(0, &world);
        assert_eq!(past.who.len(), world.apps.len());
        assert!(past.who.windows(2).all(|two| two[0].1.bytes() >= two[1].1.bytes()), "the most first");
        let sum: u64 = past.who.iter().map(|(_, moved)| moved.bytes()).sum();
        assert_eq!(Some(sum), past.all[20].moved.map(|moved| moved.bytes()));
        assert!(holds(past.all[20].span, NOW - 3 * 60) && !holds(past.all[20].span, NOW));
        // Beyond the last bar is all of it.
        past.choose(Some(99));
        past.look(0, &world);
        let sum: u64 = past.who.iter().map(|(_, moved)| moved.bytes()).sum();
        assert_eq!(Some(sum), past.sum().map(|moved| moved.bytes()));
        past.choose(Some(99));
        assert_eq!(past.chosen, None, "a second click goes back");
        past.look(3, &world);
        assert!(past.all[0].moved.is_none() && past.all[11].moved.is_some(), "not recorded is not nothing");
    }
}

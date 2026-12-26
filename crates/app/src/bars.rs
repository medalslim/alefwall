//! The bars on top of the Apps page: how much came and went in each hour, day or month, and
//! which apps it was.

use std::sync::TryLockError;

use alefwall_core::{diary::Day, hours::Span};
use alefwall_watch::kept::History;

use crate::{book::World, sample, when};

/// Which bars: 24 hours, a week, a month or a year.
pub const SPANS: usize = 4;

/// One bar, before it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub span: Span,
    /// None if nothing was recorded then.
    pub moved: Option<Day>,
    /// What stands under it, or nothing.
    pub label: String,
    pub name: String,
}

/// What the page shows of the past.
pub struct Past {
    history: Option<History>,
    pub all: Vec<Bar>,
    made: Option<(usize, u64)>,
    /// The time whose apps are listed. None is now.
    pub chosen: Option<Span>,
    /// Those apps, the most first.
    pub who: Vec<(usize, Day)>,
    told: Option<(Span, u64)>,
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
                2.. if at % 3 == 0 => clock(at),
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
            (Span::Days(from, to), name[..3].into(), format!("{name} {year}"))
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
        Self { history, all: Vec::new(), made: None, chosen: None, who: Vec::new(), told: None }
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
            let moved = history.diary.bars(&spans.iter().map(|(span, ..)| *span).collect::<Vec<_>>());
            self.all = spans.into_iter().zip(moved).map(|((span, label, name), moved)| Bar { span, moved, label, name }).collect();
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
        assert_eq!(hours.iter().filter(|(_, label, _)| !label.is_empty()).count(), 8);
        assert_eq!((of(1)[6].1.as_str(), of(1)[5].1.as_str(), of(1)[6].2.as_str()), ("Today", "Wed", "Thursday 31 December"));
        assert_eq!((of(2)[29].1.as_str(), of(2)[22].1.as_str()), ("Today", "24 Dec"));
        assert_eq!((of(3)[11].2.as_str(), of(3)[0].1.as_str()), ("December 2026", "Jan"));
        // They follow each other without a gap.
        for kind in 1..4 {
            assert!(of(kind).windows(2).all(|two| matches!((two[0].0, two[1].0), (Span::Days(_, to), Span::Days(from, _)) if from == to)));
        }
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

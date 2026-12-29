//! Which apps are active, which are online but quiet, and which others there are, and in what
//! order. Rows change places seldom, and never under the pointer.

use std::{collections::{HashMap, HashSet}, mem};

use crate::book::{App, World};

/// Bytes a second, on average, from which an app is active, and below which it no longer is.
const BEGINS: f64 = 500.0;
const ENDS: f64 = 100.0;
/// Seconds between two times that rows change places.
const EACH: f64 = 5.0;
/// So long, in seconds, an app stays where it is before it goes to a calmer heading.
const CALM: f64 = 10.0;
/// Minutes that an app stays in the list after it was online.
const EARLIER: u64 = 24 * 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum By {
    #[default]
    Busiest,
    Name,
    Groups,
}

/// Positions in the list of all apps, which never change.
#[derive(Debug, Default)]
pub struct Order {
    pub active: Vec<usize>,
    /// Connected, but next to nothing goes through.
    pub quiet: Vec<usize>,
    /// Online at some time today, or only waiting for others.
    pub earlier: Vec<usize>,
    /// Since when each app belongs under a calmer heading.
    calmer: HashMap<usize, f64>,
    by: By,
    at: Option<f64>,
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Active,
    Earlier,
    Quiet,
}

fn part(app: &App, was_active: bool, blocked: bool, now: u64) -> Option<Part> {
    let busy = match app.steady {
        Some(steady) => steady >= if was_active { ENDS } else { BEGINS },
        // Without amounts, a connection is all there is to go by.
        None => app.online,
    };
    if busy || blocked || app.unanswered {
        return Some(Part::Active);
    }
    if app.online && !app.to.is_empty() {
        return Some(Part::Quiet);
    }
    (app.online || app.last.is_some_and(|last| last + EARLIER > now)).then_some(Part::Earlier)
}

/// Only what is clearly busier goes up.
fn busier(one: &App, other: &App) -> bool {
    let of = |app: &App| app.steady.unwrap_or_default();
    of(one) > of(other) * 1.3 + 2_000.0
}

impl Order {
    /// `time` is in seconds. While the list is `held`, nothing moves, and new rows come last.
    pub fn sort(&mut self, world: &World, by: By, held: bool, time: f64, blocked: impl Fn(&App) -> bool) {
        let there: HashSet<_> = world.order.iter().copied().collect();
        for all in [&mut self.active, &mut self.earlier, &mut self.quiet] {
            all.retain(|app| there.contains(app));
        }
        let same = mem::replace(&mut self.by, by) == by;
        let wait = same && self.at.is_some_and(|at| held || (at..at + EACH).contains(&time));
        let active: HashSet<_> = self.active.iter().copied().collect();
        let quiet: HashSet<_> = self.quiet.iter().copied().collect();
        let known: HashSet<_> = self.earlier.iter().chain(&self.quiet).chain(&self.active).copied().collect();
        if !wait {
            [&mut self.earlier, &mut self.quiet].into_iter().for_each(Vec::clear);
        }
        let mut now = Vec::new();
        for &app in world.order.iter().filter(|app| !wait || !known.contains(app)) {
            let of = &world.apps[app];
            let new = part(of, active.contains(&app), blocked(of), world.minute);
            let was = if active.contains(&app) { Some(Part::Active) } else { quiet.contains(&app).then_some(Part::Quiet) };
            let calmer = was.is_some() && new != Some(Part::Active) && new != was;
            let since = if calmer { *self.calmer.entry(app).or_insert(time) } else { self.calmer.remove(&app); time };
            match if calmer && (since..since + CALM).contains(&time) { was } else { new } {
                Some(Part::Active) => now.push(app),
                Some(Part::Earlier) => self.earlier.push(app),
                Some(Part::Quiet) => self.quiet.push(app),
                None => {}
            }
        }
        if wait {
            self.active.extend(now);
            return;
        }
        let still: HashSet<_> = now.iter().copied().collect();
        self.active.retain(|app| still.contains(app));
        let mut new: Vec<_> = now.into_iter().filter(|app| !active.contains(app)).collect();
        new.sort_by(|&a, &b| world.apps[b].steady.partial_cmp(&world.apps[a].steady).unwrap_or(std::cmp::Ordering::Equal));
        self.active.extend(new);
        let name = |app: &usize| world.apps[*app].name.to_lowercase();
        self.quiet.sort_by_cached_key(name);
        if by == By::Name {
            self.active.sort_by_cached_key(name);
            self.earlier.sort_by_cached_key(name);
        } else {
            for at in 1..self.active.len() {
                let mut at = at;
                while at > 0 && busier(&world.apps[self.active[at]], &world.apps[self.active[at - 1]]) {
                    self.active.swap(at, at - 1);
                    at -= 1;
                }
            }
            self.earlier.sort_by_cached_key(|&app| (std::cmp::Reverse(world.apps[app].last), name(&app)));
        }
        self.at = Some(time);
    }

    /// The next look sorts at once.
    pub fn again(&mut self) {
        self.at = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 224_000_000;

    /// Apps with a name, an average, whether they have a connection, and when they were last active.
    fn world(apps: &[(&str, f64, bool, Option<u64>)]) -> World {
        let like = crate::sample::first().apps[0].clone();
        let app = |&(name, steady, online, last): &(&str, f64, bool, Option<u64>)| App { name: name.into(), key: name.into(), steady: Some(steady), online, last: last.map(|ago| NOW - ago), ..like.clone() };
        World { apps: apps.iter().map(app).collect(), order: (0..apps.len()).collect(), minute: NOW, ..World::default() }
    }

    fn sort(order: &mut Order, world: &World, held: bool, time: f64) {
        order.sort(world, By::Busiest, held, time, |_| false);
    }

    #[test]
    fn busiest_first_then_the_latest() {
        let world = world(&[("quiet", 0.0, true, None), ("slow", 900.0, true, None), ("old", 0.0, false, Some(90)), ("fast", 9e6, true, None), ("late", 40.0, true, Some(3)), ("gone", 0.0, false, Some(2_000))]);
        let mut order = Order::default();
        sort(&mut order, &world, false, 0.0);
        assert_eq!((&*order.active, &*order.earlier, &*order.quiet), (&[3, 1][..], &[2][..], &[4, 0][..]));
        order.sort(&world, By::Name, false, 0.1, |app| app.name == "gone");
        assert_eq!((&*order.active, &*order.earlier), (&[3, 5, 1][..], &[2][..]), "another order comes at once");
    }

    #[test]
    fn rows_move_seldom_and_only_for_a_clear_difference() {
        let mut order = Order::default();
        let of = |a: f64, b: f64| world(&[("a", a, true, None), ("b", b, true, None)]);
        sort(&mut order, &of(50_000.0, 40_000.0), false, 0.0);
        assert_eq!(order.active, [0, 1]);
        sort(&mut order, &of(50_000.0, 900_000.0), false, 4.9);
        assert_eq!(order.active, [0, 1], "too soon");
        sort(&mut order, &of(50_000.0, 60_000.0), false, 5.0);
        assert_eq!(order.active, [0, 1], "hardly more");
        sort(&mut order, &of(50_000.0, 90_000.0), true, 60.0);
        assert_eq!(order.active, [0, 1], "someone points at it");
        sort(&mut order, &of(50_000.0, 90_000.0), false, 61.0);
        assert_eq!(order.active, [1, 0]);
        // One that has nearly stopped stays a little.
        sort(&mut order, &of(150.0, 90_000.0), false, 70.0);
        assert_eq!(order.active, [1, 0]);
        // And one that has stopped stays for ten seconds more, unless it starts again.
        sort(&mut order, &of(50.0, 90_000.0), false, 80.0);
        assert_eq!(order.active, [1, 0]);
        sort(&mut order, &of(50.0, 90_000.0), false, 86.0);
        assert_eq!(order.active, [1, 0]);
        sort(&mut order, &of(50.0, 90_000.0), false, 92.0);
        assert_eq!((&*order.active, &*order.quiet), (&[1][..], &[0][..]));
        sort(&mut order, &of(900.0, 90_000.0), false, 98.0);
        assert_eq!(order.active, [1, 0], "what begins is shown at once");
        sort(&mut order, &of(50.0, 90_000.0), false, 104.0);
        sort(&mut order, &of(900.0, 90_000.0), false, 110.0);
        sort(&mut order, &of(50.0, 90_000.0), false, 116.0);
        assert_eq!(order.active, [1, 0], "the ten seconds begin anew");
    }

    #[test]
    fn what_is_new_comes_last_while_the_list_is_held() {
        let mut order = Order::default();
        sort(&mut order, &world(&[("a", 9e3, true, None)]), false, 0.0);
        let more = world(&[("a", 0.0, true, None), ("b", 9e6, true, None), ("c", 0.0, true, None)]);
        sort(&mut order, &more, true, 30.0);
        assert_eq!((&*order.active, &*order.quiet), (&[0, 1][..], &[2][..]));
        // One that has become part of another is gone at once.
        let mut fewer = more;
        fewer.order = vec![1, 2];
        sort(&mut order, &fewer, true, 31.0);
        assert_eq!(order.active, [1]);
    }

    #[test]
    fn hundreds_of_apps_take_no_time() {
        let all: Vec<_> = (0..600).map(|n| ("app", f64::from(n * 7919 % 600) * 10_000.0, true, None)).collect();
        let world = world(&all);
        let (mut order, begin) = (Order::default(), std::time::Instant::now());
        (0..50).for_each(|turn| sort(&mut order, &world, false, f64::from(turn) * 10.0));
        assert!(begin.elapsed().as_millis() < 500 && order.active.len() == 599, "{} in {:?}", order.active.len(), begin.elapsed());
    }
}

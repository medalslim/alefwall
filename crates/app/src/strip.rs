//! The strip about the last hour of an app: when it was online, and when it was blocked.

use std::collections::{HashMap, HashSet};

/// Minutes in the strip.
const LONG: u64 = 60;

/// In which minutes each app was blocked, as far as this window saw it. Never written down.
#[derive(Default)]
pub struct Held {
    minutes: HashMap<String, Vec<u64>>,
    at: u64,
}

impl Held {
    /// Notes who is blocked in this minute.
    pub fn note<'a>(&mut self, minute: u64, blocked: impl Iterator<Item = &'a str>) {
        for key in blocked {
            let minutes = self.minutes.entry(key.into()).or_default();
            if minutes.last() != Some(&minute) {
                minutes.push(minute);
            }
        }
        if self.at != minute {
            self.at = minute;
            // A changed clock can leave some that are still to come.
            self.minutes.values_mut().for_each(|minutes| minutes.retain(|&one| one <= minute && one + LONG > minute));
            self.minutes.retain(|_, minutes| !minutes.is_empty());
        }
    }

    fn of(&self, key: &str) -> HashSet<u64> {
        self.minutes.get(key).into_iter().flatten().copied().collect()
    }

    pub fn forget(&mut self) {
        self.minutes.clear();
    }
}

/// A piece of the strip, from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub from: f32,
    pub size: f32,
    pub blocked: bool,
}

/// The pieces, and how many minutes the app was online and blocked. `levels` are from an hour
/// ago until now, and only above 0 if it was online. What isn't known stays empty.
pub fn strip(levels: &[f32], held: &Held, key: &str, now: u64) -> (Vec<Piece>, [usize; 2]) {
    let blocked = held.of(key);
    let state = |at: u64| {
        // A minute in which it was blocked is never shown as online.
        if (now + at + 1).checked_sub(LONG).is_some_and(|minute| blocked.contains(&minute)) {
            return Some(true);
        }
        (*levels.get(at as usize * levels.len() / LONG as usize)? > 0.0).then_some(false)
    };
    let (mut pieces, mut sum): (Vec<Piece>, _) = (Vec::new(), [0; 2]);
    let one = 1.0 / LONG as f32;
    let mut before = None;
    for at in 0..LONG {
        let now = state(at);
        if let Some(blocked) = now {
            sum[usize::from(blocked)] += 1;
            match pieces.last_mut() {
                Some(last) if before == now => last.size += one,
                _ => pieces.push(Piece { from: at as f32 * one, size: one, blocked }),
            }
        }
        before = now;
    }
    (pieces, sum)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strip_shows_online_blocked_and_nothing() {
        let mut held = Held::default();
        for minute in 987..=1000 {
            held.note(minute, ["a"].into_iter());
            held.note(minute, ["a"].into_iter());
        }
        // Five minutes each: nothing known, offline, online until the end.
        let mut levels = vec![1.0; 12];
        (levels[0], levels[1]) = (-1.0, 0.0);
        let (pieces, sum) = strip(&levels, &held, "a", 1000);
        assert_eq!(sum, [36, 14]);
        let whole: Vec<_> = pieces.iter().map(|piece| ((piece.from * 60.0).round(), (piece.size * 60.0).round(), piece.blocked)).collect();
        assert_eq!(whole, [(10.0, 36.0, false), (46.0, 14.0, true)]);
        assert_eq!(strip(&levels, &held, "b", 1000).1, [50, 0], "another app wasn't blocked");
        assert_eq!(strip(&[], &held, "b", 1000), (vec![], [0, 0]));
        assert_eq!(strip(&[], &held, "a", 3).1, [0, 0], "soon after the beginning of time");
    }

    #[test]
    fn only_the_last_hour_is_kept() {
        let mut held = Held::default();
        (0..200).for_each(|minute| held.note(minute, ["a"].into_iter()));
        assert_eq!(held.minutes["a"].len(), 60);
        held.note(230, std::iter::empty());
        assert_eq!(strip(&[0.0; 12], &held, "a", 230).1, [0, 29]);
        held.note(100, std::iter::empty());
        assert!(held.minutes.is_empty(), "the clock went back");
        held.note(100, ["a"].into_iter());
        held.forget();
        assert!(held.minutes.is_empty());
    }
}

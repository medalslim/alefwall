//! Decides when to tell the person about something, so that repeats and things
//! that flip on and off never become a flood. Not connected to anything yet.

use std::{collections::HashMap, time::Duration};

const FIRST_WAIT: Duration = Duration::from_secs(60);
const LONGEST_WAIT: Duration = Duration::from_secs(60 * 60);
/// Subjects remembered at once. The one unheard of for longest makes room.
const MOST_SUBJECTS: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub subject: String,
    /// The latest state, such as "blocked" or "allowed".
    pub state: String,
    /// How many events this one notice stands for.
    pub count: u32,
    /// The state changed back and forth, so say "keeps changing".
    pub flipping: bool,
}

struct Group {
    state: String,
    last_event: Duration,
    last_shown: Duration,
    wait: Duration,
    held: u32,
    changes: u32,
}

/// All times are measured from any fixed start, such as when the app opened.
#[derive(Default)]
pub struct Notices(HashMap<String, Group>);

impl Notices {
    /// Something happened. Returns a notice only if it should be shown now.
    pub fn event(&mut self, subject: &str, state: &str, now: Duration) -> Option<Notice> {
        if let Some(group) = self.0.get_mut(subject) {
            // Quiet for longer than its wait: treat it as new again.
            if group.held > 0 || now.saturating_sub(group.last_event) <= group.wait {
                group.held += 1;
                group.changes += u32::from(group.state != state);
                group.state = state.into();
                group.last_event = now;
                return group.show_if_due(subject, now);
            }
        } else if self.0.len() == MOST_SUBJECTS {
            let oldest = self.0.iter().min_by_key(|(_, g)| g.last_event);
            let oldest = oldest.map(|(subject, _)| subject.clone());
            oldest.map(|subject| self.0.remove(&subject));
        }
        let group = Group {
            state: state.into(),
            last_event: now,
            last_shown: now,
            wait: FIRST_WAIT,
            held: 0,
            changes: 0,
        };
        self.0.insert(subject.into(), group);
        let (subject, state) = (subject.into(), state.into());
        Some(Notice {
            subject,
            state,
            count: 1,
            flipping: false,
        })
    }

    /// Notices that were held back and are due now, so the last state is never lost.
    pub fn due(&mut self, now: Duration) -> Vec<Notice> {
        self.0
            .iter_mut()
            .filter_map(|(subject, group)| group.show_if_due(subject, now))
            .collect()
    }
}

impl Group {
    fn show_if_due(&mut self, subject: &str, now: Duration) -> Option<Notice> {
        if self.held == 0 || now.saturating_sub(self.last_shown) < self.wait {
            return None;
        }
        let notice = Notice {
            subject: subject.into(),
            state: self.state.clone(),
            count: self.held,
            flipping: self.changes > 1,
        };
        // Still going on, so wait twice as long before the next one.
        self.wait = (self.wait * 2).min(LONGEST_WAIT);
        (self.last_shown, self.held, self.changes) = (now, 0, 0);
        Some(notice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn first_is_shown_and_repeats_are_grouped() {
        let mut notices = Notices::default();
        assert_eq!(notices.event("Steam", "blocked", at(0)).unwrap().count, 1);
        for second in 1..60 {
            assert_eq!(notices.event("Steam", "blocked", at(second)), None);
        }
        let grouped = notices.due(at(60));
        assert_eq!(
            (grouped.len(), grouped[0].count, grouped[0].flipping),
            (1, 59, false)
        );
        assert!(notices.due(at(10_000)).is_empty());
    }

    #[test]
    fn flipping_slows_down_and_keeps_the_last_state() {
        let mut notices = Notices::default();
        let mut shown = 0;
        // On and off every second for a whole day.
        for second in 0..86_400 {
            let state = if second % 2 == 0 { "on" } else { "off" };
            if let Some(notice) = notices.event("VPN", state, at(second)) {
                assert!(second == 0 || notice.flipping);
                shown += 1;
            }
        }
        assert!((20..=35).contains(&shown), "{shown}");
        assert_eq!(notices.due(at(200_000))[0].state, "off");
    }

    #[test]
    fn subjects_are_separate_and_quiet_ones_start_again() {
        let mut notices = Notices::default();
        assert!(notices.event("Steam", "blocked", at(0)).is_some());
        assert!(notices.event("Chrome", "blocked", at(1)).is_some());
        assert_eq!(notices.event("Steam", "blocked", at(500)).unwrap().count, 1);
    }

    #[test]
    fn memory_is_limited() {
        let mut notices = Notices::default();
        for i in 0..5_000 {
            notices.event(&i.to_string(), "blocked", at(i));
        }
        assert_eq!(notices.0.len(), MOST_SUBJECTS);
    }
}

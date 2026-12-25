//! Turns a problem with another program into one short card with at most two
//! choices. Only one card shows at a time. Connected to sample cases only.

/// Most serious first: this order decides which card shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Conflict {
    MullvadBlocking,
    RulesChanged,
    MullvadOff,
    SecondFirewall,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Card {
    pub title: &'static str,
    pub sentence: &'static str,
    /// The suggested choice.
    pub main: &'static str,
    /// Always means "leave it for now".
    pub later: &'static str,
}

impl Conflict {
    pub fn card(self) -> Card {
        let (title, sentence, main, later) = match self {
            Self::MullvadBlocking => (
                "Mullvad is blocking the internet",
                "It lost its connection and is keeping you private.",
                "Open Mullvad",
                "Wait",
            ),
            Self::RulesChanged => (
                "Another program changed Alefwall's rules",
                "Some of your choices may not work until they are put back.",
                "Put them back",
                "Not now",
            ),
            Self::MullvadOff => (
                "Mullvad is off",
                "Your apps are using your normal connection.",
                "Open Mullvad",
                "Leave it off",
            ),
            Self::SecondFirewall => (
                "Another firewall is on too",
                "It may block apps that you allow here.",
                "Show me",
                "That's fine",
            ),
        };
        Card {
            title,
            sentence,
            main,
            later,
        }
    }
}

/// The conflicts there are now, and those the person has set aside.
#[derive(Default)]
pub struct Conflicts {
    now: Vec<Conflict>,
    set_aside: Vec<Conflict>,
}

impl Conflicts {
    /// Call with everything found at the latest check. One that was set aside only
    /// comes back after it has gone away and happened again.
    pub fn update(&mut self, found: &[Conflict]) {
        self.set_aside.retain(|old| found.contains(old));
        self.now = found.to_vec();
    }

    pub fn set_aside(&mut self, conflict: Conflict) {
        if !self.set_aside.contains(&conflict) {
            self.set_aside.push(conflict);
        }
    }

    /// The single one to show.
    pub fn showing(&self) -> Option<Conflict> {
        self.now
            .iter()
            .filter(|c| !self.set_aside.contains(c))
            .min()
            .copied()
    }
}

#[cfg(test)]
mod tests {
    use super::{Conflict::*, *};

    #[test]
    fn one_at_a_time_most_serious_first() {
        let mut conflicts = Conflicts::default();
        assert_eq!(conflicts.showing(), None);
        conflicts.update(&[SecondFirewall, MullvadOff, MullvadBlocking, RulesChanged]);
        for expected in [MullvadBlocking, RulesChanged, MullvadOff, SecondFirewall] {
            assert_eq!(conflicts.showing(), Some(expected));
            conflicts.set_aside(expected);
        }
        assert_eq!(conflicts.showing(), None);
    }

    #[test]
    fn set_aside_stays_quiet_until_it_happens_again() {
        let mut conflicts = Conflicts::default();
        conflicts.update(&[MullvadOff]);
        conflicts.set_aside(MullvadOff);
        conflicts.update(&[MullvadOff]);
        assert_eq!(conflicts.showing(), None);
        conflicts.update(&[]);
        conflicts.update(&[MullvadOff]);
        assert_eq!(conflicts.showing(), Some(MullvadOff));
    }

    #[test]
    fn cards_stay_short() {
        for conflict in [MullvadBlocking, RulesChanged, MullvadOff, SecondFirewall] {
            let card = conflict.card();
            assert!(card.title.len() <= 42 && !card.title.contains('.'));
            assert!(card.sentence.len() <= 60 && card.sentence.matches('.').count() == 1);
            assert!(card.main.len() <= 14 && card.later.len() <= 14);
        }
    }
}

//! What the guard said last, in plain words, for the window and the icon near the clock. It
//! never says more than the guard did.

use alefwall_guard::wire::{Big, Notice, Order, State, Status};
use alefwall_rules::Mode;
use alefwall_service::link::Trouble;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Guarding {
    /// There is no guard here, so nothing can be blocked.
    #[default]
    None,
    Asking,
    Said(Status),
    Away,
    Stranger { runs: bool },
}

/// The four states that have a colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    Off,
    Problem,
    On,
    Paused,
}

/// What the one button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    TurnOn,
    /// Blocking was just turned on, and everything still works.
    Keep,
    Pause,
    Resume,
}

impl Button {
    pub fn words(self) -> &'static str {
        match self {
            Self::TurnOn => "Turn on",
            Self::Keep => "Yes, keep blocking",
            Self::Pause => "Pause for 5 minutes",
            Self::Resume => "Resume now",
        }
    }

    pub fn order(self) -> Order {
        match self {
            Self::TurnOn => Order::TurnOn { mode: Mode::BlockChosen },
            Self::Keep => Order::Confirm,
            Self::Pause => Order::Propose(Big::Pause),
            Self::Resume => Order::Resume,
        }
    }
}

impl Guarding {
    /// `runs` is asked only if somebody else answered: whether Windows runs the guard all the same.
    pub fn from(answer: Result<Status, Trouble>, runs: impl FnOnce() -> bool) -> Self {
        match answer {
            // In whole minutes, so that there is something new to show only once a minute.
            Ok(status) => Self::Said(Status { state: match status.state { State::Paused(left) => State::Paused(whole(left)), other => other }, pause_in: whole(status.pause_in), ..status }),
            Err(Trouble::Away) => Self::Away,
            Err(_) => Self::Stranger { runs: runs() },
        }
    }

    pub fn light(self) -> Light {
        match self {
            Self::None | Self::Asking => Light::Off,
            Self::Away | Self::Stranger { .. } => Light::Problem,
            // Somebody chose what to block, and it isn't blocked.
            Self::Said(status) if status.state == State::Off && status.unread() => Light::Problem,
            Self::Said(status) => match status.state {
                State::Off => Light::Off,
                State::On => Light::On,
                State::Paused(_) => Light::Paused,
                State::Problem => Light::Problem,
            },
        }
    }

    pub fn title(self) -> &'static str {
        match self.light() {
            _ if self == Self::Asking => "Asking Alefwall",
            Light::Off => "Alefwall is off",
            Light::On => "Alefwall is on",
            Light::Paused => "Alefwall is paused",
            Light::Problem => "Alefwall has a problem",
        }
    }

    /// Seconds until blocking turns itself off, if this person can confirm it.
    pub fn asks(self) -> Option<u64> {
        match self {
            Self::Said(status) if status.may_confirm && status.state == State::On => status.unconfirmed,
            _ => None,
        }
    }

    /// The one fact that goes with it.
    pub fn fact(self) -> String {
        match self {
            Self::Asking => String::new(),
            Self::None => "Nothing is blocked".into(),
            Self::Away => "The guard isn't answering".into(),
            Self::Stranger { .. } => "Another program answered for the guard".into(),
            Self::Said(status) => match status.state {
                State::Off if status.unread() => "Your rules can't be read, so nothing is blocked".into(),
                State::Off => "Nothing is blocked".into(),
                State::Paused(left) => format!("Blocking is back in {}", minutes(left)),
                State::Problem => "Apps aren't being blocked right now".into(),
                State::On if status.unconfirmed.is_some() => "Turns itself off in a minute if nobody confirms it".into(),
                State::On if status.mode == Mode::AskFirst => "Only apps you allowed can go online".into(),
                State::On => match (status.blocks.saturating_sub(status.unheld), status.unheld) {
                    (0, 0) if !status.shield.is_off() => "Only the privacy shield blocks".into(),
                    (0, 0) => "No app is blocked yet".into(),
                    (0, loose) => format!("{} can't be blocked", apps(loose)),
                    (1, 0) => "1 app is blocked".into(),
                    (more, 0) => format!("{more} apps are blocked"),
                    (held, loose) => format!("{} blocked, {loose} can't be", apps(held)),
                },
            },
        }
    }

    pub fn button(self) -> Option<Button> {
        let Self::Said(status) = self else { return None };
        match status.state {
            // Turning it on would have to change them.
            State::Off if status.notice == Some(Notice::NewerRules) => None,
            State::Off => Some(Button::TurnOn),
            State::On if status.unconfirmed.is_some() => self.asks().map(|_| Button::Keep),
            State::On if status.pause_in == 0 => Some(Button::Pause),
            State::Paused(_) => Some(Button::Resume),
            State::On | State::Problem => None,
        }
    }

    /// What "Turn off" does, while there is something to turn off. Windows asks first, except
    /// for blocking that was just turned on and that this person hasn't confirmed yet.
    pub fn off(self) -> Option<Order> {
        match self {
            _ if self.asks().is_some() => Some(Order::TakeBack),
            Self::Said(status) if status.state != State::Off => Some(Order::Propose(Big::TurnOff)),
            _ => None,
        }
    }

    /// Set while there is a reason to wait before the next short pause.
    pub fn wait(self) -> Option<String> {
        match self {
            Self::Said(Status { state: State::On, pause_in: wait @ 1.., .. }) => Some(format!("Pause works again in {}", minutes(wait))),
            _ => None,
        }
    }
}

fn apps(count: u32) -> String {
    if count == 1 { "1 app".into() } else { format!("{count} apps") }
}

fn whole(seconds: u64) -> u64 {
    seconds.div_ceil(60) * 60
}

/// Rounded up, so that it never says "0 minutes".
pub fn minutes(seconds: u64) -> String {
    match seconds.div_ceil(60).max(1) {
        1 => "1 minute".into(),
        minutes => format!("{minutes} minutes"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(state: State, blocks: u32, pause_in: u64) -> Guarding {
        let mode = if state == State::Off { Mode::Off } else { Mode::BlockChosen };
        Guarding::Said(Status { state, mode, rules: blocks, blocks, unheld: 0, pause_in, always_asks: false, unconfirmed: None, may_confirm: false, notice: None, shield: Default::default(), shield_loose: Default::default() })
    }

    #[test]
    fn what_cannot_be_blocked_is_not_counted_as_blocked() {
        for (blocks, unheld, fact) in [(1, 1, "1 app can't be blocked"), (3, 2, "1 app blocked, 2 can't be"), (5, 1, "4 apps blocked, 1 can't be"), (2, 2, "2 apps can't be blocked")] {
            let status = Status { state: State::On, mode: Mode::BlockChosen, rules: blocks, blocks, unheld, pause_in: 0, notice: None, shield: Default::default(), shield_loose: Default::default(), unconfirmed: None, may_confirm: false, always_asks: false };
            assert_eq!(Guarding::Said(status).fact(), fact);
        }
        let shield = alefwall_rules::Shield { reports: true, ..Default::default() };
        let status = Status { state: State::On, mode: Mode::BlockChosen, rules: 0, blocks: 0, unheld: 0, pause_in: 0, notice: None, shield, shield_loose: Default::default(), unconfirmed: None, may_confirm: false, always_asks: false };
        assert_eq!(Guarding::Said(status).fact(), "Only the privacy shield blocks");
        assert_eq!(Guarding::Said(Status { state: State::Off, ..status }).fact(), "Nothing is blocked");
    }

    #[test]
    fn rules_that_cannot_be_read_are_a_problem() {
        let of = |state, notice| match said(state, 0, 0) { Guarding::Said(status) => Guarding::Said(Status { notice: Some(notice), ..status }), other => other };
        for (notice, button) in [(Notice::NewerRules, None), (Notice::LostRules, Some(Button::TurnOn))] {
            let bad = of(State::Off, notice);
            assert_eq!((bad.light(), bad.fact().as_str(), bad.button()), (Light::Problem, "Your rules can't be read, so nothing is blocked", button));
            assert_eq!(of(State::On, notice).light(), Light::On);
        }
        for notice in [Notice::WasReset, Notice::NoReset, Notice::Unconfirmed, Notice::TakenBack, Notice::OlderRules, Notice::SomeRules] {
            assert_eq!(of(State::Off, notice).light(), Light::Off, "nobody has to be told in red");
        }
    }

    #[test]
    fn it_claims_no_more_than_the_guard_said() {
        for (guarding, title, fact) in [
            (Guarding::None, "Alefwall is off", "Nothing is blocked"),
            (said(State::Off, 3, 0), "Alefwall is off", "Nothing is blocked"),
            (said(State::On, 0, 0), "Alefwall is on", "No app is blocked yet"),
            (said(State::On, 1, 0), "Alefwall is on", "1 app is blocked"),
            (said(State::Paused(241), 1, 9), "Alefwall is paused", "Blocking is back in 5 minutes"),
            (said(State::Paused(0), 1, 9), "Alefwall is paused", "Blocking is back in 1 minute"),
            (said(State::Problem, 2, 0), "Alefwall has a problem", "Apps aren't being blocked right now"),
            (Guarding::Away, "Alefwall has a problem", "The guard isn't answering"),
        ] {
            assert_eq!((guarding.title(), guarding.fact().as_str()), (title, fact));
        }
        for other in [Guarding::None, Guarding::Asking, Guarding::Away, Guarding::Stranger { runs: true }, said(State::Problem, 1, 0)] {
            assert!(other.light() != Light::On && other.button().is_none() && !other.fact().contains("is blocked."));
        }
    }

    #[test]
    fn blocking_that_nobody_has_confirmed_says_so() {
        let Guarding::Said(status) = said(State::On, 1, 0) else { panic!() };
        let new = |may_confirm| Guarding::Said(Status { unconfirmed: Some(42), may_confirm, ..status });
        assert_eq!((new(true).fact().as_str(), new(true).button(), new(true).asks()), ("Turns itself off in a minute if nobody confirms it", Some(Button::Keep), Some(42)));
        assert_eq!((new(false).button(), new(false).asks()), (None, None), "another person's question");
        assert_eq!((new(true).off(), new(false).off()), (Some(Order::TakeBack), Some(Order::Propose(Big::TurnOff))), "only the own one without Windows' question");
    }

    #[test]
    fn it_can_be_turned_off_wherever_it_can_be_paused() {
        for on in [said(State::On, 0, 0), said(State::On, 1, 2_401), said(State::Paused(3), 0, 100), said(State::Problem, 1, 0)] {
            assert_eq!(on.off(), Some(Order::Propose(Big::TurnOff)));
        }
        for nothing in [Guarding::None, Guarding::Asking, Guarding::Away, Guarding::Stranger { runs: true }, said(State::Off, 2, 0)] {
            assert_eq!(nothing.off(), None);
        }
    }

    #[test]
    fn one_button_at_a_time() {
        assert_eq!(said(State::Off, 0, 0).button(), Some(Button::TurnOn));
        assert_eq!(said(State::On, 0, 0).button(), Some(Button::Pause));
        assert_eq!(said(State::Paused(3), 0, 100).button(), Some(Button::Resume));
        let soon = said(State::On, 0, 2_401);
        assert_eq!((soon.button(), soon.wait().unwrap().as_str()), (None, "Pause works again in 41 minutes"));
    }
}

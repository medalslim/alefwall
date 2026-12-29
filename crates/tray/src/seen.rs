//! What the two services said last, in plain words. It never says more than they did.

use alefwall_service::{link::Trouble, wire::Status};
use alefwall_tray::{guarding::{Guarding, Light}, vpn::Vpn};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seen {
    /// Not asked yet.
    Nothing,
    Said(Status),
    /// No answer, and the time of the last one.
    Away(Option<String>),
    Stranger,
    NotInstalled,
}

impl Seen {
    pub fn from(answer: Result<Status, Trouble>, installed: bool, last: Option<String>) -> Self {
        match answer {
            // The time since the start changes always and isn't shown.
            Ok(status) => Self::Said(Status { seconds: 0, ..status }),
            Err(Trouble::Away) if !installed => Self::NotInstalled,
            Err(Trouble::Away) => Self::Away(last),
            Err(_) => Self::Stranger,
        }
    }

    /// What is wrong, if anything is.
    pub fn problem(&self) -> Option<String> {
        Some(match self {
            Self::Nothing | Self::Said(Status { saves: true, events: true, .. }) => return None,
            Self::Said(Status { saves: false, .. }) => "It can't save your history".into(),
            Self::Said(_) => "It can't count data".into(),
            Self::Away(None) => "The service isn't answering".into(),
            Self::Away(Some(last)) => format!("The service isn't answering since {last}"),
            Self::Stranger => "Another program answered in place of the service".into(),
            Self::NotInstalled => "The service isn't installed".into(),
        })
    }
}

/// Everything the icon shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Now {
    pub seen: Seen,
    pub guarding: Guarding,
    pub vpn: Vpn,
}

impl Now {
    pub fn light(&self) -> Light {
        if self.seen.problem().is_some() { Light::Problem } else { self.guarding.light() }
    }

    /// The first line of the menu.
    pub fn state(&self) -> &'static str {
        match self.light() {
            Light::Problem => "Alefwall has a problem",
            _ if self.seen == Seen::Nothing => "Asking the service",
            _ => self.guarding.title(),
        }
    }

    /// Shown when the mouse is over the icon, with one fact in each line.
    pub fn tip(&self) -> String {
        let problem = self.seen.problem();
        // What the guard does goes on, whatever is wrong with the other service.
        let guard = (self.seen != Seen::Nothing && (problem.is_none() || self.guarding.light() != Light::Off)).then(|| self.guarding.fact());
        let vpn = vpn_words(self.vpn).map(Into::into);
        [Some(self.state().into()), problem, guard, vpn].into_iter().flatten().filter(|line| !line.is_empty()).collect::<Vec<String>>().join("\n")
    }
}

/// Nothing if it isn't known.
pub fn vpn_words(vpn: Vpn) -> Option<&'static str> {
    match vpn {
        Vpn::On => Some("VPN on"),
        Vpn::Part => Some("VPN on for some traffic"),
        Vpn::Off => Some("VPN off"),
        Vpn::Blocking => Some("VPN not connected"),
        Vpn::Missing | Vpn::Unknown | Vpn::Connecting => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alefwall_guard::wire::{State, Status as Guard};
    use alefwall_rules::Mode;

    fn tip(seen: &Seen, guarding: Guarding, vpn: Vpn) -> String {
        Now { seen: seen.clone(), guarding, vpn }.tip()
    }

    #[test]
    fn it_says_what_the_guard_said() {
        let well = Seen::Said(Status { events: true, saves: true, brought: true, missed: false, seconds: 0 });
        let on = Guarding::Said(Guard { state: State::On, mode: Mode::BlockChosen, rules: 2, blocks: 2, unheld: 0, pause_in: 0, notice: None, shield: Default::default(), shield_loose: Default::default(), unconfirmed: None, may_confirm: false, always_asks: false });
        assert_eq!(tip(&well, on, Vpn::On), "Alefwall is on\n2 apps are blocked\nVPN on");
        assert_eq!(tip(&Seen::Away(None), on, Vpn::On), "Alefwall has a problem\nThe service isn't answering\n2 apps are blocked\nVPN on");
        assert_eq!(tip(&well, Guarding::Away, Vpn::Unknown), "Alefwall has a problem\nThe guard isn't answering");
        assert_eq!(Now { seen: well, guarding: on, vpn: Vpn::On }.light(), Light::On);
        assert!(tip(&Seen::Stranger, Guarding::Stranger { runs: true }, Vpn::Off).encode_utf16().count() < 128);
    }

    #[test]
    fn it_says_what_the_service_said() {
        let well = Status { events: true, saves: true, brought: true, missed: false, seconds: 70 };
        let said = |status| Seen::from(Ok(status), true, None);
        assert_eq!(tip(&said(well), Guarding::None, Vpn::On), "Alefwall is off\nNothing is blocked\nVPN on");
        assert_eq!(tip(&said(well), Guarding::None, Vpn::Off), "Alefwall is off\nNothing is blocked\nVPN off");
        assert_eq!(tip(&said(well), Guarding::None, Vpn::Unknown), "Alefwall is off\nNothing is blocked");
        assert_eq!(said(well), said(Status { seconds: 80, ..well }), "nothing to show anew");
        assert!(said(Status { events: false, ..well }).problem().unwrap().contains("can't count"));
        assert!(said(Status { saves: false, ..well }).problem().unwrap().contains("can't save"));
        let away = Seen::from(Err(Trouble::Away), true, Some("14:05".into()));
        assert_eq!(tip(&away, Guarding::None, Vpn::Missing), "Alefwall has a problem\nThe service isn't answering since 14:05");
        assert_eq!(Seen::from(Err(Trouble::Away), false, None), Seen::NotInstalled);
        assert_eq!(Seen::from(Err(Trouble::Stranger), true, None), Seen::Stranger);
        assert_eq!(Seen::from(Err(Trouble::Nonsense), true, None), Seen::Stranger);
        for seen in [Seen::Nothing, said(well), away, Seen::Away(None), Seen::Stranger, Seen::NotInstalled] {
            let words = tip(&seen, Guarding::None, Vpn::Off);
            assert!(!words.contains("protect") && !words.contains("safe") && !words.contains(" on"), "{words}");
            // Windows shows 127 at most.
            for vpn in [Vpn::On, Vpn::Part, Vpn::Off, Vpn::Blocking, Vpn::Missing] {
                let tip = tip(&seen, Guarding::None, vpn);
                assert!(tip.encode_utf16().count() < 128, "{tip}");
            }
        }
    }
}

//! What the service said last, in plain words. It never says more than the service did.

use alefwall_service::{link::Trouble, wire::Status};
use alefwall_tray::vpn::Vpn;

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

    /// The first line of the menu.
    pub fn state(&self) -> &'static str {
        match self {
            Self::Nothing => "Asking the service",
            _ if self.problem().is_some() => "Alefwall has a problem",
            _ => "Alefwall is off",
        }
    }

    /// Shown when the mouse is over the icon, with one fact in each line.
    pub fn tip(&self, vpn: Vpn) -> String {
        let fact = match self {
            Self::Nothing => None,
            _ => Some(self.problem().unwrap_or("Nothing is blocked".into())),
        };
        let vpn = vpn_words(vpn).map(Into::into);
        [Some(self.state().into()), fact, vpn].into_iter().flatten().collect::<Vec<String>>().join("\n")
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

    #[test]
    fn it_says_what_the_service_said() {
        let well = Status { events: true, saves: true, brought: true, missed: false, seconds: 70 };
        let said = |status| Seen::from(Ok(status), true, None);
        assert_eq!(said(well).tip(Vpn::On), "Alefwall is off\nNothing is blocked\nVPN on");
        assert_eq!(said(well).tip(Vpn::Off), "Alefwall is off\nNothing is blocked\nVPN off");
        assert_eq!(said(well).tip(Vpn::Unknown), "Alefwall is off\nNothing is blocked");
        assert_eq!(said(well), said(Status { seconds: 80, ..well }), "nothing to show anew");
        assert!(said(Status { events: false, ..well }).problem().unwrap().contains("can't count"));
        assert!(said(Status { saves: false, ..well }).problem().unwrap().contains("can't save"));
        let away = Seen::from(Err(Trouble::Away), true, Some("14:05".into()));
        assert_eq!(away.tip(Vpn::Missing), "Alefwall has a problem\nThe service isn't answering since 14:05");
        assert_eq!(Seen::from(Err(Trouble::Away), false, None), Seen::NotInstalled);
        assert_eq!(Seen::from(Err(Trouble::Stranger), true, None), Seen::Stranger);
        assert_eq!(Seen::from(Err(Trouble::Nonsense), true, None), Seen::Stranger);
        for seen in [Seen::Nothing, said(well), away, Seen::Away(None), Seen::Stranger, Seen::NotInstalled] {
            let tip = seen.tip(Vpn::Off);
            assert!(!tip.contains("protect") && !tip.contains("safe") && !tip.contains(" on"), "{tip}");
            // Windows shows 127 at most.
            for vpn in [Vpn::On, Vpn::Part, Vpn::Off, Vpn::Blocking, Vpn::Missing] {
                let tip = seen.tip(vpn);
                assert!(tip.encode_utf16().count() < 128, "{tip}");
            }
        }
    }
}

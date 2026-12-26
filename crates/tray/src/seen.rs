//! What the service said last, in plain words. It never says more than the service did.

use alefwall_service::{link::Trouble, wire::Status};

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

    pub fn is_well(&self) -> bool {
        matches!(self, Self::Said(_))
    }

    /// The first line of the menu.
    pub fn words(&self) -> String {
        match self {
            Self::Nothing => "Asking the service".into(),
            Self::Said(Status { saves: false, .. }) => "Watching, but it can't save your history".into(),
            Self::Said(Status { events: false, .. }) => "Watching connections. Data can't be counted".into(),
            Self::Said(Status { missed: true, .. }) => "Watching. Some activity was missed".into(),
            Self::Said(_) => "Watching".into(),
            Self::Away(None) => "The service isn't answering".into(),
            Self::Away(Some(last)) => format!("The service isn't answering since {last}"),
            Self::Stranger => "Another program answered, so Alefwall stopped listening".into(),
            Self::NotInstalled => "The service isn't installed".into(),
        }
    }

    /// Shown when the mouse is over the icon.
    pub fn tip(&self) -> String {
        format!("Alefwall\n{}", self.words())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_what_the_service_said() {
        let well = Status { events: true, saves: true, brought: true, missed: false, seconds: 70 };
        let said = |status| Seen::from(Ok(status), true, None);
        assert_eq!(said(well).words(), "Watching");
        assert_eq!(said(well), said(Status { seconds: 80, ..well }), "nothing to show anew");
        assert!(said(Status { missed: true, ..well }).words().contains("missed"));
        assert!(said(Status { events: false, ..well }).words().contains("can't be counted"));
        assert!(said(Status { saves: false, ..well }).words().contains("can't save"));
        let away = Seen::from(Err(Trouble::Away), true, Some("14:05".into()));
        assert_eq!(away.words(), "The service isn't answering since 14:05");
        assert_eq!(Seen::from(Err(Trouble::Away), false, None), Seen::NotInstalled);
        assert_eq!(Seen::from(Err(Trouble::Stranger), true, None), Seen::Stranger);
        assert_eq!(Seen::from(Err(Trouble::Nonsense), true, None), Seen::Stranger);
        for seen in [Seen::Nothing, said(well), away, Seen::Away(None), Seen::Stranger, Seen::NotInstalled] {
            let (words, tip) = (seen.words().to_lowercase(), seen.tip());
            assert!(!words.contains("protect") && !words.contains("safe") && !words.contains("block"), "{words}");
            // Windows shows 127 at most.
            assert!(tip.encode_utf16().count() < 128, "{tip}");
            assert_eq!(seen.is_well(), words.starts_with("watching"));
        }
    }
}

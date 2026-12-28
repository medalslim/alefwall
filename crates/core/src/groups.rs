//! Everyday groups for apps, by what an app is for. The group never depends on traffic, so
//! rows stay where they are. A group name never means that an app is safe.

use crate::verified::Signature;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    /// No valid signature, or Windows does not say which program it is.
    Unsure,
    Games,
    /// Video. Its name in files is from when music was in it too.
    Media,
    Music,
    Browsing,
    Chat,
    Work,
    Security,
    Windows,
    /// Signed, and none of the others.
    Other,
}

impl Group {
    /// In the order of the list. What needs a look comes first.
    pub const ALL: [Self; 10] = [
        Self::Unsure,
        Self::Games,
        Self::Media,
        Self::Music,
        Self::Browsing,
        Self::Chat,
        Self::Work,
        Self::Security,
        Self::Windows,
        Self::Other,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Unsure => "Not sure",
            Self::Games => "Games",
            Self::Media => "Video",
            Self::Music => "Music",
            Self::Browsing => "Browsing",
            Self::Chat => "Chat and calls",
            Self::Work => "Work and files",
            Self::Security => "VPN and security",
            Self::Windows => "Windows",
            Self::Other => "Other apps",
        }
    }

    /// How a sentence names it, if one may say that most traffic belongs to it.
    pub fn in_words(self) -> Option<&'static str> {
        Some(match self {
            Self::Games => "games",
            Self::Media => "video",
            Self::Music => "music",
            Self::Browsing => "browsing",
            Self::Chat => "chat and calls",
            Self::Work => "work and files",
            Self::Windows => "Windows",
            Self::Unsure | Self::Security | Self::Other => return None,
        })
    }

    /// For files. Never change one of these.
    pub fn id(self) -> &'static str {
        match self {
            Self::Unsure => "unsure",
            Self::Games => "games",
            Self::Media => "media",
            Self::Music => "music",
            Self::Browsing => "browsing",
            Self::Chat => "chat",
            Self::Work => "work",
            Self::Security => "security",
            Self::Windows => "windows",
            Self::Other => "other",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|group| group.id() == id)
    }
}

/// How the publisher's name begins, the program's name or `*`, and the group. The first
/// line that fits counts.
const LIST: &str = include_str!("groups.txt");

/// Where an app belongs. `file` is the name of the program file.
pub fn group(signature: &Signature, file: &str) -> Group {
    let Signature::Valid(publisher) = signature else {
        return Group::Unsure;
    };
    listed(Some(publisher), file).unwrap_or(Group::Other)
}

/// A first idea while the signature is still being checked, so that rows seldom move. It
/// does not call anything unsure before that is known.
pub fn guess(file: &str) -> Group {
    listed(None, file).unwrap_or(Group::Other)
}

fn listed(publisher: Option<&str>, file: &str) -> Option<Group> {
    let publisher = publisher.map(str::to_lowercase);
    let file = file.to_lowercase();
    let program = file.strip_suffix(".exe").unwrap_or(&file);
    let line = |line: &str| {
        let (begin, name, id) = parts(line)?;
        let by = match &publisher {
            // Whole words only.
            Some(publisher) => publisher.strip_prefix(begin).is_some_and(|rest| !rest.starts_with(char::is_alphanumeric)),
            None => name != "*",
        };
        (by && (name == "*" || name == program)).then(|| Group::from_id(id)).flatten()
    };
    LIST.lines().find_map(line)
}

fn parts(line: &str) -> Option<(&str, &str, &str)> {
    let mut parts = line.split('|');
    Some((parts.next()?, parts.next()?, parts.next()?))
}

/// The group that most of the traffic belongs to, if one clearly leads. Amounts per second.
pub fn leader(amounts: impl IntoIterator<Item = (Group, f64)>) -> Option<Group> {
    let mut sums = [0.0; Group::ALL.len()];
    amounts.into_iter().for_each(|(group, amount)| sums[group as usize] += amount);
    let all: f64 = sums.iter().sum();
    let (most, sum) = sums.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
    // A trickle is not worth a sentence.
    (all >= 50_000.0 && *sum >= 0.6 * all).then(|| Group::ALL[most])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signed(publisher: &str, file: &str) -> Group {
        group(&Signature::Valid(publisher.into()), file)
    }

    #[test]
    fn known_apps_find_their_group() {
        for (publisher, file, expected) in [
            ("Valve Corp.", "steam.exe", Group::Games),
            ("Google LLC", "chrome.exe", Group::Browsing),
            ("Google LLC", "GoogleDriveFS.exe", Group::Work),
            ("Microsoft Corporation", "msedge.exe", Group::Browsing),
            ("Microsoft Corporation", "OneDrive.exe", Group::Work),
            ("Microsoft Windows Publisher", "svchost.exe", Group::Windows),
            ("Discord Inc.", "Discord.exe", Group::Chat),
            ("Spotify AB", "Spotify.exe", Group::Music),
            ("Amazon.com Services LLC", "Amazon Music.exe", Group::Music),
            ("Apple Inc.", "iTunes.exe", Group::Music),
            ("Plex, Inc.", "Plexamp.exe", Group::Music),
            ("Plex, Inc.", "Plex.exe", Group::Media),
            ("VideoLAN", "vlc.exe", Group::Media),
            ("Mullvad VPN AB", "mullvad-daemon.exe", Group::Security),
        ] {
            assert_eq!(signed(publisher, file), expected, "{file}");
        }
    }

    #[test]
    fn only_unsigned_apps_are_unsure() {
        assert_eq!(signed("Nobody We Know Ltd", "tool.exe"), Group::Other);
        for signature in [Signature::None, Signature::Bad, Signature::Unknown] {
            assert_eq!(group(&signature, "chrome.exe"), Group::Unsure, "a name proves nothing");
        }
        assert_eq!(signed("Valvelike Games", "steam.exe"), Group::Other);
        assert_eq!(guess("chrome.exe"), Group::Browsing);
        assert_eq!(guess("tool.exe"), Group::Other, "no alarm before it is checked");
    }

    #[test]
    fn list_is_tidy() {
        for line in LIST.lines() {
            let (publisher, name, id) = parts(line).unwrap_or_else(|| panic!("{line}"));
            assert_eq!(line, line.to_lowercase());
            assert!(!publisher.is_empty() && !name.is_empty() && line.matches('|').count() == 2);
            assert!(Group::from_id(id).is_some_and(|g| g != Group::Unsure), "{line}");
        }
        assert!(Group::ALL.iter().enumerate().all(|(i, &group)| group as usize == i));
    }

    #[test]
    fn a_group_has_to_lead_clearly() {
        use Group::*;
        assert_eq!(leader([(Games, 24e6), (Browsing, 3e6), (Chat, 1e4)]), Some(Games));
        assert_eq!(leader([(Games, 1e6), (Games, 1e6), (Browsing, 1e6)]), Some(Games));
        assert_eq!(leader([(Games, 1e6), (Browsing, 0.9e6)]), None);
        assert_eq!(leader([(Games, 900.0)]), None);
        assert_eq!(leader([]), None);
    }
}

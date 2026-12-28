//! Which apps "Hide verified" may hide. It only tidies the list: it never allows
//! anything, and it says nothing about whether an app is good.

/// What a local check of a program file's signature found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Signature {
    /// Valid, with the publisher named in the certificate.
    Valid(String),
    /// Present, but damaged, revoked or not trusted by Windows.
    Bad,
    None,
    /// Not checked yet, or the file could not be read.
    Unknown,
}

/// Why a signature says nothing about a program that runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doubt {
    /// Another file lies where its own was.
    Replaced,
    /// Windows didn't say that this is its file.
    Unconfirmed,
    /// It may be a game, so Windows wasn't asked.
    LeftAlone,
    FillsScreen,
}

impl Doubt {
    pub fn words(self) -> &'static str {
        match self {
            Self::Replaced => "Its file was replaced while it was running, so Alefwall can't say who made the running program. This often happens after an update. Close the app and open it again, and Alefwall checks the new file.",
            Self::Unconfirmed => "Windows didn't confirm that the running program came from this file, so Alefwall can't say who made it.",
            Self::LeftAlone => "Alefwall doesn't ask Windows about games, so that anti-cheat programs aren't disturbed.",
            Self::FillsScreen => "Alefwall leaves programs alone while they fill the screen. It checks this one later.",
        }
    }
}

/// Well-known makers shipped with the app, one exact certificate name on each line, read from
/// a signed file. "Hide verified" hides what they made, so nobody is here whose programs are
/// often misused: remote control, tools that run commands, and tools for downloads.
const PUBLISHERS: &str = include_str!("publishers.txt");

pub struct Facts<'a> {
    pub signature: &'a Signature,
    pub blocked: bool,
    /// Seen for the first time and not yet looked at by the person.
    pub new: bool,
    /// One of Windows' tools that attackers misuse, or named like one.
    pub tool: bool,
}

/// Whether the signature is valid and its publisher is on the list.
pub fn is_on_list(signature: &Signature) -> bool {
    matches!(signature, Signature::Valid(publisher) if PUBLISHERS.lines().any(|known| known == publisher))
}

/// What a check found, in a few words.
pub fn in_words(signature: &Signature) -> &'static str {
    match signature {
        Signature::Valid(_) if is_on_list(signature) => "Verified",
        Signature::Valid(_) => "Signed",
        Signature::Bad => "Not valid",
        Signature::None => "Not signed",
        Signature::Unknown => "Not checked",
    }
}

/// Blocked, new, unsigned and unknown apps, and tools that attackers misuse, are never verified, so always shown.
pub fn is_verified(app: &Facts) -> bool {
    !app.blocked && !app.new && !app.tool && is_on_list(app.signature)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verified(signature: Signature, blocked: bool, new: bool) -> bool {
        is_verified(&Facts {
            signature: &signature,
            blocked,
            new,
            tool: false,
        })
    }

    #[test]
    fn needs_a_valid_signature_from_a_known_publisher() {
        let valve = || Signature::Valid("Valve Corp.".into());
        assert!(verified(valve(), false, false));
        assert!(!verified(valve(), true, false), "blocked");
        assert!(!verified(valve(), false, true), "new");
        assert!(!is_verified(&Facts { signature: &valve(), blocked: false, new: false, tool: true }));
        for signature in [Signature::Bad, Signature::None, Signature::Unknown] {
            assert!(!verified(signature, false, false));
        }
        for name in [
            "",
            "Valve",
            "valve corp.",
            "Valve Corp. ",
            "Valve Corp.\nGoogle LLC",
            "X",
        ] {
            assert!(
                !verified(Signature::Valid(name.into()), false, false),
                "{name:?}"
            );
        }
    }

    #[test]
    fn list_is_tidy() {
        let names: Vec<_> = PUBLISHERS.lines().collect();
        assert!(names.is_sorted() && names.iter().all(|n| !n.is_empty() && n.trim() == *n));
    }
}

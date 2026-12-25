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

/// Publishers shipped with the app, one exact certificate name on each line.
const PUBLISHERS: &str = include_str!("publishers.txt");

pub struct Facts<'a> {
    pub signature: &'a Signature,
    pub blocked: bool,
    /// Seen for the first time and not yet looked at by the person.
    pub new: bool,
    /// One of Windows' tools that attackers misuse, or named like one.
    pub tool: bool,
}

/// Blocked, new, unsigned and unknown apps, and tools that attackers misuse, are never verified, so always shown.
pub fn is_verified(app: &Facts) -> bool {
    let Signature::Valid(publisher) = app.signature else {
        return false;
    };
    !app.blocked && !app.new && !app.tool && PUBLISHERS.lines().any(|known| known == publisher)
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

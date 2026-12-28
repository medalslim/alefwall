//! The panel behind "Signature": what Windows found, who signed the file, and what that
//! doesn't say. Everything in it is from the check that the list shows too.

use alefwall_core::{exact::ODD, misused::Tool, verified::{Signature, is_on_list}};
use alefwall_watch::kept::local_minute;
use slint::ModelRc;

use crate::{LinkFact, Proof, book::App, search::plain, when};

/// Longer names are cut. Nobody needs more to know a maker, and a file can claim anything.
const LONGEST: usize = 200;

const NOT_SAFE: &str = "This doesn't prove that the file is safe.";
const LISTED: &str = "Signed through Windows' own list of files, not in the file itself.";

pub fn proof(app: &App) -> Proof {
    let checked = "Windows checked the signature on this file";
    let signed = app.signature_text();
    // The mark: 0 a check, 1 a question mark, 2 something to look at, 3 none.
    let (title, words, mark) = match &app.signature {
        found @ Signature::Valid(_) if is_on_list(found) => ("Verified", format!("{checked}, and the signer is on Alefwall's list."), 0),
        Signature::Valid(_) => (signed.as_str(), format!("{checked}. This maker isn't on Alefwall's short list of well-known ones. That says nothing bad about it."), 3),
        Signature::Bad => ("Signature not valid", "The file has a signature, but Windows doesn't accept it. The file may have been changed, or its maker's certificate isn't trusted.".into(), 2),
        Signature::None => ("Not signed", "Nobody vouches for who made this file. That's common for small and older programs.".into(), 1),
        Signature::Unknown => ("Not checked", why(app).into(), 1),
    };
    let mut facts = Vec::new();
    if let (Signature::Valid(signer), Some(paper)) = (&app.signature, &app.paper) {
        // Otherwise the title says it already.
        if mark != 3 {
            facts.push(("Signed by", clean(signer)));
        }
        facts.push(("Confirmed by", clean(&paper.issuer)));
        facts.push(("Signed on", paper.signed.and_then(day_of).unwrap_or_default()));
        // Windows' own window shows a red cross then, which looks like a problem.
        if paper.signed.is_some() && paper.until < now() * MINUTE && let Some(day) = day_of(paper.until) {
            facts.push(("Certificate", format!("Ran out on {day}. The signature stays valid, because it was made before that.")));
        }
        if paper.listed {
            facts.push(("How", LISTED.into()));
        }
    }
    let path = path(app);
    facts.push(("File", if path.is_empty() { clean(&app.file) } else { path.chars().filter(|c| !c.is_control()).collect() }));
    let facts = facts.into_iter().filter(|(_, value)| !value.is_empty());
    Proof {
        title: title.into(),
        words: words.into(),
        mark,
        note: match app.signature {
            Signature::Valid(_) if app.tool == Some(Tool::Runner) => format!("{NOT_SAFE} {}", Tool::Runner.why()).into(),
            Signature::Valid(_) => NOT_SAFE.into(),
            _ => Default::default(),
        },
        facts: ModelRc::new(slint::VecModel::from_iter(facts.map(|(name, value)| LinkFact { name: name.into(), value: value.into() }))),
        certificate: app.paper.is_some(),
        folder: !path.is_empty() && !app.odd,
    }
}

fn why(app: &App) -> &'static str {
    match app.unchecked {
        "" if app.odd => ODD,
        "" if path(app).is_empty() => "This isn't a single file that could be checked.",
        "" => "Alefwall couldn't read this file. It may be gone, in use or very large.",
        why => why,
    }
}

/// Where its file lies, or nothing.
pub fn path(app: &App) -> &str {
    if app.key.contains('\\') { &app.icon } else { "" }
}

/// Text from a file, as plain text.
pub fn clean(text: &str) -> String {
    plain(text).trim().chars().take(LONGEST).collect()
}

const MINUTE: i64 = 600_000_000;

/// This minute, counted from 1601 as Windows does, without any time zone.
fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_secs() as i64 / 60 + 194_074_560)
}

/// The day of a time in Windows' own counting, as on this PC's clock.
fn day_of(time: i64) -> Option<String> {
    let day = u32::try_from((time / MINUTE + local_minute() as i64 - now()) / 1440).ok().filter(|day| (130_000..400_000).contains(day))?;
    Some(format!("{} {}", when::day(day, false), when::month_name(day).1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_is_only_shown_if_it_makes_sense() {
        // Noon of the last day of 2026, so that no time zone but the farthest moves it.
        let noon = (155_592i64 * 1440 + 720) * 600_000_000;
        assert!(["31 December 2026", "1 January 2027", "30 December 2026"].contains(&&*day_of(noon).unwrap()));
        assert_eq!((day_of(0), day_of(-5), day_of(i64::MAX)), (None, None, None));
    }

    #[test]
    fn a_maker_off_the_list_is_named_and_nothing_warns() {
        let of = |signature| App { signature, ..crate::sample::first().apps[0].clone() };
        let other = of(Signature::Valid("Made\u{202e} Up Ltd".into()));
        let shown = proof(&other);
        assert_eq!((&*shown.title, shown.mark, &*other.signature_text()), ("Signed by Made Up Ltd", 3, "Signed by Made Up Ltd"));
        assert!(!other.verified(false));
        let runner = App { tool: Some(Tool::Runner), reaches_out: true, ..of(Signature::Valid("Anthropic, PBC".into())) };
        assert!(!runner.verified(false) && runner.warns().is_none() && proof(&runner).note.contains("run commands"));
        assert_eq!((proof(&of(Signature::Valid("Valve Corp.".into()))).mark, proof(&of(Signature::Bad)).mark), (0, 2));
    }

    #[test]
    fn names_are_plain_text() {
        assert_eq!(clean("  Good\u{202e} Maker\u{200b}\r\n"), "Good Maker");
        assert_eq!(clean(&"x".repeat(900)).len(), LONGEST);
    }
}

//! "Did you know?": what a firewall can't do for you, one short tip at a time. The texts
//! are part of the app and never fetched.

use std::{env, path::PathBuf};

/// What has to be true for a tip to make sense. It is left out until then.
#[derive(Clone, Copy, PartialEq)]
enum Needs {
    Nothing,
    /// Alefwall really blocks apps. It doesn't yet.
    Blocking,
    Mullvad,
}

#[rustfmt::skip]
const ALL: [(Needs, &str); 12] = [
    (Needs::Mullvad, "Click a link in an app that skips Mullvad, and the browser it opens may skip Mullvad too."),
    (Needs::Blocking, "A blocked app can still get data out by opening a web page in your browser."),
    (Needs::Nothing, "An app can ask Windows to download for it. Then the traffic looks like Windows, not the app."),
    (Needs::Nothing, "Windows looks up site names for your apps, so a firewall may not see which app asked."),
    (Needs::Nothing, "Just looking up a site can leak data, if it's hidden inside the name being looked up."),
    (Needs::Nothing, "Windows has a trusted tool, certutil, that can download files. Attackers use it to blend in."),
    (Needs::Nothing, "Malware can hide inside an app you allowed. A firewall then sees only the allowed app."),
    (Needs::Nothing, "Malware can carry a real signature, made with a certificate stolen from a real company."),
    (Needs::Nothing, "The padlock hides what you do on a site, but often not which site you're on."),
    (Needs::Nothing, "Even through a VPN, the size and timing of your traffic can hint at the sites you visit."),
    (Needs::Nothing, "Many sites can share one address. In 2022, blocking 11 addresses cut off thousands of sites in Austria."),
    (Needs::Nothing, "Press Cancel when Windows Firewall asks about an app, and Windows makes rules that block it."),
];

pub fn mullvad_installed() -> bool {
    env::var_os("ProgramFiles").is_some_and(|p| PathBuf::from(p).join("Mullvad VPN").is_dir())
}

/// The tip after this one, going round, so each is shown before any comes back.
pub fn next(after: usize, mullvad: bool) -> usize {
    let holds = |i: &usize| match ALL[*i].0 {
        Needs::Nothing => true,
        Needs::Blocking => false,
        Needs::Mullvad => mullvad,
    };
    let round = (1..=ALL.len()).map(|step| (after % ALL.len() + step) % ALL.len());
    round.clone().find(holds).unwrap_or(0)
}

pub fn text(tip: usize) -> &'static str {
    ALL[tip % ALL.len()].1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tip_that_holds_comes_round_once() {
        let mut seen = Vec::new();
        let mut tip = 0;
        for _ in 0..11 {
            tip = next(tip, true);
            seen.push(tip);
        }
        seen.sort();
        assert_eq!(seen, [0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
        assert_eq!(next(11, false), 2, "no Mullvad tip without Mullvad");
        assert!(next(usize::MAX, true) < ALL.len(), "a strange saved number is fine");
    }

    #[test]
    fn tips_stay_short() {
        assert!(ALL.iter().all(|(_, text)| text.len() <= 105));
    }
}

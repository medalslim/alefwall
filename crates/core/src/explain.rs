//! One or two plain sentences on what an app's traffic probably is, and why. Simple rules
//! on this PC only. A guess always says "probably", and nothing is ever called safe.

use crate::{exact::ODD, groups::Group, ports, verified::{Doubt, Signature}};

/// What is known. Amounts are bytes each second, and None until they are counted.
#[derive(Clone, Debug)]
pub struct Facts<'a> {
    pub group: Group,
    pub signature: &'a Signature,
    /// Windows' own services, many in one row.
    pub services: bool,
    /// Windows does not say which program it is.
    pub lost: bool,
    /// The row that many programs share, because there were too many new ones.
    pub many: bool,
    /// A game's file, which is never opened, so its maker is not checked.
    pub left_alone: bool,
    /// Its path is made to look like another one, so its file is never read.
    pub odd: bool,
    /// Why the signature of its file says nothing about it.
    pub doubt: Option<Doubt>,
    /// One of the tools in `misused.rs`, or named like one.
    pub tool: bool,
    /// This is the VPN itself, and whether it is connected.
    pub vpn: Option<bool>,
    /// The ports of its connections to the internet, and how many stay in the home network.
    pub ports: &'a [u16],
    pub nearby: &'a [u16],
    /// Minutes of the last hour in which it was online.
    pub minutes: u32,
    pub down: Option<f64>,
    pub up: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Explanation {
    /// A few words for the list.
    pub short: &'static str,
    /// Short sentences for the details.
    pub what: String,
    pub why: String,
}

const UNKNOWN: &str = "Purpose unknown";
/// Less than this each second is only keeping in touch.
const TRICKLE: f64 = 2_000.0;
const HEAVY: f64 = 300_000.0;

fn is_web(port: &u16) -> bool {
    matches!(port, 80 | 443)
}

pub fn explain(facts: &Facts) -> Explanation {
    let mut found = guess(facts);
    // The folder's name is all there is to go by, and anyone can make such a folder.
    if facts.left_alone {
        found.short = "Not checked";
        found.why = format!("Its folder is named like a game's. Alefwall never reads game files, so it can't check who made this. {}", found.why).trim_end().into();
    }
    found
}

fn guess(facts: &Facts) -> Explanation {
    let say = |short, what: &str, why: String| Explanation { short, what: what.into(), why };
    let all = facts.ports.len();
    let other = facts.ports.iter().copied().find(|port| !is_web(port));
    let connections = |n: usize| if n == 1 { "1 connection".to_string() } else { format!("{n} connections") };
    // What can be seen, without a guess.
    let seen = || {
        let places = match other {
            _ if all == 0 => return "It has no connection to the internet right now.".into(),
            None => "all of the kind that websites use".into(),
            Some(port) => format!("including {}", port_words(port)),
        };
        if all == 1 {
            match other {
                None => "It has 1 connection, of the kind that websites use.".into(),
                Some(port) => format!("It has 1 connection, through {}.", port_words(port)),
            }
        } else {
            format!("It has {}, {places}.", connections(all))
        }
    };
    if let Some(connected) = facts.vpn {
        return if connected {
            say("Your VPN, connected", "It carries the traffic of your other apps.", "That traffic belongs to those apps, so it isn't counted here again.".into())
        } else {
            say("Your VPN", "It isn't carrying traffic right now.", String::new())
        };
    }
    if facts.many {
        return say("Too many new ones to list", "Many programs that were here for a short time.", "There were so many new programs in a day that they share this row. Their traffic is counted.".into());
    }
    if facts.lost {
        return say(UNKNOWN, "Purpose unknown.", "Windows doesn't say which program this is.".into());
    }
    if !matches!(facts.signature, Signature::Valid(_)) && facts.group == Group::Unsure {
        let why = match facts.signature {
            _ if facts.odd => ODD,
            _ if facts.doubt.is_some() => facts.doubt.map_or("", Doubt::words),
            Signature::Bad => "Its signature isn't valid, so the file may have been changed.",
            Signature::None => "Its file isn't signed, so there is no proof of who made it.",
            _ => "Its file couldn't be checked.",
        };
        return say(UNKNOWN, "Purpose unknown.", format!("{why} {}", seen()));
    }
    if all == 0 && !facts.nearby.is_empty() {
        let printer = facts.nearby.iter().any(|port| matches!(port, 515 | 631 | 9100));
        return if printer {
            say("Probably your printer", "Probably talking to your printer.", "It connects only inside your own network, the way printers are reached.".into())
        } else {
            say("Only on your own network", "It talks only to devices on your own network.", "Nothing of this goes to the internet.".into())
        };
    }
    if all == 0 {
        return say("Not online now", "Not online right now.", String::new());
    }
    if facts.services {
        return say(
            "Windows services",
            "Probably updates, the clock, sign-in and similar.",
            format!("Many parts of Windows share this one row. {}", seen()),
        );
    }

    if facts.tool {
        return say(UNKNOWN, "Purpose unknown.", format!("It does whatever a person or another program tells it to. {}", seen()));
    }

    // Its maker has little else, and people should know what it can do.
    if let Signature::Valid(maker) = facts.signature
        && ["teamviewer", "anydesk"].iter().any(|name| maker.to_lowercase().starts_with(name))
    {
        return say("Probably remote control", "Lets someone control this PC, if you allow it.", seen());
    }

    // Amounts say more than connections, when they are known.
    if let (Some(down), Some(up)) = (facts.down, facts.up) {
        let steady = "A small, steady stream both ways. That fits a call.";
        let found = match facts.group {
            _ if down + up < TRICKLE => Some(("Probably just waiting", "Probably just keeping in touch.", "Almost nothing goes in or out.")),
            Group::Chat if down > TRICKLE && up > TRICKLE && down < HEAVY && up < HEAVY => Some(("Probably a call", "Probably a call.", steady)),
            Group::Browsing | Group::Media if down > HEAVY && down > 8.0 * up => Some(("Probably video", "Probably video or a download.", "Much more comes in than goes out.")),
            Group::Games if down > 2.0 * HEAVY && down > 8.0 * up => Some(("Probably a download", "Probably downloading a game or an update.", "Much more comes in than goes out.")),
            Group::Games if other.is_some() && down < HEAVY => Some(("Probably in a match", "Probably online play.", "A small, steady stream that doesn't go to websites.")),
            _ if up > HEAVY && up > 4.0 * down => Some(("Probably uploading", "Probably uploading files or a backup.", "Much more goes out than comes in.")),
            _ if down > HEAVY && down > 8.0 * up => Some(("Probably a download", "Probably downloading.", "Much more comes in than goes out.")),
            _ => None,
        };
        if let Some((short, what, why)) = found {
            return say(short, what, why.into());
        }
    }

    let calls = facts.ports.iter().any(|port| matches!(port, 3478 | 5349 | 19302));
    let kind_of_game = if facts.left_alone { "" } else { "It's a game app." };
    let (short, what, kind) = match facts.group {
        Group::Browsing => ("Probably web pages", "Probably the web pages you have open, and any music or video in them.", "It's a web browser."),
        Group::Chat if calls => ("Probably a call", "Probably a call.", "It's a chat app, using ports meant for calls."),
        Group::Chat => ("Probably messages", "Probably messages, and waiting for new ones.", "It's a chat app."),
        Group::Media => ("Probably streaming", "Probably video.", "It's an app for that."),
        Group::Music => ("Probably music", "Probably playing or loading music.", "It's an app for that."),
        Group::Games if other.is_some() => ("Probably game service", "Probably online play, friends or game chat.", kind_of_game),
        Group::Games => ("Probably game service", "Probably its store, sign-in or updates.", kind_of_game),
        Group::Work => ("Probably syncing", "Probably syncing files or checking for changes.", "It's an app for work or files."),
        Group::Security => ("Probably its updates", "Probably checking for new security information.", "It's a security app."),
        Group::Windows => ("Probably part of Windows", "Probably updates, sign-in or another part of Windows.", "Microsoft signed it as part of Windows."),
        _ if other.is_none() && all <= 2 && facts.minutes >= 50 => {
            ("Probably just waiting", "Probably waiting for messages or updates.", "It keeps very few connections open for a long time.")
        }
        _ => return say(UNKNOWN, "Purpose unknown.", seen()),
    };
    say(short, what, format!("{kind} {}", seen()).trim_start().into())
}

fn port_words(port: u16) -> String {
    let words = ports::describe(port);
    match words.split_once(", ") {
        Some((port, usual)) => format!("{} for {usual}", port.replace("Port", "port")),
        None => words.replace("Port", "port"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(group: Group, ports: &'static [u16]) -> Facts<'static> {
        static SIGNED: std::sync::LazyLock<Signature> = std::sync::LazyLock::new(|| Signature::Valid("X".into()));
        Facts { group, signature: &SIGNED, services: false, lost: false, many: false, left_alone: false, odd: false, doubt: None, tool: false, vpn: None, ports, nearby: &[], minutes: 5, down: None, up: None }
    }

    #[test]
    fn says_probably_or_unknown_and_never_safe() {
        let signatures = [Signature::Valid("X".into()), Signature::Bad, Signature::None, Signature::Unknown];
        let amounts = [None, Some(0.0), Some(10_000.0), Some(5e6)];
        let ports: [&[u16]; 5] = [&[], &[443], &[443, 443, 27020], &[3478, 443], &[50_004]];
        for group in Group::ALL {
            for signature in &signatures {
                for (&down, &up) in amounts.iter().flat_map(|d| amounts.iter().map(move |u| (d, u))) {
                    for (ports, nearby) in ports.iter().flat_map(|p| [(*p, &[][..]), (*p, &[9100][..]), (*p, &[445][..])]) {
                        for (services, minutes) in [(false, 0), (false, 60), (true, 60)] {
                            let e = explain(&Facts { signature, services, minutes, ports, nearby, down, up, ..facts(group, &[]) });
                            let text = format!("{} {} {}", e.short, e.what, e.why).to_lowercase();
                            assert!(!["safe", "danger", "suspicious", "attack", "malware", "virus"].iter().any(|w| text.contains(w)), "{text}");
                            let plain = ["Not online right now.", "It talks only to devices on your own network.", "Purpose unknown."];
                            assert!(e.what.starts_with("Probably") || plain.contains(&&*e.what), "{}", e.what);
                            assert!(e.short.len() <= 30 && (e.what.len() + e.why.len()) < 190, "{} {}", e.what, e.why);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn unsigned_apps_get_no_guess() {
        let e = explain(&Facts { signature: &Signature::None, ..facts(Group::Unsure, &[8443]) });
        assert_eq!(e.what, "Purpose unknown.");
        assert_eq!(e.why, "Its file isn't signed, so there is no proof of who made it. It has 1 connection, through port 8443.");
    }

    #[test]
    fn reads_well() {
        let e = explain(&facts(Group::Browsing, &[443; 9]));
        assert_eq!((&*e.what, &*e.why), ("Probably the web pages you have open, and any music or video in them.", "It's a web browser. It has 9 connections, all of the kind that websites use."));
        assert_eq!(explain(&facts(Group::Games, &[443, 27020])).why, "It's a game app. It has 2 connections, including port 27020 for Steam.");
        assert_eq!(explain(&facts(Group::Other, &[443; 5])).what, "Purpose unknown.");
        let remote = explain(&Facts { signature: &Signature::Valid("AnyDesk Software GmbH".into()), ..facts(Group::Work, &[443]) });
        assert_eq!((remote.short, &*remote.what), ("Probably remote control", "Lets someone control this PC, if you allow it."));
        assert_eq!(explain(&Facts { minutes: 58, ..facts(Group::Other, &[443]) }).short, "Probably just waiting");
        let call = Facts { down: Some(12_000.0), up: Some(9_000.0), ..facts(Group::Chat, &[50_004]) };
        assert_eq!(explain(&call).short, "Probably a call");
        let game = Facts { down: Some(24e6), up: Some(2e5), ..facts(Group::Games, &[443]) };
        assert_eq!(explain(&game).short, "Probably a download");
        assert_eq!(explain(&Facts { nearby: &[9100], ..facts(Group::Windows, &[]) }).short, "Probably your printer");
    }
}

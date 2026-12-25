//! What the window shows: the apps, and what the person chose. The numbers come from
//! `live.rs`, or from `sample.rs` when the made-up demo is asked for.

use std::collections::BTreeSet;

use alefwall_core::verified::{Facts, Signature, is_verified};

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub what: String,
    pub place: String,
    pub share: f32,
    pub port: String,
    pub address: String,
}

/// One app, in words ready to show. Its position in the list never changes.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub name: String,
    /// The program file to take the icon from, or a name that `icons.rs` knows.
    pub icon: String,
    pub maker: String,
    pub doing: String,
    pub to: String,
    pub land: String,
    /// Now, today, this week.
    pub amount: [String; 3],
    pub shown_in: [bool; 3],
    /// How full the tube is, from 0 to 1.
    pub power: f32,
    /// The light in the tube moves.
    pub stirs: bool,
    pub incoming: bool,
    /// Lines for today, this week and the last hour, from 0 to 1.
    pub levels: [Vec<f32>; 2],
    pub hour: Vec<f32>,
    pub file: String,
    pub signature: Signature,
    pub skips_vpn: bool,
    /// How it uses the VPN, if that does not depend on what is blocked.
    pub vpn: Option<String>,
    pub places: Vec<Place>,
}

impl App {
    pub fn verified(&self, blocked: bool) -> bool {
        is_verified(&Facts { signature: &self.signature, blocked, new: false })
    }

    pub fn signature_text(&self) -> &'static str {
        match self.signature {
            Signature::Valid(_) => "Verified",
            Signature::Bad => "Not valid",
            Signature::None => "None",
            Signature::Unknown => "Not checked",
        }
    }
}

/// The VPN's state, read from Mullvad and never changed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Vpn {
    Missing,
    /// Installed, but it did not answer.
    #[default]
    Unknown,
    Off,
    Connecting,
    /// Mullvad stops all traffic until it is connected again.
    Blocking,
    On,
}

/// What only the real window has.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Live {
    pub vpn: Vpn,
    /// Whether anything stops or goes, for the whole PC.
    pub total: String,
    pub online: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct World {
    pub apps: Vec<App>,
    /// The order of the list.
    pub order: Vec<usize>,
    /// None in the demo.
    pub live: Option<Live>,
}

/// What the person has chosen. Kept before each change, so it can be undone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// Only ever filled in the demo: Alefwall cannot block anything yet.
    pub blocked: BTreeSet<usize>,
    pub hidden: BTreeSet<usize>,
}

/// Which apps the list leaves out, chosen by the person.
#[derive(Clone, Copy, PartialEq)]
pub enum Filter {
    All,
    Blocked,
    Hidden,
}

impl World {
    /// Which apps to show, by position. A search ignores "Hide verified", so it always
    /// finds what was asked for.
    pub fn shown(&self, query: &str, filter: Filter, hide_verified: bool, state: &State, range: usize) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        let wanted = |i: &usize| {
            let app = &self.apps[*i];
            let (blocked, hidden) = (state.blocked.contains(i), state.hidden.contains(i));
            let kept = match filter {
                Filter::All => {
                    !hidden && !(hide_verified && query.is_empty() && app.verified(blocked))
                }
                Filter::Blocked => blocked,
                Filter::Hidden => hidden,
            };
            kept && app.shown_in[range] && app.name.to_lowercase().contains(&query)
        };
        self.order.iter().copied().filter(wanted).collect()
    }

    pub fn headline(&self, range: usize, state: &State) -> String {
        if let Some(live) = &self.live {
            let count = match range {
                0 => live.online,
                _ => self.apps.iter().filter(|app| app.shown_in[range]).count(),
            };
            let apps = match count {
                0 => "No apps".into(),
                1 => "1 app".into(),
                more => format!("{more} apps"),
            };
            return format!("{apps} online{}", ["", " today", " this week"][range]);
        }
        let blocked = state.blocked.len();
        let active = self.apps.len() - blocked;
        match range {
            0 => format!("{active} apps online, {blocked} blocked"),
            1 => format!("{active} apps busy, {blocked} blocked today"),
            _ => format!("{active} apps busy, {blocked} blocked this week"),
        }
    }

    /// How many running apps go around the VPN.
    pub fn skipping_vpn(&self, state: &State) -> usize {
        let skips = |(i, app): &(usize, &App)| {
            app.skips_vpn && app.shown_in[0] && !state.blocked.contains(i)
        };
        self.apps.iter().enumerate().filter(skips).count()
    }
}

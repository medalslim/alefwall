//! What the window shows: the apps, and what the person chose. The numbers come from
//! `live.rs`, or from `sample.rs` when the made-up demo is asked for.

use alefwall_watch::flows::Unread;
use std::{collections::{BTreeMap, BTreeSet}, sync::Arc};

use alefwall_core::{
    explain::Explanation,
    groups::{self, Group},
    misused::Tool,
    verified::{Facts, Signature, is_verified},
};

use crate::live::{doors::Ports, lines::Lines};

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
    /// Names it for good, also in files.
    pub key: String,
    pub name: String,
    /// By what it is for, unless the person moved it.
    pub group: Group,
    pub explained: Explanation,
    /// Bytes received and sent each second, once they are counted.
    pub rate: Option<(f64, f64)>,
    pub unusual: Option<Unusual>,
    /// The program file to take the icon from, or a name that `icons.rs` knows.
    pub icon: String,
    pub maker: String,
    pub doing: String,
    pub to: String,
    pub land: String,
    /// Now, today, this week, this month, this year.
    pub amount: [String; 5],
    /// The same, apart: what came and what went. Only where that was counted.
    pub both: [Option<[String; 2]>; 5],
    pub shown_in: [bool; 5],
    /// Bytes today, or minutes if they are not counted. Only to compare apps.
    pub today: u64,
    /// How much is in the two lanes of its tube, from 0 to 1: downloads, then uploads.
    pub power: [f32; 2],
    /// Lines for each time but now, from 0 to 1, or -1 where nothing was recorded, and one
    /// for the last hour.
    pub levels: [Vec<f32>; 4],
    pub hour: Vec<f32>,
    pub file: String,
    /// The name of its program file alone, or nothing if that isn't known.
    pub program: String,
    /// What an unsigned file says about itself. Never proven, so nothing may depend on it.
    pub says: String,
    pub signature: Signature,
    /// One of Windows' tools that attackers misuse, or named like one.
    pub tool: Option<Tool>,
    /// It has a connection to the internet now.
    pub reaches_out: bool,
    pub skips_vpn: bool,
    pub route: Route,
    /// How it uses the VPN, if that does not depend on what is blocked.
    pub vpn: Option<String>,
    pub places: Vec<Place>,
}

/// It sends much more today than it usually does. In words, and a week of days from 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Unusual {
    pub words: String,
    pub days: Vec<f32>,
}

impl App {
    pub fn verified(&self, blocked: bool) -> bool {
        is_verified(&Facts { signature: &self.signature, blocked, new: false, tool: self.tool.is_some() })
    }

    pub fn signature_text(&self) -> &'static str {
        match self.signature {
            Signature::Valid(_) => "Verified",
            Signature::Bad => "Not valid",
            Signature::None => "None",
            Signature::Unknown => "Not checked",
        }
    }

    /// The file's own words, always as such.
    pub fn claim(&self) -> String {
        if self.says.is_empty() { String::new() } else { format!("The file says: \u{201c}{}\u{201d}. There's no signature to prove it.", self.says) }
    }

    /// What a web search would tell, or nothing without a name to search for.
    pub fn search_note(&self) -> &'static str {
        match self.signature {
            _ if self.program.is_empty() => "",
            Signature::Valid(_) => "This opens Google in your browser. Google sees the file name and the publisher.",
            _ => "This opens Google in your browser. Google sees the file name.",
        }
    }
}

/// How an app's traffic goes now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Route {
    #[default]
    Unknown,
    /// No VPN is in use.
    Open,
    Through,
    /// All of it, or a part.
    Around,
    /// It is the VPN.
    Itself,
    /// It stays in the person's own network. Only told of single connections.
    Near,
}

impl Route {
    pub fn words(self) -> &'static str {
        match self {
            Self::Unknown => "Can't tell",
            Self::Open => "",
            Self::Through => "Through VPN",
            Self::Around => "Around VPN",
            Self::Itself => "Your VPN",
            Self::Near => "Own network",
        }
    }
}

pub use alefwall_tray::vpn::Vpn;

/// What only the real window has.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Live {
    pub vpn: Vpn,
    /// It carried everything, and then went off while Alefwall was open.
    pub vpn_went_off: bool,
    /// Alefwall knows which program it is, and can open it.
    pub vpn_known: bool,
    /// Amounts may be in here twice: for the app, and for the VPN that carries it.
    pub twice: bool,
    /// Whether anything stops or goes, for the whole PC.
    pub total: String,
    pub online: usize,
    /// Bytes are being counted.
    pub counting: bool,
    /// What of Windows' lists of connections couldn't be read.
    pub unread: Unread,
    /// Some traffic was missed just now, today, this week, this month or this year, so the
    /// amounts are too low.
    pub missed: [bool; 5],
    /// Amounts are shown for today, this week, this month and this year.
    pub data: [bool; 4],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct World {
    pub apps: Vec<App>,
    /// The order of the list.
    pub order: Vec<usize>,
    /// The keys of programs that share the row of another one, and which.
    pub parts: BTreeMap<String, usize>,
    /// Apps that were online for the first time today, and this week.
    pub new: [Vec<usize>; 2],
    /// More new programs came than are told apart, likewise.
    pub many: [bool; 2],
    /// Apps that reached a company's network for the first time, and which, likewise.
    pub reached: [Vec<(usize, String)>; 2],
    /// None in the demo.
    pub live: Option<Live>,
    /// Every connection, while the List view is open.
    pub lines: Option<Arc<Lines>>,
    /// Open ports, while the Ports page is open.
    pub ports: Option<Arc<Ports>>,
}

/// What the person has chosen. Kept before each change, so it can be undone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// Only ever filled in the demo: the real window only watches.
    pub blocked: BTreeSet<String>,
    pub hidden: BTreeSet<String>,
    /// Apps that the person put in another group.
    pub moved: BTreeMap<String, Group>,
}

impl State {
    pub fn blocks(&self, app: &App) -> bool {
        self.blocked.contains(&app.key)
    }

    pub fn hides(&self, app: &App) -> bool {
        self.hidden.contains(&app.key)
    }
}

/// Adds the app, or takes it out again. Returns whether it is in now.
pub fn toggle(apps: &mut BTreeSet<String>, key: &str) -> bool {
    !apps.remove(key) && apps.insert(key.into())
}

/// One thing in the list, from the top.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// What is new, in short lines.
    News(Vec<String>),
    Heading { group: Group, apps: usize, folded: bool },
    App(usize),
}

impl Entry {
    pub fn height(&self) -> f32 {
        match self {
            Self::News(lines) => 46.0 + 20.0 * lines.len() as f32,
            Self::Heading { .. } => 36.0,
            Self::App(_) => 46.0,
        }
    }
}

/// Names in one short line.
fn some(names: &[&str]) -> String {
    match names {
        [one] => one.to_string(),
        [one, two] => format!("{one} and {two}"),
        [one, two, three] => format!("{one}, {two} and {three}"),
        [one, two, more @ ..] => format!("{one}, {two} and {} more", more.len()),
        [] => String::new(),
    }
}

/// Which apps the list leaves out, chosen by the person.
#[derive(Clone, Copy, PartialEq)]
pub enum Filter {
    All,
    Blocked,
    Hidden,
}

impl World {
    /// The row of a program, also if it is only a part of another one.
    pub fn app(&self, key: &str) -> Option<usize> {
        self.parts.get(key).copied().or_else(|| self.apps.iter().position(|app| app.key == key))
    }

    /// Which apps to show, by position. A search ignores "Hide verified", so it always
    /// finds what was asked for.
    pub fn shown(&self, query: &str, filter: Filter, hide_verified: bool, state: &State, range: usize) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        let wanted = |i: &usize| {
            let app = &self.apps[*i];
            let (blocked, hidden) = (state.blocks(app), state.hides(app));
            let kept = match filter {
                Filter::All => {
                    !hidden && !(hide_verified && query.is_empty() && app.verified(blocked))
                }
                Filter::Blocked => blocked,
                Filter::Hidden => hidden,
            };
            kept && app.shown_in[range] && app.name.to_lowercase().contains(&query)
        };
        let mut shown: Vec<_> = self.order.iter().copied().filter(wanted).collect();
        shown.sort_by_key(|&i| self.group(i, state));
        shown
    }

    pub fn group(&self, app: usize, state: &State) -> Group {
        let app = &self.apps[app];
        state.moved.get(&app.key).copied().unwrap_or(app.group)
    }

    /// The list with its headings. A search opens every group, so that it always finds.
    pub fn entries(&self, shown: &[usize], searching: bool, folded: &BTreeSet<Group>, state: &State, range: usize) -> Vec<Entry> {
        let news = if searching { Vec::new() } else { self.news(state, range) };
        let mut entries = if news.is_empty() { Vec::new() } else { vec![Entry::News(news)] };
        for apps in shown.chunk_by(|&a, &b| self.group(a, state) == self.group(b, state)) {
            let group = self.group(apps[0], state);
            let folded = !searching && folded.contains(&group);
            entries.push(Entry::Heading { group, apps: apps.len(), folded });
            entries.extend(apps.iter().filter(|_| !folded).map(|&app| Entry::App(app)));
        }
        entries
    }

    /// What is new today or this week, one line for each kind. Nothing if nothing is.
    pub fn news(&self, state: &State, range: usize) -> Vec<String> {
        if !(1..=2).contains(&range) {
            return Vec::new();
        }
        let name = |app: &usize| Some(&self.apps[*app]).filter(|app| !state.hides(app)).map(|app| app.name.as_str());
        let reached: Vec<_> = self.reached[range - 1].iter().filter_map(|(app, company)| Some(format!("{} ({company})", name(app)?))).collect();
        let line = |words: &str, apps: Vec<&str>| (!apps.is_empty()).then(|| format!("{words}: {}", some(&apps)));
        let unusual = (0..self.apps.len()).filter(|&app| self.apps[app].unusual.is_some());
        [
            self.many[range - 1].then(|| "More new programs than fit in the list. The rest are together under \"Many other programs\"".into()),
            line("First time online", self.new[range - 1].iter().filter_map(name).collect()),
            line("Reached a new company", reached.iter().map(String::as_str).collect()),
            line("Sending more than usual today", unusual.filter_map(|app| name(&app)).collect()),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// "Most of it is games right now", if that is measured and clear.
    pub fn mostly(&self, state: &State) -> Option<String> {
        let rates = self.apps.iter().enumerate().filter(|(_, app)| !state.blocks(app));
        let amounts = rates.filter_map(|(i, app)| app.rate.map(|(down, up)| (self.group(i, state), down + up)));
        let words = groups::leader(amounts)?.in_words()?;
        Some(format!("Most of it is {words} right now"))
    }

    /// What the numbers on the right are.
    pub fn measure(&self, range: usize) -> &'static str {
        match (&self.live, range) {
            (None, _) => "",
            (Some(live), 0) => if live.counting { "Speed" } else { "Connections" },
            (Some(live), _) if live.data[range - 1] => "Data",
            (_, 1 | 2) => "Time",
            _ => "Connections",
        }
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
            return format!("{apps} online{}", ["", " today", " this week", " this month", " this year"][range]);
        }
        let blocked = state.blocked.len();
        let active = self.apps.len() - blocked;
        match range {
            0 => format!("{active} apps online, {blocked} blocked"),
            1 => format!("{active} apps busy, {blocked} blocked today"),
            _ => format!("{active} apps busy, {blocked} blocked {}", ["this week", "this month", "this year"][range - 2]),
        }
    }

    /// How many running apps go around the VPN.
    pub fn skipping_vpn(&self, state: &State) -> usize {
        self.apps.iter().filter(|app| app.skips_vpn && app.shown_in[0] && !state.blocks(app)).count()
    }
}

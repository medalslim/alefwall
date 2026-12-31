//! What the window shows: the apps, and what the person chose. The numbers come from
//! `live.rs`, or from `sample.rs` when the made-up demo is asked for.

use alefwall_watch::flows::Unread;
use std::{collections::{BTreeMap, BTreeSet}, sync::Arc};

use alefwall_core::{
    diary::Day,
    explain::Explanation,
    groups::Group,
    misused::Tool,
    signature::Paper,
    verified::{Facts, Signature, in_words, is_on_list, is_verified},
};

use crate::{live::{doors::Ports, lines::Lines}, proof::clean};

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
    /// The program file to take the icon from, or a name that `icons.rs` knows.
    pub icon: String,
    pub maker: String,
    pub doing: String,
    pub to: String,
    pub land: String,
    pub amount: String,
    /// The same, apart: what comes and what goes. Only if that is counted.
    pub both: Option<[String; 2]>,
    /// Today, as an amount or a time, or nothing.
    pub used: String,
    /// Today's can include another app's, from when both shared a row.
    pub mixed: bool,
    /// It was online just now, and at any time that is still known.
    pub shown: bool,
    pub ever: bool,
    /// Bytes today, or minutes if they are not counted. Only to compare apps.
    pub today: u64,
    /// How much is in the two lanes of its tube, from 0 to 1: downloads, then uploads.
    pub power: [f32; 2],
    /// A line for the last hour, from 0 to 1.
    pub hour: Vec<f32>,
    pub file: String,
    /// The whole path, if it is known.
    pub path: String,
    /// The name of its program file alone, or nothing if that isn't known.
    pub program: String,
    /// What an unsigned file says about itself. Never proven, so nothing may depend on it.
    pub says: String,
    /// The fingerprint of a file without a valid signature.
    pub print: String,
    pub signature: Signature,
    /// Who stands behind it, if it is valid.
    pub paper: Option<Arc<Paper>>,
    /// Why its file wasn't checked, if there is more to say than that it couldn't be read.
    pub unchecked: &'static str,
    /// Its path is made to look like another one, so its file is never read.
    pub odd: bool,
    /// One of Windows' tools that attackers misuse, or named like one.
    pub tool: Option<Tool>,
    /// It has a connection to the internet now, or through the VPN to wherever it leads.
    pub reaches_out: bool,
    /// It has any connection, or an open UDP port.
    pub online: bool,
    /// It sends, and nothing comes back.
    pub unanswered: bool,
    /// Bytes each second, evened out over some time. None if they are not counted.
    pub steady: Option<f64>,
    /// The last minute in which it did something worth a line.
    pub last: Option<u64>,
    /// It is set to skip the VPN, which only counts while there is one.
    pub skips_vpn: bool,
    /// It is on the VPN's own list for that, also while the VPN is off.
    pub listed: bool,
    pub route: Route,
    /// The program that opened it and is on the VPN's list, by name. All of what it sends around
    /// the VPN goes there because of that.
    pub opened_by: Option<String>,
    /// How it uses the VPN, if that does not depend on what is blocked.
    pub vpn: Option<String>,
    pub places: Vec<Place>,
}

/// It sent much more on a day than it usually does. In words, and a week of days from 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Unusual {
    pub words: String,
    pub days: Vec<f32>,
}

/// Something that is worth a look, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub app: usize,
    pub minute: u64,
    pub what: What,
    pub title: String,
    pub words: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// It sent far more than usual. With its last days, from 0 to 1.
    Uploads(Vec<f32>),
    /// Nobody can say who made it, and it is new.
    New,
    /// Its path is made to look like another one.
    Odd,
    /// It skips the VPN only because this program opened it: its file, and its name.
    Skips { by: String, name: String },
}

impl What {
    /// What "This is fine" is about: 0 this file, 1 how much it sends, 2 who opened it.
    pub fn about(&self) -> i32 {
        match self {
            Self::New | Self::Odd => 0,
            Self::Uploads(_) => 1,
            Self::Skips { .. } => 2,
        }
    }
}

impl App {
    pub fn verified(&self, blocked: bool) -> bool {
        is_verified(&Facts { signature: &self.signature, blocked, new: false, tool: self.tool.is_some() })
    }

    /// A tool that attackers misuse is only worth a word while it is online.
    pub fn warns(&self) -> Option<Tool> {
        self.tool.filter(|tool| *tool != Tool::Runner && self.reaches_out)
    }

    /// A maker that isn't on our list is named, because that is what one wants to know.
    pub fn signature_text(&self) -> String {
        match &self.signature {
            found @ Signature::Valid(maker) if !is_on_list(found) => format!("Signed by {}", clean(maker)),
            found => in_words(found).into(),
        }
    }

    /// The line under its name: who signed it, or what there is to say instead.
    pub fn signer(&self) -> String {
        match &self.signature {
            Signature::Valid(maker) => format!("Signed by {}", clean(maker)),
            _ if self.maker.is_empty() => self.signature_text(),
            _ => self.maker.clone(),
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
    /// It is set to go around, but nothing shows yet that it does.
    Set,
    /// The same, and all of it still goes through.
    Late,
    /// It is the VPN.
    Itself,
    /// It stays in the person's own network.
    Near,
    /// Through a tunnel that leads only to some networks.
    Private,
}

impl Route {
    pub fn words(self) -> &'static str {
        match self {
            Self::Unknown => "Can't tell",
            Self::Open => "",
            Self::Through => "Through VPN",
            Self::Around => "Around the VPN",
            Self::Set => "Set to skip it",
            Self::Late => "Restart to skip",
            Self::Itself => "Your VPN",
            Self::Near => "Own network",
            Self::Private => "Private network",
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
    /// Two VPNs want the same internet, and have for a while.
    pub two_vpns: bool,
    /// Amounts may be in here twice: for the app, and for the VPN that carries it.
    pub twice: bool,
    /// The same for what went through a private network lately.
    pub private_twice: bool,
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
    /// Amounts were counted today.
    pub data: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct World {
    pub apps: Vec<App>,
    /// The order of the list.
    pub order: Vec<usize>,
    /// The keys of programs that share the row of another one, and which.
    pub parts: BTreeMap<String, usize>,
    /// Keys that rows had before, and the ones they have now.
    pub renamed: Vec<(String, String)>,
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
    /// The minute of this look.
    pub minute: u64,
    /// What is worth a look, the newest first.
    pub notes: Vec<Note>,
    /// Open ports, while the Ports page is open.
    pub ports: Option<Arc<Ports>>,
    /// Whose networks the data went to, while the My data page is open.
    pub moved: Option<Arc<crate::my_data::Moved>>,
}

/// What the person has chosen. Kept before each change, so it can be undone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// Chosen in the demo. In the real window it is what the guard said last.
    pub blocked: BTreeSet<String>,
    /// Would be blocked if Alefwall were on.
    pub chosen: BTreeSet<String>,
    /// Those of them that aren't blocked because blocking is off.
    pub marked: BTreeSet<String>,
    /// What the guard does with those apps, and with those whose helpers it stops, in words.
    pub held: BTreeMap<String, String>,
    /// What tried to connect lately and was stopped, in lines, the latest first.
    pub stopped: Vec<String>,
    /// How the guard is, for the report. Empty without one.
    pub guard: String,
    pub hidden: BTreeSet<String>,
    /// Apps that the person put in another group.
    pub moved: BTreeMap<String, Group>,
}

impl State {
    pub fn blocks(&self, app: &App) -> bool {
        self.blocked.contains(&app.key)
    }

    /// Anything of it is blocked, or should be.
    pub fn lists(&self, app: &App) -> bool {
        self.holds(app) || self.held.contains_key(&app.key)
    }

    /// Blocked now, or once Alefwall is on, or it should be.
    pub fn holds(&self, app: &App) -> bool {
        self.blocks(app) || self.chosen.contains(&app.key)
    }

    pub fn hides(&self, app: &App) -> bool {
        self.hidden.contains(&app.key)
    }

    /// What was chosen for a row stays when its key changes. If it was several apps, it holds
    /// for each. Returns whether anything was carried over.
    pub fn carry(&mut self, renamed: &[(String, String)]) -> bool {
        let mut done = BTreeSet::new();
        for (old, new) in renamed.iter().filter(|(old, new)| old != new) {
            if self.hidden.contains(old) {
                self.hidden.insert(new.clone());
                done.insert(old);
            }
            if let Some(&group) = self.moved.get(old) {
                self.moved.entry(new.clone()).or_insert(group);
                done.insert(old);
            }
        }
        for old in &done {
            self.hidden.remove(*old);
            self.moved.remove(*old);
        }
        !done.is_empty()
    }
}

/// Adds the app, or takes it out again. Returns whether it is in now.
pub fn toggle(apps: &mut BTreeSet<String>, key: &str) -> bool {
    !apps.remove(key) && apps.insert(key.into())
}

/// One thing in the list, from the top.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    Chart,
    /// The words above the first part of the list, with what to show and in which order.
    Head(String),
    /// The words above another part.
    Section(String),
    /// Something worth a look, by its position.
    Note(usize),
    Heading { group: Group, apps: usize, folded: bool },
    App(usize),
    /// An app in one line.
    Short(usize),
    /// An app and what it moved in the chosen time.
    Share(usize, Day),
    /// Apps that do nothing right now.
    Fold { count: usize, shown: bool },
    /// Short lines, with a title or without.
    Words(String, Vec<String>),
}

impl Entry {
    pub fn height(&self) -> f32 {
        match self {
            Self::Chart => 226.0,
            Self::Head(_) => 52.0,
            Self::Section(_) => 44.0,
            Self::Note(_) => 92.0,
            Self::Heading { .. } => 36.0,
            Self::Short(_) => 38.0,
            Self::Share(..) => 46.0,
            Self::App(_) => crate::traffic::ROW,
            Self::Fold { .. } => 40.0,
            Self::Words(title, lines) => (if title.is_empty() { 20.0 } else { 58.0 }) + 20.0 * lines.len() as f32,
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

    /// Whether to show an app. A search ignores "Hide verified", so it always finds what was
    /// asked for.
    pub fn wanted(&self, app: usize, query: &str, filter: Filter, hide_verified: bool, state: &State) -> bool {
        let (query, app) = (query.trim().to_lowercase(), &self.apps[app]);
        let (blocked, hidden) = (state.blocks(app), state.hides(app));
        let kept = match filter {
            Filter::All => !hidden && !(hide_verified && query.is_empty() && app.verified(blocked)),
            Filter::Blocked => state.lists(app),
            Filter::Hidden => hidden,
        };
        kept && app.name.to_lowercase().contains(&query)
    }

    pub fn group(&self, app: usize, state: &State) -> Group {
        let app = &self.apps[app];
        state.moved.get(&app.key).copied().unwrap_or(app.group)
    }

    /// Apps under the headings of their groups. A search opens every group, so that it always
    /// finds.
    pub fn grouped(&self, shown: &[usize], searching: bool, folded: &BTreeSet<Group>, state: &State) -> Vec<Entry> {
        let mut shown = shown.to_vec();
        shown.sort_by_key(|&app| self.group(app, state));
        let mut entries = Vec::new();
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
        [
            self.many[range - 1].then(|| "More new programs than fit in the list. The rest are together under \"Many other programs\"".into()),
            line("First time online", self.new[range - 1].iter().filter_map(name).collect()),
            line("Reached a new company", reached.iter().map(String::as_str).collect()),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// What the numbers on the right are.
    pub fn measure(&self) -> &'static str {
        match &self.live {
            Some(live) if !live.counting => "Connections",
            _ => "Speed",
        }
    }

    /// And those of today.
    pub fn measure_today(&self) -> &'static str {
        if self.live.as_ref().is_some_and(|live| !live.data) { "Time" } else { "Data" }
    }

    /// How many running apps go around the VPN: those on its own list, and those seen doing it.
    pub fn skipping_vpn(&self, state: &State) -> usize {
        self.apps.iter().filter(|app| ((app.skips_vpn && app.shown) || (app.online && app.route == Route::Around)) && !state.blocks(app)).count()
    }
}

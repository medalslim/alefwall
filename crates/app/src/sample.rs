//! Made-up data for the demo, `alefwall.exe --sample`. Nothing here is measured.

use std::{
    net::IpAddr,
    sync::{Arc, LazyLock},
    time::Duration,
};

use alefwall_core::{
    inbound::Why,
    companies::Company,
    conflicts::Conflict,
    counting::Amount,
    explain::{Facts, explain},
    groups,
    history::History,
    ports,
    verified::Signature,
};
use alefwall_watch::{
    flows::{Ends, State as Conn},
    kept::local_minute,
    vpn::Near,
};

use crate::{
    book::{self, Route, State, World},
    live::{
        doors::{self, Cause, Opener, Part, Port, Ports, Used},
        lines::{self, Line, Lines, Who},
    },
};

#[derive(Clone, Copy)]
struct App {
    name: &'static str,
    maker: &'static str,
    doing: &'static str,
    to: &'static str,
    land: &'static str,
    /// Kilobytes: per second now, then today, then this week.
    use_kb: [f64; 3],
    file: &'static str,
    /// What for, where, share of the traffic, port.
    places: &'static [(&'static str, &'static str, f32, u16)],
    /// Its traffic is mostly downloads.
    incoming: bool,
    /// The certificate name the made-up signature carries, if it has one.
    signed_by: Option<&'static str>,
    /// Set to skip the VPN.
    skips_vpn: bool,
}

const BUSIEST: [f64; 3] = [24_000.0, 41_000_000.0, 62_000_000.0];

#[rustfmt::skip]
const APPS: [App; 8] = [
    App { name: "Steam", maker: "Valve", doing: "Downloading", to: "Valve", land: "Germany", use_kb: BUSIEST, file: "steam.exe",
        places: &[("Probably a game", "Valve, Germany", 0.96, 443), ("Probably chat", "Valve, Germany", 0.04, 27020)], incoming: true, signed_by: Some("Valve Corp."), skips_vpn: false },
    App { name: "Chrome", maker: "Google", doing: "Probably video", to: "YouTube", land: "and 6 more", use_kb: [3_100.0, 5_200_000.0, 38_000_000.0], file: "chrome.exe",
        places: &[("Probably video", "YouTube, Netherlands", 0.82, 443), ("Probably ads", "Google, Ireland", 0.11, 443), ("5 more places", "Several countries", 0.07, 443)], incoming: true, signed_by: Some("Google LLC"), skips_vpn: false },
    App { name: "League of Legends", maker: "Riot Games", doing: "Probably in a match", to: "Riot Games", land: "Australia", use_kb: [48.0, 210_000.0, 1_900_000.0], file: "League of Legends.exe",
        places: &[("Probably a match", "Riot Games, Australia", 1.0, 5100)], incoming: false, signed_by: Some("Riot Games, Inc."), skips_vpn: true },
    App { name: "Discord", maker: "Discord Inc.", doing: "Probably voice chat", to: "Discord", land: "Netherlands", use_kb: [12.0, 340_000.0, 2_600_000.0], file: "Discord.exe",
        places: &[("Probably voice", "Discord, Netherlands", 0.70, 50004), ("Probably messages", "Discord, USA", 0.08, 443), ("Probably pictures", "Discord, USA", 0.22, 443)], incoming: false, signed_by: Some("Discord Inc."), skips_vpn: false },
    App { name: "setup_helper", maker: "Publisher not known", doing: "Tried to go online", to: "Not known", land: "", use_kb: [0.0; 3], file: "setup_helper.exe",
        places: &[("Purpose unknown", "Not known", 0.0, 443)], incoming: false, signed_by: None, skips_vpn: false },
    App { name: "Mullvad VPN", maker: "Mullvad VPN AB", doing: "Your VPN, connected", to: "Mullvad", land: "Sweden", use_kb: [2.0, 9_000.0, 60_000.0], file: "mullvad-daemon.exe",
        places: &[("VPN service", "Mullvad, Sweden", 1.0, 51820)], incoming: false, signed_by: Some("Mullvad VPN AB"), skips_vpn: false },
    App { name: "Windows Update", maker: "Microsoft", doing: "Checking for updates", to: "Microsoft", land: "Ireland", use_kb: [1.0, 820_000.0, 2_100_000.0], file: "svchost.exe (wuauserv)",
        places: &[("Security updates", "Microsoft, Ireland", 1.0, 443)], incoming: true, signed_by: Some("Microsoft Windows Publisher"), skips_vpn: false },
    App { name: "OneDrive", maker: "Microsoft", doing: "Up to date", to: "Microsoft", land: "Ireland", use_kb: [1.0, 64_000.0, 730_000.0], file: "OneDrive.exe",
        places: &[("Probably file sync", "Microsoft, Ireland", 1.0, 443)], incoming: false, signed_by: Some("Microsoft Corporation"), skips_vpn: false },
];

/// All of them. Test builds can ask for a long list.
fn apps() -> &'static [App] {
    static ALL: LazyLock<Vec<App>> = LazyLock::new(|| {
        #[allow(unused_mut)]
        let mut all = APPS.to_vec();
        #[cfg(feature = "trial")]
        for i in APPS.len()..crate::trial::number("ALEFWALL_TRIAL_APPS").unwrap_or(0) {
            let app = APPS[i % APPS.len()];
            let name = format!("{} {}", app.name, i / APPS.len() + 1);
            all.push(App { name: name.leak(), ..app });
        }
        all
    });
    &ALL
}

/// The pause between two looks at the data.
pub fn pause() -> Duration {
    #[cfg(feature = "trial")]
    if let Some(ms) = crate::trial::number("ALEFWALL_TRIAL_DATA_EACH") {
        return Duration::from_millis(ms);
    }
    Duration::from_secs(1)
}

/// Where the made-up numbers come from: always the same ones, except in tests.
pub fn source() -> impl FnMut() -> Arc<World> + Send + 'static {
    #[cfg(feature = "trial")]
    let mut turn = 0u64;
    move || {
        #[cfg(feature = "trial")]
        {
            turn += 1;
            if let Some(kb) = crate::trial::data(turn) {
                return Arc::new(world(&kb));
            }
        }
        first()
    }
}

/// The usual numbers.
pub fn first() -> Arc<World> {
    Arc::new(world(&apps().iter().map(|app| app.use_kb[0]).collect::<Vec<_>>()))
}

#[cfg(feature = "trial")]
pub fn count() -> usize {
    apps().len()
}

fn world(kb: &[f64]) -> World {
    let app = |(app, &kb): (&App, &f64)| {
        let signature = app.signed_by.map_or(Signature::None, |name| Signature::Valid(name.into()));
        let place = |(i, &(what, place, share, port)): (usize, &(&str, &str, f32, u16))| book::Place {
            what: what.into(),
            place: place.into(),
            share,
            port: ports::describe(port),
            // From the range kept for examples.
            address: format!("203.0.113.{} (sample)", 10 + app.name.len() + i),
        };
        // As on this PC, the part before the first bracket names the file.
        let group = groups::group(&signature, app.file.split(" (").next().unwrap_or(app.file));
        let ports: Vec<_> = app.places.iter().map(|place| place.3).collect();
        let (most, least) = (kb * 950.0, kb * 50.0);
        let (down, up) = if app.incoming { (most, least) } else { (kb * 500.0, kb * 500.0) };
        let explained = explain(&Facts {
            group,
            signature: &signature,
            services: false,
            lost: false,
            many: false,
            left_alone: false,
            odd: false,
            doubt: None,
            tool: false,
            vpn: (app.name == "Mullvad VPN").then_some(true),
            ports: &ports,
            nearby: &[],
            minutes: 60,
            down: Some(down),
            up: Some(up),
        });
        book::App {
            key: app.name.into(),
            name: app.name.into(),
            group,
            explained,
            rate: Some((down, up)),
            icon: app.name.into(),
            maker: app.maker.into(),
            doing: app.doing.into(),
            to: app.to.into(),
            land: app.land.into(),
            today: (app.use_kb[1] * 1000.0) as u64,
            amount: amount(kb, 0),
            used: some(app.use_kb[1], 1),
            shown: true,
            ever: true,
            mixed: false,
            both: {
                let down = kb * if app.incoming { 0.95 } else { 0.5 };
                Some([down, kb - down].map(|kb| some(kb, 0)))
            },
            power: [down, up].map(|bytes| power(bytes / 1000.0)),
            hour: hour(app),
            file: app.file.into(),
            path: String::new(),
            program: app.file.split(" (").next().unwrap_or(app.file).into(),
            says: String::new(),
            signature,
            paper: None,
            unchecked: "",
            odd: false,
            tool: None,
            reaches_out: true,
            online: true,
            unanswered: false,
            steady: Some(down + up),
            last: (kb < LEAST).then(|| local_minute() - app.name.len() as u64 * 7),
            print: String::new(),
            skips_vpn: app.skips_vpn,
            listed: false,
            route: match app.name {
                MULLVAD => Route::Itself,
                _ if app.skips_vpn => Route::Around,
                _ => Route::Through,
            },
            opened_by: None,
            vpn: None,
            places: app.places.iter().enumerate().map(place).collect(),
        }
    };
    let apps: Vec<_> = apps().iter().zip(kb).map(app).collect();
    let ports = doors::is_reading().then(ports);
    let lines = lines::is_listing().then(lines);
    let new = apps.iter().position(|app| app.name == HELPER).map(|app| book::Note {
        app,
        minute: local_minute() - 200,
        what: book::What::New,
        title: "New, maker not known".into(),
        words: "It has no signature, so nobody can say who made it. It was online for the first time today and has sent 9.4\u{a0}MB.".into(),
    });
    let mut world = World { order: (0..apps.len()).collect(), notes: new.into_iter().collect(), apps, lines, ports, minute: local_minute(), ..World::default() };
    world.moved = Some(Arc::new(crate::my_data::made_up(&world)));
    world
}

/// Made-up open ports of the same apps.
fn ports() -> Arc<Ports> {
    let all = lines();
    let who = |name: &str| all.all.iter().find(|line| line.who.name == name).map(|line| Who::clone(&line.who)).unwrap_or_default();
    let port = |part: Part, number: u16, udp: bool| {
        let rule = Cause { id: "made-up".into(), name: "Made-up rule".into(), tied: number != 5353, limited: false, fixed: false };
        Port {
            number,
            udp,
            addresses: [if part == Part::Here { [127, 0, 0, 1] } else { [0; 4] }.into()].into(),
            pids: [4000 + u32::from(number) % 900 * 4].into(),
            why: if part == Part::Open { Why::Rules } else { Why::NoRule },
            causes: (part == Part::Open).then_some(rule).into_iter().collect(),
            kinds: [1].into(),
            ..Port::default()
        }
    };
    let opener = |part: Part, name: &str, ports: &[(u16, bool)]| Opener { part, who: who(name), ports: ports.iter().map(|&(number, udp)| port(part, number, udp)).collect(), used: false, print: (name == HELPER).then(|| "c".repeat(64)) };
    let many: Vec<_> = (0..14).map(|n| (51_200 + n * 7, true)).collect();
    Arc::new(Ports {
        openers: vec![
            opener(Part::Open, "setup_helper", &[(4444, false), (8700, true), (8800, true)]),
            opener(Part::Open, "Steam", &[(27_036, false), (27_036, true)]),
            opener(Part::Open, "Windows Update", &[(7680, false), (5353, true)]),
            opener(Part::Kept, "Chrome", &many),
            opener(Part::Kept, "Windows Update", &[(445, false)]),
            opener(Part::Here, "Discord", &[(6463, false)]),
            opener(Part::Here, "Steam", &[(27_060, false)]),
        ],
        used: [(443, 6), (27_020, 1), (50_004, 1), (51_820, 1)].map(|(number, apps)| Used { number, apps }).into(),
        unread: Default::default(),
        ruled: true,
    })
}

/// Made-up connections of the same apps, always the same ones.
fn lines() -> Arc<Lines> {
    static ALL: LazyLock<Arc<Lines>> = LazyLock::new(|| {
        let now = local_minute();
        let mut all = Vec::new();
        for (at, app) in APPS.iter().enumerate() {
            let known = app.signed_by.is_some();
            let service = app.file.starts_with("svchost");
            let services: Vec<String> = if service { vec!["Windows Update".into()] } else { Vec::new() };
            let path = format!("C:\\Example\\{}", app.file.split(" (").next().unwrap_or(app.file));
            let who = Arc::new(Who {
                vpn: false,
                key: app.name.into(),
                name: app.name.into(),
                icon: app.name.into(),
                maker: app.maker.into(),
                signed: if known { "Verified" } else { "Not signed" },
                doubt: if known { "" } else { "The program isn't signed, so nobody vouches for who made it." },
                sort: app.name.to_lowercase(),
                words: format!("{} {} {path}", app.name, app.maker).to_lowercase(),
                path,
                services,
            });
            for (which, place) in app.places.iter().enumerate() {
                for turn in 0..(1.0 + place.2 * 5.0) as u16 {
                    let n = all.len() as u16;
                    // From the ranges kept for examples.
                    let v6 = n % 7 == 3;
                    let end = |last: u16| if v6 { IpAddr::from([0x2001, 0xdb8, 0, 0, 0, 0, 0, last]) } else { [203, 0, 113, last as u8].into() };
                    let bytes = (app.use_kb[1] * f64::from(place.2) * 1000.0 / f64::from(turn + 1).powi(2)) as u64;
                    let vpn = app.name == MULLVAD;
                    let land = place.1.rsplit(", ").next().and_then(|land| Some(match land {
                        "Germany" => "DE", "Netherlands" => "NL", "Ireland" => "IE", "Australia" => "AU", "USA" => "US", "Sweden" => "SE", _ => return None,
                    }));
                    all.push(Arc::new(Line {
                        id: 1 + u32::from(n),
                        ends: Ends { pid: 4000 + at as u32 * 316, udp: vpn || place.3 > 5000 && place.3 != 27020, local: [192, 0, 2, 10].into(), local_port: 50_000 + n, remote: end(10 + n), port: place.3 },
                        inward: Some(false),
                        began: now.saturating_sub(u64::from(n) * 7),
                        seen_begin: true,
                        state: if n % 9 == 4 { Conn::Ended } else { Conn::Open },
                        amount: Some(if app.incoming { Amount { down: bytes, up: bytes / 19 } } else { Amount { down: bytes / 2, up: bytes / 2 } }),
                        who: who.clone(),
                        company: known.then_some(Company { name: app.maker, land: land.or((which > 0).then_some("US")) }),
                        near: Near::Far,
                        route: if vpn { Route::Itself } else if app.skips_vpn { Route::Around } else { Route::Through },
                    }));
                }
            }
        }
        Arc::new(Lines { all, whole: true, ..Lines::default() })
    });
    ALL.clone()
}

/// The unknown program is blocked from the start.
pub const HELPER: &str = "setup_helper";
pub const MULLVAD: &str = "Mullvad VPN";

pub fn state() -> State {
    State { blocked: [HELPER.into()].into(), ..State::default() }
}

pub fn vpn_text(world: &World, state: &State, app: usize) -> &'static str {
    let app = &world.apps[app];
    let vpn_blocked = state.blocked.contains(MULLVAD);
    match () {
        _ if vpn_blocked && app.key == MULLVAD => "Blocked",
        _ if state.blocks(app) => "App is blocked",
        _ if vpn_blocked => "VPN is blocked",
        _ if app.key == MULLVAD => "On",
        _ if app.skips_vpn => "Not used",
        _ => "Used",
    }
}

/// Problems for the sample window, in the order they were noticed.
pub const CONFLICTS: [Conflict; 4] = [
    Conflict::SecondFirewall,
    Conflict::VpnOff,
    Conflict::RulesChanged,
    Conflict::VpnBlocking,
];

/// Below this many KB a second, or in all, there is as good as nothing.
const LEAST: f64 = 0.5;

/// An amount, or a dash for as good as nothing.
pub fn some(kb: f64, range: usize) -> String {
    if kb < LEAST { "–".into() } else { amount(kb, range) }
}

/// How much is going on right now, from 0 to 1. The power keeps small apps visible.
pub fn power(kb: f64) -> f32 {
    if kb < LEAST {
        return 0.0;
    }
    (kb / BUSIEST[0]).min(1.0).powf(0.2) as f32
}

pub fn amount(kb: f64, range: usize) -> String {
    let (value, unit) = match kb {
        _ if kb >= 1e9 => (kb / 1e9, "TB"),
        _ if kb >= 1e6 => (kb / 1e6, "GB"),
        _ if kb >= 1e3 => (kb / 1e3, "MB"),
        _ => (kb, "KB"),
    };
    let digits = usize::from(unit != "KB" && value < 10.0);
    let per_second = if range == 0 { "/s" } else { "" };
    // Half goes up, so that what is worth a number never shows as 0.
    let value = if digits == 0 { value.round() } else { value };
    format!("{value:.digits$} {unit}{per_second}")
}

/// A made-up last hour as 36 bars from 0 to 1, passed through the real history.
fn hour(app: &App) -> Vec<f32> {
    let mut history = History::default();
    for bar in (0..36).filter(|_| app.use_kb[1] > 0.0) {
        let wave = (bar as f64 * 0.4 + app.name.len() as f64).sin().abs();
        let level = 8.0 + 26.0 * wave + if bar > 16 { 26.0 } else { 0.0 };
        history.add(bar * 100, (level * 1_000.0) as u64);
    }
    history
        .bars(3_599, 36)
        .into_iter()
        .map(|bytes| bytes as f32 / 64_000.0)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(key: &str) -> usize {
        APPS.iter().position(|app| app.name == key).unwrap()
    }

    #[test]
    fn what_is_worth_a_number_is_never_0() {
        assert_eq!([0.0, 0.49, 0.5, 1.5, 999.0].map(|kb| some(kb, 0)), ["–", "–", "1 KB/s", "2 KB/s", "999 KB/s"]);
        assert!(power(0.49) == 0.0 && power(0.5) > 0.0);
    }

    #[test]
    fn amounts_match_the_design() {
        assert_eq!(amount(24_000.0, 0), "24 MB/s");
        assert_eq!(amount(3_100.0, 0), "3.1 MB/s");
        assert_eq!(amount(48.0, 0), "48 KB/s");
        assert_eq!(amount(5_200_000.0, 1), "5.2 GB");
        assert_eq!(amount(1_173_000_000.0, 1), "1.2 TB");
    }

    #[test]
    fn hour_fills_the_graph_only_for_apps_with_traffic() {
        assert!(
            hour(&apps()[0])
                .iter()
                .all(|&level| level > 0.0 && level <= 1.0)
        );
        assert_eq!(hour(&apps()[4]), [0.0; 36]);
    }

    #[test]
    fn groups_fold_move_and_open_for_a_search() {
        use crate::book::Entry::{self, *};
        use alefwall_core::groups::Group;
        let world = first();
        let entries = |query: &str, folded: &[Group], state: &State| {
            let shown: Vec<_> = world.order.iter().copied().filter(|&app| world.wanted(app, query, crate::book::Filter::All, false, state)).collect();
            world.grouped(&shown, !query.is_empty(), &folded.iter().copied().collect(), state)
        };
        let heading = |group, apps, folded| Heading { group, apps, folded };
        let all = entries("", &[], &state());
        assert_eq!(all[..6], [heading(Group::Unsure, 1, false), App(at(HELPER)), heading(Group::Games, 2, false), App(0), App(2), heading(Group::Browsing, 1, false)]);
        assert_eq!(all.iter().filter(|entry| matches!(entry, Heading { .. })).count(), 7, "only groups with apps");
        let folded = entries("", &[Group::Games], &state());
        assert_eq!(folded[2..4], [heading(Group::Games, 2, true), heading(Group::Browsing, 1, false)]);
        assert_eq!(entries("steam", &[Group::Games], &state()), [heading(Group::Games, 1, false), App(0)]);
        let mut moved = state();
        moved.moved.insert("Steam".into(), Group::Chat);
        assert_eq!(world.group(0, &moved), Group::Chat);
        assert_eq!(entries("steam", &[], &moved)[0], heading(Group::Chat, 1, false));
        assert_eq!(all.iter().map(Entry::height).sum::<f32>(), 7.0 * 36.0 + 50.0 * world.apps.len() as f32);
    }

    #[test]
    fn filters_and_search() {
        use crate::book::Filter::*;
        let world = first();
        let shown = |q, f, v, s: &State| world.order.iter().copied().filter(|&app| world.wanted(app, q, f, v, s)).collect::<Vec<_>>();
        let none = state();
        let mut some = none.clone();
        some.hidden.extend(["Steam", HELPER].map(String::from));
        assert_eq!(shown("", All, false, &none).len(), 8);
        assert_eq!(
            shown("", All, true, &none),
            [at(HELPER)],
            "blocked and unsigned always stays"
        );
        assert_eq!(shown(" MULL ", All, true, &none), [at(MULLVAD)]);
        assert_eq!(shown("", All, false, &some).len(), 6);
        assert_eq!(shown("", Hidden, true, &some), [0, at(HELPER)]);
        assert_eq!(shown("", Blocked, true, &some), [at(HELPER)]);
        assert!(shown("nothing", All, false, &none).is_empty());
        // A verified app that is blocked is never hidden with the verified ones.
        some.blocked.insert("Chrome".into());
        assert_eq!(shown("", All, true, &some), [1]);
    }

    #[test]
    fn levels_stay_in_range() {
        for app in apps() {
            assert!((0.0..=1.0).contains(&power(app.use_kb[0])));
            assert_eq!((power(0.4), some(0.4, 0), some(0.6, 0)), (0.0, "–".into(), "1 KB/s".into()));
        }
    }

    #[test]
    fn vpn_words_follow_what_is_blocked() {
        let (world, mut state) = (first(), state());
        let text = |state: &State, app| vpn_text(&world, state, app);
        assert_eq!((text(&state, 0), text(&state, 2)), ("Used", "Not used"));
        assert_eq!((text(&state, at(HELPER)), world.skipping_vpn(&state)), ("App is blocked", 1));
        state.blocked.extend([MULLVAD, "League of Legends"].map(String::from));
        assert_eq!(text(&state, at(MULLVAD)), "Blocked");
        assert_eq!((text(&state, 0), world.skipping_vpn(&state)), ("VPN is blocked", 0));
    }
}

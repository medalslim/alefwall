//! What an engine does with a plan has to be what the rules say, for every kind of program.

use std::net::IpAddr;

use alefwall_engine::{FilterEngine, Plan, Problem, pretend::Pretend};
use alefwall_rules::{Action, Essential, File, Mode, Program, Rule, Rules, Verdict};

fn file(path: &str) -> File {
    File::new(path).unwrap()
}

const AWAY: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(203, 0, 113, 1));
const HOME: [IpAddr; 2] = [IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), IpAddr::V6(std::net::Ipv6Addr::LOCALHOST)];

fn essential() -> Essential {
    Essential::new(r"C:\Windows", r"C:\Program Files", r"C:\ProgramData")
}

fn rules(mode: Mode) -> Rules {
    let mut rules = Rules::default();
    rules.mode = mode;
    for (path, publisher, action) in [
        (r"C:\Apps\app-1.0\blocked.exe", Some("A"), Action::Block),
        (r"C:\Apps\app-1.0\allowed.exe", Some("A"), Action::Allow),
        (r"C:\Apps\plain.exe", None, Action::Allow),
    ] {
        rules.set(Rule { name: "x".into(), file: file(path), publisher: publisher.map(Into::into), action }, &essential()).unwrap();
    }
    rules
}

#[test]
fn the_engine_does_what_the_rules_say() {
    let paths = [
        r"C:\Apps\app-1.0\blocked.exe", r"C:\Apps\app-2.0\Blocked.exe", r"C:\Apps\app-1.0\allowed.exe", r"C:\Apps\app-2.0\allowed.exe", r"C:\Apps\plain.exe", r"C:\Apps\new.exe",
        r"C:\Windows\System32\svchost.exe", r"C:\Program Files\Mullvad VPN\resources\mullvad-daemon.exe", r"C:\Users\Example\svchost.exe",
    ].map(file);
    for mode in [Mode::Off, Mode::BlockChosen, Mode::AskFirst] {
        for publisher in [None, Some("A"), Some("B")] {
            let seen: Vec<_> = paths.iter().map(|file| Program { file, publisher }).collect();
            let rules = rules(mode);
            let mut engine = Pretend::default();
            engine.apply(&Plan::new(&rules, &seen, &essential())).unwrap();
            for program in &seen {
                let allowed = rules.decide(*program, &essential()) == Verdict::Allow;
                assert_eq!(engine.passes(program.file, AWAY), allowed, "{mode:?} {program:?}");
                assert!(HOME.iter().all(|home| engine.passes(program.file, *home)));
            }
            assert_eq!(engine.count().unwrap() == 0, mode == Mode::Off);
        }
    }
}

#[test]
fn blocked_apps_and_the_essentials_need_not_have_been_seen() {
    let mut engine = Pretend::default();
    engine.apply(&Plan::new(&rules(Mode::BlockChosen), &[], &essential())).unwrap();
    assert!(!engine.passes(&file(r"C:\Apps\app-1.0\blocked.exe"), AWAY) && engine.passes(&file(r"C:\Apps\new.exe"), AWAY));
    engine.apply(&Plan::new(&rules(Mode::AskFirst), &[], &essential())).unwrap();
    assert!(essential().files().all(|file| engine.passes(&file, AWAY)));
}

#[test]
fn only_other_versions_of_a_blocked_app_are_added() {
    let mut plan = Plan::new(&rules(Mode::BlockChosen), &[], &essential());
    let (version, other) = (file(r"C:\Apps\app-3.0\blocked.exe"), file(r"C:\Apps\app-3.0\allowed.exe"));
    plan.block_with_its_app(version.clone());
    plan.block_with_its_app(other.clone());
    let blocked: Vec<_> = plan.blocked().collect();
    assert!(blocked.len() == 2 && blocked.contains(&&version) && !blocked.contains(&&other));
}

#[test]
fn a_failed_change_leaves_what_was_there() {
    let mut engine = Pretend::default();
    engine.apply(&Plan::new(&rules(Mode::BlockChosen), &[], &essential())).unwrap();
    let before = engine.count().unwrap();
    engine.fail = Some(Problem::Windows(5));
    assert_eq!(engine.apply(&Plan::default()), Err(Problem::Windows(5)));
    assert_eq!(engine.count().unwrap(), before);
    engine.clear().unwrap();
    assert_eq!(engine.count(), Ok(0));
    assert!(engine.passes(&file(r"C:\Apps\app-1.0\blocked.exe"), AWAY));
}

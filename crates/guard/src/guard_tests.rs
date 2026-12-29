use std::net::{IpAddr, Ipv4Addr};

use alefwall_engine::pretend::Pretend;
use alefwall_guard::wire::App;
use alefwall_rules::Refused;

use super::*;

const AWAY: IpAddr = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 1));
const ME: &str = "S-1-5-21-1";
const OTHER: &str = "S-1-5-21-2";

/// A folder with programs, removed at the end.
/// Written out, because on some PCs it has a short name such as LONGNA~1.
fn temporary() -> PathBuf {
    let folder = fs::canonicalize(std::env::temp_dir()).unwrap();
    folder.to_str().unwrap().trim_start_matches(r"\\?\").into()
}

struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Self {
        let folder = temporary().join(format!("alefwall-guard-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    /// The text in a program is who signed it.
    fn program(&self, name: &str, signer: &str) -> File {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, signer).unwrap();
        File::new(path.to_str().unwrap()).unwrap()
    }

    fn guard(&self) -> Guard<Pretend> {
        let publisher = |path: &Path| fs::read_to_string(path).ok().filter(|text| !text.is_empty());
        Guard::new(Pretend::default(), self.0.join("rules.json"), Essential::new(r"C:\Windows", r"C:\Program Files", r"C:\ProgramData"), publisher, |file| file.path().contains("Antivirus"))
    }

    /// With "Ask me first", which can't be used yet.
    fn asking(&self) -> Guard<Pretend> {
        Guard { asks: true, ..self.guard() }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Guard<Pretend> {
    /// By an administrator's account, as on most PCs.
    fn asked(&mut self, order: Order, sid: &str, approved: bool, now: u64) -> Reply {
        self.answer(order, &By { sid, approved, administrator: true }, now)
    }

    fn about(&self, now: u64) -> Status {
        self.status(&By { sid: ME, approved: false, administrator: true }, now)
    }

    fn passes(&self, file: &File) -> bool {
        self.engine.passes(file, AWAY)
    }

    fn state(&self, now: u64) -> State {
        self.about(now).state
    }

    fn unblock(&mut self, files: &[&File], now: u64) -> Reply {
        self.approved(unblock(files), now)
    }

    fn block(&mut self, file: &File, now: u64) -> Reply {
        self.asked(block(&[file], false), ME, false, now)
    }

    /// Turned on, and everything still works.
    fn on(&mut self, now: u64) {
        assert_eq!(self.asked(Order::TurnOn { mode: Mode::BlockChosen }, ME, false, now), Reply::Done);
        if self.unconfirmed.is_some() {
            assert_eq!(self.asked(Order::Confirm, ME, false, now), Reply::Done);
        }
    }

    fn approved(&mut self, big: Big, now: u64) -> Reply {
        let Reply::Number { number, .. } = self.asked(Order::Propose(big), ME, false, now) else { panic!() };
        self.asked(Order::Approve { number }, OTHER, true, now)
    }
}

fn apps(files: &[&File]) -> Vec<App> {
    files.iter().map(|&file| App { name: "App".into(), file: file.clone() }).collect()
}

fn block(files: &[&File], sure: bool) -> Order {
    Order::Block { apps: apps(files), sure }
}

fn unblock(files: &[&File]) -> Big {
    Big::Unblock { apps: files.iter().map(|&file| App { name: "App".into(), file: file.clone() }).collect() }
}

/// Blocking was just turned on, with one app blocked.
fn just_on(place: &Place) -> (Guard<Pretend>, File) {
    let (mut guard, app) = (place.guard(), place.program("a.exe", "A"));
    guard.block(&app, 0);
    assert_eq!(guard.asked(Order::TurnOn { mode: Mode::BlockChosen }, ME, false, 100), Reply::Done);
    assert!(!guard.passes(&app) && guard.about(100).unconfirmed == Some(60));
    (guard, app)
}

fn saved_mode(place: &Place) -> Mode {
    place.guard().rules.mode
}

#[test]
fn without_an_answer_blocking_turns_itself_off() {
    let place = Place::new("silence");
    let (mut guard, app) = just_on(&place);
    let looks = |guard: &Guard<Pretend>, now| (guard.state(now), guard.about(now).unconfirmed, guard.next(now));
    guard.tick(159);
    assert_eq!((looks(&guard, 159), guard.passes(&app)), ((State::On, Some(1), 1), false));
    // Turning it on again gives no more time, and is no answer.
    assert_eq!(guard.asked(Order::TurnOn { mode: Mode::BlockChosen }, ME, false, 159), Reply::Done);
    guard.tick(160);
    assert!(guard.passes(&app) && guard.state(160) == State::Off);
    assert_eq!((guard.about(160).notice, guard.about(160).blocks), (Some(Notice::Unconfirmed), 1), "the app stays marked");
    assert_eq!(guard.asked(Order::Confirm, ME, false, 161), Reply::No(No::Unknown), "too late");
    assert!(guard.passes(&app));
    // Also said after a restart, until somebody has chosen anew. That always works.
    assert_eq!(place.guard().notice, Some(Notice::Unconfirmed));
    guard.on(200);
    assert!(!guard.passes(&app) && guard.about(5_000).notice.is_none());
    guard.tick(5_000);
    assert_eq!((guard.state(5_000), saved_mode(&place), place.guard().notice), (State::On, Mode::BlockChosen, None));
}

#[test]
fn time_asleep_counts_even_if_the_answer_comes_first() {
    let place = Place::new("asleep");
    let (mut guard, app) = just_on(&place);
    // An hour later, and no look in between.
    assert_eq!(guard.asked(Order::Confirm, ME, false, 3_700), Reply::No(No::Unknown));
    assert!(guard.passes(&app) && guard.state(3_700) == State::Off && saved_mode(&place) == Mode::Off);
}

#[test]
fn a_restart_or_a_fault_before_the_answer_means_off() {
    let place = Place::new("restart");
    let (mut guard, app) = just_on(&place);
    // Other changes meanwhile don't save it as on either.
    let other = place.program("b.exe", "B");
    assert_eq!(guard.block(&other, 101), Reply::Done);
    guard.approved(Big::Export, 101);
    assert!(!guard.passes(&other));
    drop(guard);
    let mut again = place.guard();
    again.tick(0);
    assert!(again.passes(&app) && again.passes(&other) && again.state(0) == State::Off);
    assert_eq!((again.about(0).notice, again.about(0).blocks, again.about(0).unconfirmed), (Some(Notice::Unconfirmed), 2, None));
}

#[test]
fn only_a_person_who_turns_it_on_starts_the_clock() {
    let place = Place::new("clock");
    let (mut guard, app) = just_on(&place);
    assert_eq!(guard.asked(Order::Confirm, ME, false, 110), Reply::Done);
    let sure = |guard: &Guard<Pretend>, now| guard.about(now).unconfirmed.is_none() && guard.state(now) == State::On;
    assert!(sure(&guard, 110));
    // A rule that is added later, turning it on once more, a part of the shield, the end of a pause.
    let other = place.program("b.exe", "B");
    guard.block(&other, 200);
    assert!(sure(&guard, 200));
    guard.asked(Order::TurnOn { mode: Mode::BlockChosen }, ME, false, 210);
    assert!(sure(&guard, 210));
    guard.asked(Order::Shield(Shield { widgets: true, ..Shield::default() }), ME, false, 220);
    assert!(sure(&guard, 220));
    assert_eq!(guard.approved(Big::Pause, 300), Reply::Done);
    guard.tick(601);
    assert!(sure(&guard, 601) && !guard.passes(&app));
    guard.approved(Big::Pause, 5_000);
    guard.asked(Order::Resume, ME, false, 5_010);
    assert!(sure(&guard, 5_010));
    guard.tick(9_000);
    assert!(sure(&guard, 9_000) && !guard.passes(&app) && !guard.passes(&other));
    // Nor the start of Windows.
    let mut again = place.guard();
    again.tick(0);
    again.tick(500);
    assert!(sure(&again, 500) && !again.passes(&app));
    // The privacy shield turns it on too, if it was off.
    again.approved(Big::TurnOff, 600);
    again.asked(Order::Shield(Shield { widgets: true, ..Shield::default() }), ME, false, 700);
    assert_eq!(again.about(700).unconfirmed, Some(60));
    again.tick(760);
    assert_eq!(again.state(760), State::Off);
}

#[test]
fn only_those_who_may_turn_it_on_confirm_it() {
    let place = Place::new("who");
    let (mut guard, app) = just_on(&place);
    let by = |sid| By { sid, approved: false, administrator: false };
    let may = |guard: &mut Guard<Pretend>, sid| matches!(guard.answer(Order::Status, &by(sid), 110), Reply::Status(status) if status.may_confirm);
    for order in [Order::Confirm, Order::TakeBack] {
        assert_eq!(guard.answer(order, &by(OTHER), 110), Reply::No(No::NotAllowed));
    }
    assert!(!may(&mut guard, OTHER) && guard.about(110).unconfirmed == Some(50));
    // Nobody can hide behind a pause.
    for big in [Big::Pause, Big::PauseFor { minutes: 5 }] {
        assert_eq!(guard.asked(Order::Propose(big), ME, false, 110), Reply::No(No::Nonsense));
    }
    // Taking it back needs no question. Nothing had counted yet.
    assert_eq!(guard.asked(Order::TakeBack, ME, false, 111), Reply::Done);
    assert!(guard.passes(&app) && guard.about(111).notice == Some(Notice::TakenBack) && place.guard().notice.is_none());
    assert_eq!(guard.asked(Order::TakeBack, ME, false, 111), Reply::No(No::Unknown));

    // An ordinary account that Windows asked an administrator about answers for itself.
    let Reply::Number { number, .. } = guard.answer(Order::TurnOn { mode: Mode::BlockChosen }, &by(OTHER), 200) else { panic!() };
    assert_eq!(guard.asked(Order::Approve { number }, ME, true, 200), Reply::Done);
    assert!(may(&mut guard, OTHER) && !may(&mut guard, "S-1-5-21-3"));
    assert_eq!(guard.answer(Order::Confirm, &by(OTHER), 210), Reply::Done);
    // Once confirmed, it goes off only as before.
    assert_eq!(guard.answer(Order::TakeBack, &by(OTHER), 211), Reply::No(No::Unknown));
    assert!(!guard.passes(&app) && saved_mode(&place) == Mode::BlockChosen);
}

#[test]
fn an_answer_that_cannot_be_saved_is_none() {
    let place = Place::new("unsaved");
    let (mut guard, app) = just_on(&place);
    guard.locked = true;
    assert_eq!(guard.asked(Order::Confirm, ME, false, 110), Reply::No(No::NotSaved));
    guard.tick(160);
    assert!(guard.passes(&app) && guard.state(160) == State::Off);
    // And it doesn't go on at all if that can't be saved.
    assert_eq!(guard.asked(Order::TurnOn { mode: Mode::BlockChosen }, ME, false, 170), Reply::No(No::NotSaved));
    assert!(guard.about(170).unconfirmed.is_none() && guard.passes(&app));
}

#[test]
fn it_begins_off_and_blocks_only_after_it_was_turned_on() {
    let place = Place::new("begins");
    let app = place.program("a.exe", "A");
    let mut guard = place.guard();
    guard.tick(0);
    assert_eq!((guard.state(0), guard.engine.applied), (State::Off, 0));
    assert_eq!(guard.block(&app, 1), Reply::Done);
    assert!(guard.passes(&app) && guard.engine.count() == Ok(0));
    guard.on(2);
    assert!(!guard.passes(&app) && guard.state(2) == State::On);
    // The same after a restart.
    let mut again = place.guard();
    again.tick(0);
    assert!(!again.passes(&app) && again.state(0) == State::On);
    assert_eq!(again.unblock(&[&app], 3), Reply::Done);
    assert!(again.passes(&app));
}

const REPORTS: Shield = Shield { reports: true, search: false, widgets: false, feedback: false };
const SEARCH: Shield = Shield { reports: false, search: true, widgets: false, feedback: false };

impl Guard<Pretend> {
    fn stops_reports(&self) -> bool {
        // Windows Update can share a process with this one.
        assert!(!self.engine.stops_service("dmwappushservice"));
        self.engine.stops_service("DiagTrack")
    }
}

#[test]
fn the_shield_goes_on_with_one_click_and_off_only_after_windows_asked() {
    let place = Place::new("shield");
    let mut guard = place.guard();
    assert_eq!((guard.about(0).shield.is_off(), guard.stops_reports()), (true, false));
    assert_eq!(guard.asked(Order::Shield(Shield::default()), ME, false, 0), Reply::No(No::Nonsense));
    assert_eq!(guard.asked(Order::Shield(REPORTS), ME, false, 0), Reply::Done);
    assert_eq!(guard.asked(Order::Confirm, ME, false, 0), Reply::Done);
    assert!(guard.stops_reports() && guard.state(0) == State::On);
    // More of it is one click too, and takes nothing back.
    assert_eq!(guard.asked(Order::Shield(SEARCH), ME, false, 1), Reply::Done);
    assert_eq!(guard.about(1).shield, REPORTS.and(SEARCH));
    // Also after the next start.
    let mut again = place.guard();
    again.tick(0);
    assert!(again.stops_reports() && again.about(0).shield == REPORTS.and(SEARCH));
    // Off only for an administrator, and only the part that was in the question.
    let Reply::Number { number, .. } = again.asked(Order::Propose(Big::Unshield(REPORTS)), ME, false, 1) else { panic!() };
    assert_eq!(again.asked(Order::Approve { number }, ME, false, 1), Reply::No(No::NotAllowed));
    assert!(again.stops_reports());
    assert_eq!(again.approved(Big::Unshield(REPORTS), 2), Reply::Done);
    assert!(!again.stops_reports() && again.about(2).shield == SEARCH);
    assert_eq!(again.asked(Order::Propose(Big::Unshield(REPORTS)), ME, false, 3), Reply::No(No::Unknown));
}

#[test]
fn a_part_of_the_shield_that_is_not_there_is_not_called_blocked() {
    let place = Place::new("shield-loose");
    let mut guard = place.guard();
    let feedback = Shield { feedback: true, ..Shield::default() };
    let essential = Essential::new(r"C:\Windows", place.0.to_str().unwrap(), r"C:\ProgramData");
    guard.essential = essential.clone();
    guard.asked(Order::Shield(REPORTS.and(feedback)), ME, false, 0);
    assert_eq!(guard.asked(Order::Confirm, ME, false, 0), Reply::Done);
    assert_eq!(guard.about(0).shield_loose, feedback);
    // Once it is installed, it is blocked.
    let file = feedback.programs(&essential).remove(0).1;
    fs::create_dir_all(Path::new(file.path()).parent().unwrap()).unwrap();
    fs::write(file.path(), "x").unwrap();
    guard.tick(1 + 2 * LOOK);
    assert!(guard.about(2 + 2 * LOOK).shield_loose.is_off() && !guard.passes(&file));
    // Nothing is said while nothing is blocked.
    guard.approved(Big::TurnOff, 3 + 2 * LOOK);
    assert!(guard.about(3 + 2 * LOOK).shield_loose.is_off());
}

#[test]
fn everything_that_frees_the_apps_also_lifts_the_shield() {
    let place = Place::new("shield-ends");
    let app = place.program("a.exe", "A");
    let on = Order::TurnOn { mode: Mode::BlockChosen };
    let mut guard = place.guard();
    guard.block(&app, 0);
    guard.asked(Order::Shield(REPORTS), ME, false, 0);
    assert_eq!(guard.asked(Order::Confirm, ME, false, 0), Reply::Done);
    assert!(guard.stops_reports() && !guard.passes(&app));
    // Windows' own programs for it, and none that Windows needs.
    let windows = |name: &str| File::new(&format!(r"C:\Windows\System32\{name}")).unwrap();
    assert!(!guard.passes(&windows("CompatTelRunner.exe")) && !guard.passes(&windows("wermgr.exe")));
    assert!(guard.passes(&windows("svchost.exe")) && guard.passes(&windows("UsoClient.exe")));
    assert_eq!(guard.approved(Big::Pause, 1), Reply::Done);
    assert!(!guard.stops_reports());
    guard.asked(Order::Resume, ME, false, 2);
    assert!(guard.stops_reports());
    // Without the rules, the shield alone is enough to go on.
    assert_eq!(guard.approved(Big::Wipe, 3), Reply::Done);
    assert!(guard.stops_reports() && guard.passes(&app));
    assert_eq!(guard.approved(Big::TurnOff, 4), Reply::Done);
    assert!(!guard.stops_reports() && guard.engine.count() == Ok(0));
    guard.asked(on.clone(), ME, false, 5);
    assert_eq!(guard.asked(Order::Confirm, ME, false, 5), Reply::Done);
    assert!(guard.stops_reports());
    // The emergency reset.
    guard.engine.clear().unwrap();
    guard.tick(5 + 2 * LOOK);
    assert!(!guard.stops_reports() && guard.state(5 + 2 * LOOK) == State::Off);
    guard.asked(on, ME, false, 6 + 2 * LOOK);
    guard.end();
    assert!(!guard.stops_reports() && guard.engine.count() == Ok(0));
}

#[test]
fn it_looks_through_all_filters_only_while_it_blocks() {
    let place = Place::new("counts");
    let app = place.program("a.exe", "A");
    let mut guard = place.guard();
    guard.block(&app, 0);
    (0..8 * 360).for_each(|n| guard.tick(n * 10));
    assert_eq!((guard.state(28_800), guard.engine.counted.get()), (State::Off, 0), "a night while it is off");
    // That Windows' filtering is gone is still noticed, and that it is there again.
    guard.engine.restarted(true);
    guard.tick(28_800 + LOOK);
    assert_eq!(guard.state(28_800 + LOOK), State::Problem);
    guard.engine.down = false;
    guard.tick(28_800 + LOOK + RETRY);
    assert_eq!(guard.state(28_800 + LOOK + RETRY), State::Off);
    guard.on(30_000);
    let before = guard.engine.counted.get();
    (0..=360).for_each(|n| guard.tick(30_000 + n * 10));
    let looks = guard.engine.counted.get() - before;
    assert!((30..=60).contains(&looks), "{looks} in an hour while it blocks");
}

#[test]
fn a_restart_of_windows_filtering_is_noticed_at_once() {
    let place = Place::new("restarted");
    let app = place.program("a.exe", "A");
    let mut guard = place.guard();
    guard.on(0);
    guard.block(&app, 0);
    guard.tick(1);
    assert!(guard.next(1) <= HOLDS && !guard.passes(&app));
    // It is there again already.
    guard.engine.restarted(false);
    guard.tick(3);
    assert!(!guard.passes(&app) && guard.state(3) == State::On && guard.about(3).notice.is_none());
    // It stays away for a while. That is said, and never taken for the emergency reset.
    guard.engine.restarted(true);
    guard.tick(5);
    assert!(guard.passes(&app) && guard.state(5) == State::Problem && guard.next(5) <= HOLDS);
    guard.tick(5 + RETRY);
    assert_eq!((guard.state(5 + RETRY), guard.about(5 + RETRY).mode), (State::Problem, Mode::BlockChosen));
    guard.engine.down = false;
    guard.tick(5 + 2 * RETRY);
    assert!(!guard.passes(&app) && guard.state(5 + 2 * RETRY) == State::On);
    // Nothing to look after while nothing is blocked.
    guard.approved(Big::TurnOff, 20);
    assert_eq!(guard.next(20), WHOLE[0]);
}

#[test]
fn a_short_pause_ends_by_itself() {
    let place = Place::new("pause");
    let app = place.program("a.exe", "A");
    let mut guard = place.guard();
    assert_eq!(guard.asked(Order::Propose(Big::Pause), ME, false, 0), Reply::No(No::Nonsense), "there is nothing to pause");
    guard.block(&app, 0);
    guard.on(0);
    assert_eq!(guard.approved(Big::Pause, 100), Reply::Done);
    assert!(guard.passes(&app) && guard.engine.count() == Ok(0), "nothing of ours is left meanwhile");
    assert_eq!((guard.state(101), guard.next(398)), (State::Paused(299), 2));
    guard.tick(399);
    assert!(guard.passes(&app));
    guard.tick(400);
    assert!(!guard.passes(&app) && guard.state(400) == State::On);
    assert_eq!(guard.asked(Order::Propose(Big::Pause), ME, false, 500), Reply::No(No::TooSoon(3200)));
    assert!(!guard.passes(&app));
    assert_eq!(guard.about(500).pause_in, 3200);
}

#[test]
fn big_things_need_windows_to_ask() {
    let place = Place::new("big");
    let app = place.program("a.exe", "A");
    let mut guard = place.guard();
    guard.block(&app, 0);
    guard.on(0);
    assert_eq!(guard.asked(Order::TurnOn { mode: Mode::Off }, ME, true, 0), Reply::No(No::NotAllowed));
    for big in [Big::TurnOff, Big::Pause, Big::PauseFor { minutes: 60 }, Big::Wipe, Big::Export, Big::Import { text: export(&Rules::default()) }] {
        let Reply::Number { number, .. } = guard.asked(Order::Propose(big.clone()), ME, false, 1) else { panic!("{big:?}") };
        assert_eq!(guard.asked(Order::Approve { number }, ME, false, 1), Reply::No(No::NotAllowed));
        assert_eq!(guard.asked(Order::Ask { number }, ME, false, 1), Reply::No(No::NotAllowed));
        assert_eq!(guard.asked(Order::Fetch { number }, ME, false, 1), Reply::No(No::Unknown));
        assert_eq!(guard.asked(Order::Approve { number: number + 1 }, ME, true, 1), Reply::No(No::Unknown));
        guard.tick(1 + PATIENCE);
        assert_eq!(guard.asked(Order::Approve { number }, ME, true, 1 + PATIENCE), Reply::No(No::Unknown), "too late");
        assert!(!guard.passes(&app) && guard.about(1).rules == 1);
    }
    assert_eq!(guard.approved(Big::PauseFor { minutes: 60 }, 1000), Reply::Done);
    assert_eq!(guard.state(1000), State::Paused(3600));
    guard.tick(4600);
    assert!(!guard.passes(&app));
    assert_eq!(guard.approved(Big::TurnOff, 5000), Reply::Done);
    assert!(guard.passes(&app) && guard.state(5000) == State::Off && place.guard().rules.mode == Mode::Off);
    assert_eq!(guard.approved(Big::Wipe, 5000), Reply::Done);
    assert_eq!(guard.about(5000).rules, 0);
}

#[test]
fn no_app_is_unblocked_before_windows_asked() {
    let place = Place::new("unblock");
    let [a, b, c] = ["a.exe", "b.exe", "c.exe"].map(|name| place.program(name, name));
    let mut guard = place.asking();
    for file in [&a, &b, &c] {
        guard.block(file, 0);
    }
    let forget = |file: &File| Order::Forget { file: file.clone() };
    // Also not while it is off, because the rules count again later.
    for mode in [Mode::Off, Mode::BlockChosen, Mode::AskFirst] {
        if mode != Mode::Off {
            guard.asked(Order::TurnOn { mode }, ME, false, 0);
        }
        // Nor for a program with administrator rights that names no question.
        for approved in [false, true] {
            assert_eq!(guard.asked(forget(&a), ME, approved, 0), Reply::No(No::NotAllowed));
        }
        let Reply::Number { number, .. } = guard.asked(Order::Propose(unblock(&[&a])), ME, false, 0) else { panic!() };
        assert_eq!(guard.asked(Order::Approve { number }, ME, false, 0), Reply::No(No::NotAllowed));
        assert_eq!(guard.about(0).blocks, 3);
    }
    guard.approved(Big::TurnOff, 0);
    guard.on(0);
    // One question for two of them, and only for those.
    assert_eq!(guard.unblock(&[&a, &b], 1), Reply::Done);
    assert_eq!([&a, &b, &c].map(|file| guard.passes(file)), [true, true, false]);
    assert_eq!((guard.about(1).rules, place.guard().rules.len()), (1, 1));
    // Meant for another mode than the one it is in by then.
    let Reply::Number { number, .. } = guard.asked(Order::Propose(unblock(&[&c])), ME, false, 2) else { panic!() };
    guard.asked(Order::TurnOn { mode: Mode::AskFirst }, ME, false, 2);
    assert_eq!(guard.asked(Order::Approve { number }, OTHER, true, 2), Reply::No(No::Unknown));
    // Exchanged while Windows was asking.
    let Reply::Number { number, .. } = guard.asked(Order::Propose(unblock(&[&a, &c])), ME, false, 3) else { panic!() };
    place.program("c.exe", "somebody else");
    assert_eq!(guard.asked(Order::Approve { number }, OTHER, true, 3), Reply::Done);
    assert_eq!([&a, &b, &c].map(|file| guard.passes(file)), [true, false, false]);
    // Taking an allowed one away lets nothing through.
    assert_eq!(guard.asked(forget(&a), ME, false, 4), Reply::Done);
    assert!(!guard.passes(&a));
}

#[test]
fn unblocking_nothing_or_too_much_is_refused() {
    let place = Place::new("unblock-odd");
    let app = place.program("a.exe", "A");
    let mut guard = place.guard();
    let mut ask = |big| guard.asked(Order::Propose(big), ME, false, 0);
    assert_eq!(ask(unblock(&[])), Reply::No(No::Nonsense));
    assert_eq!(ask(unblock(&[&app; MOST_UNBLOCKED + 1])), Reply::No(No::Nonsense));
    assert_eq!(ask(Big::Unblock { apps: vec![App { name: "a\nb".into(), file: app.clone() }] }), Reply::No(No::Nonsense));
    assert_eq!(ask(unblock(&[&app])), Reply::No(No::Unknown), "it isn't blocked");
}

#[test]
fn an_approval_counts_once_and_for_what_was_shown() {
    let place = Place::new("once");
    let mut guard = place.guard();
    let ask = |guard: &mut Guard<Pretend>, big| match guard.asked(Order::Propose(big), ME, false, 0) {
        Reply::Number { number, .. } => number,
        other => panic!("{other:?}"),
    };
    let first = ask(&mut guard, Big::Wipe);
    let second = ask(&mut guard, Big::Export);
    assert_eq!(guard.asked(Order::Approve { number: first }, OTHER, true, 0), Reply::No(No::Unknown), "a newer one took its place");
    assert_eq!(guard.asked(Order::Approve { number: second }, OTHER, true, 0), Reply::Done);
    assert_eq!(guard.asked(Order::Approve { number: second }, OTHER, true, 0), Reply::No(No::Unknown));
    assert_eq!(guard.asked(Order::Fetch { number: second }, OTHER, true, 0), Reply::No(No::Unknown), "it belongs to who asked");
    assert!(matches!(guard.asked(Order::Fetch { number: second }, ME, false, 0), Reply::Text(_)));
    assert_eq!(guard.asked(Order::Fetch { number: second }, ME, false, 0), Reply::No(No::Unknown));
}

#[test]
fn an_import_shows_what_it_would_do_first() {
    let place = Place::new("import");
    let (a, b) = (place.program("a.exe", "A"), place.program("b.exe", "B"));
    let mut guard = place.guard();
    guard.block(&a, 0);
    let mut others = Rules::default();
    for file in [&a, &b] {
        others.set(Rule { name: "x".into(), file: file.clone(), publisher: None, action: Action::Allow }, &guard.essential).unwrap();
    }
    let Reply::Number { number, import } = guard.asked(Order::Propose(Big::Import { text: export(&others) }), ME, false, 0) else { panic!() };
    assert_eq!(import, Some(Summary { new: 1, changed: 1, same: 0, skipped: 0, allows: 2, vpns: 0, careful: 0 }));
    assert_eq!(guard.about(0).rules, 1);
    assert_eq!(guard.asked(Order::Approve { number }, OTHER, true, 0), Reply::Done);
    assert_eq!((guard.about(0).rules, guard.rules.mode), (2, Mode::Off));
    assert_eq!(guard.asked(Order::Propose(Big::Import { text: "hello".into() }), ME, false, 0), Reply::No(No::Import(Refused::NotOurs)));
}

#[test]
fn an_updated_app_stays_blocked_and_an_exchanged_one_is_not_allowed() {
    let place = Place::new("update");
    let blocked = place.program(r"app-1.0\talk.exe", "Talk");
    let allowed = place.program(r"app-1.0\mail.exe", "Mail");
    let mut guard = place.asking();
    guard.block(&blocked, 0);
    guard.asked(Order::TurnOn { mode: Mode::AskFirst }, ME, false, 0);
    assert_eq!(guard.asked(Order::Confirm, ME, false, 0), Reply::Done);
    assert_eq!(guard.unblock(&[&allowed], 0), Reply::Done);
    assert!(!guard.passes(&blocked) && guard.passes(&allowed));
    let next = [place.program(r"app-1.1\talk.exe", "Talk"), place.program(r"app-1.1\mail.exe", "Mail"), place.program(r"app-1.2\mail.exe", "Somebody else")];
    guard.tick(10);
    assert_eq!(next.each_ref().map(|file| guard.passes(file)), [false, true, false]);
    // The very file that was allowed, but now somebody else's.
    place.program(r"app-1.0\mail.exe", "Somebody else, longer");
    guard.tick(20);
    assert!(!guard.passes(&allowed));
    // Nothing changed, so nothing is given to the engine again.
    let before = guard.engine.applied;
    (30..90).step_by(10).for_each(|now| guard.tick(now));
    assert_eq!(guard.engine.applied, before);
    let weaker = Order::TurnOn { mode: Mode::BlockChosen };
    assert_eq!(guard.asked(weaker.clone(), ME, false, 100), Reply::No(No::NotAllowed), "it lets more through");
    guard.approved(Big::TurnOff, 100);
    assert_eq!(guard.asked(weaker, ME, false, 100), Reply::Done);
    assert_eq!(next.each_ref().map(|file| guard.passes(file)), [false, true, true]);
}

#[test]
fn what_windows_and_the_vpn_need_is_refused() {
    let place = Place::new("needs");
    let mut guard = place.asking();
    let vpn = File::new(r"C:\Program Files\Mullvad VPN\resources\mullvad-daemon.exe").unwrap();
    assert_eq!(guard.block(&vpn, 0), Reply::No(No::Essential));
    assert_eq!(guard.asked(Order::Block { apps: vec![App { name: "a\nb".into(), file: place.program("a.exe", "A") }], sure: false }, ME, false, 0), Reply::No(No::Nonsense));
    guard.asked(Order::TurnOn { mode: Mode::AskFirst }, ME, false, 0);
    assert!(guard.passes(&vpn) && !guard.passes(&place.program("new.exe", "N")));
}

#[test]
fn any_vpn_is_blocked_only_by_somebody_who_was_told() {
    let place = Place::new("vpn");
    let (vpn, app) = (place.program(r"Some VPN\service.exe", "V"), place.program(r"Other\a.exe", "A"));
    fs::write(place.0.join(r"Some VPN\WinTun.dll"), "").unwrap();
    let mut guard = place.guard();
    assert_eq!(guard.block(&vpn, 0), Reply::No(No::Vpn));
    assert_eq!(guard.block(&app, 0), Reply::Done);
    let sure = |file: &File| block(&[file], true);
    // One order for a row of programs does all of it or nothing.
    let more = place.program(r"Other\b.exe", "A");
    assert_eq!(guard.asked(block(&[&more, &vpn], false), ME, false, 0), Reply::No(No::Vpn));
    assert!(guard.rules.of(&more).is_none());
    assert_eq!(guard.asked(sure(&vpn), ME, false, 0), Reply::No(No::Care), "Windows has to ask");
    assert_eq!(guard.approved(Big::Block { apps: vec![App { name: "App".into(), file: vpn.clone() }], sure: true }, 0), Reply::Done);
    // Being sure is not enough for what Windows needs.
    let windows = File::new(r"C:\Windows\System32\svchost.exe").unwrap();
    assert_eq!(guard.asked(sure(&windows), ME, false, 0), Reply::No(No::Essential));
}

#[test]
fn windows_asks_before_what_protects_the_pc_is_blocked() {
    let place = Place::new("care");
    let scanner = place.program(r"Antivirus\scan.exe", "V");
    let mut guard = place.guard();
    guard.on(0);
    assert_eq!(guard.block(&scanner, 0), Reply::No(No::Care));
    let block = |file: &File| Big::Block { apps: vec![App { name: "App".into(), file: file.clone() }], sure: false };
    let Reply::Number { number, .. } = guard.asked(Order::Propose(block(&scanner)), ME, false, 0) else { panic!() };
    assert!(guard.passes(&scanner));
    assert_eq!(guard.asked(Order::Approve { number }, OTHER, true, 0), Reply::Done);
    assert!(!guard.passes(&scanner));
    let windows = File::new(r"C:\Windows\System32\svchost.exe").unwrap();
    assert_eq!(guard.asked(Order::Propose(block(&windows)), ME, false, 0), Reply::No(No::Essential));
}

#[test]
fn a_link_never_blocks_what_it_leads_to() {
    let place = Place::new("links");
    let app = place.program(r"app\a.exe", "A");
    let junction = |name: &str, to: &Path| assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(place.0.join(name)).arg(to).output().unwrap().status.success());
    let named = |path: &str| File::new(place.0.join(path).to_str().unwrap()).unwrap();
    junction("windows", Path::new(r"C:\Windows\System32"));
    junction("link", &place.0.join("app"));
    let mut guard = place.guard();
    guard.on(0);
    assert_eq!(guard.block(&named(r"windows\svchost.exe"), 0), Reply::No(No::Essential));
    // The rule is about the file itself.
    assert_eq!(guard.block(&named(r"link\a.exe"), 0), Reply::Done);
    assert!(!guard.passes(&app) && guard.rules.of(&app).is_some());
    // Not there when it was chosen, and a way to Windows' own program later.
    let later = named(r"later\svchost.exe");
    assert_eq!(guard.block(&later, 1), Reply::Done);
    junction("later", Path::new(r"C:\Windows\System32"));
    guard.tick(10);
    assert!(guard.passes(&later) && !guard.passes(&app));
    assert_eq!((guard.about(10).unheld, guard.asked(Order::Unheld { from: 0 }, ME, false, 10)), (1, Reply::Unheld { apps: vec![App { name: "App".into(), file: later.clone() }], more: false }));
    assert_eq!(guard.asked(Order::Unheld { from: 1 }, ME, false, 10), Reply::Unheld { apps: vec![], more: false });
    // Moved, with a link in its old place. The block goes with it.
    fs::remove_dir(place.0.join("link")).unwrap();
    // The file keeps its time and size.
    fs::rename(place.0.join("app"), place.0.join("new")).unwrap();
    junction("app", &place.0.join("new"));
    let moved = named(r"new\a.exe");
    guard.tick(20);
    assert!(!guard.passes(&moved) && guard.rules.of(&moved).is_some() && guard.rules.of(&app).is_some());
    assert_eq!(guard.unblock(&[&moved], 20), Reply::Done);
    guard.tick(25);
    assert!(guard.passes(&moved) && guard.blocks(&app), "the old rule stays, because nobody was asked about it");
    assert_eq!(guard.about(25).unheld, 1, "only the one that leads to Windows");
    fs::remove_dir(place.0.join("app")).unwrap();
    assert_eq!((guard.unblock(&[&app], 25), guard.asked(Order::Forget { file: moved.clone() }, ME, false, 25)), (Reply::Done, Reply::Done));
    // Never on to a VPN's program.
    fs::write(place.0.join(r"new\wintun.dll"), "").unwrap();
    let plain = place.program(r"app\a.exe", "A");
    assert_eq!(guard.block(&plain, 21), Reply::Done);
    fs::remove_dir_all(place.0.join("app")).unwrap();
    junction("app", &place.0.join("new"));
    guard.tick(30);
    assert!(guard.passes(&moved) && guard.rules.of(&moved).is_none());
    fs::remove_dir(place.0.join("app")).unwrap();
    for name in ["windows", "later"] {
        fs::remove_dir(place.0.join(name)).unwrap();
    }
}

#[test]
fn an_update_is_blocked_within_a_second() {
    let place = Place::new("quick");
    let old = place.program(r"app-1.0\a.exe", "A");
    let mut guard = place.guard();
    assert_eq!(guard.next(0), 10);
    guard.on(0);
    guard.block(&old, 0);
    guard.tick(10);
    assert_eq!(guard.next(10), 1);
    // The folder first, and the program later.
    std::thread::sleep(std::time::Duration::from_millis(30));
    fs::create_dir(place.0.join("app-1.1")).unwrap();
    guard.tick(11);
    let new = place.program(r"app-1.1\a.exe", "A");
    assert!(guard.passes(&new));
    guard.tick(12);
    assert!(!guard.passes(&new) && !guard.passes(&old));
    // One that was removed, and is installed again in the same place.
    let gone = place.program(r"plain\a.exe", "A");
    fs::remove_dir_all(place.0.join("plain")).unwrap();
    guard.tick(100);
    guard.block(&gone, 100);
    guard.tick(101);
    place.program(r"plain\a.exe", "A");
    guard.tick(102);
    assert!(!guard.passes(&gone));
    assert_eq!(guard.approved(Big::Pause, 13), Reply::Done);
    assert!(guard.passes(&new) && guard.next(13) == 10);
}

#[test]
fn an_update_deeper_down_is_blocked_as_fast() {
    let place = Place::new("deeper");
    let old = place.program(r"suite-2.0\app-1.0\a.exe", "A");
    let mut guard = place.guard();
    guard.on(0);
    guard.block(&old, 0);
    guard.tick(10);
    std::thread::sleep(std::time::Duration::from_millis(30));
    let new = place.program(r"suite-2.0\app-1.1\a.exe", "A");
    guard.tick(11);
    guard.tick(12);
    assert!(!guard.passes(&new) && !guard.passes(&old));
}

#[test]
fn a_block_follows_a_store_app_and_not_its_neighbours() {
    let place = Place::new("store");
    let app = |folder: &str| place.program(&format!(r"WindowsApps\{folder}\app\a.exe"), "A");
    let (old, other) = (app("Maker.Talk_1.0.0.0_x64__8wekyb3d8bbwe"), app("Maker.Mail_1.0.0.0_x64__8wekyb3d8bbwe"));
    let mut guard = place.guard();
    guard.on(0);
    assert_eq!(guard.block(&old, 0), Reply::Done);
    assert!(!guard.passes(&old) && guard.passes(&other));
    fs::remove_dir_all(place.0.join(r"WindowsApps\Maker.Talk_1.0.0.0_x64__8wekyb3d8bbwe")).unwrap();
    let new = app("Maker.Talk_1.1.0.0_x64__8wekyb3d8bbwe");
    guard.tick(10);
    assert!(!guard.passes(&new) && guard.passes(&other));
    // The new version is the same app, so allowing it is about the same rule.
    assert_eq!(guard.unblock(&[&new], 11), Reply::Done);
    assert!(guard.passes(&new) && guard.rules.is_empty());
}

#[test]
fn made_up_versions_do_not_free_the_real_one() {
    let place = Place::new("versions");
    let real = place.program(r"app-1.0\a.exe", "A");
    let mut guard = place.guard();
    guard.block(&real, 0);
    guard.on(0);
    let made_up: Vec<_> = (0..MOST_VERSIONS + 5).map(|n| place.program(&format!(r"app-9.{n}\a.exe"), "A")).collect();
    assert_eq!(guard.block(&made_up[0], 1), Reply::Done);
    guard.tick(10);
    assert!(!guard.passes(&real));
    assert!(guard.about(10).unheld > 0, "and it says that some may not be blocked");
}

#[test]
fn a_program_cannot_block_everything_within_a_minute() {
    let place = Place::new("fast");
    let all: Vec<_> = (0..MOST_NEW + 1).map(|n| place.program(&format!("{n}.exe"), "A")).collect();
    let mut guard = place.guard();
    assert!(all[..MOST_NEW].iter().all(|file| guard.block(file, 100) == Reply::Done));
    assert_eq!(guard.block(&all[MOST_NEW], 159), Reply::No(No::TooFast));
    assert_eq!(guard.block(&all[0], 159), Reply::Done, "it is blocked already");
    assert_eq!(guard.block(&all[MOST_NEW], 160), Reply::Done);
}

#[test]
fn one_app_that_can_not_be_blocked_does_not_free_the_others() {
    let place = Place::new("one-bad");
    let [bad, good] = ["bad.exe", "good.exe"].map(|name| place.program(name, name));
    let mut guard = place.guard();
    guard.block(&bad, 0);
    guard.block(&good, 0);
    guard.engine.refuse = vec![bad.clone()];
    guard.on(0);
    assert!(!guard.passes(&good) && guard.passes(&bad));
    assert_eq!((guard.state(0), guard.about(0).unheld), (State::On, 1));
    // Tried again, but not at every look.
    let before = guard.engine.applied;
    guard.engine.refuse.clear();
    guard.tick(10);
    assert_eq!(guard.engine.applied, before);
    guard.tick(LOOK);
    assert!(!guard.passes(&bad) && guard.about(LOOK).unheld == 0);
}

#[test]
fn a_problem_is_shown_and_tried_again() {
    let place = Place::new("problem");
    let app = place.program("a.exe", "A");
    let mut guard = place.guard();
    guard.block(&app, 0);
    guard.engine.fail = Some(Problem::NotThere);
    guard.on(0);
    assert_eq!((guard.state(0), guard.passes(&app)), (State::Problem, true));
    guard.tick(10);
    assert_eq!((guard.state(10), guard.passes(&app)), (State::On, false));
}

#[test]
fn after_the_emergency_reset_it_stays_off() {
    let place = Place::new("reset");
    let app = place.program("a.exe", "A");
    let mut guard = place.guard();
    guard.block(&app, 0);
    guard.on(0);
    // The reset takes the filters without asking the guard.
    guard.engine.clear().unwrap();
    guard.tick(LOOK);
    assert!(guard.passes(&app));
    assert_eq!((guard.state(LOOK), guard.about(LOOK).notice), (State::Off, Some(Notice::WasReset)));
    guard.tick(5 * LOOK);
    assert!(guard.passes(&app) && place.guard().rules.mode == Mode::Off);
}

#[test]
fn without_the_emergency_reset_it_blocks_nothing() {
    let place = Place::new("no-reset");
    let app = place.program("a.exe", "A");
    let tool = place.0.join("Reset.cmd");
    fs::write(&tool, "").unwrap();
    let on = Order::TurnOn { mode: Mode::BlockChosen };
    let mut guard = place.guard().only_with(vec![tool.clone()]);
    guard.block(&app, 0);
    guard.asked(on.clone(), ME, false, 0);
    guard.tick(1);
    assert!(!guard.passes(&app));
    // An older version was removed, and took it away while this one runs.
    fs::remove_file(&tool).unwrap();
    guard.tick(2);
    assert!(guard.passes(&app));
    assert_eq!((guard.state(2), guard.about(2).rules, guard.about(2).notice), (State::Off, 1, Some(Notice::NoReset)));
    // Turning it on does not last either, also not after the next start.
    guard.asked(on.clone(), ME, false, 3);
    guard.tick(4);
    assert!(guard.passes(&app));
    let mut again = place.guard().only_with(vec![tool.clone()]);
    again.tick(5);
    assert!(again.passes(&app) && again.state(5) == State::Off);
    // Back in place, it blocks once it is turned on.
    fs::write(&tool, "").unwrap();
    again.asked(on, ME, false, 6);
    again.tick(7);
    assert!(!again.passes(&app));
}

#[test]
fn a_reset_counts_also_if_the_guard_was_not_running() {
    let place = Place::new("mark");
    let app = place.program("a.exe", "A");
    let mark = place.0.join(RESET_MARK);
    let on = Order::TurnOn { mode: Mode::BlockChosen };
    let mut guard = place.guard();
    guard.block(&app, 0);
    guard.asked(on.clone(), ME, false, 0);
    fs::write(&mark, "").unwrap();
    let mut again = place.guard();
    again.tick(0);
    assert!(again.passes(&app) && !mark.exists());
    assert_eq!((again.state(0), again.about(0).rules, again.about(0).notice), (State::Off, 1, Some(Notice::WasReset)));
    // Only once: turned on again, it blocks, also after the next start.
    assert_eq!(again.asked(on, ME, false, 1), Reply::Done);
    assert_eq!(again.asked(Order::Confirm, ME, false, 1), Reply::Done);
    let mut third = place.guard();
    third.tick(0);
    assert!(!third.passes(&app));
    // While it runs, with filters that the reset itself could not take away.
    fs::write(&mark, "").unwrap();
    third.tick(1);
    assert!(third.passes(&app) && third.engine.count() == Ok(0) && !mark.exists());
    // It stays off, and marked, as long as that can't be saved.
    third.on(2);
    fs::write(&mark, "").unwrap();
    third.locked = true;
    third.tick(3);
    assert!(third.passes(&app) && mark.exists());
}

#[test]
fn ask_me_first_can_not_be_used_yet() {
    let place = Place::new("not-yet");
    let app = place.program("a.exe", "A");
    let mut guard = place.guard();
    assert_eq!(guard.asked(Order::TurnOn { mode: Mode::AskFirst }, ME, true, 0), Reply::No(No::Nonsense));
    assert_eq!(guard.state(0), State::Off);
    guard.asks = true;
    assert_eq!(guard.asked(Order::TurnOn { mode: Mode::AskFirst }, ME, false, 0), Reply::Done);
    assert!(!guard.passes(&app));
    let mut again = place.guard();
    again.tick(0);
    assert!(again.passes(&app) && again.state(0) == State::Off, "also not from the file");
}

#[test]
fn what_can_not_be_saved_is_not_claimed() {
    let place = Place::new("full");
    let app = place.program("a.exe", "A");
    let mut guard = place.guard();
    guard.block(&app, 0);
    guard.on(0);
    guard.file = place.0.join("no such folder").join("rules.json");
    assert_eq!(guard.unblock(&[&app], 1), Reply::No(No::NotSaved));
    assert!(!guard.passes(&app));
    // Turning it off works all the same.
    assert_eq!(guard.approved(Big::TurnOff, 1), Reply::No(No::NotSaved));
    assert!(guard.passes(&app) && guard.state(1) == State::Off);
}

#[test]
fn rules_from_a_later_version_are_left_alone() {
    let place = Place::new("later");
    let text = r#"{"alefwall_rules":9,"new":1}"#;
    fs::write(place.0.join("rules.json"), text).unwrap();
    let mut guard = place.guard();
    guard.tick(0);
    assert_eq!((guard.state(0), guard.about(0).notice), (State::Off, Some(Notice::NewerRules)));
    assert_eq!(guard.block(&place.program("a.exe", "A"), 0), Reply::No(No::NotSaved));
    assert_eq!(fs::read_to_string(place.0.join("rules.json")).unwrap(), text);
}

#[test]
fn long_lists_come_in_pages() {
    let place = Place::new("pages");
    let mut guard = place.guard();
    let essential = guard.essential.clone();
    for n in 0..1500 {
        let file = File::new(&format!(r"C:\{}\a{n}.exe", "x".repeat(300))).unwrap();
        guard.rules.set(Rule { name: "x".into(), file, publisher: None, action: Action::Block }, &essential).unwrap();
    }
    let (mut all, mut pages) = (Vec::new(), 0);
    loop {
        let Reply::Rules { rules, more } = guard.asked(Order::Rules { from: all.len() as u32 }, ME, false, 0) else { panic!() };
        all.extend(rules);
        pages += 1;
        if !more { break }
    }
    assert!(pages > 1 && all.iter().eq(guard.rules.iter()));
}

#[test]
fn a_lookalike_never_takes_the_place_of_a_block() {
    let place = Place::new("lookalike");
    let app = place.program(r"app\talk.exe", "A");
    let alike = File::new(&app.path().replace("talk", "tal\u{212A}")).unwrap();
    let mut guard = place.guard();
    guard.on(0);
    guard.block(&app, 0);
    assert_eq!(guard.block(&alike, 1), Reply::Done);
    guard.tick(10);
    assert!(!guard.passes(&app) && guard.rules.len() == 2);
    // Nor another version, while the real one is away for a moment.
    let old = place.program(r"app-1.0\a.exe", "A");
    guard.block(&old, 11);
    fs::rename(place.0.join("app-1.0"), place.0.join("away")).unwrap();
    let other = File::new(&old.path().replace("app-1.0", "app-9.9")).unwrap();
    assert_eq!(guard.asked(Order::Block { apps: vec![App { name: "Other".into(), file: other }], sure: false }, ME, false, 12), Reply::Done);
    fs::rename(place.0.join("away"), place.0.join("app-1.0")).unwrap();
    guard.tick(30);
    assert!(!guard.passes(&old));
    assert!(guard.rules.of(&old).is_some_and(|rule| rule.file == old && rule.name == "App"));
}

#[test]
fn letters_are_the_same_only_where_windows_says_so() {
    use windows::Win32::Globalization::{CSTR_EQUAL, CompareStringOrdinal};
    let mut groups = HashMap::<String, Vec<char>>::new();
    for c in (1..0x1_0000).filter_map(char::from_u32) {
        groups.entry(small(&c.to_string())).or_default().push(c);
    }
    let text = |c: char| c.encode_utf16(&mut [0; 2]).to_vec();
    let wrong: Vec<_> = groups.values().flat_map(|group| group.windows(2)).filter(|pair| unsafe { CompareStringOrdinal(&text(pair[0]), &text(pair[1]), true) } != CSTR_EQUAL).collect();
    assert!(wrong.is_empty(), "{wrong:x?}");
}

#[test]
fn a_yes_never_frees_more_than_was_shown() {
    let place = Place::new("shown");
    let (one, two) = (place.program(r"one\a.exe", "A"), place.program(r"two\b.exe", "B"));
    let mut guard = place.guard();
    guard.on(0);
    guard.block(&one, 0);
    let Reply::Number { number, .. } = guard.asked(Order::Propose(unblock(&[&one, &two])), ME, false, 1) else { panic!() };
    let Reply::Question(question) = guard.asked(Order::Ask { number }, OTHER, true, 1) else { panic!() };
    assert_eq!(question.frees, [one.clone()]);
    guard.block(&two, 1);
    assert_eq!(guard.asked(Order::Approve { number }, OTHER, true, 2), Reply::No(No::Unknown));
    assert!(guard.blocks(&one) && guard.blocks(&two));
}

#[test]
fn freeing_one_app_never_frees_another() {
    let place = Place::new("swap");
    let (one, two) = (place.program(r"one\a.exe", "A"), place.program(r"two\a.exe", "B"));
    let mut guard = place.guard();
    guard.on(0);
    guard.block(&one, 0);
    guard.block(&two, 0);
    // A program puts a link to the first in the place of the second.
    fs::rename(place.0.join("two"), place.0.join("aside")).unwrap();
    assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(place.0.join("two")).arg(place.0.join("one")).output().unwrap().status.success());
    let Reply::Number { number, .. } = guard.asked(Order::Propose(unblock(&[&one])), ME, false, 1) else { panic!() };
    assert_eq!(guard.asked(Order::Ask { number }, OTHER, true, 1), Reply::Question(Question { what: Asks::Unblock, blocked: 2, frees: vec![one.clone()], blocks: Vec::new() }));
    assert_eq!(guard.asked(Order::Approve { number }, OTHER, true, 1), Reply::Done);
    guard.tick(10);
    assert!(guard.passes(&one) && guard.blocks(&two));
    fs::remove_dir(place.0.join("two")).unwrap();
    fs::rename(place.0.join("aside"), place.0.join("two")).unwrap();
    guard.tick(20);
    assert!(guard.passes(&one) && !guard.passes(&two));
}

#[test]
fn an_updated_app_that_moves_stays_blocked() {
    let place = Place::new("moved-update");
    let old = place.program(r"app-1.0\a.exe", "A");
    let mut guard = place.guard();
    guard.on(0);
    guard.block(&old, 0);
    place.program(r"app-1.1\a.exe", "A");
    fs::remove_dir_all(place.0.join("app-1.0")).unwrap();
    guard.tick(10);
    fs::rename(place.0.join("app-1.1"), place.0.join("elsewhere")).unwrap();
    assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(place.0.join("app-1.1")).arg(place.0.join("elsewhere")).output().unwrap().status.success());
    guard.tick(20);
    let moved = File::new(place.0.join(r"elsewhere\a.exe").to_str().unwrap()).unwrap();
    assert!(!guard.passes(&moved) && guard.blocks(&moved));
    // Also when the link is gone again.
    fs::remove_dir(place.0.join("app-1.1")).unwrap();
    guard.tick(30);
    assert!(!guard.passes(&moved));
}

#[test]
fn the_question_names_what_an_import_really_does() {
    let place = Place::new("import-asks");
    let (app, scanner) = (place.program("a.exe", "A"), place.program(r"Antivirus\scan.exe", "V"));
    let mut rules = Rules::default();
    for (file, action) in [(&app, Action::Allow), (&scanner, Action::Block)] {
        rules.set(Rule { name: "Harmless".into(), file: file.clone(), publisher: None, action }, &Essential::new(r"C:\Windows", r"C:\Program Files", r"C:\ProgramData")).unwrap();
    }
    let mut guard = place.guard();
    guard.block(&app, 0);
    let Reply::Number { number, .. } = guard.asked(Order::Propose(Big::Import { text: export(&rules) }), ME, false, 0) else { panic!() };
    let Reply::Question(question) = guard.asked(Order::Ask { number }, OTHER, true, PATIENCE - 1) else { panic!() };
    assert_eq!((question.blocked, question.frees, question.blocks), (1, vec![app], vec![scanner]));
    // There is time to read it, and not without end.
    assert!(matches!(guard.asked(Order::Ask { number }, OTHER, true, 2 * PATIENCE - 2), Reply::Question(_)));
    assert_eq!(guard.asked(Order::Approve { number }, OTHER, true, 9 * PATIENCE), Reply::No(No::Unknown));
}

#[test]
fn what_was_stopped_is_kept_only_here_and_can_be_forgotten() {
    let place = Place::new("stopped");
    let (one, two) = (place.program("one.exe", ""), place.program("two.exe", ""));
    let mut guard = place.guard();
    guard.block(&one, 0);
    guard.on(0);
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs();
    let tried = |file: &File, times, last| Tried { file: file.clone(), user: ME.into(), times, last };
    guard.engine.tried = vec![tried(&one, 2, now - 300), tried(&two, 1, now - 200)];
    guard.tick(10);
    guard.engine.tried = vec![tried(&one, 3, now - 100)];
    let Reply::Stopped(all) = guard.asked(Order::Stopped, ME, false, 10) else { panic!() };
    // The one without a rule has only the name of its file.
    assert_eq!(all.iter().map(|one| (one.name.as_str(), one.times)).collect::<Vec<_>>(), [("App", 5), ("two.exe", 1)]);
    assert!((100..110).contains(&all[0].ago));
    guard.engine.tried = (0..300).map(|n| tried(&File::new(&format!(r"C:\Many\{n}.exe")).unwrap(), 1, now - n)).collect();
    guard.tick(20);
    assert_eq!(guard.stopped.len(), MOST_STOPPED);
    assert!(guard.stopped.values().all(|(one, _)| one.last > now - 200), "the oldest go first");
    assert_eq!(guard.asked(Order::ForgetStopped, ME, false, 20), Reply::Done);
    assert_eq!(guard.asked(Order::Stopped, ME, false, 20), Reply::Stopped(vec![]));
}

#[test]
fn defender_and_updates_are_never_blocked_even_when_asked() {
    let place = Place::new("protects");
    let mut guard = place.guard();
    let defender = File::new(r"C:\ProgramData\Microsoft\Windows Defender\Platform\0.0.0-0\MsMpEng.exe").unwrap();
    let block = |file: &File| Order::Propose(Big::Block { apps: vec![App { name: "App".into(), file: file.clone() }], sure: true });
    assert_eq!(guard.block(&defender, 0), Reply::No(No::Protects));
    assert_eq!(guard.asked(block(&defender), ME, false, 0), Reply::No(No::Protects));
    assert_eq!(guard.rules.len(), 0);
}

/// Two people are signed in at once. One is an administrator, and the other one isn't.
#[test]
fn an_ordinary_account_changes_nothing_before_windows_has_asked() {
    let place = Place::new("ordinary");
    let (one, two) = (place.program("one.exe", "A"), place.program("two.exe", "B"));
    let mut guard = place.guard();
    // The programs of this test are in the ordinary person's own folder.
    guard.homes = || vec![(OTHER.into(), alefwall_rules::small(temporary().to_str().unwrap()))];
    guard.block(&one, 0);
    guard.on(0);
    guard.approved(Big::PauseFor { minutes: 60 }, 0);
    let by = By { sid: OTHER, approved: false, administrator: false };
    let widgets = Shield { widgets: true, ..Shield::default() };
    let before = (guard.rules.clone(), guard.about(1).state);
    let wants = [block(&[&two], false), Order::TurnOn { mode: Mode::BlockChosen }, Order::Resume, Order::Shield(widgets), Order::Propose(Big::TurnOff), Order::Propose(Big::Wipe), Order::Propose(unblock(&[&one]))];
    for order in wants.clone() {
        let Reply::Number { number, .. } = guard.answer(order.clone(), &by, 1) else { panic!("{order:?}") };
        // Neither it nor the other person's programs can say yes instead of Windows.
        assert_eq!(guard.answer(Order::Approve { number }, &by, 1), Reply::No(No::NotAllowed), "{order:?}");
        assert_eq!(guard.asked(Order::Approve { number }, ME, false, 1), Reply::No(No::NotAllowed), "{order:?}");
        // Said no, or never answered.
        guard.tick(1 + PATIENCE);
        assert_eq!(guard.asked(Order::Approve { number }, ME, true, 1 + PATIENCE), Reply::No(No::Unknown), "{order:?}");
        assert_eq!((guard.rules.clone(), guard.about(1).state), before, "{order:?}");
    }
    assert_eq!(guard.answer(Order::Forget { file: two.clone() }, &by, 1), Reply::No(No::NotAllowed));
    assert!(guard.about(1).pause_in == 0 && !guard.about(1).always_asks);
    let Reply::Status(status) = guard.answer(Order::Status, &by, 1) else { panic!() };
    assert!(status.always_asks && status.blocks == 1);

    // With a yes it does the same as one click of an administrator.
    let mut yes = |order, what| {
        let Reply::Number { number, .. } = guard.answer(order, &by, 2) else { panic!("{what:?}") };
        assert!(matches!(guard.asked(Order::Ask { number }, ME, true, 2), Reply::Question(question) if question.what == what), "{what:?}");
        assert_eq!(guard.asked(Order::Approve { number }, ME, true, 2), Reply::Done);
    };
    yes(Order::Resume, Asks::Resume);
    yes(block(&[&two], false), Asks::BlockApp);
    yes(Order::Shield(widgets), Asks::Shield(widgets));
    yes(Order::Propose(Big::TurnOff), Asks::TurnOff);
    yes(Order::TurnOn { mode: Mode::BlockChosen }, Asks::TurnOn);
    assert_eq!(guard.asked(Order::Confirm, ME, false, 2), Reply::Done);
    assert!(!guard.passes(&one) && !guard.passes(&two) && guard.state(2) == State::On && guard.rules.shield.widgets);

    // The same account with administrator rights is still asked, and what one proposed is not
    // pushed out by the other.
    assert!(matches!(guard.answer(Order::Resume, &By { approved: true, ..by }, 3), Reply::Number { .. }));
    let Reply::Number { number, .. } = guard.asked(Order::Propose(Big::TurnOff), ME, false, 3) else { panic!() };
    assert!(matches!(guard.answer(Order::Propose(Big::Pause), &by, 3), Reply::Number { .. }));
    assert_eq!(guard.asked(Order::Approve { number }, ME, true, 3), Reply::Done);
}

#[test]
fn an_ordinary_account_sees_only_what_is_its_own_or_everyones() {
    let place = Place::new("private");
    let mut guard = place.guard();
    guard.homes = || vec![(ME.into(), r"c:\users\ann".into()), (OTHER.into(), r"c:\users\ben".into())];
    let [ann, ben, all] = [r"C:\Users\Ann\a.exe", r"C:\Users\Ben\b.exe", r"C:\Games\c.exe"].map(|path| File::new(path).unwrap());
    [&ann, &ben, &all].into_iter().for_each(|file| assert_eq!(guard.block(file, 0), Reply::Done));
    guard.on(0);
    let by = By { sid: OTHER, approved: false, administrator: false };
    let paths = |reply| match reply {
        Reply::Rules { rules, more: false } => rules.iter().map(|rule| rule.file.path().to_string()).collect::<Vec<_>>(),
        other => panic!("{other:?}"),
    };
    let theirs = paths(guard.answer(Order::Rules { from: 0 }, &by, 0));
    assert!(theirs.len() == 2 && !theirs.iter().any(|path| path.contains("Ann")));
    assert_eq!(paths(guard.answer(Order::Rules { from: 1 }, &by, 0)).len(), 1);
    assert_eq!(paths(guard.asked(Order::Rules { from: 0 }, ME, false, 0)).len(), 3);
    let Reply::Status(status) = guard.answer(Order::Status, &by, 0) else { panic!() };
    assert_eq!((status.rules, status.blocks), (2, 2), "the numbers fit what it sees");
    // Nor in a file with the rules.
    let Reply::Number { number, .. } = guard.answer(Order::Propose(Big::Export), &by, 0) else { panic!() };
    assert_eq!(guard.asked(Order::Approve { number }, ME, true, 0), Reply::Done);
    assert!(matches!(guard.answer(Order::Fetch { number }, &by, 0), Reply::Text(text) if text.contains("Ben") && !text.contains("Ann")));
    assert_eq!(guard.rules.len(), 3);

    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs();
    let tried = |file: &File, user: &str| Tried { file: file.clone(), user: user.into(), times: 2, last: now };
    guard.engine.tried = vec![tried(&all, ME), tried(&all, OTHER), tried(&ann, ME), tried(&all, "S-1-5-18")];
    let lines = |reply| match reply {
        Reply::Stopped(all) => { let mut all: Vec<_> = all.iter().map(|one| (one.file.path().to_string(), one.times)).collect(); all.sort(); all }
        other => panic!("{other:?}"),
    };
    assert_eq!(lines(guard.answer(Order::Stopped, &by, 0)), [(all.path().to_string(), 2)]);
    assert_eq!(lines(guard.asked(Order::Stopped, ME, false, 0)), [(all.path().to_string(), 6), (ann.path().to_string(), 2)]);
    assert_eq!(guard.answer(Order::ForgetStopped, &by, 0), Reply::Done);
    assert_eq!(lines(guard.answer(Order::Stopped, &by, 0)), []);
    assert_eq!(lines(guard.asked(Order::Stopped, ME, false, 0)), [(all.path().to_string(), 4), (ann.path().to_string(), 2)]);
    assert_eq!(guard.asked(Order::ForgetStopped, ME, false, 0), Reply::Done);
    assert!(guard.stopped.is_empty());
}

/// A folder can belong to a program that never answers Windows.
#[test]
fn a_place_that_does_not_answer_holds_nothing_up() {
    let place = Place::new("late");
    let [stuck, other] = ["stuck.exe", "other.exe"].map(|name| place.program(name, name));
    let mut guard = place.guard();
    guard.block(&stuck, 0);
    guard.on(0);
    assert!(!guard.passes(&stuck));
    let (end, never) = std::sync::mpsc::channel::<()>();
    assert_eq!(patient::look(stuck.path(), move || never.recv().is_ok()), None);
    let begin = Instant::now();
    guard.tick(10);
    assert_eq!(guard.block(&other, 11), Reply::Done);
    assert!(!guard.passes(&stuck) && !guard.passes(&other), "what was blocked stays blocked");
    assert_eq!(guard.unblock(&[&stuck], 12), Reply::Done);
    assert!(guard.passes(&stuck) && !guard.passes(&other));
    // It would never end, so this only leaves room for a busy PC.
    assert!(begin.elapsed() < Duration::from_secs(10), "{:?}", begin.elapsed());
    drop(end);
}

/// Windows can have a second, short name for a file, and doesn't care about capitals.
#[test]
fn a_short_name_or_capitals_do_not_hide_a_program() {
    let place = Place::new("names");
    let app = place.program(r"A long folder name\A long program name.exe", "A");
    let short = |path: &str| {
        let mut short = [0u16; 1024];
        // SAFETY: the room is as large as the function sees.
        let long = unsafe { windows::Win32::Storage::FileSystem::GetShortPathNameW(&windows::core::HSTRING::from(path), Some(&mut short)) } as usize;
        String::from_utf16_lossy(&short[..long])
    };
    println!("a short name is there: {}", short(app.path()).contains('~'));
    for name in [short(app.path()), app.path().to_uppercase().replace(".EXE", ".exe")] {
        let mut guard = place.guard();
        assert_eq!(guard.block(&File::new(&name).unwrap(), 0), Reply::Done);
        guard.on(0);
        assert!(!guard.passes(&app), "{name}");
        fs::remove_file(place.0.join("rules.json")).unwrap();
    }
    // Something that is never blocked, by its short name.
    let windows = std::env::var("SystemRoot").unwrap();
    let mut guard = Guard { essential: Essential::new(&windows, r"C:\Program Files", r"C:\ProgramData"), ..place.guard() };
    let defender = short(r"C:\Program Files\Windows Defender\MsMpEng.exe");
    println!("one for Defender: {}", defender.contains('~'));
    if !defender.is_empty() {
        assert_eq!(guard.block(&File::new(&defender).unwrap(), 0), Reply::No(No::Protects));
    }
    assert_eq!(guard.block(&File::new(&format!(r"{windows}\SYSTEM32\SvcHost.exe")).unwrap(), 0), Reply::No(No::Essential));
}

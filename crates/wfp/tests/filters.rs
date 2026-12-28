//! Plays Windows: asks the filters about connections, and compares with what the rules say.

use std::{fs, path::Path};

use alefwall_engine::Plan;
use alefwall_rules::{Action, Essential, File, Mode, Program, Rule, Rules, Shield, Verdict};
use alefwall_wfp::{Filter, Layer, What, filters};

struct Try<'a> {
    file: Option<&'a File>,
    loopback: bool,
    udp: Option<(u16, u16)>,
}

fn passes(all: &[Filter], layer: Layer, this: &Try) -> bool {
    let fits = |filter: &&Filter| match &filter.what {
        What::Loopback => this.loopback,
        What::Address { here, there } => this.udp == Some((*here, *there)),
        What::Kernel => this.file.is_none(),
        What::Program(file) => this.file == Some(file),
        // Told apart by another test. No program here is one of those services.
        What::Service(..) => false,
        What::Everything => true,
    };
    let fitting: Vec<_> = all.iter().filter(|filter| filter.layer == layer).filter(fits).collect();
    let most = fitting.iter().map(|filter| filter.weight).max();
    let decide: Vec<_> = fitting.iter().filter(|filter| Some(filter.weight) == most).map(|filter| filter.block).collect();
    assert!(decide.windows(2).all(|pair| pair[0] == pair[1]), "two of the same weight disagree");
    decide.first() != Some(&true)
}

fn file(path: &str) -> File {
    File::new(path).unwrap()
}

#[test]
fn the_filters_do_what_the_rules_say() {
    let essential = Essential::new(r"C:\Windows", r"C:\Program Files", r"C:\ProgramData");
    let files = [r"C:\Apps\blocked.exe", r"C:\Apps\allowed.exe", r"C:\Apps\new.exe", r"C:\Windows\System32\svchost.exe", r"C:\Program Files\Mullvad VPN\resources\mullvad-daemon.exe"].map(file);
    for mode in [Mode::Off, Mode::BlockChosen, Mode::AskFirst] {
        let mut rules = Rules::default();
        rules.mode = mode;
        for (n, action) in [Action::Block, Action::Allow].into_iter().enumerate() {
            rules.set(Rule { name: "x".into(), file: files[n].clone(), publisher: None, action }, &essential).unwrap();
        }
        let seen: Vec<_> = files.iter().map(|file| Program { file, publisher: None }).collect();
        let all = filters(&Plan::new(&rules, &seen, &essential));
        assert_eq!(all.is_empty(), mode == Mode::Off, "nothing in Windows while it is off");
        for layer in Layer::ALL {
            for program in &seen {
                let verdict = rules.decide(*program, &essential) == Verdict::Allow;
                assert_eq!(passes(&all, layer, &Try { file: Some(program.file), loopback: false, udp: None }), verdict, "{mode:?} {layer:?} {program:?}");
                assert!(passes(&all, layer, &Try { file: Some(program.file), loopback: true, udp: None }));
            }
            assert!(passes(&all, layer, &Try { file: None, loopback: false, udp: None }), "the kernel");
            let ports = if layer.is_v6() { (546, 547) } else { (68, 67) };
            assert!(passes(&all, layer, &Try { file: Some(&files[2]), loopback: false, udp: Some(ports) }), "getting an address");
        }
    }
}

/// Names, addresses, the clock and updates run in the same program as the services of the shield.
#[test]
fn a_blocked_service_leaves_the_others_in_its_program_alone() {
    let essential = Essential::new(r"C:\Windows", r"C:\Program Files", r"C:\ProgramData");
    let shared = essential.services().unwrap();
    for mode in [Mode::BlockChosen, Mode::AskFirst] {
        let mut rules = Rules::default();
        (rules.mode, rules.shield) = (mode, Shield { reports: true, ..Shield::default() });
        let mut plan = Plan::new(&rules, &[], &essential);
        rules.shield.services().iter().for_each(|service| plan.block_service(shared.clone(), *service));
        let all = filters(&plan);
        for layer in Layer::ALL {
            assert!(passes(&all, layer, &Try { file: Some(&shared), loopback: false, udp: None }), "the other services");
            let here = || all.iter().filter(|filter| filter.layer == layer);
            let service = here().filter(|filter| matches!(filter.what, What::Service(..))).map(|filter| (filter.block, filter.weight));
            // It counts more than the program being allowed, and less than this PC talking to itself.
            let program = here().filter(|filter| matches!(&filter.what, What::Program(file) if *file == shared)).map(|filter| filter.weight).max().unwrap_or(0);
            let loopback = here().find(|filter| filter.what == What::Loopback).unwrap().weight;
            assert_eq!(service.clone().count(), 1);
            assert!(service.clone().all(|(block, weight)| block && weight > program && weight < loopback));
        }
    }
}

fn code(folder: &Path, all: &mut Vec<(String, String)>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if !path.ends_with("target") {
                code(&path, all);
            }
        } else if path.extension().is_some_and(|end| end == "rs") {
            all.push((path.to_string_lossy().replace('\\', "/"), fs::read_to_string(&path).unwrap().replace("\r\n", "\n")));
        }
    }
}

/// Adding is in one file. Permanent, boot-time and forced things are nowhere.
#[test]
fn nothing_else_adds_filters_and_nothing_stays() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut all = Vec::new();
    code(&root.join("crates"), &mut all);
    let adds: Vec<_> = all.iter().filter(|(path, text)| !path.contains("/tests/") && ["FwpmFilterAdd", "FwpmSubLayerAdd", "FwpmProviderAdd"].iter().any(|word| text.contains(word))).map(|(path, _)| path).collect();
    assert!(adds.len() == 1 && adds[0].ends_with("crates/wfp/src/windows.rs"), "{adds:?}");
    let text = &all.iter().find(|(path, _)| path == adds[0]).unwrap().1;
    assert_eq!((text.matches("FwpmEngineOpen0(").count(), text.matches("flags: FWPM_SESSION_FLAG_DYNAMIC").count()), (1, 1));
    for word in ["FLAG_PERSISTENT", "FLAG_BOOTTIME", "FwpmCallout", "FwpmEngineSetOption", "FwpmEngineSetSecurityInfo", "FwpmNetEventCreateEnum", "FwpmNetEventEnum"] {
        assert!(!text.contains(word), "{word}");
    }
    // Breaking something on purpose is only for one test, and never in a release.
    let release = fs::read_to_string(root.join("build.cmd")).unwrap();
    assert!(!release.contains("real-check") && !release.contains("alefwall-probe") && !release.contains("--workspace"));
    // Everything of ours has a list of who may touch it, given in the same step. Never none.
    let given: Vec<_> = ["FwpmProviderAdd0(self", "FwpmSubLayerAdd0(self", "FwpmFilterAdd0(self"].iter().flat_map(|add| text.split(add).skip(1)).map(|after| after.split(") }").next().unwrap()).collect();
    assert!(given.len() == 3 && given.iter().all(|given| given.contains("Some(self.rights.get())")), "{given:?}");
    // Changes start in one place, which also ends them.
    let begins: Vec<_> = all.iter().filter(|(path, text)| !path.contains("/tests/") && ["FwpmTransactionBegin", "FwpmTransactionCommit", "FwpmTransactionAbort"].iter().any(|word| text.contains(word))).map(|(path, _)| path).collect();
    assert!(begins.len() == 1 && begins[0].ends_with("crates/recovery/src/change.rs"), "{begins:?}");
    // Windows' reports also say which program, where to and when. Only the filter's number and
    // whose program it was are read.
    let reports = text.split("unsafe extern \"system\" fn stopped(").nth(1).unwrap().split("\n}\n").next().unwrap();
    assert_eq!((text.matches("FwpmNetEventSubscribe").count(), reports.matches("event.Anonymous.").count(), reports.matches("drop.filterId").count()), (1, 1, 1));
    assert_eq!((reports.matches("header.").count(), reports.matches("event.header.flags").count(), reports.matches("event.header.userId").count()), (2, 1, 1));
    // It only puts something in a queue.
    assert_eq!(reports.matches("try_send(").count(), 1);
    for word in ["lock(", ".send(", "Fwpm", "Unsubscribe", ".unwrap(", "remoteAddr", "localAddr", "remotePort", "localPort", "appId", "packageSid", "timeStamp", "FWPM_NET_EVENT_HEADER"] {
        assert!(!reports.contains(word), "{word}");
    }
}

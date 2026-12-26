//! Every file the app keeps in its folder has to be on the list of the scripts that remove it.

use std::{collections::BTreeSet, fs, path::Path};

fn names_in(folder: &Path, names: &mut BTreeSet<String>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            names_in(&path, names);
        } else if path.extension().is_some_and(|end| end == "rs") && !path.ends_with("trial.rs") {
            let text = fs::read_to_string(&path).unwrap();
            // What comes after the tests' heading is not in the app.
            let code = text.split("#[cfg(test)]\nmod tests").next().unwrap().split("#[cfg(test)]\r\nmod tests").next().unwrap();
            for word in code.split('"').skip(1).step_by(2) {
                let ours = ["history", "groups", "settings", "window", "log"].iter().any(|start| {
                    word.strip_prefix(start).is_some_and(|rest| (rest.starts_with('.') || rest.starts_with('-')) && rest.contains('.') && !rest.contains([' ', '/', '{']))
                });
                if ours {
                    names.insert(word.into());
                }
            }
            for end in code.split(".with_extension(\"").skip(1) {
                names.insert(format!("history.{}", end.split('"').next().unwrap()));
            }
            for end in ["recent-new", "days-new"] {
                if code.contains(&format!("\"{end}\"")) {
                    names.insert(format!("history.{end}"));
                }
            }
        }
    }
}

#[test]
fn the_scripts_know_every_file() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().find(|folder| folder.join("tools/program-files.ps1").exists()).unwrap();
    let script = fs::read_to_string(root.join("tools/program-files.ps1")).unwrap();
    let list = script.lines().find(|line| line.starts_with("$DataFiles = ")).unwrap();
    let mut names = BTreeSet::new();
    names_in(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut names);
    let diary = ["diary.rs", "years.rs"].map(|file| root.join("crates/core/src").join(file));
    assert!(diary.iter().all(|file| file.exists()));
    names_in(&root.join("crates/core/src"), &mut names);
    assert!(names.len() > 12, "{names:?}");
    let missing: Vec<_> = names.iter().filter(|name| !list.contains(&format!("'{name}'"))).collect();
    assert!(missing.is_empty(), "not removed: {missing:?}");
}

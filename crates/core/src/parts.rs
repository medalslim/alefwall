//! Programs that are one app to the person: a helper with the same name, from the same
//! verified maker, in the main program's own install. Everything else with the same name gets
//! something added that tells it apart.

use std::collections::{BTreeMap, HashMap};

pub struct Program<'a> {
    pub path: &'a str,
    pub name: &'a str,
    /// Only if the signature is valid.
    pub maker: Option<&'a str>,
}

/// The folder of an install: one Store app's own, or the one the program lies in. None for
/// folders that many apps share.
fn install(path: &str) -> Option<&str> {
    if let Some(at) = path.find("\\windowsapps\\") {
        let start = at + "\\windowsapps\\".len();
        return Some(&path[..start + path[start..].find('\\')? + 1]);
    }
    let folder = &path[..=path.rfind('\\')?];
    let shared = ["\\windows\\", "\\temp\\", "\\downloads\\", "\\desktop\\", "\\documents\\"];
    let last = folder.trim_end_matches('\\').rsplit('\\').next()?;
    let many = shared.iter().any(|part| folder.contains(part)) || last.starts_with("program files") || ["programs", "local", "roaming", "programdata", "bin"].contains(&last);
    (!many && folder.matches('\\').count() >= 3).then_some(folder)
}

/// Which programs belong to which other one.
pub fn parts(all: &[Program]) -> BTreeMap<usize, usize> {
    let paths: Vec<_> = all.iter().map(|program| crate::programs::small(program.path)).collect();
    let mut parts = BTreeMap::new();
    for same in alike(all) {
        // The main one lies highest up.
        let mut same: Vec<_> = same.into_iter().filter(|&at| all[at].maker.is_some() && !paths[at].is_empty()).collect();
        same.sort_by_key(|&at| (paths[at].matches('\\').count(), &paths[at]));
        for (turn, &at) in same.iter().enumerate() {
            let main = same[..turn].iter().find(|&&main| {
                !parts.contains_key(&main) && all[main].maker == all[at].maker && install(&paths[main]).is_some_and(|folder| paths[at].starts_with(folder))
            });
            main.map(|&main| parts.insert(at, main));
        }
    }
    parts
}

fn alike(all: &[Program]) -> Vec<Vec<usize>> {
    let mut names: HashMap<String, Vec<usize>> = HashMap::new();
    for (at, program) in all.iter().enumerate() {
        names.entry(program.name.trim().to_lowercase()).or_default().push(at);
    }
    names.into_values().filter(|same| same.len() > 1).collect()
}

/// Longer names for programs that would look the same: with the file, or if that is the same
/// too, with the folder it lies in.
pub fn apart(all: &[Program]) -> Vec<(usize, String)> {
    let mut longer = Vec::new();
    for same in alike(all) {
        let part = |at: usize, back: usize| all[at].path.rsplit('\\').nth(back).unwrap_or_default();
        let differ = |back: usize| {
            let mut parts: Vec<_> = same.iter().map(|&at| part(at, back).to_lowercase()).collect();
            parts.sort();
            parts.dedup();
            parts.len() == same.len()
        };
        let depth = same.iter().map(|&at| all[at].path.matches('\\').count()).max().unwrap_or_default();
        let back = (0..=depth).find(|&back| differ(back)).unwrap_or(0);
        for &at in &same {
            if !part(at, back).is_empty() {
                longer.push((at, format!("{} ({})", all[at].name.trim(), part(at, back))));
            }
        }
    }
    longer.sort();
    longer
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program<'a>(path: &'a str, name: &'a str, maker: &'a str) -> Program<'a> {
        Program { path, name, maker: Some(maker).filter(|maker| !maker.is_empty()) }
    }

    #[test]
    fn a_helper_belongs_to_its_app() {
        let store = "C:\\Program Files\\WindowsApps\\Maker.App_1.2.0_x64__abc\\app\\";
        let (main, helper, new) = (format!("{store}Main.exe"), format!("{store}resources\\app.exe"), "C:\\Program Files\\WindowsApps\\Other_1.0_x64__x\\app.exe");
        let all = [program(&helper, "app", "Maker"), program(&main, "App", "Maker"), program(new, "App", "Maker")];
        assert_eq!(parts(&all), BTreeMap::from([(0, 1)]), "another package is another app");
        let all = [program("C:\\Program Files\\App\\App.exe", "App", "Maker"), program("c:\\program files\\app\\1.2\\x.exe", "APP", "Maker")];
        assert_eq!(parts(&all), BTreeMap::from([(1, 0)]));
    }

    #[test]
    fn nothing_else_is_put_together() {
        let main = "C:\\Program Files\\App\\app.exe";
        for (path, name, maker) in [
            ("C:\\Program Files\\App\\x\\app.exe", "App", ""),
            ("C:\\Program Files\\App\\x\\app.exe", "App", "Somebody else"),
            ("C:\\Program Files\\App\\x\\app.exe", "App Updater", "Maker"),
            ("C:\\Program Files\\App 2\\app.exe", "App", "Maker"),
            ("C:\\Users\\A\\Downloads\\app.exe", "App", "Maker"),
        ] {
            assert!(parts(&[program(main, "App", "Maker"), program(path, name, maker)]).is_empty(), "{path} {name} {maker}");
        }
        // A folder that many apps share is nobody's install.
        for shared in ["C:\\Program Files\\", "C:\\Windows\\System32\\", "C:\\Users\\A\\Downloads\\", "C:\\"] {
            let (a, b) = (format!("{shared}a.exe"), format!("{shared}x\\y\\b.exe"));
            assert!(parts(&[program(&a, "App", "Maker"), program(&b, "App", "Maker")]).is_empty(), "{shared}");
        }
    }

    #[test]
    fn the_same_name_gets_something_that_tells_it_apart() {
        let names = |all: &[Program]| apart(all).into_iter().map(|(_, name)| name).collect::<Vec<_>>();
        assert_eq!(names(&[program("C:\\a\\one.exe", "App", "X"), program("C:\\b\\two.exe", "app", "Y"), program("C:\\c.exe", "Other", "")]), ["App (one.exe)", "app (two.exe)"]);
        assert_eq!(names(&[program("C:\\a\\bin\\app.exe", "App", "X"), program("C:\\b\\bin\\app.exe", "App", "X")]), ["App (a)", "App (b)"]);
        assert!(names(&[program("", "App", ""), program("", "App", "")]).is_empty());
    }
}

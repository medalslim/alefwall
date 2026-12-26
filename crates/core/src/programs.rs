//! Which row of the history a program belongs to, and which programs could be versions of one
//! app. Only paths are looked at here, never files.

/// In small letters, but only where Windows sees no difference in a file's name. The sign for
/// kelvin, for one, is another letter than the "k" it would become.
pub fn small(text: &str) -> String {
    // Latin, Greek, Cyrillic and Armenian. Windows doesn't know the capitals of newer ones.
    let known = |c: char| matches!(c, '\u{80}'..='\u{24F}' | '\u{386}'..='\u{523}' | '\u{531}'..='\u{587}' | '\u{1E00}'..='\u{1FFF}');
    let one = |c: char| {
        if c.is_ascii() || !known(c) {
            return c.to_ascii_lowercase();
        }
        let mut small = c.to_lowercase();
        match (small.next(), small.next()) {
            (Some(small), None) if known(small) && small.to_uppercase().eq([c]) => small,
            _ => c,
        }
    };
    text.chars().map(one).collect()
}

/// Every program has a row of its own. A Store app has one for all its versions, because Windows
/// gives the name of its package to nobody else.
pub fn key(path: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    for part in path.split('\\') {
        let part = small(part);
        let package = parts.last().is_some_and(|folder| folder == "windowsapps").then(|| package(&part)).flatten();
        parts.push(package.unwrap_or(part));
    }
    parts.join("\\")
}

/// Name_Version_Processor_Resource_Publisher. The first and the last always stay the same.
fn package(folder: &str) -> Option<String> {
    match folder.split('_').collect::<Vec<_>>()[..] {
        [app, _, _, _, publisher] if !app.is_empty() && !publisher.is_empty() => Some(format!("{app}_*_{publisher}")),
        _ => None,
    }
}

/// The same for all versions of an app that puts each in a folder of its own, such as
/// `app-1.0.2`. This alone proves nothing: the maker has to be the same too.
pub fn versions(path: &str) -> Option<String> {
    let key = key(path);
    let mut found = false;
    let all: Vec<_> = key.split('\\').collect();
    let parts: Vec<_> = all.iter().enumerate().map(|(at, part)| match before_number(part) {
        // A Store app's folder is one for all versions already. A number that is left in it
        // belongs to its name, and what follows says whose app it is.
        _ if at > 0 && all[at - 1] == "windowsapps" => part.to_string(),
        Some(before) if at + 1 < all.len() => {
            found = true;
            format!("{before}*")
        }
        _ => part.to_string(),
    }).collect();
    found.then(|| parts.join("\\"))
}

/// The app that a program is, whatever its version. For what may only ever cover more, such as a
/// block. Never enough to allow something: that needs the maker's signature.
pub fn app(path: &str) -> String {
    versions(path).unwrap_or_else(|| key(path))
}

/// What stands before a version number in a folder's name.
fn before_number(folder: &str) -> Option<&str> {
    let mut at = 0;
    for piece in folder.split_inclusive(|c: char| !c.is_ascii_digit() && c != '.') {
        let number = piece.trim_end_matches(|c: char| !c.is_ascii_digit() && c != '.').trim_start_matches('.');
        if number.trim_end_matches('.').contains('.') {
            return Some(&folder[..at + piece.find(number)?]);
        }
        at += piece.len();
    }
    None
}

/// What a row was called up to 0.9.3. Different apps could share one. The root was a part of its
/// own then, so a name starts with "c:" and three backslashes.
pub fn earlier(path: &str) -> String {
    let part = |part: &std::ffi::OsStr| {
        let part = part.to_string_lossy().to_lowercase();
        let version = part.split(|c: char| !c.is_ascii_digit() && c != '.').any(|p| p.trim_matches('.').contains('.'));
        if version && !part.ends_with(".exe") { "*".into() } else { part }
    };
    std::path::Path::new(path).iter().map(part).collect::<Vec<_>>().join("\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_store_apps_are_two_rows() {
        let app = |folder: &str| key(&format!("C:\\Program Files\\WindowsApps\\{folder}\\app\\App.exe"));
        let talk = app("Maker.Talk_1.2.0.0_x64__8wekyb3d8bbwe");
        assert_eq!(talk, "c:\\program files\\windowsapps\\maker.talk_*_8wekyb3d8bbwe\\app\\app.exe");
        assert_eq!(talk, app("Maker.Talk_1.10.7.0_arm64__8wekyb3d8bbwe"), "its next version");
        for other in ["Maker.Mail_1.2.0.0_x64__8wekyb3d8bbwe", "Maker.Talk_1.2.0.0_x64__abcdefghjkmnp", "Maker.Talk_1.2.0.0", "_1_2_3_"] {
            assert_ne!(talk, app(other), "{other}");
        }
        // Up to 0.9.3 they were one.
        let earlier = |folder: &str| earlier(&format!("C:\\Program Files\\WindowsApps\\{folder}\\app\\App.exe"));
        assert_eq!(earlier("Maker.Talk_1.2.0.0_x64__a"), earlier("Other.Mail_7.0.0.0_x64__b"));
    }

    #[test]
    fn a_number_in_a_store_apps_name_joins_no_others() {
        let of = |folder: &str| app(&format!("C:\\Program Files\\WindowsApps\\{folder}\\App.exe"));
        let talk = of("Maker.Talk.1.5_1.5.7.0_x64__8wekyb3d8bbwe");
        assert_eq!(talk, of("Maker.Talk.1.5_1.5.8.0_x64__8wekyb3d8bbwe"), "its next version");
        for other in ["Maker.Talk.1.6_1.6.0.0_x64__8wekyb3d8bbwe", "Maker.Talk.1.5_1.5.7.0_x64__abcdefghjkmnp", "Maker.Talk.1.5"] {
            assert_ne!(talk, of(other), "{other}");
        }
    }

    #[test]
    fn letters_that_only_look_alike_stay_apart() {
        assert_eq!(small("C:\\GRÖSSE Ж.Exe ß"), "c:\\grösse ж.exe ß");
        for other in ["Tal\u{212a}", "T\u{212b}lk", "\u{2126}"] {
            assert_ne!(small(other), other.to_lowercase(), "{other}");
        }
        assert_ne!(key("C:\\Talk\\Tal\u{212a}.exe"), key("C:\\Talk\\Talk.exe"));
        assert_eq!(key("C:\\TALK\\Talk.EXE"), "c:\\talk\\talk.exe");
    }

    #[test]
    fn only_a_version_in_a_folder_counts() {
        let of = |path: &str| versions(path);
        assert_ne!(key("C:\\Talk\\app-1.0.1\\Talk.exe"), key("C:\\Talk\\app-1.0.2\\Talk.exe"));
        for (path, same) in [
            ("C:\\Talk\\app-1.0.1\\Talk.exe", Some("c:\\talk\\app-*\\talk.exe")),
            ("C:\\Talk\\beta-1.0.1\\Talk.exe", Some("c:\\talk\\beta-*\\talk.exe")),
            ("C:\\x\\1.2\\a.exe", Some("c:\\x\\*\\a.exe")),
            ("C:\\x\\Größe.1.2\\a.exe", Some("c:\\x\\größe.*\\a.exe")),
            ("C:\\x\\a.b\\a.exe", None),
            ("C:\\x\\Office16\\a.exe", None),
            ("C:\\x\\tool-1.0.exe", None),
            ("C:\\Program Files\\WindowsApps\\M.T_1.2.0.0_x64__abc\\a.exe", None),
            ("C:\\Program Files\\WindowsApps\\M.T.1.5_1.5.0.0_x64__abc\\a.exe", None),
            ("C:\\Program Files\\WindowsApps\\M.T_1.2.0.0_x64__abc\\app-1.0\\a.exe", Some("c:\\program files\\windowsapps\\m.t_*_abc\\app-*\\a.exe")),
            ("", None),
        ] {
            assert_eq!(of(path).as_deref(), same, "{path}");
            assert_eq!(app(path), same.map_or(key(path), String::from));
        }
    }
}

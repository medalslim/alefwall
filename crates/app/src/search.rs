//! "Search the web": opens the person's own browser with the name of a program. Only after a
//! click, and Alefwall itself still connects to nothing.
//!
//! The name of a file can be anything, so it only ever becomes the last part of one fixed
//! address, with every unusual sign written as %XX.

use alefwall_core::verified::Signature;

/// The only address in the whole program. A test looks for others.
const SITE: &str = "https://www.google.com/search?q=";
/// So that the address stays below the 2,083 signs that Windows allows, whatever is in it.
const LONGEST_NAME: usize = 100;
const LONGEST_MAKER: usize = 60;

/// What is searched for: the file's name, and who made it if Windows found the signature
/// valid. Never its folder, and never the name of this person's account. Empty if there is
/// nothing to search for.
pub fn words(file: &str, signature: &Signature) -> String {
    words_for(file, signature, &people())
}

/// The account's name and the name of its folder, which can differ.
fn people() -> Vec<String> {
    let folder = std::env::var("USERPROFILE").ok().and_then(|path| path.rsplit('\\').next().map(String::from));
    std::env::var("USERNAME").ok().into_iter().chain(folder).collect()
}

fn words_for(file: &str, signature: &Signature, people: &[String]) -> String {
    // It should have no folder, but nothing here depends on that.
    let file = file.rsplit(['\\', '/']).next().unwrap_or_default();
    let file = without(&plain(file), people);
    let (name, ending) = match file.rsplit_once('.') {
        Some((name, ending)) if ending.chars().count() <= 8 => (name, format!(".{ending}")),
        _ => (&*file, String::new()),
    };
    if !name.contains(char::is_alphanumeric) {
        return String::new();
    }
    let name: String = name.chars().take(LONGEST_NAME - ending.chars().count()).collect();
    let mut words = format!("{}{ending}", name.trim());
    if let Signature::Valid(maker) = signature {
        let maker = plain(maker);
        // With the account's name in it, it is probably this person.
        if without(&maker, people) == maker && !maker.is_empty() {
            words.push(' ');
            words.extend(maker.chars().take(LONGEST_MAKER));
        }
    }
    words
}

/// Without line breaks, and without signs that nobody sees or that turn the direction of a text.
pub fn plain(text: &str) -> String {
    let unseen = |c: char| {
        matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff0}'..='\u{ffff}' | '\u{e0000}'..='\u{e0fff}')
    };
    let text: String = text.chars().filter(|&c| !unseen(c)).map(|c| if c.is_control() { ' ' } else { c }).collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Leaves out each of the names, in any case. One of a letter or two only counts as a word of
/// its own, or hardly anything would be left of most files.
fn without(text: &str, names: &[String]) -> String {
    let small = |text: &str| text.chars().map(|c| c.to_lowercase().collect::<String>()).collect::<Vec<_>>();
    let mut left: Vec<char> = text.chars().collect();
    let mut names: Vec<_> = names.iter().map(|name| small(&plain(name))).filter(|name| !name.is_empty()).collect();
    names.sort_by_key(|name| usize::MAX - name.len());
    for name in names {
        let mut from = 0;
        while from + name.len() <= left.len() {
            let to = from + name.len();
            let here = small(&left[from..to].iter().collect::<String>()) == name;
            let inside = |at: Option<&char>| at.is_some_and(|c| c.is_alphanumeric());
            let word = !inside(from.checked_sub(1).and_then(|at| left.get(at))) && !inside(left.get(to));
            if here && (name.len() > 2 || word) {
                left.drain(from..to);
                // What is left can form the name again.
                from = from.saturating_sub(name.len());
            } else {
                from += 1;
            }
        }
    }
    plain(&left.into_iter().collect::<String>())
}

fn address(words: &str) -> String {
    let mut address = String::from(SITE);
    for byte in words.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => address.push(byte.into()),
            _ => address += &format!("%{byte:02X}"),
        }
    }
    address
}

/// Why no browser was opened, in words.
pub type Trouble = &'static str;

/// Opens the browser. Waits for Windows, so call it away from the window's own thread.
#[cfg(not(any(test, feature = "trial")))]
pub fn open(words: &str) -> Result<(), Trouble> {
    use windows::{
        Win32::{
            System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize},
            UI::{
                Shell::{IsUserAnAdmin, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW},
                WindowsAndMessaging::SW_SHOWNORMAL,
            },
        },
        core::{HSTRING, PCWSTR, w},
    };
    // SAFETY: asks and changes nothing.
    if unsafe { IsUserAnAdmin() }.as_bool() {
        return Err("Not opened: the browser would get administrator rights from Alefwall");
    }
    let address = HSTRING::from(address(words));
    let mut how = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: PCWSTR(address.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: everything pointed to lives until after the call, on a thread of its own.
    unsafe {
        let ready = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let opened = ShellExecuteExW(&mut how);
        if ready {
            CoUninitialize();
        }
        opened.map_err(|_| "Couldn't open the browser")
    }
}

/// Tests never open a browser.
#[cfg(any(test, feature = "trial"))]
pub fn open(words: &str) -> Result<(), Trouble> {
    if address(words).starts_with(SITE) { Ok(()) } else { Err("Couldn't open the browser") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(file: &str, signature: &Signature) -> String {
        words_for(file, signature, &["Anna".into(), "anna_000".into()])
    }

    #[test]
    fn only_the_file_and_a_proven_maker_are_searched() {
        let maker = Signature::Valid("Maker & Sons, Inc.".into());
        assert_eq!(found("tool_service.exe", &maker), "tool_service.exe Maker & Sons, Inc.");
        assert_eq!(found("C:\\Users\\Anna\\secret plans\\tool.exe", &Signature::None), "tool.exe", "never the folder");
        for signature in [Signature::None, Signature::Bad, Signature::Unknown] {
            assert_eq!(found("tool.exe", &signature), "tool.exe");
        }
        assert_eq!(address("a b.exe"), "https://www.google.com/search?q=a%20b.exe");
    }

    #[test]
    fn the_account_is_never_part_of_it() {
        for (file, left) in [("anna-backup.exe", "-backup.exe"), ("setupANNA.exe", "setup.exe"), ("ananna_na_x.exe", "an_na_x.exe"), ("x_anna_000.exe", "x_.exe"), ("Anna.exe", ""), ("an\u{200b}na1.exe", "1.exe")] {
            let words = found(file, &Signature::None);
            assert!(!words.to_lowercase().contains("anna"), "{file}: {words}");
            assert_eq!(words, left, "{file}");
        }
        assert_eq!(found("tool.exe", &Signature::Valid("Anna Example".into())), "tool.exe");
        let short = |file| words_for(file, &Signature::None, &["Al".into()]);
        assert_eq!((short("calc.exe"), short("al_tool.exe"), short("al-tool.exe")), ("calc.exe".into(), "_tool.exe".into(), "-tool.exe".into()));
        assert_eq!(words_for("müller.exe", &Signature::None, &["MÜLLER".into()]), "");
    }

    #[test]
    fn a_hostile_name_stays_a_name() {
        let long = "x".repeat(5_000) + ".exe";
        let wide = "\u{1F600}".repeat(5_000) + "a.exe";
        for file in [
            "a\"b'c`.exe", "a&b=c&start=calc.exe", "100%41%.exe", "a#b?c.exe", "a\r\nb\0c\t.exe", "\u{202e}exe.gpj",
            "https://example.com", "javascript:alert(1).exe", "file:///c:/x.exe", "--new-window.exe", "/select,c.exe", "-a.exe",
            "a^|<>;$(x) %PATH%.exe", "..\\..\\x.exe", ". .exe", "", ".exe", "\u{feff}", "日本語.exe", &long, &wide,
        ] {
            let words = found(file, &Signature::Valid("\u{202e}\"&start=\r\n#".repeat(500)));
            let address = address(&words);
            let query = address.strip_prefix(SITE).unwrap();
            assert!(query.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~%".contains(&b)), "{file:?}: {address}");
            assert!(query.split('%').skip(1).all(|code| code.len() >= 2 && code.is_char_boundary(2) && u8::from_str_radix(&code[..2], 16).is_ok()), "{address}");
            assert!(address.len() < 2_083, "{} signs", address.len());
            assert!(!words.contains(|c: char| c.is_control() || "\u{202e}\u{200b}\u{feff}".contains(c)), "{words:?}");
        }
        assert!(found(&long, &Signature::None).ends_with(".exe"), "the ending stays");
        assert_eq!([found(". .exe", &Signature::None), found("", &Signature::None), found(".exe", &Signature::None)], ["", "", ""]);
        assert_eq!(found("\u{202e}exe.gpj", &Signature::None), "exe.gpj");
    }
}

//! "Save report": one page that is quick to read, and a table for a spreadsheet. Both are
//! made from what is in memory now, and written with this person's own rights.

use std::{
    collections::BTreeMap,
    fmt::Write as _,
    fs::OpenOptions,
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use alefwall_core::groups::Group;
use windows::Win32::{Foundation::SYSTEMTIME, System::SystemInformation::GetLocalTime};

use crate::{
    book::{App, State, World},
    list,
    live::lines::Lines,
};

/// The time on this PC's clock.
pub struct Moment(SYSTEMTIME);

impl Moment {
    pub fn now() -> Self {
        // SAFETY: a plain question.
        Self(unsafe { GetLocalTime() })
    }

    fn day(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.0.wYear, self.0.wMonth, self.0.wDay)
    }
}

/// Text from outside, such as the name of a program, as text and never as code.
fn plain(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => safe += "&amp;",
            '<' => safe += "&lt;",
            '>' => safe += "&gt;",
            '"' => safe += "&quot;",
            '\'' => safe += "&#39;",
            c if c.is_control() || is_direction(c) => safe.push(' '),
            c => safe.push(c),
        }
    }
    safe
}

/// Marks that turn the direction of writing round, which can make a name look like another.
fn is_direction(c: char) -> bool {
    matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// One cell. A spreadsheet would run what begins like a formula, so that becomes text.
fn cell(text: &str) -> String {
    let text: String = text.chars().map(|c| if c.is_control() || is_direction(c) { ' ' } else { c }).collect();
    let formula = text.trim_start().starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠']);
    format!("\"{}{}\"", if formula { "'" } else { "" }, text.replace('"', "\"\""))
}

const HEAD: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
<meta name="viewport" content="width=device-width">
<title>Alefwall report</title>
<style>
body { max-width: 760px; margin: 40px auto; padding: 0 20px; font: 15px/1.5 "Segoe UI Variable Text", "Segoe UI", sans-serif; color: #1b1b1f; background: #fff; }
h1 { font-size: 26px; margin: 0; }
h2 { font-size: 18px; margin: 36px 0 8px; }
p { margin: 4px 0; }
.soft, th { color: #5f5f66; }
table { width: 100%; border-collapse: collapse; }
th, td { padding: 8px 12px 8px 0; border-bottom: 1px solid #e3e3e6; text-align: left; vertical-align: top; overflow-wrap: anywhere; }
th { font-weight: 400; }
td:first-child { width: 32%; font-weight: 600; }
@media (prefers-color-scheme: dark) { body { color: #f2f2f4; background: #111113; } .soft, th { color: #a5a5ac; } th, td { border-color: #2c2c30; } }
@media print { body { margin: 0; color: #000; background: #fff; } }
</style>
</head>
<body>
"#;

fn table(page: &mut String, heads: [&str; 2], rows: impl IntoIterator<Item = [String; 2]>) {
    let _ = writeln!(page, "<table>\n<tr><th>{}</th><th>{}</th></tr>", heads[0], heads[1]);
    for [name, value] in rows {
        let _ = writeln!(page, "<tr><td>{}</td><td>{}</td></tr>", plain(&name), plain(&value));
    }
    *page += "</table>\n";
}

/// Why someone should look at this app. The weightiest first, and nothing for most apps.
fn attention(world: &World, state: &State, at: usize) -> Option<(u8, String)> {
    let app: &App = &world.apps[at];
    let tool = app.warns().map(|tool| (0, format!("{}. {}", tool.title(), tool.why())));
    let notes = world.notes.iter().filter(|note| note.app == at).map(|note| (1, format!("{}. {}", note.title, note.words)));
    let unsure = (world.group(at, state) == Group::Unsure).then(|| (2, format!("{} {}", app.explained.what, app.explained.why)));
    let all: Vec<_> = tool.into_iter().chain(notes).chain(unsure).collect();
    let first = all.first()?.0;
    Some((first, all.into_iter().map(|(_, why)| why).collect::<Vec<_>>().join(" ")))
}

/// The page to read. It holds no addresses.
pub fn page(world: &World, state: &State, vpn: [&str; 2], when: &Moment) -> String {
    let mut page = String::from(HEAD);
    let SYSTEMTIME { wHour: hour, wMinute: minute, .. } = when.0;
    let _ = writeln!(page, "<h1>Alefwall report</h1>\n<p class=\"soft\">{}, {hour:02}:{minute:02}</p>", when.day());
    if world.live.is_none() {
        page += "<p>Sample data. Nothing here is real.</p>\n";
    }

    page += "<h2>Needs attention</h2>\n";
    let mut found: Vec<_> = (0..world.apps.len()).filter_map(|at| Some((attention(world, state, at)?, at))).collect();
    found.sort_by(|((a, _), x), ((b, _), y)| a.cmp(b).then_with(|| world.apps[*x].name.cmp(&world.apps[*y].name)));
    if found.is_empty() {
        page += "<p>Nothing stands out.</p>\n";
    } else {
        table(&mut page, ["App", "Why"], found.into_iter().map(|((_, why), at)| [world.apps[at].name.clone(), why]));
    }

    let held = world.apps.iter().filter(|app| state.lists(app)).map(|app| [app.name.clone(), state.held.get(&app.key).cloned().unwrap_or("Blocked".into())]);
    let held: Vec<_> = held.collect();
    if !held.is_empty() {
        page += "<h2>Blocked apps</h2>\n";
        table(&mut page, ["App", "Now"], held);
    }

    page += "<h2>New this week</h2>\n";
    let name = |at: &usize| world.apps[*at].name.clone();
    let first = world.new[1].iter().map(|at| [name(at), "First time online".into()]);
    let reached = world.reached[1].iter().map(|(at, company)| [name(at), format!("First connection to {company}")]);
    let new: Vec<_> = first.chain(reached).collect();
    if new.is_empty() {
        page += "<p>Nothing new.</p>\n";
    } else {
        table(&mut page, ["App", "What is new"], new);
    }

    let _ = writeln!(page, "<h2>Busiest apps today</h2>");
    let mut busy: Vec<_> = world.apps.iter().filter(|app| app.today > 0).collect();
    busy.sort_by_key(|app| std::cmp::Reverse(app.today));
    if busy.is_empty() {
        page += "<p>None yet.</p>\n";
    } else {
        table(&mut page, ["App", world.measure_today()], busy.into_iter().take(10).map(|app| [app.name.clone(), app.used.clone()]));
    }

    page += "<h2>VPN</h2>\n";
    let around = world.apps.iter().filter(|app| app.skips_vpn).map(|app| [app.name.clone(), "Set to go around the VPN".into()]);
    let _ = writeln!(page, "<p>{}. {}</p>", plain(vpn[0]), plain(vpn[1]));
    let around: Vec<_> = around.collect();
    if !around.is_empty() {
        table(&mut page, ["App", "Setting"], around);
    }

    page += "<h2>Not identified</h2>\n";
    match &world.lines {
        Some(lines) => unidentified(&mut page, lines),
        None => page += "<p>The list of connections could not be read.</p>\n",
    }
    let guard = if state.guard.is_empty() { "Alefwall is off: it shows activity and blocks nothing." } else { &state.guard };
    let _ = write!(page, "<p class=\"soft\" style=\"margin-top: 40px\">{} ", plain(guard));
    page += "This file was made on this PC and sent nowhere.</p>\n</body>\n</html>\n";
    page
}

fn unidentified(page: &mut String, lines: &Lines) {
    let open = lines.all.iter().filter(|line| !line.ended()).count();
    let mut apps: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    let unknown = lines.all.iter().filter(|line| !line.ended() && !line.known());
    let count = unknown.clone().count();
    for line in unknown {
        for why in line.doubts() {
            *apps.entry((&line.who.name, why)).or_default() += 1;
        }
    }
    let _ = writeln!(page, "<p>{open} connections, {count} not identified.</p>");
    if let Some(gap) = lines.gap() {
        let _ = writeln!(page, "<p>{gap}.</p>");
    }
    if count > 0 {
        let many = |n: usize| if n == 1 { "1 connection".to_string() } else { format!("{n} connections") };
        table(page, ["App", "Why"], apps.into_iter().map(|((name, why), n)| [name.into(), format!("{}. {why}", many(n))]));
    }
}

/// The table: one row for each connection that is in memory.
pub fn sheet(lines: &Lines, now: u64) -> String {
    // The mark at the start tells spreadsheets that this is UTF-8.
    let mut sheet = String::from("\u{feff}");
    sheet += "App,Publisher,Signature,File,Process number,Windows services,Direction,Company,Address,Port,Usual use of the port,Type,This PC's address,This PC's port,VPN,Bytes down,Bytes up,Started,State,Not identified because\r\n";
    for line in &lines.all {
        let (who, ends) = (&line.who, &line.ends);
        let bytes = |down: bool| line.amount.map_or(String::new(), |amount| if down { amount.down } else { amount.up }.to_string());
        let cells = [
            cell(&who.name),
            cell(&who.maker),
            cell(who.signed),
            cell(&who.path),
            ends.pid.to_string(),
            cell(&who.services.join(", ")),
            cell(list::way(line)),
            cell(&list::to(line)),
            cell(&ends.remote.to_string()),
            ends.port.to_string(),
            cell(list::usual(ends.port)),
            cell(list::kind(line)),
            cell(&ends.local.to_string()),
            ends.local_port.to_string(),
            cell(list::vpn(line)),
            bytes(true),
            bytes(false),
            cell(&list::began(line, now)),
            cell(list::state(line)),
            cell(&line.doubts().join(" ")),
        ];
        sheet += &cells.join(",");
        sheet += "\r\n";
    }
    sheet
}

/// Writes both files, and never over one that is there. Returns the names.
pub fn save(folder: &Path, when: &Moment, page: &str, sheet: Option<&str>) -> io::Result<Vec<PathBuf>> {
    let day = format!("{} {:02}.{:02}", when.day(), when.0.wHour, when.0.wMinute);
    for turn in 1..100 {
        let more = if turn == 1 { String::new() } else { format!(" ({turn})") };
        let wanted = [(format!("Alefwall report {day}{more}.html"), Some(page)), (format!("Alefwall connections {day}{more}.csv"), sheet)];
        let mut made = Vec::new();
        let result = wanted.iter().filter_map(|(name, text)| Some((name, (*text)?))).try_for_each(|(name, text)| {
            let path = folder.join(name);
            let mut file = OpenOptions::new().write(true).create_new(true).open(&path)?;
            made.push(path);
            file.write_all(text.as_bytes())?;
            file.sync_all()
        });
        match result {
            Ok(()) => return Ok(made),
            Err(why) => {
                // Half a report helps nobody. Only what was made just now goes away again.
                made.iter().for_each(|path| _ = std::fs::remove_file(path));
                if why.kind() != io::ErrorKind::AlreadyExists {
                    return Err(why);
                }
            }
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// Lets the person pick a folder, in Windows' own window. It waits, so it needs a thread of
/// its own. Nothing if they changed their mind.
pub fn ask_folder(owner: usize, start: Option<&Path>) -> Option<PathBuf> {
    ask(owner, start, "Where should the report go?", Some("Save here"))
}

/// Asks for a folder if there are words for its button, and otherwise for a file that is there.
pub fn ask(owner: usize, start: Option<&Path>, title: &str, button: Option<&str>) -> Option<PathBuf> {
    use windows::{
        Win32::{
            Foundation::HWND,
            System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize},
            UI::Shell::{FOS_FORCEFILESYSTEM, FOS_FILEMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, Common::COMDLG_FILTERSPEC, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH},
        },
        core::{HSTRING, w},
    };
    let pick = || -> windows::core::Result<PathBuf> {
        // SAFETY: plain calls on this thread, and the name is freed after it was read.
        unsafe {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let kind = if button.is_some() { FOS_PICKFOLDERS } else { FOS_FILEMUSTEXIST };
            dialog.SetOptions(dialog.GetOptions()? | kind | FOS_FORCEFILESYSTEM)?;
            dialog.SetTitle(&HSTRING::from(title))?;
            match button {
                Some(button) => dialog.SetOkButtonLabel(&HSTRING::from(button))?,
                None => dialog.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Alefwall rules"), pszSpec: w!("*.json") }])?,
            }
            if let Some(start) = start {
                let start: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(start), None)?;
                dialog.SetFolder(&start)?;
            }
            dialog.Show(Some(HWND(owner as *mut _)))?;
            let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = PathBuf::from(String::from_utf16_lossy(name.as_wide()));
            CoTaskMemFree(Some(name.0.cast()));
            Ok(path)
        }
    };
    // SAFETY: ended below, after everything made with it is gone.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok().ok()?;
    let picked = pick().ok();
    // SAFETY: as above.
    unsafe { CoUninitialize() };
    picked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{book::Vpn, live};
    use std::{fs, sync::Arc};

    fn moment() -> Moment {
        Moment(SYSTEMTIME { wYear: 2026, wMonth: 1, wDay: 2, wHour: 3, wMinute: 4, ..Default::default() })
    }

    #[test]
    fn names_from_outside_stay_text() {
        assert_eq!(plain("<img src=x onerror=\"a('&')\">\r\n\u{202e}"), "&lt;img src=x onerror=&quot;a(&#39;&amp;&#39;)&quot;&gt;   ");
        for bad in ["=1+1", "+1", "-1", "@SUM(A1)", "\t=1", " =1", "\r=1", "＝1"] {
            let cell = cell(bad);
            assert!(cell.starts_with("\"'") && cell.ends_with('"'), "{cell}");
        }
        assert_eq!(cell("a \"b\", c\nd"), "\"a \"\"b\"\", c d\"");
    }

    #[test]
    fn the_page_begins_with_what_matters_and_has_no_addresses() {
        let mut world = live::pretend(Vpn::On, true);
        let helper = world.apps.iter().position(|app| app.name == "setup_helper").unwrap();
        world.apps[helper].name = "<script>alert(1)</script>".into();
        let page = page(&world, &State::default(), ["VPN on", "1 app around it"], &moment());
        let place = |text: &str| page.find(text).unwrap_or_else(|| panic!("{text}\n{page}"));
        let order = ["2026-01-02, 03:04", "Needs attention", "Sent more than usual", "&lt;script&gt;", "New this week", "Busiest apps today", "VPN on", "Not identified", "blocks nothing"];
        assert!(order.is_sorted_by_key(|text| place(text)));
        assert!(!page.contains("<script"));
        for line in &world.lines.as_ref().unwrap().all {
            assert!(!page.contains(&line.ends.remote.to_string()), "{}", line.ends.remote);
        }
    }

    #[test]
    fn the_sheet_has_every_connection_and_the_same_cells_in_each_row() {
        let world = live::pretend(Vpn::On, true);
        let mut lines = Lines::clone(world.lines.as_ref().unwrap());
        let first = Arc::make_mut(&mut lines.all[0]);
        Arc::make_mut(&mut first.who).name = "=cmd|' /C calc'!A0, \"x\"\r\n".into();
        let sheet = sheet(&lines, 100);
        let rows: Vec<_> = sheet.lines().collect();
        assert_eq!(rows.len(), lines.all.len() + 1);
        for row in &rows {
            let mut quoted = false;
            let cells = row.chars().filter(|&c| { quoted ^= c == '"'; c == ',' && !quoted }).count() + 1;
            assert_eq!((cells, quoted), (20, false), "{row}");
        }
        assert!(rows[1].starts_with("\"'=cmd|' /C calc'!A0, \"\"x\"\"  \","), "{}", rows[1]);
    }

    #[test]
    fn nothing_is_written_over() {
        let folder = std::env::temp_dir().join(format!("alefwall-report-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let first = save(&folder, &moment(), "one", Some("1")).unwrap();
        assert_eq!(first[0].file_name().unwrap(), "Alefwall report 2026-01-02 03.04.html");
        // Only the second file's name is taken: both move on together.
        fs::remove_file(&first[0]).unwrap();
        let second = save(&folder, &moment(), "two", Some("2")).unwrap();
        assert_eq!(second[0].file_name().unwrap(), "Alefwall report 2026-01-02 03.04 (2).html");
        assert!(!first[0].exists() && fs::read_to_string(&first[1]).unwrap() == "1");
        assert_eq!(fs::read_to_string(&second[1]).unwrap(), "2");
        assert!(save(&folder.join("missing"), &moment(), "x", None).is_err());
        fs::remove_dir_all(folder).unwrap();
    }
}

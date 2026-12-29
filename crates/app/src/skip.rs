//! "Skip the VPN for this app": asks the VPN's own tool to leave one program out, and takes
//! that back. Only after a click in the window, and never from the service. Only one VPN's
//! tool is known so far. For all others the person has to use the VPN's own app.

use std::{
    cell::{Cell, RefCell},
    fs::{self, File},
    io::{Read, Write},
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    rc::Rc,
    sync::{Arc, Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};

use alefwall_core::{exact::{capitals_matter, is_odd}, programs, verified::Signature};
use alefwall_tray::mullvad::{self, Split};
use alefwall_watch::apps::{LOST, SERVICES, WINDOWS_ITSELF, in_windows_folder};
use alefwall_core::diary::OTHERS;
use windows::Win32::{Storage::FileSystem::FILE_SHARE_READ, System::Threading::CREATE_NO_WINDOW};

use slint::ComponentHandle;

use crate::{MainWindow, Shared, Theme, book::{App, Route}};

/// Why nothing was changed, or what isn't certain, in words.
pub type Trouble = &'static str;

const NOT_ITS_OWN: Trouble = "Nothing was changed: your VPN's own tool couldn't be verified";
const SILENT: Trouble = "Nothing was changed: your VPN didn't answer";
const NOT_TAKEN: Trouble = "Nothing was changed: your VPN didn't accept it";
const NOT_SAVED: Trouble = "Nothing was changed: Alefwall couldn't save how to undo it";
const STILL_NEEDED: Trouble = "Nothing was changed: other apps need split tunneling now. Use your VPN app";
const UNCERTAIN: Trouble = "Your VPN didn't confirm this. Look at split tunneling in its own app";

/// The longest wait for the tool.
const PATIENCE: Duration = Duration::from_secs(6);

/// Why this app can't skip the VPN, or nothing if it can.
pub fn never(app: &App) -> &'static str {
    let path = programs::small(&app.path);
    static OWN: OnceLock<Option<String>> = OnceLock::new();
    let own = OWN.get_or_init(|| Some(programs::small(&std::env::current_exe().ok()?.parent()?.to_string_lossy()) + "\\"));
    match app.key.as_str() {
        _ if app.route == Route::Itself => "This is the VPN itself.",
        WINDOWS_ITSELF | SERVICES => "Windows' own programs can't skip the VPN.",
        LOST | OTHERS => "Windows didn't say which program this is.",
        _ if in_windows_folder(&app.path) => "Windows' own programs can't skip the VPN.",
        _ if matches!(&app.signature, Signature::Valid(by) if by == "Microsoft Windows") => "Windows' own programs can't skip the VPN.",
        _ if path.contains("\\windowsapps\\") => "Apps from the Microsoft Store can't skip the VPN.",
        _ if own.as_ref().is_some_and(|own| path.starts_with(own)) => "Alefwall can't skip the VPN.",
        _ if !is_plain(&app.path) => "The place of this program isn't known.",
        _ => "",
    }
}

/// A full path on a drive, and nothing that a tool could take for something else.
fn is_plain(path: &str) -> bool {
    let drive = matches!(path.as_bytes(), [letter, b':', b'\\', _, ..] if letter.is_ascii_alphabetic());
    drive && !is_odd(path) && !path.contains(['"', '/', '*', '?', '<', '>', '|']) && !path.contains(char::is_control) && !path.split('\\').any(|part| part == "..")
}

/// What the question says under its title.
pub fn question(app: &App, split: &Split) -> String {
    let others = split.apps.iter().filter(|other| !same(other, &app.path)).count();
    let rest = match others {
        0 => "All your other apps keep using the VPN.",
        _ if split.on => "Nothing changes for your other apps.",
        1 => "Split tunneling is off in your VPN, so this turns it on. One other app on its list then skips the VPN too.",
        _ => "",
    };
    let mut text = String::from("Its servers will see your real IP address. ");
    if rest.is_empty() {
        text += &format!("Split tunneling is off in your VPN, so this turns it on. {others} other apps on its list then skip the VPN too.");
    } else {
        text += rest;
    }
    if !split.on && others == 0 {
        text += "\n\nSplit tunneling is off in your VPN, so this turns it on.";
    }
    if matches!(app.signature, Signature::None | Signature::Bad) {
        text += "\n\nNobody can say who made this app.";
    }
    text += "\n\nRestart the app afterwards. Programs that it opens may skip the VPN too. Some games and anti-cheat tools don't work with this.";
    if programs::versions(&app.path).is_some() {
        text += " After an update of the app you may have to do this again.";
    }
    text
}

fn same(one: &str, other: &str) -> bool {
    programs::small(one) == programs::small(other)
}

/// What Alefwall itself changed, for this person, so that only that is ever taken back.
#[derive(Clone, Debug, Default, PartialEq)]
struct Ours {
    added: Vec<String>,
    /// Alefwall turned split tunneling on, and these were on the list then.
    turned_on: Option<Vec<String>>,
}

impl Ours {
    fn read(text: &str) -> Self {
        let mut ours = Self::default();
        for line in text.lines().take(2000) {
            match line.split_once('\t') {
                Some(("added", path)) if is_plain(path) => ours.added.push(path.into()),
                Some(("before", path)) => ours.turned_on.get_or_insert_default().push(path.into()),
                None if line == "on" => _ = ours.turned_on.get_or_insert_default(),
                _ => {}
            }
        }
        ours
    }

    fn text(&self) -> String {
        let mut text: String = self.added.iter().map(|path| format!("added\t{path}\n")).collect();
        if let Some(before) = &self.turned_on {
            text += "on\n";
            text.extend(before.iter().map(|path| format!("before\t{path}\n")));
        }
        text
    }

    fn has(&self, path: &str) -> bool {
        self.added.iter().any(|added| same(added, path))
    }

    /// It was on the VPN's list already, and works because Alefwall turned split tunneling on.
    fn woke(&self, path: &str) -> bool {
        self.turned_on.as_ref().is_some_and(|before| before.iter().any(|before| same(before, path)))
    }
}

const FILE: &str = "skips.txt";
const NEW: &str = "skips.new";

/// The tool, and what was changed with it. Every change waits for the tool, so it belongs on
/// a thread of its own.
#[derive(Clone)]
pub struct Skips {
    ours: Arc<Mutex<Ours>>,
    file: Option<PathBuf>,
    /// The folder of a made-up tool, for tests only.
    #[cfg(any(test, feature = "trial"))]
    pretend: Option<PathBuf>,
}

impl Skips {
    pub fn open(folder: Option<&Path>) -> Self {
        let file = folder.map(|folder| folder.join(FILE));
        let small = |file: &PathBuf| fs::metadata(file).is_ok_and(|about| about.len() < 1024 * 1024);
        let text = file.as_ref().filter(|file| small(file)).and_then(|file| fs::read_to_string(file).ok()).unwrap_or_default();
        Self {
            ours: Arc::new(Mutex::new(Ours::read(&text))),
            file,
            #[cfg(any(test, feature = "trial"))]
            pretend: std::env::var_os("ALEFWALL_TRIAL_VPN").map(PathBuf::from),
        }
    }

    /// It skips the VPN because of Alefwall, so Alefwall may take that back.
    pub fn is_ours(&self, path: &str) -> bool {
        let ours = crate::safety::locked(&self.ours);
        !path.is_empty() && (ours.has(path) || ours.woke(path))
    }

    fn save(&self, ours: Ours) -> bool {
        let write = || {
            let file = self.file.as_ref()?;
            let new = file.with_file_name(NEW);
            fs::create_dir_all(file.parent()?).ok()?;
            let mut out = File::create(&new).ok()?;
            out.write_all(ours.text().as_bytes()).and_then(|()| out.sync_all()).ok()?;
            drop(out);
            fs::rename(&new, file).ok()
        };
        let saved = write().is_some();
        if saved {
            *crate::safety::locked(&self.ours) = ours;
        }
        saved
    }

    /// The tool in the VPN's own folder with the VPN's own signature. The file stays open, so
    /// that it can't be changed between this and its last use.
    fn tool(&self) -> Result<Tool, Trouble> {
        #[cfg(any(test, feature = "trial"))]
        {
            // A test never gets to the real one.
            self.pretend.clone().filter(|folder| folder.is_dir()).map(|program| Tool { program }).ok_or(NOT_ITS_OWN)
        }
        #[cfg(not(any(test, feature = "trial")))]
        {
            let program = mullvad::tool().ok_or(NOT_ITS_OWN)?;
            let _held = hold(&program).ok_or(NOT_ITS_OWN)?;
            let signature = crate::live::signature_of(&program);
            alefwall_watch::apps::is_mullvad(&program.to_string_lossy(), &signature).then_some(Tool { program, _held }).ok_or(NOT_ITS_OWN)
        }
    }

    /// How split tunneling is set now. Changes nothing.
    pub fn look(&self) -> Result<Split, Trouble> {
        self.tool()?.look().ok_or(SILENT)
    }

    /// Lets this program skip the VPN. `seen` is what the question was about: if that has
    /// changed since, nothing is done and the new state comes back.
    pub fn add(&self, path: &str, seen: &Split) -> Result<Option<Split>, Trouble> {
        // Where capitals count, the VPN could take another file for this one.
        if !is_plain(path) || capitals_matter(Path::new(path)) {
            return Err(NOT_TAKEN);
        }
        let tool = self.tool()?;
        let before = tool.look().ok_or(SILENT)?;
        if before != *seen {
            return Ok(Some(before));
        }
        let old = crate::safety::locked(&self.ours).clone();
        let mut new = old.clone();
        let there = before.has(path);
        if !there && !new.has(path) {
            new.added.push(path.into());
        }
        if !before.on {
            new.turned_on = Some(before.apps.clone());
        }
        // Written down first, so that it can be taken back whatever happens next.
        if new != old && !self.save(new) {
            return Err(NOT_SAVED);
        }
        if !there {
            tool.run(&["split-tunnel", "app", "add", path]);
        }
        if !before.on && tool.look().is_some_and(|now| now.has(path)) {
            tool.run(&["split-tunnel", "set", "on"]);
        }
        if tool.look().is_some_and(|now| now.on && now.has(path)) {
            return Ok(None);
        }
        // All of it or nothing.
        if !before.on {
            tool.run(&["split-tunnel", "set", "off"]);
        }
        if !there {
            tool.run(&["split-tunnel", "app", "remove", path]);
        }
        if tool.look().is_some_and(|now| now.on == before.on && now.has(path) == there) {
            self.save(old);
            return Err(NOT_TAKEN);
        }
        Err(UNCERTAIN)
    }

    /// Takes back what `add` did for this program, and nothing else.
    pub fn undo(&self, path: &str) -> Result<(), Trouble> {
        let mut ours = crate::safety::locked(&self.ours).clone();
        let added = ours.has(path);
        if !(added || ours.woke(path)) || !is_plain(path) {
            return Err(NOT_TAKEN);
        }
        let tool = self.tool()?;
        let before = tool.look().ok_or(SILENT)?;
        // The VPN's own spelling, if it differs in capitals.
        if let Some(listed) = before.apps.iter().find(|listed| added && same(listed, path)) {
            tool.run(&["split-tunnel", "app", "remove", listed]);
        }
        let now = tool.look().ok_or(UNCERTAIN)?;
        if added && now.has(path) {
            return Err(if now == before { NOT_TAKEN } else { UNCERTAIN });
        }
        ours.added.retain(|added| !same(added, path));
        // It was off before, and nothing came on the list since that still needs it.
        let mut whole = added || !now.on;
        if let Some(list) = ours.turned_on.clone() && now.apps.iter().all(|app| list.iter().any(|before| same(before, app))) {
            if now.on {
                tool.run(&["split-tunnel", "set", "off"]);
                whole = tool.look().is_some_and(|now| !now.on);
            }
            if whole {
                ours.turned_on = None;
            }
        }
        self.save(ours);
        if whole { Ok(()) } else { Err(if added { UNCERTAIN } else { STILL_NEEDED }) }
    }
}

impl Skips {
    /// The programs that Alefwall itself put on the VPN's list.
    pub fn list(&self) -> Vec<String> {
        crate::safety::locked(&self.ours).added.clone()
    }

    /// Takes back everything that Alefwall changed. Returns the programs that still skip the
    /// VPN because of it, and why the first of them does.
    pub fn undo_all(&self) -> (Vec<String>, Option<Trouble>) {
        let why = self.list().iter().filter_map(|path| self.undo(path).err()).next();
        // Only split tunneling itself is left, if others were on the list before.
        let woken = crate::safety::locked(&self.ours).turned_on.as_ref().and_then(|before| before.first().cloned());
        if let Some(path) = woken.filter(|_| self.list().is_empty()) {
            let _ = self.undo(&path);
        }
        (self.list(), why)
    }
}

/// For the script that removes Alefwall, which runs as the person: says which programs they
/// are, one on each line.
pub const LIST: &str = "--skips";
/// Takes them off the VPN's list, and says which ones stay. It can't add any.
pub const UNDO_ALL: &str = "--use-vpn";

pub fn for_script(what: &str, folder: &Path) {
    let skips = Skips::open(Some(folder));
    let left = if what == UNDO_ALL { skips.undo_all().0 } else { skips.list() };
    let text: String = left.iter().map(|path| format!("{path}\n")).collect();
    let _ = std::io::stdout().write_all(text.as_bytes());
}

/// What a person calls a program, as far as its path says.
fn short(path: &str) -> &str {
    let file = path.rsplit('\\').next().unwrap_or(path);
    file.rsplit_once('.').map_or(file, |(name, _)| name)
}

struct Tool {
    program: PathBuf,
    #[cfg(not(any(test, feature = "trial")))]
    _held: File,
}

/// Others may read and start it, but not change, move or delete it.
#[cfg_attr(any(test, feature = "trial"), allow(dead_code))]
fn hold(program: &Path) -> Option<File> {
    File::options().read(true).share_mode(FILE_SHARE_READ.0).open(program).ok()
}

impl Tool {
    fn look(&self) -> Option<Split> {
        mullvad::read_split(&self.run(&["split-tunnel", "get"])?)
    }

    fn run(&self, arguments: &[&str]) -> Option<String> {
        #[cfg(any(test, feature = "trial"))]
        return made_up::answer(&self.program, arguments);
        #[cfg(not(any(test, feature = "trial")))]
        start(&self.program, arguments, PATIENCE)
    }
}

/// Starts the tool itself, never a shell, with each argument as it is. It gets nothing
/// from this program's environment, because anyone can change that, but Windows' folder.
#[cfg_attr(any(test, feature = "trial"), allow(dead_code))]
fn start(program: &Path, arguments: &[&str], patience: Duration) -> Option<String> {
    let mut child = Command::new(program)
        .args(arguments)
        .env_clear()
        .env("SystemRoot", alefwall_watch::apps::windows_folder())
        .current_dir(program.parent()?)
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let out = child.stdout.take()?;
    let answer = thread::spawn(move || {
        let mut text = String::new();
        out.take(1024 * 1024).read_to_string(&mut text).ok().map(|_| text)
    });
    let end = Instant::now() + patience;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return answer.join().ok()?.filter(|_| status.success()),
            Ok(None) if Instant::now() < end => thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// Stands in for the VPN's tool in tests. It notes how it was called and keeps its settings
/// in a folder. No program is started.
#[cfg(any(test, feature = "trial"))]
mod made_up {
    use std::{fs, io::Write, path::Path};

    pub fn answer(folder: &Path, call: &[&str]) -> Option<String> {
        let read = |name| fs::read_to_string(folder.join(name)).unwrap_or_default();
        let mut calls = fs::File::options().create(true).append(true).open(folder.join("calls.txt")).ok()?;
        writeln!(calls, "{}", call.join("\t")).ok()?;

        let (mood, state) = (read("mood.txt"), read("state.txt"));
        let mut lines = state.lines();
        let (mut on, mut apps) = (lines.next() == Some("on"), lines.collect::<Vec<_>>());
        match *call {
            ["split-tunnel", "get"] if mood == "mute" => return None,
            ["split-tunnel", "get"] => {
                let list: String = apps.iter().map(|app| format!("    {app}\n")).collect();
                return Some(format!("Split tunneling state: {}\nExcluded applications:\n{list}", if on { "on" } else { "off" }));
            }
            _ if mood == "lies" => return Some(String::new()),
            _ if mood == "no" => return None,
            ["split-tunnel", "set", _] if mood == "no set" => return None,
            ["split-tunnel", "app", "remove", _] | ["split-tunnel", "set", "on"] if mood == "stuck" => return None,
            ["split-tunnel", "app", "add", path] => apps.push(path),
            ["split-tunnel", "app", "remove", path] => apps.retain(|app| *app != path),
            ["split-tunnel", "set", to] => on = to == "on",
            _ => return None,
        }
        let all: String = [if on { "on" } else { "off" }].iter().chain(&apps).map(|line| format!("{line}\n")).collect();
        fs::write(folder.join("state.txt"), all).ok().map(|()| String::new())
    }
}

/// Answers what the person clicks. `say` shows a line that goes away by itself.
pub fn answer(window: &MainWindow, skips: &Skips, traffic: &Shared, say: impl Fn(&MainWindow, &str) + Clone + 'static) {
    // What the question is about is settled when it is asked, so a new list can't change it.
    let asked: Rc<RefCell<Option<(App, Split)>>> = Rc::default();
    // One thing at a time. A second click while the VPN is answering does nothing.
    let busy = Rc::new(Cell::new(false));
    let start = {
        let (weak, busy) = (window.as_weak(), busy.clone());
        move |app: App, ask: Ask| {
            if busy.replace(true) {
                return;
            }
            let (weak, skips) = (weak.clone(), ask.skips.clone());
            let work = move || {
                let answer = match &ask.what {
                    What::Look => skips.look().map(Some),
                    What::Add(seen) => skips.add(&app.path, seen),
                    What::Undo => skips.undo(&app.path).map(|()| None),
                };
                let changes = !matches!(ask.what, What::Look);
                let _ = weak.upgrade_in_event_loop(move |window| {
                    WAITING.replace(Some((app, matches!(ask.what, What::Undo), answer)));
                    if changes {
                        crate::live::vpn_changed();
                    }
                    window.invoke_skip_answered();
                });
            };
            if thread::Builder::new().name("skip".into()).spawn(work).is_err() {
                busy.set(false);
            }
        }
    };
    let show = {
        let (skips, seen) = (skips.clone(), traffic.clone());
        move |window: &MainWindow| {
            let world = seen.borrow().world();
            let name = |path: &String| world.apps.iter().find(|app| same(&app.path, path)).map_or(short(path), |app| &app.name).to_string();
            let mut names: Vec<_> = skips.list().iter().map(name).collect();
            names.sort_by_key(|name| name.to_lowercase());
            window.set_skipping(names.join(", ").into());
        }
    };
    show(window);
    let (mine, weak, all) = (skips.clone(), window.as_weak(), busy.clone());
    window.on_use_vpn_for_all(move || {
        if all.replace(true) {
            return;
        }
        let (mine, weak) = (mine.clone(), weak.clone());
        let work = move || {
            let answer = mine.undo_all();
            let _ = weak.upgrade_in_event_loop(move |window| {
                ALL.replace(Some(answer));
                crate::live::vpn_changed();
                window.invoke_skip_answered();
            });
        };
        if thread::Builder::new().name("skip".into()).spawn(work).is_err() {
            all.set(false);
        }
    });
    let find = {
        let seen = traffic.clone();
        move |app: i32| usize::try_from(app).ok().and_then(|app| seen.borrow().world().apps.get(app).cloned())
    };
    let (begin, of, mine) = (start.clone(), find.clone(), skips.clone());
    window.on_skip_vpn(move |app| {
        if let Some(app) = of(app).filter(|app| never(app).is_empty()) {
            begin(app, Ask { skips: mine.clone(), what: What::Look });
        }
    });
    let (begin, mine) = (start.clone(), skips.clone());
    window.on_use_vpn(move |app| {
        if let Some(app) = find(app) {
            begin(app, Ask { skips: mine.clone(), what: What::Undo });
        }
    });
    let (mine, question_about) = (skips.clone(), asked.clone());
    window.on_skip_anyway(move || {
        if let Some((app, seen)) = question_about.take() {
            start(app, Ask { skips: mine.clone(), what: What::Add(seen) });
        }
    });
    let weak = window.as_weak();
    window.on_skip_answered(move || {
        busy.set(false);
        let Some(window) = weak.upgrade() else { return };
        show(&window);
        if let Some((left, why)) = ALL.take() {
            say(&window, if left.is_empty() { "Restart these apps now, then they use the VPN again" } else { why.unwrap_or(UNCERTAIN) });
            return window.invoke_refresh();
        }
        let Some((app, undone, answer)) = WAITING.take() else { return };
        match answer {
            Err(why) => say(&window, why),
            Ok(None) if undone => say(&window, &format!("Restart {} now, then it uses the VPN again", app.name)),
            Ok(None) => say(&window, &format!("Restart {} now, then it skips the VPN", app.name)),
            // Something else is open by now, so this no longer fits.
            Ok(Some(_)) if window.global::<Theme>().get_asking() => {}
            Ok(Some(split)) => {
                window.set_skip_title(format!("Skip the VPN for {}?", app.name).into());
                window.set_skip_text(question(&app, &split).into());
                asked.replace(Some((app, split)));
                window.set_skip_asking(true);
                window.global::<Theme>().set_asking(true);
            }
        }
        window.invoke_refresh();
    });
}

thread_local! { static ALL: RefCell<Option<(Vec<String>, Option<Trouble>)>> = const { RefCell::new(None) }; }
type Answer = Result<Option<Split>, Trouble>;
thread_local! { static WAITING: RefCell<Option<(App, bool, Answer)>> = const { RefCell::new(None) }; }

struct Ask {
    skips: Skips,
    what: What,
}

enum What {
    Look,
    Add(Split),
    Undo,
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: &str = "Ünï & co %PATH%\\it's a \u{201c}game\u{201d} ^1 --help.exe";

    /// The folder of a made-up tool, which writes down how it was called.
    struct Made(PathBuf);

    impl Made {
        fn new(name: &str, state: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("alefwall-skip-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("state.txt"), state).unwrap();
            Self(folder)
        }

        fn skips(&self) -> Skips {
            Skips { pretend: Some(self.0.clone()), ..Skips::open(Some(&self.0.join("person"))) }
        }

        fn state(&self) -> String {
            fs::read_to_string(self.0.join("state.txt")).unwrap()
        }

        /// The changes it was asked for, each argument on its own.
        fn changes(&self) -> Vec<Vec<String>> {
            let all = fs::read_to_string(self.0.join("calls.txt")).unwrap_or_default();
            all.lines().map(|line| line.split('\t').map(String::from).collect::<Vec<_>>()).filter(|call| call[1] != "get").collect()
        }
    }

    impl Drop for Made {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_path_arrives_as_one_exact_argument_and_everything_is_taken_back() {
        let made = Made::new("whole", "off\n");
        let game = made.0.join(GAME);
        fs::create_dir_all(game.parent().unwrap()).unwrap();
        let (skips, game) = (made.skips(), game.to_str().unwrap());
        let seen = skips.look().unwrap();
        assert_eq!(seen, Split::default());
        assert_eq!(skips.add(game, &seen), Ok(None));
        assert_eq!(made.state(), format!("on\n{game}\n"));
        assert_eq!(made.changes(), [vec!["split-tunnel", "app", "add", game], vec!["split-tunnel", "set", "on"]]);
        // Another start of the window still knows it.
        let again = made.skips();
        assert!(again.is_ours(&game.to_uppercase()) && !again.is_ours("C:\\other.exe") && !again.is_ours(""));
        assert_eq!(again.undo(game), Ok(()));
        assert_eq!(made.state(), "off\n");
        assert!(!made.skips().is_ours(game));
    }

    /// Windows' own programs show what arrives in one that is started.
    #[test]
    fn a_program_gets_each_argument_as_it_is_and_nothing_else() {
        let system = Path::new(&alefwall_watch::apps::windows_folder()).join("System32");
        let run = |name: &str, arguments: &[&str]| start(&system.join(name), arguments, PATIENCE);
        let made = Made::new("start", "off\n");
        let game = made.0.join(GAME);
        fs::create_dir_all(game.parent().unwrap()).unwrap();
        let other = made.0.join("it's");
        fs::write(&game, "").and_then(|()| fs::write(&other, "")).unwrap();
        let locked = |file: &Path| fs::metadata(file).unwrap().permissions().readonly();
        assert_eq!(run("attrib.exe", &["+r", game.to_str().unwrap()]).as_deref(), Some(""));
        assert!(locked(&game) && !locked(&other));
        assert_eq!(run("attrib.exe", &["-r", game.to_str().unwrap()]).as_deref(), Some(""));
        assert!(!locked(&game));

        let all = run("cmd.exe", &["/d", "/c", "set"]).unwrap().to_lowercase();
        assert!(all.contains("systemroot=") && std::env::var_os("CARGO_MANIFEST_DIR").is_some());
        assert!(!all.contains("cargo") && !all.contains("temp="), "{all}");
        let folder = run("cmd.exe", &["/d", "/c", "cd"]).unwrap();
        assert_eq!(folder.trim().to_lowercase(), system.to_str().unwrap().to_lowercase());
    }

    #[test]
    fn a_program_that_fails_or_never_ends_gives_no_answer() {
        let system = Path::new(&alefwall_watch::apps::windows_folder()).join("System32");
        assert_eq!(start(&system.join("cmd.exe"), &["/d", "/c", "echo yes& exit 3"], PATIENCE), None);
        assert_eq!(start(&system.join("no such program.exe"), &[], PATIENCE), None);
        let begun = Instant::now();
        assert_eq!(start(&system.join("ping.exe"), &["-n", "30", "127.0.0.1"], Duration::from_millis(300)), None);
        assert!(begun.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn what_the_person_set_stays() {
        let made = Made::new("theirs", "on\nC:\\a.exe\n");
        let skips = made.skips();
        let seen = skips.look().unwrap();
        // It is there already, so it isn't Alefwall's to remove.
        assert_eq!(skips.add("c:\\A.exe", &seen), Ok(None));
        assert!(!skips.is_ours("C:\\a.exe") && skips.undo("C:\\a.exe").is_err());
        assert_eq!(skips.add("C:\\b.exe", &seen), Ok(None));
        assert_eq!(skips.undo("C:\\b.exe"), Ok(()));
        assert_eq!(made.state(), "on\nC:\\a.exe\n", "it was on before, so it stays on");
    }

    #[test]
    fn it_is_turned_off_again_only_if_nothing_new_needs_it() {
        let made = Made::new("off", "off\nC:\\old.exe\n");
        let skips = made.skips();
        assert_eq!(skips.add("C:\\b.exe", &skips.look().unwrap()), Ok(None));
        fs::write(made.0.join("state.txt"), "on\nC:\\old.exe\nC:\\b.exe\nC:\\by hand.exe\n").unwrap();
        assert_eq!(skips.undo("C:\\b.exe"), Ok(()));
        assert_eq!(made.state(), "on\nC:\\old.exe\nC:\\by hand.exe\n");
        assert_eq!(skips.add("C:\\b.exe", &skips.look().unwrap()), Ok(None));
        fs::write(made.0.join("state.txt"), "on\nC:\\old.exe\nC:\\b.exe\n").unwrap();
        assert_eq!(skips.undo("C:\\b.exe"), Ok(()));
        assert_eq!(made.state(), "off\nC:\\old.exe\n");
    }

    #[test]
    fn an_app_that_was_on_the_list_before_can_go_back_too() {
        let made = Made::new("woken", "off\nC:\\old.exe\n");
        let skips = made.skips();
        assert_eq!(skips.add("C:\\old.exe", &skips.look().unwrap()), Ok(None));
        assert_eq!((made.state().as_str(), skips.is_ours("C:\\OLD.exe")), ("on\nC:\\old.exe\n", true));
        // Another one needs it by now, so it can't simply be switched off.
        fs::write(made.0.join("state.txt"), "on\nC:\\old.exe\nC:\\new.exe\n").unwrap();
        assert_eq!(skips.undo("C:\\old.exe"), Err(STILL_NEEDED));
        assert_eq!(made.state(), "on\nC:\\old.exe\nC:\\new.exe\n");
        fs::write(made.0.join("state.txt"), "on\nC:\\old.exe\n").unwrap();
        assert_eq!(skips.undo("C:\\old.exe"), Ok(()));
        assert_eq!((made.state().as_str(), skips.is_ours("C:\\old.exe")), ("off\nC:\\old.exe\n", false));
    }

    #[test]
    fn all_of_them_go_back_at_once_and_only_those() {
        let made = Made::new("all", "off\nC:\\old.exe\n");
        let skips = made.skips();
        for path in ["C:\\b.exe", "C:\\c.exe"] {
            assert_eq!(skips.add(path, &skips.look().unwrap()), Ok(None));
        }
        assert_eq!(made.skips().list(), ["C:\\b.exe", "C:\\c.exe"]);
        assert_eq!(skips.undo_all(), (vec![], None));
        assert_eq!(made.state(), "off\nC:\\old.exe\n");
        assert_eq!(made.skips().undo_all(), (vec![], None), "nothing is left to do");
        // What the person added stays, and one that the VPN keeps is told.
        fs::write(made.0.join("state.txt"), "on\nC:\\mine.exe\n").unwrap();
        assert_eq!(skips.add("C:\\b.exe", &skips.look().unwrap()), Ok(None));
        fs::write(made.0.join("mood.txt"), "stuck").unwrap();
        assert_eq!(skips.undo_all(), (vec!["C:\\b.exe".into()], Some(NOT_TAKEN)));
        fs::write(made.0.join("mood.txt"), "").unwrap();
        assert_eq!(skips.undo_all().0.len(), 0);
        assert_eq!(made.state(), "on\nC:\\mine.exe\n");
        assert_eq!((short("C:\\a b\\My.Game.exe"), short("x")), ("My.Game", "x"));
    }

    #[test]
    fn a_tool_that_fails_is_never_a_success() {
        // It says yes but does nothing, refuses to turn it on, refuses everything, or is silent.
        for (mood, wanted) in [("lies", NOT_TAKEN), ("no set", NOT_TAKEN), ("no", NOT_TAKEN), ("mute", SILENT)] {
            let made = Made::new(&format!("mood-{}", mood.replace(' ', "-")), "off\n");
            let skips = made.skips();
            fs::write(made.0.join("mood.txt"), mood).unwrap();
            assert_eq!(skips.add("C:\\b.exe", &Split::default()), Err(wanted), "{mood}");
            assert_eq!(made.state(), "off\n", "{mood}");
            assert!(!skips.is_ours("C:\\b.exe"), "{mood}");
        }
        // If it can't be taken back either, the words say so and Alefwall still remembers.
        let made = Made::new("stuck", "off\n");
        let skips = made.skips();
        fs::write(made.0.join("mood.txt"), "stuck").unwrap();
        assert_eq!(skips.add("C:\\b.exe", &Split::default()), Err(UNCERTAIN));
        assert!(skips.is_ours("C:\\b.exe"));
        assert_eq!(skips.undo("C:\\b.exe"), Err(NOT_TAKEN));
        assert!(skips.is_ours("C:\\b.exe"));
    }

    #[test]
    fn nothing_happens_if_the_vpn_was_changed_meanwhile() {
        let made = Made::new("meanwhile", "off\nC:\\new.exe\n");
        let skips = made.skips();
        let now = skips.add("C:\\b.exe", &Split::default()).unwrap().expect("the new state");
        assert_eq!((now.on, now.apps.len(), made.changes().len()), (false, 1, 0));
        assert!(!skips.is_ours("C:\\b.exe"));
    }

    #[test]
    fn without_a_way_back_nothing_is_changed() {
        let made = Made::new("no-way-back", "off\n");
        let skips = Skips { file: None, ..made.skips() };
        assert_eq!(skips.add("C:\\b.exe", &Split::default()), Err(NOT_SAVED));
        assert!(made.changes().is_empty());
        assert_eq!(Skips { pretend: None, ..skips }.look(), Err(NOT_ITS_OWN), "and a test never finds the real tool");
    }

    #[test]
    fn only_a_plain_path_is_passed_on() {
        assert!(is_plain(&format!("C:\\Games\\{GAME}")) && is_plain("z:\\a.exe"));
        for path in ["", "a.exe", "C:a.exe", "C:\\", "--help", "\\\\pc\\share\\a.exe", "\\\\?\\C:\\a.exe", "C:\\a\\..\\b.exe", "C:\\a\".exe", "C:\\a\n.exe", "C:/a.exe", "C:\\*.exe"] {
            assert!(!is_plain(path), "{path}");
        }
    }

    #[test]
    fn some_programs_can_never_skip_it() {
        let app = |key: &str, path: &str| App { key: key.into(), path: path.into(), route: Route::Through, signature: Signature::Valid("Maker".into()), ..crate::sample::first().apps[0].clone() };
        let of = |path: &str| never(&app(&path.to_lowercase(), path));
        assert_eq!(of("C:\\Games\\a.exe"), "");
        let windows = alefwall_watch::apps::windows_folder();
        let own = std::env::current_exe().unwrap().with_file_name("alefwall.exe");
        for path in [&format!("{windows}\\explorer.exe"), &format!("{windows}\\System32\\curl.exe"), "C:\\Program Files\\WindowsApps\\A_1_x64__b\\a.exe", own.to_str().unwrap(), "", "a.exe"] {
            assert_ne!(of(path), "", "{path}");
        }
        for key in [WINDOWS_ITSELF, SERVICES, LOST, OTHERS] {
            assert_ne!(never(&app(key, "C:\\Games\\a.exe")), "", "{key}");
        }
        assert_ne!(never(&App { route: Route::Itself, ..app("a", "C:\\Games\\a.exe") }), "");
    }

    #[test]
    fn the_question_says_what_else_changes() {
        let app = App { path: "C:\\Games\\a.exe".into(), signature: Signature::Valid("Maker".into()), ..crate::sample::first().apps[0].clone() };
        let split = |on, apps: &[&str]| Split { on, apps: apps.iter().map(|app| app.to_string()).collect() };
        let of = |on, apps: &[&str]| question(&app, &split(on, apps));
        assert!(of(true, &[]).contains("All your other apps keep using the VPN.") && !of(true, &[]).contains("turns it on"));
        assert!(of(false, &["c:\\games\\A.exe"]).contains("All your other apps") && of(false, &[]).contains("turns it on"));
        assert!(of(true, &["C:\\b.exe"]).contains("Nothing changes for your other apps."));
        assert!(of(false, &["C:\\b.exe"]).contains("One other app") && of(false, &["C:\\b.exe", "C:\\c.exe"]).contains("2 other apps"));
        for text in [of(true, &[]), of(false, &["C:\\b.exe"]), of(false, &[])] {
            assert!(text.starts_with("Its servers will see your real IP address.") && text.contains("Restart the app afterwards.") && text.contains("anti-cheat"), "{text}");
            assert!(!text.contains("Nobody can say") && !text.contains("update"));
        }
        let loose = App { path: "C:\\Users\\a\\app-1.0.2\\a.exe".into(), signature: Signature::None, ..app.clone() };
        let text = question(&loose, &split(true, &[]));
        assert!(text.contains("Nobody can say who made this app.") && text.contains("After an update"));
    }

    /// The service has no part in this, and the window has one place that starts the tool.
    #[test]
    fn only_the_window_can_do_it() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut found = Vec::new();
        let mut folders = vec![root.join("..")];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                } else if fs::read_to_string(&path).is_ok_and(|text| text.contains("\"split-tunnel\", \"app\"") || text.contains("\"split-tunnel\", \"set\"")) {
                    found.push(path.file_name().unwrap().to_string_lossy().into_owned());
                }
            }
        }
        assert_eq!(found, ["skip.rs"]);
        let code = include_str!("skip.rs").split("\nmod tests {").next().unwrap();
        assert_eq!(code.matches("Command::new").count(), 1);
    }
}

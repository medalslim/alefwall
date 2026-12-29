//! The icon near the clock. It shows what the services said last, opens the window, and can
//! pause and resume. It decides nothing, and closing it changes nothing: the services go on.
#![cfg_attr(not(test), windows_subsystem = "windows")]

use std::{
    cell::RefCell,
    env,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::Duration,
};

use alefwall_core::{GUARD_NAME, PROGRAM_FILE, SERVICE_NAME};
use alefwall_guard::{ask::let_windows_ask, link as guard_link, wire::{Order, Reply, Status}};
use alefwall_service::{
    link::{self, Link},
    who::Team,
};
use windows::{
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM},
        Globalization::{GetTimeFormatEx, TIME_NOSECONDS},
        System::{
            LibraryLoader::GetModuleHandleW,
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
            Threading::CreateMutexW,
        },
        UI::{
            HiDpi::{GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi},
            Input::Ime::ImmDisableIME,
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETFOCUS, NIM_SETVERSION, NIN_SELECT,
                NOTIFY_ICON_MESSAGE, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW,
                FindWindowW, GetMessageW, GetSystemMetrics, HICON, IMAGE_ICON, KillTimer, LR_DEFAULTCOLOR, LoadImageW, MF_BYCOMMAND, MF_GRAYED,
                MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SM_CXSMICON,
                SM_MENUDROPALIGNMENT, SetForegroundWindow, SetMenuDefaultItem, SetMenuItemBitmaps, SetTimer, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD,
                TPM_RIGHTALIGN, TPM_RIGHTBUTTON, TPMPARAMS, TrackPopupMenuEx, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_DISPLAYCHANGE,
                WM_DPICHANGED, WM_ENDSESSION, WM_NULL, WM_SETTINGCHANGE, WM_THEMECHANGED, WM_TIMER, WM_USER, WNDCLASSW, WS_EX_TOOLWINDOW,
                WS_OVERLAPPED,
            },
        },
    },
    core::{HSTRING, PCWSTR, w},
};

use alefwall_tray::{
    WINDOW, close, file,
    guarding::{Button, Guarding, Light},
    mullvad::Mullvad,
    vpn::{self, Memory, Vpn},
    start,
};
use alefwall_watch::vpn::{Found, Looker};

mod glyph;
mod seen;
use glyph::Glyph;
use seen::{Now, Seen, vpn_words};

/// Seconds between two questions to the service.
const EVERY: Duration = Duration::from_secs(10);
const CLICKED: u32 = WM_APP + 1;
const CHANGED: u32 = WM_APP + 2;
/// Tries again when there is no taskbar yet.
const AGAIN: usize = 1;
const NIN_KEYSELECT: u32 = WM_USER + 1;
const ICON: u32 = 1;

const OPEN: usize = 1;
const HIDE: usize = 2;
/// Turn on, pause or resume.
const CHANGE: usize = 3;
const OFF: usize = 4;

/// Our programs at the pipes of the two services. Not every copy has a guard.
#[derive(Clone)]
struct Teams {
    watch: Team,
    guard: Option<Team>,
}

struct Tray {
    folder: PathBuf,
    taskbar_made: u32,
    now: Now,
    /// The size, whether the taskbar is light, and the state.
    drawn: Option<(i32, bool, Light)>,
    icon: HICON,
    shown: bool,
    news: Receiver<Now>,
    /// Asks the services again, and tells the guard something first.
    ask_now: Sender<Option<Order>>,
}

thread_local! {
    // Never held while Windows may call back, such as during the menu.
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

fn with<T>(work: impl FnOnce(&mut Tray) -> T) -> Option<T> {
    TRAY.with(|tray| tray.try_borrow_mut().ok()?.as_mut().map(work))
}

impl Tray {
    fn data(&self, window: HWND) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window,
            uID: ICON,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: CLICKED,
            hIcon: self.icon,
            ..Default::default()
        };
        for (to, from) in data.szTip.iter_mut().take(127).zip(self.now.tip().encode_utf16()) {
            *to = from;
        }
        data
    }

    /// The right icon for this taskbar, and the words.
    fn draw(&mut self, window: HWND) {
        let look = (icon_size(), light_taskbar(), self.now.light());
        if self.drawn != Some(look) {
            let (size, light, state) = look;
            let first = match state {
                Light::Off => 11,
                Light::Problem => 12,
                Light::On => 15,
                Light::Paused => 16,
            };
            let number: usize = first + 2 * usize::from(light);
            // SAFETY: the icons are part of this program, by number.
            let icon = unsafe { LoadImageW(Some(this()), PCWSTR(number as *const u16), IMAGE_ICON, size, size, LR_DEFAULTCOLOR) };
            if let Ok(icon) = icon {
                let old = std::mem::replace(&mut self.icon, HICON(icon.0));
                self.drawn = Some(look);
                self.tell(window);
                // SAFETY: ours, and no longer used.
                let _ = unsafe { DestroyIcon(old) };
                return;
            }
        }
        self.tell(window);
    }

    fn tell(&mut self, window: HWND) {
        self.shown = self.shown && notify(NIM_MODIFY, &self.data(window));
        if !self.shown {
            // Windows says its first words to screen readers for as long as it is there.
            let mut data = NOTIFYICONDATAW { szTip: [0; 128], ..self.data(window) };
            data.szTip.iter_mut().zip("Alefwall".encode_utf16()).for_each(|(to, from)| *to = from);
            self.shown = notify(NIM_ADD, &data);
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            // SAFETY: timers of our own window.
            unsafe {
                if self.shown {
                    notify(NIM_SETVERSION, &data);
                    notify(NIM_MODIFY, &self.data(window));
                    let _ = KillTimer(Some(window), AGAIN);
                } else {
                    SetTimer(Some(window), AGAIN, 3_000, None);
                }
            }
        }
    }
}

fn notify(what: NOTIFY_ICON_MESSAGE, data: &NOTIFYICONDATAW) -> bool {
    // SAFETY: a full structure with its size.
    unsafe { Shell_NotifyIconW(what, data) }.as_bool()
}

fn this() -> HINSTANCE {
    // SAFETY: this program itself.
    unsafe { GetModuleHandleW(None) }.map(Into::into).unwrap_or_default()
}

/// As large as the screen with the taskbar wants it.
fn icon_size() -> i32 {
    #[cfg(feature = "trial")]
    if let Some(dpi) = pretend("ALEFWALL_TRIAL_DPI") {
        // SAFETY: a plain question.
        return unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) };
    }
    // SAFETY: plain questions.
    unsafe {
        let taskbar = FindWindowW(w!("Shell_TrayWnd"), None).ok().filter(|window| !window.is_invalid());
        let dpi = taskbar.map(|window| GetDpiForWindow(window)).filter(|&dpi| dpi > 0).unwrap_or_else(|| GetDpiForSystem());
        GetSystemMetricsForDpi(SM_CXSMICON, dpi).clamp(16, 256)
    }
}

fn light_taskbar() -> bool {
    #[cfg(feature = "trial")]
    if let Some(light) = pretend("ALEFWALL_TRIAL_LIGHT") {
        return light != 0;
    }
    let (mut light, mut length) = (0u32, 4);
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    // SAFETY: the number is as long as stated. It stays 0 if there is no answer.
    let _ = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, w!("SystemUsesLightTheme"), RRF_RT_REG_DWORD, None, Some((&raw mut light).cast()), Some(&mut length)) };
    light != 0
}

/// The time now, as this person writes it.
fn clock() -> String {
    let mut text = [0u16; 40];
    // SAFETY: the buffer is as long as stated.
    let length = unsafe { GetTimeFormatEx(None, TIME_NOSECONDS, None, None, Some(&mut text)) };
    String::from_utf16_lossy(&text[..(length as usize).saturating_sub(1)])
}

const FIRST: Now = Now { seen: Seen::Nothing, guarding: Guarding::None, vpn: Vpn::Unknown };

/// Asks the services again and again, on a thread of its own, so a slow answer never holds the menu.
fn ask(teams: Teams, window: usize, say: Sender<Now>, asked: Receiver<Option<Order>>, again: Sender<Option<Order>>) {
    let (changes, asking) = (again.clone(), Arc::new(AtomicBool::new(false)));
    alefwall_watch::vpn::on_change(move || _ = changes.send(None));
    let team = teams.watch;
    let mut guard: Option<guard_link::Link> = None;
    let (mut link, mut last, mut before): (Option<Link>, _, _) = (None, None, FIRST);
    let (mullvad, mut looker, mut found) = (Mullvad::new(|| false), Looker::default(), Found::default());
    let mut memory = Memory::open(&if cfg!(feature = "trial") { team.folder.clone() } else { alefwall_tray::folder() });
    loop {
        // Mullvad's tool costs more to ask, so only when a VPN's card came or went.
        let new = looker.look();
        let changed = new != found;
        if changed {
            found = new;
            mullvad.something_changed();
        }
        let vpn = vpn::judge(&found, &mullvad.newest(), memory.seen);
        memory.note(vpn);
        let mut answer = link.take().map_or(Err(link::Trouble::Away), |mut open| open.status().inspect(|_| link = Some(open)));
        if answer.is_err() {
            // It may only have been started anew.
            answer = Link::open(&team).and_then(|mut open| open.status().inspect(|_| link = Some(open)));
        }
        if answer.is_ok() {
            last = Some(clock());
        }
        let guarding = teams.guard.as_ref().filter(|team| !team.guarded || link::installed(GUARD_NAME)).map_or(Guarding::None, |team| {
            // Once more, because it may only have been started anew.
            let mut ask = || guard.take().map_or_else(|| guard_link::Link::open(team), Ok).and_then(|mut open| open.status().inspect(|_| guard = Some(open)));
            // The menu shows no seconds, and shouldn't be drawn anew for each of them.
            Guarding::from(ask().or_else(|_| ask()).map(|status| Status { unconfirmed: status.unconfirmed.map(|_| 60), ..status }), || link::runs(GUARD_NAME))
        });
        let seen = Seen::from(answer, !team.guarded || link::installed(SERVICE_NAME), last.clone());
        let now = Now { seen, guarding, vpn };
        if now != before {
            before = now.clone();
            let _ = say.send(now);
            // SAFETY: a plain message to our own window.
            let _ = unsafe { PostMessageW(Some(HWND(window as *mut _)), CHANGED, WPARAM(0), LPARAM(0)) };
        }
        // The tool answers a little later than it is asked.
        let unconfirmed = matches!(before.guarding, Guarding::Said(status) if status.unconfirmed.is_some());
        let next = if changed || unconfirmed || matches!(before.vpn, Vpn::Unknown | Vpn::Connecting) { EVERY / 5 } else { EVERY };
        let first = match asked.recv_timeout(next) {
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => None,
            Ok(order) => order,
        };
        // Several clicks are one question. Whether an order was followed shows in the answer.
        for order in first.into_iter().chain(asked.try_iter().flatten()) {
            // A second click would take the place of what Windows is just asking about.
            let asks = matches!(order, Order::Propose(_)) || matches!(before.guarding, Guarding::Said(status) if status.always_asks);
            if asks && asking.load(Ordering::Relaxed) {
                continue;
            }
            let Some(Ok(Reply::Number { number, .. })) = guard.as_mut().map(|guard| guard.ask(&order)) else { continue };
            let Some(team) = teams.guard.clone().filter(|_| !asking.swap(true, Ordering::Relaxed)) else { continue };
            // On a thread of its own, because the person may take their time.
            let (theirs, again) = (asking.clone(), again.clone());
            let ask = move || {
                let_windows_ask(&team, number);
                theirs.store(false, Ordering::Relaxed);
                let _ = again.send(None);
            };
            if thread::Builder::new().name("windows asks".into()).spawn(ask).is_err() {
                asking.store(false, Ordering::Relaxed);
            }
        }
    }
}

fn open_window(folder: &Path) {
    let program = folder.join(PROGRAM_FILE);
    if cfg!(feature = "trial") {
        let _ = std::fs::write(folder.join("opened.txt"), "");
    } else {
        // An open window comes to the front, and the second start ends.
        let _ = Command::new(program).current_dir(folder).spawn();
    }
}

fn menu(window: HWND, at: POINT) {
    let Some((folder, now)) = with(|tray| {
        let _ = tray.ask_now.send(None);
        (tray.folder.clone(), tray.now.clone())
    }) else {
        return;
    };
    let state = now.state();
    let words = vpn_words(now.vpn).map_or(state.into(), |vpn| format!("{state}\t{vpn}"));
    let button = now.guarding.button();
    let change = match button {
        Some(Button::Pause) => Glyph::Pause,
        Some(Button::Resume | Button::Keep) => Glyph::Resume,
        _ => Glyph::Power,
    };
    let off = now.guarding.off();
    let pictures = [(OPEN, Glyph::Open), (CHANGE, change), (OFF, Glyph::Power), (HIDE, Glyph::Hide)].map(|(line, glyph)| (line, glyph.draw(icon_size())));
    // SAFETY: the menu is ours, and is destroyed here whatever happens.
    let chosen = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, &HSTRING::from(words));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, OPEN, w!("&Open Alefwall"));
        if let Some(button) = button {
            let _ = AppendMenuW(menu, MF_STRING, CHANGE, &HSTRING::from(format!("&{}", button.words())));
        } else if let Some(wait) = now.guarding.wait() {
            let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, &HSTRING::from(wait));
        }
        // Never more than four lines. Settings can hide the icon at any time.
        let _ = if off.is_some() { AppendMenuW(menu, MF_STRING, OFF, w!("&Turn off")) } else { AppendMenuW(menu, MF_STRING, HIDE, w!("&Hide icon")) };
        for (line, picture) in &pictures {
            let _ = SetMenuItemBitmaps(menu, *line as u32, MF_BYCOMMAND, picture.as_ref().map(|picture| picture.0), None);
        }
        let _ = SetMenuDefaultItem(menu, OPEN as u32, 0);
        // Without this the menu would stay when the person clicks elsewhere.
        let _ = SetForegroundWindow(window);
        let side = if GetSystemMetrics(SM_MENUDROPALIGNMENT) != 0 { TPM_RIGHTALIGN } else { TPM_LEFTALIGN };
        // Windows keeps it on the screen. It should not cover the icon either.
        let mut around = TPMPARAMS { cbSize: size_of::<TPMPARAMS>() as u32, ..Default::default() };
        let icon = NOTIFYICONIDENTIFIER { cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: window, uID: ICON, ..Default::default() };
        let known = Shell_NotifyIconGetRect(&icon).map(|place| around.rcExclude = place).is_ok();
        let how = side | TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY;
        let chosen = TrackPopupMenuEx(menu, how.0, at.x, at.y, window, known.then_some(&raw const around));
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        chosen.0 as usize
    };
    match chosen {
        OPEN => open_window(&folder),
        CHANGE => {
            with(|tray| tray.ask_now.send(button.map(|button| button.order())));
            // There it asks whether everything still works.
            if button == Some(Button::TurnOn) {
                open_window(&folder);
            }
        }
        OFF => _ = with(|tray| tray.ask_now.send(off)),
        // SAFETY: our own window, on its own thread.
        HIDE => _ = unsafe { DestroyWindow(window) },
        // Back to where the keyboard was.
        _ => _ = with(|tray| notify(NIM_SETFOCUS, &tray.data(window))),
    }
}

unsafe extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        CLICKED => match l.0 as u32 & 0xffff {
            WM_CONTEXTMENU => menu(window, POINT { x: i32::from(w.0 as u16 as i16), y: i32::from((w.0 >> 16) as u16 as i16) }),
            NIN_SELECT | NIN_KEYSELECT => {
                if let Some(folder) = with(|tray| tray.folder.clone()) {
                    open_window(&folder);
                }
            }
            _ => {}
        },
        CHANGED => {
            with(|tray| {
                if let Some(now) = tray.news.try_iter().last() {
                    tray.now = now;
                    tray.draw(window);
                }
            });
        }
        WM_TIMER | WM_SETTINGCHANGE | WM_DPICHANGED | WM_DISPLAYCHANGE | WM_THEMECHANGED => _ = with(|tray| tray.draw(window)),
        WM_CLOSE => _ = unsafe { DestroyWindow(window) },
        WM_ENDSESSION if w.0 != 0 => _ = unsafe { DestroyWindow(window) },
        WM_DESTROY => {
            with(|tray| notify(NIM_DELETE, &tray.data(window)));
            unsafe { PostQuitMessage(0) };
        }
        // Explorer was started anew, and has forgotten all icons.
        _ if with(|tray| tray.taskbar_made == message) == Some(true) => {
            with(|tray| {
                tray.shown = false;
                tray.draw(window);
            });
        }
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    LRESULT(0)
}

fn run(teams: Teams, once: &str) -> windows::core::Result<()> {
    // SAFETY: plain calls; everything they are given stays there, and the mutex is kept until the end.
    unsafe {
        let _only = CreateMutexW(None, false, &HSTRING::from(once))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Ok(());
        }
        // Nobody types here, and Windows' help for typing takes 3 MB from the first menu on.
        let _ = ImmDisableIME(u32::MAX);
        let class = WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: this(), lpszClassName: WINDOW, ..Default::default() };
        RegisterClassW(&class);
        // Never shown. Windows sends news about the taskbar only to windows like this one.
        let window = CreateWindowExW(WS_EX_TOOLWINDOW, WINDOW, w!("Alefwall"), WS_OVERLAPPED, 0, 0, 0, 0, None, None, Some(this()), None)?;
        let ((say, news), (ask_now, asked)) = (mpsc::channel(), mpsc::channel());
        let again = ask_now.clone();
        let tray = Tray {
            folder: teams.watch.folder.clone(),
            taskbar_made: RegisterWindowMessageW(w!("TaskbarCreated")),
            now: FIRST,
            drawn: None,
            icon: HICON::default(),
            shown: false,
            news,
            ask_now,
        };
        TRAY.with(|place| *place.borrow_mut() = Some(tray));
        with(|tray| tray.draw(window));
        let number = window.0 as usize;
        let _ = thread::Builder::new().name("ask".into()).stack_size(256 * 1024).spawn(move || ask(teams, number, say, asked, again));
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
    }
    Ok(())
}

/// Another screen or taskbar, for test pictures.
#[cfg(feature = "trial")]
fn pretend(name: &str) -> Option<u32> {
    env::var(name).ok()?.parse().ok()
}

/// Test builds only run on a desktop that nobody sees.
#[cfg(feature = "trial")]
fn nobody_sees_this() -> bool {
    use windows::Win32::{
        Foundation::HANDLE,
        System::{
            StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_NAME},
            Threading::GetCurrentThreadId,
        },
    };
    let mut name = [0u16; 64];
    // SAFETY: the buffer is as long as stated.
    let asked = unsafe {
        let desktop = GetThreadDesktop(GetCurrentThreadId());
        desktop.and_then(|desktop| GetUserObjectInformationW(HANDLE(desktop.0), UOI_NAME, Some(name.as_mut_ptr().cast()), 128, None))
    };
    asked.is_ok() && String::from_utf16_lossy(&name).starts_with("Alefwall")
}

fn main() {
    #[cfg(feature = "trial")]
    let (teams, once) = {
        let practice = env::var("ALEFWALL_TRIAL_SERVICE").unwrap_or_default();
        let Some((folder, pipe)) = practice.split_once('|').filter(|_| nobody_sees_this()) else { return };
        let team = |pipe: &str| Team::practice(folder.into(), format!(r"\\.\pipe\{pipe}"));
        let guard = env::var("ALEFWALL_TRIAL_GUARD").ok().map(|pipe| team(&pipe));
        (Teams { watch: team(pipe), guard }, format!(r"Local\{pipe}-tray"))
    };
    #[cfg(not(feature = "trial"))]
    let (teams, once) = {
        let Some(watch) = Team::here() else { return };
        (Teams { watch, guard: guard_link::team() }, r"Local\Alefwall-tray")
    };
    let Some(mine) = file(&teams.watch.folder) else { return };
    match env::args().nth(1).as_deref() {
        // For the scripts that add and remove Alefwall.
        Some("--quit") => {
            close(&mine);
            if env::args().any(|word| word == "--for-good") {
                start::set(&mine, false);
            }
        }
        Some("--first-time") => {
            start::set(&mine, true);
            let _ = run(teams, &once);
        }
        _ => _ = run(teams, &once),
    }
}

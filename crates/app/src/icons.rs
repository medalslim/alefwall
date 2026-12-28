//! Reads a program's own icon from its file on disk. The file is only read as
//! data: nothing is started, and no running program is looked at.
//!
//! A second copy of Alefwall without a window does the reading and then ends, so a broken
//! icon can't harm the window.

use std::{
    collections::VecDeque,
    env,
    fs,
    io::{Read, Write},
    os::windows::{ffi::OsStrExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{Sender, channel},
    thread,
    time::Duration,
};

use crate::safety::contained;
use alefwall_core::exact::{is_exact, open_as};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use windows::Win32::{
    Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, GetDIBits, HBITMAP, HDC,
    },
    System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW},
    UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW},
};

pub type Pixels = SharedPixelBuffer<Rgba8Pixel>;

/// Icons kept in memory, for the list and the details panel together.
const MOST_ICONS: usize = 128;

/// The icons read so far. When full, the oldest one makes room.
/// `None` means "asked for": still being read, or the program has no icon.
#[derive(Default)]
pub struct Cache(VecDeque<(String, u32, Option<Image>)>);

impl Cache {
    /// The icon, and whether it still has to be asked for.
    pub fn get(&mut self, app: &str, size: u32) -> (Option<Image>, bool) {
        if let Some((.., icon)) = self.0.iter().find(|(a, s, _)| a == app && *s == size) {
            return (icon.clone(), false);
        }
        if self.0.len() == MOST_ICONS {
            self.0.pop_front();
        }
        self.0.push_back((app.into(), size, None));
        (None, true)
    }

    pub fn store(&mut self, app: &str, size: u32, icon: Image) {
        // An icon that was dropped while it was being read is not needed.
        if let Some(entry) = self.0.iter_mut().find(|(a, s, _)| a == app && *s == size) {
            entry.2 = Some(icon);
        }
    }
}

/// Reads icons on its own thread, so a slow disk never freezes the window.
/// The thread ends when the returned sender is dropped.
pub fn reader(done: impl Fn(String, u32, Pixels) + Send + 'static) -> Sender<(String, u32)> {
    let (ask, asked) = channel::<(String, u32)>();
    thread::spawn(move || {
        while let Ok(first) = asked.recv() {
            // Those asked for together are read together.
            let mut icons = vec![first];
            while icons.len() < MOST_ICONS && let Ok(more) = asked.recv_timeout(Duration::from_millis(20)) {
                icons.push(more);
            }
            let icons: Vec<_> = icons.into_iter().filter_map(|(app, size)| Some((path_of(&app)?, app, size))).collect();
            contained(|| have_read(&icons, &done));
        }
    });
    ask
}

/// Starts the copy that only reads icons.
pub const READ_ICONS: &str = "--read-icons";
/// The longest wait for one icon.
const PATIENCE: Duration = Duration::from_secs(20);
const LARGEST: u32 = 256;

/// What the copy does: a size and a path on each line in, and for each a 1 and the pixels out,
/// or a 0 if there is no icon.
pub fn read_for_window() {
    let mut lines = String::new();
    let _ = std::io::stdin().take(1024 * 1024).read_to_string(&mut lines);
    let mut out = std::io::stdout();
    for line in lines.lines() {
        let asked = line.split_once('\t').and_then(|(size, path)| Some((size.parse().ok().filter(|size| (1..=LARGEST).contains(size))?, path)));
        let mut answer = vec![0];
        if let Some(pixels) = asked.and_then(|(size, path)| load(Path::new(path), size)) {
            answer[0] = 1;
            answer.extend(pixels.as_bytes());
        }
        // The window is gone, so nobody needs the rest.
        if out.write_all(&answer).and_then(|()| out.flush()).is_err() {
            return;
        }
    }
}

/// Has the icons read, and hands over each as soon as it is there.
fn have_read(icons: &[(PathBuf, String, u32)], done: &impl Fn(String, u32, Pixels)) {
    if icons.is_empty() {
        return;
    }
    let copy = env::current_exe().and_then(|program| {
        Command::new(program)
            .arg(READ_ICONS)
            .creation_flags(CREATE_NO_WINDOW.0 | BELOW_NORMAL_PRIORITY_CLASS.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
    });
    let Ok(mut copy) = copy else { return };
    let lines: String = icons.iter().map(|(path, _, size)| format!("{size}\t{}\n", path.to_string_lossy())).collect();
    if let Some(mut to) = copy.stdin.take() {
        let _ = to.write_all(lines.as_bytes());
    }
    let (tell, told) = channel();
    let sizes: Vec<_> = icons.iter().map(|(_, _, size)| *size).collect();
    if let Some(mut from) = copy.stdout.take() {
        thread::spawn(move || sizes.into_iter().map_while(|size| read_answer(&mut from, size)).all(|icon| tell.send(icon).is_ok()));
    }
    for (_, app, size) in icons {
        match told.recv_timeout(PATIENCE) {
            Ok(Some(pixels)) => done(app.clone(), *size, pixels),
            Ok(None) => {}
            Err(_) => break,
        }
    }
    // It has ended by itself, or it hangs.
    let _ = copy.kill();
    let _ = copy.wait();
}

/// One answer, of exactly the size that was asked for. None once there are no more.
fn read_answer(mut from: impl Read, size: u32) -> Option<Option<Pixels>> {
    let mut there = [0];
    from.read_exact(&mut there).ok()?;
    if there[0] != 1 {
        return Some(None);
    }
    let mut pixels = Pixels::new(size, size);
    from.read_exact(pixels.make_mut_bytes()).ok()?;
    Some(Some(pixels))
}

/// The program file of an app. A real one is known by its path, a sample by its name. Files
/// of games are left alone, and so are paths that could lead to another file.
fn path_of(app: &str) -> Option<PathBuf> {
    let path = if app.contains('\\') { PathBuf::from(app) } else { usual_path(app)? };
    (!crate::live::hands_off(&path) && is_exact(&path)).then_some(path)
}

fn folder(variable: &str) -> Option<PathBuf> {
    env::var_os(variable).map(PathBuf::from)
}

/// The usual install place of the few programs shown as samples.
fn usual_path(app: &str) -> Option<PathBuf> {
    let candidates: Vec<PathBuf> = match app {
        "Steam" => vec![folder("ProgramFiles(x86)")?.join("Steam/steam.exe")],
        "Chrome" => vec![folder("ProgramFiles")?.join("Google/Chrome/Application/chrome.exe")],
        "Mullvad VPN" => vec![folder("ProgramFiles")?.join("Mullvad VPN/Mullvad VPN.exe")],
        "Discord" => newest_discord().into_iter().collect(),
        "OneDrive" => vec![
            folder("ProgramFiles")?.join("Microsoft OneDrive/OneDrive.exe"),
            folder("LOCALAPPDATA")?.join("Microsoft/OneDrive/OneDrive.exe"),
        ],
        "Windows Update" => {
            vec![folder("SystemRoot")?.join("ImmersiveControlPanel/SystemSettings.exe")]
        }
        _ => vec![],
    };
    candidates.into_iter().map(|path| path.iter().collect()).find(|path: &PathBuf| path.is_file())
}

/// Discord keeps each version in its own `app-…` folder.
fn newest_discord() -> Option<PathBuf> {
    fs::read_dir(folder("LOCALAPPDATA")?.join("Discord"))
        .ok()?
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("app-"))
        .map(|entry| entry.path().join("Discord.exe"))
        .filter(|path| path.is_file())
        .max_by_key(|path| path.metadata().and_then(|m| m.modified()).ok())
}

/// The icon in colour at exactly `size` pixels, or `None` if there is none.
fn load(path: &Path, size: u32) -> Option<Pixels> {
    if crate::live::hands_off(path) {
        return None;
    }
    let mut name = [0u16; 260];
    let wide: Vec<u16> = open_as(path)?.as_os_str().encode_wide().collect();
    // One place stays 0, which ends the text.
    name.get_mut(..wide.len())
        .filter(|_| wide.len() < 260)?
        .copy_from_slice(&wide);

    let mut icon = [HICON::default()];
    // SAFETY: the buffers outlive the call, and the icon is destroyed below.
    unsafe {
        let found =
            PrivateExtractIconsW(&name, 0, size as i32, size as i32, Some(&mut icon), None, 0);
        if found == 0 || found == u32::MAX || icon[0].is_invalid() {
            return None;
        }
        let pixels = read_pixels(icon[0], size);
        let _ = DestroyIcon(icon[0]);
        pixels
    }
}

unsafe fn read_pixels(icon: HICON, size: u32) -> Option<Pixels> {
    unsafe {
        let mut info = ICONINFO::default();
        GetIconInfo(icon, &mut info).ok()?;
        let screen = CreateCompatibleDC(None);
        let color = bitmap_bytes(screen, info.hbmColor, size);
        let mask = bitmap_bytes(screen, info.hbmMask, size);
        let _ = DeleteDC(screen);
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());

        let (color, mask) = (color?, mask?);
        // Old icons have no transparency of their own and use the mask instead.
        let has_alpha = color.chunks_exact(4).any(|p| p[3] != 0);
        let mut buffer = Pixels::new(size, size);
        for ((out, c), m) in buffer
            .make_mut_slice()
            .iter_mut()
            .zip(color.chunks_exact(4))
            .zip(mask.chunks_exact(4))
        {
            let alpha = if has_alpha {
                c[3]
            } else if m[0] == 0 {
                255
            } else {
                0
            };
            *out = Rgba8Pixel::new(c[2], c[1], c[0], alpha);
        }
        Some(buffer)
    }
}

unsafe fn bitmap_bytes(screen: HDC, bitmap: HBITMAP, size: u32) -> Option<Vec<u8>> {
    if bitmap.is_invalid() {
        return None;
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size as i32,
            biHeight: -(size as i32), // top row first
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bytes = vec![0u8; (size * size * 4) as usize];
    let lines = unsafe {
        GetDIBits(
            screen,
            bitmap,
            0,
            size,
            Some(bytes.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        )
    };
    (lines == size as i32).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_settings_icon_has_the_asked_size() {
        let pixels = load(&path_of("Windows Update").unwrap(), 36).expect("Settings is part of Windows");
        assert_eq!((pixels.width(), pixels.height()), (36, 36));
        assert!(pixels.as_slice().iter().any(|p| p.a == 255));
    }

    /// File Explorer's folder has empty corners. The Settings icon fills its
    /// whole square on Windows Server, so it can't show this everywhere.
    #[test]
    fn explorer_icon_has_colour_and_transparency() {
        let explorer = folder("SystemRoot").unwrap().join("explorer.exe");
        let pixels = load(&explorer, 36).expect("Explorer is part of Windows");
        assert!(pixels.as_slice().iter().any(|p| p.a == 0));
        assert!(pixels.as_slice().iter().any(|p| p.a == 255 && (p.r != p.g || p.g != p.b)));
    }

    #[test]
    fn a_broken_answer_is_no_icon() {
        let mut whole = vec![1];
        whole.extend([7; 2 * 2 * 4]);
        assert_eq!(read_answer(&whole[..], 2).unwrap().unwrap().as_bytes(), [7; 16]);
        assert!(read_answer(&whole[..9], 2).is_none(), "it ended early");
        assert!(read_answer(&[][..], 2).is_none());
        assert_eq!(read_answer(&[0][..], 2).map(|icon| icon.is_none()), Some(true));
    }

    #[test]
    fn games_and_strange_names_are_never_asked_for() {
        for app in ["C:\\Riot Games\\a.exe", "C:\\a\n16\tC:\\b.exe", "Nobody"] {
            assert_eq!(path_of(app), None, "{app}");
        }
    }

    #[test]
    fn cache_asks_once_and_never_grows_past_its_limit() {
        let mut cache = Cache::default();
        assert!(cache.get("Steam", 36).1);
        assert!(!cache.get("Steam", 36).1);
        for size in 1000..2000 {
            cache.get("Steam", size);
        }
        assert_eq!(cache.0.len(), MOST_ICONS);
        // Dropped long ago: storing it now must not add it again.
        cache.store("Steam", 36, Image::default());
        assert_eq!(cache.0.len(), MOST_ICONS);
    }

    #[test]
    fn unknown_and_untouched_programs_have_no_icon() {
        assert!(path_of("setup_helper").is_none());
        assert!(usual_path("League of Legends").is_none());
    }
}

//! Reads a program's own icon from its file on disk. The file is only read as
//! data: nothing is started, and no running program is looked at.

use std::{
    collections::VecDeque,
    env,
    ffi::OsStr,
    fs,
    os::windows::ffi::OsStrExt,
    path::PathBuf,
    sync::mpsc::{Sender, channel},
    thread,
};

use crate::safety::contained;
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use windows::Win32::{
    Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, GetDIBits, HBITMAP, HDC,
    },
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
        for (app, size) in asked {
            if let Some(pixels) = contained(|| load(&app, size)).flatten() {
                done(app, size, pixels);
            }
        }
    });
    ask
}

fn folder(variable: &str) -> Option<PathBuf> {
    env::var_os(variable).map(PathBuf::from)
}

/// The usual install place of the few programs shown as samples.
fn usual_path(app: &str) -> Option<PathBuf> {
    let candidates = match app {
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
    candidates.into_iter().find(|path| path.is_file())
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
fn load(app: &str, size: u32) -> Option<Pixels> {
    // A real app is known by its program file, a sample by its name.
    let path = if app.contains('\\') { PathBuf::from(app) } else { usual_path(app)? };
    if crate::live::hands_off(&path) {
        return None;
    }
    let mut name = [0u16; 260];
    let wide: Vec<u16> = OsStr::new(&path).encode_wide().collect();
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
        let pixels = load("Windows Update", 36).expect("Settings is part of Windows");
        assert_eq!((pixels.width(), pixels.height()), (36, 36));
        assert!(pixels.as_slice().iter().any(|p| p.a == 255));
    }

    /// File Explorer's folder has empty corners. The Settings icon fills its
    /// whole square on Windows Server, so it can't show this everywhere.
    #[test]
    fn explorer_icon_has_colour_and_transparency() {
        let explorer = folder("SystemRoot").unwrap().join("explorer.exe");
        let pixels = load(&explorer.to_string_lossy(), 36).expect("Explorer is part of Windows");
        assert!(pixels.as_slice().iter().any(|p| p.a == 0));
        assert!(pixels.as_slice().iter().any(|p| p.a == 255 && (p.r != p.g || p.g != p.b)));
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
        assert!(load("setup_helper", 36).is_none());
        assert!(usual_path("League of Legends").is_none());
    }
}

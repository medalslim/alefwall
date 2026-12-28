//! The logo in the title bar and on the taskbar, drawn for the exact size Windows wants.

use std::cell::Cell;

use windows::{
    Win32::{
        Foundation::{LPARAM, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::PCWSTR,
};

/// The icon's number in alefwall.rc.
const ICON: PCWSTR = PCWSTR(1 as *const u16);

thread_local! {
    static DONE: Cell<(isize, u32)> = const { Cell::new((0, 0)) };
}

/// Sets both icons, and again when the window has moved to a screen with other scaling.
pub fn keep(window: &slint::Window) {
    let Some(window) = crate::visible::handle(window) else { return };
    // SAFETY: questions about our own window and program file, and two messages to that
    // window. Windows owns shared icons, so there is nothing to free.
    unsafe {
        let now = (window.0 as isize, GetDpiForWindow(window));
        if DONE.replace(now) == now {
            return;
        }
        let Ok(program) = GetModuleHandleW(None) else { return };
        for (kind, side) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
            let side = GetSystemMetricsForDpi(side, now.1);
            let icon = LoadImageW(Some(program.into()), ICON, IMAGE_ICON, side, side, LR_SHARED);
            if let Ok(icon) = icon {
                let (kind, icon) = (WPARAM(kind as usize), LPARAM(icon.0 as isize));
                SendMessageW(window, WM_SETICON, Some(kind), Some(icon));
            }
        }
    }
}

/// How wide the title bar's and the taskbar's icons really are.
#[cfg(feature = "trial")]
pub fn sides(window: &slint::Window) -> Vec<i32> {
    use windows::Win32::Graphics::Gdi::*;
    let Some(window) = crate::visible::handle(window) else { return vec![] };
    let side = |kind: u32| unsafe {
        // SAFETY: a question to our own window; the copies are freed.
        let icon = HICON(SendMessageW(window, WM_GETICON, Some(WPARAM(kind as usize)), None).0 as *mut _);
        let (mut info, mut picture) = (ICONINFO::default(), BITMAP::default());
        if GetIconInfo(icon, &mut info).is_err() {
            return 0;
        }
        let size = size_of::<BITMAP>() as i32;
        GetObjectW(info.hbmMask.into(), size, Some((&raw mut picture).cast()));
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
        picture.bmWidth
    };
    vec![side(ICON_SMALL), side(ICON_BIG)]
}

#[cfg(test)]
mod tests {
    #[test]
    fn icon_has_every_size() {
        let file = include_bytes!("../ui/icon.ico");
        let sides: Vec<_> = (0..usize::from(file[4])).map(|i| file[6 + 16 * i]).collect();
        // 0 stands for 256.
        assert_eq!(sides, [16, 20, 24, 32, 40, 48, 64, 128, 0]);
    }
    /// Windows shows these in each file's details.
    #[test]
    fn every_program_says_its_real_version() {
        let version = env!("CARGO_PKG_VERSION");
        let numbers = format!("{},0", version.replace('.', ","));
        for file in [
            include_str!("../alefwall.rc"),
            include_str!("../../recovery/recovery.rc"),
            include_str!("../../counter/counter.rc"),
            include_str!("../../service/service.rc"),
            include_str!("../../tray/tray.rc"),
            include_str!("../../guard/guard.rc"),
        ] {
            assert_eq!(file.matches(&format!("\"{version}\"")).count(), 2);
            assert_eq!(file.matches(&format!("VERSION {numbers}")).count(), 2);
        }
    }
}

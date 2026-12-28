//! The small line pictures in the menu, from the icon font that comes with Windows 11.

use windows::{
    Win32::{
        Foundation::{COLORREF, RECT},
        Graphics::Gdi::{
            ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS, COLOR_MENUTEXT, CreateCompatibleDC, CreateDIBSection,
            CreateFontW, DEFAULT_CHARSET, DIB_RGB_COLORS, DT_CENTER, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, GdiFlush,
            GetSysColor, HBITMAP, OUT_DEFAULT_PRECIS, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
        },
    },
    core::w,
};

#[derive(Clone, Copy)]
pub enum Glyph {
    Open = 0xE8A7,
    Hide = 0xED1A,
    Pause = 0xE769,
    Resume = 0xE768,
    Power = 0xE7E8,
}

/// One picture, freed when it is no longer needed.
pub struct Picture(pub HBITMAP);

impl Drop for Picture {
    fn drop(&mut self) {
        // SAFETY: ours alone.
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

impl Glyph {
    /// In the menu's own text colour, on nothing.
    pub fn draw(self, size: i32) -> Option<Picture> {
        let head = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let info = BITMAPINFO { bmiHeader: head, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        // SAFETY: everything made here is freed here, and the picture has `size` times `size` pixels.
        unsafe {
            let picture = Picture(CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?);
            let place = CreateCompatibleDC(None);
            let font = CreateFontW(
                -size, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0,
                w!("Segoe Fluent Icons"),
            );
            let before = (SelectObject(place, picture.0.into()), SelectObject(place, font.into()));
            SetBkMode(place, TRANSPARENT);
            SetTextColor(place, COLORREF(0xffffff));
            let mut around = RECT { right: size, bottom: size, ..Default::default() };
            DrawTextW(place, &mut [self as u16], &mut around, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            let _ = GdiFlush();
            // White on black says how solid each pixel is. Windows wants colours already multiplied by that.
            let ink = GetSysColor(COLOR_MENUTEXT);
            for pixel in std::slice::from_raw_parts_mut(bits.cast::<u32>(), (size * size) as usize) {
                let solid = *pixel & 0xff;
                let part = |shift: u32| (ink >> shift & 0xff) * solid / 255;
                *pixel = solid << 24 | part(0) << 16 | part(8) << 8 | part(16);
            }
            SelectObject(place, before.0);
            SelectObject(place, before.1);
            let _ = DeleteObject(font.into());
            let _ = DeleteDC(place);
            Some(picture)
        }
    }
}

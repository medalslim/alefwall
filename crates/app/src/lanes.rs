//! Moves the lights without drawing the window again. A frame only needs one small picture per
//! lane, straight to the window. Everything else is drawn by the
//! window itself, and only when it changed.
//!
//! The window tells where each lane is while it draws it. Between two drawings nothing is
//! copied to a place that isn't on screen exactly like that.

use std::{cell::{Cell, RefCell}, collections::HashMap, time::{Duration, Instant}};

use slint::{ComponentHandle, Weak};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::*,
    UI::{Shell::*, WindowsAndMessaging::WM_PAINT},
};

use crate::{Glass, MainWindow, Theme, Traffic, glass, visible};

/// Where a lane is, in screen pixels of the window: from the left, from the top, how long,
/// and the first and last line of the list it is in.
#[derive(Clone, Copy)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub long: i32,
    pub list: (i32, i32),
}

/// All that can move, cover or remove a lane.
#[derive(Clone, PartialEq)]
struct Look {
    size: (u32, u32),
    scale: f32,
    scrolled: f32,
    seen: f32,
    lively: bool,
    details: i32,
    covered: bool,
    note: bool,
    lists: u32,
}

#[derive(Default)]
struct Lanes {
    window: Weak<MainWindow>,
    /// Goes up when the lights move, and what it was when the window drew them.
    steps: u32,
    shown: u32,
    /// Goes up with each new list of rows.
    lists: u32,
    /// How everything was when it was last drawn, and where the lanes were.
    drawn: Option<Look>,
    /// The next drawing is only there because of `before_drawing` itself.
    echo: bool,
    /// Whether there is light in a lane on the screen: a dark one needs no copies.
    places: HashMap<(usize, bool), (Place, bool)>,
    sheet: Option<Sheet>,
}

thread_local! {
    static LANES: RefCell<Lanes> = RefCell::default();
    static DRAWN_AT: Cell<Option<Instant>> = const { Cell::new(None) };
}

fn look(window: &MainWindow) -> Look {
    let size = window.window().size();
    Look {
        size: (size.width, size.height),
        scale: window.window().scale_factor(),
        scrolled: window.get_scrolled(),
        seen: window.get_list_seen(),
        lively: window.get_lively(),
        details: window.get_open(),
        covered: window.global::<Theme>().get_asking(),
        note: !window.get_toast().is_empty(),
        lists: LANES.with_borrow(|lanes| lanes.lists),
    }
}

/// Called while the window draws a lane.
pub fn place(app: usize, up: bool, place: Place) {
    LANES.with_borrow_mut(|lanes| lanes.places.insert((app, up), (place, true)));
}

/// There may be other rows now, so nothing is copied until they are drawn.
pub fn new_list() {
    LANES.with_borrow_mut(|lanes| lanes.lists += 1);
}

/// Before each drawing: it has to show the lights where they are now, or they would jump
/// back for a moment. This makes the window ask for one drawing more, which has nothing to do.
fn before_drawing() {
    let Some(window) = LANES.with_borrow(|lanes| lanes.window.upgrade()) else { return };
    let now = look(&window);
    let drawn = LANES.with_borrow_mut(|lanes| {
        let same = lanes.drawn.as_ref() == Some(&now);
        let echo = std::mem::take(&mut lanes.echo);
        #[cfg(feature = "trial")]
        crate::trial::cause(format!("{} {}", if !same { "looks" } else if echo { "echo" } else if lanes.shown == lanes.steps { "same step" } else { "other" }, lanes.lists));
        if same && (echo || lanes.shown == lanes.steps) {
            return true;
        }
        lanes.echo = true;
        lanes.places.clear();
        (lanes.drawn, lanes.shown) = (Some(now), lanes.steps);
        false
    });
    if !drawn {
        let glass = window.global::<Glass>();
        glass.set_drawing(glass.get_drawing().wrapping_add(1));
    }
}

/// Fast screens ask for 100 and more drawings a second while a list glides by. Below 60 nobody
/// sees a difference, but each one costs as much as the one before. On a screen with 60, all of
/// them are drawn.
const LEAST: Duration = Duration::from_millis(12);

unsafe extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    if message == WM_PAINT {
        // SAFETY: only asks whether Windows itself wants a part of the window again.
        let damaged = unsafe { GetUpdateRect(window, None, false) }.as_bool();
        if !damaged && DRAWN_AT.get().is_some_and(|then| then.elapsed() < LEAST) {
            #[cfg(feature = "trial")]
            crate::trial::asked_early();
            // The window still wants to be drawn, and asks again at the screen's next picture.
            return LRESULT(0);
        }
        DRAWN_AT.set(Some(Instant::now()));
        #[cfg(feature = "trial")]
        let _part = crate::trial::Part::of("drawing");
        before_drawing();
        // SAFETY: passed on as it came.
        return unsafe { DefSubclassProc(window, message, w, l) };
    }
    // SAFETY: passed on as it came.
    unsafe { DefSubclassProc(window, message, w, l) }
}

/// Shows the lights where they are now.
pub fn step(window: &MainWindow, traffic: &Traffic) {
    #[cfg(feature = "trial")]
    let _part = crate::trial::Part::of("lights");
    let Some(handle) = visible::handle(window.window()) else { return };
    let scale = window.window().scale_factor();
    let now = look(window);
    let ready = LANES.with_borrow_mut(|lanes| {
        if lanes.window.upgrade().is_none() {
            lanes.window = window.as_weak();
            // SAFETY: a window of this thread, and the function stays.
            _ = unsafe { SetWindowSubclass(handle, Some(on_message), 1, 0) };
        }
        lanes.steps = lanes.steps.wrapping_add(1);
        lanes.drawn.as_ref() == Some(&now)
    });
    if !ready {
        window.window().request_redraw();
        return;
    }
    if now.covered {
        return;
    }
    // A note at the bottom lies on top of the rows, with its shadow.
    let foot = if now.note { now.size.1 as i32 - (108.0 * scale) as i32 } else { i32::MAX };
    LANES.with_borrow_mut(|lanes| {
        let Lanes { places, sheet, .. } = lanes;
        let mut copies = Vec::with_capacity(places.len());
        for (&(app, up), (place, lit)) in places.iter_mut() {
            let list = (place.list.0, place.list.1.min(foot));
            if place.y >= list.1 || place.y + glass::lane_height(scale) <= list.0 {
                continue;
            }
            let light = traffic.streams(app, up);
            if !std::mem::replace(lit, light) && !light {
                continue;
            }
            let Some((lane, start)) = traffic.lane(app, up, scale) else { continue };
            let (top, end) = (place.y.max(list.0), (place.y + lane.height()).min(list.1));
            if top < end && place.long > 0 {
                copies.push((lane, start, *place, top, end));
            }
        }
        #[cfg(feature = "trial")]
        crate::trial::lit(copies.len());
        let long = copies.iter().map(|copy| copy.2.long).max().unwrap_or(0);
        let tallest = copies.iter().map(|copy| copy.4 - copy.3).max().unwrap_or(0);
        if long == 0 || !Sheet::fits(sheet, long, tallest) {
            return;
        }
        let sheet = sheet.as_mut().expect("just made");
        // SAFETY: only for as long as this frame takes, and given back.
        let to = unsafe { GetDC(Some(handle)) };
        let mut line = 0;
        for (lane, start, place, top, end) in &copies {
            if line + end - top > sheet.size.1 {
                // The lanes so far have to be copied before others take their place.
                // SAFETY: plain call.
                _ = unsafe { GdiFlush() };
                line = 0;
            }
            for y in *top..*end {
                lane.line((y - place.y) as usize, *start, sheet.line(line + y - top, place.long as usize));
            }
            // SAFETY: both are there, and the sheet has these lines.
            _ = unsafe { BitBlt(to, place.x, *top, place.long, end - top, Some(sheet.dc), 0, line, SRCCOPY) };
            line += end - top;
        }
        // SAFETY: as above. The next frame must not be written before this one was copied.
        unsafe {
            _ = GdiFlush();
            ReleaseDC(Some(handle), to);
        }
    });
}

/// A picture that Windows can copy from quickly. A few lanes fit below each other, and then it
/// is used again, so that it stays small in a large window.
struct Sheet {
    dc: HDC,
    picture: HBITMAP,
    before: HGDIOBJ,
    dots: *mut u32,
    size: (i32, i32),
}

impl Sheet {
    /// Makes a new one if there is none, or it is too small or much too large. False if
    /// Windows can't.
    fn fits(sheet: &mut Option<Self>, wide: i32, high: i32) -> bool {
        if sheet.as_ref().is_none_or(|sheet| sheet.size.0 < wide || sheet.size.0 / 4 * 3 > wide || sheet.size.1 < high) {
            *sheet = None;
            *sheet = Self::new(wide, high.max(120));
        }
        sheet.is_some()
    }

    fn new(wide: i32, high: i32) -> Option<Self> {
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: wide,
            // Negative means that the first line is the top one.
            biHeight: -high,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        };
        let mut dots = std::ptr::null_mut();
        // SAFETY: Windows makes both and says where the dots are; `drop` gives them back.
        unsafe {
            let picture = CreateDIBSection(None, &BITMAPINFO { bmiHeader: header, ..Default::default() }, DIB_RGB_COLORS, &mut dots, None, 0).ok()?;
            let dc = CreateCompatibleDC(None);
            let before = SelectObject(dc, picture.into());
            Some(Self { dc, picture, before, dots: dots.cast(), size: (wide, high) })
        }
    }

    /// The dots of one line.
    fn line(&mut self, line: i32, long: usize) -> &mut [u32] {
        assert!((0..self.size.1).contains(&line) && long <= self.size.0 as usize);
        // SAFETY: a whole line of the picture, as checked, and Windows is done with it.
        unsafe { std::slice::from_raw_parts_mut(self.dots.add((line * self.size.0) as usize), long) }
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        // SAFETY: made in `new`, and nothing else has them.
        unsafe {
            SelectObject(self.dc, self.before);
            _ = DeleteObject(self.picture.into());
            _ = DeleteDC(self.dc);
        }
    }
}

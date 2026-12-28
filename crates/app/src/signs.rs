//! Small pictures that many rows share. Painting one takes longer than drawing a whole row, and
//! while a list glides by there are new rows all the time.

use std::{cell::RefCell, collections::HashMap};

use slint::Image;

const LOOK: &str = include_str!("../ui/look.svg");
const BAD: &str = include_str!("../ui/bad.svg");
const MARK: &str = include_str!("../ui/mark.svg");
const PROGRAM: &str = include_str!("../ui/program.svg");
const FOLDED: &str = include_str!("../ui/groups/folded.svg");
const OPEN: &str = include_str!("../ui/groups/open.svg");

/// More than are ever in use at once, so that a window going between screens doesn't collect them.
const MOST: usize = 40;

#[derive(PartialEq, Eq, Hash)]
enum Name {
    Sign(&'static str, u32),
    /// Width, height, corners and scaling.
    Pane([u32; 4]),
    /// Whether it is on, whether the mouse is over it, and the scaling.
    Switch(bool, bool, u32),
}

thread_local! {
    static KEPT: RefCell<HashMap<Name, Image>> = RefCell::default();
}

fn kept(name: Name, make: impl FnOnce() -> Image) -> Image {
    if let Some(image) = KEPT.with_borrow(|kept| kept.get(&name).cloned()) {
        return image;
    }
    let image = make();
    KEPT.with_borrow_mut(|kept| {
        if kept.len() >= MOST {
            kept.clear();
        }
        kept.insert(name, image.clone());
    });
    image
}

/// Forgets all of them. Those that are on screen stay there.
pub fn forget() {
    KEPT.take();
}

/// One of the signs, `side` screen pixels wide and high.
pub fn sign(name: &str, side: f32) -> Image {
    let drawing = match name {
        "look" => LOOK,
        "bad" => BAD,
        "mark" => MARK,
        "program" => PROGRAM,
        "folded" => FOLDED,
        _ => OPEN,
    };
    let side = side.round().clamp(1.0, 512.0) as u32;
    kept(Name::Sign(drawing, side), || paint(drawing, side).unwrap_or_default())
}

fn paint(drawing: &str, side: u32) -> Option<Image> {
    let sized = drawing.replacen("<svg ", &format!("<svg width=\"{side}\" height=\"{side}\" "), 1);
    let image = Image::load_from_svg_data(sized.as_bytes()).ok()?;
    Some(Image::from_rgba8_premultiplied(image.to_rgba8_premultiplied()?))
}

/// Only small panes: the large ones would take up memory, and there are few of them.
pub fn pane(w: f32, h: f32, r: f32, s: f32) -> Image {
    let make = || crate::glass::pane(w, h, r, s);
    if w * h * s * s > 4000.0 { make() } else { kept(Name::Pane([w, h, r, s].map(f32::to_bits)), make) }
}

/// A switch at rest. While it moves, each picture is another one.
pub fn switch(on: f32, over: bool, s: f32) -> Image {
    let make = || crate::glass::switch(on, over, s);
    if on == 0.0 || on == 1.0 { kept(Name::Switch(on == 1.0, over, s.to_bits()), make) } else { make() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_have_the_asked_size_and_something_on_them() {
        for (name, side) in [("look", 12.0), ("program", 21.0), ("folded", 15.0), ("open", 24.0)] {
            let image = sign(name, side);
            assert_eq!((image.size().width, image.size().height), (side as u32, side as u32), "{name}");
            assert!(image.to_rgba8_premultiplied().unwrap().as_slice().iter().any(|dot| dot.a > 200), "{name}");
        }
    }

    #[test]
    fn never_keeps_many() {
        for side in 1..200 {
            sign("look", side as f32);
        }
        assert!(KEPT.with_borrow(HashMap::len) <= MOST);
    }
}

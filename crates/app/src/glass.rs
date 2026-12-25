//! Draws the glass look into plain pictures: no graphics card, and no live blur or
//! bending. The background is made once per window size. Everything else is
//! see-through and lies on top of it.

use slint::{Image, Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer};

type Colour = [f32; 3];
const WHITE: Colour = [255.0; 3];
const RED: Colour = [255.0, 122.0, 112.0];

/// What the colour of a tube says. The words beside it say the same.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Tone {
    /// It isn't known how the traffic goes.
    #[default]
    Unknown,
    /// No VPN is in use.
    Open,
    Through,
    Around,
    Look,
}

impl Tone {
    /// The same colours as in parts.slint, but for the blue, and how strong the light is.
    fn light(self) -> (Colour, f32) {
        match self {
            Self::Unknown => ([169.0, 169.0, 174.0], 0.7),
            Self::Open => ([245.0, 245.0, 247.0], 1.0),
            Self::Through => ([110.0, 220.0, 154.0], 1.0),
            Self::Around => ([76.0, 155.0, 255.0], 1.0),
            Self::Look => ([242.0, 190.0, 92.0], 1.0),
        }
    }
}

/// Heights in the window's own units.
pub const TUBE: f32 = 24.0;
const LINE: f32 = 56.0;

pub fn mix(a: f32, b: f32, p: f32) -> f32 {
    a + (b - a) * p
}
fn smooth(p: f32) -> f32 {
    let p = p.clamp(0.0, 1.0);
    p * p * (3.0 - 2.0 * p)
}
/// A little overshoot, like a drop of water settling.
fn spring(p: f32) -> f32 {
    match p {
        _ if p <= 0.0 => 0.0,
        _ if p >= 1.0 => 1.0,
        _ => 1.0 - (-6.0 * p).exp() * (9.0 * p).cos(),
    }
}
fn stops(at: f32, list: &[(f32, f32)]) -> f32 {
    let mut last = list[0];
    for &next in list {
        if at < next.0 {
            let part = (at - last.0) / (next.0 - last.0).max(1e-6);
            return mix(last.1, next.1, part.clamp(0.0, 1.0));
        }
        last = next;
    }
    last.1
}
/// The same made-up "random" number for the same input, from 0 to 1.
fn hash(n: f32) -> f32 {
    let x = (f64::from(n) * 127.1 + 11.7).sin() * 43758.5453;
    (x - x.floor()) as f32
}

/// A rounded box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rounded {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub r: f32,
}

impl Rounded {
    /// Distance to the edge; negative inside.
    fn edge(&self, px: f32, py: f32) -> f32 {
        let qx = (px - self.x - self.w / 2.0).abs() - self.w / 2.0 + self.r;
        let qy = (py - self.y - self.h / 2.0).abs() - self.h / 2.0 + self.r;
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - self.r
    }

    /// How white a glass panel is at one point: its fill and its thin bright edge.
    fn glass(&self, px: f32, py: f32, s: f32) -> f32 {
        self.glass_lit(px, py, s, self.w)
    }

    /// The same, with its edge lit as if it were `wide`.
    fn glass_lit(&self, px: f32, py: f32, s: f32, wide: f32) -> f32 {
        let d = self.edge(px, py) * s;
        let inside = (0.5 - d).clamp(0.0, 1.0);
        if inside == 0.0 {
            return 0.0;
        }
        let fill = panel_fill((py - self.y) / self.h);
        let rim = (d + s + 0.5).clamp(0.0, 1.0);
        if rim == 0.0 {
            return fill;
        }
        let (dx, dy) = (0.342, 0.940);
        let off = (px - self.x - wide / 2.0) * dx + (py - self.y - self.h / 2.0) * dy;
        let along = off / (wide * dx + self.h * dy) + 0.5;
        let bright = stops(along, &[(0.0, 0.42), (0.32, 0.06), (0.68, 0.03), (1.0, 0.2)]);
        inside * (fill + (1.0 - fill) * rim * bright)
    }
}

fn panel_fill(v: f32) -> f32 {
    mix(0.085, 0.035, v.clamp(0.0, 1.0))
}

fn pixels(length: f32, s: f32) -> usize {
    (length * s).round().max(1.0) as usize
}

/// A glass panel by itself, see-through, for icons, buttons and cards.
pub fn pane(w: f32, h: f32, r: f32, s: f32) -> Image {
    let (pw, ph) = (pixels(w, s), pixels(h, s));
    let r = r.min(w / 2.0).min(h / 2.0);
    let shape = Rounded { x: 0.0, y: 0.0, w: pw as f32 / s, h: ph as f32 / s, r };
    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(pw as u32, ph as u32);
    for (i, p) in out.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i % pw) as f32 + 0.5, (i / pw) as f32 + 0.5);
        let a = (shape.glass(x / s, y / s, s) * 255.0).round() as u8;
        *p = Rgba8Pixel::new(a, a, a, a);
    }
    Image::from_rgba8_premultiplied(out)
}

/// A program's icon on its piece of glass, as one picture: 28 of 40 units.
pub fn tile(icon: &SharedPixelBuffer<Rgba8Pixel>, s: f32) -> Image {
    let inner = icon.width() as usize;
    let size = (inner as f32 / 0.7).round() as usize;
    let size = size + (size - inner) % 2;
    let side = size as f32 / s;
    let shape = Rounded { x: 0.0, y: 0.0, w: side, h: side, r: side * 0.3 };
    let mut c = Canvas::new(size, size, s);
    c.blend([0.0, 0.0, side, side], WHITE, |x, y| shape.glass(x, y, s));
    let (px, edge) = (c.px.make_mut_slice(), (size - inner) / 2);
    for (i, over) in icon.as_slice().iter().enumerate() {
        let p = &mut px[(edge + i / inner) * size + edge + i % inner];
        let a = f32::from(over.a) / 255.0;
        let on = |under: u8, c: u8| mix(f32::from(under), f32::from(c), a).round() as u8;
        *p = Rgba8Pixel::new(on(p.r, over.r), on(p.g, over.g), on(p.b, over.b), on(p.a, 255));
    }
    c.image()
}

/// A switch, 48 by 26, with its knob anywhere from 0, off, to 1, on. One picture,
/// because everything in a row is looked at each time a light moves.
pub fn switch(on: f32, over: bool, s: f32) -> Image {
    let mut c = Canvas::new(pixels(48.0, s), pixels(26.0, s), s);
    let all = [0.0, 0.0, 48.0, 26.0];
    let track = Rounded { x: 0.0, y: 0.0, w: 48.0, h: 26.0, r: 13.0 };
    let lit = on.clamp(0.0, 1.0);
    let between = |off: Colour, on: Colour| [0, 1, 2].map(|i| mix(off[i], on[i], lit));
    let within = |d: f32| (0.5 - d * s).clamp(0.0, 1.0);
    let bright = if over { 14.0 } else { 0.0 };
    let ground = between([58.0, 58.0, 64.0], [245.0, 245.0, 247.0]).map(|c| (c + bright).min(255.0));
    c.blend(all, ground, |x, y| within(track.edge(x, y)));
    let knob = mix(13.0, 35.0, on);
    let ink = between([169.0, 169.0, 174.0], [23.0, 23.0, 26.0]);
    c.blend(all, ink, |x, y| within((x - knob).hypot(y - 13.0) - 10.0));
    c.image()
}

const CORNER: f32 = 22.0;
/// How far a panel's soft shadow reaches, and how far it hangs down.
const SHADOW: (f32, f32) = (40.0, 18.0);

/// The window's background with its panels: the menu, the main part and, if open,
/// the details. `region` is the part to draw. The whole is drawn at
/// half the detail, which saves megabytes, and only the edges in full.
pub fn backdrop(
    size: (f32, f32),
    panels: &[Rounded],
    region: (f32, f32, f32, f32),
    detail: f32,
) -> SharedPixelBuffer<Rgb8Pixel> {
    let (w, h) = size;
    let (left, top) = ((region.0 * detail).round(), (region.1 * detail).round());
    let (pw, ph) = (pixels(region.2, detail), pixels(region.3, detail));
    let xs: Vec<f32> = (0..pw).map(|x| (left + x as f32 + 0.5) / detail).collect();
    let column = |x: f32| ((x * detail - left).max(0.0) as usize).min(pw);

    // Two soft lights: one low on the left, one high on the right.
    let lights = [
        (0.06 * w, 1.08 * h, 760.0, 560.0, 34.0, 39.0),
        (0.88 * w, -0.12 * h, 900.0, 620.0, 46.0, 52.0),
    ];
    let across = lights.map(|(cx, _, rx, ..)| {
        let far = xs.iter().map(|x| ((x - cx) / rx).powi(2));
        far.collect::<Vec<f32>>()
    });
    // A tiny grain keeps the dark shades from showing as steps.
    let mut seed = 0x2545_f491_u32;
    let grain: Vec<f32> = (0..pw + 1024).map(|_| (random(&mut seed) & 0xffff) as f32 / 65536.0).collect();

    let mut out = SharedPixelBuffer::<Rgb8Pixel>::new(pw as u32, ph as u32);
    let (mut grey, mut blue) = (vec![0.0f32; pw], vec![0.0f32; pw]);
    let (mut white, mut shade) = (vec![0.0f32; pw], vec![1.0f32; pw]);
    for (py, line) in out.make_mut_slice().chunks_exact_mut(pw).enumerate() {
        let y = (top + py as f32 + 0.5) / detail;
        grey.fill(7.0);
        blue.fill(8.0);
        for (across, &(_, cy, _, ry, g, b)) in across.iter().zip(&lights) {
            let down = ((y - cy) / ry).powi(2);
            for ((c, d), far) in grey.iter_mut().zip(&mut blue).zip(across) {
                let a = (1.0 - (far + down).sqrt() / 0.7).max(0.0);
                *c += (g - *c) * a;
                *d += (b - *d) * a;
            }
        }
        white.fill(0.0);
        shade.fill(1.0);
        for panel in panels {
            let end = panel.y + panel.h;
            // Lit as if it went on to the window's edge, so that opening the details changes
            // nothing in the part of the backdrop that stays.
            let wide = if panel.x > 100.0 && panel.x < w / 2.0 { w - panel.x - panel.y } else { panel.w };
            if y < panel.y - SHADOW.0 + SHADOW.1 || y > end + SHADOW.0 + SHADOW.1 {
                continue;
            }
            // Away from the corners, all but the sides of a panel is one plain fill.
            let plain = y > panel.y + CORNER + 1.0 && y < end - CORNER - 1.0;
            let (from, to) = (column(panel.x - SHADOW.0), column(panel.x + panel.w + SHADOW.0));
            let (a, b) = if plain {
                (column(panel.x + 3.0), column(panel.x + panel.w - 3.0))
            } else {
                (to, to)
            };
            if a < b {
                white[a..b].fill(panel_fill((y - panel.y) / panel.h));
            }
            for x in (from..a.max(from)).chain(b.max(a)..to) {
                let d = panel.edge(xs[x], y);
                if d * detail < 0.5 {
                    white[x] = panel.glass_lit(xs[x], y, detail, wide);
                }
                if d > -1.0 {
                    let shadow = panel.edge(xs[x], y - SHADOW.1);
                    let dark = 0.45 * smooth(0.5 - shadow / (2.0 * SHADOW.0));
                    shade[x] *= 1.0 - dark * (d + 0.5).clamp(0.0, 1.0);
                }
            }
        }
        let grain = &grain[scatter(py)..];
        for (x, p) in line.iter_mut().enumerate() {
            let tone = |c: f32| (mix(c * shade[x], 255.0, white[x]) + grain[x]) as u8;
            let g = tone(grey[x]);
            *p = Rgb8Pixel::new(g, g, tone(blue[x]));
        }
    }
    out
}

/// Where in the grain a row begins: all over the place, but the same each time.
fn scatter(row: usize) -> usize {
    let mut n = row as u32 ^ 0x9e37_79b9;
    for by in [0x85eb_ca6b_u32, 0xc2b2_ae35] {
        n = (n ^ n >> 15).wrapping_mul(by);
    }
    (n >> 16) as usize % 1024
}

fn random(seed: &mut u32) -> u32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    *seed
}

/// A see-through picture.
struct Canvas {
    px: SharedPixelBuffer<Rgba8Pixel>,
    w: usize,
    h: usize,
    s: f32,
}

impl Canvas {
    fn new(w: usize, h: usize, s: f32) -> Self {
        let mut px = SharedPixelBuffer::new(w as u32, h as u32);
        px.make_mut_slice().fill(Rgba8Pixel::new(0, 0, 0, 0));
        Self { px, w, h, s }
    }

    /// Lays one colour on top, with its strength at each point of the box
    /// `x0, y0, x1, y1`, in window units.
    fn blend(&mut self, area: [f32; 4], colour: Colour, strength: impl Fn(f32, f32) -> f32) {
        let s = self.s;
        let within = |a: f32, b: f32, most: usize| {
            let to = (b * s).ceil().clamp(0.0, most as f32) as usize;
            (a * s).floor().clamp(0.0, most as f32) as usize..to
        };
        let xs = within(area[0], area[2], self.w);
        let (w, rows) = (self.w, within(area[1], area[3], self.h));
        let px = self.px.make_mut_slice();
        for y in rows {
            for x in xs.clone() {
                let a = strength((x as f32 + 0.5) / s, (y as f32 + 0.5) / s).clamp(0.0, 1.0);
                if a > 0.002 {
                    let p = &mut px[y * w + x];
                    let on = |under: u8, c: f32| mix(f32::from(under), c, a).round() as u8;
                    *p = Rgba8Pixel::new(
                        on(p.r, colour[0]),
                        on(p.g, colour[1]),
                        on(p.b, colour[2]),
                        on(p.a, 255.0),
                    );
                }
            }
        }
    }

    /// The same for a long shape with round ends: between them, `ends` in from both sides,
    /// a row has one strength, times what `along` says for each column.
    fn blend_long(
        &mut self,
        area: [f32; 4],
        ends: f32,
        colour: Colour,
        shape: impl Fn(f32, f32) -> f32,
        along: impl Fn(f32) -> f32,
    ) {
        let (s, [x0, y0, x1, y1]) = (self.s, area);
        // On whole pixels, so that no column is drawn twice.
        let (from, to) = (((x0 + ends) * s).ceil() / s, ((x1 - ends) * s).floor() / s);
        if to - from < 8.0 {
            return self.blend(area, colour, |x, y| shape(x, y) * along(x));
        }
        self.blend([x0, y0, from, y1], colour, |x, y| shape(x, y) * along(x));
        self.blend([to, y0, x1, y1], colour, |x, y| shape(x, y) * along(x));
        let (first, last) = ((from * s).round() as usize, ((to * s).round() as usize).min(self.w));
        let columns: Vec<f32> = (first..last).map(|x| along((x as f32 + 0.5) / s)).collect();
        let rows = (y0 * s).floor().max(0.0) as usize..((y1 * s).ceil() as usize).min(self.h);
        let (w, middle) = (self.w, (from + to) / 2.0);
        for y in rows {
            let row = shape(middle, (y as f32 + 0.5) / s);
            let line = &mut self.px.make_mut_slice()[y * w + first..y * w + last];
            for (p, column) in line.iter_mut().zip(&columns) {
                let a = (row * column).clamp(0.0, 1.0);
                // Halves are rounded up, as above.
                let on = |under: u8, c: f32| (mix(f32::from(under), c, a) + 0.5) as u8;
                if a > 0.002 {
                    *p = Rgba8Pixel::new(on(p.r, colour[0]), on(p.g, colour[1]), on(p.b, colour[2]), on(p.a, 255.0));
                }
            }
        }
    }

    /// A glass capsule.
    fn capsule(&mut self, x: f32, y: f32, w: f32, h: f32) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let (s, shape) = (self.s, Rounded { x, y, w, h, r: h.min(w) / 2.0 });
        let level = w > h;
        let ends = if level { h / 2.0 + 1.0 } else { w };
        self.blend_long([x, y, x + w, y + h], ends, WHITE, |px, py| {
            let (d, v) = (shape.edge(px, py) * s, (py - y) / h);
            let fill = stops(v, &[(0.0, 0.13), (0.5, 0.035), (1.0, 0.09)]);
            let bright = stops(v, &[(0.0, 0.5), (0.45, 0.08), (1.0, 0.26)]);
            let rim = (d + s + 0.5).clamp(0.0, 1.0) * bright;
            (0.5 - d).clamp(0.0, 1.0) * (fill + (1.0 - fill) * rim)
        }, |_| 1.0);
    }

    fn image(self) -> Image {
        Image::from_rgba8_premultiplied(self.px)
    }
}

fn glow(x: f32, y: f32, r: f32, strength: f32, flat: f32) -> impl Fn(f32, f32) -> f32 {
    move |px, py| {
        let far = (px - x).hypot((py - y) / flat) / r;
        strength * stops(far, &[(0.0, 1.0), (0.35, 0.32), (1.0, 0.0)])
    }
}

/// What one tube shows at one moment.
#[derive(Clone, Copy, Debug)]
pub struct Tube {
    pub app: usize,
    /// From 0 to 1. More data is longer, brighter and faster.
    pub power: f32,
    pub incoming: bool,
    pub blocked: bool,
    pub tone: Tone,
    /// Seconds into the wait for a blocked app's next try.
    pub time: f32,
    /// How many lights have gone by, and how much of the next one.
    pub gone: i64,
    pub part: f32,
    /// Nothing moves: no tries either.
    pub calm: bool,
    /// Seconds since it was last blocked or allowed.
    pub since: f32,
}

/// How long a tube takes to split or join.
pub const SPLIT: f32 = 0.7;
/// A blocked app's tries: how often they come, how long one runs before it hits the
/// red rim, and when the rim is calm again.
pub const TRY: (f32, f32, f32) = (5.0, 1.0, 2.6);

impl Tube {
    /// 0 is open, 1 is fully blocked.
    fn shut(&self) -> f32 {
        let p = spring(self.since / SPLIT);
        if self.blocked { p } else { 1.0 - p }
    }
    pub fn changing(&self) -> bool {
        self.since < SPLIT
    }
    /// Whether a blocked tube has something moving in it.
    pub fn trying(&self) -> bool {
        self.blocked && !self.calm && self.time < TRY.2
    }
    /// One or two parts: from and to.
    fn parts(&self, w: f32) -> [(f32, f32); 2] {
        let shut = self.shut();
        if shut < 0.02 {
            return [(0.0, w), (w, w)];
        }
        let (cut, gap) = ((w * 0.66).round(), 22.0 * shut);
        [(0.0, cut - gap / 2.0), (cut + gap / 2.0, w)]
    }
    fn thickness(&self) -> f32 {
        mix(3.0, 18.0, self.power.powf(0.6))
    }

    /// The tube itself, which stays the same until it is blocked or allowed.
    pub fn still(&self, w: f32, s: f32) -> Image {
        let mut c = Canvas::new(pixels(w, s), pixels(TUBE, s), s);
        let (shut, parts) = (self.shut(), self.parts(w));
        let (colour, strength) = self.tone.light();
        let lit = strength * (1.0 - shut.clamp(0.0, 1.0));
        for (a, b) in parts {
            c.capsule(a, 0.0, b - a, TUBE);
            if lit > 0.0 && b - a > 6.0 {
                let inner = Rounded { x: a + 3.0, y: 3.0, w: b - a - 6.0, h: 18.0, r: 9.0 };
                let inside = |px: f32, py: f32| (0.5 - inner.edge(px, py) * s).clamp(0.0, 1.0);
                c.blend_long([a, 3.0, b, 21.0], 13.0, colour, inside, |px| mix(0.34, 0.2, px / w) * self.power * lit);
            }
        }
        if self.blocked && shut > 0.02 {
            rim(&mut c, parts[0].1, 0.34 * shut.min(1.0), 0.75 * shut.min(1.0));
        }
        c.image()
    }

    /// Height of the moving part in screen pixels, centred in the tube.
    pub fn light_rows(&self, s: f32) -> usize {
        let all = pixels(TUBE, s);
        if self.blocked || self.changing() {
            return all;
        }
        let rows = (self.thickness() * s).ceil() as usize + 1;
        (rows + (all - rows) % 2).min(all)
    }

    /// Only what moves: light on its way through the tube, left for downloads and
    /// right for sending. In a blocked tube, a try that stops at the red rim.
    pub fn light(&self, w: f32, s: f32) -> Image {
        let rows = self.light_rows(s);
        let mut c = Canvas::new(pixels(w, s), rows, s);
        let (shut, parts) = (self.shut(), self.parts(w));
        let lit = 1.0 - shut.clamp(0.0, 1.0);
        if lit > 0.0 {
            self.lights(&mut c, w, lit, &parts);
        }
        if self.trying() && shut > 0.02 {
            let (end, now) = (parts[0].1, self.time);
            if now < TRY.1 {
                let x = smooth(now / TRY.1) * (end - 14.0);
                c.blend([(x - 40.0).max(6.0), 9.0, x + 6.0, 15.0], WHITE, |px, py| {
                    let along = ((px - x + 40.0) / 46.0).clamp(0.0, 1.0);
                    0.95 * along * (2.5 - (py - 12.0).abs()).clamp(0.0, 1.0)
                });
            } else {
                // Fades to exactly nothing, so the last picture is an empty one.
                let left = ((TRY.2 - now) / 0.3).min(1.0);
                let hit = (-(now - TRY.1) * 2.6).exp() * left * shut.min(1.0);
                rim(&mut c, end, 0.7 * hit, hit);
            }
        }
        c.image()
    }

    fn lights(&self, c: &mut Canvas, w: f32, lit: f32, parts: &[(f32, f32); 2]) {
        let (s, width) = (c.s, c.w);
        let (span, long) = (self.span(), mix(16.0, 210.0, self.power));
        let to = if self.incoming { -1.0 } else { 1.0 };
        let (colour, strength) = self.tone.light();
        let bright = mix(0.55, 0.95, self.power) * lit * strength;
        let round = self.thickness() / 2.0 * s;
        // The strength and half the height of the light in every column.
        let mut across = vec![(0.0f32, 0.0f32); width];
        for i in -2..(w / span) as i32 + 3 {
            let id = (i64::from(i) - self.gone * to as i64).rem_euclid(4096) as f32;
            let shift = hash(id + self.app as f32 * 40.0) * span * 0.3;
            let x = (i as f32 * span + self.part * span * to + shift) * s;
            let z = long * mix(0.7, 1.1, hash(id * 3.0 + self.app as f32)) * s;
            // It rises to the bright head, then falls: two straight slopes.
            let head = if self.incoming { 0.12 } else { 0.88 };
            let (up, down) = (bright / (head * z), bright / ((1.0 - head) * z));
            let from = (x.max(0.0) as usize).min(width);
            let end = ((x + z).ceil().max(0.0) as usize).min(width);
            for (px, (a, half)) in across.iter_mut().enumerate().take(end).skip(from) {
                let (before, after) = (px as f32 + 0.5 - x, x + z - px as f32 - 0.5);
                let new = (before * up).min(after * down).max(0.0);
                *a += (1.0 - *a) * new;
                // Round ends.
                let near = (round - before.min(after)).clamp(0.0, round);
                *half = half.max((round * round - near * near).max(0.0).sqrt());
            }
        }
        // Every strength of the colour, worked out once.
        let shades: Vec<_> = (0..=255u8).map(|a| {
            let [r, g, b] = colour.map(|c| (c * f32::from(a) / 255.0).round() as u8);
            Rgba8Pixel::new(r, g, b, a)
        }).collect();
        let shade = |a: f32| shades[usize::from((a * 255.0) as u8)];
        let full: Vec<_> = across.iter().map(|l| shade(l.0)).collect();
        let middle = c.h as f32 / 2.0;
        let lines = c.px.make_mut_slice().chunks_exact_mut(width);
        for (py, line) in lines.enumerate() {
            let off = (py as f32 + 0.5 - middle).abs();
            if off > round + 0.5 || off > 9.0 * s {
                continue;
            }
            // The inside of the tube ends in a half circle.
            let inset = 9.0 - (81.0 - (off / s).powi(2)).max(0.0).sqrt();
            for &(a, b) in parts {
                let from = (((a + 3.0 + inset) * s).max(0.0) as usize).min(width);
                let end = (((b - 3.0 - inset) * s).max(0.0) as usize).min(width);
                if from >= end {
                    continue;
                }
                if off < 1.0 {
                    line[from..end].copy_from_slice(&full[from..end]);
                } else {
                    for x in from..end {
                        let (a, half) = across[x];
                        if a > 0.0 {
                            line[x] = shade(a * (half - off + 0.5).clamp(0.0, 1.0));
                        }
                    }
                }
            }
        }
    }

    /// From one light to the next, in window units.
    fn span(&self) -> f32 {
        mix(150.0, 230.0, self.power)
    }
    /// Lights a second.
    pub fn speed(&self) -> f32 {
        mix(16.0, 120.0, self.power) / self.span()
    }
}

/// The red end of a blocked tube, and the red light inside it.
fn rim(c: &mut Canvas, end: f32, light: f32, line: f32) {
    let s = c.s;
    let inner = Rounded { x: 3.0, y: 3.0, w: end - 6.0, h: 18.0, r: 9.0 };
    let shine = glow(end - 4.0, 12.0, 74.0, light, 1.0);
    c.blend([end - 80.0, 3.0, end - 3.0, 21.0], RED, |px, py| {
        shine(px, py) * (0.5 - inner.edge(px, py) * s).clamp(0.0, 1.0)
    });
    c.blend([end - 12.0, 0.0, end + 1.0, TUBE], RED, |px, py| {
        let (dx, dy) = (px - end + 12.0, py - 12.0);
        let ring = ((1.0 - (dx.hypot(dy) - 11.0).abs()) * s + 0.5).clamp(0.0, 1.0);
        ring * ((1.2 - dy.atan2(dx).abs()) * 8.0).clamp(0.0, 1.0) * line
    });
}

/// History as a thin line, oldest first, each level from 0 to 1. It ends in a bright
/// dot, or for a blocked app at a glass pane with a red edge. Below 0 nothing was recorded,
/// and the line has a gap.
pub fn line(levels: &[f32], blocked: bool, w: f32, h: f32, s: f32) -> Image {
    let mut c = Canvas::new(pixels(w, s), pixels(h, s), s);
    let (base, end) = (h - 15.0, w - if blocked { 24.0 } else { 14.0 });
    let tall = 35.0 * h / LINE;
    let last = levels.len() - 1;
    let step = end / last as f32;
    let y_of = |i: usize| base - levels[i.min(last)].max(0.0) * tall;
    let known = |i: usize| levels[i.min(last)] >= 0.0;
    // The curve's height and how steep it is there, once per column.
    let curve: Vec<(f32, f32, f32)> = (0..c.w)
        .map(|px| {
            let place = ((px as f32 + 0.5) / s / step).min(last as f32);
            let (i, u) = (place as usize, place.fract());
            // A known point beside a gap is drawn a little way into it, level.
            match (known(i), known(i + 1)) {
                (true, true) => {}
                (true, false) if u < 0.4 => return (y_of(i), 1.0, 1.0),
                (false, true) if u > 0.6 => return (y_of(i + 1), 1.0, 1.0),
                _ => return (base, 1.0, 0.0),
            }
            let (from, rise) = (y_of(i), y_of(i + 1) - y_of(i));
            let mut t = u;
            for _ in 0..3 {
                t -= (1.5 * t - 1.5 * t * t + t * t * t - u) / (1.5 - 3.0 * t + 3.0 * t * t);
            }
            let slope = rise * 6.0 * t * (1.0 - t) / (1.5 - 3.0 * t + 3.0 * t * t) / step;
            (from + rise * t * t * (3.0 - 2.0 * t), 1.0 / slope.hypot(1.0), 1.0)
        })
        .collect();
    c.blend([0.0, 0.0, end, base + 2.0], WHITE, |px, py| {
        let (y, narrow, shown) = curve[((px * s) as usize).min(curve.len() - 1)];
        let under = ((py - y) * s + 0.5).clamp(0.0, 1.0);
        let fill = under * 0.3 * (1.0 - (py - 6.0) / (base - 4.0)).clamp(0.0, 1.0);
        let ink = stops(px / end, &[(0.0, 0.25), (0.25, 0.5), (1.0, 1.0)]);
        let stroke = ink * (0.875 * s + 0.5 - (py - y).abs() * narrow * s).clamp(0.0, 1.0);
        shown * (fill + (1.0 - fill) * stroke)
    });
    if blocked {
        let (cut, middle, tall) = (w - 14.0, h / 2.0, h - 8.0);
        let shine = glow(cut - 6.0, middle, 60.0, 0.26, 0.46);
        c.blend([cut - 66.0, 0.0, cut - 2.0, h], RED, shine);
        c.capsule(cut - 8.0, middle - tall / 2.0, 14.0, tall);
        let (top, foot) = (middle - tall / 2.0 + 5.0, middle + tall / 2.0 - 5.0);
        c.blend([cut - 6.0, top, cut - 4.0, foot], RED, |_, _| 0.8);
    } else if known(last) {
        let y = y_of(last);
        c.blend([end - 14.0, y - 14.0, end + 14.0, y + 14.0], WHITE, glow(end, y, 14.0, 0.6, 1.0));
        c.blend([end - 4.0, y - 4.0, end + 4.0, y + 4.0], WHITE, |px, py| {
            ((3.0 - (px - end).hypot(py - y)) * s + 0.5).clamp(0.0, 1.0)
        });
    }
    c.image()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_long_shape_is_the_same_drawn_quickly() {
        use super::*;
        for (w, s) in [(300.0, 1.0), (463.3, 1.5), (520.0, 2.0), (30.0, 1.25)] {
            let shape = Rounded { x: 2.0, y: 0.0, w: w - 4.0, h: 24.0, r: 12.0 };
            let strength = |x: f32, y: f32| (0.5 - shape.edge(x, y) * s).clamp(0.0, 1.0) * y / 24.0;
            let along = |x: f32| 1.0 - 0.7 * x / w;
            let area = [2.0, 0.0, w - 2.0, 24.0];
            let new = || Canvas::new(pixels(w, s), pixels(24.0, s), s);
            let (mut plain, mut quick) = (new(), new());
            plain.blend(area, WHITE, |x, y| strength(x, y) * along(x));
            quick.blend_long(area, 13.0, WHITE, strength, along);
            let near = |(a, b): (&Rgba8Pixel, &Rgba8Pixel)| a.a.abs_diff(b.a) <= 1 && a.r.abs_diff(b.r) <= 1;
            assert!(plain.px.as_slice().iter().zip(quick.px.as_slice()).all(near), "{w} at {s}");
        }
    }

    use super::*;

    fn light(c: [f32; 3]) -> f32 {
        let part = c.map(|v| match v / 255.0 {
            v if v <= 0.04045 => v / 12.92,
            v => ((v + 0.055) / 1.055).powf(2.4),
        });
        0.2126 * part[0] + 0.7152 * part[1] + 0.0722 * part[2]
    }

    fn colour(name: &str) -> [f32; 3] {
        let parts = include_str!("../ui/parts.slint");
        let at = parts.split(&format!("<color> {name}: #")).nth(1).unwrap();
        [0, 2, 4].map(|i| f32::from(u8::from_str_radix(&at[i..i + 2], 16).unwrap()))
    }

    /// Text has at least 4.5 to 1 against the brightest glass it can lie on.
    #[test]
    fn text_is_readable_on_the_brightest_glass() {
        for (w, h) in [(760.0, 560.0), (1200.0, 760.0), (1600.0, 1000.0), (2560.0, 1400.0)] {
            for details in [0.0, 340.0] {
                let panels = crate::panels(w, h, 12.0, 196.0, details);
                // `extra` is how white the glass on top is: a card, or the chosen row.
                let brightest = |part: usize, from: f32, extra: f32| {
                    let p = panels[part];
                    let region = (p.x + 16.0, from, p.w - 32.0, h - 30.0 - from);
                    let all = backdrop((w, h), &panels, region, 1.0);
                    let most = all.as_slice().iter().max_by_key(|p| (p.g, p.b)).unwrap();
                    [most.r, most.g, most.b].map(|v| mix(f32::from(v), 255.0, extra))
                };
                for part in 0..panels.len() {
                    for (from, extra, names) in [
                        (28.0, 0.0, &["text", "soft", "dim"][..]),
                        (88.0, 0.085, &["text", "soft"]),
                        (180.0, 0.08, &["text", "soft", "good", "around", "unknown", "look", "blocked"]),
                    ] {
                        // No rows lie in the menu, only words.
                        let extra = if part == 0 && from == 180.0 { 0.0 } else { extra };
                        let under = light(brightest(part, from, extra));
                        for name in names {
                            let ratio = (light(colour(name)) + 0.05) / (under + 0.05);
                            assert!(ratio >= 4.5, "{name} from {from} in {w}x{h}, part {part}: {ratio:.2}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn tubes_have_the_same_colours_as_the_words() {
        let names = [(Tone::Unknown, "unknown"), (Tone::Open, "text"), (Tone::Through, "good"), (Tone::Look, "look")];
        for (tone, name) in names {
            assert_eq!(tone.light().0, colour(name), "{name}");
        }
        assert_eq!(RED, colour("blocked"));
    }

    #[test]
    fn pictures_have_the_asked_size_at_any_scaling() {
        for s in [1.0, 1.25, 1.5, 1.75, 2.0] {
            for blocked in [false, true] {
                let t = Tube { app: 1, power: 0.3, incoming: true, blocked, tone: Tone::Through, time: 2.0, since: 99.0, gone: 5, part: 0.4, calm: false };
                let still = t.still(402.0, s).size();
                assert_eq!((still.width, still.height), (pixels(402.0, s) as u32, pixels(24.0, s) as u32));
                let light = t.light(402.0, s).size();
                assert_eq!(light.height as usize, t.light_rows(s));
                assert_eq!((still.height - light.height) % 2, 0, "sits in the middle");
            }
        }
    }

    #[test]
    fn a_resting_blocked_tube_has_nothing_moving() {
        let t = Tube { app: 4, power: 0.0, incoming: false, blocked: true, tone: Tone::Look, time: 4.0, since: 99.0, gone: 0, part: 0.0, calm: false };
        assert!(!t.trying());
        let light = t.light(402.0, 1.0).to_rgba8_premultiplied().unwrap();
        assert!(light.as_slice().iter().all(|p| p.a == 0));
    }

    #[test]
    fn backdrop_is_quick() {
        let start = std::time::Instant::now();
        for _ in 0..10 {
            let panels = crate::panels(1200.0, 760.0, 12.0, 196.0, 0.0);
            std::hint::black_box(backdrop((1200.0, 760.0), &panels, (0.0, 0.0, 1200.0, 760.0), 1.0));
        }
        println!("one backdrop takes {:?}", start.elapsed() / 10);
    }
}

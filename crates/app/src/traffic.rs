//! What each app's traffic looks like right now, and which pictures have to be drawn
//! again. Each has a lane for downloads and one for uploads, and only the light in them
//! moves; it stops when nobody can see it.

use std::{cell::RefCell, collections::HashMap, ops::Range, rc::Rc, sync::Arc};

use slint::{Image, Model, ModelRc, VecModel};

use crate::{
    book::{App, State, World},
    feed::{Feed, Health},
    glass::{self, Lane, SPLIT, Stream, TRY, Tone, Tube},
};

/// The height of a row.
const ROW: f32 = 46.0;
/// A lane reaches a larger amount in about half a second, and lets go of one more slowly, so
/// that a short burst is not over at once. It takes three times these seconds.
const EASE: [f64; 2] = [0.5 / 3.0, 0.9 / 3.0];

/// A number that asks for a new picture when it changes. Each app has its own, so that
/// one app never makes another be drawn again.
struct Turn(Rc<VecModel<i32>>);

impl Turn {
    fn new() -> Self {
        Self(Rc::new(VecModel::from(vec![0])))
    }
    fn again(&self) {
        self.0.set_row_data(0, self.0.row_data(0).unwrap_or(0).wrapping_add(1));
    }
}

/// One app's tube.
struct Flow {
    /// How much is downloaded and uploaded, on its way to the newest amounts.
    power: [f32; 2],
    target: [f32; 2],
    /// The same on the scale of its streams, which says how strong and how fast they are, and how
    /// far they have come. That is the sum of all speeds so far, so nothing jumps when one changes.
    pace: [f32; 2],
    place: [f64; 2],
    /// Seconds since it was last blocked or allowed. None when that is long over.
    since: Option<f64>,
    /// The last picture showed something that has to be cleared up.
    unsettled: bool,
    /// The last picture of a rim that goes dark.
    glow: Option<u32>,
    tone: Tone,
    still: Turn,
    light: Turn,
}


impl Flow {
    /// `nth` makes each begin at another place, so that rows don't move in step.
    fn new(app: &App, nth: usize) -> Self {
        let begin = |lane: usize| ((nth * 2 + lane) as f64 * 0.618_034).fract() * f64::from(glass::SPAN);
        Self {
            pace: app.power.map(glass::pace),
            place: [begin(0), begin(1)],
            power: app.power,
            target: app.power,
            since: None,
            unsettled: false,
            glow: None,
            tone: Tone::default(),
            still: Turn::new(),
            light: Turn::new(),
        }
    }
}

pub struct Traffic {
    world: Arc<World>,
    /// Seconds, for the tries of blocked apps.
    time: f64,
    /// The apps in the list, from the top.
    shown: Vec<usize>,
    /// Where the row of each of them begins in the list.
    tops: Vec<f32>,
    state: State,
    flows: Vec<Flow>,
    feed: Feed<Arc<World>>,
    /// New amounts have come in that the words in the list do not show yet.
    fresh: bool,
    /// Nothing moves.
    calm: bool,
    /// An open tube looks the same in every row. For one size.
    tube: [RefCell<Option<((u32, u32), Image)>>; 2],
    /// The streams for each colour and amount, for one size.
    streams: RefCell<HashMap<(u8, usize, u32), Stream>>,
    /// All lanes without light share a picture. For one size.
    dark: RefCell<Option<((i32, u32), Image)>>,
}

impl Traffic {
    pub fn new(world: Arc<World>, feed: Feed<Arc<World>>) -> Self {
        Self {
            flows: world.apps.iter().enumerate().map(|(nth, app)| Flow::new(app, nth)).collect(),
            world,
            time: 0.0,
            shown: Vec::new(),
            tops: Vec::new(),
            state: State::default(),
            feed,
            fresh: false,
            calm: false,
            tube: Default::default(),
            streams: RefCell::default(),
            dark: RefCell::default(),
        }
    }

    pub fn hurry(&self) {
        self.feed.hurry();
    }

    pub fn health(&self) -> Health {
        self.feed.health()
    }

    pub fn world(&self) -> Arc<World> {
        self.world.clone()
    }

    /// Takes over the list and what is blocked. Apps that were just blocked or allowed
    /// split or join, or do so at once when `moving` is off.
    pub fn show(&mut self, shown: &[usize], state: &State, moving: bool) {
        if self.shown == shown && self.state == *state {
            return;
        }
        for (app, flow) in self.world.apps.iter().zip(&mut self.flows) {
            if self.state.blocks(app) != state.blocks(app) {
                flow.since = (moving && !self.calm).then_some(0.0);
            }
            flow.still.again();
            flow.light.again();
        }
        (self.shown, self.state) = (shown.to_vec(), state.clone());
    }

    /// Gives every tube its colour.
    pub fn dye(&mut self, tones: impl Iterator<Item = Tone>) {
        for (flow, tone) in self.flows.iter_mut().zip(tones) {
            if flow.tone != tone {
                flow.tone = tone;
                flow.light.again();
            }
        }
    }

    /// Where the rows are, for `in_view`.
    pub fn place(&mut self, tops: Vec<f32>) {
        self.tops = tops;
    }

    /// Which of the shown apps are on screen, if the list shows `height` from `top` on.
    pub fn in_view(&self, top: f32, height: f32) -> Range<usize> {
        let first = self.tops.partition_point(|&row| row + ROW <= top);
        first..self.tops.partition_point(|&row| row < top + height).max(first)
    }

    /// The two numbers of an app: for its still part and for its light.
    pub fn turns(&self, app: usize) -> (ModelRc<i32>, ModelRc<i32>) {
        self.flows.get(app).map_or_else(Default::default, |flow| (flow.still.0.clone().into(), flow.light.0.clone().into()))
    }

    fn blocked(&self, app: usize) -> bool {
        self.world.apps.get(app).is_some_and(|app| self.state.blocks(app))
    }

    fn tube(&self, app: usize) -> Tube {
        Tube {
            blocked: self.blocked(app),
            time: (self.time % f64::from(TRY.0)) as f32,
            since: self.flows[app].since.map_or(f32::MAX, |s| s as f32),
            calm: self.calm,
        }
    }

    /// Forgets the empty tubes, which only the Apps view shows. They are drawn again in a moment.
    pub fn leave(&self) {
        self.tube.iter().for_each(|kept| _ = kept.take());
    }

    /// The still part of a row: the empty tube.
    pub fn still(&self, app: usize, w: f32, s: f32) -> Image {
        if app >= self.world.apps.len() {
            return Image::default();
        }
        let tube = self.tube(app);
        if tube.changing() {
            return tube.still(w, s);
        }
        // As it is when it has come to rest.
        let tube = Tube { since: f32::MAX, ..tube };
        let size = (w.to_bits(), s.to_bits());
        let mut kept = self.tube[usize::from(tube.blocked)].borrow_mut();
        if kept.as_ref().is_none_or(|(was, _)| *was != size) {
            *kept = Some((size, tube.still(w, s)));
        }
        kept.as_ref().expect("just made").1.clone()
    }

    /// How much is in a lane, in steps. The window may ask about an app before the first
    /// look at the PC is done.
    pub fn level(&self, app: usize, up: bool) -> usize {
        match self.flows.get(app) {
            Some(flow) if self.open(app) => glass::level(flow.power[usize::from(up)]),
            _ => 0,
        }
    }

    /// Whether there is a stream in a lane.
    pub fn streams(&self, app: usize, up: bool) -> bool {
        self.open(app) && self.flows[app].pace[usize::from(up)] > 0.0
    }

    /// What is in a lane now and where its picture begins, or nothing for a tube without open
    /// lanes.
    pub fn lane(&self, app: usize, up: bool, s: f32) -> Option<(Lane, usize)> {
        if !self.open(app) {
            return None;
        }
        let (flow, lane) = (&self.flows[app], usize::from(up));
        Some((Lane::new(flow.tone, flow.pace[lane], s, &mut self.streams.borrow_mut()), glass::start(up, flow.place[lane], s)))
    }

    /// The same as a picture, for the window's own drawing.
    pub fn picture(&self, app: usize, up: bool, long: i32, s: f32) -> Option<Image> {
        let (lane, start) = self.lane(app, up, s)?;
        if self.streams(app, up) {
            return Some(lane.image(start, long));
        }
        let (size, mut kept) = ((long, s.to_bits()), self.dark.borrow_mut());
        if kept.as_ref().is_none_or(|(was, _)| *was != size) {
            *kept = Some((size, lane.image(0, long)));
        }
        kept.as_ref().map(|(_, lane)| lane.clone())
    }

    /// Whether anything can go through the tube of an app.
    pub fn open(&self, app: usize) -> bool {
        app < self.flows.len() && !self.blocked(app) && !self.tube(app).changing()
    }

    /// Whether something else than its lanes moves in a tube: it splits, or a blocked app tries.
    pub fn busy(&self, app: usize) -> bool {
        app < self.flows.len() && (self.flows[app].unsettled || self.tube(app).changing() || self.tube(app).trying())
    }

    pub fn attempt(&self, app: usize, w: f32, s: f32) -> Image {
        if self.busy(app) { self.tube(app).attempt(w, s) } else { Image::default() }
    }

    pub fn hour(&self, app: usize, w: f32, h: f32, s: f32) -> Image {
        let Some(of) = self.world.apps.get(app) else { return Image::default() };
        glass::line(&of.hour, self.blocked(app), w, h, s)
    }

    /// Picks up new amounts, if any are ready.
    pub fn listen(&mut self) {
        let Some(new) = self.feed.newest() else { return };
        for (i, app) in new.apps.iter().enumerate() {
            match self.flows.get_mut(i) {
                Some(flow) => flow.target = app.power,
                None => self.flows.push(Flow::new(app, i)),
            }
        }
        (self.world, self.fresh) = (new, true);
    }

    /// Whether the words in the list are behind. Called about once a second, also when
    /// nothing moves: then the tubes take their new amount at once.
    pub fn news(&mut self, view: Range<usize>) -> bool {
        self.listen();
        let calm = self.calm;
        let rows = view.start.min(self.shown.len())..view.end.min(self.shown.len());
        let seen = &self.shown[rows];
        for (app, flow) in self.flows.iter_mut().enumerate() {
            if flow.power != flow.target && (calm || !seen.contains(&app)) {
                flow.power = flow.target;
                flow.pace = flow.target.map(glass::pace);
                flow.light.again();
                flow.light.again();
            }
        }
        std::mem::take(&mut self.fresh)
    }

    /// Stops all movement, or lets it go on. Still tubes show amount and blocked state.
    pub fn calm(&mut self, calm: bool) {
        if self.calm == calm {
            return;
        }
        self.calm = calm;
        for flow in &mut self.flows {
            flow.since = None;
            flow.still.again();
            flow.light.again();
        }
    }

    /// Moves time on and asks for new pictures of the rows in `view` whose amounts look
    /// different now. The lights are moved on here, and shown by lanes.rs.
    /// Returns whether anything is moving.
    pub fn pass(&mut self, seconds: f64, view: Range<usize>) -> bool {
        self.listen();
        self.time += seconds;
        let mut moving = false;
        let ease = EASE.map(|ease| 1.0 - (-seconds / ease).exp() as f32);
        for row in view.start.min(self.shown.len())..view.end.min(self.shown.len()) {
            let app = self.shown[row];
            let flow = &mut self.flows[app];
            for (power, target) in flow.power.iter_mut().zip(flow.target) {
                *power += (target - *power) * ease[usize::from(target < *power)];
                if (target - *power).abs() < 0.003 {
                    *power = target;
                }
            }
            for lane in 0..2 {
                let (pace, target) = (&mut flow.pace[lane], glass::pace(flow.target[lane]));
                *pace += (target - *pace) * ease[usize::from(target < *pace)];
                if (target - *pace).abs() < 0.002 {
                    *pace = target;
                }
                flow.place[lane] = (flow.place[lane] + glass::speed(*pace) * seconds) % f64::from(glass::SPAN);
            }
            let since = flow.since;
            flow.since = since.map(|s| s + seconds).filter(|&s| s < f64::from(SPLIT));
            let tube = self.tube(app);
            let busy = tube.changing() || tube.trying();
            let glow = tube.glow();
            let streaming = [false, true].map(|up| self.streams(app, up)).contains(&true);
            let flow = &mut self.flows[app];
            // Once more after it has split or joined, for the last picture.
            if since.is_some() {
                flow.still.again();
            }
            if (busy || flow.unsettled || since.is_some()) && (glow.is_none() || glow != flow.glow) {
                flow.light.again();
            }
            flow.glow = glow;
            flow.unsettled = busy;
            moving |= busy || since.is_some() || streaming || flow.power != flow.target;
        }
        moving
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;
    use std::time::Duration;

    fn new() -> Traffic {
        let feed = Feed::start(sample::first(), || Duration::from_secs(60), sample::source());
        Traffic::new(sample::first(), feed)
    }

    const ALL: Range<usize> = 0..usize::MAX;

    fn stills(t: &Traffic) -> Vec<i32> {
        t.flows.iter().map(|f| f.still.0.row_data(0).unwrap()).collect()
    }
    fn lights(t: &Traffic) -> Vec<i32> {
        t.flows.iter().map(|f| f.light.0.row_data(0).unwrap()).collect()
    }
    fn more(now: Vec<i32>, before: &[i32]) -> Vec<i32> {
        now.iter().zip(before).map(|(a, b)| a - b).collect()
    }
    fn all_apps() -> Traffic {
        let mut t = new();
        let all: Vec<_> = (0..t.world.apps.len()).collect();
        t.show(&all, &sample::state(), true);
        // Between two tries of the blocked app nothing in its tube moves.
        t.pass(3.5, ALL);
        t.pass(0.05, ALL);
        t
    }

    #[test]
    fn the_same_amount_needs_no_new_picture() {
        let mut t = all_apps();
        let (still, light) = (stills(&t), lights(&t));
        assert!((0..20).all(|_| t.pass(0.05, ALL)), "the window still moves the lights");
        assert_eq!((stills(&t), lights(&t)), (still, light));
        assert!(t.picture(0, false, 300, 1.0).is_some() && t.picture(4, false, 300, 1.0).is_none(), "nothing goes through a blocked one");
        (0..100).for_each(|_| _ = t.picture(0, false, 300, 1.0));
        assert_eq!(t.streams.borrow().len(), 2);
    }

    #[test]
    fn download_and_upload_never_change_places() {
        let mut t = all_apps();
        t.state.blocked.clear();
        // Nearly equal, and jumping every second.
        for turn in 0..40 {
            t.flows[1].target = if turn % 2 == 0 { [0.50, 0.51] } else { [0.51, 0.50] };
            (0..60).for_each(|_| _ = t.pass(1.0 / 60.0, ALL));
            assert!((12..=13).contains(&t.level(1, false)) && (12..=13).contains(&t.level(1, true)));
        }
        t.flows[1].target = [0.8, 0.0];
        (0..120).for_each(|_| _ = t.pass(1.0 / 60.0, ALL));
        assert_eq!((t.level(1, false), t.level(1, true)), (19, 0), "a lane without traffic is empty");
    }

    #[test]
    fn a_new_amount_comes_softly() {
        let mut t = all_apps();
        for target in [1.0, 0.1, 0.9, 0.0, 0.6] {
            t.flows[1].target = [target; 2];
            for _ in 0..60 {
                let before = t.flows[1].power[0];
                t.pass(1.0 / 60.0, ALL);
                assert!((t.flows[1].power[0] - before).abs() < 0.096);
            }
            assert!((t.flows[1].power[0] - target).abs() < 0.05, "there after a second");
        }
    }

    /// However the amount jumps, a light only ever goes on, by no more than the fastest one does.
    #[test]
    fn each_lane_goes_its_own_way_and_never_jumps() {
        let mut t = all_apps();
        t.state.blocked.clear();
        let round = f64::from(glass::SPAN);
        let ahead = |t: &Traffic, before: [f64; 2]| [0, 1].map(|lane| (t.flows[1].place[lane] - before[lane]).rem_euclid(round));
        for target in [[1.0, 0.1], [0.05, 0.9], [0.0, 0.3], [0.7, 0.7]] {
            t.flows[1].target = target;
            let mut last = [None; 2];
            for _ in 0..120 {
                let before = t.flows[1].place;
                t.pass(1.0 / 60.0, ALL);
                for (step, last) in ahead(&t, before).into_iter().zip(&mut last) {
                    assert!((14.0 / 60.0 - 1e-9..=184.1 / 60.0).contains(&step), "{step}");
                    assert!(last.is_none_or(|last: f64| (last - step).abs() < 0.35), "a soft change of speed");
                    *last = Some(step);
                }
            }
        }
        // The same time in other steps is the same way.
        let (mut one, mut other) = (all_apps(), all_apps());
        (0..60).for_each(|_| _ = one.pass(1.0 / 60.0, ALL));
        (0..50).for_each(|_| _ = other.pass(1.0 / 50.0, ALL));
        assert!((one.flows[0].place[0] - other.flows[0].place[0]).abs() < 0.5);
        assert_ne!(one.flows[0].place[0], one.flows[0].place[1]);
    }

    #[test]
    fn only_a_new_colour_is_drawn_again() {
        let mut t = all_apps();
        t.dye([Tone::Through; 8].into_iter());
        let (still, light) = (stills(&t), lights(&t));
        t.dye([Tone::Through; 8].into_iter());
        assert_eq!((stills(&t), lights(&t)), (still.clone(), light.clone()));
        t.dye([Tone::Through, Tone::Around].into_iter());
        assert_eq!(stills(&t), still, "the glass has no colour");
        assert_eq!(more(lights(&t), &light)[..3], [0, 1, 0]);
    }

    #[test]
    fn knows_which_rows_are_in_view() {
        let mut t = new();
        assert_eq!(t.in_view(0.0, 500.0), 0..0);
        // Two groups, with a heading of 36 above each.
        t.place(vec![36.0, 82.0, 164.0, 210.0]);
        assert_eq!(t.in_view(0.0, 500.0), 0..4);
        assert_eq!(t.in_view(0.0, 36.0), 0..0);
        assert_eq!(t.in_view(81.0, 83.0), 0..2);
        assert_eq!(t.in_view(82.0, 83.0), 1..3);
        assert_eq!(t.in_view(900.0, 100.0), 4..4);
        // A view past the end, as just after a search, is harmless.
        t.show(&[0], &sample::state(), true);
        t.pass(0.05, 5..9);
    }

    #[test]
    fn blocking_splits_the_tube_and_then_it_rests() {
        let mut t = new();
        let mut state = sample::state();
        t.show(&[0], &state, true);
        state.blocked.insert(t.world.apps[0].key.clone());
        t.show(&[0], &state, true);
        assert!(t.tube(0).changing());
        let before = stills(&t);
        (0..16).for_each(|_| _ = t.pass(0.05, ALL));
        assert!(more(stills(&t), &before)[0] >= 14);
        assert!(!t.tube(0).changing());
        let rest = stills(&t);
        (0..200).for_each(|_| _ = t.pass(0.05, ALL));
        assert_eq!(stills(&t), rest);
        assert_eq!((t.level(0, false), t.level(0, true)), (0, 0), "nothing goes through it");
        // With animations off it is simply blocked.
        t.show(&[0], &sample::state(), true);
        t.show(&[0], &state, false);
        assert!(!t.tube(0).changing());
    }

    #[test]
    fn an_app_that_is_not_there_yet_draws_nothing() {
        let world = Arc::new(World::default());
        let t = Traffic::new(world.clone(), Feed::start(world.clone(), || Duration::from_secs(9), move || world.clone()));
        let empty = Image::default().size();
        assert_eq!([t.still(1, 90.0, 1.0), t.attempt(1, 90.0, 1.0), t.hour(1, 90.0, 20.0, 1.0)].map(|i| i.size()), [empty; 3]);
        assert!(t.level(1, false) == 0 && !t.busy(1) && t.picture(1, true, 90, 1.0).is_none());
        t.turns(1);
    }

    #[test]
    fn without_traffic_nothing_moves() {
        let mut t = all_apps();
        t.state.blocked.clear();
        t.flows.iter_mut().for_each(|flow| flow.target = [0.0; 2]);
        (0..300).for_each(|_| _ = t.pass(0.02, ALL));
        let light = lights(&t);
        assert!(!t.pass(0.02, ALL));
        assert_eq!(lights(&t), light);
    }

    #[test]
    fn still_tubes_keep_amount_and_blocked_state() {
        let mut t = all_apps();
        t.time = 1.5;
        assert!(t.tube(4).trying());
        t.calm(true);
        assert!(t.tube(4).blocked && !t.tube(4).trying());
        assert!(t.level(0, false) > t.level(7, false));
        t.flows[0].target = [0.2; 2];
        t.news(ALL);
        assert_eq!(t.flows[0].power, [0.2; 2]);
    }
}

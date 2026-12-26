//! What each app's traffic looks like right now, and which pictures have to be drawn
//! again. Only the light inside the tubes moves; it stops when nobody can see it.

use std::{ops::Range, rc::Rc, sync::Arc};

use slint::{Image, Model, ModelRc, VecModel};

use crate::{
    book::{App, State, World},
    feed::{Feed, Health},
    glass::{self, SPLIT, TRY, Tone, Tube},
};

/// Above this much traffic, a light moves in every frame; below it, in every second or
/// third. Quiet lights are slow, so nobody sees the difference.
const BUSY: f32 = 0.4;
/// The height of a row.
const ROW: f32 = 46.0;
/// Seconds in which a tube gets most of the way to a new amount.
const EASE: f64 = 0.4;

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
    /// How much the tube shows, on its way to the newest amount, and what the still part
    /// was last drawn with.
    power: f32,
    target: f32,
    drawn: f32,
    /// From 0, lying still, to 1, moving.
    pace: f32,
    /// How many lights have gone by. Counted on, so a new speed never makes one jump.
    lights: f64,
    /// Seconds since it was last blocked or allowed. None when that is long over.
    since: Option<f64>,
    /// The last picture showed something that has to be cleared up.
    unsettled: bool,
    tone: Tone,
    still: Turn,
    light: Turn,
}

impl Flow {
    fn new(app: &App) -> Self {
        Self {
            power: app.power,
            target: app.power,
            drawn: app.power,
            pace: f32::from(app.stirs),
            lights: 1000.0,
            since: None,
            unsettled: false,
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
    frames: usize,
    range: usize,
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
}

impl Traffic {
    pub fn new(world: Arc<World>, feed: Feed<Arc<World>>) -> Self {
        Self {
            flows: world.apps.iter().map(Flow::new).collect(),
            world,
            time: 0.0,
            frames: 0,
            range: 0,
            shown: Vec::new(),
            tops: Vec::new(),
            state: State::default(),
            feed,
            fresh: false,
            calm: false,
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
    pub fn show(&mut self, shown: &[usize], state: &State, range: usize, moving: bool) {
        if self.shown == shown && self.state == *state && self.range == range {
            return;
        }
        for (app, flow) in self.world.apps.iter().zip(&mut self.flows) {
            if self.state.blocks(app) != state.blocks(app) {
                flow.since = (moving && range == 0 && !self.calm).then_some(0.0);
            }
            flow.still.again();
            flow.light.again();
        }
        (self.shown, self.state, self.range) = (shown.to_vec(), state.clone(), range);
    }

    /// Gives every tube its colour.
    pub fn dye(&mut self, tones: impl Iterator<Item = Tone>) {
        for (flow, tone) in self.flows.iter_mut().zip(tones) {
            if flow.tone != tone {
                flow.tone = tone;
                flow.still.again();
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
        let flow = &self.flows[app];
        Tube {
            app,
            power: flow.power,
            incoming: self.world.apps[app].incoming,
            blocked: self.blocked(app),
            tone: flow.tone,
            time: (self.time % f64::from(TRY.0)) as f32,
            since: flow.since.map_or(f32::MAX, |s| s as f32),
            gone: flow.lights.floor() as i64,
            part: flow.lights.fract() as f32,
            calm: self.calm,
        }
    }

    /// The still part of a row: the empty tube, or a line for Today and This week.
    pub fn still(&self, app: usize, w: f32, h: f32, s: f32) -> Image {
        let Some(of) = self.world.apps.get(app) else { return Image::default() };
        if self.range == 0 {
            return self.tube(app).still(w, s);
        }
        glass::line(&of.levels[self.range - 1], self.blocked(app), w, h, s)
    }

    /// Nothing is known to go through it, or it is not known at all, so there is no light
    /// in it. The window may ask about an app before the first look at the PC is done.
    fn empty(&self, app: usize) -> bool {
        self.flows.get(app).is_none_or(|flow| self.world.live.is_some() && flow.power == 0.0)
    }

    pub fn light(&self, app: usize, w: f32, s: f32) -> Image {
        if self.empty(app) { Image::default() } else { self.tube(app).light(w, s) }
    }

    pub fn light_rows(&self, app: usize, s: f32) -> i32 {
        if self.empty(app) { 0 } else { self.tube(app).light_rows(s) as i32 }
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
                None => self.flows.push(Flow::new(app)),
            }
            // Lines of history change only now and then.
            let old = self.world.apps.get(i);
            if self.range != 0 && old.is_some_and(|old| old.levels != app.levels) {
                self.flows[i].still.again();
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
                (flow.power, flow.drawn) = (flow.target, flow.target);
                flow.still.again();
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

    /// Moves time on and asks for new pictures of the rows in `view` that look different
    /// now. Quiet apps move in one of `turns` frames.
    /// Returns whether anything is moving.
    pub fn pass(&mut self, seconds: f64, turns: usize, view: Range<usize>) -> bool {
        self.listen();
        self.time += seconds;
        self.frames += 1;
        let mut moving = false;
        if self.range != 0 {
            return moving;
        }
        let rows = view.start.min(self.shown.len())..view.end.min(self.shown.len());
        // Quiet apps take turns, neighbours together: few and small areas to redraw.
        let quiet = |app: &usize| !self.blocked(*app) && self.flows[*app].power <= BUSY;
        let quiet_apps = self.shown[rows.clone()].iter().filter(|app| quiet(app)).count();
        let mut place = 0;
        for row in rows {
            let app = self.shown[row];
            let blocked = self.blocked(app);
            let mut my_turn = true;
            if !blocked && self.flows[app].power <= BUSY {
                my_turn = place * turns / quiet_apps == self.frames % turns;
                place += 1;
            }
            let stirs = f32::from(self.world.apps[app].stirs);
            let flow = &mut self.flows[app];
            if flow.pace != stirs {
                flow.pace += (stirs - flow.pace) * (1.0 - (-seconds / EASE).exp()) as f32;
                if (stirs - flow.pace).abs() < 0.01 {
                    flow.pace = stirs;
                }
            }
            if flow.power != flow.target {
                let ease = 1.0 - (-seconds / EASE).exp();
                flow.power += (flow.target - flow.power) * ease as f32;
                if (flow.target - flow.power).abs() < 0.003 {
                    flow.power = flow.target;
                }
                flow.light.again();
                // The still part is a faint glow: small steps cannot be seen.
                if (flow.power - flow.drawn).abs() > 0.03 || flow.power == flow.target {
                    flow.drawn = flow.power;
                    flow.still.again();
                }
            }
            let before = flow.since;
            flow.since = before.map(|s| s + seconds).filter(|&s| s < f64::from(SPLIT));
            let tube = self.tube(app);
            let speed = f64::from(tube.speed());
            let busy = tube.changing() || tube.trying();
            let flow = &mut self.flows[app];
            let pace = if busy { 1.0 } else { flow.pace };
            flow.lights += speed * seconds * f64::from(pace);
            // Once more after it has split or joined, for the last picture.
            if before.is_some() {
                flow.still.again();
            }
            if busy || flow.unsettled || before.is_some() || (!blocked && flow.power > 0.0 && pace > 0.0 && my_turn) {
                flow.light.again();
            }
            flow.unsettled = busy;
            let flows = !blocked && flow.power > 0.0 && (pace > 0.0 || stirs > 0.0);
            moving |= busy || before.is_some() || flows || flow.power != flow.target;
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
        t.show(&all, &sample::state(), 0, true);
        // Between two tries of the blocked app nothing in its tube moves.
        t.pass(3.5, 3, ALL);
        t.pass(0.05, 3, ALL);
        t
    }

    #[test]
    fn only_what_moves_is_drawn_again() {
        let mut t = all_apps();
        let (still, light) = (stills(&t), lights(&t));
        (0..12).for_each(|_| _ = t.pass(0.05, 3, ALL));
        assert_eq!(stills(&t), still, "empty tubes stay as they are");
        assert_eq!(more(lights(&t), &light), [12, 12, 4, 4, 0, 4, 4, 4]);
    }

    #[test]
    fn only_a_new_colour_is_drawn_again() {
        let mut t = all_apps();
        t.dye([Tone::Through; 8].into_iter());
        let (still, light) = (stills(&t), lights(&t));
        t.dye([Tone::Through; 8].into_iter());
        assert_eq!((stills(&t), lights(&t)), (still.clone(), light.clone()));
        t.dye([Tone::Through, Tone::Around].into_iter());
        assert_eq!(more(stills(&t), &still)[..3], [0, 1, 0]);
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
    }

    #[test]
    fn only_rows_in_view_are_drawn_again() {
        let mut t = all_apps();
        let light = lights(&t);
        (0..12).for_each(|_| _ = t.pass(0.05, 3, 1..4));
        assert_eq!(more(lights(&t), &light), [0, 12, 4, 4, 0, 0, 0, 0]);
        // A view past the end, as just after a search, is harmless.
        t.show(&[0], &sample::state(), 0, true);
        t.pass(0.05, 3, 5..9);
    }

    #[test]
    fn blocking_splits_the_tube_and_then_it_rests() {
        let mut t = new();
        let mut state = sample::state();
        t.show(&[0], &state, 0, true);
        state.blocked.insert(t.world.apps[0].key.clone());
        t.show(&[0], &state, 0, true);
        assert!(t.tube(0).changing());
        let before = stills(&t);
        (0..16).for_each(|_| _ = t.pass(0.05, 3, ALL));
        assert!(more(stills(&t), &before)[0] >= 14);
        assert!(!t.tube(0).changing());
        let rest = stills(&t);
        (0..200).for_each(|_| _ = t.pass(0.05, 3, ALL));
        assert_eq!(stills(&t), rest);
        // With animations off it is simply blocked.
        t.show(&[0], &sample::state(), 0, true);
        t.show(&[0], &state, 0, false);
        assert!(!t.tube(0).changing());
    }

    /// A real app's light moves only while it opens connections.
    #[test]
    fn an_app_that_is_not_there_yet_draws_nothing() {
        let world = Arc::new(World::default());
        let mut t = Traffic::new(world.clone(), Feed::start(world.clone(), || Duration::from_secs(9), move || world.clone()));
        for range in 0..3 {
            t.range = range;
            let empty = Image::default().size();
            assert_eq!([t.still(1, 90.0, 20.0, 1.0), t.light(1, 90.0, 1.0), t.hour(1, 90.0, 20.0, 1.0)].map(|i| i.size()), [empty; 3]);
            assert_eq!(t.light_rows(1, 1.0), 0);
            t.turns(1);
        }
    }

    #[test]
    fn a_light_comes_to_rest_and_costs_nothing() {
        let mut t = all_apps();
        let mut world = World::clone(&t.world);
        world.apps.iter_mut().for_each(|app| app.stirs = false);
        t.state.blocked.clear();
        t.world = Arc::new(world);
        (0..300).for_each(|_| _ = t.pass(0.02, 2, ALL));
        let (light, lights) = (lights(&t), t.flows[0].lights);
        (0..50).for_each(|_| _ = t.pass(0.02, 2, ALL));
        assert_eq!(more(self::lights(&t), &light), [0; 8]);
        assert!(!t.pass(0.02, 2, ALL));
        assert_eq!(t.flows[0].lights, lights);
    }

    #[test]
    fn history_does_not_move() {
        let mut t = new();
        t.show(&[0, 1], &sample::state(), 1, true);
        let before = (stills(&t), lights(&t));
        t.pass(1.0, 3, ALL);
        assert_eq!((stills(&t), lights(&t)), before);
    }

    /// The same moment looks the same, however many frames it took to get there.
    #[test]
    fn late_frames_end_up_in_the_same_place() {
        let (mut even, mut late) = (all_apps(), all_apps());
        (0..60).for_each(|_| _ = even.pass(0.02, 2, ALL));
        (0..10).for_each(|_| _ = late.pass(0.12, 2, ALL));
        for (a, b) in even.flows.iter().zip(&late.flows) {
            assert!((a.lights - b.lights).abs() < 1e-4);
        }
    }

    #[test]
    fn a_new_amount_never_makes_the_light_jump() {
        let mut t = all_apps();
        (0..200).for_each(|_| _ = t.pass(0.02, 2, ALL));
        for target in [1.0, 0.1, 0.9, 0.0, 0.6] {
            t.flows[1].target = target;
            for _ in 0..50 {
                let (lights, power) = (t.flows[1].lights, t.flows[1].power);
                t.pass(0.02, 2, ALL);
                let moved = (t.flows[1].lights - lights) * 230.0;
                assert!((0.0..3.0).contains(&moved), "{moved} units in one frame");
                assert!((t.flows[1].power - power).abs() < 0.06);
            }
        }
    }

    #[test]
    fn after_days_it_still_moves_evenly() {
        let mut t = all_apps();
        t.flows[0].lights = 30.0 * 86_400.0;
        let before = t.tube(0);
        t.pass(0.02, 2, ALL);
        let after = t.tube(0);
        let moved = (after.gone - before.gone) as f32 + after.part - before.part;
        assert!((moved - 0.02 * after.speed()).abs() < 1e-5);
    }

    #[test]
    fn still_tubes_keep_amount_and_blocked_state() {
        let mut t = all_apps();
        t.time = 1.5;
        assert!(t.tube(4).trying());
        t.calm(true);
        assert!(t.tube(4).blocked && !t.tube(4).trying());
        assert!(t.tube(0).power > t.tube(7).power);
        let still = stills(&t);
        t.flows[0].target = 0.2;
        t.news(ALL);
        assert_eq!(t.flows[0].power, 0.2);
        assert_eq!(more(stills(&t), &still)[..2], [1, 0]);
    }
}

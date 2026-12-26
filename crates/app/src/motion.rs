//! When the light in the tubes moves. It follows the screen, at about 60 a second, as long
//! as anyone can see it, and otherwise stops. If the computer can't keep up it stops too, as
//! still bars, and slowly tries again. There is nothing in between: a changing pace is what
//! looks broken.

use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use slint::{ComponentHandle, PhysicalSize, Timer, TimerMode, Weak};

use crate::{Glass, MainWindow, Shared, Theme, glass, visible};

/// Seconds between two looks at whether there is time to move again.
const RESTING: f64 = 0.1;

#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub enum Rate {
    Still,
    Full,
}

/// Decides how much movement the computer can keep up with.
pub struct Pace {
    pub rate: Rate,
    /// Goes up by one for a late frame and slowly down for good ones, so one hiccup
    /// changes nothing.
    strain: f32,
    /// Seconds without strain, how many are needed to go up, and since the last way up.
    calm: f64,
    need: f64,
    since_up: f64,
}

const FIRST_WAIT: f64 = 5.0;
const LONGEST_WAIT: f64 = 60.0;

impl Default for Pace {
    fn default() -> Self {
        let (calm, since_up) = (0.0, f64::MAX);
        Self { rate: Rate::Full, strain: 0.0, calm, need: FIRST_WAIT, since_up }
    }
}

impl Pace {
    /// One frame, `seconds` after the one before.
    pub fn frame(&mut self, seconds: f64, late: bool) {
        self.since_up += seconds;
        self.strain = if late { self.strain + 1.0 } else { (self.strain - 0.1).max(0.0) };
        self.calm = if self.strain > 2.0 { 0.0 } else { self.calm + seconds };
        if self.strain >= 5.0 && self.rate == Rate::Full {
            // Going up did not last: wait longer before the next try.
            if self.since_up < 10.0 {
                self.need = (self.need * 2.0).min(LONGEST_WAIT);
            }
            self.go(Rate::Still);
        } else if self.rate != Rate::Full && self.calm >= self.need {
            self.go(Rate::Full);
            self.since_up = 0.0;
        } else if self.rate == Rate::Full && self.calm >= LONGEST_WAIT {
            self.need = FIRST_WAIT;
        }
    }

    fn go(&mut self, rate: Rate) {
        (self.rate, self.strain, self.calm) = (rate, 0.0, 0.0);
    }
}

/// How many screen refreshes one frame takes, for the rate closest to 60 a second. Whole
/// ones only: 60 a second on a 100 Hz screen would be uneven, and uneven looks jerky.
fn refreshes(refresh: f64) -> f64 {
    (1.0 / 60.0 / refresh).round().max(1.0)
}

struct Mover {
    window: Weak<MainWindow>,
    traffic: Shared,
    timer: Timer,
    pace: Pace,
    /// A moment just after the screen was refreshed, and the seconds between two.
    screen: (Instant, f64),
    /// Seconds between two frames now, and when the next one is due.
    frame: f64,
    due: Instant,
    /// The moment the last picture showed.
    last: Option<Instant>,
    waited: u8,
    size: PhysicalSize,
    /// Nothing moved at the last look.
    idle: bool,
    /// Screen pixels that all lights have moved, up to one full round.
    moved: i32,
}

impl Mover {
    /// The last moment on the screen's beat that is not after `now`, and the next one.
    fn beat(&self, now: Instant) -> (Instant, Instant) {
        let since = now.saturating_duration_since(self.screen.0).as_secs_f64();
        let at = |n: f64| self.screen.0 + Duration::from_secs_f64(n * self.frame);
        let n = (since / self.frame).floor();
        (at(n), at(n + 1.0))
    }

    fn wait(&self, now: Instant) {
        let wait = self.due.saturating_duration_since(now).as_secs_f64() * 1000.0;
        self.timer.set_interval(Duration::from_millis(wait.ceil().max(1.0) as u64));
    }

    fn step(&mut self) {
        let Some(window) = self.window.upgrade() else { return };
        let now = Instant::now();
        // Clicks, keys and scrolling first. Time goes on, so nothing is lost.
        if visible::input_waiting() && self.waited < 2 {
            self.waited += 1;
            self.timer.set_interval(Duration::from_millis(3));
            return;
        }
        self.waited = 0;
        let late = now.saturating_duration_since(self.due).as_secs_f64() > self.frame;
        // While it is being resized everything is drawn again. That says nothing about
        // the tubes.
        let size = window.window().size();
        if size == self.size && self.last.is_some() {
            self.pace.frame(self.frame, late);
        }
        self.size = size;

        let refresh = self.screen.1;
        self.frame = match self.pace.rate {
            Rate::Still => RESTING,
            Rate::Full => refreshes(refresh) * refresh,
        };
        let glass = window.global::<Glass>();
        // A timer may be a moment early.
        let (shown, mut next) = self.beat(now + Duration::from_millis(1));
        let mut traffic = self.traffic.borrow_mut();
        traffic.calm(self.pace.rate == Rate::Still);
        glass.set_resting(self.pace.rate == Rate::Still);
        #[cfg(feature = "trial")]
        crate::trial::paced(self.pace.rate);
        if self.pace.rate != Rate::Still {
            // Real time, so a late frame shows the light where it should be by then. After
            // a long stop it goes on from where it was.
            let passed = self.last.map_or(0.0, |last| shown.saturating_duration_since(last).as_secs_f64());
            let view = crate::in_view(&window, &traffic);
            self.idle = !traffic.pass(passed.min(0.15), view);
            if !self.idle {
                // A late frame goes as far as the ones it stands for, in whole steps.
                let frames = (passed.min(0.15) / self.frame).round().max(1.0) as i32;
                let scale = window.window().scale_factor();
                self.moved = (self.moved + frames * glass::stride(scale, self.frame)) % glass::period(scale);
                glass.set_moved(self.moved);
            }
            #[cfg(feature = "trial")]
            if !self.idle {
                crate::trial::stepped(self.due, self.frame, self.pace.rate == Rate::Full);
            }
        }
        drop(traffic);
        if self.idle {
            // Nothing moves, so a slow look for something new is enough. As soon as
            // something does, every frame counts again.
            next += Duration::from_secs_f64((RESTING - self.frame).max(0.0));
        }
        (self.last, self.due) = (Some(shown), next);
        self.wait(now);
    }
}

/// Starts it. All that is left when the window is out of sight is one short question to
/// Windows a second.
pub fn start(window: &MainWindow, traffic: Shared) -> Timer {
    let now = Instant::now();
    let mover = Rc::new(RefCell::new(Mover {
        window: window.as_weak(),
        traffic,
        timer: Timer::default(),
        pace: Pace::default(),
        screen: (now, 1.0 / 60.0),
        frame: 1.0 / 60.0,
        due: now,
        last: None,
        waited: 0,
        idle: false,
        moved: 0,
        size: PhysicalSize::default(),
    }));
    let look = move |window: &MainWindow| {
        crate::mark::keep(window.window());
        let motion = visible::animations_on();
        window.global::<Theme>().set_motion(motion);
        let seen = visible::can_be_seen(window.window());
        crate::live::watched(seen);
        let go = motion && seen && window.get_lively();
        let mut m = mover.borrow_mut();
        if go {
            // The old beat goes on unless there is a better one, so that nothing hops.
            if let Some((every, moment)) = visible::screen_beat(window.window()) {
                m.screen = (moment.unwrap_or(m.screen.0), every);
            }
        }
        if go && !m.timer.running() {
            (m.last, m.due) = (None, Instant::now());
            // The timer owns the mover weakly, or neither would ever go away.
            let again = Rc::downgrade(&mover);
            m.timer.start(TimerMode::Repeated, Duration::from_millis(1), move || {
                if let Some(mover) = again.upgrade() {
                    mover.borrow_mut().step();
                }
            });
        } else if !go {
            m.timer.stop();
        }
        if !motion {
            m.traffic.borrow_mut().calm(true);
            window.global::<Glass>().set_resting(true);
        }
        let news = seen && {
            let mut traffic = m.traffic.borrow_mut();
            let view = crate::in_view(window, &traffic);
            traffic.news(view)
        };
        drop(m);
        if news {
            window.invoke_refresh();
        }
    };
    look(window);
    let beat = Timer::default();
    let weak = window.as_weak();
    beat.start(TimerMode::Repeated, Duration::from_secs(1), move || {
        if let Some(window) = weak.upgrade() {
            look(&window);
        }
    });
    beat
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `seconds` where frames are late if `late` says so, and returns each new rate.
    fn run(pace: &mut Pace, seconds: f64, late: impl Fn(Rate, u32) -> bool) -> Vec<Rate> {
        let (mut time, mut n, mut rates) = (0.0, 0, Vec::new());
        while time < seconds {
            let each = [RESTING, 0.02][pace.rate as usize];
            let before = pace.rate;
            pace.frame(each, late(before, n));
            if pace.rate != before {
                rates.push(pace.rate);
            }
            time += each;
            n += 1;
        }
        rates
    }

    #[test]
    fn a_few_late_frames_change_nothing() {
        let mut pace = Pace::default();
        assert!(run(&mut pace, 60.0, |_, n| n % 20 == 0).is_empty());
        assert!(run(&mut pace, 0.06, |_, _| true).is_empty(), "three in a row");
    }

    #[test]
    fn stops_quickly_and_tries_again_slowly() {
        let mut pace = Pace::default();
        assert_eq!(run(&mut pace, 0.5, |_, _| true), [Rate::Still]);
        assert!(run(&mut pace, 4.0, |_, _| false).is_empty());
        assert_eq!(run(&mut pace, 1.5, |_, _| false), [Rate::Full]);
    }

    #[test]
    fn does_not_flip_back_and_forth() {
        // Resting is fine, moving is always too much.
        let mut pace = Pace::default();
        let rates = run(&mut pace, 600.0, |rate, _| rate == Rate::Full);
        assert!(rates.len() <= 30, "{} changes in ten minutes", rates.len());
        let mut pace = Pace::default();
        run(&mut pace, 300.0, |rate, _| rate == Rate::Full);
        let later = run(&mut pace, 300.0, |rate, _| rate == Rate::Full);
        assert!(later.len() <= 12, "{} changes in the next five", later.len());
    }

    #[test]
    fn every_screen_gets_whole_refreshes_near_60() {
        for hz in [50.0f64, 60.0, 75.0, 90.0, 100.0, 120.0, 144.0, 165.0, 240.0] {
            let rate = hz / refreshes(1.0 / hz);
            assert!((45.0..=75.0).contains(&rate), "{hz} Hz gives {rate}");
        }
        assert_eq!(refreshes(1.0 / 100.0), 2.0);
        assert_eq!(refreshes(1.0 / 59.94), 1.0);
    }
}

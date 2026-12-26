//! The small helper that counts data per app, and the window's side of it.
//!
//! Only the helper runs as administrator, because Windows tells only administrators how
//! much each program sends. It writes numbers into a pipe that the window made and does
//! nothing else: it reads nothing from the pipe, so there is nothing to tell it. When the
//! window closes the pipe, or ends in any way, the helper ends too.

pub mod leftover;
pub mod modest;
#[cfg(not(feature = "trial"))]
pub mod session;
pub mod wire;
pub mod window;

/// The helper's file, beside the window's.
pub const HELPER_FILE: &str = "alefwall-counter.exe";

/// The pipe for one window, one time.
pub fn pipe_name(window: u32, once: &str) -> String {
    format!(r"\\.\pipe\alefwall-count-{window}-{once}")
}

/// Windows gives a running total of the events it dropped. This tells how many are new.
#[derive(Default)]
pub struct Dropped(u32);

impl Dropped {
    /// No answer counts as one, because then nobody knows whether all came through.
    pub fn since_last(&mut self, total: Option<u32>) -> u32 {
        let Some(total) = total else { return 1 };
        let before = std::mem::replace(&mut self.0, total);
        total.saturating_sub(before)
    }
}

/// Why the helper ended, as its exit code.
pub mod ended {
    pub const NORMALLY: i32 = 0;
    pub const NOT_FROM_A_WINDOW: i32 = 2;
    pub const WRONG_WINDOW: i32 = 3;
    pub const NOT_ALLOWED: i32 = 4;
    pub const NO_EVENTS: i32 = 5;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_events_are_told_once() {
        let mut dropped = Dropped::default();
        let told: Vec<_> = [Some(0), Some(7), Some(7), None, Some(9)].map(|total| dropped.since_last(total)).into();
        assert_eq!(told, [0, 7, 0, 1, 2]);
    }
}

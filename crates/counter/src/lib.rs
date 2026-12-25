//! The small helper that counts data per app, and the window's side of it.
//!
//! Only the helper runs as administrator, because Windows tells only administrators how
//! much each program sends. It writes numbers into a pipe that the window made and does
//! nothing else: it reads nothing from the pipe, so there is nothing to tell it. When the
//! window closes the pipe, or ends in any way, the helper ends too.

pub mod leftover;
pub mod wire;
pub mod window;

/// The helper's file, beside the window's.
pub const HELPER_FILE: &str = "alefwall-counter.exe";

/// The pipe for one window, one time.
pub fn pipe_name(window: u32, once: &str) -> String {
    format!(r"\\.\pipe\alefwall-count-{window}-{once}")
}

/// Why the helper ended, as its exit code.
pub mod ended {
    pub const NORMALLY: i32 = 0;
    pub const NOT_FROM_A_WINDOW: i32 = 2;
    pub const WRONG_WINDOW: i32 = 3;
    pub const NOT_ALLOWED: i32 = 4;
    pub const NO_EVENTS: i32 = 5;
}

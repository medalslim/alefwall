//! "Pause for 5 minutes": one click, and blocking comes back by itself. A program that could
//! click it again and again would have turned Alefwall off, so it works once an hour.
//! Longer pauses need Windows' permission, which is asked for elsewhere.

pub const MINUTES: u64 = 5;
const BETWEEN: u64 = 60 * 60;

/// Times are seconds of a clock that only goes forward. Nothing of this is saved, so blocking
/// is also back after a restart.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pause {
    until: Option<u64>,
    /// When the last short one began.
    short: Option<u64>,
}

/// Seconds until the next short pause.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooSoon(pub u64);

impl Pause {
    pub fn short(&mut self, now: u64) -> Result<(), TooSoon> {
        if let Some(wait) = self.short.map(|then| (then + BETWEEN).saturating_sub(now)).filter(|wait| *wait > 0) {
            return Err(TooSoon(wait));
        }
        (self.short, self.until) = (Some(now), Some(now + MINUTES * 60));
        Ok(())
    }

    /// Only after Windows has asked an administrator.
    pub fn long(&mut self, now: u64, seconds: u64) {
        self.until = Some(now.saturating_add(seconds));
    }

    pub fn resume(&mut self) {
        self.until = None;
    }

    /// Seconds left, or None if it isn't paused.
    pub fn left(&self, now: u64) -> Option<u64> {
        self.until.and_then(|until| until.checked_sub(now)).filter(|left| *left > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_ends_by_itself_and_works_once_an_hour() {
        let mut pause = Pause::default();
        assert_eq!(pause.left(100), None);
        pause.short(100).unwrap();
        assert_eq!((pause.left(100), pause.left(399), pause.left(400)), (Some(300), Some(1), None));
        assert_eq!(pause.short(150), Err(TooSoon(3550)), "not longer by clicking again");
        assert_eq!(pause.left(150), Some(250));
        assert_eq!(pause.short(3699), Err(TooSoon(1)));
        pause.short(3700).unwrap();
        pause.resume();
        assert_eq!(pause.left(3701), None);
        assert!(pause.short(3702).is_err(), "resuming early does not give another one");
        pause.long(3702, 1800);
        assert_eq!(pause.left(5501), Some(1));
        pause.long(u64::MAX - 1, 10);
        assert_eq!(pause.left(u64::MAX - 1), Some(1));
    }
}

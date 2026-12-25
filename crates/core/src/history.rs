//! One hour of traffic for one app, in a fixed amount of memory (under 4 KB).

const STEP: u64 = 10; // seconds
const POINTS: usize = 360; // one hour
const FINE_POINTS: usize = 60; // one minute, second by second

/// A ring of totals. `newest` is the number of the latest time slot.
struct Ring<const N: usize> {
    slots: [u64; N],
    newest: u64,
}

impl<const N: usize> Ring<N> {
    const fn new() -> Self {
        Self {
            slots: [0; N],
            newest: 0,
        }
    }

    /// Empties the slots for time that passed without traffic.
    fn move_to(&mut self, slot: u64) {
        for passed in (self.newest + 1..=slot).rev().take(N) {
            self.slots[(passed % N as u64) as usize] = 0;
        }
        self.newest = self.newest.max(slot);
    }

    fn add(&mut self, slot: u64, bytes: u64) {
        self.move_to(slot);
        if slot + N as u64 > self.newest {
            let total = &mut self.slots[(slot % N as u64) as usize];
            *total = total.saturating_add(bytes);
        }
    }

    fn oldest_first(&self) -> impl Iterator<Item = u64> + '_ {
        (1..=N as u64).map(|i| self.slots[((self.newest + i) % N as u64) as usize])
    }
}

pub struct History {
    hour: Ring<POINTS>,
    /// Only kept while the app's details are open.
    minute: Option<Ring<FINE_POINTS>>,
}

impl Default for History {
    fn default() -> Self {
        Self {
            hour: Ring::new(),
            minute: None,
        }
    }
}

impl History {
    pub fn details_open(&mut self, open: bool) {
        self.minute = open.then(|| self.minute.take().unwrap_or(Ring::new()));
    }

    /// Adds traffic at a time in seconds from any fixed start.
    pub fn add(&mut self, second: u64, bytes: u64) {
        self.hour.add(second / STEP, bytes);
        if let Some(minute) = &mut self.minute {
            minute.add(second, bytes);
        }
    }

    /// The hour up to `second` as `count` totals, oldest first, for a graph.
    pub fn bars(&mut self, second: u64, count: usize) -> Vec<u64> {
        self.hour.move_to(second / STEP);
        let points: Vec<_> = self.hour.oldest_first().collect();
        points
            .chunks(POINTS.div_ceil(count.max(1)))
            .map(|c| c.iter().sum())
            .collect()
    }

    /// The last minute, second by second, if details are open.
    pub fn last_minute(&mut self, second: u64) -> Option<Vec<u64>> {
        let minute = self.minute.as_mut()?;
        minute.move_to(second);
        Some(minute.oldest_first().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_is_fixed_and_small() {
        assert!(size_of::<History>() < 4096);
    }

    #[test]
    fn keeps_one_hour_and_forgets_older() {
        let mut history = History::default();
        history.add(5, 1_000);
        history.add(3_000, 7);
        assert_eq!(history.bars(3_599, 36).iter().sum::<u64>(), 1_007);
        assert_eq!(history.bars(3_600, 36).iter().sum::<u64>(), 7);
        assert_eq!(history.bars(1_000_000, 36), vec![0; 36]);
        history.add(5, 9); // far too late to count
        assert_eq!(history.bars(1_000_000, 36), vec![0; 36]);
    }

    #[test]
    fn newest_bar_is_last_and_seconds_only_with_details() {
        let mut history = History::default();
        assert_eq!(history.last_minute(0), None);
        history.details_open(true);
        history.add(3_599, 50);
        assert_eq!(history.bars(3_599, 36)[35], 50);
        assert_eq!(history.last_minute(3_600).unwrap()[58], 50);
        history.details_open(false);
        assert_eq!(history.last_minute(3_600), None);
    }
}

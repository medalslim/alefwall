//! Whether an app goes online again and again after the same time, from the minutes in the history.
//! Nothing more is saved for it. Nobody notes who used an app, so nothing here says "by itself".

use crate::diary::{Diary, HOURS_KEPT, OTHERS, hour};

/// Shorter breaks belong to one time online, and a PC that is on is never silent for longer.
const BREAK: u64 = 10;
/// Fewer similar times between two starts are no pattern. It takes one start more than that.
const FEWEST: usize = 3;
/// More often than this is just being online.
const SHORTEST: u64 = 30;

/// One bit for each minute.
struct Minutes(Vec<u64>);

impl Minutes {
    fn has(&self, minute: u64) -> bool {
        self.0[(minute / 60) as usize] >> (minute % 60) & 1 == 1
    }
}

impl Diary {
    /// After about how many minutes this app goes online again, if that is clear. What happened
    /// while the PC was off or asleep isn't known, so only the time between two starts counts in
    /// which some app was online all along.
    pub fn often(&self, key: &str, now: u64) -> Option<u64> {
        let page = self.page(key).filter(|_| key != OTHERS)?;
        let from = (hour(now) + 1).saturating_sub(HOURS_KEPT);
        let (mut online, mut awake) = (Minutes(vec![0; HOURS_KEPT as usize]), Minutes(vec![0; HOURS_KEPT as usize]));
        page.hours_in(from, hour(now)).for_each(|(hour, bits)| online.0[(hour - from) as usize] = bits);
        for (_, page) in self.apps() {
            page.hours_in(from, hour(now)).for_each(|(hour, bits)| awake.0[(hour - from) as usize] |= bits);
        }

        let (mut gaps, mut busy) = (Vec::new(), 0);
        let (mut last_awake, mut since) = (None, 0);
        let (mut last_online, mut start, mut minutes, mut later) = (None, None, 0, 0);
        for at in (0..=now - u64::from(from) * 60).filter(|&at| awake.has(at)) {
            if last_awake.is_none_or(|last| at - last > BREAK) {
                since = at;
                start = None;
            }
            last_awake = Some(at);
            later += 1;
            if !online.has(at) {
                continue;
            }
            if last_online.is_none_or(|last| at - last > BREAK) {
                if let Some(start) = start {
                    gaps.push(at - start);
                    busy += minutes;
                }
                // It can have begun before anybody was there to see it.
                start = (at - since > BREAK).then_some(at);
                (minutes, later) = (0, 0);
            }
            last_online = Some(at);
            minutes += 1;
        }

        gaps.sort_unstable();
        let middle = *gaps.get(gaps.len() / 2)?;
        let alike: Vec<_> = gaps.iter().copied().filter(|gap| gap.abs_diff(middle) <= (middle / 10).max(3)).collect();
        let usual = alike.iter().sum::<u64>() / alike.len() as u64;
        let clear = alike.len() >= FEWEST && alike.len() * 5 >= gaps.len() * 4 && usual >= SHORTEST;
        // Not if it is online most of the time, or should have been again long ago.
        (clear && busy * 2 <= gaps.iter().sum::<u64>() && later * 2 <= usual * 3).then_some(usual)
    }
}

/// "about every 12 hours".
pub fn words(minutes: u64) -> String {
    let hours = (minutes + 30) / 60;
    match hours {
        _ if minutes < 55 => format!("about every {} minutes", (minutes + 2) / 5 * 5),
        _ if minutes <= 65 => "about every hour".into(),
        _ if minutes < 105 => format!("about every {} minutes", (minutes + 5) / 10 * 10),
        23..=25 => "about once a day".into(),
        47..=49 => "about every 2 days".into(),
        _ => format!("about every {hours} hours"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 1440;
    const NOW: u64 = 224_000_640 + 8 * DAY - 1;
    const FIRST: u64 = NOW + 1 - 8 * DAY;

    /// A PC that is on whenever this says so, and an app that starts at these minutes for a while.
    fn week(on: impl Fn(u64) -> bool, starts: impl IntoIterator<Item = u64>, long: u64) -> Diary {
        let mut diary = Diary::default();
        (FIRST..=NOW).step_by(5).filter(|at| on(at - FIRST)).for_each(|at| _ = diary.mark("pc", "", "PC", at));
        let all = starts.into_iter().flat_map(|start| (start..start + long).map(|at| FIRST + at));
        all.filter(|at| *at <= NOW && on(at - FIRST)).for_each(|at| _ = diary.mark("a", "", "A", at));
        diary
    }

    fn every(step: u64) -> impl Iterator<Item = u64> {
        (100..8 * DAY).step_by(step as usize)
    }

    #[test]
    fn a_clear_rhythm_is_told() {
        for step in [30, 45, 60, 180, 720, DAY] {
            assert_eq!(week(|_| true, every(step), 2).often("a", NOW), Some(step));
        }
        // A few minutes sooner or later.
        let loose = every(300).enumerate().map(|(n, at)| at + [0, 14, 5, 9][n % 4]);
        assert!(week(|_| true, loose, 3).often("a", NOW).unwrap().abs_diff(300) <= 5);
        // Once in between is no matter, if there are many.
        assert_eq!(week(|_| true, every(360).chain([5000]), 2).often("a", NOW), Some(360));
    }

    #[test]
    fn three_times_are_too_few() {
        let late = |times: u64| (0..times).map(move |n| 8 * DAY - 60 - n * 200);
        assert_eq!(week(|_| true, late(3), 2).often("a", NOW), None);
        assert_eq!(week(|_| true, late(4), 2).often("a", NOW), Some(200));
    }

    #[test]
    fn no_rhythm_where_there_is_none() {
        let any = (0..60u64).map(|n| n * 180 + n * n * 7919 % 170);
        assert_eq!(week(|_| true, any, 5).often("a", NOW), None);
        assert_eq!(week(|_| true, every(20), 2).often("a", NOW), None, "too often");
        assert_eq!(week(|_| true, every(120), 80).often("a", NOW), None, "online most of the time");
        assert_eq!(week(|_| true, [0], 8 * DAY).often("a", NOW), None, "always online");
        assert_eq!(week(|_| true, every(180).take_while(|at| *at < 5 * DAY), 2).often("a", NOW), None, "not any more");
        assert_eq!(week(|_| true, every(180), 2).often("b", NOW), None, "never seen");
        assert_eq!(Diary::default().often("a", NOW), None);
        assert_eq!(week(|_| true, every(180), 2).often("a", 7), None, "the clock went back");
    }

    #[test]
    fn what_happened_while_the_pc_slept_is_not_guessed() {
        let day = |at: u64| (8 * 60..23 * 60).contains(&(at % DAY));
        assert_eq!(week(day, every(180), 2).often("a", NOW), Some(180), "in the hours when it is on");
        // Each morning and evening. The nights are as long, but nobody saw them.
        assert_eq!(week(day, every(12 * 60), 2).often("a", NOW), None);
        // At each start of the PC, which says something about the PC and not about the app.
        assert_eq!(week(day, (0..8).map(|n| n * DAY + 8 * 60), 3).often("a", NOW), None);
        assert_eq!(week(|at| at % 180 < 120, every(180).map(|at| at - 100), 3).often("a", NOW), None, "short sleeps");
        assert_eq!(week(|at| at % 60 < 40, (20..8 * DAY).step_by(60), 3).often("a", NOW), None, "naps");
        // Once with the PC and once three hours later. The first can have begun before that.
        let twice = (0..8).flat_map(|n| [n * DAY + 8 * 60, n * DAY + 11 * 60]);
        assert_eq!(week(|at| (8 * 60..12 * 60).contains(&(at % DAY)), twice, 3).often("a", NOW), None);
        // It isn't late if the PC was off since.
        assert_eq!(week(|at| at < 6 * DAY, every(180), 2).often("a", NOW), Some(180));
    }

    #[test]
    fn many_programs_in_one_row_have_no_rhythm() {
        let mut diary = week(|_| true, [], 0);
        every(180).for_each(|at| _ = diary.mark(OTHERS, "", "Many", FIRST + at));
        assert_eq!(diary.often(OTHERS, NOW), None);
    }

    #[test]
    #[ignore = "measures"]
    fn what_it_costs() {
        let mut diary = week(|_| true, every(180), 2);
        for app in 0..1000 {
            (0..8 * 24).for_each(|hour| _ = diary.mark(&format!("app {app}"), "", "App", FIRST + hour * 60 + app % 60));
        }
        let begin = std::time::Instant::now();
        (0..100).for_each(|_| assert_eq!(diary.often("a", NOW), Some(180)));
        println!("{:?} each with 1000 apps", begin.elapsed() / 100);
    }

    #[test]
    fn the_words_are_round() {
        let all = [(30, "about every 30 minutes"), (47, "about every 45 minutes"), (54, "about every 55 minutes"), (58, "about every hour"), (88, "about every 90 minutes"), (119, "about every 2 hours"), (716, "about every 12 hours"), (1431, "about once a day"), (2880, "about every 2 days")];
        for (minutes, text) in all {
            assert_eq!(words(minutes), text);
        }
    }
}

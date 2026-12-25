//! Weeks of made-up traffic, to see when Alefwall says that an app sends more than usual.

use alefwall_core::{
    diary::{Diary, MOST_BYTES},
    usual::{self, Unusual},
};

const DAY: u64 = 24 * 60;
const START: u64 = 20_000 * DAY;
const MB: u64 = 1_000_000;

struct Pc(Diary);

impl Pc {
    fn new() -> Self {
        Self(Diary::default())
    }

    /// One day on which bytes were counted for some minutes, and what the app moved then.
    /// Returns what is said at the end of it.
    fn day(&mut self, day: u64, minutes: u64, sent: u64, received: u64) -> Option<Unusual> {
        let from = START + day * DAY + 8 * 60;
        for minute in from..from + minutes {
            self.0.open(minute, true);
        }
        self.0.mark("app", "", "App", from);
        self.0.count("app", from + minutes - 1, sent, received);
        self.0.trim(from + minutes, MOST_BYTES);
        self.said(from + minutes - 1)
    }

    fn said(&self, now: u64) -> Option<Unusual> {
        let today = self.0.today("app", now);
        let accepted = self.0.apps().next().unwrap().1.accepted;
        usual::check(&self.0.sent("app", now), today.sent, today.received, accepted)
    }
}

#[test]
fn a_whole_day_after_short_ones_is_nothing_new() {
    let mut pc = Pc::new();
    // Ten minutes of counting each day, then the whole day at the same speed.
    for day in 0..14 {
        assert_eq!(pc.day(day, 10, 8 * MB, 9 * MB), None);
    }
    assert_eq!(pc.day(14, 600, 480 * MB, 540 * MB), None);
}

#[test]
fn counting_now_and_then_is_enough() {
    let mut pc = Pc::new();
    // Every third day, and in between Alefwall is open without counting.
    for day in 0..21 {
        if day % 3 == 0 {
            assert_eq!(pc.day(day, 200, (30 + day) * MB, 400 * MB), None);
        } else {
            pc.0.open(START + day * DAY, false);
        }
    }
    let said = pc.day(21, 180, 3_000 * MB, 100 * MB).expect("a note");
    assert!((30 * MB..60 * MB).contains(&said.normal) && said.today == 3_000 * MB, "{said:?}");
}

#[test]
fn a_new_backup_is_noted_until_it_is_normal() {
    let mut pc = Pc::new();
    for day in 0..10 {
        assert_eq!(pc.day(day, 300, 60 * MB, 200 * MB), None);
    }
    assert!(pc.day(10, 300, 4_000 * MB, 200 * MB).is_some());
    // The person says that it is normal: quiet at once, and still at the end of the day.
    pc.0.accept("app", 4_000 * MB);
    assert_eq!(pc.said(START + 10 * DAY + 780), None);
    for day in 11..30 {
        assert_eq!(pc.day(day, 300, 4_200 * MB, 200 * MB), None, "day {day}");
    }
}

#[test]
fn a_weekly_backup_is_noted_once_at_most() {
    let mut pc = Pc::new();
    let notes = (0..70).filter(|day| pc.day(*day, 300, if day % 7 == 6 { 5_000 * MB } else { 20 * MB }, 50 * MB).is_some()).count();
    // The first backup comes before there are enough days to compare with.
    assert_eq!(notes, 0);
    let mut pc = Pc::new();
    let notes = (0..70).filter(|day| pc.day(*day, 300, if day % 7 == 3 && *day > 9 { 5_000 * MB } else { 20 * MB }, 50 * MB).is_some()).count();
    assert_eq!(notes, 1);
}

#[test]
fn downloads_and_new_apps_get_no_note() {
    let mut pc = Pc::new();
    assert_eq!(pc.day(0, 300, 9_000 * MB, 0), None, "nothing is known of a new app");
    let mut pc = Pc::new();
    for day in 0..10 {
        pc.day(day, 300, 5 * MB, 100 * MB);
    }
    assert_eq!(pc.day(10, 300, 900 * MB, 90_000 * MB), None, "a download sends a little too");
}

#[test]
fn a_holiday_changes_nothing() {
    let mut pc = Pc::new();
    for day in (0..10).chain(30..32) {
        assert_eq!(pc.day(day, 300, 80 * MB, 300 * MB), None);
    }
    assert!(pc.day(32, 300, 2_500 * MB, 300 * MB).is_some());
}

/// Ordinary use goes up and down a lot. Notes must stay rare, or nobody reads them.
#[test]
fn ordinary_ups_and_downs_are_almost_never_noted() {
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let (mut notes, mut days) = (0, 0);
    for app in 0..60 {
        let mut pc = Pc::new();
        let usual = 10f64.powf(6.0 + 2.5 * f64::from(app) / 60.0);
        for day in 0..90 {
            if random() < 0.3 {
                continue;
            }
            // About as often half or double as the same.
            let much = usual * ((random() + random() + random() - 1.5) * 1.6).exp();
            let minutes = 20 + (random() * 200.0) as u64;
            days += 1;
            notes += u32::from(pc.day(day, minutes, (much * minutes as f64 / 120.0) as u64, much as u64).is_some());
        }
    }
    println!("{notes} notes in {days} ordinary days");
    assert!(notes * 1_000 <= days, "{notes} notes in {days} days");
}

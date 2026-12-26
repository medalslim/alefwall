//! Times in words. A minute is counted on this PC's clock, from the start of 1601 as Windows
//! does, and so is a day.

use windows::{Win32::{Foundation::SYSTEMTIME, Globalization::{GetTimeFormatEx, TIME_NOSECONDS}}, core::PCWSTR};

const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
/// Days from March of the year 0 to the start of 1601.
const FROM_MARCH: u32 = 584_694;

/// Year, month from 0 and day of the month.
fn date(day: u32) -> (u32, u32, u32) {
    let days = day + FROM_MARCH;
    let (era, of_era) = (days / 146_097, days % 146_097);
    let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    // Months from March on, because a leap day is then the last of all.
    let month = (5 * of_year + 2) / 153;
    let first = (153 * month + 2) / 5;
    let (late, month) = if month < 10 { (0, month + 2) } else { (1, month - 10) };
    (era * 400 + year + late, month, of_year - first + 1)
}

/// The first day of the month that is `back` months before the one of `day`, and the first
/// day after it.
pub fn month(day: u32, back: u32) -> (u32, u32) {
    let first = |day: u32| day + 1 - date(day).2;
    let mut from = first(day);
    let mut to = first(from + 31);
    for _ in 0..back {
        (from, to) = (first(from - 1), from);
    }
    (from, to)
}

pub fn month_name(day: u32) -> (&'static str, u32) {
    let (year, month, _) = date(day);
    (MONTHS[month as usize], year)
}

pub fn weekday(day: u32) -> &'static str {
    DAYS[(day % 7) as usize]
}

/// "14 December", or shorter "14 Dec".
pub fn day(day: u32, short: bool) -> String {
    let (_, month, date) = date(day);
    let name = MONTHS[month as usize];
    format!("{date} {}", if short { &name[..3] } else { name })
}

/// As the person has set it in Windows, such as "3:00 PM" or "15:00".
pub fn clock(minute: u64) -> String {
    let of_day = (minute % 1440) as u16;
    let time = SYSTEMTIME { wYear: 2000, wMonth: 1, wDay: 1, wHour: of_day / 60, wMinute: of_day % 60, ..SYSTEMTIME::default() };
    let mut text = [0u16; 40];
    // SAFETY: the buffer is as long as stated, and Windows ends it with a zero.
    let length = unsafe { GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, Some(&time), PCWSTR::null(), Some(&mut text)) };
    match usize::try_from(length) {
        Ok(length @ 2..=40) => String::from_utf16_lossy(&text[..length - 1]).replace('\u{202f}', " "),
        _ => format!("{}:{:02}", of_day / 60, of_day % 60),
    }
}

/// "today", "yesterday" or "on Tuesday", for the last week.
pub fn on(minute: u64, now: u64) -> String {
    let then = (minute / 1440) as u32;
    match (now / 1440) as u32 - then.min((now / 1440) as u32) {
        0 => "today".into(),
        1 => "yesterday".into(),
        2..=6 => format!("on {}", weekday(then)),
        _ => format!("on {}", day(then, false)),
    }
}

/// How long ago, or the day and the time.
pub fn ago(minute: u64, now: u64) -> String {
    match now.saturating_sub(minute) {
        0 => "Just now".into(),
        gone @ 1..60 => format!("{gone} min ago"),
        _ if minute / 1440 == now / 1440 => clock(minute),
        _ if minute / 1440 + 1 == now / 1440 => format!("Yesterday, {}", clock(minute)),
        _ => format!("{}, {}", weekday((minute / 1440) as u32), clock(minute)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_have_their_right_names() {
        // The start of 1601 was a Monday, and the last day of 2026 is a Thursday.
        assert_eq!((date(0), weekday(0)), ((1601, 0, 1), "Monday"));
        let last = 155_592;
        assert_eq!((date(last), weekday(last)), ((2026, 11, 31), "Thursday"));
        assert_eq!((day(last, true), day(last, false)), ("31 Dec".into(), "31 December".into()));
        let leap = last - 1_037;
        assert_eq!((date(leap), date(leap + 1)), ((2024, 1, 28), (2024, 1, 29)));
        assert_eq!(date(leap + 2), (2024, 2, 1));
        for day in 100_000..200_000 {
            let ((year, month, of), next) = (date(day), date(day + 1));
            assert!(next == (year, month, of + 1) || next == (year, month + 1, 1) || next == (year + 1, 0, 1), "{day}");
        }
    }

    #[test]
    fn months_follow_each_other() {
        let last = 155_592;
        assert_eq!(month(last, 0), (last - 30, last + 1));
        assert_eq!(month(last, 1), (last - 60, last - 30));
        assert_eq!(month_name(month(last, 11).0), ("January", 2026));
        assert_eq!(month(last - 30, 0), (last - 30, last + 1), "also on its first day");
    }

    #[test]
    fn says_when_it_was() {
        let now = 155_592 * 1440 + 600;
        assert_eq!([0, 5, 59].map(|gone| ago(now - gone, now)), ["Just now", "5 min ago", "59 min ago"]);
        assert_eq!(ago(now - 120, now), clock(480));
        assert!(ago(now - 1440, now).starts_with("Yesterday, "));
        assert!(ago(now - 3 * 1440, now).starts_with("Monday, "));
        assert_eq!([0, 1, 2, 9].map(|days| on(now - days * 1440, now)), ["today", "yesterday", "on Tuesday", "on 22 December"]);
        assert_eq!(on(now + 5_000, now), "today", "a clock that was set back");
    }
}

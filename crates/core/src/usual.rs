//! Whether an app sends much more today than on its own normal days.

/// Smaller amounts are never worth a note.
pub const LEAST: u64 = 200_000_000;
/// Days of its own history before anything is said.
pub const LEARNING: usize = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unusual {
    /// Bytes on a normal day, and today.
    pub normal: u64,
    pub today: u64,
}

fn middle(mut values: Vec<u64>) -> u64 {
    values.sort_unstable();
    values.get(values.len() / 2).copied().unwrap_or_default()
}

/// `days` are the bytes sent on finished days that can be compared with today, also days
/// with nothing: see `Diary::sent`. `received` is today's. `accepted` is what the person last called normal.
pub fn check(days: &[u64], today: u64, received: u64, accepted: u64) -> Option<Unusual> {
    if days.len() < LEARNING {
        return None;
    }
    let normal = middle(days.to_vec());
    // How far its days usually are from the middle one.
    let spread = middle(days.iter().map(|day| day.abs_diff(normal)).collect());
    let busiest = days.iter().copied().max().unwrap_or_default();
    // Three times its busiest day, or half as much again as what the person called normal.
    let known = busiest.saturating_mul(3).max(accepted.saturating_add(accepted / 2));
    let limit = LEAST.max(normal.saturating_mul(4)).max(normal.saturating_add(spread.saturating_mul(8))).max(known);
    // A download also sends a little, in proportion.
    (today > limit && today > received / 10).then_some(Unusual { normal, today })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1_000_000;
    const GB: u64 = 1_000 * MB;

    #[test]
    fn a_new_backup_is_noted_once() {
        let mut days = vec![60 * MB, 70 * MB, 40 * MB, 60 * MB, 50 * MB, 60 * MB, 0];
        assert_eq!(check(&days, 4_200 * MB, 100 * MB, 0), Some(Unusual { normal: 60 * MB, today: 4_200 * MB }));
        // The next days of the same size are nothing new.
        days.push(4_200 * MB);
        assert_eq!(check(&days, 4_500 * MB, 100 * MB, 0), None);
    }

    #[test]
    fn says_nothing_while_learning_or_about_little() {
        assert_eq!(check(&[MB; 6], 90 * GB, 0, 0), None);
        assert_eq!(check(&[0; 7], 150 * MB, 0, 0), None);
        assert_eq!(check(&[1_000; 7], 199 * MB, 0, 0), None);
        assert!(check(&[0; 7], 300 * MB, 0, 0).is_some());
    }

    #[test]
    fn a_game_update_is_a_download() {
        assert_eq!(check(&[5 * MB; 7], 900 * MB, 80 * GB, 0), None);
    }

    #[test]
    fn steady_growth_and_a_weekly_backup_stay_quiet() {
        let mut days: Vec<u64> = vec![300 * MB; 7];
        for _ in 0..60 {
            let next = days.last().unwrap() * 115 / 100;
            assert_eq!(check(&days[days.len() - 7..], next, 0, 0), None);
            days.push(next);
        }
        let weekly: Vec<u64> = (0..8).map(|day| if day == 0 { 5 * GB } else { 20 * MB }).collect();
        assert_eq!(check(&weekly, 5 * GB, 0, 0), None);
    }

    #[test]
    fn this_is_normal_raises_the_bar() {
        let days = [60 * MB; 7];
        assert!(check(&days, 4 * GB, 0, 0).is_some());
        assert_eq!(check(&days, 5 * GB, 0, 4 * GB), None);
        assert!(check(&days, 7 * GB, 0, 4 * GB).is_some(), "but not for ever more");
        assert_eq!(check(&[u64::MAX / 2; 7], u64::MAX, 0, 0), None, "no overflow");
    }
}

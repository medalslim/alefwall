//! What goes through the pipe: one message each second, with bytes for each program number
//! and how many events Windows dropped in the meantime.

use std::collections::{HashMap, HashSet};

use alefwall_core::counting::Amount;

const MARK: &[u8; 4] = b"ALC2";
const HEAD: usize = 16;
const EACH: usize = 20;
/// Programs in one message. The rest are added up as `OTHERS`.
pub const MOST: usize = 500;
pub const OTHERS: u32 = u32::MAX;
pub const LONGEST: usize = HEAD + EACH * (MOST + 1);
/// No program moves more than this between two messages.
const TOO_MUCH: u64 = 1 << 40;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    pub amounts: Vec<(u32, Amount)>,
    /// Events that Windows dropped, so the amounts are too low. 0 if it dropped none.
    pub missed: u32,
}

pub fn write(number: u32, amounts: &HashMap<u32, Amount>, missed: u32) -> Vec<u8> {
    let mut all: Vec<_> = amounts.iter().map(|(&pid, &amount)| (pid, amount)).collect();
    all.sort_by_key(|(pid, amount)| (u64::MAX - amount.down.saturating_add(amount.up), *pid));
    let rest = all.split_off(all.len().min(MOST));
    if !rest.is_empty() {
        let sum = |part: fn(&Amount) -> u64| rest.iter().fold(0u64, |sum, (_, amount)| sum.saturating_add(part(amount)));
        all.push((OTHERS, Amount { down: sum(|a| a.down), up: sum(|a| a.up) }));
    }
    let mut message = MARK.to_vec();
    message.extend(number.to_le_bytes());
    message.extend((all.len() as u32).to_le_bytes());
    message.extend(missed.to_le_bytes());
    for (pid, amount) in all {
        message.extend(pid.to_le_bytes());
        message.extend(amount.down.min(TOO_MUCH).to_le_bytes());
        message.extend(amount.up.min(TOO_MUCH).to_le_bytes());
    }
    message
}

/// Takes only a message that is right in every way, and the next one in line.
pub fn read(message: &[u8], number: u32) -> Option<Message> {
    let word = |at: usize| Some(u32::from_le_bytes(message.get(at..at + 4)?.try_into().ok()?));
    let long = |at: usize| Some(u64::from_le_bytes(message.get(at..at + 8)?.try_into().ok()?));
    let count = word(8)? as usize;
    let right = message.starts_with(MARK) && word(4)? == number && count <= MOST + 1 && message.len() == HEAD + EACH * count;
    right.then_some(())?;
    let mut seen = HashSet::new();
    let amounts = (0..count)
        .map(|i| HEAD + EACH * i)
        .map(|at| {
            let (pid, amount) = (word(at)?, Amount { down: long(at + 4)?, up: long(at + 12)? });
            (seen.insert(pid) && amount.down <= TOO_MUCH && amount.up <= TOO_MUCH).then_some((pid, amount))
        })
        .collect::<Option<_>>()?;
    Some(Message { amounts, missed: word(12)? })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comes_through_whole() {
        let amounts = HashMap::from([(7, Amount { down: 5, up: 6 }), (8, Amount { down: 1 << 33, up: 0 })]);
        let message = write(3, &amounts, 40);
        assert_eq!(read(&message, 3).unwrap().missed, 40);
        assert_eq!(read(&message, 3).unwrap().amounts.into_iter().collect::<HashMap<_, _>>(), amounts);
        assert_eq!(read(&message, 4), None, "out of order");
        assert_eq!(read(&write(0, &HashMap::new(), 0), 0), Some(Message::default()));
    }

    #[test]
    fn many_programs_still_fit() {
        let amounts: HashMap<_, _> = (0..3_000u32).map(|pid| (pid, Amount { down: pid.into(), up: 1 })).collect();
        let message = write(0, &amounts, 0);
        assert_eq!(message.len(), LONGEST);
        let read = read(&message, 0).unwrap().amounts;
        assert_eq!(read.iter().map(|(_, a)| a.down + a.up).sum::<u64>(), (0..3_000).sum::<u64>() + 3_000, "nothing is lost");
        assert_eq!(read.last().unwrap().0, OTHERS);
    }

    #[test]
    fn nonsense_is_never_taken() {
        let good = write(1, &HashMap::from([(7, Amount { down: 5, up: 6 }), (8, Amount::default())]), 0);
        for length in 0..good.len() {
            assert_eq!(read(&good[..length], 1), None);
        }
        let mut long = good.clone();
        long.push(0);
        assert_eq!(read(&long, 1), None);
        let mut twice = good.clone();
        twice.copy_within(HEAD..HEAD + 4, HEAD + EACH);
        assert_eq!(read(&twice, 1), None);
        let mut much = good.clone();
        much[HEAD + 4..HEAD + 12].fill(0xff);
        assert_eq!(read(&much, 1), None);
        // Any changed byte gives a refusal or other numbers, never a crash.
        for at in 0..good.len() {
            for value in [0, 1, 0x7f, 0xff] {
                let mut bad = good.clone();
                bad[at] = value;
                let _ = read(&bad, 1);
            }
        }
    }
}

//! The messages. One question, one answer. Anything that is not exactly right is refused.

use alefwall_core::{counting::Amount, diary::KEEP};

const ASK: &[u8; 4] = b"ALQ1";
const ANSWER: &[u8; 4] = b"ALA1";
/// The longest question and answer, in bytes.
pub const LONGEST_QUESTION: usize = 64 * 1024;
pub const LONGEST_ANSWER: usize = 128 * 1024;
/// Programs in one answer.
pub const MOST: usize = 500;
const LONGEST_KEY: usize = 4 * 1024;
const LONGEST_PATH: usize = 4 * 1024;
/// Pieces of a history that is brought over, and the most of all of them together.
pub const PIECE: usize = 60 * 1024;
pub const MOST_BROUGHT: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Question {
    /// How is it going?
    Status,
    /// What happened since the last time I asked?
    News,
    /// Write my history to disk, because I am about to read it.
    Save,
    Keep(u32),
    /// What this app sends today is normal.
    Accept(String),
    /// Delete my history.
    Delete,
    /// A piece of the history from before there was a service.
    Bring { packed: bool, from: u32, all: u32, bytes: Vec<u8> },
    /// All pieces are there. Take them in.
    Brought,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// Windows' events come in. If not, only the slower list of connections is watched.
    pub events: bool,
    /// Some were dropped in the last minutes.
    pub missed: bool,
    /// The history can be written.
    pub saves: bool,
    /// The history from before the service is here, or was deleted.
    pub brought: bool,
    /// Seconds since it began to watch.
    pub seconds: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Program {
    pub pid: u32,
    pub amount: Amount,
    pub opened: u32,
    /// Sent the first time only.
    pub path: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct News {
    pub seconds: u32,
    pub counting: bool,
    pub missed: bool,
    pub programs: Vec<Program>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Status(Status),
    News(News),
    Done(bool),
}

/// Takes a message apart from the front.
struct Rest<'a>(&'a [u8]);

impl<'a> Rest<'a> {
    fn some(&mut self, count: usize) -> Option<&'a [u8]> {
        let (some, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(some)
    }
    fn byte(&mut self) -> Option<u8> {
        Some(self.some(1)?[0])
    }
    fn yes(&mut self) -> Option<bool> {
        match self.byte()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
    fn number(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.some(4)?.try_into().ok()?))
    }
    fn long(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.some(8)?.try_into().ok()?))
    }
    fn text(&mut self, longest: usize) -> Option<String> {
        let length = self.number()? as usize;
        let text = std::str::from_utf8(self.some((length <= longest).then_some(length)?)?).ok()?;
        (!text.contains(['\t', '\n', '\r', '\0'])).then(|| text.into())
    }
}

fn put_text(text: &str, out: &mut Vec<u8>) {
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(text.as_bytes());
}

impl Question {
    pub fn write(&self) -> Vec<u8> {
        let mut out = ASK.to_vec();
        match self {
            Self::Status => out.push(0),
            Self::News => out.push(1),
            Self::Save => out.push(2),
            Self::Keep(days) => {
                out.push(3);
                out.extend(days.to_le_bytes());
            }
            Self::Accept(key) => {
                out.push(4);
                put_text(key, &mut out);
            }
            Self::Delete => out.push(5),
            Self::Bring { packed, from, all, bytes } => {
                out.extend([6, u8::from(*packed)]);
                out.extend(from.to_le_bytes());
                out.extend(all.to_le_bytes());
                out.extend(bytes);
            }
            Self::Brought => out.push(7),
        }
        out
    }

    pub fn read(message: &[u8]) -> Option<Self> {
        let mut rest = Rest(message.strip_prefix(ASK)?);
        let question = match rest.byte()? {
            0 => Self::Status,
            1 => Self::News,
            2 => Self::Save,
            3 => Self::Keep(rest.number().filter(|days| KEEP.contains(days))?),
            4 => Self::Accept(rest.text(LONGEST_KEY)?),
            5 => Self::Delete,
            6 => {
                let (packed, from, all) = (rest.yes()?, rest.number()?, rest.number()?);
                let bytes = std::mem::take(&mut rest.0).to_vec();
                let fits = !bytes.is_empty() && bytes.len() <= PIECE && all as usize <= MOST_BROUGHT;
                (fits && from as usize + bytes.len() <= all as usize).then_some(())?;
                Self::Bring { packed, from, all, bytes }
            }
            7 => Self::Brought,
            _ => return None,
        };
        rest.0.is_empty().then_some(question)
    }
}

impl Answer {
    pub fn write(&self) -> Vec<u8> {
        let mut out = ANSWER.to_vec();
        match self {
            Self::Status(status) => {
                out.push(0);
                out.extend([status.events, status.missed, status.saves, status.brought].map(u8::from));
                out.extend(status.seconds.to_le_bytes());
            }
            Self::News(news) => {
                out.push(1);
                out.extend([news.counting, news.missed].map(u8::from));
                out.extend(news.seconds.to_le_bytes());
                out.extend((news.programs.len() as u32).to_le_bytes());
                for program in &news.programs {
                    out.extend(program.pid.to_le_bytes());
                    out.extend(program.amount.down.to_le_bytes());
                    out.extend(program.amount.up.to_le_bytes());
                    out.extend(program.opened.to_le_bytes());
                    put_text(&program.path, &mut out);
                }
            }
            Self::Done(well) => out.extend([2, u8::from(*well)]),
        }
        out
    }

    pub fn read(message: &[u8]) -> Option<Self> {
        let mut rest = Rest(message.strip_prefix(ANSWER)?);
        let answer = match rest.byte()? {
            0 => Self::Status(Status { events: rest.yes()?, missed: rest.yes()?, saves: rest.yes()?, brought: rest.yes()?, seconds: rest.long()? }),
            1 => {
                let mut news = News { counting: rest.yes()?, missed: rest.yes()?, seconds: rest.number()?, programs: Vec::new() };
                let count = rest.number().filter(|&count| count as usize <= MOST)?;
                for _ in 0..count {
                    let pid = rest.number()?;
                    let amount = Amount { down: rest.long()?, up: rest.long()? };
                    news.programs.push(Program { pid, amount, opened: rest.number()?, path: rest.text(LONGEST_PATH)? });
                }
                Self::News(news)
            }
            2 => Self::Done(rest.yes()?),
            _ => return None,
        };
        rest.0.is_empty().then_some(answer)
    }
}

/// How much room a program takes in an answer.
pub fn room(path: &str) -> usize {
    28 + path.len()
}

/// Whether a path can be sent at all.
pub fn sendable(path: &str) -> bool {
    path.len() <= LONGEST_PATH && !path.contains(['\t', '\n', '\r', '\0'])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn questions() -> Vec<Question> {
        let bring = Question::Bring { packed: true, from: 5, all: 9, bytes: vec![1, 2, 3, 4] };
        vec![Question::Status, Question::News, Question::Save, Question::Keep(92), Question::Accept("c:\\a\\é.exe".into()), Question::Delete, bring, Question::Brought]
    }

    fn answers() -> Vec<Answer> {
        let one = Program { pid: 7, amount: Amount { down: 1 << 40, up: 3 }, opened: 2, path: "C:\\a.exe".into() };
        let news = News { seconds: 3, counting: true, missed: true, programs: vec![one, Program::default()] };
        vec![Answer::Status(Status { events: true, missed: false, saves: true, brought: false, seconds: 1 << 40 }), Answer::News(news), Answer::Done(true)]
    }

    #[test]
    fn everything_arrives_as_it_was_sent() {
        for question in questions() {
            assert_eq!(Question::read(&question.write()), Some(question));
        }
        for answer in answers() {
            assert_eq!(Answer::read(&answer.write()), Some(answer));
        }
    }

    #[test]
    fn cut_off_or_longer_messages_are_refused() {
        for question in questions() {
            let whole = question.write();
            let pieces = matches!(question, Question::Bring { .. });
            // The last part of a piece has no length of its own; a missing one shows later.
            (0..if pieces { 14 } else { whole.len() }).for_each(|end| assert_eq!(Question::read(&whole[..end]), None, "{question:?} {end}"));
            assert_eq!(Question::read(&[&whole[..], &[0]].concat()), None, "{question:?}");
        }
        for answer in answers() {
            let whole = answer.write();
            (0..whole.len()).for_each(|end| assert_eq!(Answer::read(&whole[..end]), None));
            assert_eq!(Answer::read(&[&whole[..], &[0]].concat()), None);
        }
    }

    #[test]
    fn wrong_values_are_refused() {
        let ask = |rest: &[u8]| Question::read(&[ASK, rest].concat());
        assert_eq!(ask(&[8]), None, "no such question");
        assert_eq!(ask(&[3, 1, 0, 0, 0]), None, "keep for one day");
        assert_eq!(ask(&[4, 255, 255, 255, 255, b'a']), None, "a length far past the end");
        assert_eq!(ask(&[4, 3, 0, 0, 0, b'a', b'\n', b'b']), None, "two lines");
        assert_eq!(ask(&[4, 1, 0, 0, 0, 0xff]), None, "no text");
        let bring = |from: u32, all: u32, bytes: usize| ask(&[&[6, 0][..], &from.to_le_bytes(), &all.to_le_bytes(), &vec![0; bytes]].concat());
        assert!(bring(0, 10, 10).is_some());
        for (from, all, bytes) in [(0, 10, 11), (u32::MAX, 10, 1), (0, MOST_BROUGHT as u32 + 1, 9), (0, 10, 0), (0, MOST_BROUGHT as u32, PIECE + 1)] {
            assert_eq!(bring(from, all, bytes), None, "{from} {all} {bytes}");
        }
        let many = [&ANSWER[..], &[1, 1, 0], &[0; 4], &501u32.to_le_bytes()].concat();
        assert_eq!(Answer::read(&many), None);
    }

    /// Made-up bytes never do more than be refused.
    #[test]
    fn a_hundred_thousand_random_messages() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..100_000 {
            let length = next() as usize % 60;
            let body: Vec<u8> = (0..length).map(|_| if next() % 3 == 0 { next() as u8 } else { next() as u8 % 8 }).collect();
            if let Some(question) = Question::read(&[ASK, &body[..]].concat()) {
                assert_eq!(Question::read(&question.write()), Some(question));
            }
            let _ = Answer::read(&[ANSWER, &body[..]].concat());
        }
    }
}

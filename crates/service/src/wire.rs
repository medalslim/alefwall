//! The messages. One question, one answer. Anything that is not exactly right is refused.

use std::net::{IpAddr, Ipv6Addr};

use alefwall_core::{counting::Amount, diary::KEEP, ways::Ways};
use alefwall_watch::flows::{Ends, State, Unread};

const ASK: &[u8; 4] = b"ALQ1";
const ANSWER: &[u8; 4] = b"ALA4";
/// The longest question and answer, in bytes.
pub const LONGEST_QUESTION: usize = 64 * 1024;
pub const LONGEST_ANSWER: usize = 128 * 1024;
/// Programs in one answer.
pub const MOST: usize = 500;
/// Programs that carry a VPN.
const MOST_CARRIERS: usize = 16;
/// Connections in one answer, and the room that one takes.
pub const MOST_LINKS: usize = 1_500;
pub const LINK_ROOM: usize = 75;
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
    /// Which connections changed after this point? Asked only while the list is on screen.
    Links((u64, u32)),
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
    /// What these programs send was counted already, for the apps whose traffic a VPN carries.
    pub carriers: Vec<u32>,
    /// A VPN is on whose program isn't known, so amounts may be counted twice.
    pub twice: bool,
    /// Data went through a private network lately, which may count twice too.
    pub private: bool,
    /// Which way all of it went.
    pub ways: Ways,
}

/// One connection, as in `flows::Flow`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: u32,
    pub ends: Ends,
    pub inward: Option<bool>,
    pub began: u64,
    pub seen_begin: bool,
    pub state: State,
    pub amount: Amount,
    /// Which of the paths in the same answer.
    pub path: Option<u16>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Links {
    /// The service's clock, in seconds, for `began`.
    pub now: u64,
    pub counting: bool,
    pub missed: bool,
    /// Connections for which there is no room at all, and whether there are more than that.
    pub lost: u64,
    pub crowded: bool,
    /// What of Windows' own list couldn't be read the last time.
    pub unread: Unread,
    /// Ask from here the next time. There is more now if `more` is set.
    pub upto: (u64, u32),
    pub more: bool,
    pub paths: Vec<String>,
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Status(Status),
    News(News),
    Links(Links),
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
    fn short(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.some(2)?.try_into().ok()?))
    }
    /// Old-style addresses travel in new-style clothes.
    fn address(&mut self) -> Option<IpAddr> {
        Some(Ipv6Addr::from(<[u8; 16]>::try_from(self.some(16)?).ok()?).to_canonical())
    }
    fn row(&mut self, paths: usize) -> Option<Row> {
        let (id, pid) = (self.number()?, self.number()?);
        let udp = self.yes()?;
        let inward = match self.byte()? {
            0 => Some(false),
            1 => Some(true),
            2 => None,
            _ => return None,
        };
        let seen_begin = self.yes()?;
        let state = *State::ALL.get(usize::from(self.byte()?))?;
        let ends = Ends { pid, udp, local: self.address()?, local_port: self.short()?, remote: self.address()?, port: self.short()? };
        let (began, amount) = (self.long()?, Amount { down: self.long()?, up: self.long()? });
        let path = match self.short()? {
            u16::MAX => None,
            at if usize::from(at) < paths => Some(at),
            _ => return None,
        };
        Some(Row { id, ends, inward, began, seen_begin, state, amount, path })
    }
    fn text(&mut self, longest: usize) -> Option<String> {
        let length = self.number()? as usize;
        let text = std::str::from_utf8(self.some((length <= longest).then_some(length)?)?).ok()?;
        (!text.contains(['\t', '\n', '\r', '\0'])).then(|| text.into())
    }
}

fn put_row(row: &Row, out: &mut Vec<u8>) {
    let ends = &row.ends;
    out.extend(row.id.to_le_bytes());
    out.extend(ends.pid.to_le_bytes());
    out.extend([ends.udp.into(), row.inward.map_or(2, u8::from), row.seen_begin.into(), row.state as u8]);
    for (address, port) in [(ends.local, ends.local_port), (ends.remote, ends.port)] {
        let address = match address {
            IpAddr::V4(address) => address.to_ipv6_mapped(),
            IpAddr::V6(address) => address,
        };
        out.extend(address.octets());
        out.extend(port.to_le_bytes());
    }
    for number in [row.began, row.amount.down, row.amount.up] {
        out.extend(number.to_le_bytes());
    }
    out.extend(row.path.unwrap_or(u16::MAX).to_le_bytes());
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
            Self::Links((changed, id)) => {
                out.push(8);
                out.extend(changed.to_le_bytes());
                out.extend(id.to_le_bytes());
            }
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
            8 => Self::Links((rest.long()?, rest.number()?)),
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
                out.extend([news.counting, news.missed, news.twice, news.private].map(u8::from));
                out.extend(news.seconds.to_le_bytes());
                news.ways.iter().flat_map(|one| [one.sent, one.received]).for_each(|bytes| out.extend(bytes.to_le_bytes()));
                out.push(news.carriers.len().min(MOST_CARRIERS) as u8);
                news.carriers.iter().take(MOST_CARRIERS).for_each(|pid| out.extend(pid.to_le_bytes()));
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
            Self::Links(links) => {
                out.push(3);
                out.extend([links.counting, links.missed, links.more, links.crowded].map(u8::from));
                out.push(links.unread as u8);
                for number in [links.now, links.lost, links.upto.0] {
                    out.extend(number.to_le_bytes());
                }
                out.extend(links.upto.1.to_le_bytes());
                out.extend((links.paths.len() as u16).to_le_bytes());
                out.extend((links.rows.len() as u16).to_le_bytes());
                links.paths.iter().for_each(|path| put_text(path, &mut out));
                links.rows.iter().for_each(|row| put_row(row, &mut out));
            }
        }
        out
    }

    pub fn read(message: &[u8]) -> Option<Self> {
        let mut rest = Rest(message.strip_prefix(ANSWER)?);
        let answer = match rest.byte()? {
            0 => Self::Status(Status { events: rest.yes()?, missed: rest.yes()?, saves: rest.yes()?, brought: rest.yes()?, seconds: rest.long()? }),
            1 => {
                let (counting, missed, twice, private, seconds) = (rest.yes()?, rest.yes()?, rest.yes()?, rest.yes()?, rest.number()?);
                let mut ways = Ways::default();
                for one in &mut ways {
                    (one.sent, one.received) = (rest.long()?, rest.long()?);
                }
                let carriers = usize::from(rest.byte()?);
                (carriers <= MOST_CARRIERS).then_some(())?;
                let carriers = (0..carriers).map(|_| rest.number()).collect::<Option<_>>()?;
                let mut news = News { counting, missed, twice, private, seconds, carriers, ways, programs: Vec::new() };
                let count = rest.number().filter(|&count| count as usize <= MOST)?;
                for _ in 0..count {
                    let pid = rest.number()?;
                    let amount = Amount { down: rest.long()?, up: rest.long()? };
                    news.programs.push(Program { pid, amount, opened: rest.number()?, path: rest.text(LONGEST_PATH)? });
                }
                Self::News(news)
            }
            2 => Self::Done(rest.yes()?),
            3 => {
                let (counting, missed, more, crowded) = (rest.yes()?, rest.yes()?, rest.yes()?, rest.yes()?);
                let unread = *Unread::ALL.get(usize::from(rest.byte()?))?;
                let (now, lost, upto) = (rest.long()?, rest.long()?, (rest.long()?, rest.number()?));
                let (paths, rows) = (usize::from(rest.short()?), usize::from(rest.short()?));
                (paths <= MOST_LINKS && rows <= MOST_LINKS).then_some(())?;
                let paths: Vec<_> = (0..paths).map(|_| rest.text(LONGEST_PATH)).collect::<Option<_>>()?;
                let rows = (0..rows).map(|_| rest.row(paths.len())).collect::<Option<_>>()?;
                Self::Links(Links { now, counting, missed, lost, crowded, unread, upto, more, paths, rows })
            }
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
    use alefwall_core::diary::Day;

    fn questions() -> Vec<Question> {
        let bring = Question::Bring { packed: true, from: 5, all: 9, bytes: vec![1, 2, 3, 4] };
        vec![Question::Status, Question::News, Question::Save, Question::Keep(92), Question::Accept("c:\\a\\é.exe".into()), Question::Delete, bring, Question::Brought, Question::Links((1 << 40, 7))]
    }

    fn answers() -> Vec<Answer> {
        let one = Program { pid: 7, amount: Amount { down: 1 << 40, up: 3 }, opened: 2, path: "C:\\a.exe".into() };
        let news = News { seconds: 3, counting: true, missed: true, programs: vec![one, Program::default()], carriers: vec![4, 50], twice: true, private: true, ways: std::array::from_fn(|n| Day { sent: n as u64, received: 1 << 40, ..Day::default() }) };
        vec![Answer::Status(Status { events: true, missed: false, saves: true, brought: false, seconds: 1 << 40 }), Answer::News(news), Answer::Done(true), Answer::Links(links())]
    }

    fn links() -> Links {
        let ends = Ends { pid: 7, udp: true, local: [192, 0, 2, 1].into(), local_port: 5000, remote: [0x2001, 0xdb8, 0, 0, 0, 0, 0, 1].into(), port: 443 };
        let row = Row { id: 1, ends, inward: None, began: 9, seen_begin: true, state: State::Closing, amount: Amount { down: 1 << 40, up: 2 }, path: Some(0) };
        let rows = vec![row, Row { id: 2, inward: Some(true), path: None, ..row }];
        Links { now: 77, counting: true, missed: false, lost: 3, crowded: true, unread: Unread::Some, upto: (1 << 33, 2), more: true, paths: vec!["C:\\a.exe".into()], rows }
    }

    #[test]
    fn a_row_takes_no_more_room_than_reckoned_and_wrong_ones_are_refused() {
        let mut out = Vec::new();
        put_row(&links().rows[0], &mut out);
        assert!(out.len() <= LINK_ROOM, "{}", out.len());
        for (at, wrong) in [(8, 2), (9, 3), (10, 2), (11, 4), (out.len() - 2, 1)] {
            let mut bad = out.clone();
            bad[at] = wrong;
            assert_eq!(Rest(&bad).row(1), None, "{at}");
        }
        assert!(Rest(&out).row(1).is_some());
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
        assert_eq!(ask(&[9]), None, "no such question");
        assert_eq!(ask(&[3, 1, 0, 0, 0]), None, "keep for one day");
        assert_eq!(ask(&[4, 255, 255, 255, 255, b'a']), None, "a length far past the end");
        assert_eq!(ask(&[4, 3, 0, 0, 0, b'a', b'\n', b'b']), None, "two lines");
        assert_eq!(ask(&[4, 1, 0, 0, 0, 0xff]), None, "no text");
        let bring = |from: u32, all: u32, bytes: usize| ask(&[&[6, 0][..], &from.to_le_bytes(), &all.to_le_bytes(), &vec![0; bytes]].concat());
        assert!(bring(0, 10, 10).is_some());
        for (from, all, bytes) in [(0, 10, 11), (u32::MAX, 10, 1), (0, MOST_BROUGHT as u32 + 1, 9), (0, 10, 0), (0, MOST_BROUGHT as u32, PIECE + 1)] {
            assert_eq!(bring(from, all, bytes), None, "{from} {all} {bytes}");
        }
        let many = [&ANSWER[..], &[1, 1, 0, 0], &[0; 4], &[0], &501u32.to_le_bytes()].concat();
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

//! How many bytes each program sends and receives, from the events of Windows' own
//! "Microsoft-Windows-Kernel-Network" provider. Reading them needs a permission that
//! Alefwall does not have or ask for yet, so nothing starts this. The events carry sizes
//! and addresses, never what was sent.

use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
};

use windows::{Win32::System::Diagnostics::Etw::EVENT_RECORD, core::GUID};

pub const PROVIDER: GUID = GUID::from_u128(0x7dd42a49_5329_4832_8dfd_43d979153a88);

/// One send or receive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub pid: u32,
    pub bytes: u32,
    pub down: bool,
    pub ends: [IpAddr; 2],
}

impl Piece {
    /// Between two programs on this PC, so it never reached the network.
    pub fn stays_here(&self) -> bool {
        self.ends.iter().any(IpAddr::is_loopback) || self.ends[0] == self.ends[1]
    }
}

/// Reads an event, or `None` for any other kind and for one that is too short. Resent
/// data (14 and 30) and copies (18 and 34) are left out: they were counted already.
pub fn read(id: u16, data: &[u8]) -> Option<Piece> {
    let (down, six) = match id {
        10 | 42 => (false, false),
        11 | 43 => (true, false),
        26 | 58 => (false, true),
        27 | 59 => (true, true),
        _ => return None,
    };
    let number = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
    let end = |n: usize| {
        Some(if six {
            let bytes: [u8; 16] = data.get(8 + 16 * n..24 + 16 * n)?.try_into().ok()?;
            Ipv6Addr::from(bytes).to_canonical()
        } else {
            let bytes: [u8; 4] = data.get(8 + 4 * n..12 + 4 * n)?.try_into().ok()?;
            Ipv4Addr::from(bytes).into()
        })
    };
    Some(Piece { pid: number(0)?, bytes: number(4)?, down, ends: [end(0)?, end(1)?] })
}

/// The same, straight from what Windows hands over.
///
/// # Safety
/// The record and its data must be valid, as they are inside Windows' own call.
pub unsafe fn read_record(record: &EVENT_RECORD) -> Option<Piece> {
    let length = usize::from(record.UserDataLength);
    if record.EventHeader.ProviderId != PROVIDER || record.UserData.is_null() {
        return None;
    }
    // SAFETY: the caller promises that the data is there.
    let data = unsafe { std::slice::from_raw_parts(record.UserData.cast::<u8>(), length) };
    read(record.EventHeader.EventDescriptor.Id, data)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Amount {
    pub down: u64,
    pub up: u64,
}

impl Amount {
    fn add(&mut self, piece: &Piece) {
        let side = if piece.down { &mut self.down } else { &mut self.up };
        *side = side.saturating_add(piece.bytes.into());
    }
}

/// Totals since they were last taken.
#[derive(Default)]
pub struct Counter {
    by_program: HashMap<u32, Amount>,
}

impl Counter {
    pub fn add(&mut self, piece: &Piece) {
        if !piece.stays_here() {
            self.by_program.entry(piece.pid).or_default().add(piece);
        }
    }

    pub fn take(&mut self) -> HashMap<u32, Amount> {
        std::mem::take(&mut self.by_program)
    }
}

/// Everything together, with traffic in a VPN counted once: `carrier` is the VPN's own
/// program, whose packets hold what the other apps sent through it.
pub fn total(amounts: &HashMap<u32, Amount>, carrier: Option<u32>) -> Amount {
    let apps = amounts.iter().filter(|(pid, _)| Some(**pid) != carrier);
    apps.fold(Amount::default(), |sum, (_, one)| Amount {
        down: sum.down.saturating_add(one.down),
        up: sum.up.saturating_add(one.up),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An event as the provider's description on this PC lays it out.
    fn event(pid: u32, bytes: u32, ends: [&str; 2]) -> Vec<u8> {
        let mut data = [pid.to_le_bytes(), bytes.to_le_bytes()].concat();
        for end in ends {
            match end.parse().unwrap() {
                IpAddr::V4(end) => data.extend(end.octets()),
                IpAddr::V6(end) => data.extend(end.octets()),
            }
        }
        data.extend([0x01, 0xbb, 0xc0, 0x00]); // the two ports
        data.extend([0; 16]);
        data
    }

    #[test]
    fn reads_every_kind_and_nothing_else() {
        let four = event(7, 1500, ["203.0.113.9", "192.0.2.1"]);
        let six = event(8, 60, ["2001:db8::1", "2001:db8::2"]);
        for (id, data, pid, down) in
            [(10, &four, 7, false), (11, &four, 7, true), (42, &four, 7, false), (43, &four, 7, true), (26, &six, 8, false), (27, &six, 8, true), (58, &six, 8, false), (59, &six, 8, true)]
        {
            let piece = read(id, data).unwrap();
            assert_eq!((piece.pid, piece.down), (pid, down), "{id}");
            assert!(!piece.stays_here());
        }
        for id in [12, 13, 14, 15, 18, 30, 34, 49, 0] {
            assert_eq!(read(id, &four), None, "{id}");
        }
        for length in 0..16 {
            assert_eq!(read(10, &four[..length]), None);
        }
        assert_eq!(read(26, &six[..39]), None);
    }

    #[test]
    fn reads_only_our_provider_from_windows_records() {
        let mut data = event(7, 1500, ["203.0.113.9", "192.0.2.1"]);
        let mut record = EVENT_RECORD::default();
        record.EventHeader.EventDescriptor.Id = 11;
        record.UserData = data.as_mut_ptr().cast();
        record.UserDataLength = data.len() as u16;
        // SAFETY: the record points at `data`.
        assert_eq!(unsafe { read_record(&record) }, None);
        record.EventHeader.ProviderId = PROVIDER;
        assert_eq!(unsafe { read_record(&record) }.unwrap().bytes, 1500);
        record.UserDataLength = 5;
        assert_eq!(unsafe { read_record(&record) }, None);
    }

    #[test]
    fn traffic_in_the_vpn_is_counted_once() {
        let mut counter = Counter::default();
        let piece = |pid, bytes, down, ends| {
            read(if down { 11 } else { 10 }, &event(pid, bytes, ends)).unwrap()
        };
        let far = ["203.0.113.9", "192.0.2.1"];
        counter.add(&piece(1, 1000, true, far));
        counter.add(&piece(2, 500, false, far));
        counter.add(&piece(99, 1700, true, far)); // the VPN, with both inside
        counter.add(&piece(1, 9999, true, ["127.0.0.1", "127.0.0.1"]));
        let amounts = counter.take();
        assert_eq!(amounts[&1], Amount { down: 1000, up: 0 });
        assert_eq!(total(&amounts, Some(99)), Amount { down: 1000, up: 500 });
        assert_eq!(total(&amounts, None).down, 2700);
        assert!(counter.take().is_empty());
    }
}

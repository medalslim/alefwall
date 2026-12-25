//! Which company runs the network an address belongs to, from a table inside the program.
//! Nothing is looked up online. It is not always the service itself: many sites are hosted
//! by a few big companies. Made by tools/pack_companies.py from iptoasn.com (public domain).

use std::net::{IpAddr, Ipv6Addr};

/// Part of the program file, so Windows reads only the few pages that a question touches.
static TABLE: &[u8] = include_bytes!("companies.bin");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Company {
    pub name: &'static str,
    /// Where the network is registered, in two letters. Not where the server is.
    pub land: Option<&'static str>,
}

struct Table {
    v4: usize,
    v6: usize,
    owners: usize,
}

const HEAD: usize = 24;

fn number(at: usize, bytes: usize) -> Option<u64> {
    let part = TABLE.get(at..at + bytes)?;
    Some(part.iter().rev().fold(0, |sum, &byte| sum << 8 | u64::from(byte)))
}

impl Table {
    fn open() -> Option<Self> {
        TABLE.starts_with(b"ALEFCO1\n").then_some(())?;
        let count = |i: usize| number(8 + 4 * i, 4).map(|n| n as usize);
        Some(Self { v4: count(0)?, v6: count(1)?, owners: count(2)? })
    }

    /// The owner of the last place that begins at or before `wanted`.
    fn owner(&self, wanted: u64, starts: usize, bytes: usize, count: usize) -> Option<usize> {
        let (mut low, mut high) = (0, count);
        while low < high {
            let middle = (low + high) / 2;
            if number(starts + middle * bytes, bytes)? <= wanted { low = middle + 1 } else { high = middle }
        }
        let owners = starts + count * bytes;
        number(owners + low.checked_sub(1)? * 3, 3).map(|n| n as usize)
    }

    fn company(&self, owner: usize) -> Option<Company> {
        // The first one stands for nobody.
        (1..self.owners).contains(&owner).then_some(())?;
        let begins = HEAD + 7 * self.v4 + 9 * self.v6;
        let texts = begins + 3 * (self.owners + 1);
        let at = |i: usize| number(begins + 3 * i, 3).map(|n| texts + n as usize);
        let text = std::str::from_utf8(TABLE.get(at(owner)?..at(owner + 1)?)?).ok()?;
        let (land, name) = text.split_at_checked(2)?;
        Some(Company { name, land: (land != "  ").then_some(land) })
    }
}

pub fn of(address: IpAddr) -> Option<Company> {
    let table = Table::open()?;
    let v6 = HEAD + 7 * table.v4;
    let owner = match address {
        IpAddr::V4(ip) => table.owner(u32::from(ip).into(), HEAD, 4, table.v4),
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(ip) => table.owner(u32::from(ip).into(), HEAD, 4, table.v4),
            None => table.owner(first_48(ip), v6, 6, table.v6),
        },
    };
    table.company(owner?)
}

fn first_48(ip: Ipv6Addr) -> u64 {
    (u128::from(ip) >> 80) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(address: &str) -> Option<&'static str> {
        of(address.parse().unwrap()).map(|company| company.name)
    }

    #[test]
    fn knows_big_networks() {
        for (address, expected) in [
            ("1.1.1.1", "Cloudflare"),
            ("8.8.8.8", "Google"),
            ("::ffff:8.8.8.8", "Google"),
            ("2606:4700:4700::1111", "Cloudflare"),
            ("2001:4860:4860::8888", "Google"),
            ("104.160.131.1", "Riot Games"),
            ("155.133.246.1", "Valve"),
        ] {
            assert_eq!(name(address), Some(expected), "{address}");
        }
        assert_eq!(of("8.8.8.8".parse().unwrap()).unwrap().land, Some("US"));
    }

    #[test]
    fn does_not_guess() {
        for address in ["0.0.0.0", "10.0.0.1", "192.168.1.1", "127.0.0.1", "203.0.113.4", "255.255.255.255", "::1", "fe80::1", "ffff::1"] {
            assert_eq!(name(address), None, "{address}");
        }
    }

    #[test]
    fn every_entry_can_be_read_and_answers_are_quick() {
        let table = Table::open().unwrap();
        let longest = (1..table.owners).map(|owner| table.company(owner).unwrap().name.chars().count()).max();
        assert!(longest <= Some(40) && table.company(table.owners).is_none());
        let start = std::time::Instant::now();
        (0..100_000u32).for_each(|n| _ = of(IpAddr::V4(n.wrapping_mul(2_654_435_761).into())));
        assert!(start.elapsed().as_millis() < 1_000, "{:?}", start.elapsed());
    }
}

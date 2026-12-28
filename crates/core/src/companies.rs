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
    /// Bytes of names.
    names: usize,
}

/// So many places stand together, each only with how far it is to the next one.
const GROUP: usize = 64;

const HEAD: usize = 24;

fn number(at: usize, bytes: usize) -> Option<u64> {
    let part = TABLE.get(at..at + bytes)?;
    Some(part.iter().rev().fold(0, |sum, &byte| sum << 8 | u64::from(byte)))
}

/// 7 bits of each byte, as long as the 8th says that more follow.
fn small(at: &mut usize) -> Option<u64> {
    let mut sum = 0;
    for shift in (0..63).step_by(7) {
        let byte = *TABLE.get(*at)?;
        *at += 1;
        sum |= u64::from(byte & 127) << shift;
        if byte < 128 {
            return Some(sum);
        }
    }
    None
}

/// How far it is to the next place.
fn far(at: &mut usize) -> Option<u64> {
    let byte = *TABLE.get(*at)?;
    *at += 1;
    let odd = match byte >> 6 {
        3 => small(at)?,
        n => u64::from(n) * 2 + 1,
    };
    Some(odd << (byte & 63))
}

impl Table {
    fn open() -> Option<Self> {
        TABLE.starts_with(b"ALEFCO2\n").then_some(())?;
        let count = |i: usize| number(8 + 4 * i, 4).map(|n| n as usize);
        Some(Self { v4: count(0)?, v6: count(1)?, owners: count(2)?, names: count(3)? })
    }

    /// Where the groups of version 6 are listed.
    fn later(&self) -> usize {
        HEAD + 7 * self.v4.div_ceil(GROUP)
    }

    /// Where it says where each owner's text begins.
    fn begins(&self) -> usize {
        self.later() + 9 * self.v6.div_ceil(GROUP)
    }

    /// The owner of the last place that begins at or before `wanted`.
    fn owner(&self, wanted: u64, list: usize, bytes: usize, count: usize) -> Option<usize> {
        let (mut low, mut high) = (0, count.div_ceil(GROUP));
        while low < high {
            let middle = (low + high) / 2;
            if number(list + middle * (bytes + 3), bytes)? <= wanted { low = middle + 1 } else { high = middle }
        }
        let group = low.checked_sub(1)?;
        let entry = list + group * (bytes + 3);
        let mut start = number(entry, bytes)?;
        let mut at = self.begins() + 3 * (self.owners + 1) + self.names + number(entry + bytes, 3)? as usize;
        for left in (0..GROUP.min(count - group * GROUP)).rev() {
            let owner = small(&mut at)?;
            if left > 0 {
                start = start.checked_add(far(&mut at)?)?;
            }
            if left == 0 || wanted < start {
                return Some(owner as usize);
            }
        }
        None
    }

    fn company(&self, owner: usize) -> Option<Company> {
        // The first one stands for nobody.
        (1..self.owners).contains(&owner).then_some(())?;
        let begins = self.begins();
        let texts = begins + 3 * (self.owners + 1);
        let at = |i: usize| number(begins + 3 * i, 3).map(|n| texts + n as usize);
        let text = std::str::from_utf8(TABLE.get(at(owner)?..at(owner + 1)?)?).ok()?;
        let (land, name) = text.split_at_checked(2)?;
        Some(Company { name, land: (land != "  ").then_some(land) })
    }
}

pub fn of(address: IpAddr) -> Option<Company> {
    let table = Table::open()?;
    let owner = match address {
        IpAddr::V4(ip) => table.owner(u32::from(ip).into(), HEAD, 4, table.v4),
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(ip) => table.owner(u32::from(ip).into(), HEAD, 4, table.v4),
            None => table.owner(first_48(ip), table.later(), 6, table.v6),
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

    /// Against the table as it was before, which only the PC where this was made has.
    #[test]
    #[ignore = "needs the old table"]
    fn says_the_same_as_before() {
        let old = std::fs::read(std::env::var("ALEFWALL_OLD_COMPANIES").unwrap()).unwrap();
        let n = |at: usize, bytes: usize| old[at..at + bytes].iter().rev().fold(0u64, |sum, &b| sum << 8 | u64::from(b));
        let [v4, v6, owners] = [8, 12, 16].map(|at| n(at, 4) as usize);
        let names = HEAD + 7 * v4 + 9 * v6;
        let company = |owner: usize| (owner > 0).then(|| {
            let [from, to] = [owner, owner + 1].map(|i| names + 3 * (owners + 1) + n(names + 3 * i, 3) as usize);
            std::str::from_utf8(&old[from..to]).unwrap()
        });
        let mut asked = 0;
        for (starts, bytes, count) in [(HEAD, 4, v4), (HEAD + 7 * v4, 6, v6)] {
            for i in 0..count {
                let first = n(starts + i * bytes, bytes);
                let last = if i + 1 < count { n(starts + (i + 1) * bytes, bytes) - 1 } else { (1 << (8 * bytes)) - 1 };
                let expected = company(n(starts + count * bytes + 3 * i, 3) as usize);
                for value in [first, (first + 1).min(last), first + (last - first) / 2, last.saturating_sub(1).max(first), last] {
                    // The last address of a /48 too.
                    let ips: &[IpAddr] = if bytes == 4 { &[IpAddr::V4((value as u32).into())] } else { &[0, u128::MAX >> 48].map(|rest| IpAddr::V6((u128::from(value) << 80 | rest).into())) };
                    for ip in ips {
                        // Addresses of version 4 written as version 6 are looked up as such.
                        if matches!(ip, IpAddr::V6(ip) if ip.to_ipv4_mapped().is_some()) { continue; }
                        let now = of(*ip).map(|c| format!("{}{}", c.land.unwrap_or("  "), c.name));
                        assert_eq!(now.as_deref(), expected, "{ip}");
                        asked += 1;
                    }
                }
            }
        }
        println!("{asked} addresses in {v4} + {v6} places");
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

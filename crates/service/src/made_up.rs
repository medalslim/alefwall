//! For tests: made-up events about this very program. No code here can ask Windows for real
//! ones.

use std::{
    collections::{HashMap, HashSet},
    env,
    net::IpAddr,
    sync::{
        Arc, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use alefwall_core::counting::{Amount, PROVIDER};
use alefwall_watch::flows::{self, Ends, Listed, State};
use windows::Win32::System::Diagnostics::Etw::EVENT_RECORD;

use crate::heard::{HEARD, event};

/// Nothing of what this PC really does belongs in a test.
pub fn listed() -> Listed {
    let many = env::var("ALEFWALL_SERVICE_LINKS").ok().and_then(|many| many.parse().ok()).unwrap_or(0);
    Listed { links: (0..many).map(|n| (ends(n), State::Open)).collect(), ..Listed::default() }
}

fn ends(n: u16) -> Ends {
    Ends { pid: std::process::id(), udp: false, local: [192, 0, 2, 1].into(), local_port: n, remote: [142, 250, 1, 1].into(), port: 443 }
}

pub fn mine() -> HashSet<IpAddr> {
    HashSet::new()
}

/// A download as fast as asked for, through the same counting as Windows' real events. Nine in
/// ten events belong to two connections, the rest to all the others.
struct Fast {
    stop: Arc<AtomicBool>,
    given: Option<JoinHandle<(u64, u64, u64)>>,
    taken: u64,
}

impl Fast {
    /// Windows reported about this much with each event of a real download.
    const BYTES: u32 = 1_300;

    /// Live video as it comes through a mesh network: small packets, each once for the app and
    /// once with its wrapping, and a few answers. In megabits, as people know it from there.
    fn stream(megabits: u64) -> Self {
        const VIDEO: u32 = 1_040;
        let stop = Arc::new(AtomicBool::new(false));
        let ends = stop.clone();
        let given = thread::spawn(move || {
            let packet = |bytes: u32, there: [u8; 4], here: [u8; 4], port: u16| {
                let ends = [std::process::id().to_le_bytes(), bytes.to_le_bytes(), there, here].concat();
                [ends, [port.to_be_bytes(), [0, 9]].concat()].concat()
            };
            let mut kinds = [
                (43, packet(VIDEO, [100, 64, 0, 9], [100, 64, 0, 2], 47_998)),
                (43, packet(VIDEO + 60, [203, 0, 113, 8], [192, 0, 2, 1], 41_641)),
                (42, packet(60, [100, 64, 0, 9], [100, 64, 0, 2], 47_999)),
            ];
            let (begin, mut events, mut bytes) = (Instant::now(), 0u64, 0u64);
            while !ends.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(20));
                let due = begin.elapsed().as_millis() as u64 * megabits * 125 / u64::from(VIDEO);
                while events < due {
                    let answer = usize::from(events.is_multiple_of(50));
                    for (id, data) in &mut kinds[..2 + answer] {
                        let mut record = EVENT_RECORD { UserDataLength: data.len() as u16, UserData: data.as_mut_ptr().cast(), ..Default::default() };
                        (record.EventHeader.ProviderId, record.EventHeader.EventDescriptor.Id) = (PROVIDER, *id);
                        // SAFETY: the record and its data live until the end of this.
                        unsafe { event(&mut record) };
                    }
                    events += 1;
                    bytes += u64::from(2 * VIDEO + 60);
                }
            }
            (events * 2, bytes, begin.elapsed().as_secs())
        });
        Self { stop, given: Some(given), taken: 0 }
    }

    fn start(megabytes: u64) -> Self {
        let links = env::var("ALEFWALL_SERVICE_LINKS").ok().and_then(|many| many.parse().ok()).unwrap_or(2).max(3);
        let stop = Arc::new(AtomicBool::new(false));
        let ends = stop.clone();
        let given = thread::spawn(move || {
            let me = std::process::id().to_le_bytes();
            let mut data = [me, Self::BYTES.to_le_bytes(), [142, 250, 1, 1], [192, 0, 2, 1]].concat();
            data.extend([443u16.to_be_bytes(), [0; 2]].concat());
            let mut record = EVENT_RECORD { UserDataLength: data.len() as u16, UserData: data.as_mut_ptr().cast(), ..Default::default() };
            (record.EventHeader.ProviderId, record.EventHeader.EventDescriptor.Id) = (PROVIDER, 11);
            let (begin, mut events) = (Instant::now(), 0);
            while !ends.load(Ordering::Relaxed) {
                // They come a buffer at a time.
                thread::sleep(Duration::from_millis(20));
                let due = begin.elapsed().as_millis() as u64 * megabytes * 1_000 / u64::from(Self::BYTES);
                while events < due {
                    let port = if events % 10 < 9 { events % 2 } else { events / 10 % links };
                    data[18..].copy_from_slice(&(port as u16).to_be_bytes());
                    record.UserData = data.as_mut_ptr().cast();
                    // SAFETY: the record and its data live until the end of this.
                    unsafe { event(&mut record) };
                    events += 1;
                }
            }
            (events, events * u64::from(Self::BYTES), begin.elapsed().as_secs())
        });
        Self { stop, given: Some(given), taken: 0 }
    }
}

pub struct Events {
    how: String,
    looks: u32,
    ended: bool,
    fast: Option<Fast>,
}

pub type Taken = (HashMap<u32, Amount>, Vec<(u32, IpAddr)>, HashMap<Ends, flows::Heard>, bool, bool);

impl Events {
    pub fn start() -> Option<Self> {
        let how = env::var("ALEFWALL_SERVICE_TEST").unwrap_or_default();
        let fast = how.strip_prefix("fast:").and_then(|speed| speed.parse().ok()).map(Fast::start).or_else(|| how.strip_prefix("stream:")?.parse().ok().map(Fast::stream));
        (how != "denied").then_some(Self { how, looks: 0, ended: false, fast })
    }

    #[cfg(test)]
    pub fn made_up(how: &str) -> Self {
        Self { how: how.into(), looks: 0, ended: false, fast: None }
    }

    pub fn end(&mut self) {
        self.ended = true;
    }

    pub fn running(&self) -> bool {
        !self.ended && (self.how != "lost" || self.looks < 2)
    }

    pub fn take(&mut self, mine: &HashSet<IpAddr>) -> Taken {
        self.looks += 1;
        if let Some(fast) = &mut self.fast {
            let given = if self.ended {
                fast.stop.store(true, Ordering::Relaxed);
                fast.given.take().and_then(|given| given.join().ok())
            } else {
                None
            };
            let (counted, opened, flows, crowded) = HEARD.lock().unwrap_or_else(PoisonError::into_inner).take(mine);
            fast.taken += counted.values().map(|amount| amount.down).sum::<u64>();
            if let Some((events, bytes, seconds)) = given {
                println!("{events} events in {seconds} s, {bytes} bytes given, {} counted", fast.taken);
            }
            return (counted, opened, flows, false, crowded);
        }
        if self.how == "crash" && self.looks == 3 {
            panic!("on purpose");
        }
        let me = std::process::id();
        // A network of Google, which the list of companies knows.
        let opened = vec![(me, [142, 250, 1, 1].into())];
        // A little more arrives while they end.
        let amount = Amount { down: 3_000 + if self.ended { 7 } else { 0 }, up: 200 };
        // A new one each second, and one that stays.
        let flows = [(ends(60_000), self.looks == 1), (ends(50_000 + self.looks as u16 % 9_000), true)];
        let flows = flows.map(|(ends, new)| (ends, flows::Heard { amount, opened: new.then_some(false), closed: ends.local_port < 60_000, ..flows::Heard::default() }));
        (HashMap::from([(me, amount)]), opened, flows.into(), self.how == "drops", false)
    }
}

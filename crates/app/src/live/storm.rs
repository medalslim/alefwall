//! A made-up PC with far more going on than any real one: hundreds of apps, and in every
//! look hundreds of new connections. Each look is one minute of history. For tests only.

use super::*;

pub struct Storm {
    apps: u32,
    book: Book,
    news: News,
    kept: Kept,
    turn: u64,
    flows: Flows,
    table: Table,
    /// Looks in each minute, and looks until the next app takes the place of one, if ever.
    pace: (u64, u64),
}

/// New connections in every look. Each stays open for three.
pub const OPENING: u64 = 400;
/// Connections that stay for as long as it runs.
pub const STAYING: u32 = 3_000;

impl Storm {
    pub fn new(apps: u32, folder: &Path) -> Self {
        let (diary, _) = Diary::load(&folder.join("history.txt"));
        let kept = Kept::new(diary, folder.join("history.txt"), 224_000_000);
        Self { apps, book: Book::default(), news: News::default(), kept, turn: 0, flows: Flows::default(), table: Table::default(), pace: (1, 0) }
    }

    /// As on a real PC: many looks a minute, and apps that come and go.
    pub fn pace(mut self, minute: u64, change: u64) -> Self {
        self.pace = (minute.max(1), change);
        self
    }

    pub fn look(&mut self) -> World {
        self.turn += 1;
        let mut look = Look { time: self.turn as f64, minute: 224_000_000 + self.turn / self.pace.0, ..Look::default() };
        look.status.vpn = Vpn::On;
        let place = |pid: u32, n: u64| Link {
            pid,
            local: [192, 168, 1, 5].into(),
            local_port: 1024 + (n % 60_000) as u16,
            remote: [13, 107, (n / 200 % 250) as u8, (n % 200) as u8 + 1].into(),
            port: [443, 80, 5223, 27020][n as usize % 4],
        };
        let from = self.turn.checked_div(self.pace.1).unwrap_or(0) as u32 % 400;
        for app in from..from + self.apps {
            let pid = 100 + app * 4;
            look.paths.insert(pid, format!("C:\\Program Files\\Example {app}\\example{app}.exe").into());
            look.links.push(place(pid, u64::from(app)));
            look.counted.amounts.insert(pid, Amount { down: (u64::from(app) * 7919 + self.turn * 104_729) % 3_000_000, up: 2_000 });
        }
        if lines::is_listing() {
            look.links.extend((0..STAYING).map(|n| Link {
                pid: 100 + n % self.apps * 4,
                local: [192, 168, 1, 5].into(),
                local_port: 1024 + n as u16,
                remote: [52, (n / 200) as u8, 7, (n % 200) as u8 + 1].into(),
                port: 443,
            }));
        }
        for n in self.turn.saturating_sub(2) * OPENING..(self.turn + 1) * OPENING {
            look.links.push(place(100 + (n * 31 % u64::from(self.apps)) as u32 * 4, 1000 + n));
        }
        (look.counted.on, look.counted.seconds) = (true, 1);
        look.opened = self.news.since(&look.links);
        let about = |path: &Path| {
            let name = file_name(&path.to_string_lossy()).trim_end_matches(".exe").to_string();
            Some(About { doubt: None, paper: None, name: Some(name), signature: Signature::None, tool: false, says: None, print: None })
        };
        let mut world = self.book.write(&look, &mut self.kept, about);
        if lines::is_listing() {
            heard(&mut self.flows, &mut self.table, &look, true);
            world.lines = Some(Arc::new(self.table.write(&look, &world, about)));
        }
        if doors::is_reading() {
            // One port each, and hundreds for the first.
            let door = |pid, port| Door { pid, udp: false, address: [0, 0, 0, 0].into(), port };
            let mut open: Vec<_> = (0..self.apps).map(|n| door(100 + n * 4, 2000 + n as u16)).collect();
            open.extend((0..900).map(|n| door(100, 10_000 + n)));
            world.ports = Some(Arc::new(doors::put_together(&open, Some(&super::made_up_wall()), &look, &world, &HashMap::new(), &mut HashMap::new(), about)));
        }
        // Seldom, because hours pass here in seconds, and all of it goes to the disk.
        if self.turn % 120 == 0 {
            self.kept.save_at(look.minute);
        } else if self.turn % 5 == 0 && self.apps <= 100 {
            self.kept.save_recent_at(look.minute);
        }
        world
    }
}

/// How long this thread has really worked. Other programs that keep the PC busy don't count,
/// so a limit on it can stay tight.
#[cfg(test)]
pub fn worked() -> Duration {
    use windows::Win32::{Foundation::FILETIME, System::Threading::{GetCurrentThread, GetThreadTimes}};
    let mut times = [FILETIME::default(); 4];
    let [begin, end, kernel, user] = &mut times;
    // SAFETY: Windows writes the four times of this thread.
    unsafe { GetThreadTimes(GetCurrentThread(), begin, end, kernel, user) }.expect("times");
    let ticks = |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    Duration::from_nanos((ticks(times[2]) + ticks(times[3])) * 100)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::{Filter, State};

    #[test]
    fn five_hundred_apps_and_hundreds_of_new_connections_in_each_look() {
        let folder = std::env::temp_dir().join(format!("alefwall-storm-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut storm = Storm::new(500, &folder);
        let mut slowest = Duration::ZERO;
        for turn in 0..60 {
            let start = worked();
            let world = storm.look();
            slowest = slowest.max(worked() - start);
            // All are in the list, and the row that the history keeps for too many new ones.
            let shared = usize::from(world.app(alefwall_core::diary::OTHERS).is_some());
            assert!(turn == 0 || shared == 1);
            assert_eq!(world.apps.len(), 500 + shared);
            assert!(world.order.iter().filter(|&&app| world.wanted(app, "", Filter::All, false, &State::default())).count() >= 500);
            assert!(turn == 0 || world.apps.iter().any(|app| app.power[0] > 0.0));
        }
        assert!(slowest < Duration::from_millis(500), "{slowest:?}");
        // A hidden app stays hidden when others come first.
        let world = storm.look();
        let state = State { hidden: [world.apps[250].key.clone()].into(), ..State::default() };
        let mut other = Storm::new(300, &folder);
        other.book.place("something else".into(), "");
        let world = other.look();
        let hidden: Vec<_> = world.order.iter().filter(|&&app| world.wanted(app, "", Filter::Hidden, false, &state)).collect();
        assert_eq!(hidden.iter().map(|&&i| world.apps[i].name.as_str()).collect::<Vec<_>>(), ["example250"]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// For a window that stays open for days: connections that come and go leave nothing behind,
    /// and an app that was online once costs little.
    #[test]
    fn hours_of_looks_leave_nothing_behind() {
        let folder = std::env::temp_dir().join(format!("alefwall-storm-hours-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut storm = Storm::new(40, &folder).pace(60, 0);
        let mut world = storm.look();
        let mut after = |storm: &mut Storm, looks| {
            (0..looks).for_each(|_| world = storm.look());
            (crate::weigh::held(), world.apps.len() as isize)
        };
        let (first, apps) = after(&mut storm, 600);
        let (later, same) = after(&mut storm, 1_200);
        assert_eq!(apps, same);
        assert!(later - first < 20_000, "{} bytes more after 1200 looks", later - first);
        let (_, most, _) = crate::weigh::weigh(|| storm.look());
        assert!(most < 600_000, "{most} bytes on the way");
        storm.pace.1 = 20;
        let (more, all) = after(&mut storm, 400);
        let new = all - apps;
        assert!(new >= 20, "{new} new apps");
        assert!((more - later) / new < 6_000, "{} bytes for each new app", (more - later) / new);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn thousands_of_connections_are_all_in_the_list() {
        let folder = std::env::temp_dir().join(format!("alefwall-storm-list-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        lines::listing(true);
        let mut storm = Storm::new(500, &folder);
        let mut slowest = Duration::ZERO;
        for _ in 0..70 {
            let start = worked();
            let world = storm.look();
            slowest = slowest.max(worked() - start);
            let lines = world.lines.unwrap();
            let open = lines.all.iter().filter(|line| !line.ended()).count();
            // One for each app, those that stay, and the last three lots.
            let wanted = 500 + STAYING as usize + OPENING as usize * storm.turn.min(3).max(1) as usize;
            assert!((wanted..=wanted + OPENING as usize).contains(&open), "{open} of {wanted}");
            assert!(lines.all.len() <= alefwall_watch::flows::MOST);
            assert_eq!(lines.lost, 0);
        }
        lines::listing(false);
        assert!(slowest < Duration::from_millis(700), "{slowest:?}");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn more_apps_than_are_told_apart_do_no_harm() {
        let folder = std::env::temp_dir().join(format!("alefwall-storm-more-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut storm = Storm::new(MOST_APPS as u32 + 150, &folder);
        (0..5).for_each(|_| assert_eq!(storm.look().apps.len(), MOST_APPS));
        std::fs::remove_dir_all(folder).unwrap();
    }
}

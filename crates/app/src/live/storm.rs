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
}

/// New connections in every look. Each stays open for three.
pub const OPENING: u64 = 400;
/// Connections that stay for as long as it runs.
pub const STAYING: u32 = 3_000;

impl Storm {
    pub fn new(apps: u32, folder: &Path) -> Self {
        let (diary, _) = Diary::load(&folder.join("history.txt"));
        let kept = Kept::new(diary, folder.join("history.txt"), 224_000_000);
        Self { apps, book: Book::default(), news: News::default(), kept, turn: 0, flows: Flows::default(), table: Table::default() }
    }

    pub fn look(&mut self) -> World {
        self.turn += 1;
        let mut look = Look { time: self.turn as f64, minute: 224_000_000 + self.turn, ..Look::default() };
        look.status.vpn = Vpn::On;
        let place = |pid: u32, n: u64| Link {
            pid,
            local: [192, 168, 1, 5].into(),
            local_port: 1024 + (n % 60_000) as u16,
            remote: [13, 107, (n / 200 % 250) as u8, (n % 200) as u8 + 1].into(),
            port: [443, 80, 5223, 27020][n as usize % 4],
        };
        for app in 0..self.apps {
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
            Some(About { name: Some(name), signature: Signature::None, tool: false, says: None, print: None })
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
            world.ports = Some(Arc::new(doors::put_together(&open, Some(&super::made_up_wall()), &look, &world, &HashMap::new(), about)));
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
            let start = Instant::now();
            let world = storm.look();
            slowest = slowest.max(start.elapsed());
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

    #[test]
    fn thousands_of_connections_are_all_in_the_list() {
        let folder = std::env::temp_dir().join(format!("alefwall-storm-list-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        lines::listing(true);
        let mut storm = Storm::new(500, &folder);
        let mut slowest = Duration::ZERO;
        for _ in 0..70 {
            let start = Instant::now();
            let world = storm.look();
            slowest = slowest.max(start.elapsed());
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

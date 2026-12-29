//! The window's side of the Alefwall service, which watches and keeps the history even when
//! the window is closed. The window asks it for numbers and never waits on the thread that draws.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use alefwall_core::{SERVICE_NAME, diary::Diary};
use alefwall_service::{
    SERVICE_FILE, home,
    link::{self, Link, Trouble},
    who::{Team, only_administrators_change},
    wire::Question,
};
use alefwall_watch::kept::{History, Kept, Order as Wish};

use alefwall_watch::vpn::Carriers;

use super::{Look, data::Counted, lines::Table};
use crate::{my_data::Moved, safety::locked};

/// How the service is doing, for Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Health {
    /// There is no service, or not for this copy of the window.
    None,
    Asking,
    Fine,
    /// It watches connections, but Windows gives it no amounts.
    NoAmounts,
    /// Its history can't be written.
    NotSaving,
    Away,
    Stranger,
}

impl Health {
    /// One plain line for Settings. Empty without a service.
    pub fn words(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Asking => "Asking how it's doing",
            Self::Fine => "Watching, also when this window is closed",
            Self::NoAmounts => "Watching connections. Data can't be counted right now",
            Self::NotSaving => "Watching, but it can't save your history",
            Self::Away => "Not answering, so new activity may be missing",
            Self::Stranger => "Stopped for safety: another program answered",
        }
    }
}

impl Health {
    /// What is worth a line above the list.
    pub fn trouble(self) -> &'static str {
        match self {
            Self::Away => "The Alefwall service isn't answering, so new activity may be missing.",
            Self::NotSaving => "The Alefwall service can't save your history.",
            Self::Stranger => "Another program answered in place of the Alefwall service, so Alefwall doesn't listen to it.",
            _ => "",
        }
    }
}

/// Seconds between two tries to reach it.
const AGAIN: Duration = Duration::from_secs(10);
/// The longest wait for something the person clicked on.
const CLICK: Duration = Duration::from_millis(1_500);

#[derive(Clone)]
pub struct Service {
    team: Team,
    /// This person's history, which only the service can change.
    file: PathBuf,
    /// What this window kept before there was a service. Only read, until the person deletes
    /// their history.
    before: PathBuf,
    health: Arc<AtomicU8>,
}

impl Service {
    /// The installed service, if this window is the one that belongs to it.
    pub fn find(folder: &Path) -> Option<Self> {
        let team = Team::here()?;
        let ours = link::installed(SERVICE_NAME) && only_administrators_change(&team.folder) && team.folder.join(SERVICE_FILE).is_file();
        let file = home::history(&home::root()?, &home::me()?);
        ours.then(|| Self::new(team, file, folder))
    }

    fn new(team: Team, file: PathBuf, folder: &Path) -> Self {
        Self { team, file, before: folder.join("history.txt"), health: Arc::new(AtomicU8::new(Health::Asking as u8)) }
    }

    /// For tests: a service in a practice folder.
    #[cfg(feature = "trial")]
    pub fn practice(folder: PathBuf, pipe: String, mine: &Path) -> Self {
        let file = home::history(&folder.join("data"), &home::me().unwrap());
        Self::new(Team::practice(folder, pipe), file, mine)
    }

    pub fn health(&self) -> Health {
        use Health::*;
        let now = self.health.load(Ordering::Relaxed);
        [None, Asking, Fine, NoAmounts, NotSaving, Away, Stranger].into_iter().find(|one| *one as u8 == now).unwrap_or(Away)
    }

    fn set(&self, health: Health) {
        self.health.store(health as u8, Ordering::Relaxed);
    }

    /// The service keeps the history from now on, and the window shows what it has.
    fn entrust(&self, kept: &mut Kept) {
        let mine = self.clone();
        kept.entrust(Diary::load_only(&self.file).or_new(&self.file), Box::new(move |wish| mine.wish(wish)));
    }

    /// At the start: shows what the service kept last, even before it answers. If it never
    /// took over, the window's own history stays until it does.
    pub fn show(&self, kept: &mut Kept) {
        if home::brought(&self.file).exists() {
            self.entrust(kept);
        }
    }

    /// Something the person clicked on. Gives up after a moment, so the window never hangs.
    fn wish(&self, wish: Wish) -> bool {
        let all = matches!(wish, Wish::Delete);
        let question = match wish {
            Wish::Keep(days) => Question::Keep(days),
            Wish::Accept(key) => Question::Accept(key),
            Wish::Delete => Question::Delete,
        };
        let (team, (give, take)) = (self.team.clone(), mpsc::channel());
        let ask = move || _ = give.send(Link::open(&team).and_then(|mut link| link.done(&question)) == Ok(true));
        let asked = thread::Builder::new().name("wish".into()).stack_size(256 * 1024).spawn(ask).is_ok();
        let done = asked && take.recv_timeout(CLICK).unwrap_or(false);
        // The files from before the service say the same, so they go too.
        done && (!all || Diary::default().delete(&self.before).is_ok())
    }
}

/// The talk with the service, on the data thread.
pub struct Talk {
    service: Service,
    link: Option<Link>,
    tried: Option<Instant>,
}

impl Talk {
    pub fn new(service: Service) -> Self {
        Self { service, link: None, tried: None }
    }

    /// What happened since the last time: amounts, new connections, and the programs that
    /// have already ended.
    pub fn news(&mut self, history: &History) -> Option<(Counted, HashMap<u32, usize>, HashMap<u32, PathBuf>, Carriers)> {
        if self.link.is_none() && self.tried.is_none_or(|then| then.elapsed() > AGAIN) {
            self.tried = Some(Instant::now());
            match self.begin(history) {
                Ok(link) => self.link = Some(link),
                Err(trouble) => self.fail(trouble),
            }
        }
        let news = match self.link.as_mut()?.news() {
            Ok(news) => news,
            Err(trouble) => {
                // It may only have been started anew, so it is asked again at once.
                (self.link, self.tried) = (None, None);
                self.fail(trouble);
                return None;
            }
        };
        if self.service.health() != Health::NotSaving {
            self.service.set(if news.counting { Health::Fine } else { Health::NoAmounts });
        }
        let mut counted = Counted { on: news.counting, missed: news.missed, private: news.private, seconds: news.seconds as usize, ways: Some(news.ways), ..Counted::default() };
        let (mut opened, mut paths) = (HashMap::new(), HashMap::new());
        for program in news.programs {
            if program.amount != Default::default() {
                counted.amounts.insert(program.pid, program.amount);
            }
            if program.opened > 0 {
                opened.insert(program.pid, program.opened as usize);
            }
            if !program.path.is_empty() {
                paths.insert(program.pid, program.path.into());
            }
        }
        Some((counted, opened, paths, Carriers { pids: news.carriers.into_iter().collect(), unsure: news.twice }))
    }

    /// Whose networks the data went to, up to now. Only the service knows that, so it writes
    /// it down first. The totals are here already, and are never newer.
    pub fn moved(&mut self, history: &History, minute: u64) -> Option<Moved> {
        match self.link.as_mut()?.done(&Question::Save) {
            Ok(true) => {}
            Ok(false) => return None,
            Err(trouble) => {
                (self.link, self.tried) = (None, None);
                self.fail(trouble);
                return None;
            }
        }
        let mut kept = locked(history);
        kept.diary.load_places(&self.service.file);
        Some(Moved::read(&kept.diary, minute))
    }

    /// The service answered the last time.
    pub fn is_on(&self) -> bool {
        self.link.is_some()
    }

    /// All connections that changed since the last time. It asks again until it has them all.
    pub fn links(&mut self, table: &mut Table, look: &Look) {
        // A full table takes seven.
        for _ in 0..12 {
            let Some(link) = &mut self.link else { return *table = Table::default() };
            match link.links(table.since) {
                Ok(links) => {
                    let more = links.more;
                    table.take(links, look);
                    if !more { return; }
                }
                Err(trouble) => {
                    (self.link, self.tried) = (None, None);
                    self.fail(trouble);
                }
            }
        }
    }

    fn fail(&self, trouble: Trouble) {
        self.service.set(if trouble == Trouble::Away { Health::Away } else { Health::Stranger });
    }

    fn begin(&self, history: &History) -> Result<Link, Trouble> {
        let mut link = Link::open(&self.service.team)?;
        let status = link.status()?;
        let moved = status.brought || self.move_over(&mut link)?;
        // Asks it to write everything down, and reads that.
        let saves = link.done(&Question::Save)? && moved;
        self.service.set(if saves { Health::Fine } else { Health::NotSaving });
        if saves {
            self.service.entrust(&mut locked(history));
        }
        Ok(link)
    }

    /// Copies the history from before the service, and looks whether all of it arrived. The
    /// old files stay as they are.
    fn move_over(&self, link: &mut Link) -> Result<bool, Trouble> {
        let old = Diary::load_only(&self.service.before);
        let went = link.bring(old.text().as_bytes(), &old.packed())?;
        Ok(went && Diary::load_only(&self.service.file).holds(&old))
    }
}

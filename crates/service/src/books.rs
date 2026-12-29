//! What each person's apps did. Everybody has a history of their own, and is told only about
//! their own programs and those of Windows itself.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs, io,
    net::IpAddr,
    path::{Path, PathBuf},
};

use alefwall_core::{
    companies,
    counting::Amount,
    diary::Diary,
    exact::text,
    ways::{self, Ways},
};
use alefwall_service::home;
use alefwall_service::wire::{LINK_ROOM, LONGEST_ANSWER, Links, MOST, MOST_BROUGHT, MOST_LINKS, News, Program, Question, Row, Status, room, sendable};
use alefwall_watch::{
    vpn::Carriers,
    apps::{LOST, SERVICES, WINDOWS_ITSELF, key},
    flows::{Ends, Flows, Heard, Listed, Unread},
    kept::{Kept, local_minute},
    net::{Link, is_nearby},
};

/// Seconds between two saves, as in the window without a service.
const SAVE: u64 = 900;
const SAVE_RECENT: u64 = 50;
/// How long "some were missed" is said.
const LATELY: u64 = 120;
/// People who can be signed in at once and are told apart.
const MOST_PEOPLE: usize = 32;
/// Programs that wait to be told to one window.
const MOST_WAITING: usize = 4_000;

/// What the watching brought since the last time.
#[derive(Default)]
pub struct Seen {
    pub minute: u64,
    /// Seconds since the service began, and since the last time.
    pub time: u64,
    pub seconds: u32,
    /// Windows' events come in, and some of them were dropped.
    pub counting: bool,
    pub missed: bool,
    /// There were too many connections for the list, but nothing went uncounted.
    pub crowded: bool,
    /// Without what a VPN carried, which was counted already for the apps it carries it for.
    pub amounts: HashMap<u32, Amount>,
    /// The same amounts, by the way they went.
    pub ways: HashMap<u32, Ways>,
    /// Bytes that Windows sent once more, by program. They are in none of the amounts.
    pub repeated: HashMap<u32, u64>,
    /// And by company, as far as that can be told.
    pub places: Vec<(u32, &'static str, Amount)>,
    pub opened: Vec<(u32, IpAddr)>,
    /// All open connections, every now and then.
    pub links: Vec<Link>,
    /// The same list with everything in it, and what each connection did since the last time.
    pub listed: Option<Listed>,
    pub flows: HashMap<Ends, Heard>,
    pub paths: HashMap<u32, PathBuf>,
    /// In whose session each program runs. 0 is Windows' own.
    pub sessions: HashMap<u32, u32>,
    /// The programs that carry a VPN.
    pub carriers: Carriers,
    /// Data went through a private network lately.
    pub private: bool,
}

struct Person {
    kept: Kept,
    /// A file that says so, once `brought` is true.
    marker: PathBuf,
    saved: u64,
    saved_recent: u64,
    saves: bool,
    /// The history from before the service has come, or is not wanted any more.
    brought: bool,
    /// Its pieces, as they arrive: text and packed days.
    pieces: [Vec<u8>; 2],
}

/// One window or tray icon.
struct Client {
    sid: String,
    waiting: BTreeMap<u32, Program>,
    told: HashMap<u32, String>,
    seconds: u32,
    missed: bool,
    ways: Ways,
}

/// Makes a folder that only this person can read, besides administrators.
pub type Fence = fn(&Path, &str) -> io::Result<()>;

pub struct Books {
    root: PathBuf,
    fence: Fence,
    people: BTreeMap<String, Person>,
    /// Who is signed in, by session.
    signed_in: HashMap<u32, String>,
    clients: HashMap<u64, Client>,
    next: u64,
    time: u64,
    counting: bool,
    missed_at: Option<u64>,
    crowded_at: Option<u64>,
    unread: Unread,
    carriers: Carriers,
    private: bool,
    /// Every connection, for the list in the window. Never written down.
    flows: Flows,
}

/// Real people have such numbers. Services and Windows itself do not.
pub fn is_person(sid: &str) -> bool {
    let rest = sid.strip_prefix("S-1-5-21-").or_else(|| sid.strip_prefix("S-1-12-1-"));
    sid.len() < 100 && rest.is_some_and(|rest| rest.split('-').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())))
}

impl Person {
    fn load(root: &Path, sid: &str, time: u64) -> Self {
        let file = home::history(root, sid);
        let (diary, _) = Diary::load(&file);
        let marker = home::brought(&file);
        let brought = marker.exists();
        Self { kept: Kept::new(diary, file, local_minute()), marker, saved: time, saved_recent: time, saves: true, brought, pieces: Default::default() }
    }

    fn save(&mut self, time: u64) {
        (self.saved, self.saved_recent) = (time, time);
        self.kept.save();
        self.saves = !self.kept.unsaved;
    }

    /// A piece has to follow the one before it.
    fn bring(&mut self, packed: bool, from: u32, all: u32, bytes: &[u8]) -> bool {
        let pieces = &mut self.pieces[usize::from(packed)];
        if from == 0 {
            pieces.clear();
        }
        let fits = !self.brought && pieces.len() == from as usize && from as usize + bytes.len() <= (all as usize).min(MOST_BROUGHT);
        if fits {
            pieces.extend(bytes);
        }
        fits
    }

    /// Takes in the earlier history, if it can be read.
    fn take_in(&mut self, time: u64) -> bool {
        let [text, days] = std::mem::take(&mut self.pieces);
        if self.brought {
            return false;
        }
        let Some(mut diary) = String::from_utf8(text).ok().and_then(|text| Diary::parse(&text)) else { return false };
        if !diary.unpack(&days) {
            return false;
        }
        diary.forget_future(local_minute());
        let mut diary = diary.renamed();
        diary.join(self.kept.diary.clone());
        self.kept.replace(diary);
        self.save(time);
        self.brought = self.saves && fs::write(&self.marker, "").is_ok();
        self.brought
    }

    fn delete(&mut self) -> bool {
        self.pieces = Default::default();
        // What was deleted here must not come back from the older files.
        self.brought = fs::write(&self.marker, "").is_ok();
        self.kept.delete()
    }
}

/// What one app did, all its programs together.
#[derive(Default)]
struct Did {
    path: String,
    amount: Amount,
    links: usize,
    opened: usize,
    places: HashSet<IpAddr>,
}

impl Books {
    pub fn new(root: PathBuf, fence: Fence) -> Self {
        Self { root, fence, people: BTreeMap::new(), signed_in: HashMap::new(), clients: HashMap::new(), next: 0, time: 0, counting: false, missed_at: None, crowded_at: None, unread: Unread::Nothing, carriers: Carriers::default(), private: false, flows: Flows::default() }
    }

    /// Programs that have a connection and still no name.
    pub fn nameless(&self) -> Vec<u32> {
        self.flows.nameless().collect()
    }

    fn folder(&self, sid: &str) -> PathBuf {
        self.root.join("people").join(sid)
    }

    /// Who is signed in now. Only people who have opened Alefwall before are recorded.
    pub fn signed_in(&mut self, now: HashMap<u32, String>) {
        self.signed_in = now;
        let here: HashSet<_> = self.signed_in.values().cloned().collect();
        let gone: Vec<_> = self.people.keys().filter(|sid| !here.contains(*sid) && !self.clients.values().any(|client| client.sid == **sid)).cloned().collect();
        for sid in gone {
            if let Some(mut person) = self.people.remove(&sid) {
                person.save(self.time);
            }
        }
        for sid in here.into_iter().filter(|sid| is_person(sid)) {
            let folder = self.folder(&sid);
            if !self.people.contains_key(&sid) && self.people.len() < MOST_PEOPLE && folder.is_dir() {
                let person = Person::load(&self.root, &sid, self.time);
                self.people.insert(sid, person);
            }
        }
    }

    /// One person is here, and nobody else, so what nobody knows about is theirs.
    fn alone(&self) -> bool {
        let mut here = self.signed_in.values();
        here.next().is_some_and(|first| self.people.contains_key(first) && here.all(|other| other == first))
    }

    pub fn knows_session(&self, session: u32) -> bool {
        session == 0 || self.signed_in.contains_key(&session)
    }

    /// Several people are signed in at once.
    pub fn several(&self) -> bool {
        self.signed_in.len() > 1
    }

    /// Asks Windows' list anew. Where it says nothing about a session that still has programs,
    /// whoever opened Alefwall there is still the one.
    pub fn look_again(&mut self, mut now: HashMap<u32, String>, running: &HashSet<u32>) {
        for (session, sid) in &self.signed_in {
            if running.contains(session) {
                now.entry(*session).or_insert_with(|| sid.clone());
            }
        }
        self.signed_in(now);
    }

    /// A window or tray icon of this person has come. Gives it a number.
    pub fn welcome(&mut self, sid: &str, session: u32) -> Option<u64> {
        if !is_person(sid) || self.clients.values().filter(|client| client.sid == sid).count() >= 4 {
            return None;
        }
        if !self.people.contains_key(sid) {
            let folder = self.folder(sid);
            (self.people.len() < MOST_PEOPLE).then_some(())?;
            (self.fence)(&folder, sid).ok()?;
            self.people.insert(sid.into(), Person::load(&self.root, sid, self.time));
        }
        // Somebody else's account can be used for one window. The session stays with whom
        // Windows names, and that window is told only about Windows itself.
        self.signed_in.entry(session).or_insert_with(|| sid.into());
        self.next += 1;
        self.clients.insert(self.next, Client { sid: sid.into(), waiting: BTreeMap::new(), told: HashMap::new(), seconds: 0, missed: false, ways: Ways::default() });
        Some(self.next)
    }

    pub fn goodbye(&mut self, client: u64) {
        self.clients.remove(&client);
    }

    /// Puts what was seen into everybody's history.
    pub fn write(&mut self, seen: &Seen) {
        (self.time, self.counting) = (seen.time, seen.counting);
        self.carriers.clone_from(&seen.carriers);
        self.private = seen.private;
        self.flows.write(seen.time, &seen.flows, seen.listed.as_ref());
        self.flows.name(&seen.paths, &seen.sessions);
        if seen.missed {
            self.missed_at = Some(seen.time);
        }
        if seen.crowded {
            self.crowded_at = Some(seen.time);
        }
        if let Some(listed) = &seen.listed {
            self.unread = Unread::of(&listed.failed);
        }
        let alone = self.alone();
        let theirs = |signed_in: &HashMap<u32, String>, sid: &str, pid: u32| match seen.sessions.get(&pid) {
            Some(0) => true,
            Some(session) => signed_in.get(session).is_some_and(|owner| owner == sid),
            // It ended before anyone could tell whose it was.
            None => alone && signed_in.values().any(|owner| owner == sid),
        };
        for (sid, person) in &mut self.people {
            if !self.signed_in.values().any(|here| here == sid) {
                continue;
            }
            person.write(seen, |pid| theirs(&self.signed_in, sid, pid));
        }
        for client in self.clients.values_mut() {
            client.seconds = client.seconds.saturating_add(seen.seconds);
            client.missed |= seen.missed;
            seen.ways.iter().filter(|(pid, _)| theirs(&self.signed_in, &client.sid, **pid)).for_each(|(_, ways)| ways::join(&mut client.ways, ways));
            let mut add = |pid: u32, change: &dyn Fn(&mut Program)| {
                if !theirs(&self.signed_in, &client.sid, pid) {
                    return;
                }
                if client.waiting.len() >= MOST_WAITING && !client.waiting.contains_key(&pid) {
                    client.missed = true;
                    return;
                }
                let program = client.waiting.entry(pid).or_insert_with(|| Program { pid, ..Program::default() });
                if let Some(path) = seen.paths.get(&pid) {
                    program.path = text(path);
                }
                change(program);
            };
            for (&pid, amount) in &seen.amounts {
                add(pid, &|program| program.amount.join(*amount));
            }
            for (pid, _) in &seen.opened {
                add(*pid, &|program| program.opened = program.opened.saturating_add(1));
            }
        }
    }

    /// Saves everybody's history now, before the service ends.
    pub fn save_all(&mut self) {
        let time = self.time;
        self.people.values_mut().for_each(|person| person.save(time));
    }

    /// Answers one question of one client, about its own person only.
    pub fn answer(&mut self, client: u64, question: &Question) -> Option<alefwall_service::wire::Answer> {
        use alefwall_service::wire::Answer;
        let time = self.time;
        let missed = self.missed_at.is_some_and(|then| time - then < LATELY);
        let alone = self.alone();
        let client = self.clients.get_mut(&client)?;
        if let Question::Links(since) = question {
            let theirs = |session: Option<u32>| match session {
                Some(0) => true,
                Some(session) => self.signed_in.get(&session) == Some(&client.sid),
                None => alone && self.signed_in.values().any(|owner| *owner == client.sid),
            };
            let crowded = self.crowded_at.is_some_and(|then| time - then < LATELY);
            let links = links(&self.flows, *since, time, self.counting, missed, theirs);
            return Some(Answer::Links(Links { crowded, unread: self.unread, ..links }));
        }
        let person = self.people.get_mut(&client.sid)?;
        Some(match question {
            Question::Status => Answer::Status(Status { events: self.counting, missed, saves: person.saves, brought: person.brought, seconds: time }),
            Question::News => {
                let news = client.news(self.counting);
                Answer::News(News { carriers: self.carriers.pids.iter().copied().collect(), twice: self.carriers.unsure, private: self.private, ..news })
            }
            Question::Save => {
                person.save(time);
                // From here on it reads what comes, not what is in the file already.
                (client.waiting, client.seconds, client.missed) = (BTreeMap::new(), 0, false);
                Answer::Done(person.saves)
            }
            Question::Keep(days) => {
                person.kept.set_keep(*days);
                Answer::Done(!person.kept.unsaved)
            }
            Question::Accept(key) => {
                person.kept.accept(key);
                Answer::Done(!person.kept.unsaved)
            }
            Question::Delete => Answer::Done(person.delete()),
            Question::Bring { packed, from, all, bytes } => Answer::Done(person.bring(*packed, *from, *all, bytes)),
            Question::Brought => Answer::Done(person.take_in(time)),
            Question::Links(_) => unreachable!("answered above"),
        })
    }
}

/// The rows that changed since `since`, the oldest change first, as many as fit.
fn links(flows: &Flows, since: (u64, u32), now: u64, counting: bool, missed: bool, theirs: impl Fn(Option<u32>) -> bool) -> Links {
    let mut rows: Vec<_> = flows.rows().filter(|row| (row.changed, row.id) > since && theirs(row.session)).collect();
    rows.sort_unstable_by_key(|row| (row.changed, row.id));
    let mut links = Links { now, counting, missed, lost: flows.lost(), upto: since, ..Links::default() };
    let mut known: HashMap<*const u16, u16> = HashMap::new();
    let mut left = LONGEST_ANSWER - 64;
    let mut end = rows.len();
    for (at, row) in rows.iter().enumerate() {
        let path = row.path.as_ref().map(|path| (std::sync::Arc::as_ptr(path) as *const u16, text(path)));
        let new = path.as_ref().filter(|(here, text)| !known.contains_key(here) && sendable(text));
        let needs = LINK_ROOM + new.map_or(0, |(_, text)| 4 + text.len());
        if needs > left || at == MOST_LINKS {
            end = at;
            break;
        }
        left -= needs;
        if let Some((here, text)) = new {
            known.insert(*here, links.paths.len() as u16);
            links.paths.push(text.to_string());
        }
        links.rows.push(Row {
            id: row.id,
            ends: row.ends,
            inward: row.inward,
            began: row.began,
            seen_begin: row.seen_begin,
            state: row.state,
            amount: row.amount,
            path: path.and_then(|(here, _)| known.get(&here).copied()),
        });
    }
    links.more = end < rows.len();
    if let Some(last) = rows[..end].last() {
        links.upto = (last.changed, last.id);
    }
    links
}

impl Client {
    fn news(&mut self, counting: bool) -> News {
        let mut left = LONGEST_ANSWER - 256;
        let mut news = News { seconds: std::mem::take(&mut self.seconds), counting, missed: std::mem::take(&mut self.missed), ways: std::mem::take(&mut self.ways), ..News::default() };
        if self.told.len() > MOST_WAITING {
            self.told.clear();
        }
        while news.programs.len() < MOST {
            let Some((pid, mut program)) = self.waiting.pop_first() else { break };
            if self.told.get(&pid) == Some(&program.path) || !sendable(&program.path) {
                program.path.clear();
            }
            if room(&program.path) > left {
                self.waiting.insert(pid, program);
                break;
            }
            left -= room(&program.path);
            if !program.path.is_empty() {
                self.told.insert(pid, program.path.clone());
            }
            news.programs.push(program);
        }
        news
    }
}

impl Person {
    fn write(&mut self, seen: &Seen, theirs: impl Fn(u32) -> bool) {
        let mut apps: BTreeMap<String, Did> = BTreeMap::new();
        let mut add = |pid: u32, change: &mut dyn FnMut(&mut Did)| {
            if !theirs(pid) {
                return;
            }
            let path = seen.paths.get(&pid);
            let did = apps.entry(key(path, pid)).or_default();
            if let Some(path) = path {
                did.path = text(path);
            }
            change(did);
        };
        for link in &seen.links {
            add(link.pid, &mut |did| {
                did.links += 1;
                did.places.insert(link.remote);
            });
        }
        for (pid, remote) in &seen.opened {
            add(*pid, &mut |did| {
                did.opened += 1;
                did.places.insert(*remote);
            });
        }
        for (&pid, amount) in &seen.amounts {
            add(pid, &mut |did| did.amount.join(*amount));
        }
        let (diary, minute) = (&mut self.kept.diary, seen.minute);
        seen.ways.iter().filter(|(pid, _)| theirs(**pid)).for_each(|(_, ways)| diary.went(minute, ways));
        // Only the sum is kept.
        diary.repeat(minute, seen.repeated.iter().filter(|(pid, _)| theirs(**pid)).map(|(_, bytes)| bytes).sum());
        for (pid, place, amount) in seen.places.iter().filter(|(pid, ..)| theirs(*pid)) {
            diary.moved(&key(seen.paths.get(pid), *pid), place, minute, amount.up, amount.down);
        }
        diary.open(minute, seen.counting);
        if seen.missed {
            diary.miss(minute);
            self.kept.unsaved = true;
        }
        for (key, did) in &apps {
            // Windows also counts what an app only tried to send, so that alone isn't online.
            let name = self.name(key, &did.path);
            if did.links + did.opened == 0 && did.amount.down == 0 {
                self.kept.diary.meet(key, &did.path, &name, minute);
            } else if self.kept.diary.mark(key, &did.path, &name, minute) {
                self.kept.unsaved = true;
            }
            let diary = &mut self.kept.diary;
            if did.links + did.opened > 0 {
                diary.connect(key, minute, did.links.max(did.opened), did.opened);
            }
            self.kept.unsaved |= did.opened > 0 || did.amount != Amount::default();
            if did.amount != Amount::default() {
                diary.count(key, minute, did.amount.up, did.amount.down);
            }
            let companies: HashSet<_> = did.places.iter().filter(|place| !is_nearby(**place)).filter_map(|place| companies::of(*place)).map(|company| company.name).collect();
            companies.into_iter().for_each(|name| diary.reach(key, name, minute));
        }
        if seen.time - self.saved > SAVE {
            self.save(seen.time);
        } else if seen.time - self.saved_recent > SAVE_RECENT {
            self.saved_recent = seen.time;
            self.kept.save_recent();
        }
    }

    /// The name from before, or the file's. The service never reads the files themselves;
    /// the window does, and shows their real names.
    fn name(&self, key: &str, path: &str) -> String {
        match key {
            WINDOWS_ITSELF => return "Windows itself".into(),
            SERVICES => return "Windows services".into(),
            LOST => return "Unknown program".into(),
            _ => {}
        }
        if let Some(page) = self.kept.diary.page(key).filter(|page| !page.name.is_empty()) {
            return page.name.clone();
        }
        let file = path.rsplit('\\').next().unwrap_or(path);
        file.rsplit_once('.').map_or(file, |(name, _)| name).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alefwall_service::wire::Answer;
    use alefwall_watch::vpn::{Carries, Found, Search};

    const ANN: &str = "S-1-5-21-1-2-3-1001";
    const BEN: &str = "S-1-5-21-1-2-3-1002";
    const ANNS: &str = "C:\\Users\\Ann\\ann.exe";

    fn books(name: &str) -> (Books, PathBuf) {
        let root = std::env::temp_dir().join(format!("alefwall-books-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        (Books::new(root.clone(), |folder, _| fs::create_dir_all(folder)), root)
    }

    /// Program 10 is Ann's, 20 is Ben's, 30 belongs to Windows, and nobody knows about 40.
    fn seen(time: u64) -> Seen {
        let programs = [(10, ANNS), (20, "C:\\Users\\Ben\\ben.exe"), (30, "C:\\Windows\\System32\\svchost.exe")];
        Seen {
            minute: local_minute(),
            time,
            seconds: 1,
            counting: true,
            amounts: [10, 20, 30, 40].map(|pid| (pid, Amount { down: u64::from(pid) * 100, up: 1 })).into(),
            opened: vec![(10, [142, 250, 1, 1].into()), (20, [203, 0, 113, 9].into())],
            paths: programs.map(|(pid, path)| (pid, path.into())).into(),
            sessions: HashMap::from([(10, 1), (20, 2), (30, 0)]),
            ..Seen::default()
        }
    }

    fn news(books: &mut Books, client: u64) -> News {
        match books.answer(client, &Question::News) {
            Some(Answer::News(news)) => news,
            other => panic!("{other:?}"),
        }
    }

    fn keys(books: &Books, sid: &str) -> Vec<String> {
        books.people[sid].kept.diary.apps().map(|(key, _)| key.into()).collect()
    }

    fn links(books: &mut Books, client: u64, since: (u64, u32)) -> Links {
        match books.answer(client, &Question::Links(since)) {
            Some(Answer::Links(links)) => links,
            other => panic!("{other:?}"),
        }
    }

    fn ends(pid: u32, local_port: u16) -> Ends {
        Ends { pid, udp: false, local: [192, 0, 2, 1].into(), local_port, remote: [203, 0, 113, 9].into(), port: 443 }
    }

    #[test]
    fn places_go_only_to_whose_program_it_was() {
        let (mut books, root) = books("places");
        for (sid, session) in [(ANN, 1), (BEN, 2)] {
            books.welcome(sid, session).unwrap();
        }
        let places = [10, 20, 30, 40].map(|pid| (pid, "Example", Amount { down: u64::from(pid), up: 1 }));
        let repeated = [10, 20, 30, 40].map(|pid| (pid, u64::from(pid))).into();
        books.write(&Seen { places: places.into(), repeated, ..seen(1) });
        let of = |sid: &str| -> Vec<u64> { books.people[sid].kept.diary.places(local_minute(), 8).iter().map(|went| went.moved.received).collect() };
        assert_eq!((of(ANN).iter().sum::<u64>(), of(BEN).iter().sum::<u64>()), (10 + 30, 20 + 30));
        books.save_all();
        assert!(fs::read_to_string(root.join("people").join(ANN).join("history.places")).unwrap().contains("Example"));
        let again = |sid| fs::read_to_string(root.join("people").join(sid).join("history.ways")).unwrap().lines().last().unwrap().to_string();
        assert!(again(ANN).starts_with("again ") && again(ANN).ends_with(" 28") && again(BEN).ends_with(" 32"), "one total, without the apps");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn nobody_sees_the_connections_of_others() {
        let (mut books, root) = books("links");
        let (ann, ben) = (books.welcome(ANN, 1).unwrap(), books.welcome(BEN, 2).unwrap());
        let heard = Heard { opened: Some(false), ..Heard::default() };
        books.write(&Seen { flows: [10, 20, 30, 40].map(|pid| (ends(pid, 1), heard)).into(), ..seen(1) });
        let mut pids = |client| {
            let mut pids: Vec<_> = links(&mut books, client, (0, 0)).rows.iter().map(|row| row.ends.pid).collect();
            pids.sort();
            pids
        };
        assert_eq!((pids(ann), pids(ben)), (vec![10, 30], vec![20, 30]), "nor those that can't be told apart");
        // The history on disk still has no addresses in it.
        books.save_all();
        let text = fs::read_to_string(home::history(&root, ANN)).unwrap();
        assert!(text.contains("ann.exe") && !text.contains("203.0.113") && !text.contains("192.0.2"), "{text}");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_window_of_another_account_does_not_get_the_session() {
        let (mut books, root) = books("borrowed");
        books.look_again([(1, ANN.to_string())].into(), &[0, 1].into());
        let ann = books.welcome(ANN, 1).unwrap();
        // Ben's account is used for one window while Ann is signed in.
        let ben = books.welcome(BEN, 1).unwrap();
        let heard = Heard { opened: Some(false), ..Heard::default() };
        books.write(&Seen { flows: [10, 20, 30, 40].map(|pid| (ends(pid, 1), heard)).into(), sessions: [(10, 1), (20, 1), (30, 0)].into(), ..seen(1) });
        let mut pids = |client| {
            let mut pids: Vec<_> = links(&mut books, client, (0, 0)).rows.iter().map(|row| row.ends.pid).collect();
            pids.sort();
            pids
        };
        assert_eq!((pids(ann), pids(ben)), (vec![10, 20, 30, 40], vec![30]));
        let mut told = |client| news(&mut books, client).programs.iter().map(|program| program.pid).collect::<Vec<_>>();
        assert_eq!((told(ann), told(ben)), (vec![10, 20, 30, 40], vec![30]));
        assert_eq!(books.signed_in[&1], ANN);
        assert!(keys(&books, ANN).contains(&LOST.to_string()), "Ann is still the only one here");
        assert!(!keys(&books, BEN).contains(&key(Some(&ANNS.into()), 10)));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn thousands_of_connections_all_arrive_and_then_only_changes() {
        let (mut books, root) = books("many-links");
        let ann = books.welcome(ANN, 1).unwrap();
        let open = |ports: std::ops::Range<u16>| Some(Listed { links: ports.map(|port| (ends(10, port), Default::default())).collect(), ..Listed::default() });
        books.write(&Seen { listed: open(0..6_000), ..seen(1) });
        let (mut since, mut ports, mut asked) = ((0, 0), HashSet::new(), 0);
        loop {
            let some = links(&mut books, ann, since);
            assert!(alefwall_service::wire::Answer::Links(some.clone()).write().len() <= LONGEST_ANSWER);
            assert!(some.rows.iter().all(|row| some.paths[row.path.unwrap() as usize] == ANNS));
            ports.extend(some.rows.iter().map(|row| row.ends.local_port));
            (since, asked) = (some.upto, asked + 1);
            if !some.more { break; }
        }
        assert_eq!((ports.len(), asked), (6_000, 4));
        assert!(links(&mut books, ann, since).rows.is_empty(), "nothing changed");
        books.write(&Seen { listed: open(5..6_000), ..seen(2) });
        let some = links(&mut books, ann, since);
        assert_eq!((some.rows.len(), some.more, some.lost), (5, false, 0));
        assert!(some.rows.iter().all(|row| row.state == alefwall_watch::flows::State::Ended));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn nobody_sees_what_others_do() {
        let (mut books, root) = books("two");
        let (ann, ben) = (books.welcome(ANN, 1).unwrap(), books.welcome(BEN, 2).unwrap());
        books.write(&seen(1));
        assert_eq!(keys(&books, ANN), [key(Some(&ANNS.into()), 10), SERVICES.into()]);
        assert_eq!(keys(&books, BEN), [key(Some(&"C:\\Users\\Ben\\ben.exe".into()), 20), SERVICES.into()]);
        let pids = |news: News| news.programs.iter().map(|program| program.pid).collect::<Vec<_>>();
        assert_eq!(pids(news(&mut books, ann)), [10, 30]);
        assert_eq!(pids(news(&mut books, ben)), [20, 30]);
        // What Ben deletes is his alone.
        assert_eq!(books.answer(ben, &Question::Delete), Some(Answer::Done(true)));
        assert!(keys(&books, BEN).is_empty() && !keys(&books, ANN).is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_people_who_opened_alefwall_are_recorded() {
        let (mut books, root) = books("one");
        books.signed_in([(1, ANN.into()), (2, BEN.into())].into());
        books.write(&seen(1));
        assert!(books.people.is_empty() && !root.exists());
        books.welcome(ANN, 1).unwrap();
        books.write(&seen(2));
        assert_eq!(books.people.len(), 1);
        // With Ben there too, what nobody knows about is not put down as Ann's.
        assert!(!keys(&books, ANN).contains(&LOST.to_string()));
        books.signed_in([(1, ANN.into())].into());
        books.write(&seen(3));
        assert!(keys(&books, ANN).contains(&LOST.to_string()));
        // Signed out: saved, forgotten, and there again the next time.
        books.clients.clear();
        books.signed_in(HashMap::new());
        assert!(books.people.is_empty());
        books.signed_in([(3, ANN.into())].into());
        assert_eq!(keys(&books, ANN).len(), 3);
        for nobody in ["", "S-1-5-18", "S-1-5-19", "S-1-5-21-", "S-1-5-21-1\\..", "S-1-5-80-1-2-3"] {
            assert!(books.welcome(nobody, 1).is_none(), "{nobody}");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn amounts_are_added_up_until_they_are_asked_for() {
        let (mut books, root) = books("sums");
        let ann = books.welcome(ANN, 1).unwrap();
        (1..=3).for_each(|time| books.write(&seen(time)));
        let first = news(&mut books, ann);
        assert_eq!((first.seconds, first.counting, first.missed), (3, true, false));
        assert_eq!(first.programs[0], Program { pid: 10, amount: Amount { down: 3_000, up: 3 }, opened: 3, path: "C:\\Users\\Ann\\ann.exe".into() });
        books.write(&Seen { missed: true, ..seen(4) });
        let second = news(&mut books, ann);
        assert!(second.missed && second.programs[0].path.is_empty(), "a path is told once");
        assert!(news(&mut books, ann).programs.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_flood_of_programs_still_fits() {
        let (mut books, root) = books("flood");
        let ann = books.welcome(ANN, 1).unwrap();
        let long = "x".repeat(3_000);
        let many = Seen {
            amounts: (0..9_000).map(|pid| (pid * 4 + 8, Amount { down: 1, up: 1 })).collect(),
            paths: (0..9_000).map(|pid| (pid * 4 + 8, format!("C:\\{long}\\{pid}.exe").into())).collect(),
            sessions: (0..9_000).map(|pid| (pid * 4 + 8, 1)).collect(),
            ..seen(1)
        };
        books.write(&many);
        let (mut told, mut asked) = (0, 0);
        loop {
            let news = news(&mut books, ann);
            asked += 1;
            assert!(Answer::News(news.clone()).write().len() <= LONGEST_ANSWER);
            assert!(news.missed || asked > 1);
            told += news.programs.len();
            if news.programs.is_empty() {
                break;
            }
        }
        assert_eq!(told, MOST_WAITING);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn someone_windows_says_nothing_about_stays_known() {
        let (mut books, root) = books("known");
        let ann = books.welcome(ANN, 1).unwrap();
        books.goodbye(ann);
        books.look_again(HashMap::new(), &[0, 1].into());
        assert!(books.knows_session(1) && books.people.contains_key(ANN));
        books.look_again([(1, BEN.to_string())].into(), &[0, 1].into());
        assert_eq!(books.signed_in[&1], BEN, "Windows knows better");
        books.look_again(HashMap::new(), &[0].into());
        assert!(!books.knows_session(1) && books.people.is_empty(), "signed out");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_changed_history_does_no_harm() {
        let (books_before, root) = books("changed");
        drop(books_before);
        let file = home::history(&root, ANN);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "alefwall history 3\nnonsense\t\n".repeat(50)).unwrap();
        fs::write(file.with_extension("days"), [0xff; 999]).unwrap();
        fs::write(file.with_extension("recent"), [0; 999]).unwrap();
        let mut person = Person::load(&root, ANN, 1);
        assert_eq!(person.kept.diary.apps().count(), 0);
        // It goes on with a new one.
        person.kept.diary.mark("a", "a", "a", local_minute());
        person.kept.unsaved = true;
        person.save(2);
        assert!(person.saves);
        assert_eq!(Person::load(&root, ANN, 3).kept.diary.apps().count(), 1);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn the_history_from_before_is_taken_over_once() {
        let (mut books, root) = books("before");
        let now = local_minute();
        let mut before = Diary::default();
        for back in (0..200).rev() {
            let then = now - back * 1440;
            before.open(then, true);
            before.mark("c:\\old.exe", "C:\\old.exe", "Old", then);
            before.count("c:\\old.exe", then, 5, 50);
        }
        before.set_keep(92);
        before.trim(now, alefwall_core::diary::MOST_BYTES);
        let (text, days) = (before.text().into_bytes(), before.packed());
        let ann = books.welcome(ANN, 1).unwrap();
        books.write(&Seen { minute: now, ..seen(1) });
        let mut ask = |question: Question| books.answer(ann, &question);
        let (done, no) = (Some(Answer::Done(true)), Some(Answer::Done(false)));
        let bring = |packed: bool, bytes: &[u8], from: usize| Question::Bring { packed, from: from as u32, all: (from + bytes.len()) as u32, bytes: bytes.to_vec() };
        assert_eq!(ask(bring(false, &text[9..], 9)), no, "the first piece is missing");
        assert_eq!(ask(Question::Brought), no, "nothing came");
        assert_eq!(ask(bring(false, b"nonsense", 0)), done);
        assert_eq!(ask(Question::Brought), no);
        assert_eq!(ask(bring(false, &text, 0)), done);
        assert_eq!(ask(bring(true, &days[..days.len() - 1], 0)), done);
        assert_eq!(ask(Question::Brought), no, "damaged days");
        assert_eq!(ask(bring(false, &text, 0)), done);
        assert_eq!(ask(bring(true, &days, 0)), done);
        assert_eq!(ask(Question::Brought), done);
        assert_eq!(ask(bring(false, &text, 0)), no, "only once");
        let (saved, damaged) = Diary::load(&root.join("people").join(ANN).join("history.txt"));
        assert!(!damaged);
        assert_eq!(saved.sums("c:\\old.exe", now, 92, 1), before.sums("c:\\old.exe", now, 92, 1));
        assert_eq!(saved.keep(), 92);
        assert!(saved.page(&key(Some(&ANNS.into()), 10)).is_some(), "and what the service saw");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_made_up_history_cannot_keep_it_busy() {
        let (mut books, root) = books("future");
        let ann = books.welcome(ANN, 1).unwrap();
        let mut far = Diary::default();
        far.mark("a", "a", "a", u64::from(u32::MAX) * 1440);
        far.count("a", u64::from(u32::MAX) * 1440, 1, 1);
        far.mark("a", "a", "a", local_minute());
        let bytes = far.text().into_bytes();
        let begin = std::time::Instant::now();
        books.answer(ann, &Question::Bring { packed: false, from: 0, all: bytes.len() as u32, bytes });
        assert!(books.answer(ann, &Question::Brought).is_some());
        assert!(begin.elapsed().as_secs() < 2);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn sending_without_an_answer_is_not_online() {
        let (mut books, root) = books("no-answer");
        books.welcome(ANN, 1).unwrap();
        let (minute, app) = (local_minute(), key(Some(&ANNS.into()), 10));
        let look = |time, down| Seen { minute, amounts: [(10, Amount { down, up: 70 })].into(), opened: vec![], links: vec![], ..seen(time) };
        let kept = |books: &mut Books| {
            books.save_all();
            let diary = Diary::load(&home::history(&root, ANN)).0;
            (diary.online_in(&app, minute), diary.today(&app, minute).sent)
        };
        books.write(&look(1, 0));
        assert_eq!(kept(&mut books), (false, 70), "the amount still counts");
        books.write(&look(2, 1));
        assert_eq!(kept(&mut books), (true, 140));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn amounts_after_a_save_in_the_same_minute_are_kept() {
        let (mut books, root) = books("same-minute");
        books.welcome(ANN, 1).unwrap();
        let minute = local_minute();
        let look = |time, down| Seen { minute, amounts: [(10, Amount { down, up: 0 })].into(), opened: vec![(10, [142, 250, 1, 1].into())], ..seen(time) };
        books.write(&look(1, 100));
        books.save_all();
        books.write(&look(2, 50));
        books.save_all();
        let today = || Diary::load(&home::history(&root, ANN)).0.today(&key(Some(&ANNS.into()), 10), minute);
        assert_eq!((today().received, today().links), (150, 2));
        // And in the small file of the newest changes.
        books.write(&look(60, 7));
        assert_eq!(today().received, 157);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_vpn_that_goes_on_or_off_between_two_questions_changes_no_amount() {
        let server: IpAddr = [203, 0, 113, 7].into();
        let carried = Ends { pid: 4, udp: true, local: [192, 168, 1, 5].into(), local_port: 1, remote: server, port: 51820 };
        // A shared folder, which Windows itself sends too.
        let folder = Ends { udp: false, remote: [192, 168, 1, 9].into(), port: 445, ..carried };
        let on = Found { carries: Carries::All, in_windows: true, servers: vec![server], ..Found::default() };
        let off = Found { carries: Carries::Nothing, ..Found::default() };
        for (turn, looks) in [[(&off, folder, 100), (&on, carried, 300)], [(&on, carried, 300), (&off, folder, 100)]].into_iter().enumerate() {
            let (mut books, root) = books(&format!("vpn-{turn}"));
            let ann = books.welcome(ANN, 1).unwrap();
            let mut search = Search::default();
            for (time, (found, to, down)) in (1..).zip(looks) {
                let amount = Amount { down, up: 0 };
                let mut look = Seen { amounts: [(4, amount)].into(), flows: [(to, Heard { amount, ..Heard::default() })].into(), sessions: [(4, 0)].into(), opened: Vec::new(), ..seen(time) };
                look.carriers = search.look(found, std::iter::empty(), &[], |_| None);
                look.missed = search.leave_out(&look.carriers, &mut look.amounts, &look.flows);
                books.write(&look);
            }
            let news = news(&mut books, ann);
            assert_eq!(news.programs.iter().map(|program| program.amount.down).sum::<u64>(), 100);
            assert!(!news.missed);
            assert_eq!(books.people[ANN].kept.diary.today(WINDOWS_ITSELF, local_minute()).received, 100);
            fs::remove_dir_all(root).unwrap();
        }
    }
}

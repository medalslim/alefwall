//! Hands the filters to Windows. Everything is in a dynamic session: Windows itself takes all
//! of it away when this process ends, however it ends. Nothing is there after a restart.

use std::{collections::HashMap, ffi::c_void, ptr::null_mut, sync::{Mutex, OnceLock, mpsc::{Receiver, SyncSender, sync_channel}}, time::{SystemTime, UNIX_EPOCH}};

use alefwall_core::{PROVIDER_KEY, SUBLAYER_KEY, exact::device, patient};
use alefwall_engine::{FilterEngine, Plan, Problem, Tried};
use alefwall_recovery::{Engine as Reader, Kind, WfpError, change::OneAtATime};
use alefwall_rules::File;
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        NetworkManagement::WindowsFilteringPlatform::*,
        Security::{GetTokenInformation, IsWellKnownSid, TOKEN_QUERY, TOKEN_USER, TokenUser, WinLocalSystemSid},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    },
    core::{GUID, HSTRING, PWSTR},
};

use crate::{Filter, Layer, What, filters, lists::List};

const NTLM: u32 = 10;
const WAIT_MS: u32 = 15_000;
const UDP: u8 = 17;
const FILE_NOT_FOUND: u32 = 2;
const PATH_NOT_FOUND: u32 = 3;
const FILTER_NOT_FOUND: u32 = 0x8032_0003;
const PROVIDER_NOT_FOUND: u32 = 0x8032_0005;
const ALREADY_EXISTS: u32 = 0x8032_0009;

const PROVIDER: GUID = GUID::from_u128(PROVIDER_KEY);
/// Windows' number for "this took too long".
const TOO_LATE: u32 = 1460;
const SUBLAYER: GUID = GUID::from_u128(SUBLAYER_KEY);

fn check(code: u32) -> Result<(), Problem> {
    match code {
        0 => Ok(()),
        5 => Err(Problem::NotAllowed),
        1062 | 1753 => Err(Problem::NotThere),
        code => Err(Problem::Windows(code)),
    }
}

fn problem(e: WfpError) -> Problem {
    check(e.code).err().unwrap_or(Problem::Windows(e.code))
}

/// An open connection to Windows' engine. Closing it removes all that was added through it.
struct Session {
    engine: HANDLE,
    changes: OneAtATime<HANDLE>,
    /// Who may see, change and delete what we add.
    rights: List,
}

// SAFETY: Windows lets any thread use the handle, and only one owns it at a time.
unsafe impl Send for Session {}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe { FwpmEngineClose0(self.engine) };
    }
}

/// Which program each of our filters blocks, and which of those tried since somebody asked.
#[derive(Default)]
struct Heard {
    files: HashMap<u64, File>,
    tried: HashMap<(u64, String), Tried>,
}

impl Heard {
    fn note(&mut self, filter: u64, user: String, now: u64) {
        let Some(file) = self.files.get(&filter) else { return };
        let one = self.tried.entry((filter, user.clone())).or_insert_with(|| Tried { file: file.clone(), user, times: 0, last: now });
        (one.times, one.last) = (one.times.saturating_add(1), now);
    }

    /// Takes what is in the queue.
    fn catch_up(&mut self) {
        let queue = REPORTS.get().map(|(_, queue)| queue.lock().unwrap_or_else(|broken| broken.into_inner()));
        queue.iter().flat_map(|queue| queue.try_iter()).for_each(|(filter, user, now)| self.note(filter, user, now));
    }
}

/// A filter's number, whose program it stopped, and when.
type Report = (u64, String, u64);
/// If more come before the guard looks, the rest isn't counted. They are stopped all the same.
const MOST_REPORTS: usize = 4096;
/// Windows reports from a thread of its own, also while the session is being closed, so this
/// stays for as long as the program runs.
static REPORTS: OnceLock<(SyncSender<Report>, Mutex<Receiver<Report>>)> = OnceLock::new();

/// An account's number as Windows writes it, such as S-1-5-18.
///
/// # Safety
/// It must be null or a whole one.
unsafe fn in_words(sid: *const u8) -> String {
    if sid.is_null() {
        return String::new();
    }
    // SAFETY: the caller's promise. The second byte says how many parts there are.
    unsafe {
        let parts = usize::from(*sid.add(1)).min(15);
        let whose = (2..8).fold(0u64, |whose, n| whose << 8 | u64::from(*sid.add(n)));
        let part = |n: usize| sid.add(8 + 4 * n).cast::<u32>().read_unaligned();
        (0..parts).fold(format!("S-{}-{whose}", *sid), |text, n| format!("{text}-{}", part(n)))
    }
}

/// Windows stopped something. Only the number of the filter that did it and the account are read. This puts it
/// in a queue and never waits: Windows waits for it when a session is closed.
unsafe extern "system" fn stopped(_mine: *mut c_void, event: *const FWPM_NET_EVENT2) {
    // SAFETY: Windows gives a whole event, and its kind says which part of it is there.
    let (filter, user) = unsafe {
        let Some(event) = event.as_ref().filter(|event| event.r#type == FWPM_NET_EVENT_TYPE_CLASSIFY_DROP) else { return };
        let user = (event.header.flags & FWPM_NET_EVENT_FLAG_USER_ID_SET != 0).then(|| in_words(event.header.userId.cast())).unwrap_or_default();
        (event.Anonymous.classifyDrop.as_ref().map(|drop| drop.filterId), user)
    };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
    if let (Some(filter), Some((queue, _))) = (filter, REPORTS.get()) {
        let _ = queue.try_send((filter, user, now));
    }
}

impl Session {
    /// Asks Windows to report what is stopped. Blocking doesn't depend on it, so a no is fine.
    /// It ends with the session.
    fn listen(&self) {
        REPORTS.get_or_init(|| {
            let (give, take) = sync_channel(MOST_REPORTS);
            (give, Mutex::new(take))
        });
        let what = FWPM_NET_EVENT_SUBSCRIPTION0::default();
        let mut events = HANDLE::default();
        // SAFETY: the function stays for as long as the program runs, and takes nothing of ours.
        let _ = unsafe { FwpmNetEventSubscribe1(self.engine, &what, Some(stopped), None, &mut events) };
    }

    fn open() -> Result<Self, Problem> {
        let mut name = wide("Alefwall");
        let session = FWPM_SESSION0 { displayData: shown(&mut name), flags: FWPM_SESSION_FLAG_DYNAMIC, txnWaitTimeoutInMSec: WAIT_MS, ..Default::default() };
        let rights = List::ours()?;
        let mut engine = HANDLE::default();
        check(unsafe { FwpmEngineOpen0(None, NTLM, None, Some(&session), &mut engine) })?;
        Ok(Self { engine, changes: OneAtATime::new(engine), rights })
    }

    /// All of `work` or nothing of it.
    fn at_once<T>(&self, work: impl FnOnce() -> Result<T, Problem>) -> Result<T, Problem> {
        let problem = |code| check(code).err().unwrap_or(Problem::Windows(code));
        let change = self.changes.begin().map_err(problem)?;
        let value = work()?;
        change.finish().map_err(problem)?;
        Ok(value)
    }

    /// An error means that the session itself is gone.
    fn has_our_place(&self) -> Result<bool, Problem> {
        let mut provider = null_mut();
        // SAFETY: Windows gives a provider or none, and it is given back at once.
        match unsafe { FwpmProviderGetByKey0(self.engine, &PROVIDER, &mut provider) } {
            PROVIDER_NOT_FOUND => return Ok(false),
            code => check(code)?,
        }
        if !provider.is_null() {
            unsafe { FwpmFreeMemory0((&raw mut provider).cast()) };
        }
        Ok(true)
    }

    fn add_our_place(&self) -> Result<(), Problem> {
        let (mut name, mut key) = (wide("Alefwall"), PROVIDER);
        let provider = FWPM_PROVIDER0 { providerKey: PROVIDER, displayData: shown(&mut name), ..Default::default() };
        let there = |code| if code == ALREADY_EXISTS { Ok(()) } else { check(code) };
        there(unsafe { FwpmProviderAdd0(self.engine, &provider, Some(self.rights.get())) })?;
        // The heaviest is asked first. That only ever lets us block more, never allow more.
        let sublayer = FWPM_SUBLAYER0 { subLayerKey: SUBLAYER, displayData: shown(&mut name), providerKey: &mut key, weight: u16::MAX, ..Default::default() };
        there(unsafe { FwpmSubLayerAdd0(self.engine, &sublayer, Some(self.rights.get())) })
    }

    fn add(&self, filter: &Filter, about: &About) -> Result<u64, Problem> {
        let mut id = 0;
        with_shape(filter, about.app.clone(), about.who.clone(), |shape| check(unsafe { FwpmFilterAdd0(self.engine, shape, Some(self.rights.get()), Some(&mut id)) }))?;
        Ok(id)
    }
}

/// What Windows has to be told about a filter's program.
#[derive(Default)]
struct About {
    app: Vec<u8>,
    /// Only for one service: the list that lets in nobody else.
    who: Vec<u8>,
}

/// Looks at the files, which can take a while. So this comes before a change is started: others
/// in Windows wait for the end of one. `never` are Windows' names for what is never blocked, by
/// whatever path it was reached. A program that can't be named now keeps the name that it had `before`.
fn about(filter: &Filter, never: &[Vec<u8>], before: &Names, now: &mut Names, failed: &mut Vec<File>) -> Option<About> {
    let mut fail = |file: &File| if !failed.contains(file) { failed.push(file.clone()) };
    let app = match &filter.what {
        What::Program(file) if !filter.block => app_id(file).ok().flatten()?,
        What::Program(file) => {
            let app = match app_id(file) {
                // Not there, so it can't connect either. But one that was there may still run,
                // and only its file is gone.
                Ok(None) if !before.contains_key(file.path()) => return None,
                Ok(Some(app)) if is_name_of(&app, file) && !never.contains(&app) => Some(app),
                _ => before.get(file.path()).cloned(),
            };
            // One file that Windows can't name must not stop all the others.
            let Some(app) = app else {
                fail(file);
                return None;
            };
            now.insert(file.path().into(), app.clone());
            app
        }
        // Never more than this service.
        What::Service(file, service) => {
            let app = app_id(file).ok().flatten().filter(|app| is_name_of(app, file));
            let both = app.zip(List::only_for(service.sid).ok()).map(|(app, who)| About { app, who: who.into_bytes() });
            if both.is_none() {
                fail(file);
            }
            return both;
        }
        What::Kernel => kernel_id(),
        _ => Vec::new(),
    };
    Some(About { app, ..About::default() })
}

/// Windows' names for blocked programs, by their paths.
type Names = HashMap<String, Vec<u8>>;

/// Whether this is the name of the file at just this path, and not of one that a link leads to.
/// The drive counts too, or a folder on another one could lead a block to Windows' own files.
fn is_name_of(app: &[u8], file: &File) -> bool {
    let text: Vec<u16> = app.as_chunks().0.iter().map(|&b| u16::from_le_bytes(b)).collect();
    let text = alefwall_rules::small(&String::from_utf16_lossy(&text));
    let (drive, rest) = file.path().split_at(2);
    device(drive).is_some_and(|device| text.trim_end_matches('\0') == alefwall_rules::small(&format!("{device}{rest}")))
}

/// Windows' name for a program's file. None if there is no such file.
fn app_id(file: &File) -> Result<Option<Vec<u8>>, Problem> {
    let mine = file.clone();
    patient::look(file.path(), move || ask_app_id(&mine)).unwrap_or(Err(Problem::Windows(TOO_LATE)))
}

fn ask_app_id(file: &File) -> Result<Option<Vec<u8>>, Problem> {
    let mut blob: *mut FWP_BYTE_BLOB = null_mut();
    match unsafe { FwpmGetAppIdFromFileName0(&HSTRING::from(file.path()), &mut blob) } {
        FILE_NOT_FOUND | PATH_NOT_FOUND => return Ok(None),
        code => check(code)?,
    }
    // SAFETY: Windows filled the blob in. It is copied before it is given back.
    let id = unsafe { std::slice::from_raw_parts((*blob).data, (*blob).size as usize).to_vec() };
    unsafe { FwpmFreeMemory0((&raw mut blob).cast()) };
    Ok(Some(id))
}

/// What Windows calls its kernel in place of a file.
fn kernel_id() -> Vec<u8> {
    wide("System").into_iter().flat_map(u16::to_le_bytes).collect()
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn shown(name: &mut [u16]) -> FWPM_DISPLAY_DATA0 {
    FWPM_DISPLAY_DATA0 { name: PWSTR(name.as_mut_ptr()), description: PWSTR::null() }
}

fn condition(field: GUID, how: FWP_MATCH_TYPE, r#type: FWP_DATA_TYPE, value: FWP_CONDITION_VALUE0_0) -> FWPM_FILTER_CONDITION0 {
    FWPM_FILTER_CONDITION0 { fieldKey: field, matchType: how, conditionValue: FWP_CONDITION_VALUE0 { r#type, Anonymous: value } }
}

fn layer_key(layer: Layer) -> GUID {
    match layer {
        Layer::Out4 => FWPM_LAYER_ALE_AUTH_CONNECT_V4,
        Layer::Out6 => FWPM_LAYER_ALE_AUTH_CONNECT_V6,
        Layer::In4 => FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4,
        Layer::In6 => FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6,
    }
}

/// Lends the filter in the shape Windows wants. It points into things that end with this call.
fn with_shape<T>(filter: &Filter, mut app: Vec<u8>, mut who: Vec<u8>, give: impl FnOnce(&FWPM_FILTER0) -> T) -> T {
    let mut blob = FWP_BYTE_BLOB { size: app.len() as u32, data: app.as_mut_ptr() };
    let mut list = FWP_BYTE_BLOB { size: who.len() as u32, data: who.as_mut_ptr() };
    let port = |field, port| condition(field, FWP_MATCH_EQUAL, FWP_UINT16, FWP_CONDITION_VALUE0_0 { uint16: port });
    let program = |blob| condition(FWPM_CONDITION_ALE_APP_ID, FWP_MATCH_EQUAL, FWP_BYTE_BLOB_TYPE, FWP_CONDITION_VALUE0_0 { byteBlob: blob });
    let mut conditions = match filter.what {
        What::Loopback => vec![condition(FWPM_CONDITION_FLAGS, FWP_MATCH_FLAGS_ALL_SET, FWP_UINT32, FWP_CONDITION_VALUE0_0 { uint32: FWP_CONDITION_FLAG_IS_LOOPBACK })],
        What::Address { here, there } => vec![
            condition(FWPM_CONDITION_IP_PROTOCOL, FWP_MATCH_EQUAL, FWP_UINT8, FWP_CONDITION_VALUE0_0 { uint8: UDP }),
            port(FWPM_CONDITION_IP_LOCAL_PORT, here),
            port(FWPM_CONDITION_IP_REMOTE_PORT, there),
        ],
        What::Kernel | What::Program(_) => vec![program(&mut blob)],
        // Both have to fit.
        What::Service(..) => vec![program(&mut blob), condition(FWPM_CONDITION_ALE_USER_ID, FWP_MATCH_EQUAL, FWP_SECURITY_DESCRIPTOR_TYPE, FWP_CONDITION_VALUE0_0 { sd: &mut list })],
        What::Everything => Vec::new(),
    };
    let (mut name, mut provider) = (wide(if filter.block { "Alefwall: block" } else { "Alefwall: leave alone" }), PROVIDER);
    let shape = FWPM_FILTER0 {
        displayData: shown(&mut name),
        // A block of ours is final. An allow never gets this, so others can still block.
        flags: if filter.block { FWPM_FILTER_FLAG_CLEAR_ACTION_RIGHT } else { FWPM_FILTER_FLAGS::default() },
        providerKey: &mut provider,
        layerKey: layer_key(filter.layer),
        subLayerKey: SUBLAYER,
        weight: FWP_VALUE0 { r#type: FWP_UINT8, Anonymous: FWP_VALUE0_0 { uint8: filter.weight } },
        numFilterConditions: conditions.len() as u32,
        filterCondition: conditions.as_mut_ptr(),
        action: FWPM_ACTION0 { r#type: if filter.block { FWP_ACTION_BLOCK } else { FWP_ACTION_PERMIT }, ..Default::default() },
        ..Default::default()
    };
    give(&shape)
}

/// Whether this process is a service that runs as Windows itself.
fn is_system() -> bool {
    let mut token = HANDLE::default();
    // Room for the account's name behind the structure, and aligned for it.
    let mut user = [0u64; 16];
    let mut size = 0;
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let read = GetTokenInformation(token, TokenUser, Some(user.as_mut_ptr().cast()), size_of_val(&user) as u32, &mut size);
        let _ = CloseHandle(token);
        read.is_ok() && IsWellKnownSid((*user.as_ptr().cast::<TOKEN_USER>()).User.Sid, WinLocalSystemSid).as_bool()
    }
}

pub struct Windows {
    /// None while nothing is blocked. Then nothing of ours is in Windows at all.
    session: Option<Session>,
    ids: Vec<u64>,
    names: Names,
    heard: Heard,
    /// Runs when everything was handed over, and before the change is finished.
    #[cfg(feature = "real-check")]
    pub midway: Option<fn() -> Result<(), Problem>>,
    /// Only blocks, and each one is read back from Windows before the change is finished.
    #[cfg(feature = "real-check")]
    pub strict: bool,
}

/// Why a filter that was read back is not the one that was meant: it could stop more than one
/// program, or outlive us.
#[cfg(any(test, feature = "real-check"))]
fn wrong(shape: &FWPM_FILTER0, file: &File, layer: GUID) -> Option<&'static str> {
    // Windows' numbers for filters that stay after a restart, and that hold while it starts.
    const OUTLIVES: u32 = 1 | 2;
    // Without any condition it would hold for everybody.
    if shape.numFilterConditions != 1 || shape.filterCondition.is_null() {
        return Some("not exactly one condition");
    }
    // SAFETY: there is one, and its kind says which part of its value is there.
    let (only, app) = unsafe {
        let only = &*shape.filterCondition;
        let blob = (only.conditionValue.r#type == FWP_BYTE_BLOB_TYPE).then(|| only.conditionValue.Anonymous.byteBlob.as_ref()).flatten();
        (only, blob.filter(|blob| !blob.data.is_null() && blob.size > 0).map(|blob| std::slice::from_raw_parts(blob.data, blob.size as usize)))
    };
    if only.fieldKey != FWPM_CONDITION_ALE_APP_ID || only.matchType != FWP_MATCH_EQUAL {
        return Some("not about a program");
    }
    if !app.is_some_and(|app| is_name_of(app, file)) {
        return Some("another program");
    }
    if shape.action.r#type != FWP_ACTION_BLOCK {
        return Some("not a block");
    }
    if shape.flags.0 & OUTLIVES != 0 {
        return Some("it would outlive us");
    }
    // SAFETY: null or a whole number.
    if unsafe { shape.providerKey.as_ref() } != Some(&PROVIDER) || shape.subLayerKey != SUBLAYER || shape.layerKey != layer {
        return Some("in another place");
    }
    None
}

#[cfg(feature = "real-check")]
impl Session {
    fn read_back(&self, id: u64, filter: &Filter) -> Result<(), Problem> {
        let What::Program(file) = &filter.what else { return Err(Problem::Windows(INVALID)) };
        let mut shape = null_mut();
        // SAFETY: Windows gives a whole filter or none, and it is given back at once.
        unsafe {
            check(FwpmFilterGetById0(self.engine, id, &mut shape))?;
            let wrong = shape.as_ref().map_or(Some("nothing there"), |shape| wrong(shape, file, layer_key(filter.layer)));
            FwpmFreeMemory0((&raw mut shape).cast());
            wrong.map_or(Ok(()), |_| Err(Problem::Windows(INVALID)))
        }
    }
}

/// Windows' number for "this is not what was meant".
#[cfg(feature = "real-check")]
const INVALID: u32 = 13;

impl Windows {
    /// Only for the guard service. Any other process, a test for example, is turned away here
    /// before Windows is asked for anything.
    pub fn new() -> Result<Self, Problem> {
        if is_system() { Ok(Self { session: None, ids: Vec::new(), names: Names::new(), heard: Heard::default(), #[cfg(feature = "real-check")] midway: None, #[cfg(feature = "real-check")] strict: false }) } else { Err(Problem::NotAllowed) }
    }
}

impl Windows {
    /// Closes the connection. Windows then takes away all that was added through it.
    fn forget(&mut self) {
        self.ids.clear();
        self.session = None;
        self.heard.catch_up();
        self.heard.files.clear();
    }

    /// Ends the connection without telling anybody here, as a restart of Windows' filtering
    /// service would.
    #[cfg(feature = "real-check")]
    pub fn lose(&mut self) {
        if let Some(session) = &mut self.session {
            unsafe { FwpmEngineClose0(session.engine) };
            session.engine = HANDLE::default();
            session.changes = OneAtATime::new(session.engine);
        }
    }

    /// Puts these filters in place of the ones before, all at once.
    fn give(&mut self, plan: &Plan, never: &[Vec<u8>]) -> Result<Vec<File>, Problem> {
        let (mut failed, mut names) = (Vec::new(), Names::new());
        #[cfg_attr(not(feature = "real-check"), allow(unused_mut))]
        let mut all = filters(plan);
        #[cfg(feature = "real-check")]
        if self.strict {
            all.retain(|filter| filter.block);
        }
        let all: Vec<_> = all.iter().filter_map(|filter| Some((filter, about(filter, never, &self.names, &mut names, &mut failed)?))).collect();
        let new = if self.session.is_none() { Some(Session::open()?) } else { None };
        let session = new.as_ref().or(self.session.as_ref()).expect("just opened");
        let ids = session.at_once(|| {
            session.add_our_place()?;
            for id in &self.ids {
                match unsafe { FwpmFilterDeleteById0(session.engine, *id) } {
                    // The emergency reset was quicker.
                    FILTER_NOT_FOUND => {}
                    code => check(code)?,
                }
            }
            let add = |(filter, about): &(&Filter, About)| {
                let id = match (session.add(filter, about), &filter.what) {
                    // One that can't be blocked must not stop the others.
                    (Err(_), What::Service(file, _)) => {
                        if !failed.contains(file) {
                            failed.push(file.clone());
                        }
                        return None;
                    }
                    (id, _) => id,
                };
                Some(id.map(|id| (id, match &filter.what { // Only what the app itself wanted, and not who wanted something from it.
                    What::Program(file) if filter.block && matches!(filter.layer, Layer::Out4 | Layer::Out6) => Some(file.clone()),
                    _ => None,
                })))
            };
            let ids = all.iter().filter_map(add).collect::<Result<Vec<_>, _>>()?;
            #[cfg(feature = "real-check")]
            if self.strict {
                // Any doubt cancels the whole change.
                if ids.is_empty() || ids.len() != all.len() {
                    return Err(Problem::Windows(INVALID));
                }
                ids.iter().zip(&all).try_for_each(|((id, _), (filter, _))| session.read_back(*id, filter))?;
            }
            #[cfg(feature = "real-check")]
            self.midway.map_or(Ok(()), |midway| midway())?;
            Ok(ids)
        })?;
        (self.ids, self.names) = (ids.iter().map(|(id, _)| *id).collect(), names);
        // What the filters before these stopped still counts.
        self.heard.catch_up();
        self.heard.files = ids.into_iter().filter_map(|(id, file)| Some((id, file?))).collect();
        if let Some(new) = &new {
            new.listen();
        }
        if new.is_some() {
            self.session = new;
        }
        Ok(failed)
    }
}

impl FilterEngine for Windows {
    fn apply(&mut self, plan: &Plan) -> Result<Vec<File>, Problem> {
        if plan.is_nothing() {
            return self.clear().map(|()| Vec::new());
        }
        let never: Vec<_> = plan.never().iter().filter_map(|file| app_id(file).ok().flatten()).collect();
        // A version whose file was renamed or deleted may still run.
        let mut plan = plan.clone();
        for gone in self.names.keys().filter_map(|path| File::new(path)).filter(|file| app_id(file) == Ok(None)) {
            plan.block_with_its_app(gone);
        }
        let done = self.give(&plan, &never);
        // Windows' filtering service may have been restarted. Then this connection is of no more
        // use, whatever the number of the error, and nothing of ours is there. Once more, anew.
        if done.is_err() && self.session.as_ref().is_some_and(|session| session.has_our_place().is_err()) {
            self.forget();
            return self.give(&plan, &never);
        }
        done
    }

    fn clear(&mut self) -> Result<(), Problem> {
        self.forget();
        match self.count()? {
            0 => Ok(()),
            // From a guard that is just ending. Windows takes those away as well.
            _ => Err(Problem::Windows(ALREADY_EXISTS)),
        }
    }

    fn tried(&mut self) -> Vec<Tried> {
        self.heard.catch_up();
        self.heard.tried.drain().map(|(_, one)| one).collect()
    }

    fn holds(&self) -> bool {
        self.session.as_ref().is_none_or(|session| session.has_our_place() == Ok(true))
    }

    fn answers(&self) -> Result<(), Problem> {
        Reader::open().map(drop).map_err(problem)
    }

    fn count(&self) -> Result<usize, Problem> {
        // Our session ends with Windows' filtering service. That is a problem, and not the same
        // as filters that somebody took away.
        if let Some(session) = &self.session {
            session.has_our_place()?;
        }
        let ours = Reader::open().and_then(|reader| reader.list_ours()).map_err(problem)?;
        Ok(ours.iter().filter(|object| object.kind == Kind::Filter).count())
    }
}

#[cfg(test)]
mod tests {
    use alefwall_rules::{Service, Shield};

    use super::*;

    #[test]
    fn services_have_the_number_windows_gives_them() {
        use windows::Win32::{Foundation::{HLOCAL, LocalFree}, Security::{Authorization::ConvertSidToStringSidW, LookupAccountNameW, PSID, SID_NAME_USE}};
        for service in (Shield { reports: true, ..Shield::default() }).services() {
            let (mut sid, mut long, mut domain, mut wide, mut kind, mut text) = ([0u64; 16], 128, [0u16; 128], 128, SID_NAME_USE::default(), PWSTR::null());
            // SAFETY: both rooms are as large as stated, and the text is copied before it is given back.
            let said = unsafe {
                LookupAccountNameW(None, &HSTRING::from(format!(r"NT SERVICE\{}", service.name)), Some(PSID(sid.as_mut_ptr().cast())), &mut long, Some(PWSTR(domain.as_mut_ptr())), &mut wide, &mut kind).unwrap();
                ConvertSidToStringSidW(PSID(sid.as_mut_ptr().cast()), &mut text).unwrap();
                let said = text.to_string().unwrap();
                LocalFree(Some(HLOCAL(text.0.cast())));
                said
            };
            assert_eq!(said, service.sid, "{}", service.name);
            assert!(List::only_for(service.sid).is_ok());
        }
    }

    #[test]
    fn a_test_can_not_reach_the_filters() {
        assert!(!is_system());
        assert_eq!(Windows::new().err(), Some(Problem::NotAllowed));
    }

    #[test]
    fn only_our_own_filters_are_counted() {
        let file = File::new(r"C:\a.exe").unwrap();
        let mut heard = Heard { files: HashMap::from([(7, file.clone())]), ..Heard::default() };
        for (filter, now) in [(7, 100), (8, 101), (7, 102)] {
            heard.note(filter, "S-1-5-18".into(), now);
        }
        // SAFETY: a whole one, as Windows keeps it.
        assert_eq!(unsafe { in_words([1u8, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 32, 2, 0, 0].as_ptr()) }, "S-1-5-32-544");
        assert_eq!(heard.tried.into_values().collect::<Vec<_>>(), [Tried { file, user: "S-1-5-18".into(), times: 2, last: 102 }]);
    }

    #[test]
    fn windows_reports_never_wait() {
        let (give, take) = sync_channel(MOST_REPORTS);
        REPORTS.set((give, Mutex::new(take))).unwrap();
        // Nothing, and an event of another kind.
        unsafe {
            stopped(null_mut(), std::ptr::null());
            stopped(null_mut(), &FWPM_NET_EVENT2::default());
        }
        let mut drop = FWPM_NET_EVENT_CLASSIFY_DROP2 { filterId: 7, ..Default::default() };
        let mut event = FWPM_NET_EVENT2 { r#type: FWPM_NET_EVENT_TYPE_CLASSIFY_DROP, ..Default::default() };
        event.Anonymous.classifyDrop = &mut drop;
        // Far more than fit, while somebody holds the other end. It would hang here if it waited.
        let held = REPORTS.get().unwrap().1.lock().unwrap();
        (0..3 * MOST_REPORTS).for_each(|_| unsafe { stopped(null_mut(), &event) });
        std::mem::drop(held);
        let file = File::new(r"C:\a.exe").unwrap();
        let mut heard = Heard { files: HashMap::from([(7, file)]), ..Heard::default() };
        heard.catch_up();
        assert_eq!(heard.tried[&(7, String::new())].times as usize, MOST_REPORTS);
        // There is room again.
        unsafe { stopped(null_mut(), &event) };
        heard.catch_up();
        assert_eq!(heard.tried[&(7, String::new())].times as usize, MOST_REPORTS + 1);
    }

    #[test]
    fn programs_have_the_name_windows_gives_them() {
        // Only translates a path. Nothing is opened in the engine.
        let here = File::new(std::env::current_exe().unwrap().to_str().unwrap()).unwrap();
        let id = app_id(&here).unwrap().unwrap();
        let text: Vec<u16> = id.chunks(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
        let text = String::from_utf16(&text).unwrap();
        assert!(text.starts_with(r"\device\") && text.ends_with('\0'));
        assert!(is_name_of(&id, &here) && !is_name_of(&id, &File::new(r"C:\Other\a.exe").unwrap()));
        assert!(is_name_of(&app_id(&File::new(r"C:\Windows\System32\cmd.exe").unwrap()).unwrap().unwrap(), &File::new(r"C:\WINDOWS\system32\CMD.exe").unwrap()));
        // The same path on another drive is another file.
        let (drive, rest) = here.path().split_at(2);
        let elsewhere: Vec<u8> = format!(r"\device\harddiskvolume99{rest}").to_lowercase().encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        assert!(!is_name_of(&elsewhere, &here) && device(drive).is_some());
        let unused = ('A'..='Z').map(|letter| format!("{letter}:")).find(|drive| device(drive).is_none()).unwrap();
        assert!(!is_name_of(&id, &File::new(&format!("{unused}{rest}")).unwrap()));
        assert_eq!(app_id(&File::new(r"C:\No such folder\no.exe").unwrap()), Ok(None));
        assert_eq!(kernel_id().len(), 14);
    }

    #[test]
    fn a_wrong_filter_is_seen_when_it_is_read_back() {
        let file = File::new(std::env::current_exe().unwrap().to_str().unwrap()).unwrap();
        let app = app_id(&file).unwrap().unwrap();
        let block = |what| Filter { layer: Layer::Out4, what, block: true, weight: 8 };
        let good = block(What::Program(file.clone()));
        let seen = |filter: &Filter, app: Vec<u8>, change: fn(&mut FWPM_FILTER0)| with_shape(filter, app, Vec::new(), |shape| {
            let mut shape = *shape;
            change(&mut shape);
            wrong(&shape, &file, FWPM_LAYER_ALE_AUTH_CONNECT_V4)
        });
        assert_eq!(seen(&good, app.clone(), |_| {}), None);
        // For everybody, by a count of none or by no conditions at all.
        assert_eq!(seen(&good, app.clone(), |shape| shape.numFilterConditions = 0), Some("not exactly one condition"));
        assert_eq!(seen(&block(What::Everything), app.clone(), |_| {}), Some("not exactly one condition"));
        assert_eq!(seen(&good, app.clone(), |shape| shape.filterCondition = null_mut()), Some("not exactly one condition"));
        // An empty name, half of one, the kernel, and another program.
        for other in [Vec::new(), app[..app.len() - 4].to_vec(), kernel_id(), app_id(&File::new(r"C:\Windows\System32\svchost.exe").unwrap()).unwrap().unwrap()] {
            assert_eq!(seen(&good, other, |_| {}), Some("another program"));
        }
        assert_eq!(seen(&block(What::Loopback), app.clone(), |_| {}), Some("not about a program"));
        assert_eq!(seen(&Filter { block: false, ..good.clone() }, app.clone(), |_| {}), Some("not a block"));
        assert_eq!(seen(&good, app.clone(), |shape| shape.flags.0 |= 1), Some("it would outlive us"));
        assert_eq!(seen(&good, app.clone(), |shape| shape.flags.0 |= 2), Some("it would outlive us"));
        assert_eq!(seen(&Filter { layer: Layer::In4, ..good }, app, |_| {}), Some("in another place"));
    }

    #[test]
    fn filters_reach_windows_as_they_are_meant() {
        let program = What::Program(File::new(r"C:\a.exe").unwrap());
        for (what, fields) in [
            (What::Loopback, vec![FWPM_CONDITION_FLAGS]),
            (What::Address { here: 68, there: 67 }, vec![FWPM_CONDITION_IP_PROTOCOL, FWPM_CONDITION_IP_LOCAL_PORT, FWPM_CONDITION_IP_REMOTE_PORT]),
            (What::Kernel, vec![FWPM_CONDITION_ALE_APP_ID]),
            (program, vec![FWPM_CONDITION_ALE_APP_ID]),
            (What::Service(File::new(r"C:\s.exe").unwrap(), Service { name: "S", sid: "S-1-5-80-1" }), vec![FWPM_CONDITION_ALE_APP_ID, FWPM_CONDITION_ALE_USER_ID]),
            (What::Everything, vec![]),
        ] {
            for (layer, block) in Layer::ALL.into_iter().flat_map(|layer| [(layer, true), (layer, false)]) {
                with_shape(&Filter { layer, what: what.clone(), block, weight: 7 }, vec![1, 2, 3, 4], vec![5, 6], |shape| unsafe {
                    assert_eq!((*shape.providerKey, shape.subLayerKey), (PROVIDER, SUBLAYER));
                    assert_eq!((shape.weight.r#type, shape.weight.Anonymous.uint8), (FWP_UINT8, 7));
                    assert_eq!(shape.action.r#type, if block { FWP_ACTION_BLOCK } else { FWP_ACTION_PERMIT });
                    // Never an allow that others can't block, and nothing that outlives us.
                    assert_eq!(shape.flags, if block { FWPM_FILTER_FLAG_CLEAR_ACTION_RIGHT } else { FWPM_FILTER_FLAGS::default() });
                    let conditions = if fields.is_empty() { &[][..] } else { std::slice::from_raw_parts(shape.filterCondition, shape.numFilterConditions as usize) };
                    assert_eq!(shape.numFilterConditions as usize, fields.len());
                    assert!(conditions.iter().map(|c| c.fieldKey).eq(fields.iter().copied()));
                    for c in conditions.iter().filter(|c| c.fieldKey == FWPM_CONDITION_ALE_APP_ID) {
                        let blob = &*c.conditionValue.Anonymous.byteBlob;
                        assert_eq!(std::slice::from_raw_parts(blob.data, blob.size as usize), [1, 2, 3, 4]);
                    }
                    for c in conditions.iter().filter(|c| c.fieldKey == FWPM_CONDITION_ALE_USER_ID) {
                        let blob = &*c.conditionValue.Anonymous.sd;
                        assert_eq!(c.conditionValue.r#type, FWP_SECURITY_DESCRIPTOR_TYPE);
                        assert_eq!(std::slice::from_raw_parts(blob.data, blob.size as usize), [5, 6]);
                    }
                });
            }
        }
    }
}

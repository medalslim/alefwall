//! A person's history and the files it is kept in.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use alefwall_core::diary::{Diary, MOST_BYTES, forget_backup};
use windows::Win32::{Foundation::FILETIME, System::{SystemInformation::GetLocalTime, Time::SystemTimeToFileTime}};

/// What a person can ask to be done with their history.
pub enum Order {
    Keep(u32),
    Accept(String),
    Delete,
}

/// Has the service do it, and says whether it did.
pub type Keeper = Box<dyn Fn(Order) -> bool + Send>;

/// The history, shared with the "Delete history" button.
pub struct Kept {
    pub diary: Diary,
    file: PathBuf,
    /// Something is not on disk yet, and likewise for the packed days.
    pub unsaved: bool,
    old_unsaved: bool,
    /// The minute of the last save of everything.
    saved_at: u64,
    /// The service writes the files, and this is only a copy to look at.
    keeper: Option<Keeper>,
}

pub type History = Arc<Mutex<Kept>>;

/// Also returns whether a damaged file was set aside.
pub fn history(folder: &Path) -> (History, bool) {
    let file = folder.join("history.txt");
    let (diary, damaged) = Diary::load(&file);
    (Arc::new(Mutex::new(Kept::new(diary, file, local_minute()))), damaged)
}

impl Kept {
    /// `now` is the minute in which all of this was on disk.
    pub fn new(diary: Diary, file: PathBuf, now: u64) -> Self {
        Self { diary, file, unsaved: false, old_unsaved: false, saved_at: now, keeper: None }
    }

    /// An empty one for tests, without a file.
    pub fn nowhere() -> Self {
        Self::new(Diary::default(), PathBuf::new(), 0)
    }

    pub fn save(&mut self) {
        self.save_at(local_minute());
    }

    pub fn save_at(&mut self, now: u64) {
        if !self.unsaved {
            return;
        }
        self.old_unsaved |= self.diary.trim(now, MOST_BYTES);
        if self.keeper.is_some() {
            (self.unsaved, self.old_unsaved) = (false, false);
            return;
        }
        forget_backup(&self.file, false);
        // First the packed days, so that a day is never missing from both files.
        self.old_unsaved = self.old_unsaved && self.diary.save_old(&self.file).is_err();
        self.unsaved = self.old_unsaved || self.diary.save(&self.file).is_err();
        if !self.unsaved {
            self.saved_at = now;
        }
    }

    pub fn save_recent(&mut self) {
        self.save_recent_at(local_minute());
    }

    pub fn save_recent_at(&mut self, now: u64) {
        if self.unsaved && self.keeper.is_none() {
            // If it fails, the next one has the same and more. The clock may have been set back.
            let _ = self.diary.save_recent(&self.file, self.saved_at.min(now));
        }
    }

    /// From now on the service keeps the history. This is what it has so far.
    pub fn entrust(&mut self, diary: Diary, keeper: Keeper) {
        self.diary = diary;
        (self.unsaved, self.old_unsaved) = (false, false);
        self.keeper = Some(keeper);
    }

    fn order(&self, order: Order) -> bool {
        self.keeper.as_ref().is_none_or(|keeper| keeper(order))
    }

    /// Another history takes the place of this one.
    pub fn replace(&mut self, diary: Diary) {
        self.diary = diary;
        (self.unsaved, self.old_unsaved) = (true, true);
    }

    pub fn keep(&self) -> u32 {
        self.diary.keep()
    }

    /// Deletes what is older at once.
    pub fn set_keep(&mut self, days: u32) {
        if !self.order(Order::Keep(days)) {
            return;
        }
        self.diary.set_keep(days);
        if self.keeper.is_none() {
            forget_backup(&self.file, true);
        }
        self.unsaved = true;
        self.save();
    }

    /// The person says that what an app sent on the last days is normal.
    pub fn accept(&mut self, key: &str) {
        let sent = self.diary.most_sent(key, local_minute());
        if !self.order(Order::Accept(key.into())) {
            return;
        }
        self.diary.accept(key, sent);
        self.unsaved = true;
        self.save();
    }

    pub fn delete(&mut self) -> bool {
        if self.keeper.is_some() {
            let gone = self.order(Order::Delete);
            if gone {
                self.diary.clear();
            }
            return gone;
        }
        (self.unsaved, self.old_unsaved) = (false, false);
        self.diary.delete(&self.file).is_ok()
    }
}

/// Minutes since 1601 on the clock on the wall, so that days begin at midnight.
pub fn local_minute() -> u64 {
    let mut time = FILETIME::default();
    // SAFETY: plain questions.
    let known = unsafe { SystemTimeToFileTime(&GetLocalTime(), &mut time) };
    let ticks = u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    if known.is_ok() { ticks / 600_000_000 } else { 0 }
}

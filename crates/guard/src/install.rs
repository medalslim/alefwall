//! What Windows is told about the guard, and where its things are.

use std::path::{Path, PathBuf};

use alefwall_core::{GUARD_FOLDER, GUARD_NAME, signature, verified::Signature};
use alefwall_guard::GUARD_FILE;
use alefwall_service::{
    fence, home,
    manage::{self, Ours, ended},
    who::Team,
};

const OURS: Ours = Ours {
    name: GUARD_NAME,
    file: GUARD_FILE,
    about: "Blocks the apps that you chose in Alefwall. When it stops, nothing is blocked any more.",
    // Windows lets nobody with fewer rights add filters.
    account: None,
    after: Some("BFE"),
};

pub fn install() -> u8 {
    if !Team::here().is_some_and(|team| team.is_whole(GUARD_FILE)) {
        return ended::NOT_PROTECTED;
    }
    let made = home::root().is_some_and(|root| fence::make_root(&root).and_then(|()| fence::make_guards(&folder(&root))).is_ok());
    if made { manage::install(&OURS) } else { ended::NOT_ALLOWED }
}

/// Its rules stay, or go together with the histories.
pub fn remove() -> u8 {
    manage::remove(&OURS)
}

pub fn folder(root: &Path) -> PathBuf {
    root.join(GUARD_FOLDER)
}

/// Who signed a file, checked on this PC only.
pub fn publisher(path: &Path) -> Option<String> {
    match signature::check(path) {
        Signature::Valid(publisher) => Some(publisher),
        _ => None,
    }
}

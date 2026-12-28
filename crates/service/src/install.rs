//! The watching service: what Windows is told about it, and its folder.

use alefwall_core::SERVICE_NAME;
use alefwall_service::{
    SERVICE_FILE, fence, home,
    manage::{self, Ours, ended},
    who::Team,
};

const OURS: Ours = Ours {
    name: SERVICE_NAME,
    file: SERVICE_FILE,
    about: "Watches which apps use the internet and how much. It blocks nothing.",
    // Windows' account for services with few rights. It is no administrator and has no
    // password, and on the network it is nobody.
    account: Some("NT AUTHORITY\\LocalService"),
    after: None,
};

pub fn install() -> u8 {
    if !Team::here().is_some_and(|team| team.is_whole(SERVICE_FILE)) {
        return ended::NOT_PROTECTED;
    }
    if home::root().is_none_or(|root| fence::make_root(&root).is_err()) {
        return ended::NOT_ALLOWED;
    }
    let done = manage::install(&OURS);
    if done == ended::NOT_RUNNING {
        end_leftover();
    }
    done
}

/// What it listened to stays if it could not end by itself.
fn end_leftover() {
    #[cfg(not(feature = "trial"))]
    alefwall_counter::session::end_leftover(alefwall_counter::leftover::WATCHER);
}

/// With `history`, everybody's history goes too, and so do the rules.
pub fn remove(history: bool) -> u8 {
    match manage::remove(&OURS) {
        ended::WELL => {}
        other => return other,
    }
    end_leftover();
    let Some(root) = home::root().filter(|root| history && root.exists()) else { return ended::WELL };
    // Never through a link, and nothing that others put there.
    if fence::is_ours(&root) && std::fs::remove_dir_all(root).is_ok() { ended::WELL } else { ended::NOT_REMOVED }
}

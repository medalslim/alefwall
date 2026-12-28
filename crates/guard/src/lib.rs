//! What the guard and the programs that talk to it have in common. The guard is a small second
//! service that blocks what the rules say. It never sees what is sent, or to where.

use alefwall_rules::Essential;
use alefwall_service::home;
use windows::Win32::UI::Shell::{FOLDERID_ProgramData, FOLDERID_ProgramFiles, FOLDERID_Windows};

pub mod accounts;
pub mod ask;
pub mod careful;
pub mod inward;
pub mod link;
pub mod real;
pub mod vpn;
pub mod wall;
pub mod wire;

/// The guard's file. The same program, run as administrator, tells it that Windows was asked.
pub const GUARD_FILE: &str = "alefwall-guard.exe";

/// What is never blocked on this PC.
pub fn essential() -> Option<Essential> {
    let (windows, programs, data) = (home::folder(&FOLDERID_Windows)?, home::folder(&FOLDERID_ProgramFiles)?, home::folder(&FOLDERID_ProgramData)?);
    Some(Essential::new(windows.to_str()?, programs.to_str()?, data.to_str()?))
}

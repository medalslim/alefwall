//! What the service and the programs that talk to it have in common: the messages, the pipe,
//! and the checks of who is at the other end. No message can allow, block or pause anything.

pub mod asker;
pub mod end;
pub mod fence;
pub mod home;
pub mod link;
pub mod manage;
pub mod wire;
pub mod who;

/// The service's file, and those of the two programs it answers, all in one folder.
pub const SERVICE_FILE: &str = "alefwall-service.exe";
pub const CLIENTS: [&str; 2] = [alefwall_core::PROGRAM_FILE, alefwall_core::TRAY_FILE];
/// The fingerprints of all our programs, in the same folder.
pub const LIST_FILE: &str = "sha256.txt";

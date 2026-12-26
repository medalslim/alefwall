//! How the VPN is doing, whichever one it is. The network cards answer first; the tool of
//! the one VPN that Alefwall can ask adds what no card can tell.

use std::{fs, path::{Path, PathBuf}};

use alefwall_watch::vpn::{Carries, Found};

use crate::mullvad::Status;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Vpn {
    /// None was ever seen on this PC.
    Missing,
    /// It can't be told. Never said to be off then.
    #[default]
    Unknown,
    Off,
    Connecting,
    /// The VPN stops all traffic until it is connected again.
    Blocking,
    /// Only some of the traffic goes through it.
    Part,
    On,
}

impl Vpn {
    pub fn carries(self) -> bool {
        matches!(self, Self::On | Self::Part)
    }
}

/// `seen` is whether this PC had a VPN before.
pub fn judge(found: &Found, tool: &Status, seen: bool) -> Vpn {
    match (tool.vpn, found.carries) {
        (Vpn::Blocking, _) => Vpn::Blocking,
        (Vpn::Connecting, _) => Vpn::Connecting,
        // It says that it is on, but Windows has no such card.
        (Vpn::On, Carries::Nothing) => Vpn::Unknown,
        (Vpn::On, _) | (_, Carries::All) => Vpn::On,
        (_, Carries::Some) => Vpn::Part,
        (_, Carries::Unknown) => Vpn::Unknown,
        (Vpn::Missing, Carries::Nothing) if !seen => Vpn::Missing,
        (Vpn::Missing | Vpn::Off, Carries::Nothing) => Vpn::Off,
        (_, Carries::Nothing) => Vpn::Unknown,
    }
}

/// Remembers that there was a VPN, as an empty file. Not which one, nor when.
pub struct Memory {
    file: PathBuf,
    pub seen: bool,
}

impl Memory {
    pub fn open(folder: &Path) -> Self {
        let file = folder.join("vpn");
        Self { seen: file.exists(), file }
    }

    pub fn note(&mut self, vpn: Vpn) {
        if vpn.carries() && !self.seen {
            let folder = self.file.parent().map(fs::create_dir_all);
            let _ = folder.and_then(Result::ok).and_then(|()| fs::write(&self.file, "").ok());
            self.seen = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(carries: Carries, tool: Vpn, seen: bool) -> Vpn {
        judge(&Found { carries, ..Found::default() }, &Status { vpn: tool, ..Status::default() }, seen)
    }

    #[test]
    fn off_is_only_said_when_it_is_certain() {
        use Carries::*;
        assert_eq!(look(Nothing, Vpn::Missing, false), Vpn::Missing);
        assert_eq!(look(Nothing, Vpn::Missing, true), Vpn::Off);
        assert_eq!(look(Nothing, Vpn::Off, false), Vpn::Off, "it is on this PC, and says so itself");
        assert_eq!(look(Nothing, Vpn::Unknown, true), Vpn::Unknown);
        assert_eq!(look(Nothing, Vpn::On, true), Vpn::Unknown, "nothing shows that it is");
        assert_eq!(look(Some, Vpn::On, true), Vpn::On);
        for tool in [Vpn::Missing, Vpn::Off, Vpn::Unknown] {
            assert_eq!(look(Unknown, tool, true), Vpn::Unknown);
            assert_eq!(look(All, tool, false), Vpn::On, "another VPN is on");
            assert_eq!(look(Some, tool, false), Vpn::Part);
        }
        for carries in [Unknown, Nothing, Some, All] {
            assert_eq!(look(carries, Vpn::Blocking, true), Vpn::Blocking);
            assert_eq!(look(carries, Vpn::Connecting, true), Vpn::Connecting);
        }
    }

    #[test]
    fn it_remembers_that_there_was_one() {
        let folder = std::env::temp_dir().join(format!("alefwall-vpn-{}", std::process::id()));
        let mut memory = Memory::open(&folder);
        memory.note(Vpn::Off);
        assert!(!memory.seen && !Memory::open(&folder).seen);
        memory.note(Vpn::Part);
        assert!(memory.seen && Memory::open(&folder).seen);
        assert_eq!(fs::read(folder.join("vpn")).unwrap(), b"");
        fs::remove_dir_all(folder).unwrap();
    }
}

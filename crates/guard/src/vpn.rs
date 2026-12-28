//! Whether a program looks like a VPN's, whoever makes it. Blocking that one can take the whole
//! PC offline, because a VPN's own kill switch then lets nothing past it.
//!
//! It goes by the drivers and protocol programs that lie beside it. This only ever leads to a
//! question. It allows nothing, so putting such a file somewhere gains nobody anything.

use std::path::Path;

use alefwall_core::patient;
use alefwall_rules::File;

/// Parts that many VPNs share: WireGuard's and OpenVPN's.
const PARTS: [&str; 8] = ["wintun.dll", "wireguard.dll", "wireguard.sys", "wireguard.exe", "wg.exe", "openvpn.exe", "tap0901.sys", "ovpn-dco.sys"];

pub fn looks_like_one(file: &File) -> bool {
    let mine = file.clone();
    // Without an answer it could be one.
    patient::look(file.path(), move || Path::new(mine.path()).parent().is_some_and(|folder| PARTS.iter().any(|part| folder.join(part).is_file()))).unwrap_or(true)
}

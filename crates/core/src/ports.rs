//! Port numbers in plain words.

/// What a port is normally used for, in our own words. Checked against the list of port
/// numbers that IANA keeps (public domain, CC0). A program can use any port for anything, so
/// this is a hint, not proof.
pub fn usual(port: u16) -> Option<&'static str> {
    Some(match port {
        443 => "secure web",
        80 | 8080 => "web, not encrypted",
        53 => "looking up site names",
        853 => "looking up site names, encrypted",
        123 => "setting the clock",
        20 | 21 => "file transfer, not encrypted",
        22 => "remote login",
        23 => "remote login, not encrypted",
        67 | 68 | 546 | 547 => "joining a network",
        88 => "sign-in at work or school",
        137..=139 => "finding PCs nearby",
        389 | 636 => "a company directory",
        445 => "shared folders",
        500 | 4500 => "IPsec VPN",
        515 | 631 | 9100 => "printing",
        554 => "video streaming",
        1194 => "OpenVPN",
        1883 | 8883 => "smart home devices",
        1900 | 5353 | 5355 => "finding devices nearby",
        1935 => "live video",
        3074 => "Xbox",
        3306 | 5432 => "a database",
        5060 | 5061 => "internet phone calls",
        5900 => "remote screen",
        7680 => "Windows updates shared between PCs",
        3389 => "remote desktop",
        25 | 465 | 587 => "sending mail",
        110 | 143 | 993 | 995 => "receiving mail",
        3478 | 5349 | 19302 => "voice and video calls",
        51820 => "WireGuard VPN",
        27015..=27050 => "Steam",
        5222 | 5223 => "chat",
        _ => return None,
    })
}

/// What an open port is normally used for, and whether it is TCP or UDP counts. The use
/// alone never says which program it is.
pub fn use_of(port: u16, udp: bool) -> Option<&'static str> {
    Some(match (port, udp) {
        // Audinate's own list, "Which network ports does Dante use".
        (8700..=8708 | 8800, true) => "Dante audio control",
        // From people who looked at the traffic. The maker has no public list.
        (4710, false) => "often used by Universal Audio mixer",
        // IANA lists the others for both, or these for one only in practice.
        (67 | 68 | 123 | 137 | 138 | 500 | 546 | 547 | 1900 | 4500 | 5353 | 5355 | 51820, false) => return None,
        (20..=23 | 25 | 80 | 110 | 139 | 143 | 465 | 515 | 587 | 631 | 993 | 995 | 1935 | 3306 | 5222 | 5223 | 5432 | 7680 | 8080 | 9100, true) => return None,
        _ => return usual(port),
    })
}

/// The same with the number.
pub fn describe(port: u16) -> String {
    usual(port).map_or_else(|| format!("Port {port}"), |usual| format!("Port {port}, {usual}"))
}

#[cfg(test)]
mod tests {
    use super::{describe, use_of};

    #[test]
    fn known_ports_are_named_and_others_are_not_guessed() {
        assert_eq!(describe(443), "Port 443, secure web");
        assert_eq!(describe(27020), "Port 27020, Steam");
        assert_eq!(describe(50_004), "Port 50004");
        assert_eq!((use_of(8705, true), use_of(8705, false)), (Some("Dante audio control"), None));
        assert_eq!((use_of(4710, false), use_of(4710, true)), (Some("often used by Universal Audio mixer"), None));
        assert_eq!((use_of(443, true), use_of(443, false)), (Some("secure web"), Some("secure web")));
        assert_eq!((use_of(5353, false), use_of(80, true)), (None, None));
    }
}

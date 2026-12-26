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

/// The same with the number.
pub fn describe(port: u16) -> String {
    usual(port).map_or_else(|| format!("Port {port}"), |usual| format!("Port {port}, {usual}"))
}

#[cfg(test)]
mod tests {
    use super::describe;

    #[test]
    fn known_ports_are_named_and_others_are_not_guessed() {
        assert_eq!(describe(443), "Port 443, secure web");
        assert_eq!(describe(27020), "Port 27020, Steam");
        assert_eq!(describe(50_004), "Port 50004");
    }
}

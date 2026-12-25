//! Port numbers in plain words.

/// What a port is normally used for. A program can use any port for anything, so
/// this is a hint, not proof.
pub fn describe(port: u16) -> String {
    let usual = match port {
        443 => "secure web",
        80 | 8080 => "web, not encrypted",
        53 => "looking up site names",
        853 => "looking up site names, encrypted",
        123 => "setting the clock",
        22 => "remote login",
        3389 => "remote desktop",
        25 | 465 | 587 => "sending mail",
        110 | 143 | 993 | 995 => "receiving mail",
        3478 | 5349 | 19302 => "voice and video calls",
        51820 => "WireGuard VPN",
        27015..=27050 => "Steam",
        5222 | 5223 => "chat",
        _ => return format!("Port {port}"),
    };
    format!("Port {port}, {usual}")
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

//! Device identities (port of the parts of src/main/identity.js the drivers use; the card-level
//! functions arrive with the poller).
//!
//! The Bluetooth address is the proof that two connections are the same device. It is in the
//! HID serial number on Bluetooth and in the Windows device id, and PlayStation controllers
//! report it over USB too.

/// identity.js `address(text)`: "mac:<12 lowercase hex>" for a bare 12-digit lowercase hex
/// address, otherwise `None`.
pub fn address(text: &str) -> Option<String> {
    let ok = text.len() == 12 && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    ok.then(|| format!("mac:{text}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(address("143a9ae2ea5c"), Some("mac:143a9ae2ea5c".into()));
        assert_eq!(address("143A9AE2EA5C"), None); // JS /^[0-9a-f]{12}$/ is case-sensitive
        assert_eq!(address("0123456789"), None);
    }
}

//! How device errors are judged (the classification part of src/main/diagnostics.js that the
//! poller uses). The full "Check for problems" report is ported separately.

use std::sync::LazyLock;

use regex::Regex;

/// diagnostics.js ASLEEP: not connected, waiting, or asleep/off.
pub static ASLEEP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(not connected|waiting\b)|\bis (off|asleep)$").unwrap());
/// diagnostics.js TURNED_OFF_IN_SETTINGS.
pub static TURNED_OFF_IN_SETTINGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"in Settings$").unwrap());
/// diagnostics.js NEEDS_PYTHON.
pub static NEEDS_PYTHON: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^needs Python").unwrap());
/// diagnostics.js NO_ANSWER.
pub static NO_ANSWER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)timeout|timed out|not answering").unwrap());
/// diagnostics.js OFF_OR_ASLEEP.
pub static OFF_OR_ASLEEP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bis (off|not answering)$").unwrap());

/// diagnostics.js `isExpectedFailure(error, everRead)`: a failure that is the device's normal life
/// (asleep, off, turned off in settings, or silent after having answered before).
pub fn is_expected_failure(error: &str, ever_read: bool) -> bool {
    ASLEEP.is_match(error) || TURNED_OFF_IN_SETTINGS.is_match(error) || (NO_ANSWER.is_match(error) && ever_read)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expected_failures() {
        assert!(is_expected_failure("mouse is asleep", false));
        assert!(is_expected_failure("headset is off", false));
        assert!(is_expected_failure("not connected", false));
        assert!(is_expected_failure("waiting for device to report", false));
        assert!(is_expected_failure("timeout waiting for battery response", true));
        assert!(!is_expected_failure("timeout waiting for battery response", false));
        assert!(!is_expected_failure("Cannot write to hid device", true));
    }
}

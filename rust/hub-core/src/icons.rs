//! Which picture a device gets (port of iconFor / deviceIconName / TRAY_KINDS in
//! src/renderer/icons.js). The tray pictures are assets/tray/tray-<kind>-<level>.png.

/// Device types with their own tray pictures. Every icon a device can be given in the app has one.
pub const TRAY_KINDS: [&str; 9] = ["mouse", "keyboard", "headset", "controller", "mic", "speaker", "camera", "pen", "plug"];

/// icons.js `iconFor(product, driverId)`.
pub fn icon_for(product: &str, driver_id: &str) -> &'static str {
    let p = product.to_lowercase();
    if matches!(driver_id, "mchose" | "audeze" | "inzone" | "inzone-serial")
        || p.contains("headset")
        || p.contains("headphone")
        || p.contains("earbud")
        || p.contains("buds")
        || razer_headset(&p)
    {
        return "headset";
    }
    if driver_id == "playstation" || p.contains("xbox") || razer_pad(&p) {
        return "controller";
    }
    if driver_id == "kysona" || driver_id == "hs6209" || driver_id == "cosmic-byte" || driver_id == "beken" || p.contains("mouse") || is_mx_mouse(&p) {
        return "mouse";
    }
    if p.contains("keyboard") {
        return "keyboard";
    }
    // G502, G903...; a G keyboard says "Keyboard" (G913 TKL), so this comes after it.
    if is_g_model(&p) {
        return "mouse";
    }
    if p.contains("controller") || p.contains("gamepad") || p.contains("dualsense") {
        return "controller";
    }
    "plug"
}

/// `/\bmx (master|anywhere)\b|\b(g|gpro) ?\d{3}\b/` on the lowercased name.
/// icons.js `/\b(barracuda|blackshark|kraken|nari)\b/`: Razer headsets don't say "headset".
fn razer_headset(p: &str) -> bool {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\b(barracuda|blackshark|kraken|nari)\b").unwrap());
    RE.is_match(p)
}

/// icons.js `/\b(wolverine|raiju)\b/`: Razer's controllers (upgrade-electron 584ef59).
fn razer_pad(p: &str) -> bool {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\b(wolverine|raiju)\b").unwrap());
    RE.is_match(p)
}

/// icons.js `/\bmx (master|anywhere)\b/`.
fn is_mx_mouse(p: &str) -> bool {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\bmx (master|anywhere)\b").unwrap());
    RE.is_match(p)
}

/// icons.js `/\b(g|gpro) ?\d{3}\b/`: G502, G903, GPRO 500.
fn is_g_model(p: &str) -> bool {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\b(g|gpro) ?\d{3}\b").unwrap());
    RE.is_match(p)
}

/// Older versions saved an emoji as the chosen icon.
fn saved_emoji(icon: &str) -> Option<&'static str> {
    Some(match icon {
        "🖱️" => "mouse",
        "⌨️" => "keyboard",
        "🎧" => "headset",
        "🎤" => "mic",
        "🔊" => "speaker",
        "📷" => "camera",
        "🎮" => "controller",
        "🖊️" => "pen",
        _ => return None,
    })
}

/// All icon names the app knows (icons.js ICON_PATHS keys that a device can be given).
const DEVICE_ICONS: [&str; 9] = ["mouse", "keyboard", "headset", "mic", "speaker", "camera", "controller", "pen", "plug"];

/// icons.js `deviceIconName({ product, driverId, customIcon })`.
pub fn device_icon_name(product: &str, driver_id: &str, custom_icon: Option<&str>, device_type: Option<&str>) -> String {
    if let Some(icon) = custom_icon {
        let chosen = saved_emoji(icon).unwrap_or(icon);
        if DEVICE_ICONS.contains(&chosen) {
            return chosen.to_string();
        }
    }
    // The type the device itself reports (a Logitech receiver's pairing info), when the name can't tell.
    if let Some(t) = device_type.filter(|t| DEVICE_ICONS.contains(t)) {
        return t.to_string();
    }
    icon_for(product, driver_id).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons() {
        assert_eq!(icon_for("DualSense Wireless Controller", "playstation"), "controller");
        assert_eq!(icon_for("VXE NordicMouse 1K Dongle", "kysona"), "mouse");
        assert_eq!(icon_for("2.4G Wireless Device", "beken"), "mouse");
        assert_eq!(icon_for("MCHOSE V9 Turbo+", "mchose"), "headset");
        // test/tray-kinds 'Razer Barracuda X Chroma' (tabled): a headset by its name
        assert_eq!(icon_for("Razer Barracuda X Chroma", "tabled"), "headset");
        assert_eq!(icon_for("Razer BlackShark V3", "tabled"), "headset");
        assert_eq!(icon_for("Narita mouse", ""), "mouse", "whole words only");
        assert_eq!(icon_for("MX Master 4", "system"), "mouse");
        assert_eq!(icon_for("G502 X", "hidpp"), "mouse");
        assert_eq!(icon_for("Something", "razer"), "plug");
        assert_eq!(device_icon_name("x", "razer", Some("🎮"), None), "controller");
        assert_eq!(device_icon_name("x", "razer", Some("nonsense"), None), "plug");
    }

    // test/tray-kinds 'a Logitech G keyboard named "Keyboard" is a keyboard, mice stay mice'
    #[test]
    fn a_logitech_g_keyboard_named_keyboard_is_a_keyboard() {
        assert_eq!(icon_for("G913 TKL LIGHTSPEED Wireless RGB Mechanical Gaming Keyboard", "hidpp"), "keyboard");
        assert_eq!(icon_for("G502 X LIGHTSPEED", "hidpp"), "mouse");
        assert_eq!(icon_for("G903", "hidpp"), "mouse");
        assert_eq!(icon_for("MX Master 3S", "hidpp"), "mouse");
        assert_eq!(icon_for("Wireless Keyboard & Mouse", ""), "mouse");
        assert_eq!(icon_for("G913 TKL", "hidpp"), "mouse", "the name alone can't tell");
    }

    // test/tray-kinds 'the device type from the receiver picks the icon, a chosen icon still wins'
    #[test]
    fn the_device_type_picks_the_icon_and_a_chosen_icon_still_wins() {
        assert_eq!(device_icon_name("G913 TKL", "hidpp", None, Some("keyboard")), "keyboard");
        assert_eq!(device_icon_name("G502 X LS", "hidpp", None, Some("mouse")), "mouse");
        assert_eq!(device_icon_name("G913 TKL", "hidpp", Some("headset"), Some("keyboard")), "headset");
        assert_eq!(device_icon_name("G913 TKL", "hidpp", Some("🖱️"), Some("keyboard")), "mouse");
        assert_eq!(device_icon_name("G913 TKL", "hidpp", None, Some("nonsense")), "mouse");
    }
}

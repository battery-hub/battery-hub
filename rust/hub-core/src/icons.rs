//! Which picture a device gets (port of iconFor / deviceIconName / TRAY_KINDS in
//! src/renderer/icons.js). The tray pictures are assets/tray/tray-<kind>-<level>.png.

/// Device types with their own tray pictures. Every icon a device can be given in the app has one.
pub const TRAY_KINDS: [&str; 9] = ["mouse", "keyboard", "headset", "controller", "mic", "speaker", "camera", "pen", "plug"];

/// icons.js `iconFor(product, driverId)`.
pub fn icon_for(product: &str, driver_id: &str) -> &'static str {
    let p = product.to_lowercase();
    if matches!(driver_id, "mchose" | "audeze" | "inzone")
        || p.contains("headset")
        || p.contains("headphone")
        || p.contains("earbud")
        || p.contains("buds")
        || razer_headset(&p)
    {
        return "headset";
    }
    if driver_id == "playstation" || p.contains("xbox") {
        return "controller";
    }
    if driver_id == "kysona" || p.contains("mouse") || looks_like_mouse_model(&p) {
        return "mouse";
    }
    if p.contains("keyboard") {
        return "keyboard";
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

fn looks_like_mouse_model(p: &str) -> bool {
    static RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\bmx (master|anywhere)\b|\b(g|gpro) ?\d{3}\b").unwrap());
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
pub fn device_icon_name(product: &str, driver_id: &str, custom_icon: Option<&str>) -> String {
    if let Some(icon) = custom_icon {
        let chosen = saved_emoji(icon).unwrap_or(icon);
        if DEVICE_ICONS.contains(&chosen) {
            return chosen.to_string();
        }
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
        assert_eq!(icon_for("MCHOSE V9 Turbo+", "mchose"), "headset");
        // test/tray-kinds 'Razer Barracuda X Chroma' (tabled): a headset by its name
        assert_eq!(icon_for("Razer Barracuda X Chroma", "tabled"), "headset");
        assert_eq!(icon_for("Razer BlackShark V3", "tabled"), "headset");
        assert_eq!(icon_for("Narita mouse", ""), "mouse", "whole words only");
        assert_eq!(icon_for("MX Master 4", "system"), "mouse");
        assert_eq!(icon_for("G502 X", "hidpp"), "mouse");
        assert_eq!(icon_for("Something", "razer"), "plug");
        assert_eq!(device_icon_name("x", "razer", Some("🎮")), "controller");
        assert_eq!(device_icon_name("x", "razer", Some("nonsense")), "plug");
    }
}

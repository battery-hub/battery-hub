//! Which Battery Hub this build is (rust/RELEASE-PLAN.md, stage 2):
//!
//! - the **preview** (and the beta): "Battery Hub (Rust)", installed beside the Electron app, with
//!   the bronze logo and the "Rust" tag so the two can't be mixed up;
//! - the **final** app (3.0.0): "Battery Hub", which replaces the Electron app, with the original
//!   logo and no tag.
//!
//! One switch picks it: the Tauri config. tauri.conf.json is the preview; building with
//! `--config tauri.final.conf.json` (rust/scripts/release.ps1 -Channel final) gives the final app.
//! The identifier compiled in from that config decides everything here, so the name, the
//! start-with-Windows entry, the toast id, the look and the update channel can't disagree.
//!
//! Both keep their data in %APPDATA%\battery-hub-rust, copied once from the Electron app's folder,
//! which stays as it was (a way back).

use std::sync::OnceLock;

/// The preview's identifier (tauri.conf.json).
pub const PREVIEW_ID: &str = "io.github.battery-hub.rust-preview";
/// The final app's identifier (tauri.final.conf.json).
pub const FINAL_ID: &str = "io.github.battery-hub";
/// The preview's start-with-Windows entry. The final app uses the Electron app's ("Battery Hub",
/// Electron's AppUserModelId), so it takes that entry over.
pub const PREVIEW_RUN_VALUE: &str = "Battery Hub (Rust preview)";
pub const FINAL_RUN_VALUE: &str = "Battery Hub";

#[derive(Debug, Clone)]
pub struct Identity {
    /// The Tauri identifier: also the toast app id and the single-instance lock.
    pub id: String,
    /// The product name: window titles, the tray, the toast's app name.
    pub name: String,
    pub preview: bool,
}

static IDENTITY: OnceLock<Identity> = OnceLock::new();

impl Identity {
    pub fn from_config(config: &tauri::Config) -> Identity {
        let id = config.identifier.clone();
        let preview = id != FINAL_ID;
        let name = config.product_name.clone().unwrap_or_else(|| if preview { "Battery Hub (Rust)".into() } else { "Battery Hub".into() });
        Identity { id, name, preview }
    }

    /// The start-with-Windows value this app writes under HKCU\...\Run.
    pub fn run_value(&self) -> &'static str {
        if self.preview {
            PREVIEW_RUN_VALUE
        } else {
            FINAL_RUN_VALUE
        }
    }
}

/// Set once in main(), from the config compiled into this build, before anything else runs.
pub fn init(config: &tauri::Config) -> &'static Identity {
    IDENTITY.get_or_init(|| Identity::from_config(config))
}

/// This build's identity. Before init (unit tests) it is the preview.
pub fn get() -> &'static Identity {
    IDENTITY.get_or_init(|| Identity { id: PREVIEW_ID.into(), name: "Battery Hub (Rust)".into(), preview: true })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_config_picks_the_identity() {
        let mut config: tauri::Config = serde_json::from_value(serde_json::json!({ "identifier": PREVIEW_ID, "productName": "Battery Hub (Rust)" })).unwrap();
        let preview = Identity::from_config(&config);
        assert!(preview.preview);
        assert_eq!(preview.run_value(), "Battery Hub (Rust preview)");
        config.identifier = FINAL_ID.into();
        config.product_name = Some("Battery Hub".into());
        let fin = Identity::from_config(&config);
        assert!(!fin.preview);
        assert_eq!(fin.name, "Battery Hub");
        assert_eq!(fin.run_value(), "Battery Hub");
    }
}

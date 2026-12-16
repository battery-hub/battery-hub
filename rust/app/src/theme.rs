//! The Rust app's own look: the new design (Figma file HeGQ9Us55scq4iKxJNeFN5) in rust/app/ui,
//! and, in the preview and beta only (identity.rs), the bronze logo with a "Rust" tag so it can't be
//! mixed up with the Electron app beside it; the final app has the original logo. The pages
//! in src/renderer (markup and scripts, shared with the Electron app) stay untouched: their
//! Content-Security-Policy allows only files of the app itself, so the design's stylesheets and
//! pictures are served in place of the originals.

use std::borrow::Cow;

use tauri::utils::assets::{AssetKey, AssetsIter, CspHash};
use tauri::{Assets, Runtime};

const LOGO: &[u8] = include_bytes!("../icons/app-icon-bronze.png");
const STYLES: &str = include_str!("../ui/styles.css");
const FLYOUT: &str = include_str!("../ui/flyout.css");
const SUPPORTED: &str = include_str!("../ui/supported.svg");
const CHEVRON: &str = include_str!("../ui/chevron.svg");
const SUPPORTED_LIGHT: &str = include_str!("../ui/supported-light.svg");
const CHEVRON_LIGHT: &str = include_str!("../ui/chevron-light.svg");
/// The design's charging bolt (Figma "Bolt" 54:952), drawn by the card badge and the tray rows.
const BOLT: &str = include_str!("../ui/bolt.svg");
/// The Watcher in three states, for the final app's first-start intro and welcome (intro.js,
/// welcome.js): without a face, with its face and lights off, and all lit.
const WATCHER_BLANK: &[u8] = include_bytes!("../ui/watcher-blank.png");
const WATCHER_OFF: &[u8] = include_bytes!("../ui/watcher-off.png");
const WATCHER_FULL: &[u8] = include_bytes!("../ui/watcher-full.png");
/// The "Rust" tag (preview only) and the maximize button in the title bar.
pub const SCRIPT: &str = include_str!("theme.js");

/// Runs before theme.js: tells it whether this is the preview (the "Rust" tag), and whether this
/// is a build made on this PC for testing (`BATTERY_HUB_LOCAL=1` when it was built; never set by
/// CI, so a released build is never "local"): welcome.js then adds a button that replays the intro.
pub fn flags_script() -> String {
    let local = option_env!("BATTERY_HUB_LOCAL") == Some("1");
    format!("window.__BATTERY_HUB_PREVIEW__ = {}; window.__BATTERY_HUB_LOCAL__ = {};", crate::identity::get().preview, local)
}

/// The design's files in place of the shared ones; the bronze logo too when `preview`.
pub struct Design<R: Runtime> {
    pub inner: Box<dyn Assets<R>>,
    pub preview: bool,
}

impl<R: Runtime> Assets<R> for Design<R> {
    fn get(&self, key: &AssetKey) -> Option<Cow<'_, [u8]>> {
        match key.as_ref() {
            "/app-icon.png" if self.preview => Some(Cow::Borrowed(LOGO)),
            "/styles.css" => Some(Cow::Borrowed(STYLES.as_bytes())),
            "/flyout.css" => Some(Cow::Borrowed(FLYOUT.as_bytes())),
            "/design/supported.svg" => Some(Cow::Borrowed(SUPPORTED.as_bytes())),
            "/design/chevron.svg" => Some(Cow::Borrowed(CHEVRON.as_bytes())),
            "/design/supported-light.svg" => Some(Cow::Borrowed(SUPPORTED_LIGHT.as_bytes())),
            "/design/chevron-light.svg" => Some(Cow::Borrowed(CHEVRON_LIGHT.as_bytes())),
            "/design/bolt.svg" => Some(Cow::Borrowed(BOLT.as_bytes())),
            "/design/watcher-blank.png" => Some(Cow::Borrowed(WATCHER_BLANK)),
            "/design/watcher-off.png" => Some(Cow::Borrowed(WATCHER_OFF)),
            "/design/watcher-full.png" => Some(Cow::Borrowed(WATCHER_FULL)),
            _ => self.inner.get(key),
        }
    }

    fn iter(&self) -> Box<AssetsIter<'_>> {
        self.inner.iter()
    }

    fn csp_hashes(&self, html_path: &AssetKey) -> Box<dyn Iterator<Item = CspHash<'_>> + '_> {
        self.inner.csp_hashes(html_path)
    }
}

/// A stand-in while the real assets are being wrapped.
pub struct Empty;

impl<R: Runtime> Assets<R> for Empty {
    fn get(&self, _key: &AssetKey) -> Option<Cow<'_, [u8]>> {
        None
    }

    fn iter(&self) -> Box<AssetsIter<'_>> {
        Box::new(std::iter::empty())
    }

    fn csp_hashes(&self, _html_path: &AssetKey) -> Box<dyn Iterator<Item = CspHash<'_>> + '_> {
        Box::new(std::iter::empty())
    }
}

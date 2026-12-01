//! The Rust preview's bronze look, so it can't be mixed up with the Electron app. The pages in
//! src/renderer stay untouched: their Content-Security-Policy allows only files of the app itself,
//! so the bronze logo and colours are served in place of / after the originals.

use std::borrow::Cow;

use tauri::utils::assets::{AssetKey, AssetsIter, CspHash};
use tauri::{Assets, Runtime};

const LOGO: &[u8] = include_bytes!("../icons/app-icon-bronze.png");
const CSS: &str = include_str!("theme.css");
/// The "Rust" tag in the title bar.
pub const SCRIPT: &str = include_str!("theme.js");

pub struct Bronze<R: Runtime>(pub Box<dyn Assets<R>>);

impl<R: Runtime> Assets<R> for Bronze<R> {
    fn get(&self, key: &AssetKey) -> Option<Cow<'_, [u8]>> {
        match key.as_ref() {
            "/app-icon.png" => Some(Cow::Borrowed(LOGO)),
            "/styles.css" | "/flyout.css" => {
                let mut css = self.0.get(key)?.into_owned();
                css.extend_from_slice(b"\n");
                css.extend_from_slice(CSS.as_bytes());
                Some(Cow::Owned(css))
            }
            _ => self.0.get(key),
        }
    }

    fn iter(&self) -> Box<AssetsIter<'_>> {
        self.0.iter()
    }

    fn csp_hashes(&self, html_path: &AssetKey) -> Box<dyn Iterator<Item = CspHash<'_>> + '_> {
        self.0.csp_hashes(html_path)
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

//! System-tray battery indicators (port of src/main/tray.js), in one of two modes:
//!   "perDevice": one tray icon per connected device
//!   "list":      a single icon whose face follows the battery that most needs attention; the
//!                connected devices are listed in its tooltip and menu
//! A device that isn't connected has no icon and no line, and the icons, lines and the flyout
//! follow the cards' order. The pictures are the Electron app's pre-rendered PNGs.
//!
//! Runs on the main thread (Tauri's tray calls want it there).
//!
//! The icons are made once and kept until the app quits: one not needed now (a device gone, the
//! other mode, the tray turned off) is hidden, not removed. Windows remembers "show on the taskbar"
//! per icon by the program and the icon's number, and every new icon gets a new number, so a removed
//! and remade icon lost its pin. The list mode uses the first icon; per-device mode the first ones
//! too, so a pin carries over between the modes; the icons are made in the same order on every
//! start, so their numbers (and pins) stay the same from one start to the next. A pinned icon keeps
//! its place on the taskbar, so the cards go to the icons by where they are (left_to_right).

use std::cmp::Ordering;
use std::collections::HashMap;

use hub_core::card::Card;
use hub_core::estimate::{level_tone, mood_for, off_label, urgency_compare, TrayInfo};
use hub_core::icons::{device_icon_name, TRAY_KINDS};
use hub_core::Reading;
use serde::Serialize;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Wry};

mod images {
    include!(concat!(env!("OUT_DIR"), "/tray_images.rs"));
}

pub const MENU_OPEN: &str = "open";
pub const MENU_QUIT: &str = "quit";
pub const MENU_UPDATE: &str = "update";

/// A tray change Windows didn't take (the taskbar was busy or starting again: "os error 1460") is
/// made again after this long, this many times in a row.
const RETRY_AFTER: std::time::Duration = std::time::Duration::from_secs(3);
const RETRIES: u32 = 10;

/// What the tray (and the flyout) know about one device: tray.js `info`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub id: String,
    pub name: String,
    pub capacity: Option<u8>,
    pub charging: bool,
    pub offline: bool,
    pub off_label: Option<String>,
    pub read_at: Option<f64>,
    pub product: Option<String>,
    pub driver_id: Option<String>,
    pub custom_icon: Option<String>,
    pub device_type: Option<String>,
    pub order: Option<f64>,
}

impl Info {
    /// main.js broadcast(): the tray's view of an updated card.
    pub fn of(card: &Card) -> Info {
        let reading = card.last_reading;
        Info {
            id: card.id.clone(),
            name: card.display_name(),
            capacity: reading.map(|r| r.capacity),
            charging: reading.is_some_and(|r| r.charging == Some(true)) && !card.is_offline(),
            offline: card.is_offline(),
            off_label: off_label(card).map(str::to_string),
            read_at: card.last_reading_at,
            product: card.product.clone(),
            driver_id: card.driver_id.clone(),
            custom_icon: card.custom_icon.clone(),
            device_type: card.device_type.clone(),
            order: card.order,
        }
    }

    fn shown(&self) -> bool {
        !self.offline && self.capacity.is_some()
    }

    /// tray.js asCard, for the same urgency order as the cards.
    fn as_card(&self) -> Card {
        let mut c = Card::new(&self.id);
        c.online = Some(!self.offline);
        c.last_reading = self.capacity.map(|cap| Reading::new(cap, self.charging));
        c.order = self.order;
        c
    }
}

struct Slot {
    id: String,
    key: Option<String>,
    file: String,
    visible: bool,
}

pub struct Tray {
    devices: HashMap<String, Info>,
    mode: String,
    show_type: bool,
    sort_mode: String,
    active: bool,
    /// Every icon made so far, oldest first (see the module docs: hidden, never removed).
    slots: Vec<Slot>,
    /// tr(): the chosen language for the tray's words.
    pub lang: &'static str,
    /// The taskbar is light: the battery and device pictures are drawn in dark ink (#377).
    light: bool,
    /// An update is downloaded: the menus offer it.
    update_ready: bool,
    /// Tries in a row that failed, and whether the next one is on its way.
    failed: u32,
    retrying: bool,
}

impl Tray {
    pub fn new(mode: &str, show_type: bool, sort_mode: &str, lang: &'static str) -> Self {
        Tray {
            devices: HashMap::new(),
            mode: if mode == "list" { "list".into() } else { "perDevice".into() },
            show_type,
            sort_mode: if sort_mode == "manual" { "manual".into() } else { "urgent".into() },
            active: false,
            slots: Vec::new(),
            lang,
            light: false,
            update_ready: false,
            failed: 0,
            retrying: false,
        }
    }

    /// An update waits to be installed: every menu gets a line for it, for those who never open the
    /// window.
    pub fn set_update_ready(&mut self, app: &AppHandle) {
        if !self.update_ready {
            self.update_ready = true;
            self.render(app);
        }
    }

    /// tray.js checkTaskbarTheme: a change of taskbar repaints every icon.
    pub fn set_light_taskbar(&mut self, app: &AppHandle, light: bool) {
        if light == self.light {
            return;
        }
        self.light = light;
        self.render(app);
    }

    fn tr(&self, text: &str) -> String {
        crate::lang::translate(text, self.lang)
    }

    /// The cards' order (the dashboard sorts the same way), then the id.
    fn ordered(&self) -> Vec<&Info> {
        let mut list: Vec<&Info> = self.devices.values().collect();
        list.sort_by(|a, b| {
            let o = if self.sort_mode == "manual" {
                a.order.unwrap_or(1e9).partial_cmp(&b.order.unwrap_or(1e9)).unwrap_or(Ordering::Equal)
            } else {
                urgency_compare(&a.as_card(), &b.as_card())
            };
            o.then_with(|| a.id.cmp(&b.id))
        });
        list
    }

    /// Every device, in the cards' order (the flyout lists them all, connected or not).
    pub fn list(&self) -> Vec<Info> {
        self.ordered().into_iter().cloned().collect()
    }

    fn status_text(&self, info: &Info) -> String {
        match info.capacity {
            Some(cap) if !info.offline => {
                if info.charging {
                    self.tr(&format!("Charging, {cap}%"))
                } else {
                    format!("{cap}%")
                }
            }
            _ => self.tr(info.off_label.as_deref().unwrap_or("Not connected")),
        }
    }

    fn kind_of(&self, info: &Info) -> Option<String> {
        if !self.show_type {
            return None;
        }
        let kind = device_icon_name(
            info.product.as_deref().unwrap_or(""),
            info.driver_id.as_deref().unwrap_or(""),
            info.custom_icon.as_deref(),
            info.device_type.as_deref(),
        );
        TRAY_KINDS.contains(&kind.as_str()).then_some(kind)
    }

    /// The tray is on (at start, or turned on in Settings): the icons show at once, the list's face
    /// or the app icon even with no device yet, so the app can always be opened.
    pub fn start(&mut self, app: &AppHandle) {
        self.active = true;
        self.render(app);
    }

    /// Kept while the tray is off too (an update can arrive just after it was turned off); only
    /// shown while it is on.
    pub fn update_device(&mut self, app: &AppHandle, info: Info) {
        self.devices.insert(info.id.clone(), info);
        self.render(app);
    }

    pub fn set_device_icon(&mut self, app: &AppHandle, id: &str, icon: Option<String>) {
        if let Some(info) = self.devices.get_mut(id) {
            info.custom_icon = icon;
            self.render(app);
        }
    }

    pub fn remove_device(&mut self, app: &AppHandle, id: &str) {
        self.devices.remove(id);
        self.render(app);
    }

    pub fn set_sort_mode(&mut self, app: &AppHandle, mode: &str) {
        let m = if mode == "manual" { "manual" } else { "urgent" };
        if self.sort_mode != m {
            self.sort_mode = m.into();
            self.render(app);
        }
    }

    /// The user's own order after a drag on the dashboard.
    pub fn set_orders(&mut self, app: &AppHandle, cards: &[Card]) {
        for (id, info) in self.devices.iter_mut() {
            if let Some(c) = cards.iter().find(|c| &c.id == id) {
                info.order = c.order;
            }
        }
        self.render(app);
    }

    pub fn set_show_type(&mut self, app: &AppHandle, on: bool) {
        if self.show_type != on {
            self.show_type = on;
            if self.mode == "perDevice" {
                self.render(app);
            }
        }
    }

    /// The other mode uses the same icons (hidden, shown, repainted), so a pin stays.
    pub fn set_mode(&mut self, app: &AppHandle, mode: &str) {
        let m = if mode == "list" { "list" } else { "perDevice" };
        if self.mode != m {
            self.mode = m.into();
            self.render(app);
        }
    }

    pub fn set_lang(&mut self, app: &AppHandle, lang: &'static str) {
        if self.lang != lang {
            self.lang = lang;
            self.render(app);
        }
    }

    /// The tray is turned off: no icons until the next device update. They are hidden, not
    /// removed, so they come back with their numbers (and so their pins).
    pub fn hide_all(&mut self, app: &AppHandle) {
        self.active = false;
        for i in 0..self.slots.len() {
            self.show(app, i, false);
        }
    }

    /// The app quits: the icons go.
    pub fn destroy_all(&mut self, app: &AppHandle) {
        self.active = false;
        for slot in self.slots.drain(..) {
            let _ = app.remove_tray_by_id(&slot.id);
        }
    }

    fn show(&mut self, app: &AppHandle, slot_index: usize, on: bool) {
        let slot = &mut self.slots[slot_index];
        if slot.visible == on {
            return;
        }
        if let Some(tray) = app.tray_by_id(&slot.id) {
            if let Err(e) = tray.set_visible(on) {
                crate::applog::error(&format!("tray icon show/hide failed: {e}"));
                return;
            }
        }
        slot.visible = on;
    }

    /// At least `n` icons, the new ones made after the old (so always in the same order).
    fn ensure_slots(&mut self, app: &AppHandle, n: usize) -> tauri::Result<()> {
        while self.slots.len() < n {
            let slot = self.make_slot(app)?;
            self.slots.push(slot);
        }
        Ok(())
    }

    /// Only the first `n` icons show. When one appears or goes, the taskbar moves the others a
    /// moment later, so per-device mode paints again once they have their places (left_to_right).
    fn show_first(&mut self, app: &AppHandle, n: usize) {
        let before: Vec<bool> = self.slots.iter().map(|s| s.visible).collect();
        for i in 0..self.slots.len() {
            self.show(app, i, i < n);
        }
        let moved = self.slots.iter().zip(before).any(|(s, was)| s.visible != was);
        if moved && self.mode == "perDevice" {
            let h = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(500));
                let h2 = h.clone();
                let _ = h.run_on_main_thread(move || {
                    use tauri::Manager;
                    h2.state::<crate::Shared>().tray.lock().unwrap().render(&h2);
                });
            });
        }
    }

    fn render(&mut self, app: &AppHandle) {
        if !self.active {
            return;
        }
        let result = if self.mode == "list" { self.render_list(app) } else { self.render_per_device(app) };
        match result {
            Ok(()) => self.failed = 0,
            Err(e) => {
                if self.failed == 0 {
                    crate::applog::error(&format!("tray update failed, trying again: {e}"));
                }
                self.retry(app);
            }
        }
    }

    /// Paints once more in a moment. An icon that failed kept its old `key`, so only what is
    /// missing is done again.
    fn retry(&mut self, app: &AppHandle) {
        if self.retrying || self.failed >= RETRIES {
            return;
        }
        self.failed += 1;
        self.retrying = true;
        let h = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(RETRY_AFTER);
            let h2 = h.clone();
            let _ = h.run_on_main_thread(move || {
                use tauri::Manager;
                let shared = h2.state::<crate::Shared>();
                let mut tray = shared.tray.lock().unwrap();
                tray.retrying = false;
                tray.render(&h2);
            });
        });
    }

    fn menu(&self, app: &AppHandle, header: &[String], lines: &[String]) -> tauri::Result<Menu<Wry>> {
        let menu = Menu::new(app)?;
        for (i, label) in header.iter().enumerate() {
            menu.append(&MenuItem::with_id(app, format!("head-{i}"), label, false, None::<&str>)?)?;
        }
        menu.append(&PredefinedMenuItem::separator(app)?)?;
        if !lines.is_empty() {
            for (i, line) in lines.iter().enumerate() {
                menu.append(&MenuItem::with_id(app, format!("line-{i}"), line, false, None::<&str>)?)?;
            }
            menu.append(&PredefinedMenuItem::separator(app)?)?;
        }
        if self.update_ready {
            menu.append(&MenuItem::with_id(app, MENU_UPDATE, self.tr(crate::updater::INSTALL), true, None::<&str>)?)?;
        }
        menu.append(&MenuItem::with_id(app, MENU_OPEN, self.tr("Open Battery Hub"), true, None::<&str>)?)?;
        menu.append(&MenuItem::with_id(app, MENU_QUIT, self.tr("Quit Battery Hub"), true, None::<&str>)?)?;
        Ok(menu)
    }

    // ---- per-device mode ----

    fn make_slot(&mut self, app: &AppHandle) -> tauri::Result<Slot> {
        let id = format!("slot-{}", self.slots.len());
        TrayIconBuilder::with_id(&id).icon(image("mood-full@2x.png")).show_menu_on_left_click(false).build(app)?;
        Ok(Slot { id, key: None, file: "mood-full@2x.png".into(), visible: true })
    }

    fn render_per_device(&mut self, app: &AppHandle) -> tauri::Result<()> {
        let shown: Vec<Info> = self.ordered().into_iter().filter(|i| i.shown()).cloned().collect();
        let want = shown.len().max(1);
        // The newest icons hide first; the others keep their places.
        self.ensure_slots(app, want)?;
        self.show_first(app, want);
        // The first card gets the leftmost icon. One icon Windows didn't take doesn't stop the others.
        let mut result = Ok(());
        for (i, slot_index) in self.left_to_right(app, want).into_iter().enumerate() {
            let painted = match shown.get(i) {
                Some(info) => self.paint_device(app, slot_index, info),
                None => self.paint_app(app, slot_index),
            };
            result = result.and(painted);
        }
        result
    }

    /// The first `n` icons, left to right as they are on the taskbar. Windows puts a new icon left
    /// of the others, but a pinned one keeps the place it was given, so where Windows can say,
    /// the icons go by their place on screen. One it can't place (in the ^ overflow, or two at
    /// the same place) comes after them, newest first.
    fn left_to_right(&self, app: &AppHandle, n: usize) -> Vec<usize> {
        let mut placed: Vec<(f64, usize)> = Vec::new();
        let mut unplaced: Vec<usize> = Vec::new();
        for (i, slot) in self.slots.iter().take(n).enumerate() {
            let rect = app.tray_by_id(&slot.id).and_then(|t| t.rect().ok().flatten());
            match rect {
                Some(r) if r.size.to_physical::<f64>(1.0).width > 0.0 => placed.push((r.position.to_physical::<f64>(1.0).x, i)),
                _ => unplaced.push(i),
            }
        }
        let xs: Vec<f64> = placed.iter().map(|p| p.0).collect();
        placed.retain(|(x, i)| {
            let shared = xs.iter().filter(|o| (*o - x).abs() < 1.0).count() > 1;
            if shared {
                unplaced.push(*i);
            }
            !shared
        });
        placed.sort_by(|a, b| a.0.total_cmp(&b.0));
        unplaced.sort_by(|a, b| b.cmp(a));
        placed.into_iter().map(|(_, i)| i).chain(unplaced).collect()
    }

    fn paint_device(&mut self, app: &AppHandle, slot_index: usize, info: &Info) -> tauri::Result<()> {
        let name = image_file(info.capacity, info.charging, false, self.kind_of(info).as_deref());
        // the key: a change of taskbar repaints every icon
        let file = if self.light { format!("light/{name}") } else { name };
        // The tooltip and menu show the exact level, which changes within one 5% picture.
        let status = self.status_text(info);
        // The language too: the menu's Open and Quit words.
        let key = format!("{file}|{}|{status}|{}|{}", info.name, self.lang, self.update_ready);
        if self.slots[slot_index].key.as_deref() == Some(key.as_str()) {
            return Ok(());
        }
        let menu = self.menu(app, &[info.name.clone(), status.clone()], &[])?;
        let slot = &mut self.slots[slot_index];
        if let Some(tray) = app.tray_by_id(&slot.id) {
            if slot.file != file {
                tray.set_icon(Some(image(&file)))?;
            }
            tray.set_tooltip(Some(format!("{}: {status}", info.name)))?;
            tray.set_menu(Some(menu))?;
        }
        slot.key = Some(key);
        slot.file = file;
        Ok(())
    }

    /// With no device connected, one Battery Hub icon stays, so the app can always be opened.
    fn paint_app(&mut self, app: &AppHandle, slot_index: usize) -> tauri::Result<()> {
        let key = format!("app|{}|{}|{}", self.tr("Open Battery Hub"), self.tr("Quit Battery Hub"), self.update_ready);
        if self.slots[slot_index].key.as_deref() == Some(key.as_str()) {
            return Ok(());
        }
        let menu = self.menu(app, &[crate::identity::get().name.clone()], &[])?;
        let slot = &mut self.slots[slot_index];
        if let Some(tray) = app.tray_by_id(&slot.id) {
            if slot.file != "mood-full@2x.png" {
                tray.set_icon(Some(image("mood-full@2x.png")))?;
            }
            tray.set_tooltip(Some(crate::identity::get().name.as_str()))?;
            tray.set_menu(Some(menu))?;
        }
        slot.key = Some(key);
        slot.file = "mood-full@2x.png".into();
        Ok(())
    }

    // ---- single-list mode ----

    /// The list is the first icon (the one per-device mode shows with one device or none).
    fn render_list(&mut self, app: &AppHandle) -> tauri::Result<()> {
        let list: Vec<Info> = self.ordered().into_iter().filter(|i| i.shown()).cloned().collect();
        let mood = mood_for(&list.iter().map(|i| TrayInfo { capacity: i.capacity, charging: i.charging, offline: i.offline }).collect::<Vec<_>>());
        let lines: Vec<String> = list.iter().map(|d| format!("{}: {}", d.name, self.status_text(d))).collect();
        let key = format!("{mood}|{}|{}|{}", lines.join("\u{1}"), self.tr("Open Battery Hub"), self.tr("Quit Battery Hub"));
        let key = format!("list|{}|{key}", self.update_ready);
        self.ensure_slots(app, 1)?;
        if self.slots[0].key.as_deref() != Some(key.as_str()) {
            let file = format!("mood-{mood}@2x.png");
            let menu = self.menu(app, &[crate::identity::get().name.clone()], &lines)?;
            let tooltip = fit_tooltip(&crate::identity::get().name, &lines);
            let slot = &mut self.slots[0];
            if let Some(tray) = app.tray_by_id(&slot.id) {
                if slot.file != file {
                    tray.set_icon(Some(image(&file)))?;
                }
                tray.set_tooltip(Some(tooltip))?;
                tray.set_menu(Some(menu))?;
            }
            slot.key = Some(key);
            slot.file = file;
        }
        self.show_first(app, 1);
        Ok(())
    }
}

/// Windows shows 127 characters of a tooltip and cuts the rest in the middle of a line: whole lines
/// only, the most urgent devices first, and "+2" for what didn't fit.
fn fit_tooltip(head: &str, lines: &[String]) -> String {
    const MOST: usize = 127;
    let length = |s: &str| s.encode_utf16().count();
    for shown in (0..=lines.len()).rev() {
        let mut text = head.to_string();
        for line in &lines[..shown] {
            text = text + "\n" + line;
        }
        if shown < lines.len() {
            text = format!("{text}\n+{}", lines.len() - shown);
        }
        if length(&text) <= MOST {
            return text;
        }
    }
    head.to_string()
}

/// tray.js imageFile(): the picture for a level, with the device type when it has one.
pub fn image_file(fill: Option<u8>, charging: bool, offline: bool, kind: Option<&str>) -> String {
    let prefix = match kind {
        Some(k) => format!("tray-{k}-"),
        None => "tray-".into(),
    };
    match fill {
        _ if offline => format!("{prefix}offline.png"),
        None => format!("{prefix}offline.png"),
        Some(_) if charging => format!("{prefix}charging.png"),
        Some(f) => {
            let mut bucket = ((hub_core::drivers::exchange::js_round(f as f64 / 5.0) as u8) * 5).min(100);
            // 21 or 46 % rounds down to a picture in the next colour: take the one above, to match the card.
            if level_tone(bucket) != level_tone(f) {
                bucket += 5;
            }
            format!("{prefix}{bucket}.png")
        }
    }
}

/// A tray picture by file name; "light/<name>" is its dark-ink twin for a light taskbar.
fn image(file: &str) -> Image<'static> {
    let found = match file.strip_prefix("light/") {
        Some(name) => images::tray_light_png(name).or_else(|| images::tray_png(name)),
        None => images::tray_png(file),
    };
    let bytes = found.or_else(|| images::tray_png("tray-offline.png")).expect("tray picture");
    Image::from_bytes(bytes).expect("tray png")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_tooltip_ends_with_a_whole_line() {
        let few = vec!["Mouse: 50%".to_string(), "Headset: 80%".to_string()];
        assert_eq!(fit_tooltip("Battery Hub", &few), "Battery Hub\nMouse: 50%\nHeadset: 80%");
        let many: Vec<String> = (1..=8).map(|i| format!("A device with a long name {i}: 50%")).collect();
        let text = fit_tooltip("Battery Hub", &many);
        assert!(text.encode_utf16().count() <= 127);
        assert_eq!(text, format!("Battery Hub\n{}\n{}\n{}\n+5", many[0], many[1], many[2]));
    }

    #[test]
    fn the_picture_has_the_colour_of_the_card_at_every_level() {
        for level in 0..=100u8 {
            let shown: u8 = image_file(Some(level), false, false, None).trim_start_matches("tray-").trim_end_matches(".png").parse().unwrap();
            assert_eq!(level_tone(shown), level_tone(level), "{level} %");
            assert!(shown.abs_diff(level) <= 4, "{level} % shows {shown}");
        }
    }

    #[test]
    fn the_colour_limits_are_the_same_in_the_window_and_its_chart() {
        use hub_core::estimate::{LEVEL_LOW, LEVEL_MID};
        let (window, chart) = (include_str!("../../../src/renderer/icons.js"), include_str!("design.js"));
        assert!(window.contains(&format!("const LEVEL_LOW = {LEVEL_LOW};")) && window.contains(&format!("const LEVEL_MID = {LEVEL_MID};")));
        assert!(chart.contains(&format!("const LOW = {LEVEL_LOW};")) && chart.contains(&format!("const MID = {LEVEL_MID};")));
    }

    #[test]
    fn pictures_like_tray_js() {
        assert_eq!(image_file(Some(52), false, false, Some("mouse")), "tray-mouse-50.png");
        assert_eq!(image_file(Some(53), false, false, None), "tray-55.png");
        assert_eq!(image_file(Some(53), true, false, Some("headset")), "tray-headset-charging.png");
        assert_eq!(image_file(None, false, false, Some("pen")), "tray-pen-offline.png");
        assert!(images::tray_png("tray-plug-100.png").is_some());
        assert!(images::tray_png("mood-sleep@2x.png").is_some());
    }

    // test/tray-light 'every battery and device picture has a dark-ink twin for a light taskbar'
    #[test]
    fn every_picture_has_a_dark_ink_twin() {
        for kind in [None, Some("mouse"), Some("keyboard"), Some("headset"), Some("controller"), Some("pen")] {
            for fill in (0..=100).step_by(5) {
                let name = image_file(Some(fill), false, false, kind);
                assert!(images::tray_light_png(&name).is_some(), "{name}");
            }
            assert!(images::tray_light_png(&image_file(Some(50), true, false, kind)).is_some());
            assert!(images::tray_light_png(&image_file(None, false, true, kind)).is_some());
        }
        assert_ne!(images::tray_light_png("tray-mouse-55.png"), images::tray_png("tray-mouse-55.png"));
        assert!(images::tray_light_png("mood-full@2x.png").is_none(), "the faces read on both taskbars");
    }

    #[test]
    fn the_taskbar_is_light_only_when_windows_says_1() {
        assert!(crate::taskbar::is_light(Some(1)));
        assert!(!crate::taskbar::is_light(Some(0)));
        assert!(!crate::taskbar::is_light(None), "missing on old Windows versions: a dark taskbar");
    }

    // test/tray 'the tray picture follows the device type from the receiver'
    #[test]
    fn the_tray_picture_follows_the_device_type_from_the_receiver() {
        let tray = Tray::new("perDevice", true, "urgent", "en");
        let info = Info {
            id: "kb".into(),
            name: "G913 TKL".into(),
            capacity: Some(80),
            charging: false,
            offline: false,
            off_label: None,
            read_at: None,
            product: Some("G913 TKL".into()),
            driver_id: Some("hidpp".into()),
            custom_icon: None,
            device_type: Some("keyboard".into()),
            order: None,
        };
        let kind = tray.kind_of(&info);
        assert_eq!(image_file(info.capacity, false, false, kind.as_deref()), "tray-keyboard-80.png");
        assert_eq!(tray.kind_of(&Info { device_type: None, ..info }).as_deref(), Some("mouse"), "the name alone can't tell");
    }
}

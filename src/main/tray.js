const { Tray, Menu, nativeImage } = require('electron');
const path = require('path');
const crypto = require('crypto');
const { execFile } = require('child_process');
const { moodFor } = require('./mood');
const { tr } = require('./lang');
const { TRAY_KINDS, deviceIconName, levelTone } = require('../renderer/icons');
const { urgencyCompare } = require('../renderer/estimate');

// System-tray battery indicators, in one of two modes:
//   'perDevice' — one tray icon per connected device (default)
//   'list'      — a single tray icon; the connected devices are listed in its tooltip + right-click menu
//
// A device that isn't connected has no icon and no line, and the icons, lines and the flyout follow
// the cards' order: most urgent first, or the user's own (Settings sortMode 'manual').
//
// Glyphs are PRE-RENDERED PNG files (assets/tray/*.png, built by scripts/make-icon.js) — the
// app never runs a canvas / hidden window / builds a COM image at runtime, which was crashing
// Windows' shell COM layer (combase.dll). Here we just load the matching file for a Tray.
//
// Pins: Windows 11 remembers "show on the taskbar" for each icon, and knows an icon by the program
// and the icon's number, which Electron counts up for every new Tray; so an icon removed and made
// again came back unpinned. Each icon here has a fixed GUID instead (slot 0, 1, 2 ...), and Windows
// knows a GUID icon by its GUID: one removed and made again is the same icon to it, pin and all.
// Electron's Tray can't be hidden on Windows, so an icon not needed now (a device gone, the other
// mode, the tray turned off) is removed and comes back with the same GUID. The list mode uses the
// first icon, as per-device mode does, so a pin carries over between the modes.

const TRAY_DIR = path.join(__dirname, '..', '..', 'assets', 'tray');
// The same battery and device pictures drawn in dark ink, for a light taskbar (issue #377). The
// faces (mood-*.png) are coloured and read on both, so they stay in TRAY_DIR.
const TRAY_LIGHT_DIR = path.join(__dirname, '..', '..', 'assets', 'tray-light');
let lightTaskbar = false;

let handlers = { open: () => {}, quit: () => {}, flyout: () => {} };
let mode = 'perDevice';
let showType = true;           // per-device icons show the device's type beside the battery
let sortMode = 'urgent';       // the cards' order: 'urgent' or 'manual'
let active = false;            // the tray is on (start()); while off nothing is shown
const devices = new Map();     // id -> info { name, capacity, charging, offline, order }  (source of truth)
// The icons, by number: { guid, tray (null while hidden), key, file }. Both modes use the first ones.
// A shown icon is kept and repainted, not made again: redrawing them all would flicker.
const slots = [];
const imageCache = new Map();  // file -> nativeImage

function setHandlers(open, quit, flyout) {
  handlers = { open, quit, flyout };
}

// kind: a device type with its own pictures (TRAY_KINDS), or null for the plain battery.
function imageFile(fill, charging, offline, kind) {
  const prefix = kind ? `tray-${kind}-` : 'tray-';
  if (offline || fill == null) return `${prefix}offline.png`;
  if (charging) return `${prefix}charging.png`;
  let bucket = Math.max(0, Math.min(100, Math.round(fill / 5) * 5));
  // 21 or 46 % rounds down to a picture in the next colour: take the one above, to match the card.
  if (levelTone(bucket) !== levelTone(fill)) bucket += 5;
  return `${prefix}${bucket}.png`;
}

// The type picture to show for a device, or null (setting off, or no picture for its type).
function kindOf(info) {
  if (!showType) return null;
  const kind = deviceIconName({ product: info.product, driverId: info.driverId, customIcon: info.customIcon, deviceType: info.deviceType });
  return TRAY_KINDS.includes(kind) ? kind : null;
}

function imageFor(fill, charging, offline, kind = null) {
  const name = imageFile(fill, charging, offline, kind);
  const file = lightTaskbar ? `light/${name}` : name; // the key: a change of taskbar repaints every icon
  let img = imageCache.get(file);
  if (!img) {
    img = nativeImage.createFromPath(path.join(lightTaskbar ? TRAY_LIGHT_DIR : TRAY_DIR, name));
    imageCache.set(file, img);
  }
  return { img, file };
}

// The picture of a device that is away for a moment: the one it had, level bar included, greyed out
// (no colour, half as strong), so the icon doesn't vanish and the level it had stays readable.
function dimmed(file, img) {
  const key = `dim|${file}`;
  if (imageCache.has(key)) return imageCache.get(key);
  let out = img;
  try {
    const { width, height } = img.getSize();
    const src = img.toBitmap();
    const buf = Buffer.from(src);
    for (let i = 0; i < buf.length; i += 4) {
      const grey = Math.round(0.114 * src[i] + 0.587 * src[i + 1] + 0.299 * src[i + 2]);
      buf[i] = buf[i + 1] = buf[i + 2] = grey;
      buf[i + 3] = Math.round(src[i + 3] * 0.5);
    }
    out = nativeImage.createFromBitmap(buf, { width, height });
  } catch (_) { /* no bitmap to work on: the plain picture */ }
  imageCache.set(key, out);
  return out;
}

// Windows keeps the taskbar's own light/dark choice apart from the apps' one: "Choose your default
// Windows mode" sets SystemUsesLightTheme, which Electron's nativeTheme doesn't follow.
const PERSONALIZE = String.raw`HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize`;
const parseLightTaskbar = (out) => {
  const m = /SystemUsesLightTheme\s+REG_DWORD\s+0x([0-9a-f]+)/i.exec(String(out || ''));
  return !!m && parseInt(m[1], 16) === 1;
};
function checkTaskbarTheme() {
  if (process.platform !== 'win32') return;
  execFile('reg', ['query', PERSONALIZE, '/v', 'SystemUsesLightTheme'], { windowsHide: true, timeout: 5000 }, (err, out) => {
    if (err) return; // the value is missing on old Windows versions: a dark taskbar
    const light = parseLightTaskbar(out);
    if (light === lightTaskbar) return;
    lightTaskbar = light;
    render();
  });
}
let themeTimer = null;
// Checked now, whenever Windows says the theme changed, and once a minute (a taskbar-only change
// may not reach nativeTheme).
function watchTaskbarTheme(nativeTheme) {
  checkTaskbarTheme();
  if (nativeTheme) nativeTheme.on('updated', checkTaskbarTheme);
  if (!themeTimer) { themeTimer = setInterval(checkTaskbarTheme, 60 * 1000); themeTimer.unref?.(); }
}

// The face shown in 'list' mode, where one icon stands for every device.
function moodImage(mood) {
  const file = `mood-${mood}.png`;
  let img = imageCache.get(file);
  if (!img) {
    img = nativeImage.createFromPath(path.join(TRAY_DIR, file));
    imageCache.set(file, img);
  }
  return img;
}

function statusText(info) {
  if (info.offline || info.capacity == null) return tr(info.offLabel || 'Not connected');
  if (info.charging) return tr(`Charging, ${info.capacity}%`);
  return `${info.capacity}%`;
}

// The cards' order (the renderer sorts the same way), then the id, so cards, tray and flyout agree.
const asCard = (info) => ({
  online: !info.offline,
  lastReading: info.capacity == null ? null : { capacity: info.capacity, charging: info.charging },
  order: info.order,
});
function ordered() {
  return Array.from(devices.entries()).sort(([idA, a], [idB, b]) => (sortMode === 'manual'
    ? (a.order ?? 1e9) - (b.order ?? 1e9)
    : urgencyCompare(asCard(a), asCard(b))) || (idA < idB ? -1 : idA > idB ? 1 : 0));
}
const isOnline = (info) => !info.offline && info.capacity != null;

// A device that just went offline keeps its icon for a while, drawn as "not connected": switching a
// keyboard from dongle to cable, or replugging a receiver, takes a few seconds, and the icon should not
// vanish and come back. After the time it is offline like any other device. Only per-device icons.
let graceMs = 30 * 1000;
const setGraceMs = (ms) => { graceMs = ms; }; // tests
const graceUntil = new Map();  // id -> time its icon may stay while offline
const graceTimers = new Map(); // id -> the timer that draws it away
function endGrace(id) {
  graceUntil.delete(id);
  clearTimeout(graceTimers.get(id));
  graceTimers.delete(id);
}
function startGrace(id) {
  endGrace(id);
  if (graceMs <= 0) return;
  graceUntil.set(id, Date.now() + graceMs);
  const timer = setTimeout(() => { endGrace(id); render(); }, graceMs);
  if (timer.unref) timer.unref();
  graceTimers.set(id, timer);
}
const inGrace = (id) => (graceUntil.get(id) || 0) > Date.now();
const isShown = (info) => isOnline(info);

function render() {
  if (!active) return;
  if (mode === 'list') renderList();
  else renderPerDevice();
}

// info: { name, capacity, charging, offline, order, product, driverId, customIcon, deviceType }
// Kept while the tray is off too (an update can arrive just after it was turned off); shown only
// while it is on.
function updateDevice(id, info) {
  const before = devices.get(id);
  devices.set(id, { ...info });
  if (isOnline(info)) endGrace(id);
  else if (before && isOnline(before) && active && !graceUntil.has(id)) startGrace(id);
  render();
}

// The icon chosen for a device in the app (null = the automatic one): its tray picture follows at once.
function setDeviceIcon(id, icon) {
  const info = devices.get(id);
  if (!info) return;
  info.customIcon = icon || null;
  render();
}

function removeDevice(id) {
  endGrace(id);
  devices.delete(id);
  render();
}

// sortMode: 'urgent' or 'manual', as the cards are sorted.
function setSortMode(next) {
  const m = next === 'manual' ? 'manual' : 'urgent';
  if (m === sortMode) return;
  sortMode = m;
  render();
}

// The user's own order after a drag on the dashboard: { id: { order } } as the store keeps it.
function setOrders(saved) {
  for (const [id, info] of devices) if (saved[id]) info.order = saved[id].order;
  render();
}

function deviceMenu(info, status, open, quit) {
  return Menu.buildFromTemplate([
    { label: info.name, enabled: false },
    { label: status, enabled: false },
    { type: 'separator' },
    { label: open, click: () => handlers.open() },
    { label: quit, click: () => handlers.quit() },
  ]);
}

// A click opens the small panel; a double-click opens the app itself (Windows sends the first click
// before the double-click, so the panel opens for a moment and the app's window then takes over).
function listen(tray) {
  tray.on('click', () => handlers.flyout(tray.getBounds()));
  tray.on('double-click', () => handlers.open());
  return tray;
}

// ---- the icons ----

// Icon n's GUID. Windows ties a GUID to the program's path when the program isn't signed (this one
// isn't): the same GUID from another path is refused, and that icon would never show. So the path is
// part of the GUID; a program moved elsewhere gets new icons, as it did with numbered icons. Only on
// Windows: elsewhere icons keep Electron's own numbering.
function guidFor(n, execPath = process.execPath) {
  const h = crypto.createHash('sha1').update(`Battery Hub tray icon|${String(execPath).toLowerCase()}|${n}`).digest();
  h[6] = (h[6] & 0x0f) | 0x50; // a name-based UUID (version 5)
  h[8] = (h[8] & 0x3f) | 0x80;
  const x = h.subarray(0, 16).toString('hex');
  return `${x.slice(0, 8)}-${x.slice(8, 12)}-${x.slice(12, 16)}-${x.slice(16, 20)}-${x.slice(20)}`;
}

function newTray(slot) {
  const img = moodImage('full');
  if (!slot.guid) return new Tray(img);
  let tray = new Tray(img, slot.guid);
  // An icon left behind by an earlier run that didn't close (a crash) still holds the GUID, and
  // Windows refuses a second one: the new icon isn't there (no place on screen). Removing by the GUID
  // clears it, so it is made once more. Checked only the first time in a run.
  if (!slot.checked) {
    slot.checked = true;
    const b = tray.getBounds();
    if (!b || !b.width) {
      try { tray.destroy(); } catch (_) {}
      tray = new Tray(img, slot.guid);
    }
  }
  return tray;
}

// At least n icons (hidden until shown), numbered in the same order on every start.
function ensureSlots(n) {
  while (slots.length < n) {
    slots.push({ guid: process.platform === 'win32' ? guidFor(slots.length) : null, tray: null, key: null, file: null });
  }
}

// Shows or hides one icon; true when that changed anything.
function show(slot, on) {
  if (on === !!slot.tray) return false;
  if (on) {
    slot.tray = listen(newTray(slot));
    slot.key = null; // a new icon shows nothing yet: paint it all
    slot.file = 'mood-full.png';
  } else {
    try { slot.tray.destroy(); } catch (_) {}
    slot.tray = null;
  }
  return true;
}

// When an icon appears or goes, the taskbar moves the others a moment later, so per-device mode
// paints again once they have their places (leftToRight).
let settleTimer = null;
function repaintSoon() {
  clearTimeout(settleTimer);
  settleTimer = setTimeout(() => { settleTimer = null; if (mode === 'perDevice') render(); }, 500);
  settleTimer.unref?.();
}

// Only the first n icons show; the last ones hide first, so the others keep their places.
function showFirst(n) {
  let changed = false;
  slots.forEach((slot, i) => { if (show(slot, i < n)) changed = true; });
  if (changed && mode === 'perDevice') repaintSoon();
}

// The first n icons, left to right as they are on the taskbar. Windows puts a new icon left of the
// others, but a pinned one keeps its place, so where Windows can say, the icons go by their place on
// screen. One it can't place (in the ^ overflow, or two at the same place) comes after them, newest
// (highest number) first.
function leftToRight(n) {
  const placed = [];
  const unplaced = [];
  slots.slice(0, n).forEach((slot, i) => {
    let b = null;
    try { b = slot.tray.getBounds(); } catch (_) {}
    if (b && b.width > 0) placed.push({ x: b.x, i });
    else unplaced.push(i);
  });
  const shared = (p) => placed.filter((o) => Math.abs(o.x - p.x) < 1).length > 1;
  const alone = placed.filter((p) => !shared(p));
  for (const p of placed) if (shared(p)) unplaced.push(p.i);
  alone.sort((a, b) => a.x - b.x);
  unplaced.sort((a, b) => b - a);
  return [...alone.map((p) => p.i), ...unplaced].map((i) => slots[i]);
}

// ---- per-device mode ----

function paintDevice(slot, info) {
  const away = !isOnline(info) && info.capacity != null; // in its grace time, with the level it had
  const plain = imageFor(info.capacity, away ? false : info.charging, !isOnline(info) && !away, kindOf(info));
  const img = away ? dimmed(plain.file, plain.img) : plain.img;
  const file = away ? `dim|${plain.file}` : plain.file;
  // The tooltip and menu show the exact level, which changes within one 5% picture.
  // In its grace time the tooltip says so: it is away, perhaps only while the cable goes in or the dongle moves.
  const status = away ? `${tr('Disconnected')} · ${tr('last')} ${info.capacity}%` : statusText(info);
  const open = tr('Open Battery Hub');
  const quit = tr('Quit Battery Hub');
  // The words too: a change of language repaints the menu.
  const key = `${file}|${info.name}|${status}|${open}|${quit}`;
  if (slot.key === key) return; // nothing changed; keep shell icon calls rare
  if (slot.file !== file) slot.tray.setImage(img);
  slot.key = key;
  slot.file = file;
  slot.tray.setToolTip(`${info.name}: ${status}`);
  slot.tray.setContextMenu(deviceMenu(info, status, open, quit));
}

// With no device connected, one Battery Hub icon stays, so the app can always be opened.
function paintApp(slot) {
  const open = tr('Open Battery Hub');
  const quit = tr('Quit Battery Hub');
  const key = `app|${open}|${quit}`;
  if (slot.key === key) return;
  if (slot.file !== 'mood-full.png') slot.tray.setImage(moodImage('full'));
  slot.key = key;
  slot.file = 'mood-full.png';
  slot.tray.setToolTip('Battery Hub');
  slot.tray.setContextMenu(Menu.buildFromTemplate([
    { label: 'Battery Hub', enabled: false },
    { type: 'separator' },
    { label: open, click: () => handlers.open() },
    { label: quit, click: () => handlers.quit() },
  ]));
}

function renderPerDevice() {
  const shown = ordered().filter(([id, info]) => isOnline(info) || inGrace(id)).map(([, info]) => info);
  const want = Math.max(shown.length, 1);
  ensureSlots(want);
  showFirst(want);
  // The first card gets the leftmost icon.
  leftToRight(want).forEach((slot, i) => (shown[i] ? paintDevice(slot, shown[i]) : paintApp(slot)));
}

// ---- single-list mode ----

// The list is the first icon (the one per-device mode shows with one device or none).
function renderList() {
  const list = ordered().map(([, info]) => info).filter(isShown);

  // One icon for all devices: its face follows the battery that most needs attention.
  const mood = moodFor(list);
  const lines = list.map((d) => `${d.name}: ${statusText(d)}`);
  const open = tr('Open Battery Hub');
  const quit = tr('Quit Battery Hub');
  // Every device update lands here; the shell's icon, tooltip and menu calls are skipped when
  // nothing they show has changed.
  const key = JSON.stringify(['list', mood, lines, open, quit]);
  ensureSlots(1);
  showFirst(1);
  const slot = slots[0];
  if (slot.key === key) return;
  slot.key = key;
  const file = `mood-${mood}.png`;
  if (slot.file !== file) slot.tray.setImage(moodImage(mood));
  slot.file = file;

  slot.tray.setToolTip(['Battery Hub', ...lines].join('\n'));
  const items = [{ label: 'Battery Hub', enabled: false }, { type: 'separator' }];
  for (const line of lines) items.push({ label: line, enabled: false });
  items.push(
    { type: 'separator' },
    { label: open, click: () => handlers.open() },
    { label: quit, click: () => handlers.quit() },
  );
  slot.tray.setContextMenu(Menu.buildFromTemplate(items));
}

// ---- mode / lifecycle ----

function setShowType(on) {
  if (showType === !!on) return;
  showType = !!on;
  if (mode === 'perDevice') render();
}

// The other mode uses the same icons (shown, hidden, repainted), so a pin stays.
function setMode(newMode) {
  const m = newMode === 'list' ? 'list' : 'perDevice';
  if (m === mode) return;
  mode = m;
  render();
}

// Drop trays for devices that are no longer saved.
function sync(savedIds) {
  for (const id of Array.from(devices.keys())) {
    if (!savedIds.includes(id)) removeDevice(id);
  }
}

// The tray is on (at start, or turned on in Settings): the icons show at once, the list's face or
// the app icon even with no device yet, so the app can always be opened.
function start() {
  active = true;
  render();
}

// The tray is turned off, or the app quits: every icon goes until start(). A late device update or
// taskbar change draws nothing meanwhile.
function hideAll() {
  active = false;
  clearTimeout(settleTimer);
  settleTimer = null;
  for (const slot of slots) show(slot, false);
}

// Every device, in the cards' order (the flyout lists them all, connected or not).
const list = () => ordered().map(([, info]) => info);

module.exports = { setGraceMs, setHandlers, setMode, setShowType, setSortMode, setOrders, setDeviceIcon, updateDevice, removeDevice, sync, start, hideAll, list, watchTaskbarTheme, parseLightTaskbar, imageFile, guidFor };

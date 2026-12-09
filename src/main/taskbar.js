const { BrowserWindow, screen } = require('electron');
const path = require('path');

// A TrafficMonitor-style strip on the taskbar: one chip per wireless device — the device's icon and
// battery percent — drawn on the taskbar itself, not only in the notification area.
//
// Windows gives ordinary apps no way to draw into the taskbar (TrafficMonitor reparents its own
// window into Shell_TrayWnd), so the strip is a frameless, transparent, always-on-top window laid
// over the taskbar's own rectangle. That rectangle is the display's bounds minus its work area —
// exactly where the taskbar sits — and it is re-derived on a clock and on display-metric changes,
// so an auto-hiding, moved or re-thickened taskbar is all followed. The window never takes focus
// and sits at the left end of the taskbar, where nothing else lives; a click on it opens the app.
//
// The strip's size comes from the renderer: the page measures its chips and reports the width (and
// height, for a taskbar on the left or right edge) it needs, and the window is sized to that. Until
// the first measurement arrives the window stays hidden, so nothing half-drawn ever shows.

const MARGIN = 10;      // px gap between the strip and the ends of the taskbar
const MAX_THICK = 40;   // the strip never grows thicker than this, however thick the taskbar is
const MIN_W = 8;
const POLL_MS = 2000;   // auto-hide and taskbar moves need no event; re-check on a clock anyway

let win = null;
let active = false;
let items = [];
let contentW = 0;
let contentH = 0;
let pollTimer = null;
let watching = false;
let lastKey = '';

// The taskbar's rectangle on one display: the part of its bounds the work area does not cover, on
// whichever edge is thickest. null when the taskbar is hidden (auto-hide) or absent, so the strip
// hides with it.
function taskbarRect(display) {
  const b = display.bounds;
  const w = display.workArea;
  const edges = [
    { edge: 'bottom', x: b.x, y: w.y + w.height, width: b.width, height: (b.y + b.height) - (w.y + w.height) },
    { edge: 'top', x: b.x, y: b.y, width: b.width, height: w.y - b.y },
    { edge: 'left', x: b.x, y: w.y, width: w.x - b.x, height: b.height },
    { edge: 'right', x: w.x + w.width, y: w.y, width: (b.x + b.width) - (w.x + w.width), height: b.height },
  ];
  let best = null;
  for (const c of edges) {
    const thick = c.edge === 'left' || c.edge === 'right' ? c.width : c.height;
    if (thick > 0 && (!best || thick > best.thick)) best = { ...c, thick };
  }
  return best;
}

function create() {
  win = new BrowserWindow({
    width: 120,
    height: MAX_THICK,
    show: false,
    frame: false,
    transparent: true,
    hasShadow: false,
    resizable: false,
    movable: false,
    minimizable: false,
    maximizable: false,
    skipTaskbar: true,
    focusable: false, // the strip sits on the taskbar; it must never steal focus from what is under it
    alwaysOnTop: true,
    backgroundColor: '#00000000',
    webPreferences: {
      backgroundThrottling: false, // keep painting while hidden so it opens on current data
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false,
    },
  });
  win.setAlwaysOnTop(true, 'screen-saver'); // above the taskbar itself, not just above other windows
  win.loadFile(path.join(__dirname, '..', 'renderer', 'taskbar.html'));
  win.on('closed', () => { win = null; });
}

// Lays the window over the taskbar, or hides it when there is no taskbar to lay over (auto-hide,
// or the strip has nothing to show yet). Moves only when the place actually changed.
function place() {
  if (!win || win.isDestroyed()) return;
  const rect = taskbarRect(screen.getPrimaryDisplay());
  if (!active || !rect || !contentW) {
    if (win.isVisible()) win.hide();
    lastKey = '';
    return;
  }
  const vertical = rect.edge === 'left' || rect.edge === 'right';
  let x, y, width, height;
  if (vertical) {
    width = Math.min(contentW, MAX_THICK);
    height = Math.min(contentH, rect.height - 2 * MARGIN);
    x = rect.x + Math.round((rect.thick - width) / 2);
    y = rect.y + rect.height - MARGIN - height; // anchored to the bottom of the edge
  } else {
    width = Math.min(contentW, rect.width - 2 * MARGIN);
    height = Math.min(MAX_THICK, rect.thick);
    x = rect.x + MARGIN;
    y = rect.y + Math.round((rect.thick - height) / 2);
  }
  const key = `${x},${y},${width},${height}`;
  if (key === lastKey) return;
  lastKey = key;
  win.setBounds({ x, y, width: Math.max(width, MIN_W), height: Math.max(height, MIN_W) });
  if (!win.isVisible()) win.show();
}

// The renderer reports the size its chips need after every render.
function setContentSize(w, h) {
  const nw = Math.ceil(Number(w)) || 0;
  const nh = Math.ceil(Number(h)) || 0;
  if (nw === contentW && nh === contentH) return;
  contentW = nw;
  contentH = nh;
  place();
}

// devices come in the cards' order (tray.list()), most urgent first or the user's own.
function update(devices) {
  items = [...devices];
  if (win && !win.isDestroyed()) win.webContents.send('taskbar-data', items);
  place();
}

function watchScreen() {
  if (watching) return;
  watching = true;
  screen.on('display-metrics-changed', place);
  pollTimer = setInterval(place, POLL_MS);
  pollTimer.unref?.();
}

// The strip is on (at start, or turned on in Settings): the window is made and laid over the
// taskbar as soon as it has something to show.
function start() {
  active = true;
  if (!win || win.isDestroyed()) create();
  watchScreen();
  place();
}

// The strip is turned off, or the app quits: the window goes until start(). A late device update
// draws nothing meanwhile.
function stop() {
  active = false;
  lastKey = '';
  if (win && !win.isDestroyed()) win.destroy();
  win = null;
}

function destroy() {
  stop();
}

const current = () => items;

module.exports = { taskbarRect, start, stop, destroy, update, current, setContentSize, place };
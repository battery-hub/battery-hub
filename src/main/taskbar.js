const { spawn } = require('child_process');
const fs = require('fs');
const path = require('path');
const readline = require('readline');
const { imageFile } = require('./tray');
const { TRAY_KINDS, deviceIconName } = require('../renderer/icons');

// Battery Hub on the taskbar itself, just left of the notification area, the way TrafficMonitor puts
// its speed readout there: one chip per device, its tray picture and battery level.
//
// taskbar-strip.exe (src/main/batteries/TaskbarStrip.cs) draws the chips in a window of its own that
// it makes a child of the taskbar. That is the only way onto the taskbar: on Windows 11 the taskbar
// stays above every other window, so an overlay is hidden behind it, and an Electron window doesn't
// draw once it is inside Explorer's window. The helper keeps the strip placed (right next to the
// tray, or left of another program's readout there such as TrafficMonitor's) and follows the
// taskbar's theme; this module only tells it what to show. Without the exe (not on Windows, or it
// couldn't be built) there is no strip; the tray icons are unaffected.

const PROGRAM = path.join(__dirname, 'taskbar-strip.exe');
const ASSETS = path.join(__dirname, '..', '..', 'assets');
const RESTART_MS = 3000;
const MAX_FAILS = 5;       // in a row, without it once getting onto the taskbar
const EXPLORER_GONE = 3;   // the helper's exit code when Explorer restarted and took the strip with it

let child = null;
let active = false;
let items = [];
let fails = 0;
let log = () => {};
let onClick = () => {};
let translate = (t) => t;
let style = null; // the look chosen in Settings, as the helper's style line
const timers = []; // the Explorer-restart pollers, so stop() can end them

const available = () => process.platform === 'win32' && fs.existsSync(PROGRAM);

// A device's chip: its tray picture (type and level), the text beside it and how it is toned, as
// the flyout's rows are.
function chipOf(d, tr = (t) => t) {
  const off = !!d.offline || d.capacity == null;
  const kind = deviceIconName({ product: d.product, driverId: d.driverId, customIcon: d.customIcon, deviceType: d.deviceType });
  const file = imageFile(d.capacity, !!d.charging && !off, off, TRAY_KINDS.includes(kind) ? kind : null);
  const text = d.capacity != null ? `${d.capacity}%` : tr('Off');
  const tone = off ? 'off' : d.charging ? 'charging' : d.capacity <= 10 ? 'bad' : d.capacity <= 20 ? 'warn' : 'ok';
  // Tabs and line breaks would break the line format: names are shown, never parsed.
  const name = String(d.name || 'Device').replace(/[\t\r\n]+/g, ' ');
  return { file, text, tone, name };
}

// The look chosen in Settings, as the helper's style line (see TaskbarStrip.cs). The lines are fixed
// in number, so a hand-edited settings file can't send the helper something it misreads.
function styleLine(settings = {}) {
  const size = settings.taskbarTextSize === 'small' || settings.taskbarTextSize === 'large' ? settings.taskbarTextSize : 'medium';
  const flag = (v) => (v ? '1' : '0');
  const where = settings.taskbarPosition === 'left' ? 'left' : 'tray';
  return `style ${size} ${flag(settings.taskbarPill)} ${flag(settings.taskbarShowIcon)} ${flag(settings.taskbarColorLevels)} ${where}`;
}

// The lines that tell the helper what to show (its stdin format, see TaskbarStrip.cs).
function itemLines(list, tr) {
  return ['items', ...list.map((d) => {
    const c = chipOf(d, tr);
    return ['dev', c.file, c.text, c.tone, c.name].join('\t');
  }), 'end'];
}

function send(lines) {
  if (!child) return;
  try { child.stdin.write(`${lines.join('\n')}\n`); } catch (_) {}
}

function startHelper() {
  if (child || !active || !available()) return;
  try {
    child = spawn(PROGRAM, ['--parent', String(process.pid)], { windowsHide: true, stdio: ['pipe', 'pipe', 'ignore'] });
  } catch (e) {
    child = null;
    log('ERROR', `taskbar strip failed to start: ${e && e.message}`);
    return;
  }
  const self = child;
  self.stdin.on('error', () => {}); // a helper that died mid-write is handled on 'exit'
  readline.createInterface({ input: self.stdout }).on('line', (line) => {
    if (line === 'click') onClick();
    else if (line.startsWith('placed ')) fails = 0;
  });
  const ended = (code) => {
    if (child !== self) return;
    child = null;
    if (!active) return;
    // Explorer restarting takes the strip with it: come back as soon as the new taskbar is there,
    // however long that takes. Anything else is a fault: try again a few times, then leave the tray
    // icons to it.
    if (code !== EXPLORER_GONE && ++fails > MAX_FAILS) {
      log('ERROR', `taskbar strip keeps stopping (exit ${code}), it is off until the app restarts`);
      return;
    }
    const again = () => { if (active && !child) startHelper(); };
    if (code === EXPLORER_GONE) {
      const t = setInterval(again, RESTART_MS);
      t.unref?.();
      timers.push(t);
    } else setTimeout(again, RESTART_MS);
  };
  self.on('error', () => ended(null));
  self.on('exit', ended);
  send([`root ${ASSETS}`, ...(style ? [style] : []), ...itemLines(items, translate)]);
}

// devices come in the cards' order (tray.list()), most urgent first or the user's own.
function update(devices) {
  items = [...devices];
  send(itemLines(items, translate));
}

// A change of look in Settings: the strip is drawn again at once.
function setStyle(settings) {
  style = styleLine(settings);
  send([style]);
}

// The strip is on (at start, or turned on in Settings). opts: { log, onClick, tr, settings }.
function start(opts = {}) {
  if (opts.settings) style = styleLine(opts.settings);
  if (opts.log) log = opts.log;
  if (opts.onClick) onClick = opts.onClick;
  if (opts.tr) translate = opts.tr;
  active = true;
  fails = 0;
  if (!available()) {
    log('INFO', 'taskbar strip: taskbar-strip.exe not found, the strip is not shown');
    return;
  }
  startHelper();
}

// The strip is turned off, or the app quits: the helper takes its window off the taskbar as it ends.
function stop() {
  active = false;
  for (const t of timers) clearInterval(t);
  timers.length = 0;
  if (!child) return;
  const old = child;
  child = null;
  try { old.stdin.end('quit\n'); } catch (_) {}
  const kill = setTimeout(() => { try { old.kill(); } catch (_) {} }, 1500);
  kill.unref?.();
}

const destroy = stop;
const current = () => items;

module.exports = { start, stop, destroy, update, current, setStyle, chipOf, itemLines, styleLine };

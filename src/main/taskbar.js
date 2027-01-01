// Battery levels on the taskbar itself, next to the tray. A separate small program draws them as a child
// window of the taskbar (src/taskbar, built by scripts/build-taskbar.js). It gets one JSON line per
// update on stdin and answers clicks with "open" or "quit" on stdout.
const { spawn } = require('child_process');
const fs = require('fs');
const path = require('path');
const readline = require('readline');
const { hold, HOLD_MS } = require('./taskbar-items');
const { tr } = require('./lang');

const EXE = path.join(__dirname, '..', '..', 'assets', 'taskbar', 'TaskbarStrip.exe');
const MAX_RESTARTS = 3;

let handlers = { open: () => {}, quit: () => {}, log: () => {} };
let threshold = () => 20;
let enabled = false;
let child = null;
let devices = [];
let shown = [];
let restarts = 0;
let expiry = null;

function setHandlers(next, getThreshold) {
  handlers = next;
  threshold = getThreshold;
}

function send() {
  shown = hold(shown, devices, { threshold: threshold(), tr });
  clearTimeout(expiry);
  // A held device has to leave even if no reading arrives in the meantime.
  expiry = setTimeout(send, HOLD_MS + 1000);
  expiry.unref?.();
  if (!child) return;
  const line = JSON.stringify({ items: shown, open: tr('Open Battery Hub'), quit: tr('Quit Battery Hub') });
  child.stdin.write(`${line}\n`);
}

function start() {
  if (child || process.platform !== 'win32' || !fs.existsSync(EXE)) return;
  const proc = spawn(EXE, [], { stdio: ['pipe', 'pipe', 'ignore'], windowsHide: false });
  child = proc;
  proc.stdin.on('error', () => {}); // it closed while we were writing; 'exit' follows
  proc.on('error', (e) => handlers.log('ERROR', `taskbar strip failed to start: ${e.message}`));
  readline.createInterface({ input: proc.stdout }).on('line', (text) => {
    if (text === 'open') handlers.open();
    if (text === 'quit') handlers.quit();
  });
  proc.on('exit', (code) => {
    if (child !== proc) return; // stopped on purpose
    child = null;
    handlers.log('ERROR', `taskbar strip exited with code ${code}`);
    if (enabled && restarts++ < MAX_RESTARTS) setTimeout(() => { if (enabled) start(); }, 2000).unref?.();
  });
  send();
}

// Closing stdin lets the window slide out and exit.
function stop() {
  clearTimeout(expiry);
  if (!child) return;
  const proc = child;
  child = null;
  proc.stdin.end();
}

function setEnabled(on) {
  enabled = !!on;
  restarts = 0;
  if (enabled) start(); else stop();
}

// The tray's device list, whenever it changes.
function update(list) {
  devices = list;
  send();
}

module.exports = { setHandlers, setEnabled, update, refresh: send, stop };

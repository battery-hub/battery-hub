// Main-process proxy to the isolated node-hid worker (see hid-worker.js).
// All HID enumeration / battery reads / capture go through here. If the worker process
// dies (e.g. a native heap crash inside node-hid), the main app stays alive: pending calls
// reject, and the next call transparently respawns the worker.
const { utilityProcess } = require('electron');
const path = require('path');

const WORKER = path.join(__dirname, 'hid-worker.js');
const WORKER_EXITED = 'hid worker exited';
const SLOW_DRIVERS = new Set(['compx', 'beken', 'audeze', 'rapoo', 'barracuda-x', 'logitech-g435', 'atk-serial', 'kraken-serial', 'inzone-serial']);

let child = null;
let seq = 0;
const pending = new Map(); // requestId -> { resolve, reject, timer }

// Rejects the calls posted to proc (all calls when proc is not given).
function rejectAll(reason, proc = null) {
  for (const [id, p] of pending) {
    if (proc && p.proc !== proc) continue;
    clearTimeout(p.timer);
    p.reject(new Error(reason));
    pending.delete(id);
  }
}

// node-hid runs every async call (listing, open, read, feature reports) on libuv's thread pool, 4
// threads by default. A device that doesn't answer can hold a thread inside Windows for seconds, and
// a few of them at once left the device list waiting behind them until it timed out (issues #355,
// #533). More threads keep a free one for the list.
const THREAD_POOL = '16';

function spawn() {
  const proc = utilityProcess.fork(WORKER, [], { stdio: 'ignore', env: { ...process.env, UV_THREADPOOL_SIZE: THREAD_POOL } });
  child = proc;
  setReceiver(receiver, proc);
  proc.on('message', (msg) => {
    if (msg.controller) return noteController(proc, msg.controller);
    const p = pending.get(msg.id);
    if (!p) return;
    if (msg.progress) {
      if (p.onProgress) p.onProgress(msg.progress);
      return;
    }
    pending.delete(msg.id);
    clearTimeout(p.timer);
    if (p.key) answered(p.key);
    if (msg.ok) p.resolve(msg.result);
    else p.reject(new Error(msg.error));
  });
  // A crash or clean exit lands here; drop the handle so the next call respawns. The calls that
  // were posted to this worker fail at once (they would otherwise wait out their whole timeout,
  // which is how a scan's recycle made the device reader look broken, issue #304); the calls on
  // a worker that has already replaced it are left alone.
  proc.on('exit', () => {
    if (child === proc) child = null;
    rejectAll(WORKER_EXITED, proc);
    letGoFor(proc);
  });
}

// The worker is killed after a scan; forget it at once so the next call starts a fresh one
// instead of posting into a process that is still shutting down.
function recycle() {
  const proc = child;
  child = null;
  if (proc) { try { proc.kill(); } catch (_) {} letGoFor(proc); }
}

// The worker follows the receiver of an 8BitDo Ultimate by itself and tells what happens to the controller
// (drivers/ultimate-24g.js). While the controller is off it holds the receiver now and then, to catch the level when
// it comes on, and a held receiver keeps the controller from Windows. A worker that ends in between can't let go
// any more, so the next one does. `receiver` is the path the receiver has while the controller is off, which a
// worker that starts while it is on can't find out.
const LET_GO_MS = 1500;
const watching = new Map(); // worker -> path of the receiver it may be holding
let receiver = null;
let onController = () => {};

function noteController(proc, event) {
  if (event.watching) watching.set(proc, event.watching);
  if (event.watching === null) watching.delete(proc);
  if (event.receiver) receiver = event.receiver;
  onController(event);
}

function setReceiver(path, proc = child) {
  receiver = path;
  if (path && proc) proc.postMessage({ cmd: 'receiver', args: [path] });
}

function letGoFor(proc) {
  const path = watching.get(proc);
  watching.delete(proc);
  if (path) call('letGo', [path], LET_GO_MS).catch(() => {});
}

// The worker says that it is over before it answers. If it does neither, there is nothing left to wait for.
const isWatching = () => watching.has(child);
async function letGo() {
  const proc = child;
  if (isWatching()) await call('letGo', [], LET_GO_MS).catch(() => watching.delete(proc));
}

// A call that never comes back inside Windows keeps its device's place in the worker's queue
// (session.js serialize), so every later read of that device times out too, until the worker is
// replaced. After STUCK_AFTER timeouts in a row on one device (or on the device list) the worker is
// replaced; a device that gets stuck again needs twice as many each time, so one broken device doesn't
// keep restarting the reader the others use. Any answer, an error too, starts the count over.
const STUCK_AFTER = 2;
const STUCK_AFTER_MAX = 64;
const stuck = new Map(); // device id or 'list' -> { timeouts, limit }

function answered(key) { stuck.delete(key); }
function timedOut(key) {
  const s = stuck.get(key) || { timeouts: 0, limit: STUCK_AFTER };
  s.timeouts += 1;
  stuck.set(key, s);
  if (s.timeouts < s.limit) return;
  // A calibration scan replaces the worker itself when it ends.
  if ([...pending.values()].some((p) => p.cmd === 'capture')) return;
  s.timeouts = 0;
  s.limit = Math.min(STUCK_AFTER_MAX, s.limit * 2);
  console.error(`device reader replaced: ${key} did not come back`);
  const proc = child;
  recycle();
  // Not left to the exit event: a process held by a stuck device can take long to end.
  if (proc) rejectAll(WORKER_EXITED, proc);
}

function call(cmd, args, timeoutMs, onProgress = null, key = null) {
  return new Promise((resolve, reject) => {
    if (!child) {
      try { spawn(); } catch (e) { return reject(e); }
    }
    const id = ++seq;
    const timer = setTimeout(() => {
      if (!pending.has(id)) return;
      pending.delete(id);
      reject(new Error(`${cmd} timed out`));
      if (key) timedOut(key);
    }, timeoutMs);
    pending.set(id, { cmd, key, resolve, reject, timer, onProgress, proc: child });
    try {
      child.postMessage({ id, cmd, args });
    } catch (e) {
      pending.delete(id);
      clearTimeout(timer);
      reject(e);
    }
  });
}

module.exports = {
  // Listing devices can take several seconds on PCs with many USB devices or a slow receiver.
  // fresh: ask Lightspeed receivers for their pairings again instead of using what they said last.
  // A worker that ends mid-list (a scan's recycle, a crash) says nothing about the devices: ask again.
  enumerate: (options) => {
    const list = () => call('enumerate', [options || {}], 20000, null, 'list');
    return list().catch((e) => {
      if (e.message === WORKER_EXITED) return list();
      throw e;
    });
  },
  // Headroom over the drivers' own internal timeouts (generic input-mode waits up to 8s). A
  // worker that dies mid-read says nothing about the device, so that gets one more try.
  // The Compx keyboard receiver's first read can try the keyboard session, its PowerShell send and
  // then the mouse frame (about 13.5 s at worst), so it gets more room. So do the drivers that listen
  // for a device's own reports (the VT3 MAX's come up to 10 s apart), sample a voltage several times,
  // or fall back to a PowerShell script.
  readBattery: (driverId, device, profile) => {
    const read = () => call('readBattery', [driverId, device, profile || null], SLOW_DRIVERS.has(driverId) ? 20000 : 12000, null, device.id);
    return read().catch((e) => {
      if (e.message === WORKER_EXITED) return read();
      throw e;
    });
  },
  identify: (driverId, device) => call('identify', [driverId, device], 4000),
  // Must exceed inspector.js CAPTURE_MS (30s scan) plus channel setup. A scan leaves handles
  // open on every channel of the device, and only ending the process releases them safely
  // (see session.js), so the worker is recycled afterwards.
  // If node-hid crashes the worker mid-scan, show what it had found up to then.
  capture: (device) => {
    let seen = [];
    return call('capture', [device], 45000, (frames) => { seen = frames; })
      .catch((e) => {
        if (e.message === WORKER_EXITED && seen.length) return seen;
        throw e;
      })
      .finally(recycle);
  },
  // Ends a running scan early; capture() then resolves with what it had seen. No worker, no scan.
  cancelCapture: () => (child ? call('cancelCapture', [], 4000) : Promise.resolve(false)),
  isWatching,
  letGo,
  setReceiver: (path) => setReceiver(path),
  onController: (fn) => { onController = fn; },
  stop: () => {
    const end = () => { if (child) { try { child.kill(); } catch (_) {} child = null; } rejectAll('hid client stopped'); };
    if (isWatching()) letGo().then(end); else end();
  },
};

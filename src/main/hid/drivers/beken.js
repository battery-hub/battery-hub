// The Xenta/Beken 2.4G receivers (1d57:fa60, fa61, fa55, fa65), the IO Nova SE on its cable
// (1d57:2015) and the Attack Shark G3 Pro on its cable (1d57:212c), used by Attack Shark, Delux,
// Inphic, IO and other mice (issues #20, #73, #88, #175, #260, #284). The battery isn't asked for:
// the receiver broadcasts it about every 2 seconds (4 s on the G3 Pro) on its own interface:
//
//   03 <model> <event 40 or 41> <state> <level>    state 01 on battery, 02 on power (fully charged on
//                                                  fa65 / 212c), 03 charging; level 0-100
//   03 <model> 01 00 00                            sent while the link blinks: not a reading
//
// The model byte differs per mouse (E5 V3 Pro, 55 X11, 4E X3 Max, 24 V6, 47 IO Nova SE, 0E G3 Pro,
// 10 X6 / R1 ...); unknown model bytes are still accepted. The V6 and the Delux M900 Pro send event
// 41. The X6 / R1 (model 10) counts its level in tens (03 10 40 01 09 is 90 %), and the ARDOR GAMING
// Fury V2 (model 00) sends a quarter tier in the state byte instead (13, 33, 73, F3 or with 7 low:
// 25, 50, 75, 100 %). Right after the link comes up a mouse may send one wrong 03 .. 40 01 64, so a
// lone 100 % frame is not taken (except on G3 Pro 0E, which broadcasts only once every 4 s on
// battery and was verified sending real 03 0e 40 01 64 frames).
// From Attack Shark Battery KDE (gitlab.com/gabriel17166/Attack-Shark-Battery-KDE, sharktray/mouse.py)
// and the model table and frames gathered by TaskbarVitals and Wireless-Device-Battery-Monitor
// (attackshark.rs, from captures on several of these mice).
//
// When the vendor's own app holds the collection without sharing write access, hidapi gets a handle
// that can't read ("could not read data from device", issue #284); the frames are then read through a
// small script that opens the collection read-only.
const { execFile } = require('child_process');
const path = require('path');
const session = require('../session');

const VENDOR = 0x1d57;
const RECEIVER = 0xfa60;
const RECEIVER_R1 = 0xfa61; // the X6 / X3 / R1 on its cable (issue #304; Attack Shark's own web driver lists it as the cable)
const RECEIVER_8K = 0xfa65;
// Attack Shark mice on their cable, from the maker's web driver (inputdrv.com product table) and Windows program: the
// same frame. 2125 and 2126 were read on hardware by other projects, the rest are not confirmed.
const CABLES = new Set([0x2126, 0x2125, 0x22d7, 0x2158, 0x2414, 0x2120, 0x22d9, 0x2124, 0x22d6, 0x2111, 0x201c, 0x2155, 0x2298, 0x2224, 0x22d8, 0x22da,
  0x2416, 0x22dd, 0x22a9, 0x22a6, 0x211d, 0x211f, 0x2121, 0x215a, 0x2299, 0x2297, 0x2122, 0x22db, 0x222c, 0x2412, 0x2055, 0x201b]);
const PRODUCTS = new Set([RECEIVER, RECEIVER_R1, 0xfa55, RECEIVER_8K, 0x2015, 0x212c, ...CABLES]);
const LISTEN_MS = 5000; // 4 s interval on G3 Pro, ~2 s on others; two equal ones confirm a reading
const READ_SLICE_MS = 100;
const QUEUED_MAX_AGE_MS = 2 * 60 * 1000;
const lastReadAt = new Map();
const G3_PRO_MODEL = 0x0e;
const X3_MAX_MODEL = 0x4e;
const TENS_MODELS = new Set([0x10, 0x4d, 0x85]); // R1, X3 and X6 send tenths (shark-deck, from the maker's software)
const FURY_MODEL = 0x00;
const FURY_TIERS = new Set([0x13, 0x33, 0x73, 0xf3, 0x17, 0x37, 0x77, 0xf7]);
const SCRIPT = path.join(__dirname, '..', 'listen-input.ps1');
// The broadcast comes on the receiver's own interface, not on its mouse, keyboard or media keys.
const isVendorChannel = (c) => c.usagePage !== 0x01 && c.usagePage !== 0x0c;

function matches(logicalDevice) {
  return logicalDevice.vendorId === VENDOR && PRODUCTS.has(logicalDevice.productId) && logicalDevice.channels.some(isVendorChannel);
}

function parseFrame(f, productId = RECEIVER) {
  if (!f || f.length < 5 || f[0] !== 0x03) return null;
  if (f[1] === FURY_MODEL && f[2] === 0x40 && FURY_TIERS.has(f[3])) {
    return { capacity: { 0x1: 25, 0x3: 50, 0x7: 75 }[f[3] >> 4] || 100, charging: false };
  }
  if ((f[2] !== 0x40 && f[2] !== 0x41) || f[4] > 100) return null;
  let level = f[4];
  if ((productId === RECEIVER || productId === RECEIVER_R1 || productId === 0x2055 || productId === 0x201b) && TENS_MODELS.has(f[1]) && level <= 10) level *= 10;
  if (productId === RECEIVER_8K && f[3] === 0x02) return { capacity: 100, charging: false };
  if (level < 1) return null;
  // on the X3 Max 02 is its cable (HaloBattery #228); other models use that value for something else
  return { capacity: level, charging: f[3] === 0x03 || (f[1] === X3_MAX_MODEL && f[3] === 0x02) };
}

// The reading from one listen's frames: the first one confirmed by an equal frame right after it, else
// the last one, unless that is the lone 100 % a mouse may send as its link comes up.
function pick(frames, { allowLoneFull = false } = {}) {
  for (let i = 1; i < frames.length; i++) {
    if (frames[i].capacity === frames[i - 1].capacity && frames[i].charging === frames[i - 1].charging) return frames[i];
  }
  const last = frames[frames.length - 1];
  if (!last || (!allowLoneFull && frames.length === 1 && last.capacity === 100 && !last.charging)) return null;
  return last;
}

async function listen(channel, productId) {
  const dev = await session.acquire(channel.path);
  const queued = (await session.readQueued(channel.path, dev)).map((f) => parseFrame(f, productId)).filter(Boolean);
  const prev = lastReadAt.get(channel.path);
  const stale = prev !== undefined && Date.now() - prev > QUEUED_MAX_AGE_MS;
  lastReadAt.set(channel.path, Date.now());
  if (queued.length && !stale) return queued[queued.length - 1]; // frames from between polls: the mouse is up
  const frames = [];
  const deadline = Date.now() + LISTEN_MS;
  while (Date.now() < deadline) {
    const raw = await session.read(channel.path, dev, READ_SLICE_MS);
    const reading = parseFrame(raw, productId);
    if (!reading) continue;
    if (raw[1] === G3_PRO_MODEL) return reading; // 4 s push interval on battery: accept the first valid frame
    frames.push(reading);
    const confirmed = pick(frames);
    if (confirmed && frames.length > 1) return confirmed;
  }
  return pick(frames);
}

function listenReadOnly(channel, productId) {
  return new Promise((resolve) => {
    execFile('powershell.exe', ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', SCRIPT, channel.path, String(LISTEN_MS)],
      { windowsHide: true, timeout: LISTEN_MS + 4000 }, (err, stdout) => {
        const parsed = String(stdout || '').split(/\r?\n/).filter(Boolean)
          .map((l) => Array.from(Buffer.from(l.trim(), 'hex')))
          .map((raw) => ({ raw, reading: parseFrame(raw, productId) }))
          .filter((x) => x.reading);
        const allowLoneFull = parsed.some((x) => x.raw[1] === G3_PRO_MODEL);
        resolve(pick(parsed.map((x) => x.reading), { allowLoneFull }));
      });
  });
}

async function readBattery(logicalDevice) {
  let lastError = null;
  // Status broadcasts ride page 0x000A; page 0x000B is feature-only (in=0), so skip it when 0x000A exists.
  const statusChannels = logicalDevice.channels.filter((c) => c.usagePage === 0x0a);
  const channels = statusChannels.length ? statusChannels : logicalDevice.channels.filter(isVendorChannel);
  for (const channel of channels) {
    let err = null;
    try {
      const reading = await listen(channel, logicalDevice.productId);
      if (reading) return reading;
    } catch (e) {
      err = e;
      // Re-plugging into the same USB port leaves a dead cached handle; retry once with a fresh open.
      if (/could not read/i.test(e.message)) {
        try {
          const reading = await listen(channel, logicalDevice.productId);
          if (reading) return reading;
          err = null;
        } catch (retryErr) {
          err = retryErr;
        }
      }
    }
    if (err) {
      lastError = err;
      if (/could not read|cannot open/i.test(err.message)) {
        const reading = await listenReadOnly(channel, logicalDevice.productId);
        if (reading) return reading;
      }
    }
  }
  if (lastError && !/timeout|could not read|cannot open/i.test(lastError.message)) throw lastError;
  throw new Error('mouse is not answering');
}

module.exports = { id: 'beken', matches, readBattery, parseFrame, pick, CABLES };

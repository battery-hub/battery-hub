// One Logitech Lightspeed receiver can hold several devices (a keyboard and a mouse). The receiver is
// one USB device, so the catalog sees it once; here it is split into one logical device per paired
// device, so each gets its own card. The receiver itself answers for its pairings (HID++ 1.0 register
// 0xB5) even while the devices sleep.
//
// A child's id is the receiver's id plus the device's wireless PID, never the slot, so a device that
// is paired again into another slot keeps its card.
const session = require('../session');

const LOGITECH = 0x046d;
// c548 is the Bolt receiver (issue #569: MX Keys S and MX Master 3S on one Bolt showed as one card). Bolt
// keeps its pairings at other 0xB5 sub-addresses (Solaar, BoltReceiver): 0x50+slot <sub> <kind in the low
// nibble> <wpid lo> <wpid hi> <serial ..>, and the name at 0x60+slot, asked with 01: <sub> 01 <length>
// <ASCII...>. That answer has room for 13 characters; a longer name goes on in the answer to 02:
// <sub> 02 <ASCII...>. On hardware (two devices on one Bolt, #569; an MX Anywhere 3S, wpid b037:
// 61 01 0e "MX Anywhere 3", then 61 02 "S").
const BOLT = 0xc548;
const RECEIVER_PIDS = [0xc547, BOLT]; // receivers split into one card per paired device
// Lightspeed receivers that hold one device (Linux's hid-logitech-dj lists c539 and c53f as its
// gaming receivers). They aren't split: the receiver's card is that one device, so it can ask the
// device which unit it is (see hidpp.identify), and its cable card joins it (issue #243, G903).
const SINGLE_RECEIVER_PIDS = [0xc539, 0xc53f, 0xc543]; // c543: the G PRO 2 LIGHTSPEED's receiver (Linux hid-logitech-dj, #489)
const isSingleReceiver = (device) => device.vendorId === LOGITECH && SINGLE_RECEIVER_PIDS.includes(device.productId);
const { LOGITECH_KINDS: KINDS, LOGITECH_DEVICE } = require('../names'); // until the receiver gives the name
const DEVICE_TYPES = { 1: 'keyboard', 2: 'mouse' }; // for the icon: a short name like "G913 TKL" can't tell

const hasChannel = (device, usage) => device.channels.some((c) => c.usagePage === 0xff00 && c.usage === usage);

function isTarget(device) {
  return device.vendorId === LOGITECH && RECEIVER_PIDS.includes(device.productId)
    && hasChannel(device, 0x01) && hasChannel(device, 0x02);
}

// The c547 reports no USB serial number (Solaar shows HID_UNIQ empty), so catalog.js puts two of them
// under one id (issue #487: a G515 on its own receiver next to a PRO X's) and only the first was asked.
// Windows names each collection ...&MI_02&Col01#8&<hash>&0&0000#{guid}; the collections of one
// receiver's HID++ interface share 8&<hash>&0. Only a device holding more than one HID++ long channel is
// split this way, each part keeping only its own receiver's collections; one receiver stays as it was.
const WINDOWS_COLLECTION = /&col[0-9a-f]+#([^#]+)&[0-9a-f]{4}#/i;
const interfaceOf = (path) => { const m = WINDOWS_COLLECTION.exec(String(path)); return m ? m[1].toLowerCase() : ''; };

function receiversOf(device) {
  const longs = device.channels.filter((c) => c.usagePage === 0xff00 && c.usage === 0x02);
  if (longs.length < 2) return [{ receiver: device, key: device.id }];
  const groups = new Map();
  for (const c of device.channels) {
    const k = interfaceOf(c.path);
    if (!groups.has(k)) groups.set(k, []);
    groups.get(k).push(c);
  }
  const parts = [...groups.entries()]
    .map(([k, channels]) => ({ receiver: { ...device, channels }, key: `${device.id}|${k}` }))
    .filter(({ receiver }) => isTarget(receiver));
  return parts.length ? parts : [{ receiver: device, key: device.id }];
}

// Pairing info (0xB5 0x20+n): <sub> <?> <?> <wpid hi> <wpid lo> <?> <?> <kind>
function parsePairing(params) {
  const wpid = (params[3] << 8) | params[4];
  if (!wpid) return null;
  return { wpid, kind: params[7] };
}

function parseBoltPairing(params) {
  if (params.length < 4) return null;
  const wpid = (params[3] << 8) | params[2];
  if (!wpid) return null;
  return { wpid, kind: params[1] & 0x0f };
}

// params: the answer to 01; more: the answer to 02, for a name longer than the first answer holds.
function parseBoltName(params, more = null) {
  const length = params[2] || 0;
  if (!length) return null;
  let bytes = Array.from(params.slice(3, 3 + length));
  if (bytes.length < length && more) bytes = bytes.concat(Array.from(more.slice(2, 2 + length - bytes.length)));
  if (bytes.length < length) return null;
  return String.fromCharCode(...bytes).replace(/\0+$/, '') || null;
}
const boltNameGoesOn = (params) => (params[2] || 0) > params.length - 3;

async function readBoltName(ask, slot) {
  const first = await ask(0x60 + slot, 0x01);
  if (!boltNameGoesOn(first)) return parseBoltName(first);
  return parseBoltName(first, await ask(0x60 + slot, 0x02));
}

// Device name (0xB5 0x40+n): <sub> <length> <ASCII...>
function parseName(params) {
  const length = params[1];
  if (!length || params.length < 2 + length) return null;
  return String.fromCharCode(...params.slice(2, 2 + length));
}

const wpidHex = (wpid) => wpid.toString(16).padStart(4, '0');

function childOf(parent, { slot, wpid, kind, name }) {
  const { expanded, ...base } = parent;
  const child = {
    ...base,
    id: `${parent.id}:${wpidHex(wpid)}`,
    product: name || KINDS[kind] || LOGITECH_DEVICE,
    receiver: { slot, wpid, kind },
  };
  if (DEVICE_TYPES[kind]) child.deviceType = DEVICE_TYPES[kind];
  return child;
}

// One exchange at a time per receiver: a listing and a battery read on the same receiver would
// each throw away the other's replies.
const locks = new Map(); // key -> tail of the chain
function serialize(key, fn) {
  const run = (locks.get(key) || Promise.resolve()).then(fn, fn);
  const tail = run.catch(() => {});
  locks.set(key, tail);
  tail.then(() => { if (locks.get(key) === tail) locks.delete(key); });
  return run;
}

const SLOTS = [1, 2, 3, 4, 5, 6];
const PAIRING = 0x20;
const NAME = 0x40;
const REGISTER_ERROR = /^register error/;
const TIMEOUT = /^timeout/;

// ask(sub) -> params of register 0xB5 at that sub-address. "answered" says the receiver replied for
// at least one slot. A slot that only timed out is listed in timedOut: it is most likely empty, but
// a reply can also be lost (G HUB talks to the same receiver), so what it held before is kept. Any
// other failure means the receiver could not be reached, and the whole scan counts as unanswered.
// The registers of one kind of receiver: where its pairings and names sit and how to read them.
const UNIFYING_LAYOUT = { pairing: (slot) => [PAIRING + slot - 1], parsePairing, readName: async (ask, slot) => parseName(await ask(NAME + slot - 1)) };
const BOLT_LAYOUT = { pairing: (slot) => [0x50 + slot], parsePairing: parseBoltPairing, readName: readBoltName };
const layoutOf = (device) => (device.productId === BOLT ? BOLT_LAYOUT : UNIFYING_LAYOUT);

async function scanReceiver(ask, layout = UNIFYING_LAYOUT) {
  let answered = false;
  const devices = [];
  const timedOut = [];
  for (const slot of SLOTS) {
    let pairing;
    try {
      pairing = layout.parsePairing(await ask(...layout.pairing(slot)));
      answered = true;
    } catch (e) {
      if (REGISTER_ERROR.test(e.message)) answered = true;
      else if (TIMEOUT.test(e.message)) timedOut.push(slot);
      else return { answered: false, devices: [], timedOut: [] };
      continue;
    }
    if (!pairing) continue;
    let name = null;
    try { name = await layout.readName(ask, slot); } catch (_) {}
    devices.push({ slot, ...pairing, name });
  }
  return { answered, devices, timedOut };
}

const cache = new Map(); // receiver id (| interface when split) -> devices found on it, while it stays plugged in

// HID++ 1.0 long register read of 0xB5: sent as a short report, answered as a long one. The
// receiver's error answer is short, and Windows hands short and long reports to separate
// collections, so both are read.
const SHORT = 0x10;
const LONG = 0x11;
const RECEIVER_INDEX = 0xff;
const GET_LONG_REGISTER = 0x83;
const PAIRING_REGISTER = 0xb5;
const ERROR = 0x8f;
const REPLY_MS = 400;
const READ_SLICE_MS = 50;

const request = (sub, p1 = 0x00) => [SHORT, RECEIVER_INDEX, GET_LONG_REGISTER, PAIRING_REGISTER, sub, p1, 0x00];

// The params of the receiver's answer to this sub-address; throws on its error answer.
function replyTo(frame, sub) {
  if (frame.length < 6 || frame[1] !== RECEIVER_INDEX) return null;
  if (frame[0] === SHORT && frame[2] === ERROR && frame[3] === GET_LONG_REGISTER && frame[4] === PAIRING_REGISTER) {
    throw new Error(`register error ${frame[5]}`);
  }
  if (frame[0] !== LONG || frame[2] !== GET_LONG_REGISTER || frame[3] !== PAIRING_REGISTER || frame[4] !== sub) return null;
  return frame.slice(4);
}

const channelOf = (device, usage) => device.channels.find((c) => c.usagePage === 0xff00 && c.usage === usage);

function realAsk(parent) {
  const short = channelOf(parent, 0x01);
  const long = channelOf(parent, 0x02);
  return async (sub, p1 = 0x00) => {
    const ends = [[short.path, await session.acquire(short.path)], [long.path, await session.acquire(long.path)]];
    for (const [path, dev] of ends) await session.readQueued(path, dev); // a late reply to an old request is stale
    await session.write(short.path, ends[0][1], request(sub, p1));
    const deadline = Date.now() + REPLY_MS;
    while (Date.now() < deadline) {
      for (const [path, dev] of ends) {
        const frame = await session.read(path, dev, READ_SLICE_MS);
        if (!frame.length) continue;
        const params = replyTo(frame, sub);
        if (params) return params;
      }
    }
    throw new Error('timeout waiting for register reply');
  };
}

async function expandReceivers(devices, { fresh = false, ask = realAsk } = {}) {
  const present = new Set(devices.filter(isTarget).flatMap((d) => receiversOf(d).map((r) => r.key)));
  for (const key of cache.keys()) {
    if (!present.has(key)) cache.delete(key);
  }
  const out = [];
  for (const device of devices) {
    if (!isTarget(device)) { out.push(device); continue; }
    const children = [];
    for (const { receiver, key } of receiversOf(device)) {
      if (fresh || !cache.has(key)) {
        const scan = await serialize(channelOf(receiver, 0x02).path, () => scanReceiver(ask(receiver), layoutOf(receiver))).catch(() => ({ answered: false }));
        if (scan.answered) {
          const kept = (cache.get(key) || [])
            .filter((d) => scan.timedOut.includes(d.slot) && !scan.devices.some((f) => f.wpid === d.wpid));
          const found = [...scan.devices, ...kept].sort((a, b) => a.slot - b.slot);
          if (found.length) cache.set(key, found);
          else cache.delete(key);
        }
      }
      for (const f of cache.get(key) || []) {
        const child = childOf(receiver, f); // receiver.id is the device's id: child ids don't change
        if (!children.some((c) => c.id === child.id)) children.push(child); // the same model on two receivers: the first wins
      }
    }
    if (!children.length) { out.push(device); continue; }
    out.push({ ...device, expanded: true }, ...children);
  }
  return out;
}

function _reset() {
  cache.clear();
  locks.clear();
}

module.exports = {
  RECEIVER_PIDS, SINGLE_RECEIVER_PIDS, isSingleReceiver, isTarget, parsePairing, parseName, parseBoltPairing, parseBoltName, childOf, receiversOf, serialize, scanReceiver, expandReceivers, request, replyTo, _reset,
};

// RAWM mice on the RAWM Receiver (Nordic, 1915:232a, issue #522), read the way RAWM's own Hub Web 2.0
// does it (rawmtech.com/hub.html -> hub.miracletek.net/hub/js/library.min.js, v=202606012357, read
// 2026-12-17; its device list names 1915:232a "USB Receiver", soc NORDIC).
//
// The hub opens the vendor collection FF00:0001 and writes report 0 with 64 bytes. A packet to the
// receiver is 80|n + n bytes; one to the paired mouse (client channel 0) is C0, 80|n + n bytes. Its
// first message to each is a QUERY frame without the CRC wrapper: 01 0D 03 00 00 + Unix seconds in
// 8 bytes, little endian (byte 0 = command | length bits 8-11, byte 1 = length of the whole frame).
// It asks the receiver first and the mouse after the receiver's answer.
//
// What comes back: a report that starts with C0|channel belongs to that client channel (the byte is
// dropped), any other to the receiver. Then 40|n announces a buffer size, anything else carries n
// bytes of a stream. In the stream every frame follows FF FF FF FF. Frame 02 (QUERY_RESULT) holds a
// JSON text over several reports: "battery" is the level in percent, "chr" 1 charging. Frame 0B 17
// (NOTIFY, mouse battery) carries <percent> <charging> and comes on its own. A mouse that sends
// nothing within the hub's 3 s alive time is off. Not confirmed on hardware yet.
const session = require('../session');

const VENDOR = 0x1915;
// 3.0: RAWM's 8K receivers (library.min.js device list; 232b and 2346 read on hardware by three projects, #598) and
// its mice on their own cable (234a and 2334 on hardware), which answer without the channel byte.
const RECEIVERS = new Set([0x232a, 0x232b, 0x2335, 0x2346, 0x234b]);
const CABLES = new Set([0x2328, 0x2329, 0x232c, 0x232d, 0x232e, 0x232f, 0x2330, 0x2331, 0x2332, 0x2334, 0x2336, 0x2337, 0x2338, 0x2339, 0x234a]);
const REPORT_LENGTH = 64;
const RECEIVER_CHANNEL = 0xff;
const MOUSE_CHANNEL = 0;
const QUERY = 0x01;
const QUERY_RESULT = 0x02;
const NOTIFY = 0x0b;
const NOTIFY_MOUSE_BATTERY = 0x17;
const OS_PC = 0x03;
const MAGIC = [0xff, 0xff, 0xff, 0xff];
const RECEIVER_MS = 1500;
const ALIVE_MS = 3000;
// The device sends only while the PC keeps writing, so the hub's keep-alive goes out until the answer is whole
// (krisgfx9 docs/rawm.md).
const PING = [0x0e, 0x04, 0x00, 0x00];
const PING_EVERY_MS = 80;

const channelOf = (d) => d.channels.find((c) => c.usagePage === 0xff00 && c.usage === 0x01);

function matches(d) {
  return d.vendorId === VENDOR && (RECEIVERS.has(d.productId) || CABLES.has(d.productId)) && !!channelOf(d);
}

function queryFrame(seconds) {
  const time = [];
  let t = BigInt(Math.max(0, Math.floor(seconds)));
  for (let i = 0; i < 8; i++) { time.push(Number(t & 0xffn)); t >>= 8n; }
  const frame = [QUERY, 0, OS_PC, 0x00, 0x00, ...time];
  frame[0] |= (frame.length >> 4) & 0xf0;
  frame[1] = frame.length & 0xff;
  return frame;
}

// The bytes written: report id 0, then the packet, zero-padded to 64.
function packet(channel, frame) {
  const bytes = [0x80 | frame.length, ...frame];
  const body = channel === RECEIVER_CHANNEL ? bytes : [0xc0 | channel, ...bytes];
  return [0x00, ...body, ...new Array(REPORT_LENGTH - body.length).fill(0)];
}

// Collects each channel's stream from the input reports and hands out whole frames.
function createReader() {
  const streams = new Map();
  return {
    // Returns the frames this report completes, as { channel, command, payload }.
    feed(report) {
      if (!report || !report.length) return [];
      let b = report;
      let channel = RECEIVER_CHANNEL;
      if ((b[0] & 0xc0) === 0xc0) { channel = b[0] & 0x3f; b = b.slice(1); }
      if (!b.length || (b[0] & 0xc0) === 0x40) return [];
      const n = b[0] & 0x3f;
      const stream = (streams.get(channel) || []).concat(b.slice(1, 1 + n));
      const frames = [];
      let rest = stream;
      for (;;) {
        const at = indexOfMagic(rest);
        if (at < 0) { rest = rest.slice(Math.max(0, rest.length - 3)); break; }
        const start = at + MAGIC.length;
        if (rest.length < start + 2) { rest = rest.slice(at); break; }
        const length = ((rest[start] & 0xf0) << 4) | rest[start + 1];
        if (length < 2) { rest = rest.slice(start); continue; }
        if (rest.length < start + length) { rest = rest.slice(at); break; }
        frames.push({ channel, command: rest[start] & 0x0f, payload: rest.slice(start + 2, start + length) });
        rest = rest.slice(start + length);
      }
      streams.set(channel, rest);
      return frames;
    },
  };
}

function indexOfMagic(bytes) {
  for (let i = 0; i + MAGIC.length <= bytes.length; i++) {
    if (MAGIC.every((m, k) => bytes[i + k] === m)) return i;
  }
  return -1;
}

const textOf = (payload) => {
  const end = payload.indexOf(0);
  return String.fromCharCode(...(end < 0 ? payload : payload.slice(0, end)));
};

// A mouse reading from a frame, or null.
function readingOf(frame) {
  if (frame.command === NOTIFY && frame.payload[0] === NOTIFY_MOUSE_BATTERY && frame.payload.length >= 3) {
    const level = frame.payload[1];
    return level >= 1 && level <= 100 ? { capacity: level, charging: frame.payload[2] === 1 } : null;
  }
  if (frame.command !== QUERY_RESULT) return null;
  const text = textOf(frame.payload);
  const battery = /"battery"\s*:\s*(\d+)/.exec(text);
  if (!battery) return null;
  const level = Number(battery[1]);
  if (level < 1 || level > 100) return null;
  const chr = /"chr"\s*:\s*(\d+)/.exec(text);
  return { capacity: level, charging: !!chr && Number(chr[1]) === 1 };
}

async function waitFor(path, dev, reader, ms, channel, pick) {
  const deadline = Date.now() + ms;
  let nextPing = Date.now() + PING_EVERY_MS;
  while (Date.now() < deadline) {
    if (Date.now() >= nextPing) {
      await session.write(path, dev, packet(channel, PING));
      nextPing = Date.now() + PING_EVERY_MS;
    }
    for (const frame of reader.feed(await session.read(path, dev, PING_EVERY_MS))) {
      const result = pick(frame);
      if (result) return result;
    }
  }
  return null;
}

async function readBattery(d, { now = () => Date.now() / 1000 } = {}) {
  const channel = channelOf(d);
  if (!channel) throw new Error('no battery channel');
  const dev = await session.acquire(channel.path);
  const reader = createReader();
  let pushed = null; // the newest level the mouse sent on its own since the last read
  for (const report of await session.readQueued(channel.path, dev)) {
    for (const frame of reader.feed(report)) {
      if (frame.channel === MOUSE_CHANNEL) pushed = readingOf(frame) || pushed;
    }
  }
  await session.write(channel.path, dev, packet(RECEIVER_CHANNEL, queryFrame(now())));
  if (CABLES.has(d.productId)) {
    const wired = await waitFor(channel.path, dev, reader, ALIVE_MS, RECEIVER_CHANNEL, readingOf);
    if (wired) return wired;
    throw new Error('mouse is not answering');
  }
  const receiver = await waitFor(channel.path, dev, reader, RECEIVER_MS, RECEIVER_CHANNEL, (f) => {
    if (f.channel === MOUSE_CHANNEL) pushed = readingOf(f) || pushed;
    return f.channel === RECEIVER_CHANNEL && f.command === QUERY_RESULT;
  });
  if (!receiver) {
    if (pushed) return pushed;
    throw new Error('receiver is not answering');
  }
  await session.write(channel.path, dev, packet(MOUSE_CHANNEL, queryFrame(now())));
  const reading = await waitFor(channel.path, dev, reader, ALIVE_MS, MOUSE_CHANNEL, (f) => (f.channel === MOUSE_CHANNEL ? readingOf(f) : null));
  if (reading) return reading;
  if (pushed) return pushed;
  throw new Error('mouse is off');
}

module.exports = { id: 'rawm', CABLES, matches, readBattery, queryFrame, packet, createReader, readingOf };

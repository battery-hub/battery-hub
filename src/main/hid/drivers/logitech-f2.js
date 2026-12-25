// Logitech G735 on its LIGHTSPEED dongle (046d:0ad8, issue #290), and the ASTRO A30 (9886:0062, 0050 and
// 004f, issue #279), whose dongles send exactly the same frames (the scans show F2 reports starting
// f2 00 00 0c 1e 82 40 on 0xFF03/0x0001), so it is asked the same way; not yet confirmed on an A30.
//
// The dongle has no classic HID++ collection. The headset is reached through report F2 on
// 0xFF03/0x0001 (271 bytes each way), which wraps HID++ 2.0 messages after a 16-byte header:
//
//   request  F2 01 05 1E FA 82 40 CE 00 00 00 20 00 00 00 00 | index  fn<<4|sw  params...
//   reply    F2 00 .. (16 bytes)                              | index  fn<<4|sw  data...
//   error    F2 00 .. (16 bytes)                              | FF  index  fn<<4|sw  code
//
// The root feature (index 0) getFeature(0x0104, the battery feature) gives the battery's index; its
// function 0 answers [level %] [next level] [state], state 1 or 2 = charging. Only these two reads are
// sent. Facts from TaskbarVitals (symNistaken, src/drivers/logitech_g735.cpp, from a USB capture of
// G HUB, checked on the headset) and Wireless-Device-Battery-Monitor (logitech_g735.rs); code our own.
//
// An A30 also sends its battery by itself when it changes, for example when the charging cable goes in or out.
// wattray (facuga7van, src/readers/centurion.rs) recorded it on a real 9886:0050:
//   f2 00 00 0c 1e 82 40 00 00 f2 00 06 00 00 00 00 | 02 00  43 3c 02      byte 11 = 1 + the message's length
// feature 2 (the battery), function 0, software id 0 (unasked), then the same [level %] [level the G app shows]
// [state]: 67 %, charging. The owner in #279 found the same layout on their own 9886:0050 and got no answer to
// questions, so for the ASTRO ids an event counts too, and silence means off only from a dongle that has answered.
const session = require('../session');

const PRODUCTS = new Map([[0x046d, new Set([0x0ad8])], [0x9886, new Set([0x0062, 0x0050, 0x004f])]]);
const ASTRO = 0x9886;
const REPORT = 0xf2;
const SOFTWARE_ID = 0x0b; // keeps the replies apart from G HUB's
const HEADER = [0xf2, 0x01, 0x05, 0x1e, 0xfa, 0x82, 0x40, 0xce, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00, 0x00];
const BATTERY_FEATURE = [0x01, 0x04];
const REPLY_MS = 1000;
const NO_SUCH_FEATURE = 0x05;
const NOT_ANSWERING = 'headset is not answering';
const answered = new Set(); // paths of the ASTRO dongles that have answered a question
const READ_SLICE_MS = 100;
const EVENT_LENGTH = 6; // byte 11 of a battery event: its 5 message bytes and 1

const channelOf = (d) => d.channels.find((c) => c.usagePage === 0xff03 && c.usage === 0x01) || null;

function matches(logicalDevice) {
  const products = PRODUCTS.get(logicalDevice.vendorId);
  return !!products && products.has(logicalDevice.productId) && !!channelOf(logicalDevice);
}

// Shorter than the report: hidapi pads it to the collection's own length.
const request = (index, fn, params = []) => [...HEADER, index, (fn << 4) | SOFTWARE_ID, ...params];

// { data } for the answer to (index, fn), { error: true } for its error, null for anything else.
function replyTo(r, index, fn) {
  if (r.length < HEADER.length + 4 || r[0] !== REPORT || r[1] !== 0x00) return null;
  const m = r.slice(HEADER.length);
  const fnsw = (fn << 4) | SOFTWARE_ID;
  if (m[0] === index && m[1] === fnsw) return { data: m.slice(2) };
  if (m[0] === 0xff && m[1] === index && m[2] === fnsw) return { error: true, code: m[3] };
  return null;
}

function parseBattery(data) {
  if (!data || !data.length || data[0] < 1 || data[0] > 100) return null;
  return { capacity: data[0], charging: data[2] === 1 || data[2] === 2 };
}

// The battery an A30 sends by itself, or null.
function eventOf(r) {
  if (r.length < HEADER.length + 5 || r[0] !== REPORT || r[1] !== 0x00 || r[9] !== REPORT || r[10] !== 0x00) return null;
  if (r[11] !== EVENT_LENGTH || r[16] !== 0x02 || r[17] !== 0x00 || r[19] > 100) return null;
  return parseBattery(r.slice(18, 21));
}

// What the headset itself said, unlike silence: definite.
const told = (message) => Object.assign(new Error(message), { definite: true });

// hear sees every frame, also the ones that aren't the answer. With keepOpen a refused question doesn't drop the
// handle, which would lose the events between two polls; an unplugged dongle still fails its next read.
async function call(channel, dev, index, fn, params, { hear, keepOpen }) {
  (await session.readQueued(channel.path, dev)).forEach(hear);
  const bytes = request(index, fn, params);
  if (keepOpen) await dev.write(bytes).catch(() => {});
  else await session.write(channel.path, dev, bytes);
  const deadline = Date.now() + REPLY_MS;
  while (Date.now() < deadline) {
    const frame = await session.read(channel.path, dev, READ_SLICE_MS);
    hear(frame);
    const reply = replyTo(frame, index, fn);
    if (reply) return reply;
  }
  return null;
}

async function readBattery(logicalDevice) {
  const channel = channelOf(logicalDevice);
  if (!channel) throw new Error('no command channel');
  const dev = await session.acquire(channel.path);
  if (logicalDevice.vendorId !== ASTRO) return ask(channel, dev, { hear: () => {}, keepOpen: false });
  let event = null; // the newest one since the last read
  try {
    const reading = await ask(channel, dev, { hear: (frame) => { event = eventOf(frame) || event; }, keepOpen: true });
    answered.add(channel.path);
    return reading;
  } catch (e) {
    if (e.definite) throw e;
    if (event) return event;
    if (answered.has(channel.path) || !e.unanswered) throw e;
    throw new Error('waiting for the headset to send its level');
  }
}

// Its errors carry definite (the headset said so) or unanswered (no level can be asked for).
async function ask(channel, dev, how) {
  const unanswered = (message) => Object.assign(new Error(message), { unanswered: true });
  const feature = await call(channel, dev, 0x00, 0, BATTERY_FEATURE, how);
  if (!feature) throw unanswered(NOT_ANSWERING);
  if (feature.error && feature.code !== NO_SUCH_FEATURE) throw told('headset is off');
  if (feature.error || !feature.data[0]) throw unanswered('headset has no battery feature');
  const battery = await call(channel, dev, feature.data[0], 0, [], how);
  if (!battery) throw unanswered('headset is off');
  const reading = battery.error ? null : parseBattery(battery.data);
  if (!reading) throw told('headset is off');
  return reading;
}

module.exports = { id: 'logitech-f2', matches, readBattery, request, replyTo, parseBattery, eventOf };

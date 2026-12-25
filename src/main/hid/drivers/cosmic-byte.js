// Cosmic Byte Aether on its 2.4G dongle (248a:5b4a, issue #579) and on its cable (248a:5b49), as Cosmic Byte's
// own Orbit web configurator reads it (orbit.thecosmicbyte.com, portal 4.20.0, AetherDriver.js 1.6.0 and
// cb-devices.js; read 2026-12-21). The mouse sends input report 9 on the 0xFF05 collection on its own:
//   09 <level %> <(DPI stage << 4) | polling> <debounce> .. <DPI / 50> ..
// Orbit takes a frame as the mouse's state only when byte 1 is 100 or less (its command echoes are 09 8x).
// The reporter's scan had 09 38 10 08 00 1f 1f 01 with the mouse at 56 % (0x38). There is no charging bit:
// on its cable the firmware always says 100, so Orbit shows "Charging" there, and so does this driver
// (no level). Orbit sends feature report 9, 09 81 01, once after it opens the mouse; it is sent here once
// too, in case the mouse waits for it. Not confirmed on hardware.
//
// Lunacy Another One (PixArt 093a:522c, issue #611): the same push. Its owner's Set up profile reads report 9 on
// FF05:0001, byte 1, as 0-100 and showed the right level (39 %). With 80 added it is charging: OpenMouse followed an
// Incott mouse on this PixArt receiver through a whole charge (09 5F = 95 %, 09 E1 = 97 % charging), and three more
// projects read it so. Lunacy publishes no program for it. Byte 2 is <DPI stage 0-5><polling 0-6>.
// Read the same way:
//   Incott mice on their 8K receiver, 093a:522c "incott 8K wireless mouse" and "incott 029 pro 8K wireless mouse"
//     (OpenMouse captures/incott-8k-wireless). Older Incott firmware sends <charging 0/1> <level> instead, so a
//     byte 1 of 0 or 1 is never a level. On the cable no push has been seen from them, so 622c isn't taken.
//   AULA SC900 Pro "SC900PRO": 09 4D 30 on 522c = the 77 % Bluetooth showed, 09 C8 36 = 72 % charging on its cable
//     093a:622c (its owner, MertBak/battray issue 47).
// Others share the id with other commands, so only these names are taken, and nothing is written. The cable lists the
// collection twice, one of them dead, so both are heard. The mouse sends only while it is used. None of this is
// confirmed on hardware here.
const session = require('../session');
const listen = require('./listen');

const VENDOR = 0x248a;
const RECEIVER = 0x5b4a;
const CABLE = 0x5b49;
const PRODUCTS = new Set([RECEIVER, CABLE]);
const PIXART = 0x093a;
const PIXART_MICE = new Map([
  [0x522c, /^(lunacy another one\b|incott\b.*8k wireless mouse$|sc900 ?pro$)/i],
  [0x622c, /^sc900 ?pro$/i],
]);
const LISTEN_MS = 2500;
const HELLO = [0x09, 0x81, 0x01, 0, 0, 0, 0, 0, 0];
const greeted = new Set(); // collection paths Orbit's 09 81 01 went to
const channelOf = (d) => d.channels.find((c) => c.usagePage === 0xff05 && c.usage === 0x01);

const isPixart = (d) => d.vendorId === PIXART && PIXART_MICE.has(d.productId) && PIXART_MICE.get(d.productId).test(d.product || '');

function matches(d) {
  return ((d.vendorId === VENDOR && PRODUCTS.has(d.productId)) || isPixart(d)) && !!channelOf(d);
}

function parsePixart(f) {
  if (!f || f.length < 3 || f[0] !== 0x09) return null;
  const level = f[1] & 0x7f;
  if (level < 2 || level > 100) return null; // 0 and 1: the older layout's charging flag
  const charging = f[1] >= 0x80;
  if (charging && ((f[2] >> 4) > 5 || (f[2] & 0x0f) > 6)) return null; // a command's echo is 09 8x too
  return { capacity: level, charging };
}

function parsePush(f, productId = RECEIVER) {
  if (!f || f.length < 2 || f[0] !== 0x09 || f[1] < 1 || f[1] > 100) return null;
  return productId === CABLE ? { charging: true } : { capacity: f[1], charging: false };
}

async function readPixart(d) {
  const heard = await listen.open(d.channels.filter((c) => c.usagePage === 0xff05 && c.usage === 0x01));
  let reading = await listen.queued(heard, parsePixart);
  const deadline = Date.now() + LISTEN_MS;
  while (!reading && Date.now() < deadline) reading = await listen.next(heard, parsePixart);
  if (!reading) throw new Error('waiting for the mouse to send its level');
  return reading;
}

async function readBattery(d) {
  const channel = channelOf(d);
  if (!channel) throw new Error('no battery channel');
  if (isPixart(d)) return readPixart(d);
  const dev = await session.acquire(channel.path);
  const parse = (f) => parsePush(f, d.productId);
  const queued = (await session.readQueued(channel.path, dev)).map(parse).filter(Boolean);
  const done = (r) => {
    if (typeof r.capacity !== 'number') throw new Error('charging on its cable');
    return r;
  };
  if (queued.length) return done(queued[queued.length - 1]);
  if (!greeted.has(channel.path)) {
    greeted.add(channel.path);
    try { await session.sendFeatureReport(channel.path, dev, HELLO); } catch { /* the push comes anyway */ }
  }
  const deadline = Date.now() + LISTEN_MS;
  while (Date.now() < deadline) {
    const reading = parse(await session.read(channel.path, dev, 100));
    if (reading) return done(reading);
  }
  throw new Error('waiting for the mouse to send its level');
}

module.exports = { id: 'cosmic-byte', matches, readBattery, parsePush, parsePixart };

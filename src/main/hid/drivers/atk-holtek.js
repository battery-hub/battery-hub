// ATK mouse receivers on the Holtek platform (issue #168, "ATK 8K Nano Dongle" 373b:1178), read
// the way ATK's own web driver (v3-hub.atkgear.com, the HOLTEK mouse controller) reads them. It
// lists three receivers on collection 0xFF10/0x0001: 1K dongle 0x10f0, 8K dongle 0x10f1 and
// 8K Nano dongle 0x1178.
//
//   feature report 0 (unnumbered), 8 bytes: 82 00 00 00 00 00 00 00    82 = get config data
//   input reply: 82 <rate> <dpi stage> <mode> <brightness> <speed> <color> <reserved>
//                <battery: level | 0x80 while charging> <link status>
const session = require('../session');

const ATK = 0x373b;
// 100f / 1010: FGG MADLIONS MAD G's "MAG 1K DONGLE-PAW" (issue #492). FGG's own FGG HUB (hub.f.gg, read 2026-12-13)
// lists them as "MAD G Dongle" on ff10:0001 and reads them with this 0x82 request: battery byte 8 (0x80 charging),
// link byte 9. Not confirmed on hardware.
const PRODUCTS = new Set([0x10f0, 0x10f1, 0x1178, 0x100f, 0x1010]);
// ATK X1, U2 Pro and A9 Pro (Holtek) on their cable, from ATK HUB 3.2.37, which looks at the link byte on dongles
// only; and FGG's MADLIONS MAD G / MAD G Pro on theirs (FGG HUB). Not confirmed on hardware.
const CABLES = new Set([0x10d8, 0x10ec, 0x112d, 0x100d, 0x10c6]);
const GET_CONFIG = 0x82;
const REPLY_MS = 1500;
const READ_SLICE_MS = 100;

const channelOf = (d) => d.channels.find((c) => c.usagePage === 0xff10 && c.usage === 1);

function matches(logicalDevice) {
  return logicalDevice.vendorId === ATK && (PRODUCTS.has(logicalDevice.productId) || CABLES.has(logicalDevice.productId)) && !!channelOf(logicalDevice);
}

const REQUEST = [0x00, GET_CONFIG, 0, 0, 0, 0, 0, 0, 0]; // report id 0, then 8 bytes

// A reading, { offline } when the mouse isn't there, or null for any other frame.
function parseReply(f, onCable = false) {
  if (f.length < 9 || f[0] !== GET_CONFIG) return null;
  // byte 9: link status; ATK's hub counts the mouse offline when it is 0
  if (!onCable && f.length >= 10 && f[9] === 0) return { offline: true };
  const level = f[8] & 0x7f;
  if (level === 0 || level > 100) return onCable ? null : { offline: true };
  return { capacity: level, charging: f[8] >= 0x80 };
}

async function readBattery(logicalDevice) {
  const channel = channelOf(logicalDevice);
  if (!channel) throw new Error('no command channel');
  const dev = await session.acquire(channel.path);
  await session.readQueued(channel.path, dev);
  await session.sendFeatureReport(channel.path, dev, REQUEST);
  const deadline = Date.now() + REPLY_MS;
  while (Date.now() < deadline) {
    const reading = parseReply(await session.read(channel.path, dev, READ_SLICE_MS), CABLES.has(logicalDevice.productId));
    if (reading && reading.offline) throw new Error('mouse is off');
    if (reading) return reading;
  }
  throw new Error('mouse is not answering');
}

module.exports = { id: 'atkHoltek', matches, readBattery, parseReply, REQUEST };

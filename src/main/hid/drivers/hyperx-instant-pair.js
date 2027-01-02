// HyperX Instant Pair receiver, built into OMEN PCs (03f0:01bf paired, 01c5), with up to two devices behind it.
// From ferloom, whose owner measured a Cloud III S on it (slot 1, 62 %) and confirmed the fixed build:
//   70 02 -> 71 02 and three 8-byte records from byte 3: +1 state (1 connected), +2 vendor id, +4 product id,
//            both little-endian; record 0 is the receiver itself
//   50 <02 | slot << 6> -> 51 <the same> <percent> <1 charging>
// Both are written to FF90/FF00; the battery answer comes on FFA0/FF00, so both collections are read. 70 04 and
// 70 07 are pairing commands and are never sent. Only the headsets are read: nobody has seen a mouse answer.
// Not confirmed on hardware here.
const session = require('../session');

const HP = 0x03f0;
const HEADSETS = new Map([[0x05be, 'HyperX Cloud III S Wireless'], [0x0bc1, 'HyperX Cloud Flight 2 Wireless']]);
const REPLY_MS = 1500;
const READ_SLICE_MS = 50;

const channelOf = (d, page) => d.channels.find((c) => c.usagePage === page && c.usage === 0xff00);
const matches = (d) => d.vendorId === HP && (d.productId === 0x01bf || d.productId === 0x01c5) && !!channelOf(d, 0xff90);
const pad64 = (bytes) => bytes.concat(new Array(64 - bytes.length).fill(0));

// The connected headset's slot in a 71 02 answer; undefined when the frame is another one, null when none is on.
function parseSlots(f) {
  if (f.length < 27 || f[0] !== 0x71 || f[1] !== 0x02) return undefined;
  for (let slot = 1; slot <= 2; slot++) {
    const o = 3 + slot * 8;
    const productId = f[o + 4] | (f[o + 5] << 8);
    if (f[o + 1] === 1 && (f[o + 2] | (f[o + 3] << 8)) === HP && HEADSETS.has(productId)) return { slot, model: HEADSETS.get(productId) };
  }
  return null;
}

const batteryCommand = (slot) => 0x02 | (slot << 6);
function parseBattery(f, slot) {
  if (f.length < 4 || f[0] !== 0x51 || f[1] !== batteryCommand(slot) || f[2] < 1 || f[2] > 100) return undefined;
  return { capacity: f[2], charging: f[3] === 1 };
}

async function readBattery(logicalDevice) {
  const paths = [channelOf(logicalDevice, 0xff90), channelOf(logicalDevice, 0xffa0)].filter(Boolean).map((c) => c.path);
  const ends = [];
  for (const path of paths) ends.push([path, await session.acquire(path)]);
  const ask = async (request, parse) => {
    for (const [path, dev] of ends) await session.readQueued(path, dev);
    await session.write(ends[0][0], ends[0][1], pad64(request));
    const deadline = Date.now() + REPLY_MS;
    while (Date.now() < deadline) {
      for (const [path, dev] of ends) {
        const frame = await session.read(path, dev, READ_SLICE_MS);
        const result = frame.length ? parse(frame) : undefined;
        if (result !== undefined) return result;
      }
    }
    throw new Error('headset is not answering');
  };
  const found = await ask([0x70, 0x02], parseSlots);
  if (!found) throw new Error('headset is off');
  const reading = await ask([0x50, batteryCommand(found.slot)], (f) => parseBattery(f, found.slot));
  return { ...reading, model: found.model };
}

module.exports = { id: 'hyperx-instant-pair', matches, readBattery, parseSlots, parseBattery };

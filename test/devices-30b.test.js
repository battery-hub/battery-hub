// New devices for 3.0, part 2: Corsair, ASUS, the PC makers and controllers. The frames are the ones the sources
// named in the drivers recorded, or (where nobody recorded any) built from the maker's own frame layout.
const { describe, it } = require('node:test');
const assert = require('node:assert');
const Module = require('node:module');

class FakeDevice {
  constructor(answer, stream) { this.answer = answer; this.queue = [...(stream || [])]; this.sent = []; this.feature = []; }
  async read() { if (!this.queue.length) await new Promise((r) => setTimeout(r, 5)); return Buffer.from(this.queue.shift() || []); }
  async write(bytes) { this.sent.push(Array.from(bytes)); this.queue.push(...(this.answer(Array.from(bytes)) || [])); return bytes.length; }
  async sendFeatureReport(bytes) { this.sent.push(Array.from(bytes)); this.feature = this.answer(Array.from(bytes)) || []; return bytes.length; }
  async getFeatureReport() { return Buffer.from(this.feature); }
  async close() {}
}
const devices = new Map();
const load = Module._load;
Module._load = function (request, ...rest) {
  if (request === 'node-hid') return { HIDAsync: { open: async (path) => devices.get(path) } };
  return load.call(this, request, ...rest);
};
const { detectDriver } = require('../src/main/hid/drivers');
const table = require('../src/main/hid/drivers/table');
const { pad } = require('../src/main/hid/drivers/exchange');
const { familyOf } = require('../src/main/hid/cable');
const { isUnconfirmed } = require('../src/main/hid/unconfirmed');
const audeze = require('../src/main/hid/drivers/audeze');
const omni = require('../src/main/hid/drivers/rog-omni');
Module._load = load;

const hx = (t) => t.trim().split(/\s+/).map((b) => parseInt(b, 16));
let paths = 0;
// Finds the driver as the app does and reads the device through it. answer(request, path index) -> frames.
function setup(vendorId, productId, channels, answer) {
  const list = [].concat(channels).map((c) => {
    const path = `30b-${paths++}`;
    devices.set(path, new FakeDevice(answer, c.stream)); // stream: frames the device sends by itself
    return { path, ...c };
  });
  const device = { id: `${vendorId}:${productId}:t${paths}`, vendorId, productId, product: '', channels: list };
  const driver = detectDriver(device);
  assert.ok(driver, `no driver for ${vendorId.toString(16)}:${productId.toString(16)}`);
  return { read: () => driver.readBattery(device), sent: list.map((c) => devices.get(c.path).sent), driver };
}
const read = (...args) => setup(...args).read();
// Every test has fake devices of its own, so they wait for their timeouts side by side.
const cases = [];
const test = (name, fn) => cases.push([name, fn]);
const refuse = () => { throw new Error('Cannot write to hid device'); }; // Windows, for a report id the collection lacks
const frame = (bytes, length = 64) => pad(Array.isArray(bytes) ? bytes : hx(bytes), length);

const FF42 = { usagePage: 0xff42, usage: 1 };
test('Corsair Slipstream v2 receiver and the VANGUARD keyboards on their cable', async () => {
  const receiver = (q) => [frame(q[5] === 0x0f ? '01 00 01 02 00 b4 00' : '01 00 01 02 00 02 00')];
  for (const pid of [0x2b1b, 0x2b3c]) assert.deepEqual(await read(0x1b1c, pid, FF42, receiver), { capacity: 18, charging: false });
  const cable = (session) => (q) => (q[3] === session ? [frame(q[5] === 0x0f ? '00 00 00 02 00 e8 03' : '00 00 00 02 00 01 00')] : []);
  assert.deepEqual(await read(0x1b1c, 0x2b0f, FF42, cable(0)), { capacity: 100, charging: true });
  assert.deepEqual(await read(0x1b1c, 0x2b21, FF42, cable(1)), { capacity: 100, charging: true });
});

test('Corsair K57, HS80 v2 MAX, the first Virtuoso RGB and new ids of known devices', async () => {
  assert.deepEqual(await read(0x1b1c, 0x1b62, FF42, (q) => [frame(q[3] === 0x0f ? '01 02 00 e8 03' : '01 02 00 03')]), { capacity: 100, charging: false });
  assert.equal(familyOf({ vendorId: 0x1b1c, productId: 0x1b62 }, 'tabled').key, familyOf({ vendorId: 0x1b1c, productId: 0x1b6e }, 'tabled').key);
  const max = (q) => [frame(q[1] === 0x08 ? '01 00 02 00' : q[3] === 0x0f ? '01 01 02 00 48 03' : q[3] === 0x10 ? '01 01 02 00 01 00' : '01 01 02 00')];
  assert.deepEqual(await read(0x1b1c, 0x2a1a, FF42, max), { capacity: 84, charging: true });
  for (const pid of [0x0a42, 0x0a44, 0x0a73]) assert.deepEqual(await read(0x1b1c, pid, FF42, () => [frame('01 01 02 00 f4 01')]), { capacity: 50, charging: null });
  for (const pid of [0x2b3f, 0x2b44, 0x2b40, 0x2b45, 0x2b41]) assert.equal(table.find({ vendorId: 0x1b1c, productId: pid }).name, 'Corsair SABRE v3 PRO (cable)');
});

test('Corsair SABRE v2 PRO speaks the Compx frame; 2 is charging too', async () => {
  const reply = (state) => (q) => (q[1] === 0x04 ? [frame([8, 4, 0, 0, 0, 2, 50, state, 0x0f, 0x17], 17)] : q[1] === 0x03 ? [frame([8, 3, 0, 0, 0, 1, 1], 17)] : []);
  for (const [state, charging] of [[0, false], [1, true], [2, true]]) {
    const reading = await read(0x1b1c, 0x2b2a, { usagePage: 0xff02, usage: 2 }, reply(state));
    assert.deepEqual([reading.capacity, reading.charging], [50, charging]);
  }
});

test('ASUS mice: new ones on report 0 or 3, older ones in quarters, the Strix Carry at byte 6', async () => {
  const page = { usagePage: 0xff01, usage: 1, interface: 0 };
  const mouse = [0x12, 0x07, 0, 0, 77, 0, 0, 0, 0, 1];
  assert.deepEqual(await read(0x0b05, 0x1dbf, page, (q) => (q[0] === 0 ? [frame(mouse)] : refuse())), { capacity: 77, charging: true });
  assert.deepEqual(await read(0x0b05, 0x1dbf, page, (q) => (q[0] === 3 ? [frame([3, ...mouse])] : refuse())), { capacity: 77, charging: true });
  assert.deepEqual(await read(0x0b05, 0x1db0, page, () => [frame(mouse)]), { capacity: 77, charging: true });
  const quarters = [0x12, 0x07, 0, 0, 3, 0, 0, 0, 0, 0];
  for (const pid of [0x1960, 0x195e, 0x1a59, 0x1a57, 0x1908, 0x1906]) assert.equal((await read(0x0b05, pid, page, () => [frame(quarters)])).capacity, 75, pid.toString(16));
  assert.equal((await read(0x0b05, 0x18a0, { ...page, interface: 2 }, () => [frame(quarters)])).capacity, 75);
  assert.equal((await read(0x0b05, 0x18b4, { ...page, interface: 1 }, () => [frame([0x12, 0x07, 0, 0, 0, 0, 2])])).capacity, 50);
  await assert.rejects(read(0x0b05, 0x18b4, { ...page, interface: 1 }, () => [frame([0xff, 0xaa])]));
});

test('ASUS keyboards: receivers on report 0 or 2, cables, and the KD300 receiver', async () => {
  const page = { usagePage: 0xff00, usage: 1 };
  const board = [0x12, 0x01, 0, 0, 0, 64, 0, 0, 1];
  assert.deepEqual(await read(0x0b05, 0x1da0, page, (q) => (q[0] === 2 ? [frame([2, ...board])] : refuse())), { capacity: 64, charging: true });
  assert.deepEqual(await read(0x0b05, 0x1da0, page, (q) => (q[0] === 0 ? [frame(board)] : refuse())), { capacity: 64, charging: true });
  assert.deepEqual(await read(0x0b05, 0x1c2f, page, () => [frame(board)]), { capacity: 64, charging: true });
  assert.equal(omni.matches({ vendorId: 0x0b05, productId: 0x1d54, channels: [page] }), true);
  const key = (productId, driver) => familyOf({ vendorId: 0x0b05, productId }, driver).key;
  assert.equal(key(0x1d45, 'tabled'), key(0x1d54, 'rog-omni'));
  assert.equal(key(0x1c2f, 'tabled'), key(0x1ad0, 'rog-omni'));
  assert.equal(key(0x1ce8, 'tabled'), key(0x1ace, 'rog-omni'));
});

test('ASUS headsets: Delta II X asks keys 12 and 11, Pelta v2 like the Pelta', async () => {
  const page = { usagePage: 0xff00, usage: 1 };
  assert.deepEqual(await read(0x0b05, 0x1de5, page, (q) => [frame(q[2] === 0x12 ? 'cc 12 12 00 00 53' : 'cc 12 11 00 00 01')]), { capacity: 83, charging: true });
  await assert.rejects(read(0x0b05, 0x1de5, page, () => [frame('cc ff aa')]));
  for (const pid of [0x1e1b, 0x1e1d, 0x1b82, 0x1e6b]) {
    assert.deepEqual(await read(0x0b05, pid, page, (q) => [frame(q[2] === 0x07 ? 'cc 12 07 00 00 00 35' : 'cc 12 08 00 00 01')]), { capacity: 53, charging: true });
  }
});

test('MSI: GM31, STRIKE PRO and the FORGE keyboards', async () => {
  const gm = { usagePage: 0xff00, usage: 1 };
  assert.deepEqual(await read(0x0db0, 0x0d3c, gm, () => [frame('0F 20 00 00 23 05 7A 91 00 00 00 00 05 80 56')]), { capacity: 86, charging: false });
  assert.deepEqual(await read(0x0db0, 0x0d3b, gm, () => [frame('0F 20 00 00 23 05 7A 91 00 00 00 00 05 80 D6')]), { capacity: 86, charging: true });
  await assert.rejects(read(0x0db0, 0x0d3c, gm, () => [frame('0F 20 00 00 23 05 7A 91 00 00 00 00 05 80 00')]));
  assert.deepEqual(await read(0x0db0, 0x1620, { usagePage: 0x00ff, usage: 1 }, () => [frame('0d b0 01 00 00 00 05 00 5a 01')]), { capacity: 90, charging: true });
  const forge = setup(0x0db0, 0x8a8f, { usagePage: 0xff60, usage: 0x61 }, () => [frame('20 01 00 44', 32)]);
  assert.equal((await forge.read()).capacity, 68);
  assert.equal(forge.sent[0][0].length, 33);
  assert.equal(forge.sent[0][0][32], 0x21);
});

test('Alienware mice: one question, a layout for each', async () => {
  const page = { usagePage: 0xff00, usage: 1 };
  assert.deepEqual(await read(0x413c, 0x302d, page, () => [frame('C0 0A 09 00 00 46 00 00 E3 01 46 00 00')]), { capacity: 70, charging: false });
  await assert.rejects(read(0x413c, 0x302d, page, () => [frame('C0 0A 03 00 EC FA 0D')]), /mouse is off/);
  assert.deepEqual(await read(0x413c, 0x3029, page, () => [frame('C0 0A 04 00 02 37')]), { capacity: 55, charging: true });
  let asked = 0; // "try again" while it wakes
  assert.deepEqual(await read(0x0461, 0x4ec0, page, () => [frame(asked++ ? 'C0 0A 04 00 01 46 01 00 00 02 3c' : 'C0 0A 03 00 00 FA 03')]), { capacity: 60, charging: true });
});

test('Alienware AW920H: the level moves with byte 8, the sum has to fit', () => {
  const f = (bytes) => { const r = frame([7, 0xc0, 0x0a, 9, 0, ...hx(bytes)]); r[13] = r.slice(3, 13).reduce((x, b) => x ^ b, 0); return r; };
  assert.deepEqual(audeze.parseAw920([f('00 50 01 00')]), { capacity: 80, charging: true });
  assert.deepEqual(audeze.parseAw920([f('00 50 00 01 00 00 2d')]), { capacity: 45, charging: false });
  const bad = f('00 50 01 00'); bad[13] ^= 1;
  assert.equal(audeze.parseAw920([bad]), null);
});

test('Lenovo Legion M410: the receiver and the cable take their own lengths', async () => {
  const page = { usagePage: 0xff1c, usage: 0x92 };
  for (const [pid, length, flag] of [[0x6198, 0x32, 0x18], [0x6197, 0x52, 0x38]]) {
    const reading = await read(0x17ef, pid, page, (q) => (q[1] === length ? [frame([4, length, 0, 0x1a, flag, 0, 0, 0, 83, 1])] : []));
    assert.deepEqual([reading.capacity, reading.charging], [83, true]);
  }
});

test('Gigabyte AORUS M10: feature report, with or without the id in front', async () => {
  for (const reply of ['30 4b 01 00', '00 30 4b 01 00']) assert.deepEqual(await read(0x0414, 0x7a68, { usagePage: 0xff90, usage: 1 }, () => frame(reply, 65)), { capacity: 75, charging: false });
  assert.deepEqual(await read(0x0414, 0x7a73, { usagePage: 0xffa0, usage: 1 }, () => frame('30 4b 00 00', 65)), { capacity: 75, charging: true });
});

test('GameSir: Nova Vision, Cyclone 3', async () => {
  const page = { usagePage: 0xff7a, usage: 1 };
  const vision = (last) => () => [frame(`01 F7 16 D2 93 64 01 00 00 00 30 00 14 17 0B 15 04 02 ${last}`)];
  assert.deepEqual(await read(0x3537, 0x10bd, page, vision('5e')), { capacity: 94, charging: false });
  assert.deepEqual(await read(0x3537, 0x1141, page, vision('de')), { capacity: 94, charging: true });
  const cyclone = frame('20 00 23'); cyclone[21] = 66; cyclone[22] = 1;
  assert.deepEqual(await read(0x3537, 0x10ed, page, () => [cyclone]), { capacity: 66, charging: true });
});

test('BIGBIG WON, MOJHON and LeadJoy', async () => {
  const mojhon = (hex) => () => [frame(hex)];
  assert.deepEqual(await read(0x413d, 0x2104, { usagePage: 0xff7a, usage: 1 }, mojhon('A5 06 04 4F 00 FE')), { capacity: 79, charging: false });
  assert.deepEqual(await read(0xe2b7, 0x122c, { usagePage: 0xffab, usage: 1 }, mojhon('A5 06 04 24 01 D4')), { capacity: 36, charging: true });
  assert.equal(table.find({ vendorId: 0xe2b7, productId: 0x122c }).steps[0].parse(frame('A5 06 04 24 01 D5')), null);
  const lead = (c) => () => [frame([0xa5, 0x14, 0xcc, 0x83, 0xa1, 0x63, c, 0xa1, 0x65, 0, 0xa1, 0x72, 0x83, 0xa2, 0x6d, 0x62, 26, 0xa2, 0x73, 0x62, 0, 0xa2, 0x63, 0x73, 1])];
  assert.deepEqual(await read(0x4131, 0x3519, { usagePage: 0xff80, usage: 1 }, lead(14)), { capacity: 26, charging: true });
  assert.equal(table.find({ vendorId: 0x4131, productId: 0x3519 }).steps[0].parse(lead(13)()[0]), null);
  assert.equal(table.find({ vendorId: 0x4131, productId: 0x3519 }).steps[0].parse([0xa5, 9, 0xcc, 0x83, 0xa1]), null);
});

test('BEITONG: plain and scrambled frames, and the stream of the Zeus 2', async () => {
  const page = { usagePage: 0x00ff, usage: 3 };
  assert.deepEqual(await read(0x20bc, 0x5159, page, () => [frame('02 15 54 00 01')]), { capacity: 84, charging: true });
  // 02 15 54 00 01 scrambled: S[high nibble], low nibble ^ 8
  const S = [0x0, 0xa, 0x6, 0xf, 0x1, 0xc, 0x2, 0x9, 0xe, 0x3, 0x7, 0xd, 0x4, 0xb, 0x5, 0x8];
  const enc = (b) => (S[b >> 4] << 4) | ((b & 15) ^ 8);
  assert.equal(enc(0x15), 0xad);
  assert.deepEqual(await read(0x20bc, 0x5128, page, () => [frame([2, 0xad, enc(0x54), enc(0), enc(1)])]), { capacity: 84, charging: true });
  const zeus = (level, off) => { const f = frame([4, level]); f[23] = off; return { usagePage: 0xff00, usage: 2, stream: [f] }; };
  assert.equal((await read(0x20bc, 0x5073, zeus(2, 0), () => [])).capacity, 80);
  await assert.rejects(read(0x20bc, 0x5073, zeus(4, 0x50), () => []));
});

test('8BitDo Ultimate 3C+ and Retro 87, Lenovo Legion Go', async () => {
  const page = { usagePage: 0xffa0, usage: 1 };
  const plus = frame('02 05 00 00 c0'); plus[21] = 47;
  assert.equal((await read(0x2dc8, 0x2069, page, () => [plus])).capacity, 47);
  const retro = frame('02 04 03 0a'); retro[10] = 96;
  for (const pid of [0x202e, 0x2028]) assert.equal((await read(0x2dc8, pid, page, () => [retro])).capacity, 96);
  assert.deepEqual(await read(0x17ef, 0x61eb, { usagePage: 0xffa0, usage: 3, stream: [frame('04 00 74 00 00 5a 01 32 03')] }, () => []).then((r) => [r.capacity, r.charging]), [50, true]);
});

test('a cable joins the card of its receiver, and every new id is asked about', () => {
  for (const [vendorId, a, b] of [[0x0b05, 0x1c92, 0x1c91], [0x0b05, 0x1e1b, 0x1e1d], [0x0db0, 0x0d3c, 0x0d3b], [0x0414, 0x7a68, 0x7a67], [0x413c, 0x302d, 0x302e], [0x3537, 0x10bd, 0x1141]]) {
    const [x, y] = [a, b].map((productId) => familyOf({ vendorId, productId }, 'tabled'));
    assert.equal(x.key, y.key);
    assert.deepEqual([x.cable, y.cable], [false, true]);
  }
  for (const id of ['1b1c:2b2a', '1b1c:2b1b', '0b05:1dbf', '413c:a515', '20bc:5073', '2dc8:2069']) {
    const [vendor, product] = id.split(':').map((h) => parseInt(h, 16));
    assert.equal(isUnconfirmed(`${vendor}:${product}:`), true, id);
  }
});

describe('devices for 3.0, part 2', { concurrency: true }, () => { for (const [name, fn] of cases) it(name, fn); });

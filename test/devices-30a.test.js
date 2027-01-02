// New devices for 3.0, part 1: Logitech, Razer, SteelSeries and HyperX. The frames are the ones the sources
// named in the drivers recorded, or (where nobody recorded any) built from the maker's own frame layout.
const test = require('node:test');
const assert = require('node:assert');
const Module = require('node:module');

class FakeDevice {
  constructor(answer) { this.answer = answer; this.queue = []; this.sent = []; this.feature = []; }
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
const lightspeed = require('../src/main/hid/drivers/lightspeed');
const { crc16Xmodem } = require('../src/main/hid/drivers/barracuda-x');
const g435 = require('../src/main/hid/drivers/logitech-g435');
Module._load = load;

const hx = (t) => t.trim().split(/\s+/).map((b) => parseInt(b, 16));
let paths = 0;
// Finds the driver as the app does and reads the device through it. answer(request, path index) -> frames.
function setup(vendorId, productId, channels, answer) {
  const list = [].concat(channels).map((c) => {
    const path = `30a-${paths++}`;
    devices.set(path, new FakeDevice(answer));
    return { path, ...c };
  });
  const device = { id: `${vendorId}:${productId}:t${paths}`, vendorId, productId, product: '', channels: list };
  const driver = detectDriver(device);
  assert.ok(driver, `no driver for ${vendorId.toString(16)}:${productId.toString(16)}`);
  return { read: () => driver.readBattery(device), sent: list.map((c) => devices.get(c.path).sent), driver };
}
const read = (...args) => setup(...args).read();
const frame = (bytes, length = 64) => pad(Array.isArray(bytes) ? bytes : hx(bytes), length);

const CENTURION = { usagePage: 0xffa0, usage: 1, interface: 3 };
const viaBridge = (index, level) => (q) => (q[7] === 0x05
  ? [frame('50 23 03 00 03 1a'), frame(`50 23 0b 00 03 10 00 06 00 00 0a ${index} 00 03`)]
  : q[9] === parseInt(index, 16) ? [frame(`50 23 0b 00 03 10 00 06 00 ${index} 0a ${level}`)] : []);

test('Logitech G PRO X 3 and ASTRO A20 X through their receivers', async () => {
  assert.deepEqual(await read(0x046d, 0x0b45, CENTURION, viaBridge('05', '5c 5a 00')), { capacity: 92, charging: false });
  assert.deepEqual(await read(0x046d, 0x0b35, { ...CENTURION, interface: 5 }, viaBridge('06', '4e 50 00')), { capacity: 78, charging: false });
  for (const gone of ['50 23 05 00 03 00 00 00', '50 23 05 00 ff 03 1a 05']) {
    await assert.rejects(read(0x046d, 0x0b45, CENTURION, () => [frame(gone)]), /headset is off/);
    await assert.rejects(read(0x046d, 0x0b18, CENTURION, () => [frame(gone)]), /headset is off/);
  }
});

test('Logitech G522 and ASTRO A20 X on their cable have no bridge', async () => {
  const answer = (index, level) => (q) => (q[4] === 0 ? [frame(q), frame(`50 23 06 00 00 0a ${index} 00 03`)] : q[4] === parseInt(index, 16) ? [frame(`50 23 06 00 ${index} ${level}`)] : []);
  assert.deepEqual(await read(0x046d, 0x0b19, CENTURION, answer('05', '0a 43 46 02')), { capacity: 67, charging: true });
  assert.deepEqual(await read(0x046d, 0x0b2e, CENTURION, answer('06', '0a 46 46 02')), { capacity: 70, charging: true });
  // G HUB's own answer (software id 0b) isn't ours
  assert.equal(table.find({ vendorId: 0x046d, productId: 0x0b19 }).steps[1].parse(frame('50 23 06 00 05 0b 43 46 02'), 0x0b19, { _battery: 5 }), null);
  assert.equal(familyOf({ vendorId: 0x046d, productId: 0x0b19 }, 'tabled').key, familyOf({ vendorId: 0x046d, productId: 0x0b18 }, 'tabled').key);
});

test('Logitech G325: the battery index is looked up, the fixed one is the fallback', async () => {
  assert.deepEqual(await read(0x046d, 0x0b21, CENTURION, viaBridge('08', 'b4 48 01')), { capacity: 72, charging: true });
});

test('ASTRO A50 X reads like the A50 Gen 5', async () => {
  assert.deepEqual(await read(0x046d, 0x0b0b, { usagePage: 0xff32, usage: 0x74 }, () => [frame('02 0c 06 00 06 0c 5f 00 01')]), { capacity: 95, charging: true });
});

test('Logitech receivers with two devices are split, those with one can name their unit', () => {
  const channels = [{ usagePage: 0xff00, usage: 1 }, { usagePage: 0xff00, usage: 2 }];
  for (const productId of [0xc54d, 0xc545]) assert.equal(lightspeed.isTarget({ vendorId: 0x046d, productId, channels }), true);
  for (const productId of [0xc541, 0xc53d]) assert.equal(lightspeed.isSingleReceiver({ vendorId: 0x046d, productId }), true);
});

test('Logitech G435 (0adf): the session is closed, a silent headset is left alone', async () => {
  // the CRC, against a captured report of the same framing
  const captured = pad(hx('02 80 07 00 00 50 41 06 06 01 00 31'), 64);
  assert.equal(crc16Xmodem(captured), 0x5df6);
  const channel = { usagePage: 0xff00, usage: 1 };
  const answer = (q) => (q[1] === 0x80 && q[7] === 0x06 && q[11] === 0x31 ? [frame([0x80, 0x0c, 0, 0, 0x00, 0x07, 0x00, 0x06, q[8], 0x00, 0x3c, 0x0f])] : []);
  const on = setup(0x046d, 0x0adf, channel, answer);
  assert.equal(on.driver.id, 'logitech-g435');
  assert.deepEqual(await on.read(), { capacity: 70, charging: null, voltageMv: 3900 });
  assert.deepEqual(on.sent[0].at(-1).slice(1, 3), [0x85, 0x01]);
  assert.equal(on.sent[0].at(-1)[5], 0x02);
  const off = setup(0x046d, 0x0adf, channel, () => []);
  await assert.rejects(off.read(), /headset is off/);
  const asked = off.sent[0].length;
  await assert.rejects(off.read(), /headset is off/);
  assert.equal(off.sent[0].length, asked, 'not asked again straight away');
  assert.equal(g435.parseVoltage(hx('00 07 00 06 05 00 72 0f'), 4), null, 'another question\'s answer');
});

const valkyrie = (level, charging) => (q) => (q[10] === 0x21 ? [frame([2, 2, 0x60, 0, 0, 0, 5, 0, 0, q[9], 0x21, 1, 1, level])]
  : q[10] === 0x2a ? [frame([2, 2, 0x60, 0, 0, 0, 5, 0, 0, q[9], 0x2a, 1, 1, charging])] : []);

test('Razer headsets on known frames: BlackShark V3 for consoles, Kraken V4 Pro hub, Kraken Kitty V3 Pro', async () => {
  const page = { usagePage: 0xff14, usage: 1, interface: 5 };
  for (const [pid, domain] of [[0x0a55, 0x80], [0x0a58, 0x80], [0x101b, 0x80], [0x0a4e, 0], [0x0a51, 0], [0x101c, 0], [0x101f, 0], [0x0588, 0x80], [0x0587, 0]]) {
    const d = setup(0x1532, pid, page, valkyrie(64, 1));
    assert.deepEqual(await d.read(), { capacity: 64, charging: true });
    assert.equal(d.sent[0][0][9], domain, pid.toString(16));
  }
  // the hub pushes link frames between the answers
  const hub = (q) => [frame([2, 2, 0x60, 0, 0, 0, 5, 0, 0, 0x80, 0x20, 2, 1, 1]), ...valkyrie(33, 0)(q)];
  assert.deepEqual(await read(0x1532, 0x0568, { usagePage: 0xff00, usage: 1, interface: 4 }, hub), { capacity: 33, charging: false });
});

test('Razer BlackShark V3 X for consoles and Barracuda V2 X', async () => {
  const answer = (q) => { const r = frame([7, 2, 3, 0, 0, 0, 2, 7, q[8], 0, q[8] === 0x80 ? 88 : 1]); r[62] = r.slice(3, 61).reduce((x, b) => x ^ b, 0); return r; };
  for (const pid of [0x0a5b, 0x0a54, 0x1021, 0x1022, 0x05b2, 0x05b3]) {
    assert.deepEqual(await read(0x1532, pid, { usagePage: 0xff82, usage: 1 }, answer), { capacity: 88, charging: true });
  }
});

test('Razer Barracuda V2 Pro: Airoha class frames', async () => {
  const d = setup(0x1532, 0x0592, { usagePage: 0xff00, usage: 1, interface: 3 }, (q) => [frame([2, 2, 0x60, 0, 0, 0, 2, q[7], q[8], 0, q[8] === 0x80 ? 73 : q[8] === 0x84 ? 4 : 1])]);
  assert.deepEqual(await d.read(), { capacity: 73, charging: true });
  assert.deepEqual(d.sent[0][1].slice(0, 9), hx('02 00 60 00 00 00 00 07 80'));
  assert.equal(d.sent[0][1][62], 0x87);
});

test('Razer Hammerhead V3 earbuds: the lower linked bud', async () => {
  const buds = (link, left, right) => (q) => (q[7] === 0x18 ? frame([2, 2, 2, 0, 0, 0, 3, 0x18, 0x9a, 1, link]) : frame([2, 2, 3, 0, 0, 0, 2, 7, 0x80, left, right]));
  const channel = { usagePage: 0xff82, usage: 1, interface: 0 };
  const d = setup(0x1532, 0x0a64, channel, buds(3, 0x5e, 0x50));
  assert.deepEqual(await d.read(), { capacity: 80, charging: null });
  assert.equal(d.sent[0][0][62], 0x82);
  assert.equal(d.sent[0][1][62], 0x87);
  assert.deepEqual(await read(0x1532, 0x0a64, channel, buds(1, 0x5e, 0x10)), { capacity: 94, charging: null });
  await assert.rejects(read(0x1532, 0x0a61, channel, buds(0, 0xff, 0xff)), /headset is off/);
});

test('Razer Barracuda Pro and 2.4: remote mode on, level, cable, remote mode off', async () => {
  const answer = (q) => (q[5] === 0x08 ? [frame([1, 0x80, 14, 0x50, 0x49, 8, 0, 0, 0, 0, 0, 4, 0, q[8], 1, 1, q[8] === 0x21 ? 57 : 1])] : []);
  const d = setup(0x1532, 0x053a, { usagePage: 0xff00, usage: 0, interface: 3 }, answer);
  assert.deepEqual(await d.read(), { capacity: 57, charging: true });
  const sent = d.sent[0].map((r) => r.slice(0, 11));
  assert.deepEqual(sent[0], hx('01 80 07 50 41 0e 08 02 e1 01 00'));
  assert.deepEqual(sent[2], hx('01 80 08 50 41 08 08 03 21 00 00'));
  assert.deepEqual(sent.at(-1), hx('01 80 07 50 41 0e 08 02 e1 00 00'));
  for (const pid of [0x0583, 0x0584, 0x0a49]) {
    const newer = setup(0x1532, pid, { usagePage: 0xff00, usage: 1, interface: 3 },
      (q) => (q[7] === 0x08 ? [frame([2, 14, 0x50, 0x49, 8, 0, 0, 0, 0, 0, 4, 0, q[10], 1, 1, q[10] === 0x21 ? 75 : 0])] : []));
    assert.deepEqual(await newer.read(), { capacity: 75, charging: false });
    assert.deepEqual(newer.sent[0][2].slice(0, 11), hx('02 80 08 00 00 50 41 08 00 03 21'));
  }
  assert.equal(setup(0x1532, 0x054e, { usagePage: 0xff00, usage: 1 }, () => []).driver.id, 'barracuda-x');
});

test('Razer mice and keyboards from Synapse\'s manifests pair with their cable', () => {
  const pairs = [[0x02c9, 0x02cc], [0x02b4, 0x02b3], [0x02c2, 0x02c4], [0x027b, 0x0277], [0x02f5, 0x02f4], [0x00f0, 0x00ef], [0xb00b, 0xb00a]];
  for (const [wireless, wired] of pairs) {
    const a = familyOf({ vendorId: 0x1532, productId: wireless }, 'razer');
    const b = familyOf({ vendorId: 0x1532, productId: wired }, 'razer');
    assert.equal(a.key, b.key);
    assert.deepEqual([a.cable, b.cable], [false, true]);
  }
  for (const pid of [0xb005, 0xb007]) assert.equal(detectDriver({ vendorId: 0x1532, productId: pid, product: '', channels: [] }).id, 'razer');
});

test('SteelSeries: Arctis Pro Wireless, Nova 4, and the new ids of known headsets', async () => {
  const base = { usagePage: 0xff00, usage: 1, interface: 0 };
  assert.deepEqual(await read(0x1038, 0x1290, base, (q) => [frame(q[1] === 0x41 ? '04 02' : '02 00')]), { capacity: 50, charging: null });
  await assert.rejects(read(0x1038, 0x1290, base, () => [frame('02 02')]), /headset is off/);
  const nova = { usagePage: 0xffc0, usage: 1, interface: 3 };
  assert.deepEqual(await read(0x1038, 0x12f2, nova, () => [frame('b0 03 03 01')]), { capacity: 75, charging: true });
  await assert.rejects(read(0x1038, 0x12f6, nova, () => [frame('b0 02 04 03')]), /headset is off/);
  assert.deepEqual(await read(0x1038, 0x2317, nova, () => [frame('b0 01 01 03 03 0c 56 0a')]), { capacity: 12, charging: false });
  assert.deepEqual(await read(0x1038, 0x22ab, nova, () => [frame('b0 03 40 03')]), { capacity: 64, charging: false });
  for (const pid of [0x2270, 0x2246]) assert.deepEqual(await read(0x1038, pid, nova, () => [frame('01 b0 00 00 00 00 1f 00 00 00 00 00 00 00 08 08')]), { capacity: 31, charging: false });
  assert.deepEqual(await read(0x1038, 0x1626, nova, () => [frame('92 8b')]), { capacity: 50, charging: true });
  assert.deepEqual(await read(0x1038, 0x1882, { usagePage: 0xffc0, usage: 1, interface: 2 }, () => [frame('92 00 4b 00 64')]), { capacity: 75, charging: null });
});

test('HyperX headsets: Stinger 3, MIX 2, Alpha on Kingston dongles', async () => {
  const page = { usagePage: 0x01c0, usage: 1, interface: 3 };
  for (const pid of [0x01c6, 0x03c6, 0x0dc5, 0x0fae]) {
    assert.deepEqual(await read(0x03f0, pid, page, () => [frame('0c 02 03 01 00 06 2a 0e d8')]), { capacity: 42, charging: null });
    await assert.rejects(read(0x03f0, pid, page, () => [frame('0c 02 03 01 00 06 ff ff ff')]), /headset is off/);
  }
  const alpha = (q) => [frame([0x21, 0xbb, q[2], q[2] === 0x0b ? 66 : q[2] === 0x03 ? 2 : 0], 31)];
  for (const pid of [0x1743, 0x1765]) assert.deepEqual(await read(0x0951, pid, { usagePage: 0xff00, usage: 1 }, alpha), { capacity: 66, charging: false });
});

test('HyperX mice: Haste Wireless, Haste 2 Mini and S, Saga Pro, the Dart under HP', async () => {
  const ff00 = { usagePage: 0xff00, usage: 1 };
  assert.deepEqual(await read(0x03f0, 0x028e, ff00, () => [frame('51 00 00 09 3c 01')]), { capacity: 60, charging: true });
  await assert.rejects(read(0x03f0, 0x028e, ff00, () => [frame('51 00 02 ec 05')]), /not answering/);
  assert.deepEqual(await read(0x03f0, 0x068e, ff00, () => [frame('51 00 00 03 3c 02')]), { capacity: 60, charging: false });
  const universal = (linked) => (q) => [frame(q[0] === 0x52 ? [0x53, 1, linked] : hx('51 02 2f 00 1c 00 e8 0e'))];
  for (const [pid, channel] of [[0x0bb8, { usagePage: 0xff90, usage: 0xff00 }], [0x0da0, ff00], [0x06bf, ff00], [0x0299, ff00]]) {
    assert.deepEqual(await read(0x03f0, pid, channel, universal(1)), { capacity: 47, charging: false });
    await assert.rejects(read(0x03f0, pid, channel, universal(0)), /mouse is off/);
  }
  // on the cable there is no radio link to ask about
  for (const [pid, channel] of [[0x0ab8, { usagePage: 0xff90, usage: 0xff00 }], [0x0ba0, ff00], [0x04bf, { usagePage: 0xff13, usage: 1 }], [0x0f97, ff00]]) {
    assert.deepEqual(await read(0x03f0, pid, channel, universal(0)), { capacity: 47, charging: false });
  }
});

test('HyperX Cloud Stinger Core: NGENUITY\'s curves', () => {
  const [, level] = table.find({ vendorId: 0x0951, productId: 0x170b }).steps;
  const reply = (state, mv) => frame([0xff, 0x12, 5, 0xfe, 0, 0, 0, 0, 0, state, 0, mv & 0xff, mv >> 8]);
  assert.equal(level.parse(reply(3, 3785)).capacity, 50);
  assert.deepEqual(level.parse(reply(5, 3946)), { capacity: 50, charging: true, voltageMv: 3946 });
  assert.equal(level.parse(reply(6, 4000)).capacity, 100);
});

test('HyperX Instant Pair: the connected headset behind it', async () => {
  const slots = (state) => frame([0x71, 2, 0, ...hx('00 01 f0 03 bf 01 00 00'), ...hx(`01 0${state} f0 03 be 05 00 00`), ...hx('02 00 00 00 00 00 00 00')]);
  const channels = [{ usagePage: 0xff90, usage: 0xff00 }, { usagePage: 0xffa0, usage: 0xff00 }];
  const d = setup(0x03f0, 0x01bf, channels, (q) => (q[0] === 0x70 ? [slots(1)] : q[1] === 0x42 ? [frame([0x51, 0x42, 62, 0])] : []));
  assert.deepEqual(await d.read(), { capacity: 62, charging: false, model: 'HyperX Cloud III S Wireless' });
  await assert.rejects(read(0x03f0, 0x01bf, channels, () => [slots(0)]), /headset is off/);
});

test('every new id is asked about until an owner confirms it', () => {
  for (const id of ['046d:0b45', '1532:053a', '1038:1290', '03f0:028e']) {
    const [vendor, product] = id.split(':').map((h) => parseInt(h, 16));
    assert.equal(isUnconfirmed(`${vendor}:${product}:`), true, id);
  }
});

// The check of 2026-12-23: what each device answers while asleep, off, charging or to somebody else's
// question (it started with issue #601: a sleeping HyperX Cloud III shown at 0 %). The bytes come from
// owners' scans and the projects named in table.js.
const test = require('node:test');
const assert = require('node:assert');
const Module = require('node:module');

class FakeDevice {
  constructor(answer) { this.answer = answer; this.queue = []; this.sent = []; }
  async read() { return Buffer.from(this.queue.shift() || []); }
  async write(bytes) { this.sent.push(Array.from(bytes)); this.queue.push(...(this.answer(Array.from(bytes)) || [])); return bytes.length; }
  async close() {}
}
const devices = new Map();
const load = Module._load;
Module._load = function (request, ...rest) {
  if (request === 'node-hid') return { HIDAsync: { open: async (path) => devices.get(path) } };
  return load.call(this, request, ...rest);
};
const table = require('../src/main/hid/drivers/table');
const tabled = require('../src/main/hid/drivers/tabled');
const { pad } = require('../src/main/hid/drivers/exchange');
const { familyOf } = require('../src/main/hid/cable');
Module._load = load;

const entry = (vendorId, productId) => table.find({ vendorId, productId });
const step = (vendorId, productId, i = 0) => (bytes, reading = {}) => entry(vendorId, productId).steps[i].parse(pad(bytes, 64), productId, reading);
const off = (result) => assert.equal(result && result.offline, true);
let paths = 0;
function read(vendorId, productId, channel, answer) {
  const path = `states-${paths++}`;
  devices.set(path, new FakeDevice(answer));
  return tabled.readBattery({ vendorId, productId, product: '', channels: [{ path, ...channel }] });
}

test('HyperX Cloud III: the zeros of a sleeping headset are no reading, charging is asked (#601)', async () => {
  for (const pid of [0x05b7, 0x0c9d, 0x0fcc, 0x0995, 0x0795, 0x069f]) {
    const level = step(0x03f0, pid);
    assert.equal(level([0x66, 0x89, 0, 0, 0]), null);
    assert.deepEqual(level([0x66, 0x89, 0x0f, 0xcf, 0x5a]), { capacity: 90 });
    assert.deepEqual(level([0x66, 0x89, 0x0e, 0xd7, 0x30]), { capacity: 48 });
    const charging = step(0x03f0, pid, 1);
    assert.deepEqual(charging([0x66, 0x8a, 1]), { charging: true });
    assert.deepEqual(charging([0x66, 0x8a, 2]), { charging: false });
    assert.equal(charging([0x66, 0x8a, 0]), null, 'the same bytes as our own question');
  }
  const channel = { usagePage: 0xff13, usage: 1 };
  await assert.rejects(read(0x03f0, 0x0c9d, channel, (q) => (q[1] === 0x89 ? [[0x66, 0x89, 0, 0, 0]] : [])), /headset is not answering/);
  // zeros first, then the real answer; the charging question stays unanswered
  assert.deepEqual(await read(0x03f0, 0x0c9d, channel, (q) => (q[1] === 0x89 ? [[0x66, 0x89, 0, 0, 0], [0x66, 0x89, 0x0f, 0xcf, 0x5a]] : [])),
    { capacity: 90, charging: null });
  assert.deepEqual(await read(0x03f0, 0x0c9d, channel, (q) => (q[1] === 0x89 ? [[0x66, 0x89, 0x0f, 0xcf, 0x5a]] : [[0x66, 0x8a, 1]])),
    { capacity: 90, charging: true });
});

test('other HyperX headsets: zeros are no reading, charging is asked', () => {
  for (const pid of [0x0696, 0x018b, 0x0d93]) {
    assert.equal(step(0x03f0, pid)([0x06, 0xff, 0xbb, 0x02, 0, 0, 0, 0]), null);
    assert.equal(step(0x03f0, pid)([0x06, 0xff, 0xbb, 0x02, 0, 0, 0, 0xff]), null);
    assert.deepEqual(step(0x03f0, pid)([0x06, 0xff, 0xbb, 0x02, 0, 0x0f, 0x12, 0x3e]), { capacity: 62 });
  }
  assert.equal(step(0x03f0, 0x06be)([0x0c, 0x02, 0x03, 0x01, 0x00, 0x06, 0, 0]), null);
  assert.deepEqual(step(0x03f0, 0x06be)([0x0c, 0x02, 0x03, 0x01, 0x00, 0x06, 89]), { capacity: 89 });
  off(step(0x03f0, 0x06be)([0x0c, 0x02, 0x03, 0x01, 0x00, 0x06, 0xff]));
  assert.deepEqual(step(0x03f0, 0x06be, 1)([0x0c, 0x02, 0x03, 0x01, 0x00, 0x48, 1]), { charging: true });
  assert.deepEqual(step(0x0951, 0x16ea, 1)([0x0b, 0x00, 0xbb, 0x03, 1]), { charging: true });
  assert.equal(step(0x0951, 0x16ea, 1)([0x0b, 0x00, 0xbb, 0x03, 0]), null);
  for (const [vid, pid] of [[0x0951, 0x16c4], [0x03f0, 0x0e90]]) {
    const flight = entry(vid, pid).steps[0].parse;
    assert.equal(flight(pad([], 20)), null);
    assert.equal(flight(pad([0x0b, 0x00, 0xbb, 0x01, 0x03], 20)), null);
    assert.equal(typeof flight(pad([0, 0, 0, 0x0f, 0x3c], 20)).capacity, 'number');
  }
  // Cloud Core and Stinger Core: 1 on, 3 off
  off(step(0x0951, 0x170b)([0xff, 0x0c, 0x05, 0, 0, 0, 0, 0, 0, 0, 0, 3, 0x0e]));
  assert.deepEqual(step(0x0951, 0x170b)([0xff, 0x0c, 0x05, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0x0e]), {});
  assert.equal(entry(0x0951, 0x170b).steps[0].optional, true);
});

test('HyperX mice: the Haste 2 on its cable is not off, the Dart has no 5 %', () => {
  const cable = entry(0x03f0, 0x0d97);
  assert.equal(cable.wired, true);
  assert.equal(cable.steps.length, 1);
  assert.deepEqual(step(0x03f0, 0x0d97)([0x51, 0x02, 80, 1]), { capacity: 80, charging: true });
  assert.equal(familyOf({ vendorId: 0x03f0, productId: 0x0d97 }, 'tabled').key, familyOf({ vendorId: 0x03f0, productId: 0x0f98 }, 'tabled').key);
  off(step(0x03f0, 0x0f98)([0x53, 0x01, 0]));
  assert.equal(step(0x0951, 0x16e1)([0x51, 0x00, 0x02, 0xec, 0x05]), null);
  assert.deepEqual(step(0x0951, 0x16e1)([0x51, 0x00, 0x00, 0x03, 0x45, 0x00, 0x0f]), { capacity: 69, charging: false });
});

test('SteelSeries Arctis: off, and answers to another question', async () => {
  const nine = step(0x1038, 0x12c2);
  off(nine([0xaa, 0x03, 0x01, 0x9c]));
  off(nine([0x55, 0, 0, 0, 0]));
  assert.equal(nine([0xaa, 0x01, 0x01, 0x77, 0x00]).capacity, 35);
  const seven = [step(0x1038, 0x12ad), step(0x1038, 0x12ad, 1)];
  assert.deepEqual(seven[0]([0x06, 0x14, 0x03]), {});
  off(seven[0]([0x06, 0x14, 0x01]));
  assert.equal(seven[1]([0x06, 0x14, 0x03]), null);
  assert.deepEqual(seven[1]([0x06, 0x18, 0x4c]), { capacity: 76 });
  off(seven[1]([0x06, 0x18, 0x00]));
  assert.equal(entry(0x1038, 0x1260).steps.length, 1);
  assert.equal(step(0x1038, 0x12b3)([0x06, 0x14, 0x03]), null);
  assert.deepEqual(step(0x1038, 0x12b3)([0x06, 0x12, 0x03, 0x40]), { capacity: 64 });
  // a dongle that doesn't answer the link question is read as before
  assert.deepEqual(await read(0x1038, 0x12ad, { usagePage: 0xff43, usage: 0x0202, interface: 5 }, (q) => (q[1] === 0x18 ? [[0x06, 0x18, 0x4c]] : [])),
    { capacity: 76, charging: null });
});

test('SteelSeries Nova: with the headset off the dongle repeats the last level, and pushes messages of its own', () => {
  off(step(0x1038, 0x22a1)([0xb0, 0x02, 0x50, 0x03]));
  assert.deepEqual(step(0x1038, 0x22a1)([0xb0, 0x03, 0x50, 0x03]), { capacity: 80, charging: false });
  assert.equal(step(0x1038, 0x22a1)([0xb9, 0x03]), null);
  assert.equal(step(0x1038, 0x2232)([0xb9, 0x03]), null);
  off(step(0x1038, 0x2232)([0xb0, 0x01, 0, 0, 0]));
  off(step(0x1038, 0x2269)([0xb0, 0x02, 0x00, 0x40, 0x00]));
  assert.deepEqual(step(0x1038, 0x2269)([0xb0, 0x03, 0x00, 0x1b, 0x00]), { capacity: 27, charging: false });
  assert.equal(step(0x1038, 0x220e)([0xb9, 0x03]), null);
  off(step(0x1038, 0x220e)([0xb0, 0x02, 0x03, 0x03]));
  assert.equal(step(0x1038, 0x12e0)([0x06, 0xb0]), null);
  // Nova Pro Omni: 8 linked, 4 paired but off
  const omni = [0x01, 0xb0, 0, 0x02, 0x01, 0, 0x11, 0x64, 0x08, 0x01, 0x02, 0x01, 0x02, 0, 0x08, 0x08, 0x03];
  assert.equal(step(0x1038, 0x2290)(omni).capacity, 17);
  off(step(0x1038, 0x2290)(omni.map((b, i) => (i === 14 ? 0x04 : b))));
  assert.equal(step(0x1038, 0x2244)(omni.map((b, i) => (i === 14 ? 0x04 : b))).capacity, 17);
});

test("SteelSeries mice: only the answer to our own question counts, 40 FF is the mouse being away", () => {
  const aerox = step(0x1038, 0x1838), cable = step(0x1038, 0x183a), rival = step(0x1038, 0x1830);
  for (const other of [[0xaa, 0x01, 0, 0, 0, 0, 0x02], [0x61, 0, 0x31, 0x31], [0x69, 0, 0x01], [0x11, 0]]) {
    assert.equal(aerox(other), null);
    assert.equal(cable(other), null);
  }
  off(aerox([0x40, 0xff, 0x01]));
  assert.deepEqual(aerox([0xd2, 0x15]), { capacity: 100, charging: false });
  assert.deepEqual(aerox([0xd2, 0x04]), { capacity: 15, charging: false });
  assert.deepEqual(cable([0x92, 0x95]), { capacity: 100, charging: true });
  assert.equal(rival([]), null);
  assert.equal(rival([0x61, 0x00, 0x31]), null);
  off(rival([0x40, 0xff, 0x01]));
  assert.deepEqual(rival([0x19, 0, 0]), { capacity: 25, charging: false });
  off(step(0x1038, 0x1726)([0x40, 0xff, 0x01]));
});

test('Corsair: a charging answer meant for iCUE is no 0 %, the SABRE v3 PRO is asked for charging', () => {
  const headset = step(0x1b1c, 0x2a02, entry(0x1b1c, 0x2a02).steps.length - 2);
  assert.equal(headset([0x01, 0x01, 0x02, 0x00, 0x02, 0x00]), null);
  assert.deepEqual(headset([0x01, 0x01, 0x02, 0x00, 0x70, 0x03]), { capacity: 88 });
  assert.equal(step(0x1b1c, 0x2b42)([0x01, 0, 0x01, 0x02, 0, 0x02, 0]), null);
  assert.deepEqual(step(0x1b1c, 0x2b42)([0x01, 0, 0x01, 0x02, 0, 0xac, 0x03]), { capacity: 94 });
  assert.deepEqual(step(0x1b1c, 0x2b43, 1)([0, 0, 0x01, 0x02, 0, 0x01, 0]), { charging: true });
  assert.deepEqual(step(0x1b1c, 0x2b42, 1)([0x01, 0, 0x01, 0x02, 0, 0x02, 0]), { charging: false });
});

test('Razer headsets: charging is asked, and the cable belongs to the dongle\'s card', () => {
  const charge = (domain, value) => { const f = pad([0x02, 0x02, 0x60, 0, 0, 0, 0x05, 0, 0, domain, 0x2a, 0x01, 0x01, value], 64); return f; };
  for (const pid of [0x0577, 0x057a, 0x0576, 0x0579, 0x101e, 0x0565, 0x056c]) {
    assert.deepEqual(step(0x1532, pid, 1)(charge(0x80, 1)), { charging: true });
    assert.deepEqual(step(0x1532, pid, 1)(charge(0x80, 0)), { charging: false });
    assert.equal(entry(0x1532, pid).steps[1].optional, true);
  }
  assert.deepEqual(step(0x1532, 0x056e, 1)(charge(0x00, 1)), { charging: true });
  for (const [dongle, cable] of [[0x0577, 0x0576], [0x0565, 0x056e]]) {
    const a = familyOf({ vendorId: 0x1532, productId: dongle }, 'tabled'), b = familyOf({ vendorId: 0x1532, productId: cable }, 'tabled');
    assert.equal(a.key, b.key);
    assert.equal(b.cable, true);
  }
  const wired = entry(0x1532, 0x0576).fallbackSteps[0];
  assert.equal(wired.request[9], 0x00);
  assert.deepEqual(wired.parse(pad([0x02, 0x02, 0x60, 0, 0, 0, 0x05, 0, 0, 0x00, 0x21, 0x01, 0x01, 0x23], 64)), { capacity: 35 });
});

test('ASUS Cetra SpeedNova: the lower earbud, either one charging', () => {
  const [level, charging] = [step(0x0b05, 0x1ad3), step(0x0b05, 0x1ad3, 1)];
  assert.deepEqual(level([0xcc, 0x12, 0x07, 0, 0, 0, 0x50, 0x0a, 0x64]), { capacity: 10 });
  off(level([0xcc, 0xff, 0xaa]));
  for (const bits of [1, 2, 3]) assert.deepEqual(charging([0xcc, 0x12, 0x08, 0, 0, bits]), { charging: true });
  assert.deepEqual(charging([0xcc, 0x12, 0x08, 0, 0, 0]), { charging: false });
});

test('SONiX keyboards: charging state 2 is charging too', () => {
  const info = (state) => { const f = pad([0x55, 0x10, 0x18], 64); f[25] = 50; f[26] = state; return f; };
  for (const pid of [0xfefc]) {
    for (const state of [1, 2]) assert.deepEqual(entry(0x0c45, pid).steps[0].parse(info(state)), { capacity: 50, charging: true });
    assert.deepEqual(entry(0x0c45, pid).steps[0].parse(info(0)), { capacity: 50, charging: false });
  }
});

test('Waizowl OGM 8K, Darmoshark: an answer whose bytes do not add up is still the level', () => {
  const f = pad([0x41, 0x00, 0x8c, 0x01, 0, 0, 0x1d, 0, 0x01, 0x03, 0x06], 64); f[63] = 0x2c;
  assert.deepEqual(entry(0x1915, 0x0728).steps[0].parse(f), { capacity: 29, charging: false });
  f[3] = 0x03;
  assert.deepEqual(entry(0x1915, 0x0728).steps[0].parse(f), { capacity: 29, charging: false });
  assert.equal(entry(0x1915, 0x0728).steps[0].parse(entry(0x1915, 0x0728).steps[0].request.slice(1)), null, 'our own question');
});

test('Delux M800: the 100 % it says on the charger does not replace the level', () => {
  const parse = entry(0x248a, 0x5b2f).steps[0].parse;
  const f = (level, state) => { const b = pad([0x0c, 0x01, 0x20], 33); b[18] = level; b[19] = state; return b; };
  assert.deepEqual(parse(f(53, 0)), { capacity: 53, charging: false });
  assert.deepEqual(parse(f(100, 1)), { capacity: 53, charging: true });
  assert.deepEqual(parse(f(100, 2)), { capacity: 100, charging: false });
});

test('Astro A50 Gen 5 and VAXEE: our own question and a write notice are not a level', () => {
  assert.equal(step(0x046d, 0x0b1c)([0x02, 0x0c, 0x03, 0x00, 0x06, 0x0c]), null);
  assert.equal(step(0x3057, 0x1001)([0x0e, 0xa5, 0x0b, 0x03, 0x01, 0x01]), null);
  assert.deepEqual(step(0x3057, 0x1001)([0x0e, 0xa5, 0x0b, 0x01, 0x01, 0x07]), { capacity: 35 });
  assert.equal(entry(0x3654, 0x6901).kind, 'headset');
});

test('a step that may stay unanswered or be refused does not lose the level', async () => {
  const level = { request: [1], timeoutMs: 40, parse: (f) => (f[0] === 7 ? { capacity: 50 } : null) };
  const silent = { request: [2], timeoutMs: 40, parse: () => null };
  const run = (steps) => {
    const path = `states-${paths++}`;
    devices.set(path, new FakeDevice((q) => (q[0] === 1 ? [[7]] : [])));
    return tabled.runSteps({ path }, { kind: 'headset' }, steps, 0);
  };
  assert.deepEqual(await run([level, { ...silent, optional: true }]), { capacity: 50, charging: null });
  await assert.rejects(run([level, silent]), /timeout/);
  await assert.rejects(run([{ ...level, optional: true, parse: () => null }]), /waiting for device/);
  await assert.rejects(run([{ ...level, optional: true, parse: () => ({ offline: true }) }, level]), /headset is off/);
});

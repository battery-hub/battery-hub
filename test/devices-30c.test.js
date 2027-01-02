// New devices for 3.0, part 3: mice and keyboards. The frames are the ones the sources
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
const rapoo = require('../src/main/hid/drivers/rapoo');
const gearhub = require('../src/main/hid/drivers/gearhub');
const akko = require('../src/main/hid/drivers/akko');
Module._load = load;

const hx = (t) => t.trim().split(/\s+/).map((b) => parseInt(b, 16));
let paths = 0;
// Finds the driver as the app does and reads the device through it. answer(request, path index) -> frames.
function setup(vendorId, productId, channels, answer) {
  const list = [].concat(channels).map((c) => {
    const path = `30c-${paths++}`;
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

const off = (promise, message = /off|not answering|asleep/) => assert.rejects(promise, message);
const page = (usagePage, usage, extra) => ({ usagePage, usage, interface: 1, ...extra });
const family = (vendorId, productId, driver = 'tabled') => familyOf({ vendorId, productId }, driver);

test('Compx-frame mice of Pulsar, G-Wolves, DAREU, HATOR, HECATE, Hitscan, ENDORFY and Endgame Gear', async () => {
  const reply = (q) => (q[1] === 0x04 ? [frame([8, 4, 0, 0, 0, 2, 50, 1, 0x0f, 0x17], 17)] : q[1] === 0x03 ? [frame([8, 3, 0, 0, 0, 1, 1], 17)] : []);
  for (const [vid, pid] of [[0x33e4, 0x3619], [0x260d, 0x1154], [0x379a, 0x3308], [0x35bb, 0xd018], [0x3770, 0x0200], [0x3299, 0x00a7]]) {
    const r = await read(vid, pid, page(0xff02, 2), reply);
    assert.deepEqual([r.capacity, r.charging], [50, true], pid.toString(16));
  }
  assert.equal((await read(0x3710, 0x5502, page(0xff02, 2), reply)).charging, true);
  assert.equal(detectDriver({ vendorId: 0x3710, productId: 0x5601, channels: [page(0xff05, 1)] }), null, 'only on its collection');
});

test('Ninjutso Sora V2 and Sprime PM1: 0 is full, a sleeping mouse is no reading', async () => {
  const ffa0 = page(0xffa0, 1);
  const reply = (level, charging, online) => () => frame([5, 0x15, 0, 0, 1, 0, 0, 4, 0, level, charging, 0, online], 32);
  assert.deepEqual(await read(0x1915, 0xae1c, ffa0, reply(64, 0, 1)), { capacity: 64, charging: false });
  assert.deepEqual(await read(0x1915, 0xad8c, ffa0, reply(0, 0, 1)), { capacity: 100, charging: false });
  assert.deepEqual(await read(0x1915, 0xae11, ffa0, reply(64, 1, 0)), { capacity: 64, charging: true });
  await off(read(0x1915, 0xae1c, ffa0, (q) => q), /not answering/);
  assert.equal(family(0x1915, 0xae11).key, family(0x1915, 0xae1c).key);
});

test('Finalmouse Starlight X: battery, charging and link frames on report 2', async () => {
  const ff00 = page(0xff00, 1);
  const answer = (frames) => (q) => (q[2] === 0xe0 ? frames : []);
  assert.deepEqual(await read(0x361d, 0x0300, ff00, answer([[2, 3, 0x25, 1, 1], [2, 5, 0x26, 3, 72, 0x74, 0x0e]])), { capacity: 72, charging: true });
  await off(read(0x361d, 0x0301, ff00, answer([[2, 3, 0x24, 1, 0]])), /off/);
});

test('Scyrox 395a: level, charging, and a mouse that is not connected', async () => {
  const f = (level, charging, linked) => () => [frame([8, 0x2e, 0, 0, level, charging, linked])];
  const at = page(0xff00, 2);
  const mouse = setup(0x395a, 0x0004, at, f(77, 0, 1));
  assert.deepEqual(await mouse.read(), { capacity: 77, charging: false });
  assert.equal(mouse.sent[0][0].length, 64);
  assert.equal(mouse.sent[0][0][63], 0x36);
  await off(read(0x395a, 0x0016, at, f(77, 0, 0)), /off/);
  await off(read(0x395a, 0x0004, at, (q) => [q]), /not answering/); // the question read back
  assert.equal(family(0x395a, 0x0003).cable, true);
});

test('Pulsar eS, X2 V3 on its cable, The Chosen X; VAXEE on its cable', async () => {
  const vaxee = (q) => frame([0x0e, 0xa5, q[2], 1, 1, q[2] === 0x0b ? 13 : 1]);
  assert.deepEqual(await read(0x3710, 0x5602, page(0xff05, 1), vaxee), { capacity: 65, charging: true });
  assert.deepEqual(await read(0x3710, 0x9604, page(0xff05, 1), vaxee), { capacity: 65, charging: true });
  assert.deepEqual(await read(0x3057, 0x1004, page(0xff05, 1), vaxee), { capacity: 65, charging: true });
  assert.equal(family(0x3057, 0x1010).key, family(0x3057, 0x1001).key);
  const fusion = (q) => frame([0, 1, 8, q[3], 1, 0, 0, q[3] === 0x81 ? 88 : 1], 65);
  assert.deepEqual(await read(0x3710, 0x3402, page(0xffff, 1), fusion), { capacity: 88, charging: true });
  assert.deepEqual(await read(0x3710, 0x5405, page(1, 0), () => [frame([0xa7]), frame([0xb4, 61, 0, 0, 0, 0, 0])]), { capacity: 61, charging: false });
  await off(read(0x3710, 0x5405, page(1, 0), () => [frame([0xa3])]), /off/);
});

test('G-Wolves: old protocol on receiver and cable, asleep, the Fenrir\'s two frames, and Hitscan', async () => {
  const at = page(0xffff, 1);
  const old = (q) => frame([0xa1, 2, 0x8f, q[4], 0, 72], 65);
  assert.deepEqual(await read(0x33e4, 0x5807, at, old), { capacity: 72, charging: false });
  assert.deepEqual(await read(0x33e4, 0x5808, at, old), { capacity: 72, charging: false });
  await off(read(0x33e4, 0x7913, at, () => frame([0xa0, 2, 0x8f], 65)), /off/);
  const newer = (q) => (q[6] === 0x83 ? frame([0xa1, 0, 2, 2, 0, 0x83, 1, 89], 65) : []);
  assert.deepEqual(await read(0x33e4, 0x3517, at, newer), { capacity: 89, charging: true });
  assert.deepEqual(await read(0x3770, 0x0300, at, newer), { capacity: 89, charging: true });
});

test('Darmoshark 8K, Waizowl TRIAINA and Keychron 4K share the Nordic frame', async () => {
  const at = page(0xff0a, 1);
  const sample = () => [frame('01 00 99 01 01 06 15 19 08 08 00 48')];
  assert.deepEqual(await read(0x1915, 0x0801, at, sample), { capacity: 72, charging: false });
  await off(read(0x1915, 0x0801, at, () => [frame('01 00 87 03 00')]), /off/);
  assert.deepEqual(await read(0x1915, 0x0734, at, () => [frame([0x41, 0, 0x8c, 1, 0, 3, 55])]), { capacity: 55, charging: true });
  assert.deepEqual(await read(0x1915, 0x0735, at, () => [frame([1, 0, 0x8c, 1, 0, 2, 100])]), { capacity: 100, charging: false });
  for (const pid of [0x0735, 0x0808, 0x073c]) assert.equal(family(0x1915, pid).key, family(0x1915, 0x0723).key);
  const triaina = (awake) => () => [frame([1, 0, 0x99, 1, awake, 0, 0x15, 0x19, 0, 0, 0, 61])];
  assert.equal((await read(0x1915, 0x3301, at, triaina(1))).capacity, 61);
  await off(read(0x1915, 0x3301, at, triaina(0)), /off/);
  assert.equal((await read(0x1915, 0x3302, at, triaina(1))).charging, true);
  assert.deepEqual(await read(0x3434, 0xd038, at, () => [frame([0x41, 0, 0x8c, 1, 0, 1, 80])]), { capacity: 80, charging: true });
  // the OGM's cable says 100 whatever the level is: charging, and the card keeps its last level
  await off(read(0x1915, 0x0726, at, () => [frame([1, 0, 0x8c, 1, 0, 1, 100])]), /waiting/);
  assert.equal(family(0x1915, 0x0726).cable, true);
});

test('AULA mice, SC580SE, ZOWIE EC-CW, HECATE G5M PRO, INZONE Mouse-A, Kone Pro Air, Mi Mouse 4 Pro', async () => {
  const aula = [0x0b, 0x81]; aula[17] = 1; aula[18] = 64; aula[19] = 0;
  assert.deepEqual(await read(0x38a6, 0x28f9, page(0xffa8, 2), () => [frame(Array.from(aula, (b) => b || 0))]), { capacity: 64, charging: true });
  const se = hx('0C 01 20 00 01 01 10 00 4D 30 35 37 70 01 00 25 56 02 4C 00 FF 01');
  assert.deepEqual(await read(0x248d, 0x5b5f, page(0xff00, 1), () => frame(se, 33)), { capacity: 76, charging: false });
  assert.deepEqual(await read(0x04a5, 0x8006, page(0xff01, 1), () => [frame('D0 0F 55 EC')]), { capacity: 85, charging: null, voltageMv: 4048 });
  assert.equal((await read(0x04a5, 0x8005, page(0x00ff, 1), () => [frame('D0 0F 55 EC')])).charging, true);
  await off(read(0x04a5, 0x8006, page(0xff01, 1), () => [frame('00 00 00 EC')]), /off/);
  const g5m = (level, state) => () => { const f = frame([0xa1, 2]); f.splice(26, 8, 2, 0x25, 1, level, 2, 0x26, 1, state); return [f]; };
  assert.deepEqual(await read(0x35bb, 0xd3f9, page(0xffa0, 2), g5m(60, 1)), { capacity: 60, charging: true });
  await assert.rejects(read(0x35bb, 0xd3f9, page(0xffa0, 2), g5m(0xbc, 1)), /waiting/);
  const inzone = (q) => [frame([0xa0, q[2], 1, 1, q[2] === 4 ? 2 : 1])];
  assert.deepEqual(await read(0x054c, 0x0faf, page(0xff90, 0xff00), inzone), { capacity: 65, charging: true });
  assert.deepEqual(await read(0x1e7d, 0x2c8e, page(0xff00, 1), () => [frame('90 0A 04 00 00 32 00 00 E4 0A 36')]), { capacity: 54, charging: false });
  await off(read(0x1e7d, 0x2c8e, page(0xff00, 1), () => [frame('90 0A 03')]), /off/);
  assert.equal((await read(0x2717, 0x50fc, page(0xff03, 0), () => [frame('16 02 01 2A')])).capacity, 42);
});

test('mice that only send: MCHOSE G3 and Rapoo; nothing yet means waiting, not a fault', async () => {
  const g3 = (stream) => { const c = { ...page(0xff02, 2), stream }; const path = `g3-${Math.random()}`; devices.set(path, new FakeDevice(() => [], stream)); return { id: path, vendorId: 0x258a, productId: 0x0138, product: 'Wireless Mouse', channels: [{ ...c, path }] }; };
  const run = (d) => detectDriver(d).readBattery(d);
  assert.deepEqual(await run(g3([[9, 0x0a, 3, 1], [9, 0x0a, 5, 80], [9, 0x0a, 5, 79]])), { capacity: 79, charging: false }); // the newest
  await off(run(g3([[9, 0x0a, 2, 0]])), /off/);
  await off(run(g3([])), /waiting/);
  assert.equal(table.find({ vendorId: 0x258a, productId: 0x0138, product: 'Gaming MS' }), null);
  const rx = (id) => ({ ...page(0xff00, id === 0x1874 ? 0x0e : 2), stream: [[0xbb, 0xb0, 1, 0x40, 6, 1, 0x58]] });
  for (const id of [0x185a, 0x1874]) assert.equal((await read(0x24ae, id, rx(id), () => [])).capacity, 88);
  const vt = { ...page(0xff00, 2), stream: [[7, 0x20, 3, 0x20, 3, 0x20, 3, 1, 25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x80]] };
  assert.deepEqual(await read(0x24ae, 0x1464, vt, () => []), { capacity: 25, charging: false });
  const se = frame([8, 0, 0, 0, 0, 0, 0, 2, 44], 32); se[18] = 0x80;
  assert.deepEqual(await read(0x24ae, 0x1a11, { ...page(0xff00, 0x0f), stream: [se] }, () => []), { capacity: 44, charging: true });
  const ultra = setup(0x24ae, 0x1472, page(0xff1c, 0x92), () => [frame([4, 0, 0, 0xad, 6, 0, 0, 0, 66, 1])]);
  assert.equal(ultra.driver.id, 'tabled');
  assert.deepEqual(await ultra.read(), { capacity: 66, charging: true });
});

test('ATK Holtek, VGN and MCHOSE mice on their cable', async () => {
  const holtek = (link) => (q) => (q[1] === 0x82 ? [[0x82, 1, 1, 1, 1, 1, 1, 0, 0x80 | 45, link]] : []);
  const holtekDevice = (pid, link) => {
    const path = `holtek-${pid}`; const d = new FakeDevice(holtek(link));
    d.sendFeatureReport = async function (b) { this.queue.push(...holtek(link)(Array.from(b))); return b.length; };
    devices.set(path, d);
    return { id: path, vendorId: 0x373b, productId: pid, channels: [{ path, ...page(0xff10, 1) }] };
  };
  const cable = holtekDevice(0x10d8, 0);
  assert.deepEqual(await detectDriver(cable).readBattery(cable), { capacity: 45, charging: true });
  const dongle = holtekDevice(0x1178, 0);
  await off(detectDriver(dongle).readBattery(dongle), /off/);
  assert.deepEqual(family(0x373b, 0x10ec, 'atkHoltek'), { key: family(0x373b, 0x10f0, 'atkHoltek').key, cable: true });
  assert.deepEqual(await read(0x391d, 0x1015, page(0xffff, 2), () => frame([0, 0, 71], 65)), { capacity: 71, charging: true });
  assert.equal(family(0x391d, 0x1015).key, family(0x391d, 0x1a04, 'gearhub').key);
  const m = await read(0x3837, 0x4018, page(0xff01, 1), () => [0x11, 0x06 ^ 0xff, ...[0, 0, 0, 0, 0, 0, 0, 0, 0, 58, 1, 0, 0].map((b) => b ^ 0xff)]);
  assert.deepEqual(m, { capacity: 58, charging: true });
  assert.ok(table.find({ vendorId: 0x3837, productId: 0x403c }));
});

test('RAWM: the 8K receiver, and a mouse on its cable without the channel byte', async () => {
  const text = (json) => { const body = Array.from(Buffer.from(json)).concat(0); return [0xff, 0xff, 0xff, 0xff, 0x02, body.length + 2, ...body]; };
  const report = (bytes, channel) => frame([...(channel ? [0xc0] : []), 0x80 | bytes.length, ...bytes]);
  const wired = await read(0x1915, 0x234a, page(0xff00, 1), (q) => ((q[2] & 0x0f) === 1 ? [report(text('{"battery":92,"chr":1}'))] : []));
  assert.deepEqual(wired, { capacity: 92, charging: true });
  const receiver = setup(0x1915, 0x2346, page(0xff00, 1), (q) => (q[1] === 0xc0 ? ((q[3] & 0x0f) === 1 ? [report(text('{"battery":80,"chr":0}'), true)] : []) : (q[2] & 0x0f) === 1 ? [report(text('{"n":"r"}'))] : []));
  assert.deepEqual(await receiver.read(), { capacity: 80, charging: false });
  assert.equal(family(0x1915, 0x234a, 'rawm').key, family(0x1915, 0x2346, 'rawm').key);
  assert.equal(family(0x1915, 0x2346, 'rawm').cable, false);
});

test('keyboards: AULA and AJAZZ on SONiX receivers and cable, Era75, DAREU, CHERRY, the MonsGeek M5W', async () => {
  const info = (q) => { if (q[1] !== 0xaa) return []; const f = frame([0x55, 0x10, q[3], q[4], q[5]]); f[25] = 63; f[26] = 2; return [f]; };
  const f68 = setup(0x0c45, 0xfefe, page(0xff68, 0x61), info);
  assert.deepEqual(await f68.read(), { capacity: 63, charging: true });
  assert.ok(f68.sent[0].every((q) => q[1] === 0xaa), 'never asked 20 01 on FF68');
  for (const pid of [0xfefc, 0xfefa]) assert.deepEqual(await read(0x0c45, pid, page(0xff68, 0x61), info), { capacity: 63, charging: true });
  assert.deepEqual(await read(0x38a6, 0x2768, page(0xff68, 0x61), info), { capacity: 63, charging: true });
  assert.equal(family(0x38a6, 0x2768).key, family(0x0c45, 0xfefc).key);
  const era = (q) => (q[1] === 0x11 ? [frame([0x11, 0x16, 0, 0, 0, 1, 0, 0, 90, 1], 32)] : []);
  assert.deepEqual(await read(0x6d66, 0x0784, page(0xff60, 0x61), era), { capacity: 90, charging: true });
  const tg = (slot) => (q) => (q[1] === slot ? frame([q[0], 2, 4, 7, 0x80, 0, 0, 1, 55, 100], 65) : []);
  assert.deepEqual(await read(0x260d, 0x0210, page(0x0c, 1), tg(0x10)), { capacity: 55, charging: true });
  assert.deepEqual(await read(0x260d, 0x0046, page(0x0c, 1), tg(0x00)), { capacity: 55, charging: true });
  const m5w = [0x00, 0x34, 0x34, 0x00, 0x01, 0x01, 0x01, 0x00];
  assert.deepEqual(gearhub.parseReply(m5w, 'keyboard'), { capacity: 52 });
  assert.deepEqual(gearhub.parseReply(m5w, 'mouse'), { offline: true });
  const path = 'cherry-lp'; const d = new FakeDevice((q) => (q[1] === 0x72 ? [frame([4, 0, 0, 0x1a, 3, 0, 0, 0, 81, 0])] : []));
  devices.set(path, d);
  const cherry = { id: path, vendorId: 0x046a, productId: 0x01b7, product: 'CHERRY Wireless Keyboard', channels: [{ path, ...page(0xff1c, 0x92) }] };
  assert.equal((await akko.readBattery(cherry)).capacity, 81);
});

test('HECATE G3 MAX dock: a 0 link byte with a level is a reading; on the G5 Max it is off', () => {
  const f = frame('D0 35 BB 0A 00 00 49 00');
  assert.deepEqual(table.find({ vendorId: 0x35bb, productId: 0xa22b }).steps[0].parse(f), { capacity: 73, charging: false });
  assert.deepEqual(table.find({ vendorId: 0x35bb, productId: 0xa00b }).steps[0].parse(f), { offline: true });
});

test('all of them are on the not-confirmed list', () => {
  for (const [v, p] of [[0x3710, 0x5502], [0x24ae, 0x1464], [0x1915, 0x2346], [0x38a6, 0x28f9], [0x379a, 0x3334], [0x0c45, 0xfefa], [0x3837, 0x4018], [0x260d, 0x1074]]) assert.ok(isUnconfirmed(`${v}:${p}:`), p.toString(16));
});

describe('devices for 3.0, part 3', { concurrency: true }, () => { for (const [name, fn] of cases) it(name, fn); });

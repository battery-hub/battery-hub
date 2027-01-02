// New devices for 3.0, part 4: headsets, earbuds, microphones and the Attack Shark cables. The frames are the ones the
// sources named in the drivers recorded, or (where nobody recorded any) built from the maker's own frame layout.
const { describe, it } = require('node:test');
const assert = require('node:assert');
const Module = require('node:module');

class FakeDevice {
  constructor(answer, stream) { this.answer = answer; this.queue = [...(stream || [])]; this.sent = []; this.feature = []; }
  async read() { if (!this.queue.length) await new Promise((r) => setTimeout(r, 5)); return Buffer.from(this.queue.shift() || []); }
  async write(bytes) { this.sent.push(Array.from(bytes)); this.queue.push(...(this.answer(Array.from(bytes)) || [])); return bytes.length; }
  async sendFeatureReport(bytes) { this.sent.push(Array.from(bytes)); this.feature = this.answer(Array.from(bytes)) || []; if (Array.isArray(this.feature[0])) this.queue.push(...this.feature); return bytes.length; }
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
Module._load = load;

const hx = (t) => t.trim().split(/\s+/).map((b) => parseInt(b, 16));
let paths = 0;
// Finds the driver as the app does and reads the device through it. answer(request, path index) -> frames.
function setup(vendorId, productId, channels, answer) {
  const list = [].concat(channels).map((c) => {
    const path = `30d-${paths++}`;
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
const audeze = require('../src/main/hid/drivers/audeze');
const same = (r, capacity, charging) => assert.deepEqual([r.capacity, r.charging], [capacity, charging]);

test('JBL Quantum 650 and 950: link first, then percent or bars', async () => {
  const jbl = (link, level) => (q) => [frame([0x86, 0, 0xdd, 1, 0, 1, 0, 3, 0, 0, 0, q[9], 0, 1, 0, q[9] === 0x35 ? link : level])];
  const ff12 = page(0xff12, 1);
  same(await read(0x0ecb, 0x2125, ff12, jbl(0xff, 0x03)), 50, false); // three bars of six
  same(await read(0x0ecb, 0x2127, ff12, jbl(0x80, 0xdc)), 92, true); // 92 %, charging
  same(await read(0x0ecb, 0x2127, ff12, jbl(0x80, 0x04)), 4, false); // this model speaks percent
  await off(read(0x0ecb, 0x2125, ff12, jbl(0x7f, 0x05)), /is off/);
  assert.deepEqual(family(0x0ecb, 0x2126), { key: 'family:JBL Quantum 650 Wireless', cable: true });
});

test('JBL Quantum 610 takes only the report it asked for', async () => {
  const by = (link) => { const d = setup(0x0ecb, 0x205c, page(0xff13, 1), () => []); d.link = link; return d; };
  const d = by(1);
  const dev = [...devices.values()].pop();
  dev.getFeatureReport = async (id) => Buffer.from(id === 0x68 ? [0x68, 1] : [0x49, 0x5a]);
  same(await d.read(), 90, null);
  dev.getFeatureReport = async () => Buffer.from([0x68, 0]);
  await off(d.read(), /is off/);
});

test('Astro A50 Gen 3: 72 only after the base refused 7C, also without report ids', async () => {
  const base = (link, unnumbered) => (q) => {
    if (unnumbered && q[0] !== 0) return refuse();
    const c = unnumbered ? q[2] : q[1];
    if (c === 0x54) return [frame([2, 2, 1, link])];
    if (c === 0x7c) return [frame([2, 1, 5, 0x48, 0x49])];
    return [frame([2, 2, 16, 2, 1, 5, 0, 2, 2, 5, 0, 2, 3, 5, 0, 2, 4, 0xc3, 0])];
  };
  const run = setup(0x9886, 0x0015, page(0xff32, 0x74), base(2));
  same(await run.read(), 67, true);
  assert.deepEqual(run.sent[0].map((s) => s[1]), [0x54, 0x7c, 0x72]);
  same(await read(0x9886, 0x0015, page(0xff32, 0x74), base(2, true)), 67, true);
  await off(read(0x9886, 0x0015, page(0xff32, 0x74), base(0)), /is off/);
  // a Gen 4 is never sent the 72
  const gen4 = setup(0x9886, 0x002d, page(0xff32, 0x74), (q) => [frame(q[1] === 0x54 ? [2, 2, 1, 2] : [2, 2, 1, 0x50])]);
  same(await gen4.read(), 80, false);
  assert.ok(!gen4.sent[0].some((s) => s[1] === 0x72));
});

test('Poly BT700, EPOS H3PRO and Jabra', async () => {
  const bt = setup(0x047f, 0x02e6, page(0xffa2, 3), (q) => (q[9] === 0x0a ? [frame([7, 1, 1, 0x10, 0x0a, 2, 0, 0, 3, 0x0a, 0x1a, 8, 11, 1, 0, 90])] : []));
  same(await bt.read(), 80, true);
  assert.ok(bt.sent[0].every((s) => s.length === 504));
  // the BTD 800's captured answer with the H3PRO's nodes
  const epos = (node) => () => [frame([1, 0xeb, 0xfe, 1, 0, 1, 0, node, 0, 6, 0, 0xf8, 0, 0x12, 0, 3, 0, 0x64, 0])];
  same(await read(0x1395, 0x0303, page(0xffff, 1), epos(4)), 100, null);
  same(await read(0x1395, 0x0101, page(0xffff, 1), epos(0)), 100, null);
  const jabra = setup(0x0b0e, 0x1142, page(0xff00, 1), (q) => [frame([5, 0, q[1], q[3], 0xca, 0x12, 2, 0, 0x5e])]);
  same(await jabra.read(), 94, false);
  assert.equal(jabra.sent[0][0][1], 1);
});

test('Kone XP Air: link check first, the captured reply; Syn Max Air in millivolts', async () => {
  const xp = (linked) => (q) => frame(q[2] === 0x44 ? '06 01 44 08 11 02 01 28' : [6, 0, 0, 8, 9, 0, 0, 0, 0, 0, 0, 0, 0, linked], 30);
  same(await read(0x10f5, 0x5017, page(0xff03, 0xff00), xp(1)), 40, false);
  await off(read(0x10f5, 0x5017, page(0xff03, 0xff00), xp(0)), /is off/);
  same(await read(0x1e7d, 0x2cb2, page(0xff03, 0xff00), xp(1)), 40, true);
  same(await read(0x1e7d, 0x3a3f, page(0xff00, 1), () => [frame([0x8a, 0x83, 6, 2, 5, 0, 0xd8, 0x0e, 0, 0, 1])]), 60, true);
});

test('Sony PULSE Explore: the lower earbud, and no level for another headset on the adapter', async () => {
  const adapter = (linked, name) => {
    const d = setup(0x054c, 0x0ecc, page(0xff01, 0x20), () => []);
    const dev = [...devices.values()].pop();
    const b0 = frame([0xb0]); b0[55] = 0xae;
    dev.getFeatureReport = async (id) => Buffer.from(id === 0x82 ? [0x82, linked] : id === 0xa0 ? [0xa0, ...Buffer.from(name)] : b0);
    return d.read();
  };
  assert.equal((await adapter(1, 'PULSE Explore')).capacity, 67);
  await off(adapter(0, 'PULSE Explore'), /is off/);
  await off(adapter(1, 'PULSE Elite'), / no battery level /);
});

test('HATOR headsets: both link layouts, and the acknowledgement skipped', async () => {
  const hator = (link) => (q) => (q[1] === 0x07 ? [frame(link)]
    : [frame([0xce, 0xea, 0x80, 0, 6, 0, 0xff, 1, 2, 0xfc, 7]), frame([0xce, 0xea, 0x80, 0, 8, 0, 0xff, 1, 4, 7, 0xc6, 0, 0, 0xaa])]);
  const ff05 = page(0xff05, 1);
  same(await read(0x379a, 0x6008, ff05, hator([0xce, 8, 0xaa, 0xcc, 0, 2, 1, 2, 2, 1, 0])), 70, true);
  same(await read(0x379a, 0x6608, ff05, hator([0xce, 9, 0xaa, 0xcc, 0, 2, 0, 1, 2, 2, 1])), 70, true);
  await off(read(0x379a, 0x6008, ff05, hator([0xce, 8, 0xaa, 0xcc, 0, 2, 1, 2, 2, 0, 0])), /is off/);
  // HATOR's CRC (poly A001, from 0) over <length> <command> gives the two bytes in the link question
  let crc = 0;
  for (const b of [0x01, 0x02]) { crc ^= b; for (let i = 0; i < 8; i++) crc = crc & 1 ? (crc >> 1) ^ 0xa001 : crc >> 1; }
  assert.deepEqual([crc & 0xff, crc >> 8], [0x80, 0x51]);
});

test('Akko Verge S9 Ultra: the CRC bytes of the owner\'s captures', async () => {
  const verge = setup(0x36eb, 0x1087, { usagePage: 0x0c, usage: 1, interface: 3 }, (q) => [frame(q[1] === 0x10 ? [2, 0x10, 1, 0, 1] : [2, 0x12, 1, 0, 0x3c])]);
  assert.equal((await verge.read()).capacity, 60);
  for (const s of verge.sent[0]) {
    let crc = 0xffff;
    for (const b of s.slice(0, 62)) { crc ^= b; for (let i = 0; i < 8; i++) crc = crc & 1 ? (crc >> 1) ^ 0x8005 : crc >> 1; }
    assert.deepEqual([crc >> 8, crc & 0xff], s.slice(62));
  }
});

test('55 65 headsets: ATK N9 V2, IQUNIX, AULA A9, Dark Project', async () => {
  const ff90 = page(0xff90, 1);
  const says = (...bytes) => () => [frame([0x55, 0x65, ...bytes])];
  same(await read(0x373b, 0x1262, ff90, says(80, 3)), 80, true);
  same(await read(0x3869, 0x771a, ff90, says(55, 2)), 55, false);
  await off(read(0x3869, 0x771a, ff90, says(0xfe, 0)), /is off/);
  same(await read(0x38a6, 0x001d, ff90, says(100, 4)), 100, true);
  const hs5 = { vendorId: 0x10d6, productId: 0xb011, product: 'DP-HS-1015', channels: [ff90] };
  assert.equal(table.find(hs5).name, 'Dark Project HS5 V2');
  assert.equal(table.find({ ...hs5, product: 'HATOR Phoenix' }), null);
  assert.equal(table.find(hs5).steps[0].parse(hx('55 65 01 1c')).capacity, 28);
});

test('HECATE, Edifier, iKF, VGN Siren and Fractal on its cable', async () => {
  const ff02 = page(0xff02, 2);
  assert.equal((await read(0x35bb, 0xa239, ff02, () => [frame('d0 35 bb 0a 00 01 55 00')])).capacity, 85);
  same(await read(0x35bb, 0xa221, ff02, () => [frame('d0 35 bb 0a 00 03 50 46')]), 70, false);
  same(await read(0x35bb, 0xa221, ff02, () => [frame('d0 35 bb 0a 00 01 d0 0a')]), 80, true); // only the left bud
  assert.equal((await read(0x2d99, 0xe049, page(0xff14, 1), () => [frame('2f bb ec d0 00 01 86 fe')])).capacity, 35);
  assert.equal((await read(0x38b1, 0x3411, page(0xff00, 1), () => [frame('03 55 80 00 05 00 ff 00 01 fe aa'), frame('03 55 80 00 08 00 ff 00 04 0c 5a 00 00 aa')])).capacity, 90);
  assert.equal((await read(0x391d, 0x0003, page(0x8c, 1), () => [pad([2, 0x0b, 1, 0, 6], 13)])).capacity, 70);
  const scape = frame([2, 0xf1, 0x21, 0]); scape[15] = 64; scape[23] = 1;
  same(await read(0x36bc, 0x2001, page(0xff00, 1), () => [scape]), 64, true);
});

test('Wireless microphones: the lower transmitter, off when neither is there', async () => {
  const a1 = (l, r) => () => frame([5, 3, 0xbb, 0xdd, 0x1f, 0, 6, l, r, 80, 55]);
  const lark = (l, r) => {
    const path = `hid#vid_3547&pid_0407&mi_00&col04#${l}${r}`;
    devices.set(path, new FakeDevice(a1(l, r)));
    return detectDriver({ vendorId: 0x3547, productId: 0x0407, channels: [{ usagePage: 0xff00, usage: 1, path }] })
      .readBattery({ vendorId: 0x3547, productId: 0x0407, channels: [{ usagePage: 0xff00, usage: 1, path }] });
  };
  assert.equal((await lark(1, 1)).capacity, 55);
  assert.equal((await lark(1, 0)).capacity, 80);
  const m2 = (l, r) => () => [frame([0x55, 0xbb, 0xdd, 0x10, 0x80, 0, 9, l, r, 40, 30])];
  assert.equal((await read(0x3547, 0x0007, page(0xff90, 1), m2(1, 0))).capacity, 40);
  await off(read(0x3547, 0x0007, page(0xff90, 1), m2(0, 0)), /is off/);
  const rode = (states) => (q) => { const f = frame([0x0a, q[1], states[q[1] - 0x0b] ? 0x41 : 0x4e]); f[25] = states[q[1] - 0x0b]; return [f]; };
  assert.equal((await read(0x19f7, 0x002a, page(0xff00, 1), rode([90, 72]))).capacity, 72);
  assert.equal((await read(0x19f7, 0x002a, page(0xff00, 1), rode([90, 0]))).capacity, 90);
  await off(read(0x19f7, 0x002a, page(0xff00, 1), rode([0, 0])), /is off/);
  const micro = (q) => [frame([2, 0x55, 0x41, q[2] === 1 ? 0x31 : 0, 2, 0, 0, 0, 0x23, 0, 66, 0, q[2]])];
  assert.equal((await read(0x19f7, 0x006a, page(0xff00, 1, { interface: 0 }), micro)).capacity, 66);
});

test('Inphic on the HS6219 receiver: the old level of a mouse that is off is not taken', async () => {
  const ff0f = page(0xff0f, 1);
  same(await read(0x32c2, 0x0027, ff0f, () => [frame('0e 20 00 00 00 00 00 00 64 8c', 32)]), 100, false);
  await off(read(0x32c2, 0x0027, ff0f, () => [frame('0e 20 00 00 00 00 00 00 64 0c', 32)]), /is off/);
});

test('Attack Shark: cables of the 1d57 mice, and the 373e R6, R8, M5 Ultra', async () => {
  const beken = require('../src/main/hid/drivers/beken');
  assert.deepEqual(beken.parseFrame([3, 0x08, 0x40, 3, 77], 0x2126), { capacity: 77, charging: true });
  assert.deepEqual(beken.parseFrame([3, 0x85, 0x40, 1, 7], 0x2055), { capacity: 70, charging: false });
  for (const id of [0x2126, 0xfa61, 0x22d6]) {
    assert.equal(detectDriver({ vendorId: 0x1d57, productId: id, channels: [page(0x0a, 0)] }).id, 'beken');
    assert.equal(family(0x1d57, id, 'beken').cable, true);
  }
  same(await read(0x373e, 0x0022, page(0xffff, 0), () => frame([0, 0xa1, 0, 2, 2, 0, 0x83, 1, 60], 65)), 60, true);
  assert.deepEqual(family(0x373e, 0x003a, 'sinowealth'), { key: 'family:Attack Shark R8', cable: true });
});

test('Switch pads of other makers', () => {
  for (const [vid, pid] of [[0x057e, 0x2017], [0x0e6f, 0x018c], [0x0f0d, 0x00f6]]) assert.equal(detectDriver({ vendorId: vid, productId: pid, channels: [page(1, 5)] }).id, 'nintendo');
  assert.notEqual((detectDriver({ vendorId: 0x0e6f, productId: 0x2009, channels: [page(1, 5)] }) || {}).id, 'nintendo');
});

test('Turtle Beach tunnel: a GSI text split over replies', () => {
  const replies = (text, size = 40) => text.match(new RegExp(`.{1,${size}}`, 'gs')).map((t) => frame([7, t.length, 0, ...Buffer.from(t)], 62));
  const gsi = (kvp) => `\x05\x5b..{"OR":"GSI","KVP":${JSON.stringify(kvp)}}`;
  assert.deepEqual(audeze.parseTunnel(replies(gsi({ 220: 'Stealth Pro II', 230: '1', 240: '85', 250: '1' }))), { capacity: 85, charging: true });
  assert.deepEqual(audeze.parseTunnel(replies(gsi({ 230: '1', 240: '100', 250: '0' })), false), { capacity: 100, charging: null });
  assert.deepEqual(audeze.parseTunnel(replies(gsi({ 230: '0', 240: '85' }))), { off: true });
  assert.equal(audeze.parseTunnel(replies('{"OR":"Inf","KVP":{"240":"85"}}')), null, 'another document');
  assert.equal(audeze.parseTunnel([frame([7, 60, 0, ...Buffer.from('{"OR":"GSI","KVP":{"230":"1","240":"8')], 62).slice(0, 40)]), null, 'cut in the middle of the number');
  // Swarm II's own requests, as captured (HaloBattery TurtleBeachProvider.Tables.cs)
  assert.equal(audeze.tunnelSteps('proII')[0].split(':')[0], '061800055a140002994801c04a0100000000000000610053496e66');
  assert.equal(audeze.tunnelSteps('proII')[1].split(':')[0], '061800055a14000299480144140400000000000000610053475349');
  assert.equal(audeze.tunnelSteps('stealth700')[1].split(':')[0], '060e00055a0a00029940010001b3475349');
  const two = [0, 1].map(() => audeze.tunnelSteps('stealth600')[0]);
  assert.notEqual(two[0], two[1]);
  assert.match(two[0], /^061600055a1200029948 ?01[0-9a-f]{20}b3475349:s:/);
  const ff13 = page(0xff13, 1);
  assert.equal(detectDriver({ vendorId: 0x10f5, productId: 0x2251, channels: [ff13] }).id, 'audeze');
  assert.equal(detectDriver({ vendorId: 0x10f5, productId: 0x2251, channels: [page(0x0c, 1)] }), null);
  assert.equal(family(0x10f5, 0x2253, 'audeze').cable, true);
});

test('Everything new here says "not confirmed yet"', () => {
  for (const id of ['0ecb:2125', '9886:0015', '047f:02e6', '1395:0303', '0b0e:1142', '10f5:5017', '10f5:2251', '054c:0ecc', '379a:6008', '36eb:1087', '373b:1262',
    '35bb:a239', '38b1:3411', '3547:0407', '19f7:002a', '32c2:0027', '1d57:2126', '373e:0022', '0f0d:00f6', '3329:4b1a']) {
    const [vid, pid] = id.split(':').map((h) => parseInt(h, 16));
    assert.ok(isUnconfirmed(`${vid}:${pid}:x`), id);
  }
});

describe('devices for 3.0, part 4', { concurrency: true }, () => { for (const [name, fn] of cases) it(name, fn); });

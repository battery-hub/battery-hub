// New devices for 3.0, part 5: Razer controllers, keyboards on their cables and dongles, and mice. The frames are the
// ones the sources named in the drivers recorded, or (where nobody recorded any) built from the maker's own layout.
const assert = require('node:assert');
const { describe, it } = require('node:test');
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
    const path = `30e-${paths++}`;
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
const same = (r, capacity, charging) => assert.deepEqual([r.capacity, r.charging], [capacity, charging]);
const VIA = page(0xff60, 0x61);

// A Razer pad: the 90-byte frame after the report id it takes; any other id is refused.
function pad25(reportId, level, charging) {
  const asked = [];
  const answer = (q) => {
    if (q[0] !== reportId) refuse();
    asked.push(q[8]);
    const reply = q.slice();
    reply[1] = 2;
    reply[10] = q[8] === 0x80 ? level() : charging();
    return reply;
  };
  return { asked, answer };
}

test('Razer Wolverine: the usual frame in report 4 or 10, on interface 1 only', async () => {
  const v3 = pad25(4, () => 244, () => 0);
  same(await read(0x1532, 0x0a4c, [page(1, 5, { interface: 0 }), page(0xff00, 1)], v3.answer), 96, false); // raw 244 on a real pad
  const v4 = pad25(10, () => 128, () => 1);
  same(await read(0x1532, 0x0a74, page(0xff00, 1), v4.answer), 50, true);
  assert.equal(family(0x1532, 0x0a74, 'razer').cable, true);
  assert.equal(family(0x1532, 0x0a78, 'razer').key, family(0x1532, 0x0a74, 'razer').key);
});

test('Razer Wolverine on its dongle is left to fall asleep: one question in 20 minutes', async () => {
  let level = 200;
  const p = pad25(4, () => level, () => 0);
  const d = setup(0x1532, 0x0a4c, page(0xff00, 1), p.answer);
  same(await d.read(), 78, false);
  level = 100;
  same(await d.read(), 78, false);
  assert.equal(p.asked.length, 2, 'level and charging, once');
  const zero = (c) => read(0x1532, 0x0a78, page(0xff00, 1), pad25(10, () => 0, () => c).answer);
  await off(zero(0));
  await assert.rejects(zero(1), /waiting for the device/); // 0 while it charges isn't "off"
});

test('AJAZZ keyboards on their cable: one long packet, or two short ones', async () => {
  const info = (level, charging) => { const f = new Array(64).fill(0); f[0] = 0x55; f[1] = 0x10; f[25] = level; f[26] = charging; return f; };
  same(await read(0x0c45, 0x8039, page(0xff68, 0x61), (q) => (q[4] === 0x30 || q[3] === 0x30 ? [info(83, 1)] : [])), 83, true);
  const short = (q) => { if (q.length > 33) refuse(); const f = info(40, 0).slice(0, 32); f[3] = q[4]; return [f]; };
  same(await read(0x0c45, 0x8049, page(0xff60, 0x61), short), 40, false);
  assert.deepEqual(family(0x0c45, 0x8009), { key: 'family:AULA keyboards (SONiX)', cable: true, manyModels: true });
  assert.equal(family(0x0c45, 0xfefa).key, 'family:AULA keyboards (SONiX)');
});

test('AJAZZ SONiX mice: A0, and the push', async () => {
  const f = new Array(64).fill(0); f[0] = 0x55; f[1] = 0xa0; f[24] = 2; f[25] = 66;
  same(await read(0x0c45, 0xfef8, page(0xff60, 0x61), () => [f]), 66, false);
  same(await read(0x0c45, 0xfb00, page(0xff60, 0x61), () => [frame([0x55, 0xfb, 2, 1, 71])]), 71, true);
});

test('BY Tech keyboards of VGN and ATK take the V98Pro V4 question', async () => {
  const kb = (q) => (q[0] === 9 && q[1] === 0x87 ? [frame([9, 0x87, 0, 0, 1, 0, 2, 55, 0x10])] : []);
  for (const [vid, pid] of [[0x391d, 0x2a06], [0x391d, 0x2a08], [0x373b, 0x124b], [0x391d, 0x2015], [0x373b, 0x1247], [0x391d, 0x2a03]]) same(await read(vid, pid, VIA, kb), 55, true);
});

test('VGN mice on BY Tech\u2019s SDK: hello, status, push', async () => {
  const vgn = (status) => (q) => (q[1] === 0xfd ? [[8, 0xfd, 0, 1, 2, 3, 4, 5, 6, 1, 0, 0, 0x20, 0]] : [status]);
  const ff04 = page(0xff04, 1);
  const d = setup(0x391d, 0x1a2e, ff04, vgn([8, 2, 0, 0, 4, 1, 1, 0x80 | 61, 0]));
  same(await d.read(), 61, true);
  assert.deepEqual(d.sent[0], [[8, 0xfd, 0, 0xfa], [8, 2, 0, 0, 0, 0xf5]]);
  await off(read(0x391d, 0x1a4a, ff04, vgn([8, 2, 0, 0, 4, 1, 0, 61, 0])));
  same(await read(0x391d, 0x1a44, ff04, vgn([8, 0x29, 5, 0, 2, 44, 0])), 44, false);
  assert.equal(family(0x391d, 0x1033).key, family(0x391d, 0x1a2e).key);
});

test('ATK YOGO 75 and the HFD keyboards', async () => {
  const yogo = (q) => [frame(q[2] === 0x10 ? [0xaa, 0x10, 0, 0, 0, 1, 0, 0] : [0xaa, 0x30, 0, 0, 0, 2, 0, 0, 78, 2], 32)];
  same(await read(0x373b, 0x1200, VIA, yogo), 78, true);
  same(await read(0x373b, 0x119c, VIA, yogo), 78, true);
  const hfd = (linked) => (q) => [frame(q[1] === 0xaa ? [0x55, 0xfd, linked] : [2, 0x96, 0x24, 90, 0], 32)];
  same(await read(0x373b, 0x111f, VIA, hfd(1)), 90, false);
  await off(read(0x373b, 0x114e, VIA, hfd(2)));
  same(await read(0x373b, 0x1151, VIA, (q) => (q[1] === 0x02 ? [frame([2, 0x96, 0x24, 90, 1], 32)] : [])), 90, true);
});

test('MADLIONS on the cable: the link byte is not looked at', async () => {
  same(await read(0x373b, 0x100d, page(0xff10, 1), (q) => (q[1] === 0x82 ? [[0x82, 0, 0, 0, 0, 0, 0, 0, 0x80 | 70, 0]] : [])), 70, true);
});

test('PMO keyboards on their cable, WOB Rainy75 V2', async () => {
  const sent = [];
  const pmo = (q) => { sent.push(q.slice(1, 6)); return [frame([0xaa, q[2], 0, 0, q[5], 0, 0, 0x55, 64, 0])]; };
  same(await read(0x36b0, 0x3009, VIA, pmo), 64, true);
  assert.deepEqual(sent, [[0xaa, 0x10, 0, 0, 0x38], [0xaa, 0x30, 0, 0, 0x18], [0xaa, 0x11, 0, 0, 0x38]]);
  const rainy = (state) => read(0x36b0, 0x3071, page(0xff60, 0x61, { stream: [[0xbe, 0xbb, 6, 52, state, 0xed]] }), () => []);
  same(await rainy(0), 52, false);
  same(await rainy(1), 52, false); // full
  same(await rainy(2), 52, true);
});

test('Lofree Hyzen is not taken for an Akko', async () => {
  const hyzen = (there) => (q) => (q[3] === 0xaa ? [frame([4, 0, 0, 0xaa, 0, 0, 0, 0, there])] : q[3] === 0x1a ? [frame([4, 0, 0, 0x1a, 0, 0, 0, 0, 88])] : []);
  const ff1c = page(0xff1c, 0x92);
  const d = setup(0x388d, 0x0025, ff1c, hyzen(1));
  assert.equal(d.driver.id, 'tabled');
  same(await d.read(), 88, null);
  await off(read(0x388d, 0x0025, ff1c, hyzen(0)));
  same(await read(0x388d, 0x0024, ff1c, hyzen(0)), 88, true);
});

test('Havit MS966WB: 02 at byte 32, FE and FF are sleep', async () => {
  const ff1c = page(0xff1c, 0x92);
  const havit = (reply) => (q) => (q[32] === 2 ? [frame(reply)] : []);
  same(await read(0x320f, 0x2261, ff1c, havit([4, 0, 0, 0x1a, 0, 0, 0, 0, 47, 1])), 47, true);
  await Promise.all([
    off(read(0x320f, 0x2261, ff1c, havit([4, 0, 0, 0xfe, 0, 0, 0, 0, 0, 0]))),
    off(read(0x320f, 0x222e, ff1c, havit([4, 0, 0, 0x1a, 0, 0, 0, 0xff, 0, 0]))),
  ]);
});

test('NuPhy frames: the XOR key of the dongles, the WH80 block', async () => {
  const plain = page(1, undefined);
  const sum = (f) => { f[3] = f.slice(4).reduce((a, b) => a + b, 0) & 0xff; return f; };
  const rk = (q) => {
    const f = new Array(64).fill(0x5a); f[0] = 0xaa; f[1] = q[2]; f[4] = q[5]; f[5] = q[6]; f[6] = q[7]; f[7] = 0; // key 5A at 2
    f[8] = 0x5a ^ (q[2] === 4 ? 1 : 0x80 | 73);
    if (q[2] === 5 && q[6] !== 0x60) return []; // mode 1 is at 60
    return [sum(f)];
  };
  same(await read(0x19f5, 0x8f0b, plain, rk), 73, true);
  const block = sum(Object.assign(new Array(64).fill(0), { 0: 0xaa, 1: 5, 4: 0x36, 5: 0x40, 40: 91 }));
  same(await read(0x19f5, 0x8f01, plain, (q) => (q[4] === 0x76 ? [block] : [])), 91, null);
});

test('Keychron: 1001-byte report first, then the short one; a mouse on the Link-KM next to the Nape Pro', async () => {
  const f = frame([0x51, 6, 1, 0, 0x34, 0x34, 0x33, 0xd0, 0, 0, 0, 81, 1], 21);
  const lengths = [];
  const d = setup(0x3434, 0xd030, page(0x8c, 1), () => f);
  const dev = [...devices.values()].pop();
  dev.getFeatureReport = async (id, length) => { lengths.push(length); return Buffer.from(f); };
  same(await d.read(), 81, true);
  assert.deepEqual(lengths, [1001]);
  dev.getFeatureReport = async (id, length) => { if (length !== 21) throw new Error('could not get feature report from device'); return Buffer.from(f); };
  same(await d.read(), 81, true);
  assert.equal(family(0x3434, 0xd033).key, family(0x3434, 0xd030).key);
  const mouse = (q) => (q[0] === 0xb3 ? [Object.assign(new Array(64).fill(0), { 0: 0xb4, 1: 6, 20: 57 })] : []);
  same(await read(0x3434, 0xd026, [VIA, page(0xffc1, 1)], mouse), 57, false);
  same(await read(0x362d, 0xd033, page(0xffc1, 1), mouse), 57, false);
  // a Nape Pro that is paired but off, or linked but asleep, doesn't get that mouse's level
  for (const linked of [0, 1]) {
    const nape = (q) => (q[1] === 0xb2 ? [frame([0xb2, 0, 0x34, 0x34, 0x40, 0x04, linked])] : mouse(q));
    await assert.rejects(read(0x3434, 0xd026, [VIA, page(0xffc1, 1)], nape), /mouse is off/);
  }
});

test('AULA F68 on its cable, Royal Kludge receivers, Attack Shark X3 Air', async () => {
  same(await read(0x258a, 0x019d, page(0xff00, 1), (q) => (q[0] === 6 && q[1] === 0x87 && q.length === 520 ? frame([6, 0x87, 0, 0, 1, 0, 2, 0, 77, 0x10], 520) : [])), 77, true);
  const rk = (q) => (q[1] === 0x4a ? [Object.assign(new Array(20).fill(0), { 0: 0x13, 1: 0x4a, 2: 1, 4: 2, 5: 0x64, 6: 1, 19: 0xc5 })] : []); // the captured frame
  same(await read(0x258a, 0x01bb, page(0xff02, 2), rk), 100, false);
  same(await read(0x1a86, 0xfa60, page(0xff01, 1, { stream: [[3, 0x53, 0x40, 3, 68]] }), () => []), 68, true);
  await assert.rejects(read(0x1a86, 0xfab1, page(0xff01, 1, { stream: [[3, 0x10, 0x40, 3, 68]] }), () => []), /waiting/); // another model byte
});

test('DAREU EK75 Pro: report id 0 refused in node-hid\'s own words, then 0A', async () => {
  const tg = (q) => {
    if (q[0] !== 0x0a) throw new Error('could not send feature report to device');
    return frame([0x0a, 2, 4, 7, 0x80, 0, 0, 1, 55, 100], 65);
  };
  same(await read(0x260d, 0x0042, page(0x0c, 1), tg), 55, true);
});

test('Silent devices with many collections give up inside the 12 s a read may take', async () => {
  const pages = [0xff68, 0xff80, 0xff60, 0xff00, 0xff01, 0xff1b].map((p) => page(p, 0x61));
  const xpanel = [page(0xff00, 1), page(0xff00, 2)];
  await Promise.all([[0x0c45, 0x8009, pages], [0x0c45, 0xfef8, pages], [0x361d, 0x0310, xpanel], [0x361d, 0x0300, xpanel]].map(async ([vid, pid, channels]) => {
    const start = Date.now();
    await assert.rejects(read(vid, pid, channels, () => []));
    assert.ok(Date.now() - start < 11000, `${pid.toString(16)}: ${Date.now() - start} ms`);
  }));
});

test('Corsair Void v2: a refused charging question after the level is not "off"', async () => {
  const answer = (q) => {
    const from = q[1] === 0x09 ? 1 : 0;
    if (q[3] === 0x0f) return [frame([1, from, 2, 0, 0x20, 0x03])];
    return [frame([1, from, 2, q[3] === 0x10 ? 5 : 0, 0, 0])];
  };
  same(await read(0x1b1c, 0x2a08, page(0xff42, 1), answer), 80, null);
});

test('Everything new here says "not confirmed yet"', () => {
  for (const id of ['1532:0a4c', '0c45:8009', '0c45:fef8', '391d:2a06', '391d:1a2e', '373b:124b', '373b:111f', '36b0:3009', '36b0:3071', '388d:0025', '258a:019d', '258a:0233',
    '1a86:fa60', '19f5:8f0b', '3434:d033', '362d:d041', '3537:1050', '3837:401b', '320f:2261', '39a5:3d22']) {
    const [vid, pid] = id.split(':').map((h) => parseInt(h, 16));
    assert.ok(isUnconfirmed(`${vid}:${pid}:x`), id);
  }
  assert.equal(table.find({ vendorId: 0x3434, productId: 0xd077 }).name, 'Keychron 4K mouse (cable)');
});

describe('devices for 3.0, part 5', { concurrency: true }, () => { for (const [name, fn] of cases) it(name, fn); });

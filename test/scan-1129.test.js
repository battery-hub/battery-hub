const test = require('node:test');
const assert = require('node:assert');
const bx = require('../src/main/hid/drivers/barracuda-x');
const table = require('../src/main/hid/drivers/table');

test('Barracuda X: both dongles match on their vendor collection', () => {
  const dongle = (productId) => ({ vendorId: 0x1532, productId, channels: [{ usagePage: 0xff00, usage: 1, path: 'p' }] });
  assert.ok(bx.matches(dongle(0x0550)));
  assert.ok(bx.matches(dongle(0x0552)));
  assert.ok(!bx.matches(dongle(0x0574)));
  assert.equal(require('../src/main/hid/drivers').detectDriver(dongle(0x0550)).id, 'barracuda-x');
});

test('Barracuda X: CRC-16/XMODEM and the two framings', () => {
  assert.equal(bx.crc16Xmodem([...'123456789'].map((c) => c.charCodeAt(0))), 0x31c3);
  const race = [0x50, 0x41, 0x06, 0x01, 0x01, 0x00, 0x31];
  assert.deepEqual(bx.frameFor(0x0552, race), [0x01, 0x80, 7, ...race]);
  const ys = bx.frameFor(0x0550, race);
  assert.equal(ys.length, 64);
  assert.deepEqual(ys.slice(0, 3), [0x02, 0x80, 7]);
  assert.deepEqual(ys.slice(5, 12), race);
  const check = ys.slice(); check[3] = 0; check[4] = 0;
  assert.equal(bx.crc16Xmodem(check), ys[3] | (ys[4] << 8));
});

test('Barracuda X: the battery reply is found behind a status event, and read off the curve', () => {
  const event = [0x50, 0x49, 0, 0, 0, 0, 0, 0, 2, 0, 0x11, 0x00];
  const answer = [0x50, 0x49, 0, 0, 0, 0, 0, 0, 5, 0, 0x06, 0x85, 0x00, 0xee, 0x0e]; // 3822 mV
  const ys = [0x02, event.length + answer.length, ...event, ...answer];
  const frame = bx.replyIn(0x0550, ys, 0x06, 0x05);
  assert.equal(frame[13] | (frame[14] << 8), 3822);
  assert.equal(bx.replyIn(0x0550, ys, 0x06, 0x06), null);
  assert.ok(bx.replyIn(0x0552, [0x01, 0x80, answer.length, ...answer], 0x06, 0x05));
  assert.equal(bx.toPercent(3822), 38);
  assert.equal(bx.toPercent(3975), 72);
  assert.deepEqual(bx.fromSamples([3822, 3825, 3820]), { capacity: 37, charging: false, voltageMv: 3820 });
  assert.equal(bx.fromSamples([3900, 3940]).charging, true);
});

test('Barracuda X: the headset’s own percentage and cable flag (customer-data GETs 21 and 2A)', () => {
  assert.deepEqual(bx.customGet(0x21), [0x08, [0x03, 0x21, 0x00, 0x00]]);
  const event = [0x50, 0x49, 0x08, 0, 0, 0, 0, 0, 4, 0, 0x20, 0x02, 0x01, 0x01]; // link event, op 02
  const percent = [0x50, 0x49, 0x08, 0, 0, 0, 0, 0, 4, 0, 0x21, 0x01, 0x01, 0x26]; // 38 %
  const ys = [0x02, event.length + percent.length, ...event, ...percent];
  const reply = bx.replyIn(0x0550, ys, 0x08, 0x07, bx.customAnswer(0x21)());
  assert.equal(bx.customValue(reply), 38);
  assert.equal(bx.replyIn(0x0550, ys, 0x08, 0x07, bx.customAnswer(0x2a)()), null);
  const pushed = [0x50, 0x49, 0x08, 0, 0, 0, 0, 0, 4, 0, 0x21, 0x02, 0x01, 0x30]; // op 02: pushed, not the answer
  assert.equal(bx.replyIn(0x0552, [0x01, 0x80, pushed.length, ...pushed], 0x08, 0x07, bx.customAnswer(0x21)()), null);
  const cable = [0x50, 0x49, 0x08, 0, 0, 0, 0, 0, 4, 0, 0x2a, 0x01, 0x01, 0x01];
  assert.equal(bx.customValue(bx.replyIn(0x0552, [0x01, 0x80, cable.length, ...cable], 0x08, 0x08, bx.customAnswer(0x2a)())), 1);
  assert.equal(bx.customValue([0x50, 0x49, 0x08, 0, 0, 0, 0, 0, 3, 0, 0x21, 0x01, 0x00]), null);
});

test('JBL Quantum 350 and 360X receivers are in the table', () => {
  assert.equal(table.find({ vendorId: 0x0ecb, productId: 0x206b }).kind, 'headset');
  assert.ok(table.find({ vendorId: 0x0ecb, productId: 0x20a5 }));
});

test('YJX: a refused request is sent again in its short form (NACODEX, issues #296 #298 #299)', () => {
  const yjx = require('../src/main/hid/drivers/yjx');
  assert.deepEqual(yjx.trimmed(yjx.REQUEST), [0x00, 0x55, 0x30, 0xa5, 0x0b, 0x2e, 0x01, 0x01, 0x01]);
  assert.ok(yjx.matches({ vendorId: 0xa8a5, productId: 0x2167, channels: [{ usagePage: 0xff01, usage: 0x10 }] }));
});

test('Astro A50 Gen 4: a late link reply is not read as 2 % (issue #266)', () => {
  const entry = table.find({ vendorId: 0x9886, productId: 0x002c });
  const battery = entry.steps[1].parse;
  const f = (v) => [0x02, 0x02, 0x01, v, ...new Array(60).fill(0)];
  assert.equal(battery(f(0x02)), null);
  assert.deepEqual(battery(f(0x80 | 64)), { capacity: 64, charging: true });
});

const { detectDriver } = require('../src/main/hid/drivers');
const dev = (vendorId, productId, pages) => ({ vendorId, productId, product: '', manufacturer: '',
  channels: pages.map(([usagePage, usage], i) => ({ usagePage, usage, path: `p${i}`, interface: i })) });

test('every new device goes to the driver meant for it', () => {
  assert.equal(detectDriver(dev(0x046d, 0x0ad8, [[0x0c, 1], [0xff03, 3], [0xff03, 2], [0xff03, 1], [0xff00, 1]])).id, 'logitech-f2');
  assert.equal(detectDriver(dev(0x9886, 0x0062, [[0xff03, 1], [0xff00, 1], [0x0c, 1]])).id, 'logitech-f2');
  assert.equal(detectDriver(dev(0x054c, 0x0d5e, [[0x0c, 1], [0xff01, 0x20], [0xff00, 1], [0xff03, 0x20]])).id, 'pulse3d');
  assert.equal(detectDriver(dev(0x373b, 0x11cb, [[0x0c, 1], [0xff02, 2]])).id, 'atk-serial');
  assert.equal(detectDriver(dev(0x1d57, 0xfa60, [[0x01, 2], [0x0a, 0]])).id, 'beken');
  for (const [v, p, pages] of [
    [0x0c45, 0xfefc, [[1, 6], [1, 2], [0xff70, 0x71], [0x0c, 1], [1, 0x80], [0xff80, 1]]],
    [0x19f5, 0x2620, [[0x0c, 1], [1, undefined], [1, 6], [1, 2], [1, 0x80]]],
    [0x19f5, 0x8f01, [[0xff70, 0x71], [1, 2], [1, 6], [1, undefined], [0x0c, 1]]],
    [0x363c, 0xed00, [[1, 2], [0x0c, 1], [0xffb1, 1], [0xffa0, 2], [0xffdf, 1], [1, 6], [0xffaa, 0x12]]],
    [0x3434, 0xd027, [[1, 2], [0xff60, 0x61], [1, 0x80], [0x0c, 1], [1, 6]]],
    [0x3537, 0x1098, [[0xff7a, 1]]],
  ]) assert.equal(detectDriver(dev(v, p, pages)).id, 'tabled', `${v.toString(16)}:${p.toString(16)}`);
});

test('Logitech G735 / A30: the F2 frames and the battery answer', () => {
  const lf = require('../src/main/hid/drivers/logitech-f2');
  assert.deepEqual(lf.request(0, 0, [0x01, 0x04]).slice(16), [0x00, 0x0b, 0x01, 0x04]);
  const r = new Array(271).fill(0);
  r[0] = 0xf2; r.splice(16, 5, 0x02, 0x0b, 41, 40, 0x01);
  assert.deepEqual(lf.parseBattery(lf.replyTo(r, 2, 0).data), { capacity: 41, charging: true });
  assert.equal(lf.replyTo(r, 3, 0), null);
  r.splice(16, 3, 0xff, 0x02, 0x0b);
  assert.deepEqual(lf.replyTo(r, 2, 0), { error: true });
  // A frame from the G735 scan (#290) answers index 10 function 1 only, and our own request read back
  // (F2 01 ...) is never an answer.
  const seen = [0xf2, 0, 0, 0x0c, 0x1e, 0x82, 0x40, 0, 0, 0xf2, 0, 0x13, 0, 0, 0, 0, 0x10, 0x1b, 0xb0, 0x65].concat(new Array(251).fill(0));
  assert.equal(lf.replyTo(seen, 0x10, 0), null);
  assert.equal(lf.replyTo(lf.request(2, 0).concat(new Array(253).fill(0)), 2, 0), null);
});

test('PULSE 3D: status reports, charging keeps the level, off is off', () => {
  const { remember } = require('../src/main/hid/drivers/pulse3d');
  let s = remember(null, [0xb0, 5, 0x64, 70, 0x08, 0, 0x11, 0]);
  assert.deepEqual(s, { capacity: 70, charging: false, connected: true });
  s = remember(s, [0xb0, 5, 0x64, 0x80, 0x08, 0, 0x11, 0]);
  assert.deepEqual(s, { capacity: 70, charging: true, connected: true });
  assert.equal(remember(s, [0xb0, 5, 0x64, 60, 0x00, 0, 0x11, 0]).connected, false);
  assert.equal(remember(s, [0xb1, 0, 0, 1, 8, 0, 0, 0]), s);
});

test('ATK N9 PRO: serial frames', () => {
  const { findReply, parseBattery } = require('../src/main/hid/drivers/atk-serial');
  const frame = (cmd, sub, d1) => { const f = new Array(64).fill(0); f[0] = 0x02; f[1] = cmd; f[2] = sub; f[4] = d1; return f; };
  const stream = [...frame(0x11, 0x01, 9), ...frame(0x00, 0x03, 0x80 | 80)];
  assert.deepEqual(parseBattery(findReply(stream, [0x00, 0x03])), { capacity: 80, charging: true });
  assert.equal(findReply(stream, [0x00, 0x04]), null);
});

test('Xenta receivers: any model byte, event 41, tens, Fury tiers, the lone 100 % (#284 #260)', () => {
  const { parseFrame, pick } = require('../src/main/hid/drivers/beken');
  assert.deepEqual(parseFrame([0x03, 0x47, 0x40, 0x01, 0x40]), { capacity: 64, charging: false }); // IO Nova SE
  assert.deepEqual(parseFrame([0x03, 0x24, 0x41, 0x03, 0x32]), { capacity: 50, charging: true }); // V6
  assert.deepEqual(parseFrame([0x03, 0x10, 0x40, 0x01, 0x09]), { capacity: 90, charging: false }); // X6 / R1
  assert.deepEqual(parseFrame([0x03, 0x00, 0x40, 0x33, 0x0a]), { capacity: 50, charging: false }); // Fury V2
  assert.deepEqual(parseFrame([0x03, 0x30, 0x40, 0x02, 0x50], 0xfa65), { capacity: 100, charging: false });
  assert.equal(parseFrame([0x03, 0xe5, 0x01, 0x00, 0x00]), null);
  assert.equal(pick([{ capacity: 100, charging: false }]), null);
  assert.deepEqual(pick([{ capacity: 100, charging: false }, { capacity: 77, charging: false }, { capacity: 77, charging: false }]), { capacity: 77, charging: false });
});

test('Rapoo VT3 MAX report 7 as captured at 76 %', () => {
  const { parseStatus } = require('../src/main/hid/drivers/rapoo');
  assert.deepEqual(parseStatus([0x07, 0x20, 0x00, 0x20, 0x03, 0x20, 0x03, 0x00, 0x4c, 0x00, 0x03, 0x01, 0x01, 0x17, 0x46, 0, 0, 0x01, 0xb8]), { capacity: 76, charging: false });
});

test('table parsers: AK820 MAX, NuPhy, AJ200, Nape Pro, GameSir Nova', () => {
  const step = (v, p, i = 0) => table.find({ vendorId: v, productId: p }).steps[i].parse;
  const ak = new Array(32).fill(0); ak[0] = 0x55; ak[1] = 0x10; ak[25] = 80;
  assert.deepEqual(step(0x0c45, 0xfefc)(ak), { capacity: 80, charging: false }); // info[18], AJAZZ's charging byte
  assert.equal(step(0x0c45, 0xfefc)([0x55, 0xfc, 0x04, ...new Array(29).fill(0)]), null); // seen in #287's scan
  const nu = new Array(64).fill(0); nu.splice(0, 9, 0xaa, 0x05, 0x00, 0, 0x01, 0x20, 0x00, 0x00, 0x80 | 50);
  nu[3] = nu.slice(4).reduce((a, b) => a + b, 0) & 0xff;
  const nuphy = table.find({ vendorId: 0x19f5, productId: 0x2620 });
  assert.deepEqual(nuphy.fallbackSteps[0].parse(nu), { capacity: 50, charging: true });
  assert.deepEqual(nuphy.steps[1].parse(nu, 0x2620, { _nuphyMode: 0 }), { capacity: 50, charging: true });
  nu[3] ^= 1;
  assert.equal(nuphy.fallbackSteps[0].parse(nu), null);
  // NuPhy IO reads the battery of the current mode: mode 1 (Windows on a WH80) at offset 96
  assert.deepEqual(nuphy.steps[0].parse([0xaa, 0x04, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x01]), { _nuphyMode: 1 });
  assert.deepEqual(nuphy.steps[1].request({ _nuphyMode: 1 }), [0x00, 0x55, 0x05, 0x00, 0x61, 0x01, 0x60, 0x00, 0x00]);
  assert.deepEqual(nuphy.steps[1].request({}), [0x00, 0x55, 0x05, 0x00, 0x21, 0x01, 0x20, 0x00, 0x00]);
  const m1 = new Array(64).fill(0); m1.splice(0, 9, 0xaa, 0x05, 0x00, 0, 0x01, 0x60, 0x00, 0x00, 77);
  m1[3] = m1.slice(4).reduce((a, b) => a + b, 0) & 0xff;
  assert.deepEqual(nuphy.steps[1].parse(m1, 0x2620, { _nuphyMode: 1 }), { capacity: 77, charging: false });
  assert.equal(nuphy.steps[1].parse(m1, 0x2620, { _nuphyMode: 0 }), null, 'another mode\u2019s byte');
  const aj = new Array(128).fill(0); aj.splice(0, 4, 0x0b, 0x13, 20, 0); aj[17] = 0; aj[18] = 97; aj[20] = 1;
  assert.deepEqual(step(0x363c, 0xed00)(aj), { capacity: 97, charging: false });
  const b2 = new Array(32).fill(0); b2[0] = 0xb2; b2.splice(7, 5, 0x34, 0x34, 0x40, 0x04, 1);
  assert.deepEqual(step(0x3434, 0xd026)(b2, 0xd026), {});
  b2[11] = 0;
  assert.equal(step(0x3434, 0xd026)(b2, 0xd026), null);
  assert.deepEqual(step(0x3434, 0xd026, 1)([0xa7, 0x31, 64, 1]), { capacity: 64, charging: true });
  assert.equal(step(0x3434, 0xd026, 1)([0xa7, 0x31, 0, 0]), null);
  const gs = new Array(64).fill(0); gs[0] = 0x5c; gs[18] = 73; // bytes 0-5: the receiver's address
  assert.deepEqual(step(0x3537, 0x1098)(gs), { capacity: 73, charging: false });
  gs[18] = 0xff;
  assert.deepEqual(step(0x3537, 0x1098)(gs), { charging: true });
  const state = new Array(64).fill(0); state[0] = 0xf4; state[18] = 50;
  assert.equal(step(0x3537, 0x1098)(state), null, 'F4 is the controller state, not the answer');
});

test('PULSE 3D: a remembered "charging" is dropped when the handle is reopened (reports may have been lost)', async () => {
  const Module = require('node:module');
  const frames = [];
  let handle = { n: 1 };
  const session = { acquire: async () => handle, readQueued: async () => frames.splice(0) };
  const cp = { execFile: (cmd, args, opts, cb) => cb(new Error('no answer'), '') };
  const load = Module._load;
  const path = require.resolve('../src/main/hid/drivers/pulse3d');
  delete require.cache[path];
  Module._load = function (request, ...rest) {
    if (request === '../session') return session;
    if (request === 'child_process') return cp;
    return load.call(this, request, ...rest);
  };
  const pulse = require('../src/main/hid/drivers/pulse3d');
  Module._load = load;
  delete require.cache[path];
  const device = { vendorId: 0x054c, productId: 0x0d5e, channels: [{ path: 'p3d', usagePage: 0xff01, usage: 0x20 }] };

  frames.push([0xb0, 0, 0, 60, 0x08, 0, 0x11, 0]);
  assert.deepEqual(await pulse.readBattery(device), { capacity: 60, charging: false });
  frames.push([0xb0, 0, 0, 0x80, 0x08, 0, 0x11, 0]);
  assert.deepEqual(await pulse.readBattery(device), { capacity: 60, charging: true });
  assert.deepEqual(await pulse.readBattery(device), { capacity: 60, charging: true }); // same handle: still charging
  handle = { n: 2 };
  assert.deepEqual(await pulse.readBattery(device), { capacity: 60, charging: false });
});

test('NuPhy U1 dongle (19f5:2620): a refused read says the dongle gives no level', () => {
  const nuphy = table.find({ vendorId: 0x19f5, productId: 0x2620 });
  // An owner's Air75 V3 ISO Dongle: AA <cmd> FF, the request's bytes 3-7 echoed, no data.
  const frame = (bytes) => bytes.concat(new Array(64 - bytes.length).fill(0));
  const base = frame([0xaa, 0x04, 0xff, 0x10, 0x10, 0x00, 0x00, 0x00]);
  const func = frame([0xaa, 0x05, 0xff, 0x21, 0x01, 0x20, 0x00, 0x00]);
  assert.throws(() => nuphy.steps[0].parse(base, 0x2620), /no battery level/);
  assert.throws(() => nuphy.steps[1].parse(func, 0x2620, {}), /no battery level/);
  assert.throws(() => nuphy.fallbackSteps[0].parse(func, 0x2620), /no battery level/);
  // the same frames from another NuPhy id are just not an answer
  assert.equal(nuphy.fallbackSteps[0].parse(func, 0x8f01), null);
});

test('NuPhy fallback reads offset 0x20 whatever the product id', () => {
  const nuphy = table.find({ vendorId: 0x19f5, productId: 0xa011 });
  const f = [0xaa, 0x05, 0x00, 0x00, 0x01, 0x20, 0x00, 0x00, 0x80 | 42].concat(new Array(55).fill(0));
  f[3] = f.slice(4).reduce((a, b) => a + b, 0) & 0xff;
  // the runner passes (frame, productId, reading): the product id must not be taken as the offset
  assert.deepEqual(nuphy.fallbackSteps[0].parse(f, 0xa011, {}), { capacity: 42, charging: true });
});

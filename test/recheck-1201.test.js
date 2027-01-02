const test = require('node:test');
const assert = require('node:assert');
const table = require('../src/main/hid/drivers/table');
const { pad } = require('../src/main/hid/drivers/exchange');
const controllers = require('../src/main/hid/drivers/controllers');

// Second check of devices against the makers' own software (2026-12-01).
const entry = (vendorId, productId, product) => table.find({ vendorId, productId, product });
const frame = (bytes) => pad(bytes, 64);

test('Arctis Nova Pro Wireless: only a 06 B0 reply on the 0xFFC0 collection counts', () => {
  const nova = entry(0x1038, 0x12e0);
  assert.ok(nova.channel.every((c) => c.usagePage === 0xffc0), 'never the report-7 collection');
  const step = nova.steps[0];
  const reply = (level, state) => { const f = frame([0x06, 0xb0]); f[6] = level; f[15] = state; return f; };
  assert.deepEqual(step.parse(reply(4, 0x08)), { capacity: 50, charging: false });
  assert.equal(step.parse(reply(8, 0x02)).charging, true);
  assert.equal(step.parse(reply(4, 0x01)).offline, true);
  assert.equal(step.parse(reply(9, 0x08)), null);
  const other = reply(4, 0x08); other[0] = 0x07; other[1] = 0x25;
  assert.equal(step.parse(other), null, 'a pushed 07 25 frame is not the answer');
});

test('HECATE G5 Max: read as HECATE\u2019s own app reads it', () => {
  const step = entry(0x35bb, 0xa00b).steps[0];
  assert.deepEqual(step.parse(frame([0xd0, 0x35, 0xbb, 0x0a, 0x00, 0x01, 64, 0])), { capacity: 64, charging: false });
  assert.equal(step.parse(frame([0xd0, 0x35, 0xbb, 0x0a, 0x00, 0x00, 64, 1])).offline, true, 'headset not on the air');
  assert.deepEqual(step.parse(frame([0xd0, 0x35, 0xbb, 0x0a, 0x00, 0x01, 100, 2])), { capacity: 100, charging: false }, '2 is full');
  assert.equal(step.parse(frame([0xd0, 0x35, 0xbb, 0x01, 0x00, 0x01, 64, 0])), null, 'the echo of the request');
  const cable = entry(0x35bb, 0xa211).steps[0];
  assert.deepEqual(cable.parse(frame([0xe0, 0x35, 0xbb, 0x07, 0x00, 0x00, 55, 1])), { capacity: 55, charging: true }, 'on the cable it is always there');
});

test('HECATE: the collections are picked by their Windows path; ED 01 wakes a silent receiver, rarely', async () => {
  const tabled = require('../src/main/hid/drivers/tabled');
  const session = require('../src/main/hid/session');
  const ch = (path, usagePage = 0xff02, usage = 2) => ({ path, usagePage, usage });
  const rx = { vendorId: 0x35bb, productId: 0xa00b, channels: [
    ch('\\\\?\\hid#vid_35bb&pid_a00b&mi_03&col04#x'), ch('\\\\?\\hid#vid_35bb&pid_a00b&mi_03&col03#x'), ch('\\\\?\\hid#vid_35bb&pid_a00b&mi_03&col02#x', 0x0c, 1)] };
  const e = entry(0x35bb, 0xa00b);
  assert.deepEqual(tabled.channelsFor(rx, e).map((c) => c.path.slice(-8)), ['&col03#x', '&col04#x'], 'its own collection first, then the other 0xFF02 one');
  const writes = [];
  const saved = { acquire: session.acquire, write: session.write, readQueued: session.readQueued, read: session.read };
  session.acquire = async () => ({});
  session.write = async (path, dev, data) => { writes.push([path.slice(-8), data.slice(0, 2)]); };
  session.readQueued = async () => [];
  session.read = async () => [];
  try {
    await assert.rejects(tabled.readBattery(rx), /not answering/);
    const wakes = writes.filter(([, d]) => d[0] === 0xed);
    assert.equal(wakes.length, 1, 'one wake-up');
    assert.equal(wakes[0][0], '&col04#x', 'the wake-up goes to the LED collection');
    writes.length = 0;
    await assert.rejects(tabled.readBattery(rx), /not answering/);
    assert.equal(writes.filter(([, d]) => d[0] === 0xed).length, 0, 'not again within the cooldown');
  } finally {
    Object.assign(session, saved);
    tabled.lastWake.clear();
  }
});

test('Keychron Ultra-Link 8K: the pushed b6 e2 status counts too (#164: 85 %)', () => {
  const step = entry(0x362d, 0xd028).steps[0];
  assert.deepEqual(step.parse(frame([0xb6, 0xe2, 0x01, 0x01, 0x00, 0x55, 0x00, 0x02, 0x05])), { capacity: 85, charging: false });
  assert.equal(step.parse(frame([0xb6, 0xe2, 0x01, 0x01, 0x01, 0x40])).charging, true);
  assert.equal(step.parse(frame([0xb6, 0xe2, 0x01, 0x00, 0x00, 0x55])), null, 'not linked');
  const b4 = frame([0xb4, 0x06]); b4[20] = 0x80 | 70;
  assert.deepEqual(step.parse(b4), { capacity: 70, charging: true });
});

test('Keychron Nape Pro: the receiver slot holds the pid little-endian (0440), charging only on 1', () => {
  const nape = entry(0x3434, 0xd027);
  const linked = frame([0xb2, 0, 0x34, 0x34, 0x40, 0x04, 0x01]);
  assert.deepEqual(nape.steps[0].parse(linked, 0xd027), {});
  assert.deepEqual(nape.steps[0].parse(frame([0xb2, 0, 0x34, 0x34, 0x40, 0x04, 0x00]), 0xd027), { offline: true }, 'slot not connected');
  assert.equal(nape.steps[0].parse(frame([0xb2, 0, 0x34, 0x34, 0x60, 0x08, 0x01]), 0xd027), null, 'another mouse');
  assert.deepEqual(nape.steps[1].parse(frame([0xa7, 0x31, 66, 1])), { capacity: 66, charging: true });
  assert.equal(nape.steps[1].parse(frame([0xa7, 0x31, 66, 2])).charging, false);
});

test('AULA fefe: AULA’s own GET_DEVICE_INFO is the fallback when 20 01 gets no answer', () => {
  const aula = entry(0x0c45, 0xfefe, 'USB Receiver');
  assert.equal(aula.name, 'AULA, EWEADN keyboards (SONiX 2.4G receiver)');
  const fb = aula.fallbackSteps[0];
  assert.deepEqual(fb.request.slice(0, 5), [0x00, 0xaa, 0x10, 0x18, 0x00]);
  const reply = frame([0x55, 0x10, 0x18, 0x00, 0x00]); reply[25] = 77; reply[26] = 0;
  assert.deepEqual(fb.parse(reply), { capacity: 77, charging: false });
  assert.deepEqual(fb.parse([0x00, ...reply]), { capacity: 77, charging: false }, 'with the zero report id kept');
  const second = frame([0x55, 0x10, 0x18, 0x18, 0x00]); second[25] = 77;
  assert.equal(fb.parse(second), null, 'the second packet holds no level');
});

test('AULA F108 Pro: above 100 counts as 100, as AULA\u2019s driver does', () => {
  const step = entry(0x05ac, 0x024f, 'F108 Pro Dongle').steps[0];
  assert.equal(step.request[32], 0x21);
  assert.deepEqual(step.parse([0x20, 0x01, 0x00, 120]), { capacity: 100 });
  assert.equal(step.parse([0x20, 0x01, 0x00, 0]), null);
});

test('Beiying keyboards (HATOR HELLYBERRY): charging by nibbles, link-status push, any GetPSD answer', () => {
  const compx = require('../src/main/hid/drivers/compx');
  const f = (...bytes) => { const a = new Array(20).fill(0); bytes.forEach((b, i) => { a[i] = b; }); a[19] = a.slice(0, 19).reduce((s, b) => s + b, 0) & 0xff; return a; };
  assert.deepEqual(compx.parseFrame(f(0x13, 0x0a, 0x01, 0x00, 0x04, 0x05, 70, 0x10)), { capacity: 70, charging: true });
  assert.deepEqual(compx.parseFrame(f(0x13, 0x0a, 0x01, 0x00, 0x04, 0x05, 100, 0x11)), { capacity: 100, charging: false });
  assert.deepEqual(compx.parseFrame(f(0x13, 0x4a, 0x01, 0x00, 0x02, 64, 0x00)), { capacity: 64, charging: false });
  assert.equal(compx.parseFrame(f(0x13, 0x0a, 0x01, 0x00, 0x04, 0x02, 0x00)).offline, true, 'link status 0');
  assert.equal(compx.parseFrame(f(0x13, 0x0a, 0x01, 0x00, 0x04, 0x02, 0x01)), null, 'link status 1 (#274) is no reading');
  assert.equal(compx.parseFrame(f(0x13, 0x05, 0x01, 0x00, 0x06)).ack, true);
  assert.equal(compx.parseFrame(f(0x13, 0x05, 0x01, 0x00, 0x0a, 0x03)).ack, true);
});

test('MCHOSE A5 dongle: the answer counts whatever its status byte, as MCHOSE\u2019s driver reads it', () => {
  const sw = require('../src/main/hid/drivers/sinowealth');
  const reply = (status, charging, level) => [0x00, status, 0x00, 0x02, 0x02, 0x00, 0x83, charging, level];
  assert.deepEqual(sw.parseReply(reply(0x00, 1, 62), false, 0x2023), { capacity: 62, charging: true });
  assert.equal(sw.parseReply(reply(0x00, 0, 0), false, 0x2023), null, 'no level, not ready');
  assert.equal(sw.parseReply(reply(0xa4, 0, 62), false, 0x2023).offline, true);
  assert.equal(sw.parseReply(reply(0x00, 0, 62), false, 0x373e), null, 'LAMZU still needs a1');
});

test('Redragon M901P-KS: its cable id fa08 reads 0-10 like its receiver', () => {
  const k = require('../src/main/hid/drivers/kysona');
  const frame9 = [0x09, 0x04, 0x00, 0x00, 0x00, 0x00, 8, 0];
  assert.equal(k.parseFrame(frame9, true).capacity, 80);
});

test('8BitDo: the Ultimate 2C ids are not read, as in 8BitDo\u2019s own code; the Ultimate 2 and 3 are', () => {
  const ch = (usagePage, usage) => ({ usagePage, usage, path: `${usagePage}:${usage}` });
  for (const productId of [0x310a, 0x301a, 0x301b]) {
    assert.equal(controllers.matches({ vendorId: 0x2dc8, productId, channels: [ch(0xff7a, 1), ch(1, 5)] }), false);
  }
  for (const productId of [0x6012, 0x6011, 0x202f]) {
    assert.equal(controllers.matches({ vendorId: 0x2dc8, productId, channels: [ch(1, 5)] }), true);
  }
  assert.equal(controllers.matches({ vendorId: 0x2dc8, productId: 0x310b, channels: [ch(0xff7a, 1)] }), true);
});

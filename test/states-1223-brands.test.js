// The check of 2026-12-23, brand drivers: charging, off and "no level" answers (see states-1223.test.js).
const test = require('node:test');
const assert = require('node:assert');
const Module = require('node:module');

class FakeDevice {
  constructor(frames) { this.frames = frames; }
  async read(ms) { const f = this.frames[0]; if (!f || !ms) { await new Promise((r) => setTimeout(r, ms || 0)); return Buffer.from([]); } return Buffer.from(f); }
  async write(bytes) { return bytes.length; }
  async close() {}
}
const devices = new Map();
const load = Module._load;
Module._load = function (request, ...rest) {
  if (request === 'node-hid') return { HIDAsync: { open: async (path) => devices.get(path) } };
  return load.call(this, request, ...rest);
};
const controllers = require('../src/main/hid/drivers/controllers');
const playstation = require('../src/main/hid/drivers/playstation');
const audeze = require('../src/main/hid/drivers/audeze');
const table = require('../src/main/hid/drivers/table');
const razerDevices = require('../src/main/hid/drivers/razer-devices');
const { familyOf } = require('../src/main/hid/cable');
const { pad } = require('../src/main/hid/drivers/exchange');
Module._load = load;

test('receiver and cable pairs: BlackShark V3 X HyperSpeed, Audeze Maxwell Xbox', () => {
  for (const [vendorId, dongle, cable, driver] of [[0x1532, 0x057d, 0x057c, 'tabled'], [0x3329, 0x4b18, 0x4b1e, 'audeze']]) {
    const a = familyOf({ vendorId, productId: dongle }, driver), b = familyOf({ vendorId, productId: cable }, driver);
    assert.equal(a.key, b.key);
    assert.equal(a.cable, false);
    assert.equal(b.cable, true);
  }
});

test('Razer Nari: byte 9 says charging (05) and full (06); the BlackShark V2 Pro keeps byte 11', () => {
  const reply = (nine, eleven) => pad([0xff, 0x0f, 0x05, 0xfe, 0x12, 0x04, 0x1f, 0x08, 0x05, nine, 0x00, eleven, 0x0f, 0x3c, 0x50], 64);
  const parse = (pid, f) => table.find({ vendorId: 0x1532, productId: pid }).steps[0].parse(f, pid);
  for (const pid of [0x051c, 0x051e]) {
    assert.equal(parse(pid, reply(0x05, 0x01)).charging, true);
    assert.equal(parse(pid, reply(0x03, 0x01)).charging, false);
    assert.equal(parse(pid, reply(0x06, 0x01)).capacity, 100);
  }
  assert.equal(parse(0x0528, reply(0x05, 0x01)).charging, false);
  assert.equal(parse(0x0528, reply(0x05, 0x09)).charging, true);
});

test('a copy of a DualShock 4 on USB with an empty status byte gives no level, not 5 %', () => {
  const frame = (status) => { const f = new Array(64).fill(0); f[0] = 0x01; f[30] = status; return f; };
  assert.deepEqual(playstation.parseDualShock4(frame(0x00), false, false), { noLevel: true });
  assert.equal(playstation.parseDualShock4(frame(0x15), false, false).charging, true);
  assert.equal(playstation.parseDualShock4(frame(0x05), false, false).capacity, 55);
  assert.equal(playstation.parseDualShock4(frame(0x00), false, true).noLevel, undefined, "Sony's own adapter");
});

test('Steam Controller 2026 puck: found on whichever of its four slots the controller is', async () => {
  for (const order of [[4, 3, 5, 2], [2, 3, 4, 5], [3, 2, 4, 5]]) {
    const channels = [{ path: 'contacts', usagePage: 0xff00, usage: 0x02, interface: 6 }];
    devices.set('contacts', new FakeDevice([]));
    for (const slot of order) {
      const path = `puck-${order.join('')}-${slot}`;
      devices.set(path, new FakeDevice(slot === 3 ? [[0x43, 0x01, 0x5f]] : []));
      channels.push({ path, usagePage: 0xff00, usage: 0x01, interface: slot });
    }
    assert.deepEqual(await controllers.readBattery({ vendorId: 0x28de, productId: 0x1304, channels }), { capacity: 95, charging: false });
  }
});

test('NVIDIA SHIELD: the percentage at byte 14, charging from command 3A', () => {
  const f = pad([0x03, 0x07, 0x01, 0xb8, 0x0b, 0x00], 33); f[14] = 12;
  assert.deepEqual(controllers.parseShield(f, 0x7214), { capacity: 12 });
  assert.deepEqual(controllers.parseShield([0x03, 0x07, 0x01, 0, 0, 3], 0x7210), { capacity: 60 });
  assert.deepEqual(controllers.parseShieldCharger([0x03, 0x3a, 0x01, 0x01, 0x02, 0x02]), { charging: true });
  assert.deepEqual(controllers.parseShieldCharger([0x03, 0x3a, 0x01, 0x00, 0x00, 0x01]), { charging: false });
  assert.equal(controllers.parseShieldCharger(f), null);
});

test('Audeze Maxwell: 0 % just after power-on is not measured yet', () => {
  const answer = (level) => audeze.parseReports([[0x07, 0x0b, 0x00, 0x05, 0x5d, 0x05, 0x00, 0xd6, 0x0c, 0x00, 0x00, level, 0, 0]]);
  assert.deepEqual(answer(0x44), { capacity: 68, charging: null });
  assert.deepEqual(answer(0x64), { capacity: 100, charging: null });
  assert.deepEqual(answer(0x00), { off: true });
  assert.deepEqual(answer(0xff), { off: true });
});

test('Logitech 0x1000: 0 while charging keeps the last level', async () => {
  const exchange = require('../src/main/hid/drivers/exchange');
  const original = exchange.exchange;
  const key = require.resolve('../src/main/hid/drivers/hidpp');
  delete require.cache[key];
  let status = [90, 50, 0];
  exchange.exchange = async (channel, request, accept) => {
    const [, device, index, fn, hi, lo] = request;
    if (device !== 1) throw new Error('timeout waiting for battery response');
    const params = index === 0 ? [hi === 0x10 && lo === 0x00 ? 8 : 0, 0, 0] : status;
    return accept(pad([0x11, device, index, fn, ...params], 20));
  };
  try {
    const hidpp = require('../src/main/hid/drivers/hidpp');
    const device = { product: 'USB Receiver', vendorId: 0x046d, productId: 0xc52b, channels: [{ path: 'l', usagePage: 0xff00, usage: 0x02 }] };
    assert.deepEqual(await hidpp.readBattery(device), { capacity: 90, charging: false });
    status = [0, 0, 1];
    assert.deepEqual(await hidpp.readBattery(device), { capacity: 90, charging: true });
    status = [0, 0, 0];
    await assert.rejects(hidpp.readBattery(device), /waiting for device/);
    // HID++ 1.0 register 07, as Linux maps it
    assert.deepEqual(hidpp.parseLevel([6, 0, 0]), { capacity: 50, charging: false });
    assert.deepEqual(hidpp.parseLevel([4, 0, 0]), { capacity: 20, charging: false });
    assert.deepEqual(hidpp.parseLevel([2, 0, 0]), { capacity: 5, charging: false });
    assert.deepEqual(hidpp.parseLevel([5, 0x24, 0]), { capacity: 50, charging: true });
    assert.deepEqual(hidpp.parseLevel([5, 0x23, 0]), { capacity: 50, charging: false });
    assert.deepEqual(hidpp.parseLevel([5, 0x26, 0]), { capacity: 100, charging: true });
  } finally {
    exchange.exchange = original;
    delete require.cache[key];
  }
});

test('Razer Lancehead Wireless receiver and cable use transaction id 1f, as in OpenRazer', () => {
  for (const id of [0x006f, 0x0070]) assert.equal(razerDevices.find(([pid]) => pid === id)[1], 0x1f);
});

// ---- mouse and keyboard receivers shared by many brands ----

test('Attack Shark X6 and X3 send tenths, the X3 Max says 02 on its cable', () => {
  const { parseFrame } = require('../src/main/hid/drivers/beken');
  assert.deepEqual(parseFrame([0x03, 0x85, 0x40, 0x01, 0x09], 0xfa60), { capacity: 90, charging: false });
  assert.deepEqual(parseFrame([0x03, 0x4d, 0x40, 0x01, 0x09], 0xfa60), { capacity: 90, charging: false });
  assert.equal(parseFrame([0x03, 0x85, 0x40, 0x01, 0x2d], 0xfa60).capacity, 45);
  assert.deepEqual(parseFrame([0x03, 0x4e, 0x40, 0x02, 0x43], 0xfa60), { capacity: 67, charging: true });
  assert.equal(parseFrame([0x03, 0x10, 0x40, 0x02, 0x43], 0xfa60).charging, false);
});

test('Darmoshark: the receiver keeps an old answer, so the mouse must be linked and the answer fresh', async () => {
  const darmoshark = require('../src/main/hid/drivers/darmoshark');
  const hex = (s) => pad(s.split(' ').map((x) => parseInt(x, 16)), 21);
  assert.deepEqual(darmoshark.parseReply(hex('51 06 01 00 8a 24 4e ff 05 01 01 40 01'), true), { offline: true });
  assert.equal(darmoshark.parseReply(hex('51 06 01 00 8a 24 4e ff 05 01 09 40 00'), true).capacity, 64);
  assert.equal(darmoshark.parseReply(hex('51 06 01 00 8a 24 4e ff 05 01 00 40 00'), true).capacity, 64, 'a firmware without the byte');
  assert.deepEqual(darmoshark.parseReply(hex('51 06 01 00 8a 24 4e ff 05 01 00 4a 01')), { capacity: 74, charging: true });
  // asleep: the buffer goes on showing the answer to 03, never one to 06
  const buffer = { last: hex('51 06 01 00 8a 24 4e ff 05 01 09 40 00') };
  devices.set('dms', {
    async sendFeatureReport(b) { if (b[1] === 0x03) buffer.last = hex('51 03 01'); return b.length; },
    async getFeatureReport() { return Buffer.from(buffer.last); },
    async close() {},
  });
  await assert.rejects(darmoshark.readBattery({ vendorId: 0x248a, productId: 0xff30, channels: [{ path: 'dms', usagePage: 0x008c, usage: 0x01 }] }), /mouse is not answering/);
});

test('Rapoo: charging, an unlinked receiver, and a second status collection', async () => {
  const rapoo = require('../src/main/hid/drivers/rapoo');
  assert.deepEqual(rapoo.parseStatus([0xbb, 0xb0, 0x71, 0x84, 0x03, 0x02, 0x5f]), { capacity: 95, charging: true });
  assert.equal(rapoo.parseStatus([0xbb, 0xb0, 0x71, 0x84, 0x03, 0x02, 0x7f]), null);
  assert.deepEqual(rapoo.parseStatus([0x07, 0x02, 0x01, 0xd0, 0x07, 0xd0, 0x07, 0x03, 0x64]), { capacity: 100, charging: true });
  const linked = [0x07, 0x20, 0x03, 0x20, 0x03, 0x20, 0x03, 0x01, 0x19, 0, 0x04, 0x84, 0, 0x17, 0x46, 0, 0x02, 0x03, 0xbc];
  assert.equal(rapoo.parseStatus(linked).capacity, 25);
  assert.equal(rapoo.parseStatus([...linked.slice(0, 18), 0x3c]), null);
  devices.set('vt9-a', new FakeDevice([]));
  devices.set('vt9-b', new FakeDevice([[0xbb, 0xb0, 0x51, 0xd0, 0x07, 0x01, 0x5e]]));
  const channels = ['vt9-a', 'vt9-b'].map((path) => ({ path, usagePage: 0xff00, usage: 0x02 }));
  assert.deepEqual(await rapoo.readBattery({ vendorId: 0x24ae, productId: 0x1205, channels }), { capacity: 94 });
});

test('ROG SPEEDNOVA receiver 1ad0: a keyboard on it is read, a card saved by the table too', async () => {
  const { detectDriver, driverById } = require('../src/main/hid/drivers');
  const ask = (answers) => ({
    queue: [], async write(b) { this.queue.push(answers[b[0]]); return b.length; },
    async read() { return Buffer.from(this.queue.shift() || []); }, async close() {},
  });
  const receiver = (name, mouse, keyboard) => {
    devices.set(`${name}-m`, ask({ 0x03: pad(mouse, 64) }));
    devices.set(`${name}-k`, ask({ 0x02: pad(keyboard, 64) }));
    return { vendorId: 0x0b05, productId: 0x1ad0, product: '', channels: [{ path: `${name}-m`, usagePage: 0xff01, usage: 1 }, { path: `${name}-k`, usagePage: 0xff00, usage: 1 }] };
  };
  const azoth = receiver('azoth', [0x03, 0xff, 0xaa], [0x02, 0x12, 0x01, 0, 0, 0, 0x24, 0x02, 0x01, 0, 0x14, 0x24]);
  assert.equal(detectDriver(azoth).id, 'rog-omni');
  assert.deepEqual(await detectDriver(azoth).readBattery(azoth), { capacity: 36, charging: false });
  assert.deepEqual(await driverById('tabled').readBattery(azoth), { capacity: 36, charging: false });
  const harpe = receiver('harpe', [0x03, 0x12, 0x07, 0, 0, 0x35, 0x02, 0x14, 0xfd, 0x0e, 0], [0x02, 0xff, 0xaa]);
  assert.deepEqual(await detectDriver(harpe).readBattery(harpe), { capacity: 53, charging: false });
  const asleep = receiver('asleep', [0x03, 0xff, 0xaa], [0x02, 0xff, 0xaa]);
  await assert.rejects(detectDriver(asleep).readBattery(asleep), /device is off/);
  assert.equal(familyOf({ vendorId: 0x0b05, productId: 0x1ad0 }, 'rog-omni').key, 'family:ASUS ROG Harpe II Ace');
  // the card is named after what answered: a keyboard on SPEEDNOVA is the Azoth 96 HE, a mouse stays as it is
  const omni = require('../src/main/hid/drivers/rog-omni');
  const seen = (d, id) => ({ ...d, id, vendorId: 0x0b05 });
  const keyboard = seen(azoth, 'kb-card');
  await detectDriver(keyboard).readBattery(keyboard);
  assert.deepEqual(omni.onReceiver(keyboard), { deviceType: 'keyboard', product: 'ROG AZOTH 96 HE' });
  const mouse = seen(harpe, 'mouse-card');
  await detectDriver(mouse).readBattery(mouse);
  assert.deepEqual(omni.onReceiver(mouse), { deviceType: 'mouse', product: null });
  const razer = require('../src/main/hid/drivers/razer');
  assert.equal(razer.kindOf(0x00ab), 'mouse'); // Basilisk V3 Pro
});

test('LAMZU level 0 is the mouse away, Glorious level 0 is an empty battery', () => {
  const { parseReply } = require('../src/main/hid/drivers/sinowealth');
  const reply = (level) => [0, 0xa1, 0, 2, 2, 0, 0x83, 0, level];
  assert.deepEqual(parseReply(reply(0), false, 0x373e), { offline: true });
  assert.equal(parseReply(reply(0), false, 0x258a).capacity, 1);
  assert.equal(parseReply(reply(255), false, 0x373e), null);
});

test('Fantech Helios XD3 counts in tenths; BY Tech does not read its own question', () => {
  const { readsTenths } = require('../src/main/hid/drivers/kysona');
  for (const productId of [0xfa55, 0xfa56]) assert.equal(readsTenths({ vendorId: 0x25a7, productId }), true);
  const { parseReply, REQUEST } = require('../src/main/hid/drivers/bytech');
  assert.equal(parseReply([...REQUEST]), null);
});

test('Cosmic Byte Aether on its cable: no level there, so the card keeps its own', async () => {
  const cosmic = require('../src/main/hid/drivers/cosmic-byte');
  devices.set('aether', new FakeDevice([[0x09, 0x40]]));
  const cable = { vendorId: 0x248a, productId: 0x5b49, channels: [{ path: 'aether', usagePage: 0xff05, usage: 0x01 }] };
  assert.equal(cosmic.matches(cable), true);
  await assert.rejects(cosmic.readBattery(cable), /charging on its cable/);
});

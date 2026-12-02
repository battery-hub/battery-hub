const test = require('node:test');
const assert = require('node:assert');
const Module = require('module');

// The AJAZZ AJ179 V2 receiver (249A:5C2F) answers report 0x10 with a 32-byte frame. This one was
// captured on hardware with the mouse on its battery:
//   10 00 01 0B 4E 36 32 34 84 01 11 01 00 5F 01 00 .. 00 E1
const BATTERY_FRAME = [0x10, 0x00, 0x01, 0x0b, 0x4e, 0x36, 0x32, 0x34, 0x84, 0x01, 0x11, 0x01, 0x00, 0x5f, 0x01,
  ...new Array(16).fill(0), 0xe1];
const CHARGING_FRAME = [...BATTERY_FRAME.slice(0, 12), 0x01, 0x64, ...BATTERY_FRAME.slice(14, 31), 0xe7];

// The Weikav K75 on the same receiver answers a plain GET_FEATURE 6 on its 0xFF04/0x0002 collection.
const K75_FRAME = [0x06, 0x00, 0x02, 0x64, 0x64, 0x64, 0xd5, 0x86, 0x27];

class FakeDevice {
  constructor(frame) { this.frame = frame; this.sent = []; this.featureReads = []; }
  async read() { return Buffer.from([]); }
  async write(bytes) { this.sent.push(Array.from(bytes)); return Array.from(bytes).length; }
  async getFeatureReport(id, length) { this.featureReads.push([id, length]); return Buffer.from(this.frame); }
  async sendFeatureReport() { return 0; }
  async close() {}
}

const fake = new FakeDevice(K75_FRAME);
const load = Module._load;
Module._load = function (request, ...rest) {
  if (request === 'node-hid') return { HIDAsync: { open: async () => fake } };
  if (request === 'child_process') return { execFile: (file, args, options, cb) => (cb || options)(new Error('no helper in tests')) };
  return load.call(this, request, ...rest);
};
const table = require('../src/main/hid/drivers/table');
const compx = require('../src/main/hid/drivers/compx');
Module._load = load;

const receiver = { vendorId: 0x249a, productId: 0x5c2f, product: 'Wireless-Receiver', channels: [
  { path: 'mi_00', usagePage: 0x0001, usage: 2, interface: 0 },
  { path: 'mi_01', usagePage: 0x0001, usage: 6, interface: 1 },
  { path: 'mi_02', usagePage: 0x0001, usage: null, interface: 2 },
] };

test('AJ179 V2: the table entry claims the receiver on its MI_02 collection', () => {
  const entry = table.find(receiver);
  assert.ok(entry, 'the receiver is in the table');
  assert.equal(entry.name, 'AJAZZ AJ179 V2');
  assert.equal(entry.kind, 'mouse');
  assert.deepEqual(entry.channel, { interface: 2 });
  const request = entry.steps[0].request;
  assert.equal(request.length, 32, 'the receiver takes a 32-byte output report');
  assert.equal(request[0], 0x10);
  assert.ok(request.slice(1).every((b) => b === 0));
});

test('AJ179 V2: level is byte 13 and charging is bit 0 of byte 12', () => {
  const parse = table.find(receiver).steps[0].parse;
  assert.deepEqual(parse(BATTERY_FRAME), { capacity: 95, charging: false });
  assert.deepEqual(parse(CHARGING_FRAME), { capacity: 100, charging: true });
});

test('AJ179 V2: frames from another command, a truncated frame and an impossible level are skipped', () => {
  const parse = table.find(receiver).steps[0].parse;
  assert.equal(parse([0x12, 0x02, 0xff, ...new Array(29).fill(0)]), null, 'a settings reply is not a level');
  assert.equal(parse([0x10, 0x00, 0x01]), null, 'too short to hold a level');
  assert.equal(parse([...BATTERY_FRAME.slice(0, 13), 0x00, ...BATTERY_FRAME.slice(14)]), null, '0 is not a level');
  assert.equal(parse([...BATTERY_FRAME.slice(0, 13), 0xff, ...BATTERY_FRAME.slice(14)]), null, '255 is not a level');
});

test('K75: the receiver\'s feature report is read before the keyboard session, which a K75 refuses', async () => {
  const k75 = { vendorId: 0x3554, productId: 0xfa09, product: '2.4G Wireless Receiver', channels: [
    { path: 'fa09-ff02', usagePage: 0xff02, usage: 2, interface: 1 },
    { path: 'fa09-ff04', usagePage: 0xff04, usage: 2, interface: 1 },
  ] };
  assert.equal(compx.matches(k75), true);
  fake.sent = [];
  fake.featureReads = [];
  const reading = await compx.readBattery(k75);
  assert.deepEqual(reading, { capacity: 100 });
  assert.deepEqual(fake.featureReads, [[0x06, 9]]);
  assert.equal(fake.sent.length, 0, 'nothing is written: every write on 0xFF02 is refused by a K75');
});

test('K75: a receiver without the 0xFF04 collection is left to the existing paths', async () => {
  const noFeature = { vendorId: 0x3554, productId: 0xfa09, channels: [{ path: 'x', usagePage: 0xff02, usage: 2 }] };
  assert.equal(await compx.readFeature(noFeature), null);
});

test('K75: a feature report that is not a level is ignored', async () => {
  const other = new FakeDevice([0x06, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
  const saved = fake.frame;
  fake.frame = other.frame;
  try {
    assert.equal(await compx.readFeature({ vendorId: 0x3554, productId: 0xfa09, channels: [{ path: 'p', usagePage: 0xff04, usage: 2 }] }), null);
  } finally {
    fake.frame = saved;
  }
});

// Issue check of 2026-12-24: #279 (ASTRO A30 on 9886:0050) and #623 (a RAWM receiver's own level message).
const test = require('node:test');
const assert = require('node:assert');
const Module = require('node:module');

const frames = []; // what the dongle has sent
let onWrite = () => {};
const fakeHid = {
  HIDAsync: {
    open: async () => ({
      read: async () => { await new Promise((r) => setTimeout(r, 1)); return Buffer.from(frames.shift() || []); },
      write: async (bytes) => { onWrite(bytes); return bytes.length; },
      close: async () => {},
    }),
  },
};
const load = Module._load;
Module._load = function (request, ...rest) {
  if (request === 'node-hid') return fakeHid;
  return load.call(this, request, ...rest);
};
const astro = require('../src/main/hid/drivers/logitech-f2');
const { detectDriver } = require('../src/main/hid/drivers');
const { isUnconfirmed } = require('../src/main/hid/unconfirmed');
const rawm = require('../src/main/hid/drivers/rawm');
Module._load = load;

const report = (hex, length) => { const b = [...Buffer.from(hex, 'hex')]; return b.concat(new Array(length - b.length).fill(0)); };
const f2 = (hex) => report(hex, 271);
const BATTERY = f2('f200000c1e82400000f20006000000000200433c02'); // wattray's recording: 67 %, charging
// The three frames of the scan in #279 (9886:0050): none of them is the battery.
const OTHERS = ['f200000c1e82400000f200080000000009000200000100', 'f200000c1e82400000f20004000000000a000a', 'f200000c1e82400000f200050000000007001f01'].map(f2);
let count = 0;
const a30 = (productId = 0x0050, vendorId = 0x9886) => ({
  vendorId, productId, product: 'ASTRO A30',
  channels: [[0x0c, 1], [0xff03, 3], [0xff03, 2], [0xff03, 1], [0xff00, 1]].map(([usagePage, usage]) => ({ usagePage, usage, path: `a30-${count += 1}` })),
});

test('ASTRO A30 (#279): all three dongles go to the driver, not confirmed yet', () => {
  for (const id of [0x0062, 0x0050, 0x004f]) {
    assert.equal(detectDriver(a30(id)).id, 'logitech-f2');
    assert.ok(isUnconfirmed(`${0x9886}:${id}:`));
  }
});

test('ASTRO A30: only the battery event counts, not the other frames', () => {
  assert.deepEqual(astro.eventOf(BATTERY), { capacity: 67, charging: true });
  assert.deepEqual(astro.eventOf(f2('f200000c1e82400000f20006000000000200505000')), { capacity: 80, charging: false });
  for (const f of OTHERS) assert.equal(astro.eventOf(f), null);
  assert.equal(astro.eventOf(f2('f200000c1e82400000f20006000000000210433c02')), null, 'another function');
  assert.equal(astro.eventOf(f2('f200000c1e82400000f20006000000000200000000')), null, 'zeros are not a level');
  assert.equal(astro.eventOf(f2('f200000c1e82400000f2000600000000020065c802')), null);
  assert.equal(astro.eventOf([]), null);
});

test('ASTRO A30: a silent one shows what it sent, and waits when it sent nothing', async () => {
  frames.length = 0; onWrite = () => {};
  frames.push(OTHERS[0], BATTERY, OTHERS[1]);
  assert.deepEqual(await astro.readBattery(a30()), { capacity: 67, charging: true });
  frames.push(...OTHERS);
  await assert.rejects(astro.readBattery(a30()), /^Error: waiting for the headset to send its level$/);
  await assert.rejects(astro.readBattery(a30(0x0ad8, 0x046d)), /^Error: headset is not answering$/, 'the G735 as before');
});

test('ASTRO A30: an answer beats an event, and one that says it is off is off', async () => {
  frames.length = 0;
  const answer = (hex) => f2(`f200000c1e82400000f2000600000000${hex}`);
  onWrite = (b) => frames.push(b[16] === 0 ? answer('000b0200') : answer('020b323200'));
  frames.push(BATTERY);
  assert.deepEqual(await astro.readBattery(a30()), { capacity: 50, charging: false });
  onWrite = () => frames.push(answer('ff000b09'));
  frames.push(BATTERY);
  await assert.rejects(astro.readBattery(a30()), /^Error: headset is off$/);
  onWrite = () => {};
});

test('RAWM HS Receiver 1915:2346 (#598, #623): its owner found the level where the driver reads it', () => {
  // Their Set up profile: report C0, byte 9 = 73 %. That is the mouse's own battery message on client channel 0.
  const frame = report('c089ffffffff0b05174900', 64);
  const [message] = rawm.createReader().feed(frame);
  assert.equal(frame[9], 73);
  assert.deepEqual(rawm.readingOf(message), { capacity: 73, charging: false });
});

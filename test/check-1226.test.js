// Check of 2026-12-26: #642 (ROYALAXE keyboards on Akko's 2.4G receiver), #643 (A50 X), #633 (HS6209 confirmed).
const test = require('node:test');
const assert = require('node:assert');
const Module = require('node:module');

// answers: the request's first byte -> the 64 bytes the receiver gives back for it (none: all zeros)
let answers = {};
let asked = [];
const load = Module._load;
Module._load = function (request, ...rest) {
  if (request !== 'node-hid') return load.call(this, request, ...rest);
  let last = 0;
  return {
    HIDAsync: {
      open: async () => ({
        read: async () => Buffer.alloc(0),
        write: async (b) => b.length,
        sendFeatureReport: async (b) => { last = b[1]; asked.push(b[1]); return b.length; },
        getFeatureReport: async () => { const b = Buffer.alloc(65); Buffer.from(answers[last] || []).copy(b, 1); return b; },
        close: async () => {},
      }),
    },
  };
};
const tabled = require('../src/main/hid/drivers/tabled');
const table = require('../src/main/hid/drivers/table');
Module._load = load;

const receiver = {
  id: '9639:9248:', vendorId: 0x25a7, productId: 0x2420, product: '2.4G Wireless Device',
  channels: [{ usagePage: 1, usage: 6, interface: 0, path: 'akko-1226' }],
};
const read = (a) => { answers = a; asked = []; return tabled.readBattery(receiver); };
const AKKO = [0xaa, 0x55, 0x01];

test('ROYALAXE on 25a7:2420: FB alone when FD gets no answer, with the frames an R87 gave (#642)', async () => {
  const awake = await read({ 0xfb: [0x01, 0x5a, 0x00, 0x01, 0x00, 0x01] });
  assert.deepStrictEqual([awake.capacity, awake.charging], [90, false]);
  assert.ok(asked.includes(0xfd) && asked[asked.length - 1] === 0xfb);
  const onCable = await read({ 0xfb: [0x01, 0x5f, 0x01, 0x01, 0x00, 0x01] });
  assert.deepStrictEqual([onCable.capacity, onCable.charging], [95, true]);
  await assert.rejects(read({ 0xfb: [0x00, 0x55, 0x00, 0x00, 0x00, 0x00] }), /keyboard is off/);
  await assert.rejects(read({}), /not answering/); // all zeros is no answer, not 0 %
  await assert.rejects(read({ 0xfb: [0x01, 0x5a, 0x00, 0x01, 0x00, 0x00] }), /not answering/); // another firmware's tail
});

test('Akko on 25a7:2420: a resting keyboard is off or asleep, not "not answering" (measured frames)', async () => {
  const awake = await read({ 0xfd: AKKO, 0xfb: [0x01, 0x3a, 0x00, 0x01] });
  assert.deepStrictEqual([awake.capacity, awake.charging], [58, false]);
  await assert.rejects(read({ 0xfd: AKKO, 0xfb: [0x01, 0x3d, 0x01, 0x01] }), /keyboard is off/);
  await assert.rejects(read({ 0xfd: AKKO, 0xfb: [0x00, 0x3d, 0x01, 0x00] }), /keyboard is off/);
  await assert.rejects(read({ 0xfd: AKKO, 0xfb: [0xfb] }), /not answering/); // our own question handed back
});

test('ASTRO A50 X 046d:0b0b: the frame its owner\'s scan caught reads as the 80 % they saw (#643)', () => {
  const entry = table.find({ vendorId: 0x046d, productId: 0x0b0b, channels: [{ usagePage: 0xff32, usage: 0x74 }] });
  const frame = [0x02, 0x0c, 0x06, 0x00, 0x06, 0x00, 0x50, 0x50, 0x00, ...new Array(55).fill(0)];
  assert.deepStrictEqual(entry.steps[0].parse(frame), { capacity: 80, charging: false });
});

test('the HS6209 receiver 1ea7:0066 is confirmed by an owner (#633), the others aren\'t', () => {
  const { IDS } = require('../src/main/hid/unconfirmed');
  assert.ok(!IDS.has('1ea7:0066'));
  assert.ok(IDS.has('1ea7:0064') && IDS.has('1ea7:0067'));
});

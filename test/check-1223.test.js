// Issue check of 2026-12-23: #466 (two collections with the same page and usage) and #611 (Lunacy Another One).
const test = require('node:test');
const assert = require('node:assert');
const Module = require('node:module');

// path -> { frames: [...], error, opens, writes }
const hids = new Map();
const fakeHid = {
  HIDAsync: {
    open: async (path) => {
      const h = hids.get(path);
      h.opens = (h.opens || 0) + 1;
      if (h.openError) throw new Error('cannot open device');
      return {
        read: async () => {
          await new Promise((r) => setImmediate(r));
          if (h.error) throw new Error('could not read from HID device');
          return Buffer.from(h.frames.shift() || []);
        },
        write: async () => { h.writes = (h.writes || 0) + 1; if (h.reply) h.frames.push(h.reply); return 1; },
        sendFeatureReport: async () => { h.writes = (h.writes || 0) + 1; return 1; },
        close: async () => {},
      };
    },
  },
};
const load = Module._load;
Module._load = function (request, ...rest) {
  if (request === 'node-hid') return fakeHid;
  return load.call(this, request, ...rest);
};
const generic = require('../src/main/hid/drivers/generic');
const { detectDriver } = require('../src/main/hid/drivers');
const { parsePixart } = require('../src/main/hid/drivers/cosmic-byte');
const { isUnconfirmed } = require('../src/main/hid/unconfirmed');
Module._load = load;

let count = 0;
function device(vendorId, productId, product, channels) {
  return {
    vendorId, productId, product,
    channels: channels.map(({ usagePage, usage, ...hid }) => {
      const path = `check-1223-${count += 1}`;
      hids.set(path, { frames: [], ...hid });
      return { path, usagePage, usage };
    }),
  };
}
const FF00 = { usagePage: 0xff00, usage: 0x02 };
const scanned = [0xbb, 0xb0, 0x51, 0x00, 0x19, 0x01, 0x63]; // #466's own scan, the mouse at 99 %
const profile = { usagePage: 0xff00, usage: 0x02, reportKind: 'input', reportId: 0xbb, byteOffset: 6, scaleMin: 0, scaleMax: 100, trigger: null };
const rapoo = (...channels) => device(0x24ae, 0x1205, 'Rapoo Gaming Device', channels);

test('#466: the frame on the second ff00:0002 is heard, by the driver and by a Set up profile', async () => {
  const builtIn = rapoo({ ...FF00 }, { ...FF00, frames: [scanned] });
  assert.equal(detectDriver(builtIn).id, 'rapoo');
  assert.deepEqual(await detectDriver(builtIn).readBattery(builtIn), { capacity: 99 });
  assert.equal((await generic.readBattery(rapoo({ ...FF00 }, { ...FF00, frames: [scanned] }), profile)).capacity, 99);
  assert.equal((await generic.readBattery(rapoo({ ...FF00 }, { ...FF00, frames: [[], scanned] }), profile)).capacity, 99); // sent while listening
});

test('#466: a second collection that cannot be opened or read does not spoil the first', async () => {
  for (const broken of [{ openError: true }, { error: true }]) {
    assert.equal((await generic.readBattery(rapoo({ ...FF00, frames: [[], scanned] }, { ...FF00, ...broken }), profile)).capacity, 99);
  }
  const d = rapoo({ ...FF00, error: true }, { ...FF00, frames: [[], scanned] });
  assert.equal((await generic.readBattery(d, profile)).capacity, 99); // the first one fails: the other is still heard
  await assert.rejects(generic.readBattery(rapoo({ ...FF00, error: true }, { ...FF00, error: true }), profile), /could not read/);
});

test('#466: a profile hears only the collections with its own page and usage', async () => {
  const d = rapoo({ ...FF00, frames: [scanned] }, { usagePage: 0xff00, usage: 0x0e, frames: [[0xbb, 0xb0, 0x51, 0, 0x19, 1, 12]] });
  assert.equal((await generic.readBattery(d, profile)).capacity, 99);
  assert.equal(hids.get(d.channels[1].path).opens, undefined);
});

test('Lunacy Another One 093a:522c (#611): report 9 on FF05, byte 1 the level, only listened to', async () => {
  const FF05 = { usagePage: 0xff05, usage: 0x01 };
  const push = (level, second = 0x10) => [0x09, level, second, 8, 0, 0x1f, 0x1f, 1];
  const d = device(0x093a, 0x522c, 'Lunacy Another One', [{ ...FF05, frames: [push(39)] }]);
  assert.equal(detectDriver(d).id, 'cosmic-byte');
  assert.deepEqual(await detectDriver(d).readBattery(d), { capacity: 39, charging: false }); // its owner saw 39 %
  const listening = device(0x093a, 0x522c, 'Lunacy Another One', [{ ...FF05, frames: [[], push(39)] }]);
  assert.equal((await detectDriver(listening).readBattery(listening)).capacity, 39);
  assert.equal(hids.get(listening.channels[0].path).writes, undefined);
  assert.deepEqual(parsePixart(push(0xe1)), { capacity: 97, charging: true }); // OpenMouse's charge cycle
  for (const f of [push(0), push(0x80), push(101), push(0xe5), push(0x89, 0xff), [0x09], [0x05, 39, 0x10]]) assert.equal(parsePixart(f), null);
  // Incott, AULA SC900 and others share the id and may use another layout
  for (const name of ['Incott 8K Receiver', 'LB-M9PRO', '']) assert.equal(detectDriver({ ...d, product: name }), null);
  assert.ok(isUnconfirmed(`${0x093a}:${0x522c}:`));
});

test('an "off" from an optional question after the level keeps the level; before it, it is off', async () => {
  const { runSteps } = require('../src/main/hid/drivers/tabled');
  const ask = (...results) => {
    const d = device(1, 1, '', [{ ...FF00, reply: [1] }]);
    return runSteps(d.channels[0], { kind: 'mouse' }, results.map(([r, optional]) => ({ request: [0], optional, parse: () => r })), 1);
  };
  assert.equal((await ask([{ capacity: 80 }], [{ offline: true }, true])).capacity, 80);
  await assert.rejects(ask([{ offline: true }, true], [{ capacity: 80 }]), /is off/);
  await assert.rejects(ask([{ capacity: 80 }], [{ offline: true }]), /is off/);
});

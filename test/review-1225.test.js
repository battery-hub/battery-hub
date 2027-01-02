// Faults a review found on 2026-12-25: the ASTRO A30 read (#279), two identical collections, Traditional Chinese.
const test = require('node:test');
const assert = require('node:assert');
const Module = require('node:module');

// path -> { frames, opens, closes, onWrite, onFeature, feature }
const hids = new Map();
const fakeHid = {
  HIDAsync: {
    open: async (path) => {
      const h = hids.get(path);
      h.opens = (h.opens || 0) + 1;
      return {
        read: async () => { await new Promise((r) => setTimeout(r, 1)); return Buffer.from(h.frames.shift() || []); },
        write: async (b) => { if (h.onWrite) h.onWrite(b); return b.length; },
        sendFeatureReport: async (b) => { h.sent = b; return b.length; },
        getFeatureReport: async () => Buffer.from(h.feature || []),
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
const astro = require('../src/main/hid/drivers/logitech-f2');
const generic = require('../src/main/hid/drivers/generic');
const { resolveLanguage } = require('../src/renderer/i18n-core');
Module._load = load;

let count = 0;
function device(vendorId, productId, product, channels) {
  return {
    vendorId, productId, product,
    channels: channels.map(({ usagePage, usage, ...hid }) => {
      const path = `check-1225-${count += 1}`;
      hids.set(path, { frames: [], ...hid });
      return { path, usagePage, usage };
    }),
  };
}
const hid = (d, i = 0) => hids.get(d.channels[i].path);
const report = (hex, length) => { const b = [...Buffer.from(hex.replace(/ /g, ''), 'hex')]; return b.concat(new Array(length - b.length).fill(0)); };

const f2 = (hex) => report(hex, 271);
const EVENT = f2('f200000c1e82400000f20006000000000200433c02'); // 67 %, charging
const answer = (hex) => f2(`f200000c1e82400000f2000600000000${hex}`);
const a30 = (hidOf) => device(0x9886, 0x0050, 'ASTRO A30', [{ usagePage: 0xff03, usage: 1, ...hidOf }]);

test('ASTRO A30: one that has answered and falls silent is not answering, one that never did is waited for', async () => {
  const d = a30();
  hid(d).onWrite = (b) => hid(d).frames.push(b[16] === 0 ? answer('000b0200') : answer('020b323200'));
  assert.equal((await astro.readBattery(d)).capacity, 50);
  hid(d).onWrite = () => {};
  await assert.rejects(astro.readBattery(d), /^Error: headset is not answering$/);
  await assert.rejects(astro.readBattery(a30()), /^Error: waiting for the headset/);
});

test('ASTRO A30: its own message counts when the question is refused, half answered or unknown', async () => {
  const cases = {
    refused: () => { throw new Error('Cannot write to hid device'); },
    half: (h) => (b) => { if (b[16] === 0) h.frames.push(answer('000b0200')); },
    unknown: (h) => () => h.frames.push(answer('ff000b05')),
  };
  for (const [name, make] of Object.entries(cases)) {
    const d = a30({ frames: [EVENT] });
    hid(d).onWrite = name === 'refused' ? make : make(hid(d));
    assert.deepEqual(await astro.readBattery(d), { capacity: 67, charging: true }, name);
    await assert.rejects(astro.readBattery(d), /^Error: waiting for the headset/, name);
    hid(d).frames.push(EVENT); // sent between two polls
    assert.equal((await astro.readBattery(d)).capacity, 67, name);
    assert.equal(hid(d).opens, 1, `${name}: the same handle keeps listening`);
  }
});

test('two identical collections: the level just sent beats the other one\'s older copy', async () => {
  const FF00 = { usagePage: 0xff00, usage: 2 };
  const profile = { ...FF00, reportKind: 'input', reportId: 0xbb, byteOffset: 1, scaleMin: 0, scaleMax: 100, trigger: null };
  const d = device(1, 1, '', [{ ...FF00, frames: [[], [0xbb, 60]] }, { ...FF00 }]);
  assert.equal((await generic.readBattery(d, profile)).capacity, 60);
  hid(d, 1).frames.push([0xbb, 60]); // the copy next() left waiting
  hid(d, 0).frames.push([0xbb, 55]);
  assert.equal((await generic.readBattery(d, profile)).capacity, 55);
});

test('Traditional Chinese also for Windows languages that name the script', () => {
  for (const l of ['zh-Hant', 'zh-Hant-TW', 'zh_TW', 'zh-HK', 'zh-MO']) assert.equal(resolveLanguage('system', l), 'zh-TW', l);
  for (const l of ['zh-CN', 'zh-SG', 'zh-Hans-HK', 'zh']) assert.equal(resolveLanguage('system', l), 'zh', l);
});

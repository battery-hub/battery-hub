// Check of 2026-12-25: #629 (Pwnage mice), the PixArt 8K mice and Keychron's 8K mice.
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
const { detectDriver } = require('../src/main/hid/drivers');
const { familyOf } = require('../src/main/hid/cable');
const { isUnconfirmed } = require('../src/main/hid/unconfirmed');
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

test('Pwnage (#629): the question goes to the 0xFFFF collection without a usage, and is read as captured', async () => {
  for (const [usage, id, reply, reading] of [
    [undefined, 0x2006, 'a1 00 02 02 00 83 00 58', { capacity: 88, charging: false }],
    [0, 0x2005, 'a1 00 02 02 00 83 01 49', { capacity: 73, charging: true }],
  ]) {
    // the channels of #629's scan
    const d = device(0x3662, id, 'Wireless Gaming Mouse V3', [{ usagePage: 1, usage: 6 }, { usagePage: 0xffff, usage: 1 }, { usagePage: 0xffff, usage, feature: report(`00 ${reply}`, 65) }, { usagePage: 0xffa0, usage: 1 }]);
    assert.deepEqual(await detectDriver(d).readBattery(d), reading);
    assert.deepEqual([...hid(d, 2).sent].slice(0, 8), [0, 0, 0, 2, 2, 0, 0x83, 0]);
    assert.equal(hid(d, 2).sent.length, 65);
    assert.equal(hid(d, 1).opens, undefined);
  }
  const off = device(0x3662, 0x2006, '', [{ usagePage: 0xffff, usage: 0, feature: report('00 a0 00 02 02 00 83 00 00', 65) }]);
  await assert.rejects(detectDriver(off).readBattery(off));
});

test('Pwnage: every mouse of its hub is known, unconfirmed, and one card with its cable', () => {
  for (const [dongle, cable] of [[0x2002, 0x2001], [0x2004, 0x2003], [0x2006, 0x2005], [0x2008, 0x2007], [0x200a, 0x200b], [0x2012, 0x2011]]) {
    const symm = dongle === 0x2012;
    const of = (id) => device(0x3662, id, '', [symm ? { usagePage: 0xff02, usage: 2 } : { usagePage: 0xffff, usage: 0 }]);
    const families = [dongle, cable].map((id) => {
      const driver = detectDriver(of(id));
      assert.equal(driver.id, symm ? 'kysona' : 'tabled', id.toString(16));
      assert.ok(isUnconfirmed(`${0x3662}:${id}:`));
      return familyOf(of(id), driver.id);
    });
    assert.equal(families[0].key, families[1].key);
    assert.notEqual(families[0].cable, true);
    assert.equal(families[1].cable, true);
  }
});

test('Pwnage Symm 3: the captured CompX answer', () => {
  const { parseFrame } = require('../src/main/hid/drivers/kysona');
  const r = parseFrame(report('08 04 00 00 00 02 28 00 0e ce 00 00 00 00 00 00 43', 17));
  assert.equal(r.capacity, 40);
  assert.equal(r.charging, false);
});

test("Keychron's 8K question also goes to the other mice its Launcher asks that way", async () => {
  const reply = report('b4 06', 64);
  reply[20] = 0x80 | 64;
  for (const [vendorId, productId] of [[0x3434, 0xd06e], [0x3434, 0xd091], [0x362d, 0xd034], [0x362d, 0xd050], [0x362d, 0xd046]]) {
    const d = device(vendorId, productId, '', [{ usagePage: 1, usage: 2 }, { usagePage: 0xffc1, usage: 1 }]);
    hid(d, 1).onWrite = (b) => { assert.deepEqual([...b].slice(0, 2), [0xb3, 0x06]); hid(d, 1).frames.push(reply); };
    const r = await detectDriver(d).readBattery(d);
    assert.deepEqual([r.capacity, r.charging], [64, true]);
    assert.ok(isUnconfirmed(`${vendorId}:${productId}:`));
  }
  assert.equal(detectDriver(device(0x3434, 0xd06e, '', [{ usagePage: 1, usage: 2 }])), null);
});

test('Skullcandy (#603): every dongle of Skull-HQ is asked the same way, on 0xFF13 first', () => {
  const audeze = require('../src/main/hid/drivers/audeze');
  for (const id of [0x5320, 0x3311, 0x3221, 0x3223]) {
    // the channels of #603's scan
    const d = device(0x34f0, id, 'CRUSHER PLYR 720X Dongle Chat', [{ usagePage: 0x0c, usage: 1 }, { usagePage: 0xff13, usage: 1 }, { usagePage: 0x0b, usage: 5 }]);
    assert.equal(detectDriver(d).id, 'audeze');
    assert.equal(audeze.candidates(d)[0].usagePage, 0xff13);
    assert.ok(isUnconfirmed(`${0x34f0}:${id}:`));
  }
  assert.equal(detectDriver(device(0x34f0, 0x5210, '', [{ usagePage: 0xff13, usage: 1 }])), null, 'the headset itself, on its cable');
  // Skull-HQ's GetBatteryInfoCmd: 0x0CD6, then status 0, the role it asked for and the level
  assert.deepEqual(audeze.buildRequest().slice(0, 10), [0x06, 7, 0x80, 0x05, 0x5a, 3, 0, 0xd6, 0x0c, 0]);
  assert.deepEqual(audeze.parseReports([[0x07, 9, 0x80, 0x05, 0x5d, 5, 0, 0xd6, 0x0c, 0, 0, 89]]), { capacity: 89, charging: null });
});

test('Incott 8K receiver and AULA SC900 Pro: only by name, only listened to, both FF05 collections heard', async () => {
  const FF05 = { usagePage: 0xff05, usage: 1 };
  for (const [id, name, frame, reading] of [
    [0x522c, 'incott 8K wireless mouse', '09 5f 10 04 00 0f 0f 10', { capacity: 95, charging: false }],
    [0x522c, 'incott 029 pro 8K wireless mouse', '09 e1 10 04 00 0f 0f 10', { capacity: 97, charging: true }],
    [0x522c, 'SC900PRO', '09 4d 30', { capacity: 77, charging: false }],
    [0x622c, 'SC900PRO', '09 c8 36', { capacity: 72, charging: true }],
  ]) {
    const d = device(0x093a, id, name, [FF05, { ...FF05, frames: [report(frame, 33)], onWrite: () => assert.fail('nothing is written') }]);
    assert.equal(detectDriver(d).id, 'cosmic-byte', name);
    assert.deepEqual(await detectDriver(d).readBattery(d), reading);
    assert.equal(hid(d, 1).sent, undefined);
    assert.ok(isUnconfirmed(`${0x093a}:${id}:`));
  }
  const { parsePixart } = require('../src/main/hid/drivers/cosmic-byte');
  assert.equal(parsePixart(report('09 01 55', 33)), null, "Incott's older layout: charging, then the level");
  assert.equal(parsePixart(report('09 81 01', 33)), null, "a command's echo");
  for (const [id, name] of [[0x522c, 'Wireless Gaming Mouse'], [0x522c, 'LB-M9PRO'], [0x622c, 'incott Esports G23 Pro mouse']]) {
    assert.equal(detectDriver(device(0x093a, id, name, [FF05])), null, name);
  }
});

// Issue check of 2026-12-03.
const test = require('node:test');
const assert = require('node:assert');

// akko.js with exchange() replaced: `answer(request)` returns a frame or throws.
async function withAkko(answer, fn) {
  const exchange = require('../src/main/hid/drivers/exchange');
  const original = exchange.exchange;
  const sent = [];
  exchange.exchange = async (channel, request, accept) => {
    sent.push(request);
    const frame = answer(request);
    const reading = accept(frame);
    if (reading == null) throw new Error('timeout waiting for battery response');
    return reading;
  };
  delete require.cache[require.resolve('../src/main/hid/drivers/akko')];
  try {
    await fn(require('../src/main/hid/drivers/akko'), sent);
  } finally {
    exchange.exchange = original;
    delete require.cache[require.resolve('../src/main/hid/drivers/akko')];
  }
}

const rainy = { vendorId: 0x320f, productId: 0x5088, product: 'Wireless Gaming Keyboard', channels: [{ path: 'k', usagePage: 0xff1c, usage: 0x92 }] };
const telinkMouse = { vendorId: 0x320f, productId: 0x226f, product: 'Telink 2.4G Wireless Receiver', channels: [{ path: 'm', usagePage: 0xff1c, usage: 0x92 }] };
const silent = () => { throw new Error('timeout waiting for battery response'); };

test('Rainy75 (#65, #363, #407): a silent keyboard is "keyboard is not answering" after two bursts of the plain request', async () => {
  await withAkko(silent, async (akko, sent) => {
    akko.timing.gapMs = 0;
    await assert.rejects(akko.readBattery(rainy), /^Error: keyboard is not answering$/);
    assert.equal(sent.length, 2 * akko.BURST, 'two bursts of 12, then give up until the next poll');
    for (const r of sent) assert.deepEqual(r.slice(0, 5), [0x04, 0x00, 0x00, 0x1a, 0x06]);
  });
});

test('Rainy75 (#407): the burst stops at the first answer (the owner\'s 86 % frame, 5th try of the 2nd burst)', async () => {
  const frame = [0x04, 0x00, 0x00, 0x1a, 0x06, 0x00, 0x00, 0x00, 0x56, 0x00];
  let n = 0;
  await withAkko(() => (++n === 17 ? frame : []), async (akko, sent) => {
    akko.timing.gapMs = 0;
    assert.deepEqual(await akko.readBattery(rainy), { capacity: 86, charging: false });
    assert.equal(sent.length, 17);
  });
});

test('Rainy75: the frame an owner captured while typing is read (65 %)', async () => {
  const frame = [0x04, 0x00, 0x00, 0x1a, 0x06, 0x00, 0x00, 0x00, 0x41, 0x00];
  await withAkko(() => frame, async (akko) => {
    assert.deepEqual(await akko.readBattery(rainy), { capacity: 65, charging: false });
  });
});

test('Telink mice on the same collection still try the summed request and say "mouse"', async () => {
  await withAkko(silent, async (akko, sent) => {
    await assert.rejects(akko.readBattery(telinkMouse), /^Error: mouse is not answering$/);
    assert.equal(sent.length, 3); // then 04 1C 00 1A 02 (issue #11)
    assert.deepEqual(sent[1].slice(0, 5), [0x04, 0x20, 0x00, 0x1a, 0x06]);
    assert.deepEqual(sent[2].slice(0, 5), [0x04, 0x1c, 0x00, 0x1a, 0x02]);
  });
  const off = [0x04, 0x00, 0x00, 0x1a, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00];
  await withAkko(() => off, async (akko) => {
    await assert.rejects(akko.readBattery(rainy), /^Error: keyboard is off$/);
  });
});

const { find } = require('../src/main/hid/drivers/table');
const { detectDriver } = require('../src/main/hid/drivers');

test('ASUS ROG Strix Impact II Wireless (#343): 12 07, level in quarters as G-Helper reads it', () => {
  const dev = { vendorId: 0x0b05, productId: 0x1949, channels: [{ path: 'a', usagePage: 0xff01, usage: 1, interface: 0 }] };
  const e = find(dev);
  assert.equal(e.name, 'ASUS ROG Strix Impact II Wireless');
  assert.deepEqual(e.steps[0].request.slice(0, 3), [0x00, 0x12, 0x07]);
  const reply = (level, charging) => [0x12, 0x07, 0, 0, level, 0, 0, 0, 0, charging, 0, 0];
  assert.deepEqual(e.steps[0].parse(reply(4, 0)), { capacity: 100, charging: false });
  assert.deepEqual(e.steps[0].parse(reply(1, 1)), { capacity: 25, charging: true });
  assert.equal(e.steps[0].parse(reply(60, 0)), null, 'not a quarter count');
  assert.deepEqual(e.steps[0].parse([0xff, 0xaa, 0, 0]), { offline: true });
  assert.equal(detectDriver(dev).id, 'tabled');
});

test('HyperX Cloud II Wireless (HP) 03f0:018b (#87): matched on FF90/0303 off interface 0, 20-byte 06 FF BB 02', () => {
  const dev = { vendorId: 0x03f0, productId: 0x018b, channels: [
    { path: 'a', usagePage: 0xff90, usage: 0x0303, interface: 3 }, { path: 'b', usagePage: 0xffc0, usage: 1, interface: 3 }] };
  const e = find(dev);
  assert.equal(e.name, 'HyperX Cloud II Wireless (HP)');
  assert.equal(e.steps[0].request.length, 20);
  assert.deepEqual(e.steps[0].request.slice(0, 4), [0x06, 0xff, 0xbb, 0x02]);
  const level = [0x06, 0xff, 0xbb, 0x02, 0, 0, 0, 91, ...new Array(12).fill(0)];
  assert.deepEqual(e.steps[0].parse(level), { capacity: 91 });
  assert.equal(e.steps[0].parse([0x06, 0xff, 0xbb, 0x20, 0x00, 0x01, 0, 0, 0, 0]), null, 'the mute message from the scan');
  assert.equal(find({ ...dev, productId: 0x0696, channels: [{ path: 'a', usagePage: 0xff90, usage: 0x0303, interface: 0 }] }).name, 'HyperX Cloud II Wireless');
});

// razer.js with a fake session. `answers[path]` is a list of statuses (or 'nosend') given in turn.
async function withRazer(answers, fn) {
  const Module = require('node:module');
  const load = Module._load;
  const asked = [];
  const reply = (status, level) => {
    const r = new Array(90).fill(0);
    r[0] = status; r[6] = 0x07; r[7] = 0x80; r[9] = level;
    return [0x00, ...r];
  };
  const fake = {
    acquire: async (path) => path,
    sendFeatureReport: async (path) => {
      asked.push(path);
      if (answers[path][0] === 'nosend') throw new Error('could not send feature report to device');
    },
    getFeatureReport: async (path) => {
      const list = answers[path];
      const status = list.length > 1 ? list.shift() : list[0];
      return reply(status, 0xff);
    },
  };
  Module._load = function (request, parent, isMain) {
    if (request === '../session' && /razer\.js$/.test(parent.filename)) return fake;
    return load.call(this, request, parent, isMain);
  };
  delete require.cache[require.resolve('../src/main/hid/drivers/razer')];
  try {
    await fn(require('../src/main/hid/drivers/razer'), asked);
  } finally {
    Module._load = load;
    delete require.cache[require.resolve('../src/main/hid/drivers/razer')];
  }
}

const viper = (id) => ({ id, vendorId: 0x1532, productId: 0x00e6, channels: [
  { path: 'kbd', usagePage: 0x01, usage: 0x06, interface: 0 },
  { path: 'mouse', usagePage: 0x01, usage: 0x02, interface: 0 },
] });

test('Razer: a "not handled yet" (0x00) reply is waited out; the mouse collection is asked first', async () => {
  await withRazer({ kbd: ['nosend'], mouse: [0x00, 0x00, 0x02] }, async (razer, asked) => {
    const reading = await razer.readBattery(viper('a'));
    assert.equal(reading.capacity, 100);
    assert.equal(asked[0], 'mouse');
  });
});

test('Razer: the error of the channel that answered wins over one that took no feature report (#340 #359 #361)', async () => {
  const dev = { ...viper('b'), channels: [
    { path: 'mouse', usagePage: 0x01, usage: 0x02, interface: 0 },
    { path: 'kbd', usagePage: 0x01, usage: 0x06, interface: 1 },
  ] };
  await withRazer({ mouse: [0x05], kbd: ['nosend'] }, async (razer) => {
    await assert.rejects(razer.readBattery(dev), /^Error: device does not support the battery request \(status 05\)$/);
  });
});

test('Razer Mouse Dock Pro 1532:00a4 (#336) is read with transaction id 0x1F', () => {
  const devices = require('../src/main/hid/drivers/razer-devices');
  assert.deepEqual(devices.find(([pid]) => pid === 0x00a4), [0x00a4, 0x1f, 'mouse dock pro']);
});

// zowie.js with a fake session: `frames` are what the reply collection gives after the request.
async function withZowie(frames, fn) {
  const Module = require('node:module');
  const load = Module._load;
  const written = [];
  const queue = [...frames];
  const fake = {
    acquire: async (path) => path,
    readQueued: async () => [],
    write: async (path, dev, bytes) => { written.push([path, bytes]); },
    read: async () => (queue.length ? queue.shift() : []),
  };
  Module._load = function (request, parent, isMain) {
    if (request === '../session' && /zowie\.js$/.test(parent.filename)) return fake;
    return load.call(this, request, parent, isMain);
  };
  delete require.cache[require.resolve('../src/main/hid/drivers/zowie')];
  try {
    await fn(require('../src/main/hid/drivers/zowie'), written);
  } finally {
    Module._load = load;
    delete require.cache[require.resolve('../src/main/hid/drivers/zowie')];
  }
}

const zowieReceiver = { vendorId: 0x04a5, productId: 0x800a, channels: [
  { path: 'cmd', usagePage: 0xff03, usage: 1 }, { path: 'rep', usagePage: 0xff04, usage: 1 }, { path: 'm', usagePage: 1, usage: 2 }] };
const zowieReply = (hi, lo) => [0x09, hi, lo, 0x00, 0xc8, ...new Array(11).fill(0)];

test('ZOWIE DW receiver 04a5:800a (#339): 08 B4 15 on FF03, voltage reply on FF04', async () => {
  assert.equal(detectDriver(zowieReceiver).id, 'zowie');
  assert.notEqual((detectDriver({ ...zowieReceiver, productId: 0x8005 }) || {}).id, 'zowie', 'the EC-CW receiver speaks something else');
  // 0x0186 = 390 -> 3.90 V, just over the 50 % LED threshold
  await withZowie([[0x01, 0x02], zowieReply(0x01, 0x86)], async (zowie, written) => {
    const reading = await zowie.readBattery(zowieReceiver);
    assert.deepEqual(reading, { capacity: 52, charging: false });
    assert.equal(written[0][0], 'cmd');
    assert.equal(written[0][1].length, 16);
    assert.deepEqual(written[0][1].slice(0, 3), [0x08, 0xb4, 0x15]);
  });
});

test('ZOWIE: 0 V is "mouse is off", 4.25 V or more is charging, no reply is "not answering", cable charges', async () => {
  await withZowie([zowieReply(0, 0)], async (zowie) => {
    await assert.rejects(zowie.readBattery(zowieReceiver), /^Error: mouse is off$/);
  });
  await withZowie([zowieReply(0x01, 0xb7)], async (zowie) => { // 4.39 V on the dock
    assert.deepEqual(await zowie.readBattery(zowieReceiver), { capacity: 100, charging: true });
  });
  await withZowie([], async (zowie) => {
    await assert.rejects(zowie.readBattery(zowieReceiver), /^Error: mouse is not answering$/);
  });
  await withZowie([zowieReply(0x01, 0x7e)], async (zowie) => { // 3.82 V on the EC-DW's cable
    assert.deepEqual(await zowie.readBattery({ ...zowieReceiver, productId: 0x800d }), { capacity: 37, charging: true });
  });
  await withZowie([], async (zowie) => {
    assert.equal(zowie.millivoltsOf([0x09, 0xe6, 0x00, 0x00, 0xc8]), null, 'the E6 frame is not a battery reply');
    assert.equal(zowie.percentOf(3400), 0);
    assert.equal(zowie.percentOf(3760), 25);
  });
});

test('ZOWIE cable and receiver are one mouse', () => {
  const cable = require('../src/main/hid/cable');
  const rx = cable.familyOf({ vendorId: 0x04a5, productId: 0x800a }, 'zowie');
  const wire = cable.familyOf({ vendorId: 0x04a5, productId: 0x800d }, 'zowie');
  assert.equal(rx.key, wire.key);
  assert.equal(wire.cable, true);
  assert.equal(rx.cable, false);
});

test('AJAZZ AJ159 NearLink 7768:6426 (#345): class 05 info read on FFB2, level at byte 13, pushes accepted', () => {
  const dev = { vendorId: 0x7768, productId: 0x6426, channels: [{ path: 'a', usagePage: 0xffb2, usage: 1 }] };
  const e = find(dev);
  assert.equal(e.name, 'AJAZZ AJ159 NearLink');
  assert.equal(detectDriver(dev).id, 'tabled');
  assert.deepEqual(e.steps[0].request.slice(0, 6), [0x06, 0x05, 0x01, 0x00, 0x00, 0x00]);
  const info = [0x06, 0x05, 0x24, 0x00, 0x00, 0x01, 0x00, 0x26, 0x6d, 0, 0, 0, 0, 77, ...new Array(50).fill(0)];
  assert.deepEqual(e.steps[0].parse(info), { capacity: 77 });
  const asleep = info.slice(); asleep[7] = 0; asleep[8] = 0;
  assert.equal(e.steps[0].parse(asleep), null, 'an empty block is no answer, not 0 %');
  // the frame from #345's scan: 50 %, charge byte 0
  assert.deepEqual(e.steps[0].parse([0x06, 0xfa, 0x03, 0x00, 0x00, 0x03, 0x32, 0x00, 0x00]), { capacity: 50, charging: false });
  assert.equal(e.steps[0].parse([0x06, 0xfa, 0x02, 0x00, 0x00, 0x06, 0x00, 0x00]), null, 'the mode push');
  assert.equal(e.steps[0].parse([0x06, 0xfa, 0x03, 0x00, 0x00, 0x03, 0x32, 0x01]).charging, false, 'the dongle relays charge 1 unreliably');
  const wired = find({ ...dev, productId: 0x6d26 });
  assert.equal(wired.wired, true);
  assert.equal(wired.steps[0].parse([0x06, 0xfa, 0x03, 0x00, 0x00, 0x03, 0x32, 0x01]).charging, true);
});

test('EWEADN receiver 056d:c077 (#350): getPoorNum 1F on report 6, level and state after the header', () => {
  const dev = { vendorId: 0x056d, productId: 0xc077, channels: [
    { path: 'a', usagePage: 0xff87, usage: 0x20 }, { path: 'b', usagePage: 0xff88, usage: 0x21 }] };
  const e = find(dev);
  assert.equal(e.kind, 'keyboard');
  assert.equal(detectDriver(dev).id, 'tabled');
  assert.equal(e.steps[0].request.length, 33);
  assert.deepEqual(e.steps[0].request.slice(0, 8), [0x06, 0x1f, 0x00, 0x00, 0x19, 0x38, 0x00, 0x00]);
  const reply = (level, state) => [0x06, 0x1f, 0x00, 0x00, 0x19, 0, 0, 0, level, state, 0, ...new Array(22).fill(0)];
  assert.deepEqual(e.steps[0].parse(reply(64, 0)), { capacity: 64, charging: false });
  assert.deepEqual(e.steps[0].parse(reply(80, 1)), { capacity: 80, charging: true });
  assert.deepEqual(e.steps[0].parse(reply(0, 2)), { capacity: 100, charging: false });
  assert.equal(e.steps[0].parse(reply(0, 0)), null);
  assert.equal(e.steps[0].parse([0x06, 0x12, 0x00, 0x00, 0, 0, 0, 0, 50, 0, 0]), null, 'another command\'s reply');
});

test('Ardor Gaming Renegade 25a7:fa4a (#406): the receiver counts in tens, 07 = 70 %', () => {
  const kysona = require('../src/main/hid/drivers/kysona');
  const renegade = { vendorId: 0x25a7, productId: 0xfa4a };
  assert.equal(kysona.readsTenths(renegade), true);
  // #406's scan, as BatteryTray #18's owner captured it with Ardor's utility at 70 %.
  const frame = [0x09, 0x04, 0x00, 0x00, 0x00, 0x02, 0x07, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0x3f];
  assert.equal(kysona.parseFrame(frame, true).capacity, 70);
  const { detectDriver } = require('../src/main/hid/drivers');
  const d = { ...renegade, product: 'Compx 2.4G Wireless Receiver', channels: [{ usagePage: 0xff02, usage: 0x02 }, { usagePage: 0xff04, usage: 0x02 }, { usagePage: 0xff01 }] };
  assert.equal(detectDriver(d)?.id ?? detectDriver(d), 'kysona');
});

test('Razer Nari Essential 1532:051e (#412): the level Synapse shows (byte 14), millivolts as fallback', () => {
  const e = find({ vendorId: 0x1532, productId: 0x051e, product: 'Razer Hid Interface', channels: [{ usagePage: 0xff00, usage: 0x01 }] });
  assert.equal(e && e.name, 'Razer Nari Essential, Nari Ultimate');
  const parse = e.steps[0].parse;
  // Modzeleczek/RazerNariBatteryLevel's Synapse capture (64 bytes, zero-padded): 3552 mV, byte 14 = 30.
  const reply = [0xff, 0x0f, 0x05, 0xfe, 0x12, 0x04, 0x1f, 0x08, 0x05, 0x03, 0x05, 0x02, 0x0d, 0xe0, 0x1e].concat(new Array(49).fill(0));
  assert.deepEqual(parse(reply), { capacity: 30, charging: false, voltageMv: 3552 });
  const off = reply.slice(); off[12] = 0; off[13] = 0;
  assert.deepEqual(parse(off), { offline: true });
});

test('Rapoo MT760PRO NearLink 24ae:186a (#413): the pushed BB B0 frame from the owner\'s scan is 49 %', () => {
  const rapoo = require('../src/main/hid/drivers/rapoo');
  const { detectDriver } = require('../src/main/hid/drivers');
  const channels = [{ usagePage: 0xff00, usage: 0x02 }, { usagePage: 0xff00, usage: 0x0e }];
  assert.equal(detectDriver({ vendorId: 0x24ae, productId: 0x186a, product: 'Rapoo NearLink Mouse', channels }).id, 'rapoo');
  assert.deepEqual(rapoo.parseStatus([0xbb, 0xb0, 0x02, 0x00, 0x00, 0x01, 0x31, 0x01]), { capacity: 49 });
  assert.deepEqual(rapoo.parseStatus([0xbb, 0xb0, 0x01, 0x40, 0x06, 0x01, 0x58]), { capacity: 88 }); // MT760 1870, MyFinder
  assert.equal(rapoo.parseStatus([0xbb, 0xb0, 0x02, 0x00, 0x00, 0x00, 0x31, 0x01]), null); // byte 5 = 0: not a level
});

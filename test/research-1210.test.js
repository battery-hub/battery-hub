const test = require('node:test');
const assert = require('node:assert');
const table = require('../src/main/hid/drivers/table');
const { detectDriver } = require('../src/main/hid/drivers');
const hex = (s) => s.split(' ').map((x) => parseInt(x, 16));

test('BY Tech 8K receiver 372e:106c: AULA HUB packets, the 0x87 query and the FE 05 notice (#273)', () => {
  const b = require('../src/main/hid/drivers/bytech-8k');
  const dev = { vendorId: 0x372e, productId: 0x106c, product: '8K Wireless Receiver', channels: [{ usagePage: 0xff60, usage: 0x61, path: 'a' }, { usagePage: 0xff02, usage: 0x02, path: 'b' }] };
  assert.equal(detectDriver(dev).id, 'bytech-8k');
  const owner = hex('09 66 85 01 0e fe 05 27 00 00 00 00 00 00 00 00 00 00 00 24');
  assert.deepEqual(b.parseFrame(owner), { capacity: 39, charging: false });
  assert.deepEqual(b.parseFrame(hex('09 66 85 01 0e fe 05 61 10 00 00 00 00 00 00 00 00 00 00 6e')), { capacity: 97, charging: true });
  const bad = owner.slice(); bad[19] = 0x25;
  assert.equal(b.parseFrame(bad), null);
  assert.deepEqual(b.ackFor(owner).slice(0, 6), hex('09 66 85 01 00 ec'));
  const request = b.batteryRequest(1);
  assert.equal(request.length, 5);
  assert.deepEqual(request[0], hex('09 66 05 01 8e 09 87 00 00 01 00 00 00 00 00 00 00 00 00 8b'));
  assert.deepEqual(request[4], hex('09 66 85 05 88 00 00 00 00 00 00 00 6e e6 00 00 00 00 00 00'));
  // An answer to 0x87 in its first packet: 87 00 00 01 00 <length> <level> <flags>.
  const body = [0x66, 0x05, 0x01, 0x0e, 0x87, 0x00, 0x00, 0x01, 0x00, 0x02, 0x50, 0x10, 0, 0, 0, 0, 0, 0];
  const answer = [0x09, ...body, body.reduce((a, c) => a + c, 0) & 0xff];
  assert.deepEqual(b.parseFrame(answer), { capacity: 80, charging: true });
});

test('Logitech G733: G HUB curve per model (#402)', () => {
  const level = (pid, mv) => table.find({ vendorId: 0x046d, productId: pid, channels: [] }).steps[0].parse([0x11, 0xff, 0x08, 0x0a, mv >> 8, mv & 255, 1]);
  assert.equal(level(0x0afe, 3820).capacity, 83);
  assert.equal(level(0x0afe, 3802).capacity, 73);
  assert.equal(level(0x0afe, 3870).capacity, 100);
  assert.equal(level(0x0ab5, 3820).capacity, 50);
  assert.equal(level(0x0b1f, 3820).capacity, 55);
  assert.equal(level(0x0afe, 3400).offline, true);
  assert.equal(level(0x0a5c, 3820).capacity, 54); // the G633 keeps its curve
});

test('a receiver that gives no battery level is an expected answer, not a failed read (#447)', () => {
  const { isExpectedFailure } = require('../src/main/diagnostics');
  assert.equal(isExpectedFailure('mouse gives no battery level over this receiver', false), true);
});

test('Ninjutso receivers: report 6 on 0xFF01, 0xFF00 or 0xFF02, online check first (#379)', () => {
  const { channelsFor } = require('../src/main/hid/drivers/tabled');
  const channels = [[0xff01, 1], [0x0001, 6], [0xff02, 1], [0x0001, 2], [0x000c, 1], [0x0001, 0x80], [0xff00, 1]]
    .map(([usagePage, usage], i) => ({ path: `p${i}`, usagePage, usage }));
  const dev = { vendorId: 0x093a, productId: 0xeb02, product: 'Sora V3', channels };
  const entry = table.find(dev);
  assert.deepEqual(channelsFor(dev, entry).map((c) => c.usagePage), [0xff01, 0xff00, 0xff02]);
  assert.equal(entry.steps[0].request[1], 0x13);
  assert.deepEqual(entry.steps[2].parse([0x06, 0x11, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0]), { charging: true });
  assert.equal(table.find({ ...dev, productId: 0xe010 }).steps[0].request[1], 0x12); // the cable: no online check
});

test('Razer: an answer to another command is asked again, the way Synapse does (#411)', async () => {
  const Module = require('node:module');
  const load = Module._load;
  const replies = [];
  const make = (status, cls, cmd, level) => { const r = new Array(90).fill(0); r[0] = status; r[6] = cls; r[7] = cmd; r[9] = level; return [0, ...r]; };
  let sends = 0;
  const fake = {
    acquire: async (p) => p,
    sendFeatureReport: async () => { sends++; },
    getFeatureReport: async () => replies.shift() || make(0x02, 0x0f, 0x03, 0),
  };
  Module._load = function (request, parent, isMain) {
    if (request === '../session' && /razer\.js$/.test(parent.filename)) return fake;
    return load.call(this, request, parent, isMain);
  };
  delete require.cache[require.resolve('../src/main/hid/drivers/razer')];
  try {
    const razer = require('../src/main/hid/drivers/razer');
    replies.push(make(0x02, 0x0f, 0x03, 0), make(0x03, 0x07, 0x80, 0), make(0x02, 0x07, 0x80, 0xff));
    assert.equal((await razer.ask('p', 'p', 0xff, 0x80))[1], 0xff);
    assert.equal(sends, 3);
    await assert.rejects(razer.ask('p', 'p', 0xff, 0x80), /another app is using the device/);
    replies.push(make(0x08, 0x07, 0x80, 0));
    await assert.rejects(razer.ask('p', 'p', 0xff, 0x80), /status 08, another app \(Razer Synapse\) has control/);
  } finally {
    Module._load = load;
    delete require.cache[require.resolve('../src/main/hid/drivers/razer')];
  }
});

test('Razer devices with no product name get their name from the Razer list (#336 #259)', () => {
  const { fallbackName } = require('../src/main/hid/catalog');
  assert.equal(fallbackName({ vendorId: 0x1532, productId: 0x00a4 }), 'Razer Mouse Dock Pro');
  assert.equal(fallbackName({ vendorId: 0x1234, productId: 0x00a4 }), 'Unknown device');
});

test('BASIKE / RK receiver 258a:0150 is read by compx (#89); KRUX Drox AA frames (#332)', () => {
  assert.equal(detectDriver({ vendorId: 0x258a, productId: 0x0150, product: 'Gaming KB', channels: [{ usagePage: 0xff02, usage: 0x02, path: 'a' }] }).id, 'compx');
  const krux = table.find({ vendorId: 0x3299, productId: 0x2736, channels: [] });
  const [start, power, stop] = krux.steps;
  assert.deepEqual(power.request.slice(0, 6), [0x00, 0xaa, 0x30, 0x00, 0x00, 0x18]);
  const reply = (cmd, status, level) => [0xaa, cmd, 0, 0, 0x18, 0, 0, status, level, 0];
  assert.deepEqual(start.parse(reply(0x10, 0x55, 0)), {});
  assert.deepEqual(power.parse(reply(0x30, 0x55, 78)), { capacity: 78, charging: false });
  assert.equal(power.parse(reply(0x30, 0x0f, 78)), null);
  assert.equal(stop.noReply, true);
});

test('Misiom Alpha Pro through Misiom\'s driver is a Windows route and not confirmed yet (#421)', () => {
  assert.equal(require('../src/main/system-batteries').isSystemId('audio:39a5:3ff1'), true);
  assert.equal(require('../src/main/hid/unconfirmed').isUnconfirmed('audio:39a5:3ff1'), true);
  const src = require('node:fs').readFileSync(require('node:path').join(__dirname, '../src/main/batteries/SystemBatteries.cs'), 'utf8');
  assert.match(src, /MISIOM_IOCTL = 0x002214D3/);
});

test('Flydigi Charging Dock 2 Pro 37d7:6001: 5A A5 EF frames, docked flag and bars (#373)', () => {
  const c = require('../src/main/hid/drivers/controllers');
  const owner = hex('5a a5 ef 08 01 00 39 00 01 00 32 00 00');
  assert.equal(c.parseFlydigiDock(owner).offline, true); // the owner's scan: no controller on the dock
  assert.deepEqual(c.parseFlydigiDock(hex('5a a5 ef 08 01 00 39 01 04 00 32')), { capacity: 80, charging: false });
  assert.deepEqual(c.parseFlydigiDock(hex('00 5a a5 ef 08 01 00 39 01 06 00 32')), { charging: true });
  assert.equal(c.parseFlydigiDock(hex('5a a5 01 08 01 00 39 01 04')), null);
  assert.equal(detectDriver({ id: 'x', vendorId: 0x37d7, productId: 0x6001, product: 'CD2', channels: [{ usagePage: 0xffa0, usage: 1, path: 'a' }] }).id, 'controllers');
});

test('HECATE G3 Max (#453), ENDORFY Viro (#401), HUAWEI CD28-S (#319), MSI GM41 (#155)', () => {
  const g3 = table.find({ vendorId: 0x35bb, productId: 0xa22b, channels: [] });
  assert.equal(g3.family, 'HECATE G3 Max');
  assert.deepEqual(g3.steps[0].request, [0xd0, 0x35, 0xbb, 0x01, 0x00]);
  assert.deepEqual(g3.steps[0].parse(hex('d0 35 bb 04 00 01 5a 00')), { capacity: 90, charging: false });
  assert.equal(table.find({ vendorId: 0x35bb, productId: 0xa22a, channels: [] }).wired, true);

  const viro = table.find({ vendorId: 0x3738, productId: 0x00ee, channels: [] });
  assert.deepEqual(viro.steps[0].request.slice(0, 4), [0x55, 0x65, 0x01, 0x00]);
  assert.deepEqual(viro.steps[0].parse(hex('55 65 4b 02')), { capacity: 75, charging: false });
  assert.deepEqual(viro.steps[0].parse(hex('55 65 32 03')), { capacity: 50, charging: true });

  const cd28 = table.find({ vendorId: 0x12d1, productId: 0x10db, channels: [] }).steps[0];
  assert.deepEqual(cd28.request.slice(0, 6), [0x05, 0x20, 0x00, 0x1a, 0x06, 0x00]);
  assert.equal(cd28.parse(hex('05 00 00 aa 00 00 00 00 ff 00')), null); // the owner's frames
  assert.equal(cd28.parse(hex('05 20 00 07 0f 00 00 00 10 01')), null);
  assert.deepEqual(cd28.parse(hex('05 20 00 1a 06 00 00 00 28 00')), { capacity: 40, charging: false });
  assert.deepEqual(cd28.parse(hex('05 22 00 1a 06 00 00 00 64 02')), { capacity: 100, charging: true });

  const gm41 = require('../src/main/hid/drivers/msi-gm41');
  assert.equal(detectDriver({ vendorId: 0x0db0, productId: 0x0d4c, product: 'GM41', channels: [{ usagePage: 0xff10, usage: 0x06, path: 'a' }] }).id, 'msi-gm41');
  assert.deepEqual(gm41.parseFrame(hex('a0 85 07 00'), 0x0d4c), { capacity: 73, charging: false });
  assert.deepEqual(gm41.parseFrame(hex('a0 d7 07 01'), 0x0d4c), { capacity: 100, charging: true });
  assert.deepEqual(gm41.parseFrame(hex('a0 00 06 00'), 0x0d4b), { capacity: 1, charging: true });
  assert.equal(gm41.parseFrame(hex('f5 00 06 00'), 0x0d4c), null);
});

test('Apple and Misiom readers: the decoding lives in the C# helpers (#452 #286 #451)', () => {
  const fs = require('node:fs');
  const path = require('node:path');
  const ble = fs.readFileSync(path.join(__dirname, '../src/main/batteries/BleBatteries.cs'), 'utf8');
  assert.match(ble, /_VID&0001004C_PID&/);
  assert.match(ble, /0x201F/);
  const sys = fs.readFileSync(path.join(__dirname, '../src/main/batteries/SystemBatteries.cs'), 'utf8');
  assert.match(sys, /"3206", "7015", "Misiom Scorpio"/);
  assert.equal(require('../src/main/hid/unconfirmed').isUnconfirmed('audio:3206:7015'), true);
});

test('XP-Pen over Bluetooth: XP-Pen\'s FFE0 service and its F2 frame (#329)', () => {
  const ble = require('node:fs').readFileSync(require('node:path').join(__dirname, '../src/main/batteries/BleBatteries.cs'), 'utf8');
  assert.match(ble, /0000ffe0-0000-1000-8000-00805f9b34fb/);
  assert.match(ble, /0x02, 0xB8, 0x04/);
});

test('Run check: a device list that timed out says so, not "reinstall" (#355)', async () => {
  const d = require('../src/main/diagnostics');
  const result = await d.checkDeviceReader(async () => { throw new Error('enumerate timed out'); });
  assert.match(JSON.stringify(result), /took too long to list your USB devices/);
  assert.doesNotMatch(JSON.stringify(result), /Reinstall/);
});

test('Akko 2.4G receiver 25a7:2420: FD mode check, then FB level (#456)', () => {
  const { find } = require('../src/main/hid/drivers/table');
  const entry = find({ vendorId: 0x25a7, productId: 0x2420, channels: [{ usagePage: 1, usage: 6 }] });
  assert.ok(entry && /Akko/.test(entry.name));
  const [mode, level] = entry.steps;
  assert.deepStrictEqual(mode.request.slice(0, 2), [0x00, 0xfd]);
  assert.deepStrictEqual(level.request.slice(0, 2), [0x00, 0xfb]);
  const frame = (bytes) => [0x00, ...bytes, ...new Array(64 - bytes.length).fill(0)];
  assert.deepStrictEqual(mode.parse(frame([0xaa, 0x55])), {});
  assert.strictEqual(mode.parse(frame([0x00, 0x00])), null);
  assert.deepStrictEqual(level.parse(frame([0x01, 57, 0x00, 0x01])), { capacity: 57, charging: false });
  assert.deepStrictEqual(level.parse([0x01, 57, 0x00, 0x01]), { capacity: 57, charging: false });
  assert.ok(level.parse(frame([0x01, 57, 0x01])).offline);
  assert.ok(level.parse(frame([0x00, 57, 0x00])).offline); // the receiver only keeps the last level
  assert.strictEqual(level.parse(frame([0x00, 0, 0x00])), null);
});

const test = require('node:test');
const assert = require('node:assert');
const { planSerialMoves } = require('../src/main/identity');

// ROG OMNI RECEIVER 0b05:1ace in decimal: 2821:6862.
const omni = (serial) => ({ id: `2821:6862:${serial}`, vendorId: 2821, productId: 6862, serialNumber: serial, channels: [] });

test('a card whose device came back under another serial moves to it (#424)', () => {
  const card = { id: '2821:6862:AAA', driverId: 'rog-omni' };
  const moves = planSerialMoves({ [card.id]: card }, [omni('BBB')]);
  assert.strictEqual(moves.length, 1);
  assert.strictEqual(moves[0].to.id, '2821:6862:BBB');
  // and an empty serial (Windows failed to read it) the same way
  assert.strictEqual(planSerialMoves({ [card.id]: card }, [omni('')]).length, 1);
});

test('no serial move when the card is connected, the device has a card, or it is ambiguous', () => {
  const card = { id: '2821:6862:AAA', driverId: 'rog-omni' };
  assert.deepStrictEqual(planSerialMoves({ [card.id]: card }, [omni('AAA')]), []);
  const other = { id: '2821:6862:BBB', driverId: 'rog-omni' };
  assert.deepStrictEqual(planSerialMoves({ [card.id]: card, [other.id]: other }, [omni('BBB')]), []);
  assert.deepStrictEqual(planSerialMoves({ [card.id]: card }, [omni('BBB'), omni('CCC')]), []);
  const missing2 = { id: '2821:6862:CCC', driverId: 'rog-omni' };
  assert.deepStrictEqual(planSerialMoves({ [card.id]: card, [missing2.id]: missing2 }, [omni('BBB')]), []);
  assert.deepStrictEqual(planSerialMoves({ [card.id]: { ...card, hidden: true } }, [omni('BBB')]), []);
});

test('devices told apart by a Bluetooth address or a receiver slot never move by serial', () => {
  const pad = { id: '1356:2508:aabbccddeeff', driverId: 'playstation' };
  const live = { id: '1356:2508:112233445566', vendorId: 1356, productId: 2508, serialNumber: '112233445566', channels: [] };
  assert.deepStrictEqual(planSerialMoves({ [pad.id]: pad }, [live]), []);
  const child = { id: '1133:50475:XYZ:4099', driverId: 'hidpp' };
  assert.deepStrictEqual(planSerialMoves({ [child.id]: child }, [{ id: '1133:50475:QQQ:4099', vendorId: 1133, productId: 50475, receiver: { slot: 1 }, channels: [] }]), []);
});

test('Rapoo VT9 PRO 4K receiver 24ae:1205 is read from its BB B0 frame, listening only (#466)', () => {
  const rapoo = require('../src/main/hid/drivers/rapoo');
  const { detectDriver } = require('../src/main/hid/drivers');
  const d = { vendorId: 0x24ae, productId: 0x1205, product: 'Rapoo Gaming Device', channels: [{ usagePage: 0xff00, usage: 0x0e, path: 'a' }, { usagePage: 0xff00, usage: 0x02, path: 'b' }] };
  assert.strictEqual(detectDriver(d).id, 'rapoo');
  assert.deepStrictEqual(rapoo.parseStatus([0xbb, 0xb0, 0x51, 0x00, 0x19, 0x01, 0x63]), { capacity: 99 });
  assert.strictEqual(rapoo.parseStatus([0xbc, 0x51, 0x06, 0x00, 0x19, 0x00, 0x7f, 0x00, 0x84, 0x01]), null);
  assert.ok(require('../src/main/hid/unconfirmed').IDS.has ? require('../src/main/hid/unconfirmed').IDS.has('24ae:1205') : require('../src/main/hid/unconfirmed').IDS.includes('24ae:1205'));
});

const hx = (s) => s.split(' ').map((x) => parseInt(x, 16));
const fill = (bytes) => [...bytes, ...new Array(64 - bytes.length).fill(0)];

test('ROG Cetra Open Wireless 0b05:1cac: Gear Link CC 12 12 earbuds, CC 12 11 charging (#479)', () => {
  const { find } = require('../src/main/hid/drivers/table');
  const entry = find({ vendorId: 0x0b05, productId: 0x1cac, channels: [{ usagePage: 0xff00, usage: 1 }] });
  assert.ok(entry && /Cetra Open/.test(entry.name));
  const [level, charging] = entry.steps;
  assert.deepStrictEqual(level.request.slice(0, 5), hx('cc 12 12 00 00'));
  assert.deepStrictEqual(level.parse(fill(hx('cc 12 12 00 00 5f 60 50'))), { capacity: 95 });
  assert.deepStrictEqual(level.parse(fill(hx('cc 12 12 00 00 ff 40 50'))), { capacity: 64 }); // one bud in the case
  assert.ok(level.parse(fill(hx('cc 12 12 00 00 ff ff 50'))).offline);
  assert.ok(level.parse(fill(hx('cc ff aa 12 12'))).offline);
  assert.strictEqual(level.parse(fill(hx('cc 22 12 00 00 5f 60 50'))), null); // an event, not the answer
  assert.deepStrictEqual(charging.parse(fill(hx('cc 12 11 00 00 03 00'))), { charging: true });
  assert.deepStrictEqual(charging.parse(fill(hx('cc 12 11 00 00 00 01'))), { charging: false });
  assert.ok(require('../src/main/hid/unconfirmed').IDS.has('0b05:1cac'));
});

test('Logitech G522 046d:0b18: battery feature looked up through the bridge, then read (#436)', () => {
  const { find } = require('../src/main/hid/drivers/table');
  const entry = find({ vendorId: 0x046d, productId: 0x0b18, channels: [{ usagePage: 0xffa0, usage: 1, interface: 3 }] });
  assert.ok(entry && /G522/.test(entry.name));
  const [lookup, battery] = entry.steps;
  assert.deepStrictEqual(lookup.request.slice(0, 13), hx('50 23 0a 00 03 1a 00 05 00 00 0a 01 04'));
  assert.strictEqual(lookup.parse(fill(hx('50 23 03 00 03 1a'))), null); // the bridge's acknowledgement
  assert.strictEqual(lookup.parse(fill(hx('50 23 0b 00 03 10 00 06 00 00 0f 05 00 03'))), null); // G HUB's
  const reading = { charging: null, ...lookup.parse(fill(hx('50 23 0b 00 03 10 00 06 00 00 0a 06 00 00'))) };
  assert.strictEqual(reading._battery, 6);
  assert.deepStrictEqual(battery.request(reading).slice(0, 11), hx('50 23 08 00 03 1a 00 03 00 06 0a'));
  assert.strictEqual(battery.request({ charging: null }), null);
  assert.deepStrictEqual(battery.parse(fill(hx('50 23 0b 00 03 10 00 06 00 06 0a 2f 32 00')), 0x0b18, reading), { capacity: 47, charging: false });
  assert.deepStrictEqual(battery.parse(fill(hx('50 23 0b 00 03 10 00 06 00 06 0a 46 46 01')), 0x0b18, reading), { capacity: 70, charging: true });
  assert.strictEqual(battery.parse(fill(hx('50 23 0b 00 03 10 00 06 00 05 0a 46 46 01')), 0x0b18, reading), null);
  assert.ok(!require('../src/main/hid/unconfirmed').IDS.has('046d:0b18')); // confirmed by its owner (#436)
});

test('Glorious Series One PRO, Model O/D PRO Wireless go to the CORE MouseV2Pro read (#472)', () => {
  const { detectDriver } = require('../src/main/hid/drivers');
  const ch = [{ usagePage: 0xffff, usage: 0, interface: 2, path: 'a' }, { usagePage: 0xffa0, usage: 1, interface: 1, path: 'b' }];
  for (const pid of [0x2031, 0x2018, 0x2027, 0x2015, 0x2029, 0x2017]) {
    assert.strictEqual(detectDriver({ vendorId: 0x258a, productId: pid, product: 'Glorious', channels: ch })?.id, 'sinowealth', pid.toString(16));
  }
  assert.ok(require('../src/main/hid/unconfirmed').IDS.has('258a:2031'));
});

test('BEITONG BTP-KP70A dongle 20bc:5130: iControl 02 15 base info, the owner\'s 84 % (#458)', () => {
  const { find } = require('../src/main/hid/drivers/table');
  const entry = find({ vendorId: 0x20bc, productId: 0x5130, channels: [{ usagePage: 0x00ff, usage: 3 }] });
  assert.ok(entry && /KP70A/.test(entry.name));
  const [step] = entry.steps;
  assert.deepStrictEqual(step.request.slice(0, 3), [0x02, 0x15, 0x00]);
  assert.deepStrictEqual(step.parse(fill(hx('02 15 54 00 50 01 01 f0 0f 00 00 f2 ab e7'))), { capacity: 84, charging: false });
  assert.deepStrictEqual(step.parse(fill(hx('02 15 32 00 01'))), { capacity: 50, charging: true });
  assert.strictEqual(step.parse(fill(hx('02 21 00 12 02 45 58 e7'))), null);
  assert.ok(require('../src/main/hid/unconfirmed').IDS.has('20bc:5130'));
});

test('INZONE H9/H7 serial: a level outside the protocol is "not answering", not a crash (#461)', async () => {
  const driver = require('../src/main/hid/drivers/inzone-serial');
  assert.strictEqual(driver.toReading({ status: 1, level: 0xc9 }), null);
  assert.deepStrictEqual(driver.toReading({ status: 1, level: 0xc8 }), { capacity: 100, charging: true });
  assert.deepStrictEqual(driver.toReading({ status: 0, level: 0xff }), { off: true });
});

test('Pulsar mice: the level comes from the voltage, as Pulsar\'s own configurator works it out (#467)', () => {
  const k = require('../src/main/hid/drivers/kysona');
  assert.strictEqual(k.pulsarLevel(3800, false), 40);
  assert.strictEqual(k.pulsarLevel(4000, false), 75);
  assert.strictEqual(k.pulsarLevel(4110, false), 100);
  assert.strictEqual(k.pulsarLevel(4200, true), 99);
  assert.strictEqual(k.pulsarLevel(3050, false), 1); // 0 is nudged to 1, as in Pulsar's code
  assert.strictEqual(k.pulsarLevel(2900, false), null); // below the table: the mouse's own byte stays
  assert.strictEqual(k.pulsarLevel(0, false), null);
});

test('scan lines show a long frame up to its last data byte within 64 (#495)', () => {
  const { frameLine } = require('../src/main/diagnostics');
  const bytes = new Array(64).fill(0); bytes[0] = 0x12; bytes[35] = 0x01; bytes[36] = 0x1e;
  const line = frameLine({ usagePage: 0xfff0, usage: 0x40, reportKind: 'input', reportId: 18, count: 5, bytes });
  assert.match(line, /: 12(00){34}011e\.\.\.$/);
  const short = new Array(64).fill(0); short[0] = 0x04;
  assert.match(frameLine({ usagePage: 0xffa0, usage: 1, reportKind: 'input', reportId: 4, count: 1, bytes: short }), /: 04(00){31}\.\.\.$/);
});

test('GameSir Cyclone 2: GameSir Connect\'s report 0x12, byte 36 level, byte 35 charging (#495)', () => {
  const c = require('../src/main/hid/drivers/controllers');
  const { detectDriver } = require('../src/main/hid/drivers');
  assert.strictEqual(detectDriver({ vendorId: 0x3537, productId: 0x0575, product: 'GameSir-Cyclone 2', channels: [{ usagePage: 0xfff0, usage: 0x40, path: 'a' }] }).id, 'controllers');
  const f = new Array(64).fill(0); f[0] = 0x12; f[36] = 30;
  assert.deepStrictEqual(c.parseGameSirC2(f), { capacity: 30, charging: false });
  f[35] = 1; assert.deepStrictEqual(c.parseGameSirC2(f), { capacity: 30, charging: true });
  f[36] = 0; assert.strictEqual(c.parseGameSirC2(f), null);
  assert.ok(require('../src/main/hid/unconfirmed').IDS.has('3537:0575'));
});

test('GameSir G7 Pro 8K: one 0F F2 00 heartbeat write, report 0x12 byte 36 level, byte 35 bit 0 charging (#512)', async () => {
  const c = require('../src/main/hid/drivers/controllers');
  const { detectDriver } = require('../src/main/hid/drivers');
  const session = require('../src/main/hid/session');
  const ch = [{ usagePage: 0xfff0, usage: 0x40, path: 'g7' }];
  const g7 = { vendorId: 0x3537, productId: 0x10c6, product: 'GameSir-G7 Pro 8K', channels: ch };
  assert.strictEqual(detectDriver(g7).id, 'controllers');
  // 0575 is a Cyclone 2 only when it says so (an idle G7 receiver uses the same id)
  assert.strictEqual(c.matches({ vendorId: 0x3537, productId: 0x0575, product: 'GameSir Receiver', channels: ch }), false);
  const f = new Array(64).fill(0); f[0] = 0x12; f[35] = 0x03; f[36] = 66;
  assert.deepStrictEqual(c.parseGameSirG7(f), { capacity: 66, charging: true });
  f[35] = 0x02; assert.deepStrictEqual(c.parseGameSirG7(f), { capacity: 66, charging: false });
  const writes = []; const saved = { ...session };
  Object.assign(session, { acquire: async () => ({}), readQueued: async () => [], write: async (_p, _d, b) => { writes.push(b); }, read: async () => f });
  try { assert.deepStrictEqual(await c.readBattery(g7), { capacity: 66, charging: false }); } finally { Object.assign(session, saved); }
  assert.deepStrictEqual(writes, [[0x0f, 0xf2, 0x00]]);
  f[36] = 0; assert.strictEqual(c.parseGameSirG7(f), null);
  for (const id of ['1033', '1035', '10c5', '10c6', '10b8']) assert.ok(require('../src/main/hid/unconfirmed').IDS.has('3537:' + id));
});

test('HS6209 receivers (FFB5): command 01 gives the percent at byte 3, the link flag tells off', () => {
  const h = require('../src/main/hid/drivers/hs6209');
  const { detectDriver } = require('../src/main/hid/drivers');
  const ffb5 = [{ usagePage: 0xffb5, usage: 0x01, path: 'p' }, { usagePage: 0x01, usage: 0x02, path: 'm' }];
  for (const [v, p] of [[0x1ea7, 0x0064], [0x1ea7, 0x0066], [0x1ea7, 0x0169], [0x32c2, 0x0012], [0x32c2, 0x0018], [0x32c2, 0x0066], [0x145f, 0x0326], [0x2b89, 0x0043]]) {
    assert.strictEqual(detectDriver({ vendorId: v, productId: p, channels: ffb5 }).id, 'hs6209', `${v.toString(16)}:${p.toString(16)}`);
  }
  assert.strictEqual(h.matches({ vendorId: 0x1ea7, productId: 0x0064, channels: [{ usagePage: 0x01, usage: 0x02 }] }), false);
  assert.deepStrictEqual(h.parseFrame([0xb5, 0x01, 0x01, 56, 27, 2, 14, 40]), { capacity: 56 }); // PopGo sample; nothing in it says charging
  assert.strictEqual(h.parseFrame([0xb5, 0x01, 0x01, 0, 0, 0, 0, 0]), null);
  assert.deepStrictEqual(h.parseFrame([0xb5, 0x67, 0x8e, 0x38, 0x89, 0xff, 0x09, 0x40]), { link: 0x40 });
  assert.ok(require('../src/main/hid/unconfirmed').IDS.has('145f:0326'));
});

test('12-13 waiting issues: PRO X 2 lookup, ONIONITE, Maono, 1919, Yealink, Darmoshark, MAD G, ATK 8K, Rapoo 187b, K63', () => {
  const table = require('../src/main/hid/drivers/table');
  const { detectDriver } = require('../src/main/hid/drivers');
  const fr = (bytes, n = 64) => bytes.concat(new Array(n - bytes.length).fill(0));
  // PRO X 2 (#256): battery feature index from Root.getFeature, then the battery at it
  const x2 = table.find({ vendorId: 0x046d, productId: 0x0af7 });
  assert.deepStrictEqual(x2.steps[0].parse(fr([0x51, 0x0a, 0x00, 0x03, 0x10, 0, 0, 0, 0x00, 0x0a, 0x06])), { _battery: 6 });
  assert.strictEqual(x2.steps[0].parse(fr([0x51, 0x05, 0x00, 0x03, 0x00, 0x00, 0x00])).offline, true);
  assert.deepStrictEqual(x2.steps[1].request({ _battery: 6 }).slice(0, 10), [0x51, 0x08, 0x00, 0x03, 0x1a, 0x00, 0x03, 0x00, 0x06, 0x0a]);
  assert.deepStrictEqual(x2.steps[1].parse(fr([0x51, 0x0b, 0x00, 0x03, 0x10, 0, 0, 0, 0x06, 0x0a, 81, 0, 0x01]), 0x0af7, { _battery: 6 }), { capacity: 81, charging: true });
  // ONIONITE 87 (#484): report 0 answer, level at byte 8; Red Square's report-7 framing still works
  const onion = table.find({ vendorId: 0x342d, productId: 0xe411, product: 'ONIONITE87_2.4G' });
  assert.deepStrictEqual(onion.steps[0].parse(fr([0x05, 0xa1, 0x01, 0x0a, 0x07, 0x8b, 0x0a, 0x05, 100], 32)), { capacity: 100 });
  assert.deepStrictEqual(onion.steps[0].parse(fr([0x07, 0x05, 0xa1, 0x01, 0x0a, 0x07, 0x8b, 0x0a, 0x05, 64], 33)), { capacity: 64 });
  assert.strictEqual(table.find({ vendorId: 0x342d, productId: 0xe411, product: 'RSQ_20055' }).name, 'Red Square Alumix TKL');
  // Maono PD100W (#408)
  const maono = table.find({ vendorId: 0x352f, productId: 0x0414 }).steps[0];
  assert.deepStrictEqual(maono.request.slice(0, 9), [0xc4, 0x09, 0x00, 0x00, 0x04, 0x42, 0x00, 0xed, 0xfe]);
  assert.deepStrictEqual(maono.parse(fr([0xc4, 0x0d, 0x00, 0x00, 0x04, 0x42, 0x00, 57, 0x00, 0x00, 0x00])), { capacity: 57 });
  assert.strictEqual(maono.parse(fr([0xc4, 0x0d, 0x00, 0x00, 0x04, 0x42, 0x00, 0, 0x00])).offline, true);
  // 1919:1919 (#277)
  const r1919 = table.find({ vendorId: 0x1919, productId: 0x1919 });
  assert.strictEqual(r1919.steps[0].parse([0x05, 0x80, 0x00, 0, 0, 0, 0, 0]).offline, true);
  assert.deepStrictEqual(r1919.steps[1].parse([0x05, 0x90, 0x11, 77, 0, 0, 0, 0]).capacity, 77);
  // Yealink BT51 (#459): channel-7 notification 0x000A
  const yl = table.find({ vendorId: 0x6993, productId: 0xb204 }).steps[0];
  assert.deepStrictEqual(yl.request.slice(0, 13), [0xc8, 0x13, 0x10, 0x00, 0x31, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02]);
  assert.deepStrictEqual(yl.parse(fr([0xc8, 0x3b, 0x14, 0x00, 0x0a, 0x00, 0x10, 0x00, 0x02, 0x01, 0, 0, 0, 0x46, 0x00])), { capacity: 70, charging: false });
  assert.strictEqual(yl.parse(fr([0xc8, 0x13, 0x10, 0x00, 0x31, 0x02])), null); // the ack on channel 2
  // Darmoshark M5 Pro (#483), MAD G dongle (#492), G PRO 2 receiver (#489)
  assert.strictEqual(table.find({ vendorId: 0x1915, productId: 0x0725 }).name, 'Darmoshark receiver');
  assert.strictEqual(detectDriver({ vendorId: 0x373b, productId: 0x100f, channels: [{ usagePage: 0xff10, usage: 0x01, path: 'a' }] }).id, 'atkHoltek');
  assert.ok(require('../src/main/hid/drivers/lightspeed').SINGLE_RECEIVER_PIDS.includes(0xc543));
  // ATK A87 Ultra 2.4G (#341): BY Tech keyboard SDK, before kysona takes 373b
  assert.strictEqual(detectDriver({ vendorId: 0x373b, productId: 0x1242, channels: [{ usagePage: 0xff60, usage: 0x61, path: 'k' }, { usagePage: 0xff02, usage: 0x02, path: 'a' }, { usagePage: 0xff04, usage: 0x02, path: 'b' }] }).id, 'bytech-8k');
  // Rapoo 187b (#404): heard on ff00:000e
  assert.strictEqual(detectDriver({ vendorId: 0x24ae, productId: 0x187b, channels: [{ usagePage: 0xff00, usage: 0x0e, path: 'c' }, { usagePage: 0xffef, path: 'u' }] }).id, 'rapoo');
  const ids = require('../src/main/hid/unconfirmed').IDS;
  for (const id of ['352f:0414', '1919:1919', '6993:b204', '1915:0725', '373b:1242', '24ae:187b', '342d:e411']) assert.ok(ids.has(id), id);
});

test('Keychron Link mouse bridge (#72), Link-KM (#342) and the PMO 2.4G receiver (#342)', () => {
  const table = require('../src/main/hid/drivers/table');
  const link = table.find({ vendorId: 0x3434, productId: 0xd030 }).steps[0];
  assert.strictEqual(link.via, 'feature');
  assert.deepStrictEqual(link.request.slice(0, 2), [0x51, 0x06]);
  const f = new Array(21).fill(0); f[0] = 0x51; f[1] = 0x06; f[11] = 63; f[12] = 1;
  assert.deepStrictEqual(link.parse(f), { capacity: 63, charging: true });
  f[11] = 0; assert.strictEqual(link.parse(f), null);
  assert.strictEqual(table.find({ vendorId: 0x362d, productId: 0xd107 }).name, 'Keychron Link-KM');
  const pmo = table.find({ vendorId: 0x36b0, productId: 0x3002 });
  const r = new Array(32).fill(0); r[0] = 0xaa; r[1] = 0x30; r[7] = 0x55; r[8] = 36; r[9] = 1;
  assert.deepStrictEqual(pmo.steps[1].parse(r), { capacity: 36, charging: true });
  assert.strictEqual(table.find({ vendorId: 0x3299, productId: 0x2736 }).steps, pmo.steps);
});

test('Redragon King Pro 4K receivers use the voltage table, other 3554 ids keep the mouse\'s byte (#432)', () => {
  const k = require('../src/main/hid/drivers/kysona');
  const { detectDriver } = require('../src/main/hid/drivers');
  assert.ok(k.usesVoltage({ vendorId: 0x3554, productId: 0xf54f }));
  assert.ok(k.usesVoltage({ vendorId: 0x3710, productId: 0x5406 }));
  assert.ok(!k.usesVoltage({ vendorId: 0x3554, productId: 0xf58c }));
  assert.strictEqual(detectDriver({ vendorId: 0x3554, productId: 0xf54f, channels: [{ usagePage: 0xff02, usage: 0x02, path: 'a' }, { usagePage: 0xff04, usage: 0x02, path: 'b' }] }).id, 'kysona');
});

test('Razer Mouse Dock Pro: the docked mouse\'s model from command 00/BF (#336)', () => {
  const r = require('../src/main/hid/drivers/razer');
  const req = r.buildRequest(0x1f, 0xbf, 0x00, 0x1f);
  assert.deepStrictEqual([req[1], req[5], req[6], req[7]], [0x1f, 0x1f, 0x00, 0xbf]);
  let x = 0; for (let i = 2; i < 88; i++) x ^= req[i];
  assert.strictEqual(req[88], x);
  assert.strictEqual(r.dockedModel([0x02, 0x01, 0x00, 0xab, 0x00, 0xff, 0xff]), 'Basilisk V3 Pro'); // the owner's answer
  assert.strictEqual(r.dockedModel([0x02, 0x01, 0xff, 0xff]), null);
  assert.strictEqual(r.dockedModel([0x02, 0x01, 0x00, 0x00]), null);
  const reply = new Array(90).fill(0); reply[0] = 0x02; reply[6] = 0x00; reply[7] = 0xbf; reply[10] = 0x00; reply[11] = 0xab;
  assert.deepStrictEqual(r.parseReply(reply, 0xbf, 0x00).slice(0, 4), [0, 0, 0, 0xab]);
  assert.strictEqual(r.parseReply(reply, 0xbf), null); // the battery class doesn't take it
  // the battery request is unchanged
  assert.deepStrictEqual(r.buildRequest(0x1f, 0x80).slice(5, 8), [0x02, 0x07, 0x80]);
});

test('MelGeek MG-Dongle: Hive\'s 10 60, level at byte 10 after the header (#441)', () => {
  const step = require('../src/main/hid/drivers/table').find({ vendorId: 0x0416, productId: 0xe324 }).steps[0];
  assert.deepStrictEqual(step.request, [0x00, 0x10, 0x60]);
  assert.strictEqual(step.reportIds[0], 0xf0);
  const fr = (b) => b.concat(new Array(64 - b.length).fill(0));
  // report id F0, short form: 2.4G, 97 %, 3.8 V
  assert.deepStrictEqual(step.parse(fr([0xf0, 0x10, 0x60, 0x0e, 0, 0, 0, 0, 0, 0, 0x09, 0x61, 0x26])), { capacity: 97, charging: false });
  // pushed F0 B0, long form with current above 0
  const push = fr([0x06, 0xf0, 0xb0, 0x18, 0, 0, 0, 0, 0, 0, 0x09, 50, 0, 0x7c, 0x01, 25, 0x0c, 0x00]);
  assert.deepStrictEqual(step.parse(push), { capacity: 50, charging: true });
  assert.strictEqual(step.parse(fr([0xf0, 0x10, 0x60, 0x0e, 0, 0, 0, 0, 0, 0, 0x09, 0xc8])), null); // over 100
  assert.strictEqual(step.parse(fr([0xf0, 0x10, 0x61])), null);
});

test('Genesis Zircon 660 Pro: Genesis software 05 24 FA 48, voltage in 10 % steps (#485)', () => {
  const table = require('../src/main/hid/drivers/table');
  const e = table.find({ vendorId: 0x331a, productId: 0x502e, channels: [] });
  const step = e.steps[0];
  assert.strictEqual(step.request.length, 33);
  assert.deepStrictEqual(step.request.slice(0, 4), [0x05, 0x24, 0xfa, 0x48]);
  // raw 1000 -> 4125 mV -> 90 %
  assert.deepStrictEqual(step.parse([0x05, 0x24, 0xfa, 0x48, 0xe8, 0x03, 0x00]), { capacity: 90, charging: false });
  assert.deepStrictEqual(step.parse([0x05, 0x24, 0xfa, 0x48, 0xe8, 0x03, 0x01]), { capacity: 90, charging: true });
  assert.deepStrictEqual(step.parse([0x05, 0x24, 0xfa, 0x48, 0x00, 0x00, 0x00]), { offline: true });
  assert.strictEqual(step.parse([0x05, 0x24, 0xfa, 0x49, 0xe8, 0x03, 0x00]), null); // a DPI/profile frame
  assert.strictEqual(step.parse([0x05, 0x24, 0xfa, 0x48, 0x40, 0x03, 0x00]).capacity, 30); // 832 -> 3432 mV
  assert.strictEqual(step.parse([0x05, 0x24, 0xfa, 0x48, 0x00, 0x03, 0x00]).capacity, 10); // 768 -> 3168 mV
});

test('DAREU Compx receivers: charging state 2 is charging too, other makers only 1 (#392)', () => {
  const k = require('../src/main/hid/drivers/kysona');
  const f = [0x08, 0x04, 0, 0, 0, 0, 60, 2, 0x0f, 0xa0];
  assert.strictEqual(k.parseFrame(f).charging, false);
  assert.strictEqual(k.parseFrame(f, false, true).charging, true);
  assert.strictEqual(k.parseFrame([0x08, 0x04, 0, 0, 0, 0, 60, 1, 0, 0]).charging, true);
});

test('DAREU TG receivers 0037 and 1131 (report id 0A), echo and range checks (#434)', () => {
  const t = require('../src/main/hid/drivers/table');
  assert.strictEqual(t.find({ vendorId: 0x260d, productId: 0x0037, channels: [] }).name, 'DAREU 2.4G receiver (TG)');
  const m = t.find({ vendorId: 0x260d, productId: 0x1131, channels: [] }).steps[0];
  assert.deepStrictEqual(m.request.slice(0, 5), [0x0a, 0x10, 0x04, 0x07, 0x80]);
  assert.strictEqual(m.reportId, 0x0a);
  const reply = (id, status, level, max = 100) => { const f = new Array(65).fill(0); f[0] = id; f[1] = 0x12; f[2] = 4; f[3] = 7; f[4] = 0x80; f[7] = status; f[8] = level; f[9] = max; return f; };
  assert.deepStrictEqual(m.parse(reply(0x0a, 2, 55)), { capacity: 55, charging: true });
  assert.deepStrictEqual(m.parse(reply(0x0a, 0, 55).slice(0, 64)), { capacity: 55, charging: false }); // 64 bytes, id 0A first
  assert.strictEqual(m.parse(reply(0x0a, 0, 120)), null);
  assert.strictEqual(m.parse(reply(0x0a, 0, 55, 200)), null);
  const noEcho = reply(0x0a, 0, 55); noEcho[3] = 0x08;
  assert.strictEqual(m.parse(noEcho), null);
});

test('a device the table reads gets its entry\'s type for the icon (#499)', () => {
  const table = require('../src/main/hid/drivers/table');
  const kb = table.DEVICES.find((e) => e.kind === 'keyboard' && !e.product);
  assert.strictEqual(table.iconKind({ vendorId: kb.vendorId, productId: kb.productIds[0], product: '2.4G Dongle' }), 'keyboard');
  const mouse = table.DEVICES.find((e) => e.kind === 'mouse' && !e.product);
  assert.strictEqual(table.iconKind({ vendorId: mouse.vendorId, productId: mouse.productIds[0] }), 'mouse');
  assert.strictEqual(table.iconKind({ vendorId: 0x1234, productId: 0x5678 }), null);
});

test('Scyrox S-center receivers: level from the voltage, the reporter\'s 3641 mV is 23 % (#506)', () => {
  const k = require('../src/main/hid/drivers/kysona');
  assert.ok(k.usesVoltage({ vendorId: 0x3554, productId: 0xf517 }));
  assert.ok(!k.usesVoltage({ vendorId: 0x3554, productId: 0xf500 }));
  assert.strictEqual(k.pulsarLevel(3641, false), 23);
  assert.ok(require('../src/main/hid/unconfirmed').IDS.has('3554:f517'));
});

test('MCHOSE G7 Max on 41e4:1001: MCHOSE\'s ms_pix_v2 basic info, bits 0-6 level, bit 7 charging (#511)', () => {
  const b = require('../src/main/hid/drivers/bytech');
  const { detectDriver } = require('../src/main/hid/drivers');
  const chans = [{ usagePage: 0x0c, usage: 1, path: 'c' }, { usagePage: 0xff00, usage: 0x01, path: 'v' }, { usagePage: 0xff06, usage: 0x01, path: 'w' }];
  assert.strictEqual(detectDriver({ vendorId: 0x41e4, productId: 0x1001, product: 'MCHOSE G7 Max', channels: chans }).id, 'bytech');
  assert.strictEqual(b.matches({ vendorId: 0x41e4, productId: 0x1101, channels: chans }), false);
  assert.deepStrictEqual(b.parseReply([0x03, 0, 0, 0, 0x02, 0, 40]), { capacity: 40, charging: false });
  assert.deepStrictEqual(b.parseReply([0x03, 0, 0, 0, 0x02, 0, 0x80 | 40]), { capacity: 40, charging: true });
  assert.strictEqual(b.parseReply([0x03, 0, 0, 0, 0x02, 0, 0x80]), null);
  assert.ok(!require('../src/main/hid/unconfirmed').IDS.has('41e4:1001')); // its owner sees the level, 2026-12-21
});

test('GANSS GS3104T-PRO on 05ac:024f is told apart by its name: 20 01, then GANSS\'s AA 10 (#497)', () => {
  const table = require('../src/main/hid/drivers/table');
  const e = table.find({ vendorId: 0x05ac, productId: 0x024f, product: 'GS3104T-PRO 2.4G' });
  assert.strictEqual(e.name, 'GANSS GS3104T-PRO (2.4G dongle)');
  assert.strictEqual(table.find({ vendorId: 0x05ac, productId: 0x024f, product: '2.4G' }).name, 'AJAZZ AF82 (2.4G dongle)');
  const r = new Array(32).fill(0); r[0] = 0x20; r[1] = 0x01; r[3] = 0x61;
  assert.deepStrictEqual(e.steps[0].parse(r), { capacity: 97 });
  const g = new Array(33).fill(0); g[0] = 0x55; g[1] = 0x10; g[2] = 0x18; g[25] = 60; g[26] = 1;
  assert.deepStrictEqual(e.fallbackSteps[0].parse(g), { capacity: 60, charging: true });
  assert.strictEqual(e.fallbackSteps[0].parse([0x55, 0, 0, 0]), null);
});

test('a report on a shared id (05ac:024f) only counts as the same hardware when the name matches (#497)', async () => {
  const { findExistingReport } = require('../src/main/diagnostics');
  const urls = [];
  const fetcher = async (url) => { urls.push(decodeURIComponent(url)); return { ok: true, json: async () => ({ items: [] }) }; };
  await findExistingReport(fetcher, '05AC', '024F', 'GS3104T-PRO 2.4G');
  await findExistingReport(fetcher, '3554', 'F517', 'Scyrox Turbo 8k dongle');
  assert.match(urls[0], /"VID_05AC" "PID_024F" "GS3104T-PRO 2\.4G"/);
  assert.match(urls[1], /"PID_F517"&/);
});

test('Glorious Model O 2 Wireless: listens for 06 FB <level> <charging> on FF00:FF00, as Glorious CORE does (#502)', async () => {
  const g = require('../src/main/hid/drivers/glorious-v2');
  const { detectDriver } = require('../src/main/hid/drivers');
  const session = require('../src/main/hid/session');
  const d = { id: 'x', vendorId: 0x093a, productId: 0x822d, product: 'Model O 2 Wireless', channels: [{ usagePage: 0x01, usage: 0x02, path: 'm' }, { usagePage: 0xff00, usage: 0xff00, path: 'g' }] };
  assert.strictEqual(detectDriver(d).id, 'glorious-v2');
  assert.strictEqual(detectDriver({ ...d, productId: 0xeb01 }) && detectDriver({ ...d, productId: 0xeb01 }).id === 'glorious-v2', false);
  assert.deepStrictEqual(g.parsePush([0x06, 0xfb, 90, 0]), { capacity: 90, charging: false });
  assert.deepStrictEqual(g.parsePush([0x06, 0xfb, 55, 1]), { capacity: 55, charging: true });
  assert.strictEqual(g.parsePush([0x06, 0xf6, 1, 0]), null);
  assert.strictEqual(g.parsePush([0x06, 0xfb, 101, 0]), null);
  const writes = []; const saved = { ...session };
  Object.assign(session, { acquire: async () => ({}), readQueued: async () => [[0x06, 0xfb, 80, 0], [0x06, 0xf9, 0, 0], [0x06, 0xfb, 79, 0]], write: async (...a) => writes.push(a), read: async () => [] });
  try { assert.deepStrictEqual(await g.readBattery(d), { capacity: 79, charging: false }); } finally { Object.assign(session, saved); }
  assert.strictEqual(writes.length, 0);
  assert.ok(!require('../src/main/hid/unconfirmed').IDS.has('093a:822d')); // confirmed by its owner (#502)
});

test('Turtle Beach Stealth 500P dongle 10f5:2280 is read like the Maxwell (Airoha D6 0C on FF13) (#510)', () => {
  const { detectDriver } = require('../src/main/hid/drivers');
  const d = { vendorId: 0x10f5, productId: 0x2280, product: 'Stealth 500P', channels: [{ usagePage: 0x0c, usage: 1, path: 'c' }, { usagePage: 0xff13, usage: 1, path: 'v' }] };
  assert.strictEqual(detectDriver(d).id, 'audeze');
  assert.notStrictEqual((detectDriver({ ...d, productId: 0x5004 }) || {}).id, 'audeze');
  assert.ok(!require('../src/main/hid/unconfirmed').IDS.has('10f5:2280')); // confirmed by its owner (#510)
});

test('Razer BlackShark V2 Pro (2023) dongle 1532:0555: Synapse\'s PA frames without CRC, seq 0, reply 21 01 01 <pct> (#503)', async () => {
  const b = require('../src/main/hid/drivers/barracuda-x');
  const { detectDriver } = require('../src/main/hid/drivers');
  const session = require('../src/main/hid/session');
  const d = { vendorId: 0x1532, productId: 0x0555, product: 'Razer BlackShark V2 Pro 2.4', channels: [{ usagePage: 0x0c, usage: 1, path: 'c' }, { usagePage: 0xff00, usage: 1, path: 'v' }] };
  assert.strictEqual(detectDriver(d).id, 'barracuda-x');
  const remote = b.frameFor(0x0555, [0x50, 0x41, 0x0e, 0x00, 0x02, 0xe1, 0x01]);
  assert.deepStrictEqual(remote.slice(0, 12), [0x02, 0x80, 0x07, 0, 0, 0x50, 0x41, 0x0e, 0x00, 0x02, 0xe1, 0x01]);
  assert.strictEqual(remote.length, 64);
  const level = [0x02, 0x0e, 0x50, 0x49, 0x08, 0xce, 0x2d, 0x83, 0x03, 0x00, 0x04, 0x00, 0x21, 0x01, 0x01, 0x4b];
  const cable = [0x02, 0x0e, 0x50, 0x49, 0x08, 0xce, 0x2d, 0x83, 0x03, 0x00, 0x04, 0x00, 0x2a, 0x01, 0x01, 0x01];
  const status = [0x02, 0x0d, 0x50, 0x49, 0x01, 0xc0, 0, 0, 0, 0, 0x30, 0];
  const writes = []; let lastCmd = null; let sentStatus = false; const saved = { ...session };
  Object.assign(session, {
    acquire: async () => ({}), readQueued: async () => [],
    write: async (_p, _d, f) => { writes.push(f); lastCmd = f[10]; },
    read: async () => { if (lastCmd === 0x21 && !sentStatus) { sentStatus = true; return status; } return lastCmd === 0x21 ? level : lastCmd === 0x2a ? cable : []; },
  });
  try { assert.deepStrictEqual(await b.readBattery(d), { capacity: 75, charging: true }); } finally { Object.assign(session, saved); }
  assert.deepStrictEqual(writes.map((f) => f.slice(7, 12)), [[0x0e, 0, 2, 0xe1, 1], [0x0e, 0, 2, 0xe1, 1], [0x08, 0, 3, 0x21, 0], [0x08, 0, 3, 0x2a, 0], [0x0e, 0, 2, 0xe1, 0]]);
  assert.ok(require('../src/main/hid/unconfirmed').IDS.has('1532:0555'));
});

test('GameSir heartbeat on every FFF0 channel: Cyclone 2 on 100b, empty 0575 receiver is off, more G7 ids (#495, #512)', async () => {
  const c = require('../src/main/hid/drivers/controllers');
  const session = require('../src/main/hid/session');
  const empty = new Array(64).fill(0); empty[0] = 0x12; empty[63] = 0xcc;
  const live = new Array(64).fill(0); live[0] = 0x12; live[1] = live[2] = live[3] = live[4] = 0x80; live[35] = 1; live[36] = 57;
  const saved = { ...session };
  const writes = [];
  try {
    // 100b: the receiver that names itself "Xbox 360 Controller for Windows", one empty channel then the live one
    Object.assign(session, { acquire: async (p) => ({ p }), readQueued: async () => [],
      write: async (p, _d, b) => { writes.push([p, b]); }, read: async (p) => (p === 'b' ? live : empty) });
    const c2 = { vendorId: 0x3537, productId: 0x100b, product: 'Xbox 360 Controller for Windows',
      channels: [{ usagePage: 0xfff0, usage: 0x01, path: 'a' }, { usagePage: 0xfff0, usage: 0x40, path: 'b' }] };
    assert.ok(c.matches(c2));
    assert.deepStrictEqual(await c.readBattery(c2), { capacity: 57, charging: true });
    // FFF0:0040 is tried first (2026-12-19 review), so the live channel answers before the empty one is asked
    assert.strictEqual(writes[0][0], 'b');
    assert.deepStrictEqual(writes.filter(([p]) => p === 'b')[0][1], [0x0f, 0xf2, 0x00]);
    // 0575 with only all-zero frames (the #495 scan): no pad behind the receiver
    Object.assign(session, { read: async () => empty });
    await assert.rejects(c.readBattery({ vendorId: 0x3537, productId: 0x0575, product: 'GameSir-Cyclone 2',
      channels: [{ usagePage: 0xfff0, usage: 0x40, path: 'z' }] }), /controller is off/);
  } finally { Object.assign(session, saved); }
  // G7 Pro 8K: GameSir Connect's wider id list, any FFF0 usage
  for (const pid of [0x1032, 0x1034, 0x10c8, 0x0913]) {
    assert.ok(c.matches({ vendorId: 0x3537, productId: pid, product: 'GameSir-G7 Pro 8K', channels: [{ usagePage: 0xfff0, usage: 0x01, path: 'x' }] }), pid.toString(16));
    assert.ok(require('../src/main/hid/unconfirmed').IDS.has('3537:' + pid.toString(16).padStart(4, '0')));
  }
});

test('EVGA X20: Unleash RGB DeviceBatteryInfoGet 83 on feature report 0, status A1 (#518)', () => {
  const table = require('../src/main/hid/drivers/table');
  const { detectDriver } = require('../src/main/hid/drivers');
  const step = table.find({ vendorId: 0x3842, productId: 0x2402, channels: [] }).steps[0];
  assert.strictEqual(step.via, 'feature');
  assert.strictEqual(step.request.length, 65);
  assert.deepStrictEqual(step.request.slice(0, 8), [0x00, 0x00, 0x00, 0x02, 0x02, 0x00, 0x83, 0x00]);
  const fr = (st, chg, lvl) => [0x00, st, 0x00, 0x02, 0x02, 0x00, 0x83, chg, lvl, ...new Array(56).fill(0)];
  assert.deepStrictEqual(step.parse(fr(0xa1, 0, 77)), { capacity: 77, charging: false });
  assert.deepStrictEqual(step.parse(fr(0xa1, 1, 50)), { capacity: 50, charging: true });
  assert.strictEqual(step.parse(fr(0xa0, 0, 0)), null); // busy: read again
  assert.strictEqual(step.parse(fr(0xa1, 0, 0)), null); // EVGA shows "?"
  assert.deepStrictEqual(step.parse(fr(0xa4, 0, 0)), { offline: true });
  assert.strictEqual(table.find({ vendorId: 0x3842, productId: 0x2420, channels: [] }).steps[0].request[3], 0x00);
  const ch = [{ usagePage: 0xffa0, usage: 1, path: 'a' }, { usagePage: 0xffff, usage: null, path: 'b' }, { usagePage: 0xffff, usage: 1, path: 'c' }];
  assert.strictEqual(detectDriver({ vendorId: 0x3842, productId: 0x2402, channels: ch }).id, 'tabled');
  assert.ok(require('../src/main/hid/unconfirmed').IDS.has('3842:2402'));
});

test('Rapoo MT760PRO NearLink 186a (#413): A HUB Office asks BA F7 F8; reply status, state, percent', () => {
  const rapoo = require('../src/main/hid/drivers/rapoo');
  assert.deepStrictEqual(rapoo.ASK.get(0x186a), [0xba, 0xf7, 0xf8]);
  const pad = (a) => a.concat(new Array(32 - a.length).fill(0));
  assert.deepStrictEqual(rapoo.parseAnswer(pad([0x01, 0x01, 72])), { capacity: 72, charging: false });
  assert.deepStrictEqual(rapoo.parseAnswer(pad([0x01, 0x03, 90])), { capacity: 90, charging: true });
  assert.deepStrictEqual(rapoo.parseAnswer(pad([0xba, 0x01, 0x02, 50])), { capacity: 50, charging: true }); // Windows' report id first
  assert.strictEqual(rapoo.parseAnswer(pad([0x02])), null); // busy
  assert.strictEqual(rapoo.parseAnswer(pad([0xba, 0x02])), null);
  assert.strictEqual(rapoo.parseAnswer(pad([0x01, 0x00, 72])), null);
});

test('Turtle Beach Stealth 600X Gen 3 transmitter 10f5:223c / 2232 is read like the 500P (Airoha D6 0C on FF13) (#542)', () => {
  const { detectDriver } = require('../src/main/hid/drivers');
  const audeze = require('../src/main/hid/drivers/audeze');
  // The reporter's channels: 000c:0001, ff13:0001.
  const d = { vendorId: 0x10f5, productId: 0x223c, product: 'Stealth 600X Gen 3', channels: [{ usagePage: 0x0c, usage: 1, path: 'c' }, { usagePage: 0xff13, usage: 1, path: 'v' }] };
  assert.strictEqual(detectDriver(d).id, 'audeze');
  for (const p of [0x2232, 0x2275, 0x224c, 0x225a, 0x2238, 0x2242]) assert.strictEqual(detectDriver({ ...d, productId: p }).id, 'audeze');
  // tb600.py takes the level only when the status byte is 0.
  const reply = (status) => [0x07, 9, 0x80, 0x05, 0x5d, 0x05, 0x00, 0xd6, 0x0c, status, 0x00, 61];
  assert.deepStrictEqual(audeze.parseReports([reply(0)]), { capacity: 61, charging: null });
  assert.strictEqual(audeze.parseReports([reply(2)]), null);
  assert.strictEqual(audeze.candidates(d)[0].path, 'v');
  // Report 6, length, route 0x80 (to the headset), RACE 05 5A 03 00 D6 0C 00, padded to 62 bytes.
  const req = audeze.buildRequest();
  assert.strictEqual(req.length, 62);
  assert.deepStrictEqual(req.slice(0, 10), [0x06, 0x07, 0x80, 0x05, 0x5a, 0x03, 0x00, 0xd6, 0x0c, 0x00]);
  const { IDS } = require('../src/main/hid/unconfirmed');
  assert.ok(IDS.has('10f5:223c') && IDS.has('10f5:2232'));
  assert.ok(!IDS.has('10f5:2280')); // the 500P is confirmed (#510)
});

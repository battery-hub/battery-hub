'use strict';
// The WOBKEY Rainy75 (rainy75.js) on its dongle and on its cable, against simulated ones. Over the air the keyboard
// sends no keys while it answers, so what counts most is how little is ever sent there.
const test = require('node:test');
const assert = require('node:assert');
const Module = require('module');
const path = require('node:path');
const { EventEmitter } = require('node:events');

const hid = path.join(__dirname, '..', 'src', 'main', 'hid');
const session = require('../src/main/hid/session');
const cable = require('../src/main/hid/cable');
const { detectDriver } = require('../src/main/hid/drivers');

const DRIVER = path.join(hid, 'drivers', 'rainy75.js');
const AKKO = path.join(hid, 'drivers', 'akko.js');
const MINUTE = 60 * 1000;
const START = 1_800_000_000_000;

const pad = (f, n) => [...f, ...new Array(n - f.length).fill(0)];
// VIA's channel: 32 bytes, no report id. 0xFF1C: 64 bytes that begin with it.
const viaAnswer = (level, state = 0) => pad([0x12, 0, 0, 0x1a, 0x06, 0, 0, 0, level, state], 32);
const ownAnswer = (request, level, state = 0) => pad([0x04, request[1], request[2], 0x1a, 0x06, 0, 0, 0, level, state], 64);
const KEY_MAP = pad([0x12, 0, 0, 0x1a, 0, 0x29, 0, 0x3a, 0, 0x3b, 0, 0x3c, 0, 0x3d, 0, 0x3e, 0, 0x3f, 0, 0x40, 0, 0x41, 0, 0x42, 0, 0x43, 0, 0x44, 0, 0x45], 32);

const WAITING = /^Error: waiting for device to report$/;
const NONE_OVER_THE_AIR = /^Error: keyboard gives no battery level over its 2\.4 GHz dongle$/;

const channels = (...pages) => pages.map(([usagePage, usage]) => ({ path: usagePage.toString(16), usagePage, usage }));
const DONGLE = { id: 'dongle', vendorId: 0x320f, productId: 0x5088, product: 'Wireless Gaming Keyboard', channels: channels([0x01, 0x06], [0xff60, 0x61], [0xff1c, 0x92], [0xffef, undefined]) };
const CABLE = { id: 'cable', vendorId: 0x320f, productId: 0x5055, product: 'Rainy 75', channels: channels([0x01, 0x06], [0xff1c, 0x92]) };

// says(channel, request) -> [[after ms, frame], ...] or 'refuse'. A reader process of its own, on a simulated clock.
function plugIn(t, says) {
  t.mock.timers.enable({ apis: ['Date'], now: START });
  const pc = { says, sent: [], refused: 0, handles: 0 };
  let queue = [];
  const open = new Map();
  t.mock.method(session, 'acquire', async (where) => { if (!open.has(where)) { open.set(where, {}); pc.handles += 1; } return open.get(where); });
  t.mock.method(session, 'readQueued', async (where) => { queue = queue.filter((q) => q.where !== where || q.at > Date.now()); return []; });
  t.mock.method(session, 'write', async (where, dev, bytes) => {
    assert.equal(dev, open.get(where), 'a handle that is gone');
    const answers = pc.says(where, bytes) || [];
    if (answers === 'refuse') { pc.refused += 1; open.delete(where); throw new Error('Cannot write to hid device'); }
    pc.sent.push({ where, bytes, at: Date.now() - START });
    for (const [after, frame] of answers) queue.push({ where, at: Date.now() + after, frame });
  });
  t.mock.method(session, 'read', async (where, dev, ms) => {
    const next = queue.filter((q) => q.where === where && q.at <= Date.now() + ms).sort((a, b) => a.at - b.at)[0];
    if (next) queue = queue.filter((q) => q !== next);
    t.mock.timers.tick(next ? Math.max(0, next.at - Date.now()) : ms);
    return next ? next.frame : [];
  });
  delete require.cache[DRIVER];
  delete require.cache[AKKO];
  pc.driver = require(DRIVER);
  const akko = require(AKKO);
  t.after(() => { delete require.cache[DRIVER]; delete require.cache[AKKO]; });
  pc.poll = (d = DONGLE) => akko.readBattery(d);
  pc.wait = (ms) => t.mock.timers.tick(ms);
  return pc;
}

test('the request means something to both kinds of firmware', (t) => {
  const { driver } = plugIn(t, () => []);
  assert.equal(driver.ASK.length, 33);
  assert.deepEqual(driver.ASK.slice(0, 7), [0x00, 0x12, 0x00, 0x00, 0x1a, 0x06, 0x00]);
  assert.deepEqual(driver.parse(viaAnswer(73)), { capacity: 73, charging: false });
  assert.deepEqual(driver.parse(viaAnswer(73, 1)), { capacity: 73, charging: true });
  assert.deepEqual(driver.parse(viaAnswer(100, 2)), { capacity: 100, charging: false });
  assert.deepEqual(driver.parse(KEY_MAP), { noLevel: true });
  assert.equal(driver.parse(pad([0x12, 0, 0, 0x1a, 0x06], 32)), null, 'the request came back with nothing in it');
  assert.deepEqual(driver.parse(pad([0x12, 0, 0, 0x1a, 0x06, 0, 0, 0xff], 32)), { noLevel: true }, 'a command it does not know');
  for (const f of [viaAnswer(0), pad([0x12, 0, 0, 0x1a], 32), viaAnswer(101), pad([0x12, 0, 0, 0xff, 0x06], 32), pad([0x12, 0, 0, 0x1c, 0, 0x29], 32), pad([0x02, 0x03], 32), []]) assert.equal(driver.parse(f), null);
});

test('akko.js hands the Rainy75 over, and only that; a dongle without VIA\'s channel stays with akko.js', async (t) => {
  const pc = plugIn(t, () => []);
  const { driver } = pc;
  for (const d of [DONGLE, CABLE]) { assert.equal(detectDriver(d).id, 'akko'); assert.equal(driver.is(d), true); }
  const old = { ...DONGLE, channels: DONGLE.channels.filter((c) => c.usagePage !== 0xff60) };
  assert.equal(driver.is(old), false);
  pc.says = (where, request) => { assert.equal(where, 'ff1c'); return [[50, ownAnswer(request, 86)]]; }; // #407
  assert.deepEqual(await pc.poll(old), { capacity: 86, charging: false });
  assert.equal(await driver.ask(), null);
  for (const other of [{ productId: 0x226f, product: 'Telink 2.4G Wireless Receiver' }, { product: 'Wireless Gaming Mouse' }, { vendorId: 0x38ee, productId: 0x000f }, { channels: [] }]) assert.equal(driver.is({ ...DONGLE, ...other }), false);
});

test('polls send nothing over the air, for a whole day', async (t) => {
  const pc = plugIn(t, () => assert.fail('nothing may be sent'));
  for (let left = 24 * 60; left > 0; left--) { await assert.rejects(pc.poll(), WAITING); pc.wait(MINUTE); }
  assert.deepEqual([pc.sent, pc.handles], [[], 0]);
});

test('asked: one request, and the next poll gives the level out, once', async (t) => {
  const pc = plugIn(t, () => [[60, viaAnswer(69)]]);
  assert.equal(await pc.driver.ask(), null, 'no poll has seen a dongle yet');
  await assert.rejects(pc.poll(), WAITING);
  assert.deepEqual(await pc.driver.ask(), { capacity: 69, charging: false });
  assert.deepEqual(pc.sent, [{ where: 'ff60', bytes: pc.driver.ASK, at: 0 }]);
  assert.deepEqual(await pc.poll(), { capacity: 69, charging: false });
  for (let i = 0; i < 100; i++) { await assert.rejects(pc.poll(), WAITING); pc.wait(MINUTE); }
  assert.equal(pc.sent.length, 1);
});

test('no answer, or one that comes late: still one request, and not another one right after', async (t) => {
  for (const answers of [[], [[4000, viaAnswer(69)]], [[1000, pad([0x12, 0, 0, 0xff], 32)]]]) {
    const pc = plugIn(t, () => answers);
    await assert.rejects(pc.poll(), WAITING);
    assert.equal(await pc.driver.ask(), null);
    for (let i = 0; i < 20; i++) assert.equal(await pc.driver.ask(), null);
    assert.equal(pc.sent.length, 1);
    pc.wait(pc.driver.GAP_MS);
    pc.says = () => [[60, viaAnswer(41)]]; // what is left of the answer before is not taken for this one
    assert.equal((await pc.driver.ask()).capacity, 41);
    assert.equal(pc.sent.length, 2);
    t.mock.restoreAll();
    t.mock.timers.reset();
  }
});

test('an answer that needs a second is waited for', async (t) => {
  const pc = plugIn(t, () => [[1900, viaAnswer(69)]]);
  await assert.rejects(pc.poll(), WAITING);
  assert.equal((await pc.driver.ask()).capacity, 69);
});

test('a dongle that can\'t be written to is opened once more, and never gets two requests', async (t) => {
  let left = 1;
  const pc = plugIn(t, () => (left-- > 0 ? 'refuse' : [[60, viaAnswer(55)]]));
  await assert.rejects(pc.poll(), WAITING);
  assert.equal((await pc.driver.ask()).capacity, 55);
  assert.deepEqual([pc.sent.length, pc.refused], [1, 1]);
  pc.wait(MINUTE);
  pc.says = () => 'refuse';
  await assert.rejects(pc.driver.ask(), /Cannot write/);
  assert.deepEqual([pc.sent.length, pc.refused], [1, 3]);
});

test('an answer that no poll has taken for ten minutes is not new any more', async (t) => {
  const pc = plugIn(t, () => [[60, viaAnswer(69)]]);
  await assert.rejects(pc.poll(), WAITING);
  await pc.driver.ask();
  pc.wait(11 * MINUTE);
  await assert.rejects(pc.poll(), WAITING);
});

test('the firmware for VIA: the card says that it has no level, until its firmware is changed', async (t) => {
  const pc = plugIn(t, () => [[60, KEY_MAP]]);
  await assert.rejects(pc.poll(), WAITING);
  assert.deepEqual(await pc.driver.ask(), { noLevel: true });
  for (let i = 0; i < 5; i++) await assert.rejects(pc.poll(), NONE_OVER_THE_AIR);
  assert.equal(pc.sent.length, 1);
  pc.wait(MINUTE);
  pc.says = () => [[60, viaAnswer(64)]];
  await pc.driver.ask();
  assert.equal((await pc.poll()).capacity, 64);
  await assert.rejects(pc.poll(), WAITING);
});

test('on its cable it is read every five minutes; pulled out, that level stays and it no longer charges', async (t) => {
  let level = 40;
  const pc = plugIn(t, (where, request) => { assert.equal(where, 'ff1c'); return [[4, ownAnswer(request, level, 1)]]; });
  // The poller tries the dongle too whenever the cable gives nothing new.
  const poll = async () => { const r = await pc.poll(CABLE).catch((e) => e); return r instanceof Error ? (await assert.rejects(pc.poll(), WAITING), r.message) : r; };
  const got = [];
  for (let i = 0; i < 12; i++) { got.push(await poll()); pc.wait(MINUTE); level += 1; }
  assert.deepEqual(got.filter((r) => r.capacity).map((r) => r.capacity), [40, 45, 50]);
  assert.equal(pc.sent.length, 3);
  const pulled = [];
  for (let i = 0; i < 4; i++) { pulled.push(await pc.poll().catch((e) => e.message)); pc.wait(MINUTE); }
  assert.deepEqual(pulled, [{ capacity: 50, charging: false }, ...new Array(3).fill('waiting for device to report')]);
  assert.equal(pc.sent.length, 3);
  // Plugged in again much later, and pulled out before it said anything: the old level is not given out again.
  pc.wait(60 * MINUTE);
  pc.says = () => [];
  await assert.rejects(pc.poll(CABLE), /not answering/);
  for (let i = 0; i < 3; i++) await assert.rejects(pc.poll(), WAITING);
});

test('pulled out right after a poll that read it on the cable, the level is there at the second poll', async (t) => {
  const pc = plugIn(t, (where, request) => [[4, ownAnswer(request, 70, 1)]]);
  assert.deepEqual(await pc.poll(CABLE), { capacity: 70, charging: true });
  await assert.rejects(pc.poll(), WAITING);
  assert.deepEqual(await pc.poll(), { capacity: 70, charging: false });
  await assert.rejects(pc.poll(), WAITING);
});

test('on the cable either way of asking will do; VIA firmware has no level there', async (t) => {
  const pc = plugIn(t, (where, request) => (request[1] === 0 ? [[4, ownAnswer(request, 81)]] : []));
  assert.equal((await pc.poll(CABLE)).capacity, 81);
  pc.wait(6 * MINUTE);
  pc.says = () => [];
  const via = { ...CABLE, channels: [...CABLE.channels, ...channels([0xff60, 0x61])] };
  for (let i = 0; i < 3; i++) await assert.rejects(pc.poll(via), /^Error: keyboard gives no battery level over its cable$/);
  assert.equal(pc.sent.length, 4);
});

test('keyboard and dongle make one card', () => {
  const card = { id: '12815:20616:~abc', driverId: 'akko', product: 'Wireless Gaming Keyboard' };
  const onCable = { ...CABLE, id: '12815:20565:~def' };
  const members = cable.cableMembers(card, [card], [{ device: { ...DONGLE, id: card.id }, driverId: 'akko' }, { device: onCable, driverId: 'akko' }]);
  assert.deepEqual(members.map((m) => m.device.id), [onCable.id]);
});

test('the app asks through its reader process, and only the question goes there', async () => {
  const flush = async () => { for (let i = 0; i < 4; i++) await new Promise((r) => setImmediate(r)); };
  const load = Module._load;
  const loadWith = (mocks, file) => {
    Module._load = function (request, ...rest) { return Object.hasOwn(mocks, request) ? mocks[request] : load.call(this, request, ...rest); };
    try { delete require.cache[file]; return require(file); } finally { Module._load = load; }
  };
  const answers = [];
  const port = Object.assign(new EventEmitter(), { postMessage: (m) => answers.push(m) });
  const had = Object.getOwnPropertyDescriptor(process, 'parentPort');
  Object.defineProperty(process, 'parentPort', { value: port, configurable: true });
  try {
    let asked = 0;
    loadWith({ './catalog': { listLogicalDevices: async () => [] }, './drivers/rainy75': { ask: async () => { asked += 1; return { capacity: 5 }; } } }, path.join(hid, 'hid-worker.js'));
    const worker = Object.assign(new EventEmitter(), { kill: () => {}, postMessage: (data) => port.emit('message', { data }) });
    port.postMessage = (m) => worker.emit('message', m);
    const client = loadWith({ electron: { utilityProcess: { fork: () => worker } } }, path.join(hid, 'hid-client.js'));
    assert.deepEqual(await client.askKeyboard(), { capacity: 5 });
    await flush();
    assert.equal(asked, 1);
  } finally {
    if (had) Object.defineProperty(process, 'parentPort', had); else delete process.parentPort;
  }
});

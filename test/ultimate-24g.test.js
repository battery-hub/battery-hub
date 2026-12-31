'use strict';
// The 8BitDo Ultimate 2.4G (ultimate-24g.js) against a simulated receiver that behaves as its firmware says: another
// USB id for the controller in X mode, in D mode and off, and the battery voltage in tenths of a volt. How it is
// followed from switching on to switching off is in ultimate-24g-follow.test.js.
const test = require('node:test');
const assert = require('node:assert');
const Module = require('node:module');
const { EventEmitter } = require('node:events');
const { setUp, device, pad, flush, WAITING, OFF } = require('./sim-ultimate-24g');
const ultimate = require('../src/main/hid/drivers/ultimate-24g');
const { detectDriver, driverById } = require('../src/main/hid/drivers');
const cable = require('../src/main/hid/cable');

const { REQUEST, HOLD, LET_GO } = ultimate;
const answer = (tenths) => pad([0x02, 0x41, tenths], 64);
const all = () => [device('x'), device('d'), device('idle')];

test('it is found under each of its three ids, and other 8BitDo controllers are left alone', () => {
  for (const d of all()) assert.equal(detectDriver(d).id, 'ultimate24g', d.product);
  assert.equal(driverById('ultimate24g'), ultimate);
  // The first Ultimate with Bluetooth (80NA) and the wired Pro 2 are 2dc8:3106 too, with other names.
  assert.equal(detectDriver({ ...device('x'), product: 'Controller (Ultimate Wireless Controller)' }), null);
  assert.equal(detectDriver({ ...device('x'), product: 'Controller (8BitDo Pro 2 Wired Controller)' }), null);
  assert.equal(detectDriver({ ...device('idle'), channels: device('x').channels }), null);
  assert.equal(detectDriver({ ...device('idle'), vendorId: 0x2dc9 }), null);
  assert.equal(detectDriver({ ...device('d'), productId: 0x3012 }), null); // the controller itself, on its cable
});

test('it has one name whatever it is at the moment, and other devices keep theirs', () => {
  const other = { ...device('x'), product: 'Controller (Ultimate Wireless Controller)' };
  const list = ultimate.describe([...all(), other]);
  assert.deepEqual(list.map((d) => d.product), [ultimate.NAME, ultimate.NAME, ultimate.NAME, other.product]);
  for (const d of list.slice(0, 3)) assert.equal(detectDriver(d), ultimate); // also under that name
  assert.equal(other.onCable, undefined);
});

test('Add device leaves the other ids out once one of them has a card', () => {
  const cards = [{ id: device('idle').id, driverId: 'ultimate24g', product: ultimate.NAME }];
  for (const d of all()) assert.equal(cable.belongsToCard(d, 'ultimate24g', cards), true);
  for (const d of all()) assert.equal(cable.belongsToCard(d, 'ultimate24g', []), false);
  const live = [device('x'), device('d')].map((d) => ({ device: d, driverId: 'ultimate24g' }));
  assert.deepEqual(cable.cableMembers(cards[0], cards, live), []); // none of them is a cable
});

test('only three harmless commands exist here', () => {
  // The simulated receiver refuses everything else, and all but the first while a controller is on.
  assert.deepEqual(REQUEST, pad([0x81, 0x05, 0x00, 0x40], 64));
  assert.deepEqual(HOLD, pad([0x81, 0x01, 0x66, 0xaa, 0x63], 64));
  assert.deepEqual(LET_GO, pad([0x81, 0x00, 0x66, 0xaa, 0x63], 64));
});

test('each step has its percentage, and only a level that can be one is taken', () => {
  const expected = { 42: 100, 41: 97, 40: 89, 39: 75, 38: 55, 37: 27, 36: 8, 35: 3, 34: 1, 33: 1 };
  for (const [tenths, capacity] of Object.entries(expected)) {
    assert.deepEqual(ultimate.parse(answer(Number(tenths))), { tenths: Number(tenths) });
    assert.deepEqual(ultimate.reading(Number(tenths)), { capacity, charging: false, voltageMv: tenths * 100 });
  }
  assert.deepEqual(ultimate.parse(answer(0)), { tenths: 0 }); // none yet
  assert.deepEqual(ultimate.parse(answer(28)), { tenths: 28 });
  assert.deepEqual(ultimate.parse(answer(44)), { tenths: 44 });
  for (const f of [answer(27), answer(45), answer(0xff), [], [0x02, 0x41], pad([0x01, 0x41, 0x26], 12), pad([0x02, 0x40, 0x26], 64)]) assert.equal(ultimate.parse(f), null);
});

test('a receiver that has heard no controller since it got power gives no level', async (t) => {
  const pc = setUp(t, { level: 0 });
  assert.equal(await pc.poll(), OFF);
  await pc.pass(70000, 1000);
  assert.equal(await pc.poll(), OFF);
  await pc.held();
  pc.receiver.switchOn({ level: 41 });
  await pc.seen();
  assert.equal(pc.card, 41);
});

test('on and off again while nobody looked, like during the PC\'s sleep: only another level is a new one', async (t) => {
  const pc = setUp(t, { level: 38 });
  assert.equal(await pc.poll(), 38);
  for (const [level, got] of [[38, OFF], [37, 37], [37, OFF], [41, 41]]) {
    await pc.wait(pc.driver.letGo());
    pc.receiver.switchOn({ level });
    await pc.seen();
    await pc.pass(5000, 10);
    pc.receiver.switchOff();
    await pc.pass(5000, 10);
    assert.equal(await pc.poll(), got);
    assert.equal(await pc.poll(), OFF);
  }
});

test('a Refresh by hand, or Add device, gives the level once more while it is off', async (t) => {
  const pc = setUp(t, { level: 38 });
  assert.equal(await pc.poll(), 38);
  assert.equal(await pc.poll(), OFF);
  pc.driver.forget();
  assert.equal(await pc.poll(), 38);
  assert.equal(await pc.poll(), OFF);
  await pc.held();
  pc.receiver.switchOn({ level: 39 });
  await pc.seen();
  pc.driver.forget(); // while it is on there is nothing to give
  assert.equal(await pc.poll(), WAITING);
});

test('one lost answer and one dead handle don\'t matter', async (t) => {
  let left = 2;
  const pc = setUp(t, { level: 38, refuse: () => left === 2 && left-- > 0, mute: () => left === 1 && left-- > 0 });
  assert.equal(await pc.poll(), 38);
  assert.equal(left, 0);
});

// ---- D mode over 2.4G ----

const FIVE_MINUTES = 5 * 60 * 1000;
async function inDMode(t, options) {
  const pc = setUp(t, options);
  await pc.poll();
  pc.receiver.switchOn({ level: options.level, mode: 'd' });
  await pc.seen();
  await pc.pass(3000, 10);
  pc.scan();
  return pc;
}

test('in D mode the level is read out of the stream of stick reports, every five minutes', async (t) => {
  const pc = await inDMode(t, { level: 40 });
  const { length } = pc.receiver.writes;
  assert.equal(await pc.poll(), 40);
  assert.equal(pc.receiver.writes.length, length + 3);
  for (let i = 0; i < 4; i++) { await pc.pass(60000, 1000); assert.equal(await pc.poll(), WAITING); }
  assert.equal(pc.receiver.writes.length, length + 3);
  await pc.pass(60000, 1000);
  assert.equal(await pc.poll(), 40);
  assert.deepEqual([...pc.opened], ['a', 'a-d']);
});

test('in D mode a dip while the controller vibrates and a flicker between two steps stay out of sight', async (t) => {
  const pc = await inDMode(t, { level: 38 });
  const next = async (...levels) => {
    await pc.pass(FIVE_MINUTES, 5000);
    const { tick } = pc.receiver;
    pc.receiver.tick = () => {}; // the three samples it gives
    pc.receiver.last = [0x80, 4, 1, levels.shift()];
    const { later } = pc.receiver;
    pc.receiver.later = (frame) => { later.call(pc.receiver, frame); if (levels.length) pc.receiver.last = [0x80, 4, 1, levels.shift()]; };
    const got = await pc.poll();
    Object.assign(pc.receiver, { tick, later });
    return got;
  };
  assert.equal(await next(37, 38, 38), 38);
  assert.equal(await next(37, 37, 38), 38);
  assert.equal(await next(37, 37, 37), 37); // every sample: it really went down
  assert.equal(await next(38, 37, 38), 37);
  assert.equal(await next(38, 38, 38), 37); // once can be chance
  assert.equal(await next(37, 38, 38), 37);
  assert.equal(await next(38, 38, 38), 37);
  assert.equal(await next(38, 38, 38), 38); // twice in a row is not
  assert.equal(await next(41, 41, 41), 41); // charged in between
});

test('from D mode it goes off and on like from X mode', async (t) => {
  const pc = await inDMode(t, { level: 39 });
  assert.equal(await pc.poll(), 39);
  pc.receiver.pad.level = 38;
  await pc.pass(100);
  pc.receiver.switchOff();
  await pc.pass(2500);
  assert.equal(pc.card, 38);
  await pc.held();
  pc.receiver.switchOn({ level: 41 });
  await pc.seen();
  assert.equal(pc.card, 41);
});

// ---- The card ----

// The app: the real poller, the real receiver-watch.js and the real reader, with the device list as old as the poller
// lets it get. Nothing here tells it that a USB device came or went.
function app(pc, devices) {
  const store = {
    getDevices: () => devices,
    upsertDevice: (id, patch) => { devices[id] = { ...(devices[id] || {}), ...patch, id }; return devices[id]; },
    moveDevice: () => assert.fail('no card moves here'),
    mergeDevices: () => assert.fail('no cards are joined here'),
    getPollIntervalSec: () => 60,
  };
  const client = {
    enumerate: async ({ fresh } = {}) => { if (fresh) pc.driver.forget(); return structuredClone(pc.scan()); },
    readBattery: (driverId, d) => pc.driver.readBattery(structuredClone(d)),
    onController: (fn) => pc.driver.onEvent((event) => { pc.events.push(event); fn(event); }),
    setReceiver: (where) => pc.driver.learn(where),
    isWatching: () => false,
  };
  const mocks = {
    electron: { app: new EventEmitter(), powerMonitor: new EventEmitter(), BaseWindow: EventEmitter },
    './store': store,
    './hid/hid-client': client,
    './monitor': { isActive: () => false, start() {}, stopAll() {} },
    './system-batteries': { scan: async () => [], list: () => [], get: () => null, hasScanned: () => true, startWatching() {}, stopWatching() {}, isSystemId: (id) => /^(bt|ble|xinput):/.test(id) },
  };
  const load = Module._load;
  const files = ['poller', 'receiver-watch'].map((f) => require.resolve(`../src/main/${f}`));
  for (const f of files) delete require.cache[f];
  Module._load = function (request, ...rest) { return Object.hasOwn(mocks, request) ? mocks[request] : load.call(this, request, ...rest); };
  const shown = [];
  try {
    const poller = require(files[0]);
    const watch = require(files[1]);
    const onUpdate = (d) => { if (d.lastReading && (!shown.length || shown.at(-1).at !== d.lastReadingAt)) shown.push({ at: d.lastReadingAt, capacity: d.lastReading.capacity }); };
    poller.start(onUpdate);
    watch.start(onUpdate, () => {});
    return { poller, shown, isClaimed: (d) => poller.isClaimed({ ...d, suggestedDriver: 'ultimate24g' }) };
  } finally { Module._load = load; for (const f of files) delete require.cache[f]; }
}

for (const added of ['idle', 'x']) {
  test(`a card made while the controller was ${added === 'x' ? 'in X mode' : 'off'} follows it through two evenings by itself`, async (t) => {
    const pc = setUp(t, { level: 37 });
    await pc.pass(100);
    pc.receiver.switchOn({ level: 40 });
    await pc.seen();
    await pc.pass(5000, 10);
    const { id } = device(added);
    const devices = { [id]: { id, driverId: 'ultimate24g', product: ultimate.NAME, history: [] } };
    const now = () => { const c = devices[id]; return [c.online, c.lastReading ? c.lastReading.capacity : null]; };
    pc.restart(); // a reader that has seen nothing so far
    let run = app(pc, devices);

    await pc.pass(10 * 60000, 100); // playing, never read so far
    assert.deepEqual([...now(), devices[id].lastError, devices[id].failedReads], [true, null, WAITING, 0]);
    assert.equal(devices[id].receiverPath, undefined);
    pc.receiver.switchOff();
    await pc.pass(3 * 60000, 100); // nobody knows the receiver yet, so it takes until a poll makes a new list
    assert.deepEqual(now(), [true, 89]);
    assert.equal(devices[id].receiverPath, 'a');

    for (const [on, off, percent] of [[41, 38, [97, 55]], [38, 37, [55, 27]]]) {
      await pc.pass(10 * 60000, 100);
      assert.deepEqual([now()[0], devices[id].lastError], [false, OFF]);
      const lists = pc.scans;
      pc.receiver.switchOn({ level: on });
      const at = Date.now();
      assert.ok(await pc.seen() < 850);
      await pc.pass(100);
      assert.deepEqual(now(), [true, percent[0]]);
      assert.equal(run.shown.at(-1).capacity, percent[0]);
      assert.ok(run.shown.at(-1).at - at < 1000);
      const { length } = pc.receiver.writes;
      await pc.pass(30 * 60000, 200);
      assert.deepEqual([...now(), devices[id].failedReads], [true, percent[0], 0]);
      assert.equal(pc.receiver.writes.length, length);

      pc.receiver.pad.level = off;
      await pc.pass(100);
      const over = Date.now();
      pc.receiver.switchOff();
      await pc.pass(2500);
      assert.deepEqual(now(), [true, percent[1]]);
      assert.ok(run.shown.at(-1).at - over < 2500);
      assert.ok(pc.scans - lists <= 7, `${pc.scans - lists} device lists in half an hour`);
    }

    // The app starts again while the controller is on: the receiver is known from the card.
    await pc.pass(60000, 100);
    run.poller.stop();
    await pc.wait(pc.driver.letGo());
    pc.receiver.switchOn({ level: 41 });
    await pc.seen();
    await pc.pass(5000, 10);
    pc.restart();
    run = app(pc, devices);
    await pc.pass(20 * 60000, 100);
    assert.deepEqual([...now(), devices[id].lastError], [true, 27, WAITING]); // the last one, with its age
    pc.receiver.switchOff();
    await pc.pass(2500);
    assert.deepEqual(now(), [true, 97]);

    assert.equal(Object.keys(devices).length, 1); // still one card
    assert.ok(all().every((d) => run.isClaimed(d)));
    run.poller.stop();
    await flush();
  });
}

test('switched on just when the device list is due, and Windows takes a while to list it: seconds all the same', async (t) => {
  for (const listsAfter of [0, 1500, 4000]) {
    const pc = setUp(t, { level: 37 });
    pc.listsAfter = listsAfter;
    const { id } = device('idle');
    const devices = { [id]: { id, driverId: 'ultimate24g', product: ultimate.NAME, history: [] } };
    const run = app(pc, devices);
    await pc.pass(4 * 60000 + 30000, 100);
    // Every poll makes a new list now, the way it is right after it got older than five minutes.
    run.poller.stop();
    run.poller.onUsbChange();
    pc.receiver.switchOn({ level: 41 });
    const at = Date.now();
    assert.ok(await pc.seen() < 850);
    await pc.pass(listsAfter + 3000, 10);
    assert.deepEqual([devices[id].online, devices[id].lastReading.capacity], [true, 97], `${listsAfter} ms`);
    assert.ok(run.shown.at(-1).at - at < listsAfter + 3500, `${run.shown.at(-1).at - at} ms`);
    pc.end();
  }
});

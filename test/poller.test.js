const test = require('node:test');
const assert = require('node:assert');
const Module = require('node:module');

// Replace the Electron/native-backed modules so the poller's logic runs in plain Node.
const devices = {};
const store = {
  getDevices: () => devices,
  upsertDevice: (id, patch) => { devices[id] = { ...(devices[id] || {}), ...patch, id }; return devices[id]; },
  moveDevice: (fromId, toId, patch) => {
    devices[toId] = { ...devices[fromId], ...patch, id: toId };
    delete devices[fromId];
  },
  // Only what these tests look at of store.mergeDevices: the links, and the name kept.
  mergeDevices: (keepId, dropId) => {
    const keep = devices[keepId];
    const drop = devices[dropId];
    if (!keep || !drop) return;
    devices[keepId] = {
      ...keep,
      customName: keep.customName || drop.customName || null,
      identity: keep.identity || drop.identity,
      links: [...(keep.links || []), { id: drop.id, driverId: drop.driverId, profile: drop.profile || null }, ...(drop.links || [])],
    };
    delete devices[dropId];
  },
  getPollIntervalSec: () => 60,
};
let finishRead;
const hidClient = {
  enumerate: async () => [{ id: 'mouse' }],
  readBattery: () => new Promise((resolve, reject) => { finishRead = { resolve, reject }; }),
};
const monitor = { isActive: () => false, start() {}, stopAll() {} };
// The poller takes these functions out when it loads, so tests replace driverImpl's instead.
const driverImpl = { driverById: () => ({}), detectDriver: () => null };
const drivers = { driverById: (...a) => driverImpl.driverById(...a), detectDriver: (...a) => driverImpl.detectDriver(...a) };
const system = {
  scan: async () => [], list: () => [], get: () => null, hasScanned: () => true,
  startWatching() {}, stopWatching() {}, isSystemId: (id) => /^(bt|xinput):/.test(id),
};

const load = Module._load;
Module._load = function (request, ...rest) {
  if (request === './store') return store;
  if (request === './hid/hid-client') return hidClient;
  if (request === './monitor') return monitor;
  if (request === './hid/drivers') return drivers;
  if (request === './system-batteries') return system;
  return load.call(this, request, ...rest);
};
const poller = require('../src/main/poller');
Module._load = load;

const { identityOf, routesOf } = require('../src/main/identity');

const flush = async () => { for (let i = 0; i < 6; i++) await new Promise((r) => setImmediate(r)); };
const addMouse = () => { devices.mouse = { id: 'mouse', driverId: 'generic', product: 'Mouse' }; };

async function pollWithChangeMidRead(change, settle) {
  const updates = [];
  const done = poller.pollOnce((d) => updates.push(d), { force: true });
  await flush();
  change();
  settle();
  await done;
  return updates;
}

test('a reading that lands after removal does not resurrect the device', async () => {
  addMouse();
  const updates = await pollWithChangeMidRead(
    () => { delete devices.mouse; },
    () => finishRead.resolve({ capacity: 50, charging: false }),
  );
  assert.equal(devices.mouse, undefined);
  assert.equal(updates.length, 0);
});

test('a failed read that lands after removal does not resurrect the device', async () => {
  addMouse();
  await pollWithChangeMidRead(
    () => { delete devices.mouse; },
    () => finishRead.reject(new Error('timed out')),
  );
  assert.equal(devices.mouse, undefined);
});

test('a reading that lands after hiding is not broadcast', async () => {
  addMouse();
  const updates = await pollWithChangeMidRead(
    () => { devices.mouse.hidden = true; },
    () => finishRead.resolve({ capacity: 50, charging: false }),
  );
  assert.equal(updates.length, 0);
  assert.equal(devices.mouse.lastReading, undefined);
});

test('a card reads its direct connection first and falls back to Windows', async () => {
  devices.pad = { id: 'pad', driverId: 'generic', links: [{ id: 'bt:x', driverId: 'system', profile: null }] };
  const original = system.get;
  system.get = () => ({ capacity: 40, connected: true });
  hidClient.enumerate = async () => []; // the direct connection is gone
  await poller.pollOnce(() => {}, { force: true });
  system.get = original;
  hidClient.enumerate = async () => [{ id: 'mouse' }];
  assert.equal(devices.pad.lastReading.capacity, 40);
  delete devices.pad;
});

test('a card is offline only when every connection is gone', async () => {
  devices.pad = { id: 'pad', driverId: 'generic', links: [{ id: 'bt:x', driverId: 'system', profile: null }] };
  hidClient.enumerate = async () => [];
  await poller.pollOnce(() => {}, { force: true });
  hidClient.enumerate = async () => [{ id: 'mouse' }];
  assert.equal(devices.pad.online, false);
  delete devices.pad;
});

const failRead = (message) => pollWithChangeMidRead(() => {}, () => finishRead.reject(new Error(message)));

test('real read failures are counted, and a reading clears them', async () => {
  addMouse();
  await failRead('no command channel');
  await failRead('no command channel');
  assert.equal(devices.mouse.failedReads, 2);
  await pollWithChangeMidRead(() => {}, () => finishRead.resolve({ capacity: 50, charging: false }));
  assert.equal(devices.mouse.failedReads, 0);
});

test('a device that has never answered is counted, a sleeping one is not', async () => {
  addMouse();
  await failRead('timeout waiting for battery response');
  assert.equal(devices.mouse.failedReads, 1);
  devices.mouse.lastReadingAt = Date.now();
  await failRead('timeout waiting for battery response');
  assert.equal(devices.mouse.failedReads, 0);
  await failRead('mouse is off');
  assert.equal(devices.mouse.failedReads, 0);
});

test('a normal reading is still committed', async () => {
  addMouse();
  const updates = await pollWithChangeMidRead(
    () => {},
    () => finishRead.resolve({ capacity: 50, charging: false }),
  );
  assert.equal(devices.mouse.lastReading.capacity, 50);
  assert.equal(updates.length, 1);
});

test('a mouse its receiver reports as off keeps its normal look while it may only be napping', async () => {
  addMouse();
  await pollWithChangeMidRead(() => {}, () => finishRead.resolve({ capacity: 35, charging: false }));
  await failRead('mouse is off');
  assert.equal(devices.mouse.online, true, 'it answered a moment ago, so it is most likely napping');
  assert.equal(devices.mouse.failedReads, 0);
});

test('a mouse that has not answered for two minutes goes offline and keeps its last level', async () => {
  addMouse();
  await pollWithChangeMidRead(() => {}, () => finishRead.resolve({ capacity: 35, charging: false }));
  devices.mouse.lastReadingAt = Date.now() - 3 * 60000;
  await failRead('mouse is off');
  assert.equal(devices.mouse.online, false);
  assert.equal(devices.mouse.lastReading.capacity, 35);
  assert.equal(devices.mouse.failedReads, 0);
  await pollWithChangeMidRead(() => {}, () => finishRead.resolve({ capacity: 34, charging: false }));
  assert.equal(devices.mouse.online, true);
});

test('a device shown as away is not brought back by a read that only timed out', async () => {
  addMouse();
  await pollWithChangeMidRead(() => {}, () => finishRead.resolve({ capacity: 35, charging: false }));
  devices.mouse.lastReadingAt = Date.now() - 6 * 60000;
  await failRead('mouse is off');
  assert.equal(devices.mouse.online, false);
  await failRead('timeout waiting for battery response');
  assert.equal(devices.mouse.online, false, 'still away');
  assert.equal(devices.mouse.lastError, 'mouse is off');
  await failRead('Cannot write to hid device');
  assert.equal(devices.mouse.online, true, 'a different failure is reported as before');
});

test('what counts as away: headsets at once, mice and keyboards after a two-minute nap', () => {
  const now = 1_700_000_000_000;
  const ago = (minutes) => now - minutes * 60000;
  assert.equal(poller.isAway('headset is off', ago(0.1), now), true);
  assert.equal(poller.isAway('headset is not answering', ago(0.1), now), true);
  assert.equal(poller.isAway('mouse is off', ago(0.1), now), false);
  assert.equal(poller.isAway('device is not answering', ago(1.9), now), false);
  assert.equal(poller.isAway('device is not answering', ago(2), now), true);
  assert.equal(poller.isAway('mouse is off', undefined, now), true, 'never read and the receiver says off');
  assert.equal(poller.isAway('mouse is not answering', undefined, now), false, 'never read: keep it countable');
  assert.equal(poller.isAway('timeout waiting for battery response', ago(60), now), false);
  assert.equal(poller.isAway('Bluetooth reading is off in Settings', ago(60), now), false);
});

test('napping is the window between the last answer and counting as away', () => {
  const now = 1_700_000_000_000;
  const ago = (minutes) => now - minutes * 60000;
  assert.equal(poller.isNapping('mouse is off', ago(0.5), now), true);
  assert.equal(poller.isNapping('device is not answering', ago(1.9), now), true);
  assert.equal(poller.isNapping('mouse is off', ago(2), now), false, 'by now it counts as away');
  assert.equal(poller.isNapping('headset is off', ago(0.5), now), false, 'headsets do not nap');
  assert.equal(poller.isNapping('mouse is not answering', undefined, now), false, 'never answered: nothing to nap from');
  assert.equal(poller.isNapping('timeout waiting for battery response', ago(0.5), now), false);
});

test('a device that only times out stays online, since it may just be asleep', async () => {
  addMouse();
  devices.mouse.online = true;
  devices.mouse.lastReadingAt = Date.now();
  await failRead('timeout waiting for battery response');
  assert.equal(devices.mouse.online, true);
});

test('a device that stops answering through its dongle goes offline only if it answered before', async () => {
  addMouse();
  devices.mouse.online = true;
  delete devices.mouse.lastReadingAt;
  devices.mouse.failedReads = 0;
  await failRead('headset is not answering');
  assert.equal(devices.mouse.online, true, 'never read: it may not speak this protocol, so keep it countable');
  assert.equal(devices.mouse.failedReads, 1);
  await pollWithChangeMidRead(() => {}, () => finishRead.resolve({ capacity: 70, charging: false }));
  await failRead('headset is not answering');
  assert.equal(devices.mouse.online, false);
  assert.equal(devices.mouse.lastReading.capacity, 70);
  assert.equal(devices.mouse.failedReads, 0);
});

test('a refresh asked for while a check is running waits for it instead of being dropped', async () => {
  addMouse();
  const first = poller.pollOnce(() => {}, { force: true });
  await flush();
  const finishFirst = finishRead;
  let refreshed = 0;
  const second = poller.pollOnce(() => { refreshed += 1; }, { force: true });
  finishFirst.resolve({ capacity: 50, charging: false });
  await first;
  for (let i = 0; i < 80 && finishRead === finishFirst; i++) await new Promise((r) => setTimeout(r, 25));
  finishRead.resolve({ capacity: 49, charging: false });
  await second;
  assert.equal(refreshed, 1);
  assert.equal(devices.mouse.lastReading.capacity, 49);
});

test('a refresh asks the worker to list receivers afresh, a routine poll does not', async () => {
  const seen = [];
  const original = hidClient.enumerate;
  hidClient.enumerate = async (options) => { seen.push(options); return []; };
  devices.pad = { id: 'pad', driverId: 'generic' }; // not connected, so the poll lists devices again
  try {
    await poller.pollOnce(() => {}, { force: true });
    assert.ok(seen.length >= 2);
    assert.equal(seen[0] && seen[0].fresh, true);
    assert.ok(seen.slice(1).every((o) => !(o && o.fresh)));
  } finally {
    hidClient.enumerate = original;
    delete devices.pad;
  }
});

test('two cards on one receiver keep their own settings when the devices swap slots', async () => {
  const serial = '0123456789ab';
  const parentId = `1133:50503:${serial}`;
  const kb = `${parentId}:408e`;
  const ms = `${parentId}:409f`;
  const now = Date.now();
  devices[kb] = { id: kb, driverId: 'hidpp', customName: 'Desk keyboard', customIcon: '⌨️', order: 0, hidden: false, history: [{ t: now - 60000, c: 50, ch: 0 }] };
  devices[ms] = { id: ms, driverId: 'hidpp', customName: 'Gaming mouse', customIcon: '🖱️', order: 1, hidden: true, history: [{ t: now - 120000, c: 60, ch: 0 }] };
  const before = JSON.parse(JSON.stringify({ kb: devices[kb], ms: devices[ms] }));

  const parent = { id: parentId, serialNumber: serial, expanded: true, channels: [] };
  const child = (id, wpid, slot) => ({ id, serialNumber: serial, channels: [], receiver: { slot, wpid, kind: 1 } });
  const listings = [
    [parent, child(kb, 0x408e, 1), child(ms, 0x409f, 2)],
    [parent, child(ms, 0x409f, 1), child(kb, 0x408e, 2)],
  ];
  let listing = 0;
  const reads = [];
  const { enumerate, readBattery } = hidClient;
  hidClient.enumerate = async () => listings[Math.min(listing++, 1)];
  hidClient.readBattery = async (driverId, device) => {
    reads.push(device);
    return { capacity: device.receiver.wpid === 0x408e ? 95 : 81, charging: false };
  };
  try {
    await poller.pollOnce(() => {}, { force: true });
    await poller.pollOnce(() => {}, { force: true });

    assert.ok(devices[kb] && devices[ms], 'both cards are kept');
    for (const [id, was] of [[kb, before.kb], [ms, before.ms]]) {
      for (const key of ['customName', 'customIcon', 'order', 'hidden']) assert.deepEqual(devices[id][key], was[key], `${id} ${key}`);
    }
    assert.equal(devices[kb].history[0].c, 50);
    assert.equal(devices[kb].history[devices[kb].history.length - 1].c, 95);
    assert.equal(devices[kb].lastReading.capacity, 95);
    assert.deepEqual(devices[ms].history, before.ms.history);
    assert.equal(devices[ms].lastReading, undefined);
    assert.equal(reads.filter((d) => d.id === kb).pop().receiver.slot, 2);
  } finally {
    hidClient.enumerate = enumerate;
    hidClient.readBattery = readBattery;
    delete devices[kb];
    delete devices[ms];
  }
});

test("a receiver's old card becomes the card of the device it was reading, keeping its settings", async () => {
  const serial = '0123456789ab';
  const parentId = `1133:50503:${serial}`;
  const kb = `${parentId}:408e`;
  const now = Date.now();
  devices[parentId] = {
    id: parentId, driverId: 'hidpp', product: 'USB Receiver', identity: `mac:${serial}`, customName: 'Desk keyboard', customIcon: '⌨️',
    alertThreshold: 15, order: 3, hidden: false, history: [{ t: now - 60000, c: 50, ch: 0 }],
  };
  const parent = { id: parentId, serialNumber: serial, expanded: true, channels: [] };
  const child = (id, wpid, slot, product) => ({ id, serialNumber: serial, product, channels: [], receiver: { slot, wpid, kind: 1 } });
  const { enumerate, readBattery } = hidClient;
  hidClient.enumerate = async () => [parent, child(`${parentId}:409f`, 0x409f, 2, 'G502 X LS'), child(kb, 0x408e, 1, 'G913 TKL')];
  hidClient.readBattery = async () => ({ capacity: 95, charging: false });
  try {
    await poller.pollOnce(() => {}, { force: true });
    assert.equal(devices[parentId], undefined);
    const card = devices[kb];
    assert.ok(card, 'the keyboard has the card');
    assert.equal(card.product, 'G913 TKL');
    assert.equal(identityOf(card), null, 'the receiver serial is not carried over as the device identity');
    for (const [key, value] of [['customName', 'Desk keyboard'], ['customIcon', '⌨️'], ['alertThreshold', 15], ['order', 3], ['hidden', false], ['driverId', 'hidpp']]) {
      assert.deepEqual(card[key], value, key);
    }
    assert.equal(card.history[0].c, 50);
    assert.equal(card.lastReading.capacity, 95);
    assert.equal(devices[`${parentId}:409f`], undefined, 'the other device is left for Add device');
  } finally {
    hidClient.enumerate = enumerate;
    hidClient.readBattery = readBattery;
    delete devices[kb];
    delete devices[parentId];
  }
});

test('a refresh reads devices while the Windows scan runs; Windows cards wait for the scan', async () => {
  const events = [];
  const originalScan = system.scan;
  const originalGet = system.get;
  let finishScan;
  system.scan = () => { events.push('scan start'); return new Promise((r) => { finishScan = () => { events.push('scan done'); r([]); }; }); };
  system.get = () => { events.push('windows read'); return { capacity: 33, connected: true }; };
  addMouse();
  devices.bud = { id: 'bud', driverId: 'system', product: 'Buds', links: [] };
  devices.bud.id = 'bt:bud';
  devices['bt:bud'] = { id: 'bt:bud', driverId: 'system', product: 'Buds' };
  delete devices.bud;
  try {
    const done = poller.pollOnce(() => {}, { force: true });
    await flush();
    assert.ok(finishRead, 'the device read started before the scan ended');
    events.push('device read');
    finishRead.resolve({ capacity: 70, charging: false });
    await flush();
    finishScan();
    await done;
    assert.ok(events.indexOf('device read') < events.indexOf('scan done'));
    assert.ok(events.indexOf('windows read') > events.indexOf('scan done'));
    assert.equal(devices['bt:bud'].lastReading.capacity, 33);
  } finally {
    system.scan = originalScan;
    system.get = originalGet;
    delete devices['bt:bud'];
  }
});

test('cards that answered last time are read before cards that are away', async () => {
  const order = [];
  const original = hidClient.readBattery;
  hidClient.enumerate = async () => [{ id: 'quiet' }, { id: 'mouse' }];
  hidClient.readBattery = (driverId, d) => { order.push(d && d.id); return Promise.resolve({ capacity: 50, charging: false }); };
  delete devices.mouse; // so the away card comes first in the saved order
  devices.quiet = { id: 'quiet', driverId: 'generic', product: 'Quiet', online: false, lastError: 'mouse is off' };
  addMouse();
  try {
    await poller.pollOnce(() => {}, { force: true });
    assert.deepEqual(order.filter((id) => id === 'quiet' || id === 'mouse'), ['mouse', 'quiet']);
  } finally {
    hidClient.readBattery = original;
    hidClient.enumerate = async () => [{ id: 'mouse' }];
    delete devices.quiet;
  }
});

// A G913 TKL on its cable (046d:c343) and in slot 1 of the c547 receiver: the same unit ID, so one card.
// Each test uses its own channel paths: the poller remembers identities for the whole file.
const G913 = 'logi:b35f408ec343:12345678';
const CABLE = '1133:49987:CABLESERIAL';
const PARENT = '1133:50503:0123456789ab';
const CHILD = `${PARENT}:408e`;

async function withG913(tag, identifyChild, fn) {
  const live = [
    { id: PARENT, serialNumber: '0123456789ab', expanded: true, channels: [{ path: `${tag}-parent` }] },
    { id: CHILD, serialNumber: '0123456789ab', product: 'G913 TKL', channels: [{ path: `${tag}-child` }], receiver: { slot: 1, wpid: 0x408e, kind: 1 } },
    { id: CABLE, serialNumber: 'CABLESERIAL', product: 'G913 TKL LIGHTSPEED Wireless RGB Mechanical Gaming Keyboard', channels: [{ path: `${tag}-cable` }] },
  ];
  const asked = [];
  const merges = [];
  const { enumerate, readBattery, identify } = hidClient;
  const { detectDriver } = driverImpl;
  const { mergeDevices } = store;
  driverImpl.detectDriver = () => ({ id: 'hidpp', needsIdentify: true });
  hidClient.enumerate = async () => live;
  hidClient.readBattery = async () => ({ capacity: 95, charging: false });
  hidClient.identify = async (driverId, device) => {
    asked.push(device.channels[0].path);
    if (device.expanded) return null;
    return device.id === CHILD ? identifyChild() : G913;
  };
  store.mergeDevices = (keepId, dropId) => { merges.push([keepId, dropId]); mergeDevices(keepId, dropId); };
  try {
    await poller.pollOnce(() => {}, { force: true });
    await fn({ asked, merges });
  } finally {
    hidClient.enumerate = enumerate;
    hidClient.readBattery = readBattery;
    hidClient.identify = identify;
    driverImpl.detectDriver = detectDriver;
    store.mergeDevices = mergeDevices;
    delete devices[CABLE];
    delete devices[CHILD];
  }
}

test('the cable card and the receiver card of one G913 TKL become one card', async () => {
  const now = Date.now();
  devices[CABLE] = { id: CABLE, driverId: 'hidpp', customName: 'Desk keyboard', history: [{ t: now - 60000, c: 80, ch: 1 }] };
  devices[CHILD] = { id: CHILD, driverId: 'hidpp', history: [{ t: now - 180000, c: 60, ch: 0 }, { t: now - 120000, c: 59, ch: 0 }] };
  await withG913('merge', () => G913, async () => {
    const left = [CABLE, CHILD].filter((id) => devices[id]);
    assert.equal(left.length, 1, 'one card is left');
    const card = devices[left[0]];
    assert.equal(card.customName, 'Desk keyboard');
    assert.equal(card.identity, G913);
    const ids = routesOf(card).map((r) => r.id);
    assert.ok(ids.includes(CABLE) && ids.includes(CHILD), `both routes: ${ids}`);
  });
});

test('plugging the cable attaches it to the receiver card', async () => {
  devices[CHILD] = { id: CHILD, driverId: 'hidpp', customName: 'Desk keyboard', history: [] };
  await withG913('attach', () => G913, async () => {
    assert.equal(devices[CABLE], undefined, 'no new card for the cable');
    assert.ok((devices[CHILD].links || []).some((l) => l.id === CABLE), 'the cable is a route of the receiver card');
  });
});

test('a device that does not answer identify keeps its card', async () => {
  devices[CABLE] = { id: CABLE, driverId: 'hidpp', history: [] };
  devices[CHILD] = { id: CHILD, driverId: 'hidpp', history: [] };
  await withG913('silent', () => { throw new Error('timeout waiting for battery response'); }, async ({ asked, merges }) => {
    assert.ok(asked.includes('silent-child'), 'the child was asked');
    assert.deepEqual(merges, []);
    assert.ok(devices[CABLE] && devices[CHILD], 'both cards remain');
  });
});

// identify that timed out waits five minutes before it is sent again.
async function atTime(offsetMs, fn) {
  const now = Date.now;
  const base = now();
  Date.now = () => base + offsetMs;
  try { return await fn(base + offsetMs); } finally { Date.now = now; }
}
const childAsks = (asked, tag) => asked.filter((p) => p === `${tag}-child`).length;
const MIN = 60 * 1000;
// Times out the first time it is asked, answers after that.
const timesOutOnce = () => { let n = 0; return () => { n += 1; if (n === 1) throw new Error('timeout waiting for battery response'); return G913; }; };
const oneCard = () => {
  const left = [devices[CABLE], devices[CHILD]].filter(Boolean);
  return left.length === 1 && [CABLE, CHILD].every((id) => routesOf(left[0]).some((r) => r.id === id));
};
const twoCards = () => {
  devices[CABLE] = { id: CABLE, driverId: 'hidpp', history: [] };
  devices[CHILD] = { id: CHILD, driverId: 'hidpp', history: [] };
};

test('a device that timed out is not asked again for five minutes', async () => {
  twoCards();
  await withG913('backoff-timeout', timesOutOnce(), async ({ asked, merges }) => {
    assert.equal(childAsks(asked, 'backoff-timeout'), 1);
    assert.deepEqual(merges, []);
    await atTime(4 * MIN + 59000, async (t) => {
      await poller.pollOnce(() => {});
      assert.equal(childAsks(asked, 'backoff-timeout'), 1, 'not asked within five minutes');
      assert.deepEqual(merges, []);
      assert.equal(devices[CHILD].lastReadingAt, t, 'the card is still read while it waits');
    });
    await atTime(5 * MIN + 1000, async () => {
      await poller.pollOnce(() => {});
      assert.equal(childAsks(asked, 'backoff-timeout'), 2, 'asked again after five minutes');
      assert.ok(oneCard(), 'the two cards become one');
    });
  });
});

test('a device that refused identify is not asked again', async () => {
  twoCards();
  const refuse = () => { throw new Error('device refused the request (error 2)'); };
  await withG913('backoff-refused', refuse, async ({ asked }) => {
    assert.equal(childAsks(asked, 'backoff-refused'), 1);
    await atTime(5 * MIN + 1000, () => poller.pollOnce(() => {}));
    assert.equal(childAsks(asked, 'backoff-refused'), 1, 'not asked after five minutes');
    await poller.pollOnce(() => {}, { force: true });
    assert.equal(childAsks(asked, 'backoff-refused'), 1, 'not asked on a manual Refresh');
    assert.ok(devices[CABLE] && devices[CHILD], 'both cards remain');
  });
});

test('a manual Refresh asks a timed-out device again at once', async () => {
  twoCards();
  await withG913('backoff-refresh', timesOutOnce(), async ({ asked }) => {
    assert.equal(childAsks(asked, 'backoff-refresh'), 1);
    await poller.pollOnce(() => {}, { force: true });
    assert.equal(childAsks(asked, 'backoff-refresh'), 2);
    assert.ok(oneCard(), 'the two cards become one');
  });
});

test('a clock set back does not stop identify for longer', async () => {
  twoCards();
  await withG913('backoff-clock', timesOutOnce(), async ({ asked }) => {
    assert.equal(childAsks(asked, 'backoff-clock'), 1);
    await atTime(-60 * MIN, () => poller.pollOnce(() => {}));
    assert.equal(childAsks(asked, 'backoff-clock'), 2);
    assert.ok(oneCard(), 'the two cards become one');
  });
});

test('a device that answered busy is asked again like one that timed out', async () => {
  twoCards();
  let n = 0;
  const busyOnce = () => { n += 1; if (n === 1) throw new Error('device refused the request (error 8)'); return G913; };
  await withG913('backoff-busy', busyOnce, async ({ asked }) => {
    assert.equal(childAsks(asked, 'backoff-busy'), 1);
    await atTime(4 * MIN + 59000, () => poller.pollOnce(() => {}));
    assert.equal(childAsks(asked, 'backoff-busy'), 1, 'waits like a timeout');
    await poller.pollOnce(() => {}, { force: true });
    assert.equal(childAsks(asked, 'backoff-busy'), 2, 'a manual Refresh asks again');
    assert.ok(oneCard(), 'the two cards become one');
  });
});

// The charging guess for devices that send no charging flag.
const T_MIN = 60 * 1000;

test('a steady climb reads as charging', () => {
  assert.strictEqual(poller.inferCharging('trend-a', 40, 0), false);
  assert.strictEqual(poller.inferCharging('trend-a', 41, 2 * T_MIN), false);
  assert.strictEqual(poller.inferCharging('trend-a', 42, 4 * T_MIN), true);
  assert.strictEqual(poller.inferCharging('trend-a', 42, 5 * T_MIN), true);
});

test('a slow charge polled every minute still reads as charging', () => {
  let c = 50;
  let charging = false;
  for (let m = 0; m <= 9; m++) { if (m && m % 3 === 0) c++; charging = poller.inferCharging('trend-slow', c, m * T_MIN); }
  assert.strictEqual(charging, true);
});

test('one point up and down is noise, not charging', () => {
  poller.inferCharging('trend-n', 40, 0);
  assert.strictEqual(poller.inferCharging('trend-n', 39, T_MIN), false);
  assert.strictEqual(poller.inferCharging('trend-n', 40, 2 * T_MIN), false);
  assert.strictEqual(poller.inferCharging('trend-n', 39, 3 * T_MIN), false);
  assert.strictEqual(poller.inferCharging('trend-n', 40, 4 * T_MIN), false);
});

test('a rise after the headset was off is not charging (MCHOSE V9 Turbo+)', () => {
  poller.inferCharging('trend-b', 32, 0);
  assert.strictEqual(poller.inferCharging('trend-b', 36, 60 * T_MIN), false);
  assert.strictEqual(poller.inferCharging('trend-b', 36, 61 * T_MIN), false);
});

test('a big jump in one step is not charging', () => {
  poller.inferCharging('trend-c', 32, 0);
  assert.strictEqual(poller.inferCharging('trend-c', 40, T_MIN), false);
});

test('an Xbox controller climbing its coarse steps reads as charging', () => {
  poller.inferCharging('trend-x', 35, 0);
  assert.strictEqual(poller.inferCharging('trend-x', 65, 10 * T_MIN), true);
});

test('a level that last went down is not charging', () => {
  poller.inferCharging('trend-d', 40, 0);
  poller.inferCharging('trend-d', 42, T_MIN);
  assert.strictEqual(poller.inferCharging('trend-d', 41, 2 * T_MIN), false);
});

test('a level that recovered, dropped a point and stays there is not charging', () => {
  const at = [50, 52, 55, 60, 59, 59, 59].map((c, i) => poller.inferCharging('trend-r', c, i * T_MIN));
  assert.deepStrictEqual(at.slice(4), [false, false, false]);
  assert.strictEqual(poller.inferCharging('trend-r', 60, 8 * T_MIN), false);
  assert.strictEqual(poller.inferCharging('trend-r', 61, 9 * T_MIN), true, 'a new climb still counts');
});

test('a saved guessed "charging" on the headset is cleared when the app starts and when it comes and goes', async () => {
  const others = { ...devices };
  for (const k of Object.keys(devices)) delete devices[k];
  devices.hs = { id: 'hs', driverId: 'mchose', lastReading: { capacity: 40, charging: true }, lastReadingAt: Date.now() };
  const original = driverImpl.driverById;
  const originalStart = monitor.start;
  let onStatus = null;
  let onReading = null;
  driverImpl.driverById = (id) => (id === 'mchose' ? { eventDriven: true } : {});
  monitor.start = (id, reading, status) => { onReading = reading; onStatus = status; };
  await poller.pollOnce(() => {}, { force: true });
  assert.equal(devices.hs.lastReading.charging, false);

  // a steady climb while on: charging again; then off and on: cleared
  onReading({ capacity: 41, charging: null });
  onReading({ capacity: 42, charging: null });
  onReading({ capacity: 43, charging: null });
  assert.equal(devices.hs.lastReading.charging, true);
  onStatus('off');
  assert.equal(devices.hs.lastReading.charging, false);
  onStatus('connected');
  onReading({ capacity: 44, charging: null });
  assert.equal(devices.hs.lastReading.charging, false);

  driverImpl.driverById = original;
  monitor.start = originalStart;
  delete devices.hs;
  Object.assign(devices, others);
});

// A device on its charging cable shows up under its own wired id (hid/cable.js).
async function withCards(cards, run) {
  const others = { ...devices };
  for (const k of Object.keys(devices)) delete devices[k];
  for (const c of cards) devices[c.id] = c;
  const saved = { enumerate: hidClient.enumerate, readBattery: hidClient.readBattery, detect: driverImpl.detectDriver, byId: driverImpl.driverById };
  try { await run(); } finally {
    Object.assign(hidClient, { enumerate: saved.enumerate, readBattery: saved.readBattery });
    driverImpl.detectDriver = saved.detect;
    driverImpl.driverById = saved.byId;
    for (const k of Object.keys(devices)) delete devices[k];
    Object.assign(devices, others);
  }
}
const vxeDongle = { id: '13652:62858:', vendorId: 0x3554, productId: 0xf58a, product: 'VXE NordicMouse 1K Dongle', channels: [] };
const vxeCable = { id: '13652:62860:', vendorId: 0x3554, productId: 0xf58c, product: 'VXE R1 PRO', channels: [] };
const kysonaLike = () => ({ id: 'kysona', hasWiredIdentity: true, matches: (d) => d.vendorId === 0x3554 });

test('a mouse on its cable is read there and shows charging, though its receiver repeats an old level', async () => {
  await withCards([{ id: vxeDongle.id, driverId: 'kysona', product: 'VXE' }], async () => {
    hidClient.enumerate = async () => [vxeDongle, vxeCable];
    driverImpl.detectDriver = (d) => (d.vendorId === 0x3554 ? kysonaLike() : null);
    driverImpl.driverById = (id) => (id === 'kysona' ? kysonaLike() : {});
    // what the VXE R1 PRO did on hardware: the dongle 40 %, not charging; the cable 55 %, charging
    hidClient.readBattery = async (driverId, device) => (device.id === vxeCable.id
      ? { capacity: 55, charging: true } : { capacity: 40, charging: false });
    await poller.pollOnce(() => {}, { force: true });
    assert.deepEqual(devices[vxeDongle.id].lastReading, { capacity: 55, charging: true });
  });
});

test('a same-maker id that is not charging is left alone: the card reads its own receiver', async () => {
  await withCards([{ id: vxeDongle.id, driverId: 'kysona', product: 'VXE' }], async () => {
    hidClient.enumerate = async () => [vxeDongle, vxeCable];
    driverImpl.detectDriver = (d) => (d.vendorId === 0x3554 ? kysonaLike() : null);
    driverImpl.driverById = (id) => (id === 'kysona' ? kysonaLike() : {});
    hidClient.readBattery = async (driverId, device) => (device.id === vxeCable.id
      ? { capacity: 90, charging: false } : { capacity: 40, charging: false });
    await poller.pollOnce(() => {}, { force: true });
    assert.equal(devices[vxeDongle.id].lastReading.capacity, 40);
  });
});

test('two cards of one family: neither takes the cable id', async () => {
  const second = { id: '13652:62859:', driverId: 'kysona', product: 'VXE 2' };
  await withCards([{ id: vxeDongle.id, driverId: 'kysona', product: 'VXE' }, second], async () => {
    hidClient.enumerate = async () => [vxeDongle, vxeCable];
    driverImpl.detectDriver = (d) => (d.vendorId === 0x3554 ? kysonaLike() : null);
    driverImpl.driverById = (id) => (id === 'kysona' ? kysonaLike() : {});
    hidClient.readBattery = async (driverId, device) => {
      if (device.id === vxeCable.id) return { capacity: 55, charging: true };
      if (device.id === vxeDongle.id) return { capacity: 40, charging: false };
      throw new Error('mouse is off');
    };
    await poller.pollOnce(() => {}, { force: true });
    assert.deepEqual(devices[vxeDongle.id].lastReading, { capacity: 40, charging: false });
  });
});

test('on a known cable id that cannot be read: the last level, charging, not "off"', async () => {
  const aerox = { id: '4152:6200:', vendorId: 0x1038, productId: 0x1838, product: 'Aerox 3 Wireless', channels: [] };
  const aeroxCable = { id: '4152:6202:', vendorId: 0x1038, productId: 0x183a, product: 'Aerox 3', channels: [] };
  await withCards([{ id: aerox.id, driverId: 'tabled', product: 'Aerox', lastReading: { capacity: 30, charging: false }, lastReadingAt: Date.now() }], async () => {
    hidClient.enumerate = async () => [aerox, aeroxCable];
    driverImpl.detectDriver = (d) => (d.vendorId === 0x1038 ? { id: 'tabled', matches: () => true } : null);
    driverImpl.driverById = (id) => (id === 'tabled' ? { id: 'tabled', matches: () => true } : {});
    hidClient.readBattery = async () => { throw new Error('mouse is off'); };
    await poller.pollOnce(() => {}, { force: true });
    assert.deepEqual(devices[aerox.id].lastReading, { capacity: 30, charging: true });
    assert.equal(devices[aerox.id].online, true);
    assert.equal(devices[aerox.id].lastError, null);
  });
});

test('a wired keyboard whose id many models share does not make a wireless one show as charging', async () => {
  const dongle = { id: '3141:65276:', vendorId: 0x0c45, productId: 0xfefc, product: 'AULA', channels: [] };
  const wired = { id: '3141:32777:', vendorId: 0x0c45, productId: 0x8009, product: 'Another keyboard', channels: [] };
  await withCards([{ id: dongle.id, driverId: 'tabled', product: 'AULA' }], async () => {
    hidClient.enumerate = async () => [dongle, wired];
    driverImpl.detectDriver = () => ({ id: 'tabled', matches: () => true });
    driverImpl.driverById = () => ({ id: 'tabled', matches: () => true });
    let onCable = () => { throw new Error('timeout waiting for battery response'); };
    hidClient.readBattery = async (driverId, device) => (device.id === wired.id ? onCable() : { capacity: 60, charging: false });
    await poller.pollOnce(() => {}, { force: true });
    assert.deepEqual(devices[dongle.id].lastReading, { capacity: 60, charging: false });
    onCable = () => ({ capacity: 61, charging: true }); // its own cable gives a level
    await poller.pollOnce(() => {}, { force: true });
    assert.deepEqual(devices[dongle.id].lastReading, { capacity: 61, charging: true });
  });
});

test('the MCHOSE headset on its cable: charging, the dongle\'s "off" ignored, back to normal when pulled out', async () => {
  await withCards([{ id: '14391:24586:0123456789AB', driverId: 'mchose', lastReading: { capacity: 40, charging: false }, lastReadingAt: Date.now() }], async () => {
    const hs = '14391:24586:0123456789AB';
    const originalStart = monitor.start;
    let onStatus = null;
    let onReading = null;
    driverImpl.driverById = (id) => (id === 'mchose' ? { eventDriven: true } : {});
    monitor.start = (id, reading, status) => { onReading = reading; onStatus = status; };
    try {
      await poller.pollOnce(() => {}, { force: true });
      onStatus('cable');
      assert.equal(devices[hs].lastReading.charging, true);
      onStatus('off'); // the dongle lost it to the cable
      assert.equal(devices[hs].lastReading.charging, true);
      assert.equal(devices[hs].online, true);
      onReading({ capacity: 45, charging: null });
      assert.equal(devices[hs].lastReading.charging, true);
      onStatus('uncabled');
      assert.equal(devices[hs].lastReading.charging, false);
      onStatus('off');
      assert.equal(devices[hs].online, false);
    } finally {
      monitor.start = originalStart;
    }
  });
});

test('a USB change rescans and reads the cards straight away, not at the next scan', async () => {
  await withCards([{ id: vxeDongle.id, driverId: 'kysona', product: 'VXE' }], async () => {
    let scans = 0;
    let cableIn = false;
    hidClient.enumerate = async () => { scans += 1; return cableIn ? [vxeDongle, vxeCable] : [vxeDongle]; };
    driverImpl.detectDriver = (d) => (d.vendorId === 0x3554 ? kysonaLike() : null);
    driverImpl.driverById = (id) => (id === 'kysona' ? kysonaLike() : {});
    hidClient.readBattery = async (driverId, device) => (device.id === vxeCable.id
      ? { capacity: 55, charging: true } : { capacity: 40, charging: false });
    const updates = [];
    poller.start((d) => updates.push(d));
    try {
      for (let i = 0; i < 50 && !devices[vxeDongle.id].lastReading; i++) await new Promise((r) => setTimeout(r, 10));
      assert.equal(devices[vxeDongle.id].lastReading.charging, false);
      const before = scans;
      cableIn = true; // the mouse goes on its cable
      poller.onUsbChange();
      for (let i = 0; i < 50 && !devices[vxeDongle.id].lastReading.charging; i++) await new Promise((r) => setTimeout(r, 10));
      assert.ok(scans > before, 'USB scanned again');
      assert.deepEqual(devices[vxeDongle.id].lastReading, { capacity: 55, charging: true });
    } finally {
      poller.stop();
    }
  });
});

test('Add device: isClaimed takes the list\'s short device entries (no collections) without failing', async () => {
  await withCards([{ id: '14391:24586:0123456789AB', driverId: 'mchose', product: 'MCHOSE V9 Turbo+' }], async () => {
    // a driver that looks at the collections, as the real ones do
    driverImpl.detectDriver = (d) => (d.channels.some((c) => c.usagePage === 0xff00) ? { id: 'x' } : null);
    const listed = [
      { id: '14391:24584:', vendorId: 0x3837, productId: 0x6008, product: 'V9 Turbo', channelCount: 1, suggestedDriver: null },
      { id: '14391:24585:0123456789AB', vendorId: 0x3837, productId: 0x6009, product: 'MCHOSE V9 Turbo+ HEADSET', channelCount: 5, suggestedDriver: null },
      { id: '1133:49989:', vendorId: 0x046d, productId: 0xc345, product: 'Keyboard', channelCount: 3, suggestedDriver: null },
      { id: 'bt:BTHLE\Dev_x', product: 'MX Master 4', manufacturer: 'Bluetooth', channelCount: 0, suggestedDriver: 'system' },
    ];
    assert.deepEqual(listed.map((d) => poller.isClaimed(d)), [true, true, false, false]);
  });
});

test('a VXE-type mouse its receiver reports asleep stays on its card with its last level, however long it sleeps', async () => {
  addMouse();
  await pollWithChangeMidRead(() => {}, () => finishRead.resolve({ capacity: 35, charging: false }));
  devices.mouse.lastReadingAt = Date.now() - 60 * 60000; // asleep for an hour
  await failRead('mouse is asleep');
  assert.equal(devices.mouse.online, true, 'shown as VXE\'s own app shows it: the last level, not off');
  assert.equal(devices.mouse.lastReading.capacity, 35);
  assert.equal(devices.mouse.failedReads, 0);
  await pollWithChangeMidRead(() => {}, () => finishRead.resolve({ capacity: 34, charging: false }));
  assert.equal(devices.mouse.lastReading.capacity, 34);
  delete devices.mouse;
});

test('a failed USB list leaves USB cards as they are and still reads the ones Windows reads', async () => {
  const btId = 'bt:aabbccddeeff';
  const saved = { enumerate: hidClient.enumerate, isSystemId: system.isSystemId, hasScanned: system.hasScanned, get: system.get, error: console.error };
  const others = Object.fromEntries(Object.entries(devices));
  for (const id of Object.keys(devices)) delete devices[id];
  devices.pad = { id: 'pad', driverId: 'generic', online: true, lastReading: { capacity: 70 }, lastReadingAt: 5 };
  devices[btId] = { id: btId, driverId: 'system', product: 'Headphones' };
  const logged = [];
  hidClient.enumerate = async () => { throw new Error('listing timed out'); };
  system.isSystemId = (id) => id === btId;
  system.hasScanned = () => true;
  system.get = (id) => (id === btId ? { connected: true, capacity: 60, charging: false } : null);
  console.error = (...a) => logged.push(a.join(' '));
  try {
    await poller.pollOnce(() => {}, { force: true });
    assert.equal(devices[btId].lastReading.capacity, 60);
    assert.deepEqual(devices.pad, { id: 'pad', driverId: 'generic', online: true, lastReading: { capacity: 70 }, lastReadingAt: 5 });
    assert.ok(logged.some((l) => /listing timed out/.test(l)));
  } finally {
    hidClient.enumerate = saved.enumerate;
    Object.assign(system, { isSystemId: saved.isSystemId, hasScanned: saved.hasScanned, get: saved.get });
    console.error = saved.error;
    for (const id of Object.keys(devices)) delete devices[id];
    Object.assign(devices, others);
  }
});

test('the first level after a headset comes back keeps the mark that it was off', async () => {
  const HOUR = 3600 * 1000;
  const originalStart = monitor.start;
  let onReading = null;
  let onStatus = null;
  monitor.start = (id, reading, status) => { onReading = reading; onStatus = status; };
  try {
    await withCards([{ id: 'hsoff', driverId: 'mchose', online: true, lastReading: { capacity: 80, charging: false }, lastReadingAt: Date.now(), history: [{ t: Date.now() - 5 * HOUR, c: 90, ch: 0 }] }], async () => {
      driverImpl.driverById = () => ({ eventDriven: true }); // withCards puts it back
      await poller.pollOnce(() => {}, { force: true });
      onReading({ capacity: 80, charging: false }); // read in this run, so only being off can mark the next one
      onStatus('off');
      onStatus('connected'); // says it is on before its level comes
      assert.equal(devices.hsoff.online, true);
      onReading({ capacity: 70, charging: false });
      assert.equal(devices.hsoff.history.at(-1).c, 70);
      assert.equal(devices.hsoff.history.at(-1).off, 1);
      onReading({ capacity: 60, charging: false });
      assert.equal(devices.hsoff.history.at(-1).off, undefined); // once per absence
    });
  } finally {
    monitor.start = originalStart;
  }
});

test('a first read that fails after the device was gone keeps the mark for the next level', async () => {
  const saved = { read: hidClient.readBattery, enumerate: hidClient.enumerate };
  try {
    await withCards([{ id: 'gone', driverId: 'generic', product: 'Mouse', online: true, history: [{ t: Date.now() - 1000, c: 90, ch: 0 }] }], async () => {
      hidClient.enumerate = async () => [{ id: 'gone' }];
      hidClient.readBattery = async () => ({ capacity: 80, charging: false });
      await poller.pollOnce(() => {}, { force: true });
      hidClient.enumerate = async () => [];
      await poller.pollOnce(() => {}, { force: true });
      assert.equal(devices.gone.online, false);
      hidClient.enumerate = async () => [{ id: 'gone' }];
      hidClient.readBattery = async () => { throw new Error('unexpected answer'); };
      await poller.pollOnce(() => {}, { force: true });
      assert.equal(devices.gone.online, true);
      hidClient.readBattery = async () => ({ capacity: 70, charging: false });
      await poller.pollOnce(() => {}, { force: true });
      assert.equal(devices.gone.history.at(-1).c, 70);
      assert.equal(devices.gone.history.at(-1).off, 1);
    });
  } finally {
    hidClient.readBattery = saved.read;
    hidClient.enumerate = saved.enumerate;
  }
});

test('#601: a 0 % from the receiver of a sleeping headset reads as off and keeps the last level', async () => {
  const t = Date.now() - 60000;
  const point = { t, c: 73, ch: 0 };
  devices.mouse = { id: 'mouse', driverId: 'generic', deviceType: 'headset', product: 'Headset', lastReading: { capacity: 73, charging: false }, lastReadingAt: t, history: [point] };
  await pollWithChangeMidRead(() => {}, () => finishRead.resolve({ capacity: 0, charging: null }));
  assert.equal(devices.mouse.online, false);
  assert.equal(devices.mouse.lastError, 'headset is off');
  assert.equal(devices.mouse.lastReading.capacity, 73);
  assert.deepEqual(devices.mouse.history, [point]);
  // a card an older version left on the false 0 %
  Object.assign(devices.mouse, { online: true, lastReading: { capacity: 0, charging: false }, lastReadingAt: t + 5, history: [point, { t: t + 5, c: 0, ch: 0 }] });
  await pollWithChangeMidRead(() => {}, () => finishRead.resolve({ capacity: 0, charging: null }));
  assert.equal(devices.mouse.lastReading.capacity, 73);
  assert.equal(devices.mouse.lastReadingAt, t);
  assert.deepEqual(devices.mouse.history, [point]);
  // a battery that really ran down keeps its 0 %
  Object.assign(devices.mouse, { online: true, lastReading: { capacity: 4, charging: false }, history: [{ t, c: 4, ch: 0 }] });
  await pollWithChangeMidRead(() => {}, () => finishRead.resolve({ capacity: 0, charging: null }));
  assert.equal(devices.mouse.online, true);
  assert.equal(devices.mouse.lastReading.capacity, 0);
  delete devices.mouse;
});

test('a "charging" from before the app started is dropped when the device does not answer, one from this run stays', async () => {
  const { enumerate } = hidClient;
  const saved = { capacity: 67, charging: true };
  hidClient.enumerate = async () => [{ id: 'restarted' }];
  devices.restarted = { id: 'restarted', driverId: 'generic', product: 'Headset', lastReading: saved, lastReadingAt: Date.now() - 60000 };
  const silent = () => finishRead.reject(new Error('waiting for the headset to send its level'));
  try {
    await pollWithChangeMidRead(() => {}, silent);
    assert.deepEqual(devices.restarted.lastReading, { capacity: 67, charging: false });
    await pollWithChangeMidRead(() => {}, () => finishRead.resolve({ ...saved }));
    await pollWithChangeMidRead(() => {}, silent);
    assert.deepEqual(devices.restarted.lastReading, saved);
  } finally {
    hidClient.enumerate = enumerate;
    delete devices.restarted;
  }
});

'use strict';
// A receiver that is held keeps its controller from Windows (ultimate-24g.js). Here: whatever happens to the
// worker that holds it, and however the app ends, somebody lets go (hid-client.js, receiver-watch.js). And what the
// worker tells about the controller reaches its card.
const test = require('node:test');
const assert = require('node:assert');
const Module = require('node:module');
const path = require('node:path');
const { EventEmitter } = require('node:events');

const main = path.join(__dirname, '..', 'src', 'main');
function loadWith(mocks, file) {
  const load = Module._load;
  Module._load = function (request, ...rest) { return Object.hasOwn(mocks, request) ? mocks[request] : load.call(this, request, ...rest); };
  try {
    delete require.cache[require.resolve(file)];
    return require(file);
  } finally {
    Module._load = load;
  }
}
const flush = async () => { for (let i = 0; i < 6; i++) await new Promise((r) => setImmediate(r)); };

// The app with workers that only do what the test says.
const PAD = '11720:12553:S1';
const clients = [];
test.after(() => { for (const client of clients) client.stop(); }); // calls nobody answered would keep this process
function setUp({ platform = 'win32', BaseWindow, devices = { [PAD]: { id: PAD, driverId: 'ultimate24g' }, other: { id: 'other', driverId: 'akko' } }, poll = async () => {} } = {}) {
  const workers = [];
  const windows = [];
  const polls = [];
  const log = [];
  const app = Object.assign(new EventEmitter(), {
    ended: false,
    // As Electron does it: will-quit can be put off, and then nothing more happens until the next quit().
    quit: () => {
      let putOff = false;
      app.emit('will-quit', { preventDefault: () => { putOff = true; } });
      if (!putOff) app.ended = true;
    },
  });
  class Window extends EventEmitter { constructor(options) { super(); this.options = options; windows.push(this); } }
  const powerMonitor = new EventEmitter();
  const electron = {
    app,
    powerMonitor,
    BaseWindow: BaseWindow || Window,
    utilityProcess: {
      fork: () => {
        const worker = Object.assign(new EventEmitter(), {
          posted: [], killed: false,
          postMessage: (m) => worker.posted.push(m),
          kill: () => { worker.killed = true; },
          asked: (cmd) => worker.posted.filter((m) => m.cmd === cmd),
          answer: (cmd, m = { ok: true }) => worker.emit('message', { id: worker.asked(cmd).at(-1).id, ...m }),
          tells: (controller) => worker.emit('message', { controller }),
          says: (where) => worker.tells({ watching: where }),
          // As the real one does it: it says that it is over, then it answers.
          letsGo: () => { worker.says(null); for (const { id } of worker.asked('letGo')) worker.emit('message', { id, ok: true }); },
          end: () => worker.emit('exit', 1),
        });
        workers.push(worker);
        return worker;
      },
    },
  };
  const client = loadWith({ electron }, path.join(main, 'hid', 'hid-client.js'));
  clients.push(client);
  const store = { getDevices: () => devices, upsertDevice: (id, patch) => Object.assign(devices[id], patch) };
  const poller = {
    withPollingPaused: async (fn) => { polls.push('waits for a poll that runs'); return fn(); },
    pollOnce: async (onUpdate, options) => { polls.push(options); return poll(); },
  };
  const watch = loadWith({ electron, './hid/hid-client': client, './store': store, './poller': poller }, path.join(main, 'receiver-watch.js'));
  const real = Object.getOwnPropertyDescriptor(process, 'platform');
  const on = (fn) => { Object.defineProperty(process, 'platform', { ...real, value: platform }); try { return fn(); } finally { Object.defineProperty(process, 'platform', real); } };
  on(() => watch.start(() => {}, (tag, text) => log.push(`${tag} ${text}`)));
  // A worker that says it watches the receiver at "r".
  const watching = () => {
    client.readBattery('ultimate24g', { id: 'p' }).catch(() => {});
    on(() => workers.at(-1).says('r'));
    workers.at(-1).answer('readBattery', { ok: false, error: 'controller is off' });
    return workers.at(-1);
  };
  return { app, client, workers, windows, watching, on, powerMonitor, devices, polls, log };
}

test('letting go is quick and starts nothing when no receiver is watched', async () => {
  const { client, workers, app } = setUp();
  await client.letGo();
  assert.equal(workers.length, 0);
  client.readBattery('ultimate24g', { id: 'p' }).catch(() => {});
  await client.letGo();
  assert.deepEqual(workers[0].posted.map((m) => m.cmd), ['readBattery']);
  app.quit();
  assert.equal(app.ended, true);
  client.stop();
  assert.equal(workers[0].killed, true); // at once, as always
});

test('the worker is asked to let go, and once it has, nothing is left to do', async () => {
  const { client, watching } = setUp();
  const worker = watching();
  assert.equal(client.isWatching(), true);
  const done = client.letGo();
  assert.deepEqual(worker.asked('letGo').map((m) => m.args), [[]]);
  worker.letsGo();
  await done;
  assert.equal(client.isWatching(), false);
  await client.letGo();
  assert.equal(worker.asked('letGo').length, 1);
});

test('a worker that ended while it held a receiver: the next one lets go of it', async () => {
  const { client, workers, watching } = setUp();
  watching().end();
  assert.equal(workers.length, 2);
  assert.deepEqual(workers[1].asked('letGo').map((m) => m.args), [['r']]);
  workers[1].end(); // and it isn't tried for ever
  assert.equal(workers.length, 2);
  assert.equal(client.isWatching(), false);
});

test('one that ended when it had let go already leaves nothing to do', async () => {
  const { workers, watching } = setUp();
  const worker = watching();
  worker.says(null);
  worker.end();
  assert.equal(workers.length, 1);
});

test('the same after a calibration scan, which ends its worker', async () => {
  const { client, workers, watching } = setUp();
  const worker = watching();
  const scan = client.capture({ id: 'other' });
  worker.answer('capture', { ok: true, result: [] });
  await scan;
  await flush();
  assert.equal(worker.killed, true);
  assert.deepEqual(workers[1].asked('letGo').map((m) => m.args), [['r']]);
  worker.end();
  assert.equal(workers[1].asked('letGo').length, 1);
});

test('and when a device got the worker stuck', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const { client, workers, watching } = setUp();
  const worker = watching();
  for (let i = 0; i < 2; i++) {
    const read = client.readBattery('hidpp', { id: 'stuck' }).catch((e) => e.message);
    t.mock.timers.tick(12000);
    assert.equal(await read, 'readBattery timed out');
  }
  assert.equal(worker.killed, true);
  assert.deepEqual(workers[1].asked('letGo').map((m) => m.args), [['r']]);
});

test('stop() lets go before it ends the worker, but doesn\'t wait for ever', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  for (const answers of [true, false]) {
    const { client, workers, watching } = setUp();
    const worker = watching();
    client.stop();
    assert.equal(worker.killed, false);
    assert.equal(worker.asked('letGo').length, 1);
    if (answers) worker.letsGo(); else t.mock.timers.tick(1500);
    await flush();
    assert.equal(worker.killed, true);
    worker.end();
    assert.equal(workers.length, 1);
  }
});

test('quitting is put off until the receiver is let go', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  for (const how of ['quit', 'tray', 'silence']) {
    const { app, client, watching } = setUp();
    const worker = watching();
    if (how === 'tray') client.stop(); // quitApp() in main.js
    app.quit();
    await flush();
    assert.equal(app.ended, false);
    if (how === 'silence') t.mock.timers.tick(1500); else worker.letsGo();
    await flush();
    assert.equal(app.ended, true, how);
  }
});

test('Windows ending the session: one hidden window hears it, and the app waits as long as it needs to', async (t) => {
  const naps = [];
  t.mock.method(Atomics, 'wait', (a, i, v, ms) => { naps.push(ms); return 'timed-out'; });
  const { client, windows, watching, on } = setUp();
  assert.equal(windows.length, 0); // not before there is something to let go
  const worker = watching();
  on(() => worker.says(null));
  on(() => worker.says('r'));
  assert.equal(windows.length, 1);
  assert.equal(windows[0].options.show, false);

  windows[0].emit('query-session-end');
  assert.equal(worker.asked('letGo').length, 1);
  windows[0].emit('session-end'); // no answer yet
  assert.equal(worker.asked('letGo').length, 2);
  assert.deepEqual(naps, [400]);
  worker.letsGo();
  await flush();
  assert.equal(client.isWatching(), false);
  windows[0].emit('session-end');
  assert.deepEqual(naps, [400]);
});

test('elsewhere than on Windows there is no such window', () => {
  const { windows, watching } = setUp({ platform: 'darwin' });
  watching();
  assert.equal(windows.length, 0);
});

test('the worker says what it watches and does as it is told', async (t) => {
  const ultimate = require('../src/main/hid/drivers/ultimate-24g');
  const answers = [];
  const port = Object.assign(new EventEmitter(), { postMessage: (m) => answers.push(m) });
  const hadPort = Object.getOwnPropertyDescriptor(process, 'parentPort');
  Object.defineProperty(process, 'parentPort', { value: port, configurable: true });
  let say;
  t.mock.method(ultimate, 'onEvent', (fn) => { say = fn; });
  const asked = [];
  t.mock.method(ultimate, 'letGo', async (where) => { asked.push(['letGo', where]); });
  t.mock.method(ultimate, 'learn', (where) => { asked.push(['learn', where]); });
  t.mock.method(ultimate, 'forget', () => { asked.push(['forget']); });
  try {
    loadWith({ './catalog': { listLogicalDevices: async () => [] } }, path.join(main, 'hid', 'hid-worker.js'));
    say({ watching: 'r' });
    say({ watching: null });
    assert.deepEqual(answers.splice(0), [{ controller: { watching: 'r' } }, { controller: { watching: null } }]);
    port.emit('message', { data: { cmd: 'receiver', args: ['r'] } }); // nobody waits for an answer to this one
    port.emit('message', { data: { id: 1, cmd: 'letGo', args: [] } });
    port.emit('message', { data: { id: 2, cmd: 'letGo', args: ['r'] } });
    port.emit('message', { data: { id: 3, cmd: 'enumerate', args: [{}] } });
    port.emit('message', { data: { id: 4, cmd: 'enumerate', args: [{ fresh: true }] } });
    await flush();
    assert.deepEqual(asked, [['learn', 'r'], ['letGo', undefined], ['letGo', 'r'], ['forget']]);
    assert.deepEqual(answers.filter((m) => m.id).map((m) => [m.id, m.ok]).sort(), [[1, true], [2, true], [3, true], [4, true]]);
  } finally {
    if (hadPort) Object.defineProperty(process, 'parentPort', hadPort); else delete process.parentPort;
  }
});

test('something new about the controller: its card is read at once, and only that one', async () => {
  const { workers, polls, log, watching } = setUp();
  watching();
  workers[0].tells({ log: 'is on, 4.1 V' });
  await flush();
  assert.deepEqual(polls, []);
  workers[0].tells({ news: true, log: 'switched off, 3.8 V' });
  await flush();
  assert.deepEqual(polls, ['waits for a poll that runs', { only: [PAD] }]);
  assert.deepEqual(log, ['INFO controller: is on, 4.1 V', 'INFO controller: switched off, 3.8 V']);
});

test('not in the device list yet: its card is read again a little later, but not for ever', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  for (const [missing, times] of [[2, 3], [100, 5]]) {
    let left = missing;
    const devices = { [PAD]: { id: PAD, driverId: 'ultimate24g' }, other: { id: 'other', driverId: 'akko', lastError: 'not connected' } };
    const { workers, polls, watching } = setUp({ devices, poll: async () => { devices[PAD].lastError = left-- > 0 ? 'not connected' : null; } });
    watching();
    workers[0].tells({ news: true });
    for (let i = 0; i < 10; i++) { await flush(); t.mock.timers.tick(2000); }
    assert.equal(polls.filter((p) => p.only).length, times);
  }
});

test('a card that can\'t be read then does no harm', async () => {
  const { workers, log, watching } = setUp({ poll: async () => { throw new Error('oh'); } });
  watching();
  workers[0].tells({ news: true });
  await flush();
  assert.deepEqual(log, ['ERROR controller: its card could not be read: oh']);
});

test('the receiver is kept with the card, and every worker is told about it', async () => {
  const { client, workers, devices, watching } = setUp();
  const worker = watching();
  assert.deepEqual(worker.asked('receiver'), []);
  worker.tells({ receiver: 'r' });
  assert.equal(devices[PAD].receiverPath, 'r');
  assert.equal(devices.other.receiverPath, undefined);
  worker.says(null);
  worker.end();
  client.readBattery('ultimate24g', { id: 'p' }).catch(() => {});
  assert.deepEqual(workers[1].posted[0], { cmd: 'receiver', args: ['r'] });

  const again = setUp({ devices });
  again.client.readBattery('ultimate24g', { id: 'p' }).catch(() => {});
  assert.deepEqual(again.workers[0].posted.map((m) => m.cmd), ['receiver', 'readBattery']);
  again.workers[0].tells({ receiver: 's' }); // plugged in somewhere else
  assert.equal(devices[PAD].receiverPath, 's');
});

test('before the PC sleeps the receiver is let go, and the next poll starts over', async () => {
  const { powerMonitor, watching, client } = setUp();
  const worker = watching();
  powerMonitor.emit('suspend');
  assert.equal(worker.asked('letGo').length, 1);
  worker.letsGo();
  await flush();
  assert.equal(client.isWatching(), false);
  assert.equal(worker.killed, false);
});

test('without a controller\'s card nothing is done at all', async () => {
  const { client, workers, windows, app, powerMonitor } = setUp({ devices: { other: { id: 'other', driverId: 'akko' } } });
  client.readBattery('akko', { id: 'other' }).catch(() => {});
  assert.deepEqual(workers[0].posted.map((m) => m.cmd), ['readBattery']);
  powerMonitor.emit('suspend');
  await flush();
  assert.deepEqual([workers[0].posted.length, windows.length], [1, 0]);
  app.quit();
  assert.equal(app.ended, true);
});

test('a poll that starts it again while the app quits only takes one round more', async () => {
  const { app, watching } = setUp();
  const worker = watching();
  app.quit();
  worker.says(null);
  worker.says('r'); // the poll
  worker.answer('letGo');
  await flush();
  assert.equal(app.ended, false);
  assert.equal(worker.asked('letGo').length, 2);
  worker.letsGo();
  await flush();
  assert.equal(app.ended, true);
});

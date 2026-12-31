'use strict';
// When a Rainy75 is asked over the air (quiet-keyboard.js). What matters most: never while somebody may be using it.
const test = require('node:test');
const assert = require('node:assert');
const Module = require('module');
const path = require('node:path');

const FILE = path.join(__dirname, '..', 'src', 'main', 'quiet-keyboard.js');
const SECOND = 1000;
const MINUTE = 60 * SECOND;
const HOUR = 60 * MINUTE;
const START = 1_800_000_000_000;
const DONGLE = '12815:20616:~abc';

const flush = () => new Promise((r) => setImmediate(r));

// The PC as this module sees it. answer(): what the keyboard says; touch(): somebody presses a key or moves the mouse.
function setUp(t, { level = { capacity: 60, charging: false }, levelAt = START - 5 * HOUR, answer = () => ({ capacity: 59, charging: false }), broken = false } = {}) {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout', 'setInterval'], now: START });
  let touchedAt = START;
  const pc = {
    asked: [], polls: [], log: [], answer,
    devices: {
      [DONGLE]: { id: DONGLE, driverId: 'akko', online: true, lastReading: level, lastReadingAt: level ? levelAt : null },
    },
    touch: () => { touchedAt = Date.now(); },
    alone: () => Math.floor((Date.now() - touchedAt) / 1000),
    since: () => Date.now() - START,
    // Runs the clock. using: somebody touches something that often meanwhile.
    pass: async (ms, { using = Infinity } = {}) => {
      const step = () => (ms <= MINUTE ? 100 : pc.asked.length && pc.since() - pc.asked.at(-1).at < 10 * SECOND ? 500 : 5000);
      const end = Date.now() + ms;
      for (let next = Date.now() + using; Date.now() < end;) {
        t.mock.timers.tick(Math.min(step(), end - Date.now(), next - Date.now()));
        if (Date.now() >= next) { pc.touch(); next += using; }
        await flush();
      }
    },
  };
  const mocks = {
    electron: { powerMonitor: { getSystemIdleTime: () => { if (broken) throw new Error('no'); return pc.alone(); } } },
    './store': { getDevices: () => pc.devices },
    './hid/hid-client': {
      askKeyboard: async () => {
        pc.asked.push({ at: pc.since(), alone: pc.alone() });
        const said = pc.answer();
        if (said instanceof Error) throw said;
        pc.said = said;
        return said;
      },
    },
    './poller': {
      withPollingPaused: async (fn) => fn(),
      pollOnce: async (onUpdate, options) => {
        pc.polls.push(options.only);
        if (!pc.said || pc.said.noLevel) return;
        Object.assign(pc.devices[DONGLE], { lastReading: pc.said, lastReadingAt: Date.now() });
        pc.said = null;
        onUpdate(pc.devices[DONGLE]);
      },
    },
  };
  const load = Module._load;
  Module._load = function (request, ...rest) { return Object.hasOwn(mocks, request) ? mocks[request] : load.call(this, request, ...rest); };
  try {
    delete require.cache[require.resolve(FILE)];
    pc.quiet = require(FILE);
  } finally { Module._load = load; }
  pc.shown = [];
  pc.quiet.start((d) => pc.shown.push(d.lastReading.capacity), (tag, text) => pc.log.push(text));
  return pc;
}

test('nobody at the PC for two minutes: one request, and after the answer none for four hours', async (t) => {
  const pc = setUp(t);
  await pc.pass(119 * SECOND);
  assert.equal(pc.asked.length, 0);
  await pc.pass(10 * SECOND);
  assert.equal(pc.asked.length, 1);
  assert.ok(pc.asked[0].alone >= 120 && pc.asked[0].alone < 126);
  assert.deepEqual(pc.shown, [59]);
  assert.deepEqual(pc.polls, [[DONGLE]]);
  // A day of working, with a break of three minutes after every twenty.
  for (let left = 24 * HOUR; left > 0; left -= 23 * MINUTE) { await pc.pass(20 * MINUTE, { using: 20 * SECOND }); await pc.pass(3 * MINUTE); }
  assert.ok(pc.asked.length >= 6 && pc.asked.length <= 7, `${pc.asked.length} in a day`);
  for (let i = 1; i < pc.asked.length; i++) assert.ok(pc.asked[i].at - pc.asked[i - 1].at >= 4 * HOUR);
  for (const { alone } of pc.asked) assert.ok(alone >= 120 && alone < 170, `${alone} s`);
  assert.match(pc.log[0], /^keyboard: asked once in a break, PC untouched for 12\d s: 59 % \(\d+ ms\)$/);
});

test('ten hours of playing with never more than two minutes without a touch: not asked at all', async (t) => {
  for (const using of [1, 20, 60, 119]) {
    const pc = setUp(t, { level: { capacity: 5, charging: false }, levelAt: START - 90 * HOUR });
    await pc.pass(10 * HOUR / (using < 20 ? 20 : 1), { using: using * SECOND });
    assert.deepEqual(pc.asked, [], `a touch every ${using} s`);
    t.mock.timers.reset();
  }
});

test('nobody there for longer than it takes the keyboard to doze off: it is left asleep', async (t) => {
  const pc = setUp(t, { levelAt: START - 4 * HOUR + 4 * MINUTE }); // due in the middle of the break
  await pc.pass(12 * HOUR);
  assert.equal(pc.asked.length, 0);
});

// The times it was asked, each with its requests: [[at, at, ...], ...]
const times = (pc) => pc.asked.reduce((all, { at }) => {
  if (all.length && at - all.at(-1).at(-1) < 10 * SECOND) all.at(-1).push(at); else all.push([at]);
  return all;
}, []);

test('no answer: asked again a few times, three seconds apart; then it is left alone for longer and longer', async (t) => {
  const pc = setUp(t, { answer: () => null });
  // Nothing but breaks of just the right length.
  for (let left = 8 * HOUR; left > 0; left -= 165 * SECOND) { await pc.pass(165 * SECOND); pc.touch(); }
  for (const requests of times(pc)) {
    assert.equal(requests.length, 8);
    for (let i = 1; i < 8; i++) assert.ok(requests[i] - requests[i - 1] >= 3 * SECOND);
  }
  const gaps = times(pc).slice(1).map((requests, i) => (requests[0] - times(pc)[i].at(-1)) / MINUTE);
  assert.ok(gaps[0] >= 10 && gaps[1] >= 20 && gaps[2] >= 40 && gaps.slice(3).every((g) => g >= 60), gaps.join(' '));
  assert.ok(times(pc).length <= 11, `${times(pc).length} in eight hours`);
  assert.deepEqual(pc.polls, []); // nothing for the card to show
  assert.match(pc.log[0], /^keyboard: asked 8 times in a break, PC untouched for 12\d s: no answer \(\d+ ms\)$/);
});

test('it can\'t be asked: that is not tried again right away', async (t) => {
  const pc = setUp(t, { answer: () => new Error('Cannot write to hid device') });
  for (let left = 25 * MINUTE; left > 0; left -= 165 * SECOND) { await pc.pass(165 * SECOND); pc.touch(); }
  assert.deepEqual(times(pc).map((requests) => requests.length), [1, 1]);
  assert.match(pc.log[0], /asked once in a break, .*: failed: Cannot write to hid device/);
});

test('it stays silent and somebody comes back: the next request is not sent any more', async (t) => {
  for (const after of [100, 1500, 2900, 3100, 7000, 20900]) {
    for (const why of ['in a break', 'after a Refresh']) {
      const pc = setUp(t, { answer: () => null });
      if (why === 'in a break') await pc.pass(119 * SECOND); else pc.quiet.refresh();
      while (!pc.asked.length) await pc.pass(100);
      await pc.pass(after);
      pc.touch();
      const sent = pc.asked.length;
      assert.equal(sent, 1 + Math.floor(after / (3 * SECOND)));
      await pc.pass(5 * MINUTE, { using: 60 * SECOND });
      assert.equal(pc.asked.length, sent, `${why}, back after ${after} ms`);
      assert.match(pc.log[0], new RegExp(why));
      t.mock.timers.reset();
    }
  }
});

// As in the keyboard's firmware: from taking a request it sends no keys until its answer is through, and one that gets
// lost takes it up to 1.8 s. The dongle may pass the request on up to a second late.
test('every answer gets lost and somebody starts to type: no key waits longer than for one request', async (t) => {
  for (const [late, held] of [[0, 900], [0, 1800], [1000, 1800]]) {
    for (let start = 0; start < 24 * SECOND; start += 700) {
      const pc = setUp(t, { answer: () => null });
      while (!pc.asked.length) await pc.pass(100);
      await pc.pass(start);
      const typingFrom = pc.since();
      const keys = [];
      for (let i = 0; i < 40; i++) { // a key every quarter of a second, for ten seconds
        keys.push({ at: pc.since(), sent: null });
        for (let part = 0; part < 5; part++) {
          await pc.pass(50);
          if (pc.asked.some(({ at }) => pc.since() > at + late && pc.since() < at + late + held)) continue;
          for (const key of keys) if (key.sent === null) { key.sent = pc.since(); pc.touch(); }
        }
      }
      const longest = Math.max(...keys.map((k) => (k.sent === null ? Infinity : k.sent - k.at)));
      assert.ok(longest <= late + held + 100, `${longest} ms, typing from ${start} ms after the first request`);
      assert.equal(pc.asked.filter(({ at }) => at > typingFrom).length, 0);
      t.mock.timers.reset();
    }
  }
});

test('its card is removed while it is being asked: nothing more is sent', async (t) => {
  const pc = setUp(t, { answer: () => null });
  while (!pc.asked.length) await pc.pass(SECOND);
  delete pc.devices[DONGLE];
  await pc.pass(10 * MINUTE);
  assert.equal(pc.asked.length, 1);
});

// Issue #407: it takes a request only in windows of 0.2 s, 1.21 s apart, three in a row, every 5.2 s.
test('a keyboard that takes a request only now and then gives its level in most breaks, and after most Refreshes', async (t) => {
  const inWindow = (at) => [0, 1210, 2430].some((from) => { const x = (at - from + 52000) % 5170; return x < 200; });
  let levels = 0;
  const BREAKS = 60;
  for (let i = 0; i < BREAKS; i++) {
    const phase = Math.round((i / BREAKS) * 5170);
    const pc = setUp(t, { answer: () => (inWindow(Date.now() - START + phase) ? { capacity: 86, charging: false } : null) });
    if (i % 2) { pc.quiet.refresh(); await pc.pass(40 * SECOND); } else await pc.pass(160 * SECOND);
    assert.ok(pc.asked.length >= 1 && pc.asked.length <= 8);
    levels += pc.shown.length;
    t.mock.timers.reset();
  }
  assert.ok(levels / BREAKS > 0.6, `${levels} of ${BREAKS}`);
});

test('charging or getting low it is asked every hour', async (t) => {
  for (const level of [{ capacity: 30, charging: false }, { capacity: 70, charging: true }]) {
    const pc = setUp(t, { level, levelAt: START, answer: () => ({ ...level }) });
    for (let left = 5 * HOUR; left > 0; left -= 165 * SECOND) { await pc.pass(165 * SECOND); pc.touch(); }
    assert.ok(pc.asked.length >= 4 && pc.asked.length <= 5, `${pc.asked.length}`);
    for (let i = 1; i < pc.asked.length; i++) assert.ok(pc.asked[i].at - pc.asked[i - 1].at >= HOUR);
    t.mock.timers.reset();
  }
});

test('a Refresh: asked once, two seconds after the hands are off', async (t) => {
  const pc = setUp(t, { levelAt: START - 31 * MINUTE });
  await pc.pass(7 * SECOND, { using: 500 });
  pc.quiet.refresh();
  await pc.pass(1900);
  assert.equal(pc.asked.length, 0);
  await pc.pass(1000);
  assert.deepEqual(pc.asked.map((a) => a.alone), [2]);
  assert.deepEqual(pc.shown, [59]);
  pc.quiet.refresh(); // the level is new now
  await pc.pass(2 * MINUTE);
  assert.equal(pc.asked.length, 1);
  assert.match(pc.log[0], /asked once after a Refresh/);
});

test('a Refresh by somebody who goes on using the PC sends nothing, then or later', async (t) => {
  for (const using of [100, 500, 1500, 1900]) {
    const pc = setUp(t, { levelAt: START - HOUR });
    pc.quiet.refresh();
    await pc.pass(10 * SECOND, { using });
    await pc.pass(100 * SECOND); // the Refresh is forgotten by now, and this is no break yet
    assert.deepEqual(pc.asked, [], `a touch every ${using} ms`);
    t.mock.timers.reset();
  }
});

test('Refresh again and again: a minute between two requests at least', async (t) => {
  const pc = setUp(t, { answer: () => null });
  for (let i = 0; i < 100; i++) { pc.touch(); pc.quiet.refresh(); await pc.pass(3 * SECOND); }
  assert.ok(pc.asked.length >= 4 && pc.asked.length <= 5, `${pc.asked.length} in five minutes`);
  for (let i = 1; i < pc.asked.length; i++) assert.ok(pc.asked[i].at - pc.asked[i - 1].at >= MINUTE);
});

test('a new card gets its first level without a Refresh, or none: that counts only once', async (t) => {
  for (const [answer, requests] of [[() => ({ capacity: 80, charging: false }), 1], [() => null, 8]]) {
    const pc = setUp(t, { level: null, answer });
    await pc.pass(6 * SECOND, { using: 500 });
    assert.equal(pc.asked.length, 0);
    await pc.pass(3 * SECOND);
    assert.equal(pc.asked.length, 1);
    await pc.pass(20 * MINUTE, { using: 60 * SECOND });
    assert.equal(pc.asked.length, requests);
    t.mock.timers.reset();
  }
});

test('the firmware for VIA has no level: one request, and not again before four hours are over', async (t) => {
  const pc = setUp(t, { answer: () => ({ noLevel: true }) });
  for (let left = 9 * HOUR; left > 0; left -= 165 * SECOND) { await pc.pass(165 * SECOND); pc.touch(); }
  assert.ok(pc.asked.length === 3, `${pc.asked.length}`);
  assert.equal(pc.polls.length, 3); // the card says so
});

test('no card, a hidden one, one that is not connected, or no word from Windows: nothing is sent', async (t) => {
  for (const change of [(pc) => { delete pc.devices[DONGLE]; }, (pc) => { pc.devices[DONGLE].hidden = true; }, (pc) => { pc.devices[DONGLE].online = false; }, null]) {
    const pc = setUp(t, { broken: !change });
    if (change) change(pc);
    pc.quiet.refresh();
    await pc.pass(10 * MINUTE);
    assert.deepEqual(pc.asked, []);
    t.mock.timers.reset();
  }
});

test('a clock that is set back does not keep it from being asked for ever', async (t) => {
  const pc = setUp(t, { levelAt: START + 90 * 24 * HOUR });
  await pc.pass(130 * SECOND);
  assert.equal(pc.asked.length, 1);
});

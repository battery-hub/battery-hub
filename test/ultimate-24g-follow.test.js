'use strict';
// The 8BitDo Ultimate 2.4G through an evening (ultimate-24g.js): switched on and off, with its receiver followed all
// the time. The device list stays the one from the start in nearly all of it, because on a real PC it can be minutes
// old too. What matters most is that the controller always gets through to Windows.
const test = require('node:test');
const assert = require('node:assert');
const { setUp, Receiver, pad, WAITING, OFF } = require('./sim-ultimate-24g');

test('on and off, evening after evening, with the device list from the start: the card has each level in seconds', async (t) => {
  const pc = setUp(t, { level: 37 });
  assert.equal(await pc.poll(), 37); // the app starts, the controller is off
  assert.equal(await pc.poll(), OFF);
  for (const [on, off] of [[41, 39], [39, 39], [38, 36]]) {
    assert.ok(await pc.held() >= 34000);
    assert.equal(await pc.poll(), OFF); // polls go on meanwhile

    pc.card = null;
    pc.receiver.switchOn({ level: on });
    const took = await pc.seen();
    assert.ok(took < 850, `${took} ms`); // 350 ms of it without any of this
    assert.equal(pc.card, on);
    assert.equal(pc.receiver.held, false);
    const { length } = pc.receiver.writes;
    for (let i = 0; i < 10; i++) { await pc.pass(60000, 1000); assert.equal(await pc.poll(), WAITING); }
    assert.equal(pc.receiver.writes.length, length); // nothing is sent while it is on
    assert.equal(pc.card, on);

    pc.receiver.pad.level = off;
    await pc.pass(10);
    pc.receiver.switchOff();
    await pc.pass(2500);
    assert.equal(pc.card, off);
    assert.equal(await pc.poll(), OFF);
  }
  assert.equal(pc.scans, 1);
  assert.deepEqual([...pc.opened], ['a']); // and nothing else is ever touched
  assert.deepEqual(pc.watching(), ['a']);
  assert.deepEqual(pc.logged().slice(0, 4), [
    'is off, 3.7 V', 'its receiver is held from now on, to catch the level when it comes on',
    pc.logged()[2], 'switched off, 3.9 V']);
  assert.match(pc.logged()[2], /^is on, 4\.1 V \(noticed by its (reports|level), let go after \d+ ms\)$/);
});

test('the app starts while it is on: with the receiver known from last time the level comes at switching off', async (t) => {
  const pc = setUp(t, { level: 37 });
  pc.receiver.switchOn({ level: 40 });
  await pc.seen();
  pc.restart();
  pc.driver.learn('a');
  const { scans } = pc;
  assert.equal(await pc.poll(), WAITING);
  await pc.pass(20000, 100);
  assert.equal(await pc.poll(), WAITING);
  pc.receiver.switchOff();
  await pc.pass(2500);
  assert.equal(pc.card, 40);
  assert.equal(pc.scans, scans);
});

test('nobody knows the receiver yet: a poll makes a new list now and then, until it is off for the first time', async (t) => {
  const pc = setUp(t, { level: 37 });
  pc.receiver.switchOn({ level: 40 });
  await pc.seen();
  pc.restart();
  const { scans } = pc;
  for (let i = 0; i < 30; i++) { assert.equal(await pc.poll(), WAITING); await pc.pass(60000, 1000); }
  assert.ok(pc.scans - scans >= 9 && pc.scans - scans <= 11, `${pc.scans - scans} new lists in half an hour`);
  assert.deepEqual([...pc.opened], []);
  pc.receiver.switchOff();
  await pc.pass(300);
  let got = WAITING;
  let polls = 0;
  for (; got === WAITING && polls < 4; polls++) { got = await pc.poll(); await pc.pass(60000, 1000); }
  assert.equal(got, 40);
  // From now on it is known.
  pc.receiver.switchOn({ level: 39 });
  await pc.seen();
  assert.equal(pc.card, 39);
});

test('switched off for a moment and on again: the level from then is kept, and it is not kept waiting', async (t) => {
  for (const off of [1000, 3000, 10000, 30000]) {
    const pc = setUp(t, { level: 37 });
    await pc.poll();
    pc.receiver.switchOn({ level: 41 });
    await pc.seen();
    await pc.pass(10000, 100);
    pc.card = null;
    pc.receiver.switchOff();
    await pc.pass(off);
    if (off >= 3000) assert.equal(pc.card, 41);
    pc.receiver.switchOn({ level: 41 });
    assert.ok(await pc.seen() <= 360);
    await pc.pass(6000);
    assert.notEqual(pc.card, OFF);
    assert.equal(await pc.poll(), WAITING);
    assert.equal(pc.receiver.heldFor, 0);
    pc.end();
  }
});

test('whenever it is switched on, it gets through at once and its level is never the old one', async (t) => {
  for (let at = 0; at < 2100; at += 71) {
    const pc = setUp(t, { level: 37 });
    await pc.poll();
    await pc.held();
    await pc.pass(at);
    pc.card = null;
    const linked = 100 + (at % 5) * 120;
    pc.receiver.switchOn({ level: 41, linked, measured: 500 });
    const took = await pc.seen();
    assert.ok(took < 1150, `switched on at ${at}: ${took} ms`);
    // The one moment in a round when nobody holds it.
    if (pc.card !== 41) assert.deepEqual([pc.card, took < linked + 220], [null, true], `switched on at ${at}`);
    await pc.pass(6000);
    assert.equal(await pc.poll(), WAITING);
    assert.equal(pc.receiver.held, false);
    pc.end();
  }
});

test('the level is the same as last time, and nothing else about the controller changes either', async (t) => {
  const pc = setUp(t, { level: 38 });
  await pc.poll();
  await pc.held();
  pc.receiver.switchOn({ level: 38, measured: 0 });
  await pc.seen();
  assert.equal(pc.card, 38);
});

test('a receiver that is held but passes nothing on is noticed by its level', async (t) => {
  for (const at of [0, 250, 900, 1400, 1700, 1900]) {
    const pc = setUp(t, { level: 38, passes: false });
    await pc.poll();
    await pc.held();
    await pc.pass(at);
    pc.card = null;
    pc.receiver.switchOn({ level: 41 });
    assert.ok(await pc.seen() < 1500);
    if (at < 1500) { // later it gets through first, at the end of the round
      assert.equal(pc.card, 41, `switched on at ${at}`);
      assert.match(pc.logged().at(-1), /noticed by its level/);
    }
    pc.end();
  }
});

test('nothing at all shows that it came on: it gets through at the end of the round', async (t) => {
  for (let at = 0; at < 2000; at += 130) {
    const pc = setUp(t, { level: 38, passes: false });
    await pc.poll();
    await pc.held();
    await pc.pass(at);
    pc.receiver.switchOn({ level: 38, measured: 0 });
    assert.ok(await pc.seen() < 2500);
    assert.equal(pc.receiver.held, false);
    pc.end();
  }
});

test('what the receiver still has from the time before is not taken for the level', async (t) => {
  for (const stale of [20, 100, 250]) {
    const pc = setUp(t, { level: 38 });
    await pc.poll();
    await pc.held();
    pc.card = null;
    pc.receiver.switchOn({ level: 41, stale });
    await pc.seen();
    assert.equal(pc.card, 41, `${stale} ms`);
    pc.end();
  }
});

test('switched on in D mode it is let go just the same', async (t) => {
  const pc = setUp(t, { level: 37 });
  await pc.poll();
  await pc.held();
  pc.receiver.switchOn({ level: 41, mode: 'd' });
  assert.ok(await pc.seen() < 850);
  assert.equal(pc.receiver.is, 'd');
  assert.equal(pc.receiver.held, false);
  assert.equal(pc.card, 41);
});

test('whenever the app wants to end, the receiver is let go in time', async (t) => {
  for (const on of [null, 0, 400]) {
    for (let at = 0; at < (on === null ? 2100 : 700); at += 53) {
      const pc = setUp(t, { level: 37 });
      await pc.poll();
      await pc.held();
      if (on !== null) pc.receiver.switchOn({ level: 41, linked: 50, measured: 50 + on });
      await pc.pass(at);
      pc.driver.onEvent((event) => pc.events.push(event)); // no more polls, the app is ending
      const { ms } = await pc.wait(pc.driver.letGo());
      assert.ok(ms <= 700, `at ${at}: ${ms} ms`);
      assert.equal(pc.receiver.held, false, `at ${at}`);
      const { length } = pc.receiver.writes;
      await pc.pass(3000, 100);
      assert.equal(pc.receiver.writes.length, length);
      assert.equal(pc.watching().at(-1), null);
      if (on !== null) assert.equal(pc.receiver.is, 'x');
      pc.end();
    }
  }
});

test('nor does a moment in which it can\'t be told keep the app from letting go', async (t) => {
  const pc = setUp(t, { level: 37 });
  await pc.poll();
  await pc.held();
  const trouble = Date.now() + 150;
  pc.receiver.refuse = () => Date.now() < trouble;
  assert.ok((await pc.wait(pc.driver.letGo())).ms < 400);
  assert.equal(pc.receiver.held, false);
});

test('at other times it ends at once too, and the next poll starts it again without giving out an old level', async (t) => {
  const pc = setUp(t, { level: 37 });
  assert.equal(await pc.poll(), 37);
  await pc.pass(20000, 1000);
  assert.ok((await pc.wait(pc.driver.letGo())).ms < 120);
  await pc.pass(60000, 1000);
  assert.equal(pc.receiver.heldFor, 0);
  assert.deepEqual(pc.watching(), ['a', null]);
  assert.equal(await pc.poll(), OFF);
  assert.deepEqual(pc.watching(), ['a', null, 'a']);
  assert.ok(await pc.held() >= 34000);
  pc.receiver.switchOn({ level: 41 });
  await pc.seen();
  assert.equal(pc.card, 41);
  await pc.pass(10000, 100);
  assert.ok((await pc.wait(pc.driver.letGo())).ms < 10); // while it is on
  assert.equal(await pc.poll(), WAITING);
});

test('a poll at the very moment it is told to let go', async (t) => {
  for (let at = 0; at < 300; at += 7) {
    const pc = setUp(t, { level: 37 });
    await pc.poll();
    await pc.held();
    await pc.pass(at);
    const done = pc.driver.letGo();
    assert.equal(await pc.poll(), OFF);
    await pc.wait(done);
    assert.equal(pc.receiver.held, false);
    assert.equal(pc.watching().at(-1), 'a'); // the poll has started it again, so it has to be told again
    await pc.wait(pc.driver.letGo());
    assert.equal(pc.watching().at(-1), null);
    pc.end();
  }
});

test('a receiver that an app left held is let go by the next one', async (t) => {
  for (const how of ['poll', 'told']) {
    const pc = setUp(t, { level: 37 });
    await pc.poll();
    await pc.held();
    pc.driver.kill();
    await pc.pass(5000);
    assert.equal(pc.receiver.held, true);
    pc.receiver.switchOn({ level: 41, linked: 5000 });
    pc.restart();
    if (how === 'poll') await pc.poll(); else await pc.wait(pc.driver.letGo('a'));
    assert.equal(pc.receiver.held, false);
    assert.ok(await pc.seen(6000) < 5250);
    pc.end();
  }
});

test('no level however long it waits: the controller gets through within seconds, and after three times at once', async (t) => {
  const pc = setUp(t, { level: 37 });
  await pc.poll();
  for (let i = 0; i < 3; i++) {
    await pc.held();
    pc.receiver.switchOn({ level: 41, measured: Infinity });
    assert.ok(await pc.seen() < 2500);
    await pc.pass(10000, 100);
    assert.equal(await pc.poll(), WAITING);
    pc.receiver.switchOff();
    await pc.pass(3000);
  }
  const { heldFor } = pc.receiver;
  await pc.pass(60000, 1000);
  pc.receiver.switchOn({ level: 41, measured: Infinity });
  assert.ok(await pc.seen() <= 360);
  assert.equal(pc.receiver.heldFor, heldFor);
  await pc.pass(10000, 100);
  pc.receiver.switchOff();
  await pc.pass(3000);
  pc.driver.forget(); // a Refresh by hand tries it again
  await pc.pass(65000, 1000);
  await pc.held();
});

test('only what goes wrong three times in a row counts', async (t) => {
  const pc = setUp(t, { level: 37 });
  await pc.poll();
  for (const measured of [Infinity, Infinity, 500, Infinity, Infinity, 500]) {
    await pc.held();
    pc.card = null;
    pc.receiver.switchOn({ level: 41, measured });
    await pc.seen();
    await pc.pass(10000, 100);
    assert.equal(pc.card, measured === 500 ? 41 : WAITING);
    pc.receiver.switchOff();
    await pc.pass(3000);
  }
});

test('pulling the receiver out and in again is not giving up', async (t) => {
  const pc = setUp(t, { level: 37 });
  await pc.poll();
  for (let i = 0; i < 5; i++) {
    await pc.held();
    pc.receiver.held = false;
    pc.receiver.become('idle');
    await pc.pass(3000);
    assert.equal(await pc.poll(), OFF);
  }
  await pc.held();
  assert.ok(!pc.logged().some((text) => text.startsWith('is on')));
});

test('the PC wakes up and its devices are gone for a second or two: that is not switching on', async (t) => {
  const pc = setUp(t, { level: 37 });
  await pc.poll();
  for (const gone of [700, 1200, 1900]) {
    await pc.held();
    pc.receiver.held = false;
    pc.receiver.become('idle', gone);
    await pc.pass(4000);
    assert.equal(await pc.poll(), OFF);
  }
  assert.ok(!pc.logged().some((text) => text.startsWith('is on')), `${pc.logged()}`);
});

test('when it can\'t be told to let go for a while, it is told as soon as it can', async (t) => {
  const pc = setUp(t, { level: 37 });
  await pc.poll();
  await pc.held();
  const trouble = Date.now() + 7000;
  pc.receiver.refuse = () => Date.now() < trouble;
  await pc.pass(6900);
  assert.equal(pc.receiver.held, true);
  pc.receiver.switchOn({ level: 41 });
  assert.ok(await pc.seen() < 1600);
  assert.equal(pc.receiver.held, false);
});

test('a receiver that says nothing after the PC slept is not held, however often that happens', async (t) => {
  const pc = setUp(t, { level: 37 });
  await pc.poll();
  for (const level of [41, 40, 39, 38]) {
    await pc.held();
    pc.receiver.ready = false;
    await pc.pass(9000);
    const { heldFor } = pc.receiver;
    assert.equal(pc.receiver.held, false);
    assert.equal(await pc.poll(), 'controller is not answering');
    await pc.pass(120000, 1000);
    assert.equal(pc.receiver.heldFor, heldFor);
    pc.receiver.switchOn({ level });
    assert.ok(await pc.seen() <= 360);
    await pc.pass(5000);
    assert.equal(await pc.poll(), WAITING);
    pc.receiver.switchOff(); // which makes it talk again
    await pc.pass(3000);
    assert.equal(pc.card, level);
  }
  assert.ok(pc.logged().length <= 1 + 4 * 6, `${pc.logged().length} lines`);
});

test('a receiver that doesn\'t know the command is only asked for its level', async (t) => {
  const pc = setUp(t, { level: 37, hold: false });
  assert.equal(await pc.poll(), 37);
  await pc.pass(120000, 1000);
  assert.equal(await pc.poll(), OFF);
  pc.receiver.switchOn({ level: 41 });
  assert.ok(await pc.seen() <= 360);
  await pc.pass(5000);
  pc.receiver.switchOff();
  await pc.pass(3000);
  assert.equal(pc.card, 41);
});

test('another program that talks to the receiver has it for itself, and what is left from it does no harm', async (t) => {
  const pc = setUp(t, { level: 37 });
  await pc.poll();
  await pc.pass(20000, 1000);
  pc.receiver.say(pad([0x02, 0x22, 0x6c])); // the answer to something it asked
  await pc.held();
  await pc.pass(500);
  pc.receiver.say(pad([0x02, 0x22, 0x6c]));
  await pc.pass(50);
  assert.equal(pc.receiver.held, false);
  await pc.pass(30000, 1000);
  assert.equal(pc.receiver.held, false);
  await pc.held(); // it is quiet now
  assert.equal(pc.logged().filter((text) => /another program/.test(text)).length, 1);
});

test('two receivers are never held: nobody could say whose controller came on', async (t) => {
  const pc = setUp(t, { level: 37 }, { b: { level: 39 } });
  assert.equal(await pc.poll(0), 37);
  assert.equal(await pc.poll(1), 39);
  await pc.pass(60000, 1000);
  assert.deepEqual([await pc.poll(0), await pc.poll(1)], [OFF, OFF]);
  assert.equal(pc.receiver.heldFor + pc.receivers.b.heldFor, 0);
  assert.deepEqual(pc.watching(), []);
});

test('a second one is plugged in: the first is let go, and a second controller doesn\'t get its level', async (t) => {
  const pc = setUp(t, { level: 37 });
  await pc.poll();
  await pc.held();
  pc.receiver.switchOn({ level: 41 });
  await pc.seen();
  const b = new Receiver({ level: 39 });
  b.is = 'x';
  pc.receivers.b = b;
  pc.scan();
  pc.driver.forget();
  assert.deepEqual([await pc.poll(0), await pc.poll(1)], [WAITING, WAITING]);
  assert.equal(pc.watching().at(-1), null);
  clearInterval(b.clock);
});

test('plugged in somewhere else, it is followed there', async (t) => {
  const pc = setUp(t, { level: 37 });
  await pc.poll();
  await pc.held();
  delete pc.receivers.a;
  await pc.pass(300);
  pc.receiver.held = false;
  pc.receivers.c = pc.receiver;
  for (const h of pc.receiver.handles) h.die();
  pc.receiver.handles.clear();
  pc.scan();
  assert.equal(await pc.poll(), OFF); // the level is the one it had
  assert.deepEqual(pc.watching(), ['a', null, 'c']);
  await pc.held();
  pc.receiver.switchOn({ level: 41 });
  await pc.seen();
  assert.equal(pc.card, 41);
});

test('a level nobody has taken for ten minutes is no news any more', async (t) => {
  const pc = setUp(t, { level: 37 });
  await pc.poll();
  await pc.held();
  pc.driver.onEvent(() => {}); // a calibration scan, say, keeps the app from reading the card
  pc.receiver.switchOn({ level: 41 });
  await pc.seen();
  await pc.pass(11 * 60000, 1000);
  assert.equal(await pc.poll(), WAITING);
});

test('whatever gets lost or fails on the way, the controller gets through and the receiver is let go', async (t) => {
  let seed = 7;
  const random = () => { seed = (seed * 48271) % 2147483647; return seed / 2147483647; };
  let caught = 0;
  let rounds = 0;
  for (let run = 0; run < 8; run++) {
    const trouble = (run % 4) * 0.1;
    const pc = setUp(t, { level: 37, mute: () => random() < trouble, refuse: () => random() < trouble / 3 });
    await pc.poll();
    for (let i = 0; i < 3; i++) {
      await pc.pass(36000, 500);
      await pc.pass(Math.floor(random() * 4000));
      const level = 38 + i;
      pc.card = null;
      pc.receiver.switchOn({ level, linked: Math.floor(random() * 800), measured: 500 });
      const told = random() < 0.2;
      if (told) { await pc.pass(Math.floor(random() * 1000)); await pc.wait(pc.driver.letGo()); }
      await pc.seen(5000);
      await pc.pass(800);
      assert.equal(pc.receiver.held, false);
      if (!trouble && !told) { rounds += 1; if (pc.card === level) caught += 1; }
      await pc.pass(8000);
      const now = await pc.poll();
      assert.ok([WAITING, level].includes(now), `${now}`);
      const { length } = pc.receiver.writes;
      pc.card = null;
      pc.receiver.switchOff();
      await pc.pass(9000);
      assert.ok([level, null, 'controller is not answering'].includes(pc.card), `${pc.card}`);
      assert.ok(pc.receiver.writes.length > length);
      await pc.poll();
    }
    pc.end();
  }
  assert.ok(caught >= rounds - 1, `${caught} of ${rounds}`); // it may come on just as nobody holds the receiver
});

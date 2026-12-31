'use strict';
// For the tests of ultimate-24g.js: an 8BitDo Ultimate 2.4G and its receiver, which does what the firmware did in an
// emulator, on a simulated clock. The driver runs with the real session.js against it.
const assert = require('node:assert');
const Module = require('node:module');
const path = require('node:path');

const VID = 0x2dc8;
const IDS = { x: 0x3106, d: 0x3013, idle: 0x3109 };
const pad = (f, n = 64) => [...f, ...new Array(n - f.length).fill(0)];
const HOLD = pad([0x81, 0x01, 0x66, 0xaa, 0x63]);
const LET_GO = pad([0x81, 0x00, 0x66, 0xaa, 0x63]);
const REQUEST = pad([0x81, 0x05, 0x00, 0x40]);
const ALLOWED = new Set([HOLD, LET_GO, REQUEST].map(String));
const STREAM = pad([0x01, 0x0f, 0x7f, 0x7f, 0x7f, 0x7f], 12); // sticks and buttons, in D mode all the time
const START = 1_000_000_000_000;

// 6 ms after a controller is there the receiver becomes what the controller is, unless it is held: then it
// passes on what the controller sends, the same thing at most 40 times. USB is gone for 200 ms in between.
// hold: false: it doesn't know the command. passes: false: held, it keeps what the controller sends to itself.
// mute(), refuse(): true when this answer gets lost, or when it can't be written to.
class Receiver {
  constructor({ level = 37, hold = true, ready = true, passes = true, mute = () => false, refuse = () => false } = {}) {
    Object.assign(this, { is: 'idle', held: false, last: [0x80, 2, 1, level], hold, ready, passes, mute, refuse });
    Object.assign(this, { passed: null, times: 0, pad: null, linked: false, writes: [], handles: new Set(), heldFor: 0, seenAt: null });
    this.clock = setInterval(() => this.tick(), 2);
  }
  // measured: ms after which it knows its voltage; linked: ms after which the receiver hears it, and for stale ms more
  // what it has is from the time before
  switchOn({ level, mode = 'x', linked = 150, measured = 500, stale = 2 }) {
    this.pad = { level, mode, linked: Date.now() + linked, measured: Date.now() + measured, news: Date.now() + linked + stale, on: Date.now() };
    this.seenAt = null;
  }
  switchOff() { this.pad = null; this.linked = false; if (this.is !== 'idle') this.become('idle'); }
  become(is, gone = 200) {
    this.is = null;
    for (const h of this.handles) h.die();
    this.handles.clear();
    setTimeout(() => { this.is = is; if (is !== 'idle') this.seenAt = Date.now(); else { this.ready = true; this.passed = null; } }, gone);
  }
  tick() {
    if (this.held) this.heldFor += 2;
    const { pad: p } = this;
    if (p && Date.now() >= p.linked) {
      this.linked = true;
      if (Date.now() >= p.news) this.last = [0x80, p.mode === 'x' ? 2 : 4, 1, Date.now() >= p.measured ? p.level : 0, 0, Math.floor(Date.now() / 400) % 3];
    }
    if (this.is === 'd') this.say(STREAM);
    if (!this.linked || this.is !== 'idle' || Date.now() % 6 >= 2) return;
    if (!this.held) { this.become(p.mode); return; }
    if (!this.ready || !this.passes) return;
    this.times = `${this.passed}` === `${this.last}` ? this.times + 1 : 0;
    if (this.times >= 40) return;
    this.passed = this.last;
    this.say(pad([0x02, 0x02, 0x65, ...this.last]));
  }
  say(frame) { for (const h of this.handles) h.give(frame); }
  told(bytes) {
    this.writes.push({ at: Date.now(), bytes });
    assert.ok(ALLOWED.has(String(bytes)), `never to be sent: ${bytes.slice(0, 6)}`);
    if (bytes[1] === 0x05) { if (this.ready && !this.mute(this)) this.later(pad([0x02, 0x41, this.last[3]])); return; }
    assert.equal(this.is, 'idle', 'only the question for the level while a controller is on');
    if (!this.hold) return;
    this.held = bytes[1] === 1;
    if (!this.mute(this)) this.later(pad([0x02, 0x02, 0x63, 1, 2, 3, 4, 5, 6, 0x6c]));
  }
  later(frame) { const { is } = this; setTimeout(() => { if (this.is === is) this.say(frame); }, 3); }
}

// A handle of node-hid: one thing at a time, and a read that runs keeps a write waiting. Once the process it
// belongs to was killed, nothing comes back any more.
const never = new Promise(() => {});
class Handle {
  constructor(receiver, owner) {
    Object.assign(this, { receiver, owner, frames: [], waiting: null, dead: false, tail: Promise.resolve() });
    receiver.handles.add(this);
  }
  one(fn) { const run = this.tail.then(() => (this.owner.killed ? never : fn())); this.tail = run.catch(() => {}); return run; }
  give(frame) {
    if (this.waiting) this.waiting(frame); else { this.frames.push(frame); if (this.frames.length > 64) this.frames.shift(); }
  }
  die() { this.dead = true; if (this.waiting) this.waiting(null); }
  read(ms) {
    return this.one(() => new Promise((done, fail) => {
      const end = (frame) => { clearTimeout(timer); this.waiting = null; if (this.dead) fail(new Error('could not read from HID device')); else done(Buffer.from(frame)); };
      const timer = ms && !this.dead && !this.frames.length ? setTimeout(() => end([]), ms) : undefined;
      if (this.dead || this.frames.length || !ms) end(this.frames.shift() || []); else this.waiting = end;
    }));
  }
  write(bytes) {
    return this.one(async () => {
      if (this.dead || this.receiver.refuse(this.receiver)) throw new Error('Cannot write to hid device');
      this.receiver.told(Array.from(bytes));
      await new Promise((done) => { setTimeout(done, 2); });
      return bytes.length;
    });
  }
  async close() { this.receiver.handles.delete(this); }
}

const main = path.join(__dirname, '..', 'src', 'main', 'hid');
// A reader process of its own: nothing in it is left from another one.
function reader(receivers, opened) {
  const owner = { killed: false };
  const open = async (where) => {
    if (owner.killed) return never;
    opened.add(where);
    const [name, mode = 'idle'] = where.split('-');
    const r = receivers[name];
    assert.notEqual(mode, 'x', 'nothing is ever sent to an Xbox controller');
    if (!r || r.is !== mode) throw new Error(`cannot open device with path ${where}`);
    return new Handle(r, owner);
  };
  const files = ['session.js', 'drivers/exchange.js', 'drivers/ultimate-24g.js'].map((f) => path.join(main, f));
  const kept = files.map((f) => [f, require.cache[f]]);
  for (const f of files) delete require.cache[f];
  const load = Module._load;
  Module._load = function (request, ...rest) { return request === 'node-hid' ? { HIDAsync: { open } } : load.call(this, request, ...rest); };
  try { return { ...require(files[2]), kill: () => { owner.killed = true; } }; } finally {
    Module._load = load;
    for (const [f, m] of kept) if (m) require.cache[f] = m; else delete require.cache[f];
  }
}

// As Windows lists them (HaloBattery #759): no serial for the Xbox pad, one serial for the other two.
const device = (is, where = 'a') => ({
  id: `${VID}:${IDS[is]}:${is === 'x' ? '~' : ''}${where}`, vendorId: VID, productId: IDS[is],
  manufacturer: is === 'x' ? 'Microsoft' : '8BitDo', serialNumber: is === 'x' ? '' : `S${where}`,
  product: { idle: 'IDLE', d: '8BitDo Ultimate wireless Controller for PC', x: 'Controller (8BitDo Ultimate wireless Controller for PC)' }[is],
  channels: [{ path: is === 'idle' ? where : `${where}-${is}`, usagePage: is === 'idle' ? 0xffa0 : 1, usage: is === 'idle' ? 1 : 5, interface: 0 }],
});

const WAITING = 'waiting for device to report';
const OFF = 'controller is off';
const flush = () => new Promise((r) => setImmediate(r));

// One receiver, one reader and a clock. more: other receivers on the same PC. The device list stays the one from the
// start unless a test makes a new one with scan(), because on a real PC it can be minutes old too.
function setUp(t, options, more = {}) {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout', 'setInterval'], now: START });
  const receiver = new Receiver(options);
  const receivers = { a: receiver, ...Object.fromEntries(Object.entries(more).map(([k, o]) => [k, new Receiver(o)])) };
  const take = async (which) => {
    try { return (await pc.driver.readBattery(structuredClone(pc.devices[which]))).voltageMv / 100; } catch (e) { return e.message; }
  };
  const pc = {
    receiver, receivers, opened: new Set(), events: [], scans: 0,
    listsAfter: 0, // how long Windows takes to list a controller that came on
    card: null, // what it got at the last news, as in receiver-watch.js
    restart: () => {
      pc.driver = reader(receivers, pc.opened);
      pc.driver.onEvent((event) => { pc.events.push(event); if (event.news) take(0).then((got) => { pc.card = got; }); });
      pc.scan();
    },
    scan: () => {
      pc.scans += 1;
      const listed = (r) => r.is && (r.is === 'idle' || Date.now() - r.seenAt >= pc.listsAfter);
      pc.devices = pc.driver.describe(Object.entries(receivers).filter(([, r]) => listed(r)).map(([where, r]) => device(r.is, where)));
      return pc.devices;
    },
    pass: async (ms, step = 2) => { for (let left = ms; left > 0; left -= step) { t.mock.timers.tick(Math.min(step, left)); await flush(); } },
    // Runs the clock until it is done.
    wait: async (promise, limit = 30000) => {
      let result = null;
      promise.then((value) => { result = { value }; }, (error) => { result = { error }; });
      for (let ms = 0; ; ms += 2) {
        await flush();
        if (result) return { ...result, ms };
        assert.ok(ms < limit, 'it takes too long');
        t.mock.timers.tick(2);
      }
    },
    // What a poll gets for the card: a level, or the reason why not. The poller makes a new list for this error.
    poll: async (which = 0) => {
      const { value } = await pc.wait(take(which));
      if (!/^cannot open/.test(value)) return value;
      pc.scan();
      return (await pc.wait(take(which))).value;
    },
    // Until the receiver is held; its light has to go out before that.
    held: async () => {
      const from = Date.now();
      while (!receiver.held) { assert.ok(Date.now() - from < 45000, 'it is not held'); await pc.pass(100, 100); }
      return Date.now() - from;
    },
    // Until Windows sees the controller; how long that took after it was switched on. A moment later the app knows too.
    seen: async (limit = 4000) => {
      for (let ms = 0; receiver.seenAt === null; ms += 2) { assert.ok(ms < limit, 'the controller did not get through'); await pc.pass(2); }
      const took = receiver.seenAt - receiver.pad.on;
      await pc.pass(100);
      return took;
    },
    logged: () => pc.events.filter((e) => e.log).map((e) => e.log),
    watching: () => pc.events.filter((e) => 'watching' in e).map((e) => e.watching),
    end: () => { for (const r of Object.values(receivers)) clearInterval(r.clock); t.mock.timers.reset(); },
  };
  pc.restart();
  return pc;
}

module.exports = { setUp, Receiver, device, pad, flush, WAITING, OFF };

// 8BitDo Ultimate 2.4G, first generation (81HA), over its own receiver.
//
// The controller sends its battery voltage along with everything else it sends, and the receiver keeps
// the last one. Whether it can be asked for depends on what the receiver is to the PC at that moment:
//
//   2dc8:3106  controller in X mode: an Xbox 360 controller to Windows, with nothing to ask
//   2dc8:3013  controller in D mode over 2.4G: a game pad that answers
//   2dc8:3109  no controller there (off, asleep, on its cable or on Bluetooth): it calls itself "IDLE",
//              answers, and still has the last level, or 0 when none came since it got power
//
// So a controller played in X mode gives its level when it is switched off, and also when it is switched on,
// because the receiver is told to wait with turning into an Xbox controller. The device list shows neither before
// it is made again, which can take minutes, so the receiver is followed from here (see "Following" below).
// The receiver answers by itself, nothing goes over the air:
//
//   81 05 00 40      ->  02 41 <battery voltage in tenths of a volt, rounded down>
//   81 01 66 aa 63   ->  02 02 63 ...   hold: stay IDLE when the controller comes, and pass on what it sends
//   81 00 66 aa 63   ->  02 02 63 ...   let go
//
// The same channel takes commands that erase the receiver's flash, start its update mode or write another
// pairing, so nothing but these three is ever sent there, and nothing at all while a controller is on in X mode.
// All of it was read from 8BitDo's firmware (receiver 1.05, 1.06, 1.07, 1.08 and 1.10, controller 2.03 and 2.04),
// and holding was first tried by running those receiver versions in an emulator. Since then it runs on real hardware.
const { exchange, pad, fromVoltage } = require('./exchange');
const session = require('../session');

const EIGHTBITDO = 0x2dc8;
const X_MODE = 0x3106;
const D_MODE = 0x3013;
const IDLE = 0x3109;
const NAME = '8BitDo Ultimate 2.4G Controller';
// Other 8BitDo controllers use 3106 too. This one is "Controller (8BitDo Ultimate wireless Controller for PC)".
const NAMED = /8bitdo ultimate (wireless|2\.4g) controller/i;

const REQUEST = pad([0x81, 0x05, 0x00, 0x40], 64);
const HOLD = pad([0x81, 0x01, 0x66, 0xaa, 0x63], 64);
const LET_GO = pad([0x81, 0x00, 0x66, 0xaa, 0x63], 64);
const LOWEST = 28; // 2.8 V, below what the controller still runs on
const HIGHEST = 44;
const ANSWER_MS = 700;
const TRIES = 3;
const RETRY_MS = 100;
const SAMPLES = 3; // vibration pulls the voltage down for a moment
const SAMPLE_GAP_MS = 300;

// A Li-ion cell's level by its voltage, the same curve as in hidpp.js. The real voltage lies anywhere in
// the 0.1 V above the number, so the middle of it is taken: 4.1 V is 97 %, 3.9 V 75 %, 3.8 V 55 %, 3.7 V
// 27 %, 3.6 V 8 %. The controller's light blinks red from 3.4 V down.
const CELL_CURVE = [[4190, 100], [4060, 90], [3980, 80], [3920, 70], [3870, 60], [3830, 50], [3790, 40], [3760, 30], [3730, 20], [3690, 10], [3500, 0]];
const reading = (tenths) => ({
  capacity: Math.max(1, fromVoltage(tenths * 100 + 50, CELL_CURVE)),
  charging: false, // the controller doesn't tell the receiver
  voltageMv: tenths * 100,
});

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const channelOf = (d, usagePage, usage) => d.channels.find((c) => c.usagePage === usagePage && c.usage === usage) || null;
const idleChannel = (d) => channelOf(d, 0xffa0, 0x01);
const padChannel = (d) => channelOf(d, 0x0001, 0x05);

function matches(d) {
  if (d.vendorId !== EIGHTBITDO) return false;
  if (d.productId === X_MODE) return NAMED.test(d.product || '');
  if (d.productId === D_MODE) return !!(idleChannel(d) || padChannel(d));
  return d.productId === IDLE && !!idleChannel(d);
}

// What the main process is told (receiver-watch.js), as an object with some of these:
//   watching  the receiver that may be held from now on, null once it no longer will be
//   receiver  its path while the controller is off, for the next worker
//   news      true: the card can be read again now, there is something new
//   log       a line for the log
let emit = () => {};

let several = false; // an Xbox controller doesn't say which receiver it belongs to
let listedAt = -Infinity;
let receiver = null; // the path the receiver has while it is IDLE

// Called with every device list. The receiver gets one name whatever it is at the moment. A controller on its
// own cable in X mode is a 3106 as well; the receiver is there too then, as idle, and the level it has is an
// old one.
function describe(devices) {
  const ours = devices.filter(matches);
  const idle = ours.filter(idleChannel);
  several = ours.length > 1;
  listedAt = Date.now();
  if (idle.length && !several) learn(idleChannel(idle[0]).path);
  for (const d of ours) {
    d.product = NAME;
    if (d.productId === X_MODE && idle.length) d.onCable = true;
  }
  return devices;
}

function learn(path) {
  if (path === receiver) return;
  receiver = path;
  emit({ receiver });
}

function parse(f) {
  if (f.length < 3 || f[0] !== 0x02 || f[1] !== 0x41) return null;
  return f[2] === 0 || (f[2] >= LOWEST && f[2] <= HIGHEST) ? { tenths: f[2] } : null;
}

// Asked again after a lost answer, and after an error: the handle may be from before the receiver last
// changed what it is, and session.js has dropped it then.
async function insist(channel, request, accept, timeoutMs) {
  for (let left = TRIES - 1; ; left--) {
    try { return await exchange(channel, request, accept, timeoutMs); }
    catch (e) { if (!left) throw e; }
    await sleep(RETRY_MS);
  }
}
const ask = async (channel) => (await insist(channel, REQUEST, parse, ANSWER_MS)).tenths;

// ---- Switching on ----
//
// In X mode the receiver turns into an Xbox controller within milliseconds of the controller coming on, too
// soon to ask it anything. Held, it waits until it is let go. So while the controller is off its receiver is
// held, the first level is read when the controller comes on, and then the receiver is let go. Windows sees the
// controller about half a second later than it would have.
//
// As long as the receiver is held Windows can't see the controller at all, and only LET_GO or pulling the
// receiver out ends that. So it is let go
//   - for a moment in every round: whatever goes wrong here, the controller gets through ROUND_MS later;
//   - before the app ends or the PC sleeps, and by the next worker when this one ended (receiver-watch.js,
//     hid-client.js);
//   - before it is asked for the first time, in case the app was killed the last time.
const DARK_MS = 35000; // its light blinks for 30 s after the controller left, but goes on for as long as it is held
const ROUND_MS = 2000;
const GAP_MS = 20; // it looks for the controller every 6 ms
const LISTEN_MS = 100; // letting go waits for the read that is running
const ASK_EVERY_MS = 300;
const SHORT_MS = 300; // for an answer while the controller may be waiting
const AGAIN_MS = 1000;
const STALE_MS = 300; // the first thing passed on can still be from the last time
const MEASURE_MS = 1500; // the controller sends 0 until it has measured, half a second after it came on
const MAX_MISSES = 3; // the controller came on and gave no level, times in a row: then it isn't kept waiting any more

const freed = new Map(); // channel path -> Promise of its LET_GO, for receivers that are not held for certain

const isDone = (f) => (f[0] === 0x02 && f[1] === 0x02 && f[2] === 0x63) || null;
const isController = (f) => f[0] === 0x02 && f[1] === 0x02 && f[2] === 0x65; // 02 02 65 80 <mode> <system> <level> ...
const levelIn = (f) => parse(isController(f) ? [0x02, 0x41, f[6]] : f);

// With the controller there the receiver is gone right after this, and that it can't be opened any more is all
// that comes back. When it is still there but can't be told (the PC is just waking up), it is told again until
// it can. Whatever it was, it is let go once more before it is next asked.
const release = (channel) => insist(channel, LET_GO, isDone, SHORT_MS).catch((e) => {
  freed.delete(channel.path);
  if (/cannot write|could not read/i.test(e.message)) setTimeout(() => free(channel.path), AGAIN_MS); // not "cannot open"
});
function free(path) {
  if (!freed.has(path)) freed.set(path, release({ path }));
  return freed.get(path);
}

// How it was noticed, as soon as the controller is there: the receiver passes on what it sends, and has another
// level than before. Any other answer is for another program, most likely 8BitDo's own, and that one needs the
// receiver for itself.
async function comesOn(channel, watch) {
  const dev = await session.acquire(channel.path);
  let askedAt = Date.now();
  for (const end = Date.now() + ROUND_MS; Date.now() < end && !watch.over;) {
    if (Date.now() - askedAt >= ASK_EVERY_MS) {
      askedAt = Date.now();
      await session.write(channel.path, dev, REQUEST);
    }
    const frame = await session.read(channel.path, dev, LISTEN_MS);
    if (isController(frame)) return 'its reports';
    const level = parse(frame);
    if (level && level.tenths !== watch.tenths) return 'its level';
    if (frame[0] === 0x02 && !level && !isDone(frame)) throw new Error('another program is using the receiver');
  }
  return null;
}

async function firstLevel(channel, watch) {
  const end = Date.now() + MEASURE_MS;
  await sleep(STALE_MS);
  while (Date.now() < end && !watch.over) {
    // An answer can get lost between all that the controller sends.
    const { tenths } = await exchange(channel, REQUEST, levelIn, SHORT_MS).catch(() => ({}));
    if (tenths) return tenths;
    await sleep(GAP_MS);
  }
  return null;
}

// Holds the receiver, round after round, until the controller comes on. Its level then, or null.
async function levelAtStart(channel, watch) {
  while (!watch.over) {
    try {
      watch.held = await insist(channel, HOLD, isDone, SHORT_MS);
      // After the PC slept it may still do as it is told but answer nothing else, and pass nothing on.
      watch.tenths = (await insist(channel, REQUEST, levelIn, SHORT_MS)).tenths;
      watch.noticed = await comesOn(channel, watch);
      if (!watch.noticed) continue;
      const from = Date.now();
      const level = await firstLevel(channel, watch);
      watch.took = Date.now() - from;
      return level;
    } finally {
      await release(channel);
      await sleep(GAP_MS);
    }
  }
  return null;
}

// ---- Following ----
//
// While the controller is off its receiver can be opened under a path that never changes, and while the
// controller is on it can't. Trying is all it takes to tell them apart: it sends nothing and touches no other
// device. So a level is read within seconds of switching off, and at switching on as above, whatever the device
// list says at that moment. This runs from the first time the card is read until the app says that it is over.
const LOOK_MS = 2000; // while the controller is on
const CHECK_MS = 1000; // while it is off and the receiver isn't held
const SETTLE_MS = 1500; // let go, the receiver needs a moment to turn into what the controller is
const ASK_AGAIN_MS = 60000; // while it is off and won't be held

let watch = null; // { path, over, away, held, tenths, noticed, took, said, looked, first, ended, wake }
let isOff = null; // the controller; null: not known yet
let told = null; // the level the receiver had when it was last looked at; 0: none yet, null: it doesn't answer
let news = null; // { tenths, at }, until the card has been read
let misses = 0;

const isGone = (e) => /cannot (open|write)|could not read/i.test(e.message);
const volts = (tenths) => `${(tenths / 10).toFixed(1)} V`;
// Once for each time the controller is off.
const say = (w, text) => { if (!w.said.has(text)) emit({ log: text }); w.said.add(text); };
const pause = (w, ms) => (w.over ? null : new Promise((done) => {
  const timer = setTimeout(done, ms);
  w.wake = () => { clearTimeout(timer); done(); };
}));

// The level, 0 when it has none, null when it doesn't answer, undefined when it isn't there.
async function lookAt(channel) {
  const there = () => session.acquire(channel.path).then(() => null, () => undefined);
  if (await there() === undefined) return undefined;
  await free(channel.path);
  return ask(channel).catch(there); // an error also drops the handle, so this opens it again
}

function wentOff(tenths) {
  const before = isOff;
  if (before && tenths === told) return;
  isOff = true;
  told = tenths;
  if (tenths) news = { tenths, at: Date.now() };
  const level = tenths ? volts(tenths) : tenths === 0 ? 'no level yet' : 'its receiver does not answer';
  emit({ news: before !== null, log: `${before === false ? 'switched off' : 'is off'}, ${level}` });
}

function cameOn(w, tenths) {
  isOff = false;
  if (tenths) { news = { tenths, at: Date.now() }; misses = 0; } else if (w.held) misses += 1;
  const how = w.noticed ? `noticed by ${w.noticed}, let go after ${w.took} ms` : `its receiver was ${w.held ? '' : 'not '}held`;
  emit({ news: true, log: `is on, ${tenths ? volts(tenths) : 'no level'} (${how})` });
  Object.assign(w, { held: false, noticed: null });
  w.said.clear();
}

// Waits for the controller to come on. Resolves with its level when the receiver was held, undefined when the
// receiver is gone, and null when it is time to look again.
async function whileOff(channel, w, hold) {
  try {
    for (const from = Date.now(); !w.over && Date.now() - from < (hold ? DARK_MS : ASK_AGAIN_MS);) {
      await session.read(channel.path, await session.acquire(channel.path), LISTEN_MS);
      await pause(w, CHECK_MS);
    }
    if (w.over || !hold) return null;
    say(w, 'its receiver is held from now on, to catch the level when it comes on');
    return await levelAtStart(channel, w);
  } catch (e) {
    if (isGone(e)) return undefined;
    say(w, `its receiver is let go: ${e.message}`);
    return null;
  }
}

async function follow(w) {
  const channel = { path: w.path };
  while (!w.over) {
    const tenths = await lookAt(channel);
    if (tenths === undefined) {
      w.away += 1;
      // Not at the first look: when the PC wakes up its devices are gone for a moment too.
      if (w.away === 2 && isOff !== false) cameOn(w, null);
      w.looked();
      await pause(w, LOOK_MS);
      continue;
    }
    w.away = 0;
    Object.assign(w, { held: false, noticed: null });
    wentOff(tenths);
    w.looked();
    const level = await whileOff(channel, w, tenths !== null && misses < MAX_MISSES);
    if (level) cameOn(w, level);
    if (level !== undefined) await pause(w, SETTLE_MS);
  }
}

function begin(path) {
  const w = { path, over: false, away: 0, held: false, tenths: 0, noticed: null, took: 0, said: new Set(), wake: () => {} };
  w.first = new Promise((done) => { w.looked = done; });
  watch = w;
  emit({ watching: path });
  w.ended = follow(w).catch((e) => emit({ log: `following its receiver ended: ${e.message}` })).then(() => {
    w.looked();
    if (watch === w) watch = null;
    emit({ watching: null });
  });
}

async function endWatch() {
  const w = watch;
  if (!w) return;
  w.over = true;
  w.wake();
  await w.ended;
}

// For the app, before it ends. path: a receiver that another process was following.
async function letGo(path) {
  await endWatch();
  if (path) await free(path);
}

// ---- Reading ----

const NEW_MS = 10 * 60 * 1000; // a level that no poll has taken for this long is no news any more
const RELIST_MS = 2 * 60 * 1000;
const LIVE_EVERY_MS = 5 * 60 * 1000; // in D mode

// What each receiver last told, so that an old level isn't given out as a new one over and over.
const states = new Map(); // receiver -> { told: tenths or null, live: told in D mode, rises, askedAt }

// Around the edge between two steps the number flickers, and a step is worth up to 28 %. So while the
// controller stays on, a lower level counts once every sample has it, and one step up once two reads in a
// row have it.
function settle(state, samples) {
  const low = Math.min(...samples);
  const high = Math.max(...samples);
  const rose = state.live && low > state.told;
  state.rises = rose ? state.rises + 1 : 0;
  if (!state.live || high < state.told) return high;
  if (rose && (state.rises > 1 || low > state.told + 1)) { state.rises = 0; return low; }
  return state.told;
}

async function readBattery(d) {
  if (d.productId === X_MODE && !d.onCable) states.clear(); // whatever comes next is new
  if (several) await endWatch();
  else if (receiver) {
    while (watch && (watch.over || watch.path !== receiver)) await endWatch();
    if (!watch) begin(receiver);
    await watch.first;
    const fresh = news && Date.now() - news.at < NEW_MS ? news : null;
    news = null;
    if (fresh) return reading(fresh.tenths);
    if (isOff && !watch.away) throw new Error(`controller is ${told === null ? 'not answering' : 'off'}`);
  } else if (Date.now() - listedAt > RELIST_MS) {
    // On since before the app ran, so nobody knows its receiver yet: a new list shows whether it still is.
    throw new Error('cannot open its receiver yet');
  }
  if (d.productId === X_MODE) throw new Error('waiting for device to report');

  // The serial is the same in D mode and off. Without one, both are read for the same card.
  const key = d.serialNumber || d.savedAs || d.id;
  if (!states.has(key)) states.set(key, { told: null, live: false, rises: 0, askedAt: -Infinity });
  const state = states.get(key);

  const idle = idleChannel(d);
  if (idle) {
    if (!several) throw new Error('waiting for device to report'); // the list is old: the controller is on
    await free(idle.path);
    const tenths = await ask(idle);
    const old = !tenths || tenths === state.told;
    Object.assign(state, { told: tenths, live: false });
    if (old) throw new Error('controller is off');
    return reading(tenths);
  }

  if (Date.now() - state.askedAt < LIVE_EVERY_MS) throw new Error('waiting for device to report');
  state.askedAt = Date.now();
  const samples = [await ask(padChannel(d))];
  while (samples.length < SAMPLES) {
    await sleep(SAMPLE_GAP_MS);
    samples.push(await ask(padChannel(d)));
  }
  const tenths = settle(state, samples);
  if (!tenths) throw new Error('waiting for device to report');
  Object.assign(state, { told: tenths, live: true });
  return reading(tenths);
}

// The Add device list and a Refresh by hand: a level at switching off is given once more, so a new card has one too.
function forget() {
  states.clear();
  misses = 0;
  if (isOff && told) news = { tenths: told, at: Date.now() };
}

module.exports = {
  id: 'ultimate24g', hasWiredIdentity: true, matches, readBattery, describe, learn, forget, parse, settle, reading,
  letGo, levelAtStart, idleChannel, onEvent: (fn) => { emit = fn; }, REQUEST, HOLD, LET_GO, NAME,
};

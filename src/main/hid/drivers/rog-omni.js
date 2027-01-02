// ASUS ROG OMNI RECEIVER (0b05:1ace): one 2.4 GHz receiver a ROG mouse and a ROG keyboard can share
// (issues #86 and #424: an Azoth X and an Azoth on it showed "not connected", because only the mouse
// was asked). G-Helper (seerge/g-helper: PeripheralsProvider.cs, Keyboard/Models/Azoth.cs AzothOmni,
// AsusKeyboard.cs ReadBattery, Mouse/AsusMouse.cs) asks each one through its own collection on
// interface 2 of the receiver, all 64-byte reports:
//
//   mi_02&col03  report 3, the mouse:     03 12 07  ->  03 12 07 .. .. <percent> .. .. .. .. <charging != 0>
//   mi_02&col02  report 2, the keyboard:  02 12 01  ->  02 12 01 .. .. .. <percent> .. .. <charging == 1>
//
// A slot with nothing paired, or a device asleep, answers FF AA. Wireless Device Battery Monitor
// (rog_omni.rs, its issue #428) reads both the same way and checked the levels against ASUS's own
// software on a Harpe Ace Aim Lab Edition and an Azoth X. Armoury Crate itself is not read here.
// The mouse is asked first (one card per receiver); the keyboard when no mouse answers with a level.
// The SPEEDNOVA receiver (0b05:1ad0) takes the same two questions, the mouse's on ff01 and the keyboard's on
// ff00: an Azoth 96 HE on it answered 02 12 01 .. 24 = 36 % and the mouse question FF AA (HaloBattery #238).
// Only these two read-only questions are sent. Not confirmed on hardware in Battery Hub yet.
const { exchange, pad } = require('./exchange');

const ASUS = 0x0b05;
const OMNI = 0x1ace;
const SPEEDNOVA = 0x1ad0;
const KD300 = 0x1d54; // the ProArt KD300's shared receiver, the keyboard's question (ASUS Gear Link); not confirmed
const RECEIVERS = [OMNI, SPEEDNOVA, KD300];
const MOUSE = { path: /mi_02&col03/i, page: 0xff01, request: pad([0x03, 0x12, 0x07], 64) };
const KEYBOARD = { path: /mi_02&col02/i, page: 0xff00, request: pad([0x02, 0x12, 0x01], 64) };
const ASLEEP = 'asleep';

// Replies keep their report id at byte 0.
function parseMouse(f) {
  if (f.length < 3 || f[0] !== 0x03) return null;
  if (f[1] === 0xff && f[2] === 0xaa) return ASLEEP;
  if (f.length < 11 || f[1] !== 0x12 || f[2] !== 0x07) return null;
  const charging = f[10] !== 0;
  if (f[5] > 100 || f[5] === 0) return ASLEEP;
  return { capacity: f[5], charging };
}

function parseKeyboard(f) {
  if (f.length < 3 || f[0] !== 0x02) return null;
  if (f[1] === 0xff && f[2] === 0xaa) return ASLEEP;
  if (f.length < 10 || f[1] !== 0x12 || f[2] !== 0x01) return null;
  if (f[6] < 1 || f[6] > 100) return ASLEEP;
  return { capacity: f[6], charging: f[9] === 1 };
}

const vendorChannels = (d) => d.channels.filter((c) => c.usagePage >= 0xff00);

function matches(d) {
  return d.vendorId === ASUS && RECEIVERS.includes(d.productId) && vendorChannels(d).length > 0;
}

// The collection for a slot: the one Windows names mi_02&colNN; failing that (a path without it),
// every vendor collection, since Windows refuses a report id a collection doesn't have.
function candidates(d, slot) {
  const named = vendorChannels(d).filter((c) => (d.productId !== OMNI ? c.usagePage === slot.page : slot.path.test(String(c.path || ''))));
  return named.length ? named : vendorChannels(d);
}

async function ask(d, slot, parse) {
  let lastError = null;
  for (const channel of candidates(d, slot)) {
    try {
      return await exchange(channel, slot.request, parse, 1000);
    } catch (e) {
      lastError = e;
    }
  }
  throw lastError || new Error('no command channel');
}

// Which of the two questions got the answer, per device id: the receiver itself says nothing of what is
// on it, so the poller names the card after it (a keyboard on a SPEEDNOVA receiver is an Azoth 96 HE).
const answeredBy = new Map();

async function readBattery(d) {
  let answered = false;
  for (const [slot, parse] of [[MOUSE, parseMouse], [KEYBOARD, parseKeyboard]]) {
    try {
      const result = await ask(d, slot, parse);
      answered = true;
      if (result !== ASLEEP) { answeredBy.set(d.id, slot === KEYBOARD ? 'keyboard' : 'mouse'); return result; }
    } catch (_) { /* this slot didn't answer; try the other */ }
  }
  // FF AA from both slots: nothing awake on the receiver, which the card shows as turned off.
  throw new Error(answered ? 'device is off' : 'receiver is not answering');
}

// A keyboard on the SPEEDNOVA receiver is the Azoth 96 HE (HaloBattery #238, an owner's own keyboard here).
const SPEEDNOVA_KEYBOARD = 'ROG AZOTH 96 HE';
function onReceiver(d) {
  if (!d || d.vendorId !== ASUS || (d.productId !== OMNI && d.productId !== SPEEDNOVA)) return null;
  const kind = answeredBy.get(d.id);
  if (!kind) return null;
  return { deviceType: kind, product: kind === 'keyboard' && d.productId === SPEEDNOVA ? SPEEDNOVA_KEYBOARD : null };
}

module.exports = { id: 'rog-omni', matches, readBattery, onReceiver, parseMouse, parseKeyboard, ASLEEP };

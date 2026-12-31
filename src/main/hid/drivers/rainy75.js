// WOBKEY Rainy75, first generation, on its 2.4 GHz dongle (320f:5088 "Wireless Gaming Keyboard", issues #65, #363,
// #407) and on its cable (320f:5055). akko.js has their 0xFF1C/0x0092 collection and hands them over, except a dongle
// without VIA's 0xFF60 channel, which is still read there.
//
// OVER THE AIR THE KEYBOARD SENDS NO KEYS WHILE IT ANSWERS. The dongle passes a request on, and from then until
// the dongle has confirmed the answer the keyboard sends the answer and nothing else. When that works it takes a
// few milliseconds. When the answer gets lost, on a desk with several 2.4 GHz receivers for example, it goes on
// for one to two seconds: keys pressed meanwhile come late or not at all, and one that was let go repeats (#363).
// That is from its firmware 1.12, as the maker offers it. A few requests in a row are enough for a keyboard that
// looks dead in the middle of a game, and the PC can't tell that somebody is typing then, because no key arrives.
//
// So reading the battery never sends anything over the air: readBattery gives out what ask() has brought, once,
// and otherwise the card keeps the last level with its age. ask() sends one single request. When it may do that
// is for quiet-keyboard.js to say. On the cable the answer goes out over an endpoint of its own and holds nothing
// up, so there the keyboard is simply read now and then.
//
// The maker offers two kinds of firmware for the keyboard (woblab.cn/col.jsp?id=124):
//
//   for WOBKEY's own driver   answers command 1A: byte 8 is the level, byte 9 is 0 on battery, 1 charging,
//                             2 full. Over the air it goes by byte 3 alone, not by byte 0 or the sum.
//   for VIA                   has no command for the level, over the dongle or the cable. Byte 0 is the
//                             VIA command. On the dongle's 0xFF1C collection that is the id of the key report,
//                             so a request there is typed into the focused window ("filrtuz1", ferloom/Wireless-
//                             Device-Battery-Monitor #1272; #363 saw letters typed too).
//
// Nothing tells from outside which one the keyboard runs. So the dongle is only ever asked on VIA's own channel
// 0xFF60/0x0061, where no answer can be a key press, with a request that means something to both:
//
//   12 00 00 1A 06 00 ...   own driver: 12 00 00 1A 06 00 00 00 <level> <state>
//                           VIA:        12 00 00 1A, then the first 26 bytes of its key map
const { exchange, pad } = require('./exchange');

const TELINK = 0x320f;
const DONGLE = 0x5088;
const CABLE = 0x5055;
const ASK = pad([0x00, 0x12, 0x00, 0x00, 0x1a, 0x06], 33); // report id 0, then VIA's 32 bytes
const ASK_SUMMED = pad([0x04, 0x20, 0x00, 0x1a, 0x06], 8);
const ASK_PLAIN = pad([0x04, 0x00, 0x00, 0x1a, 0x06], 8);

const ANSWER_MS = 2500; // the dongle holds a request for a second at most, then the answer may need a few tries
const GAP_MS = 2800; // that second, and the longest a lost answer holds the keys up: never another request before
const NEW_MS = 10 * 60 * 1000; // an answer nobody has taken for this long is no news any more
const CABLE_EVERY_MS = 5 * 60 * 1000;

const channelOf = (d, usagePage, usage) => d.channels.find((c) => c.usagePage === usagePage && c.usage === usage) || null;
const ownChannel = (d) => channelOf(d, 0xff1c, 0x92);
const viaChannel = (d) => channelOf(d, 0xff60, 0x61);
const is = (d) => d.vendorId === TELINK && (d.productId === CABLE || (d.productId === DONGLE && !!viaChannel(d)))
  && !!ownChannel(d) && !/mouse|mice/i.test(d.product || '');

const noLevel = (over) => new Error(`keyboard gives no battery level over its ${over}`);
const nothingNew = () => new Error('waiting for device to report');

function levelIn(f) {
  if (!(f[8] >= 1 && f[8] <= 100)) return null;
  return { capacity: f[8], charging: (f[9] === 1 || f[9] === 2) && f[8] < 100 };
}

// 0xFF1C, on the cable. Byte 7 is FF or FE when the command was refused.
function parseOwn(f) {
  return f.length >= 10 && f[0] === 0x04 && f[3] === 0x1a && f[7] < 0xfe ? levelIn(f) : null;
}

// VIA's channel. Bytes 4-7 stay as they were sent, unless the keyboard put its key map there or an FF in byte 7
// for a command it doesn't know. The request alone, as some dongles are thought to send it back, says nothing.
function parse(f) {
  if (f.length < 30 || f[0] !== 0x12 || f[1] || f[2] || f[3] !== 0x1a) return null;
  const asSent = (f[4] === 0x06 || !f[4]) && !f[5] && !f[6] && !f[7];
  if (asSent && !f.slice(8, 30).some((b) => b)) return null;
  return asSent && f[4] ? levelIn(f) : { noLevel: true };
}

// This lives in the worker and starts over with it.
let dongle = null; // as the last poll found it
let askedAt = -Infinity;
let answer = null; // what ask() brought, until a poll takes it
let hasLevel = true;
let cableAt = -Infinity; // when it was last asked on the cable
let onCable = null; // and the level it gave
let cableError = null; // or why it gave none
let pollsOff = 0; // polls since the keyboard was last read on its cable

// One request over the air. Resolves with the level, { noLevel: true }, or null when nothing came back.
async function ask() {
  const channel = dongle && viaChannel(dongle);
  if (!channel || Date.now() - askedAt < GAP_MS) return null;
  askedAt = Date.now();
  const once = () => exchange(channel, ASK, parse, ANSWER_MS);
  let got;
  try {
    // A handle from before the PC slept or the dongle was moved can't be written to: nothing was sent then.
    got = await once().catch((e) => { if (/cannot write/i.test(e.message)) return once(); throw e; });
  } catch (e) {
    if (/^timeout/.test(e.message)) return null;
    throw e;
  }
  hasLevel = !got.noLevel;
  answer = got.noLevel ? null : got;
  return got;
}

function readDongle(d) {
  dongle = d;
  pollsOff += 1;
  const fresh = Date.now() - askedAt < NEW_MS ? answer : null;
  answer = null;
  if (fresh) return fresh;
  // While it is on the cable a poll may come here too, so the second time means that the cable is gone. The level
  // from there is the newest one, and the card stops charging.
  if (pollsOff === 2 && onCable) return { ...onCable, charging: false };
  throw hasLevel ? nothingNew() : noLevel('2.4 GHz dongle');
}

// Only the VIA firmware has VIA's channel on the cable.
async function readCable(d) {
  if (pollsOff > 1) onCable = null;
  pollsOff = 0;
  if (Date.now() - cableAt < CABLE_EVERY_MS) throw cableError || nothingNew();
  cableAt = Date.now();
  cableError = null;
  for (const request of [ASK_SUMMED, ASK_PLAIN]) {
    try {
      onCable = await exchange(ownChannel(d), request, parseOwn, 1000);
      return onCable;
    } catch (e) {
      if (!/^timeout/.test(e.message)) throw e;
    }
  }
  cableError = viaChannel(d) ? noLevel('cable') : new Error('keyboard is not answering');
  throw cableError;
}

const readBattery = async (d) => (d.productId === CABLE ? readCable(d) : readDongle(d));

module.exports = { is, readBattery, ask, parse, parseOwn, ASK, ASK_SUMMED, ASK_PLAIN, ANSWER_MS, GAP_MS, CABLE_EVERY_MS };

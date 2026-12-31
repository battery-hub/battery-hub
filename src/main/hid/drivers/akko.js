// Akko 8K receivers, Telink mice and Wobkey keyboards (38ee:0024, 38ee:000f; issues #226, #9) and other mice on the same platform with
// the 0xFF1C/0x0092 collection (Telink 320f:226f in issue #193 sends the same frames). Read from
// Akko's own web driver (driver.akkogear.com), which asks every 5 seconds:
//
//   output report 4: 04 00 00 1A 06 00 00 00 ...  (64 bytes)
//   input report 4:  04 .. .. 1A .. .. .. .. <percent> <charging>
//
// A level of 0 over the receiver means the mouse is off.
const { exchange, pad } = require('./exchange');
const rainy75 = require('./rainy75');

// Eight bytes: hidapi pads a write to the report's real length, and one longer than it fails.
const REQUEST = pad([0x04, 0x00, 0x00, 0x1a, 0x06], 8);
// Wobkey's driver for the Telink mice on the same collection (issues #11, #65, #134, #193) fills in
// bytes 1-2 as the 16-bit sum of the command bytes; Akko's leaves them 0. Telink firmware may want it.
const REQUEST_SUMMED = pad([0x04, 0x20, 0x00, 0x1a, 0x06], 8);
// The form a Telink 320f:226f receiver answered while another program polled it in #193's scan: length 2,
// the sum filled in (04 1C 00 1A 02 -> 04 1c 00 1a 02 00 00 00 5d, level 93). For Telink's own 320f
// receivers, tried after the two above (issue #11). Byte 7 of a reply is the EVision status: FF or FE
// means this form was refused (as in cherry.js and the HUAWEI entry), so the next form is tried.
const REQUEST_SHORT = pad([0x04, 0x1c, 0x00, 0x1a, 0x02], 8);
const TELINK = 0x320f;
// CHERRY MX 3.0S Wireless (046a:00ea dongle, 00e3 cable) asks the same register with 03 .. 55 and the
// sum filled in (HaloBattery cherry.py, from B1Chat/BatteryWatch, on the dongle).
const CHERRY = 0x046a;
const REQUEST_CHERRY = pad([0x04, 0x72, 0x00, 0x1a, 0x03, 0x00, 0x00, 0x55], 8);
// Lenovo Legion M410 (17ef:6198 receiver, 6197 cable): the same register with other lengths (HaloBattery
// lenovo_m410.json, 83 % on hardware).
const LENOVO = 0x17ef;
const LENOVO_M410 = new Set([0x6198, 0x6197]);
const LENOVO_FORMS = [pad([0x04, 0x32, 0x00, 0x1a, 0x18], 8), pad([0x04, 0x52, 0x00, 0x1a, 0x38], 8)];
const channelOf = (d) => d.channels.find((c) => c.usagePage === 0xff1c && c.usage === 0x92);
// Keyboards on this collection, e.g. the Wobkey Rainy75 on its 320f:5088 dongle ("Wireless Gaming
// Keyboard", issues #65, #363, #407). It answers the plain request with the frame below, values
// tracking its battery, but only in narrow windows: an owner timed them on real hardware with the
// keyboard idle (#407): each window is ~0.2 s wide, they come ~1.2 s apart, about 3 in a row, then
// ~2.7 s of silence (a ~5.2 s cycle). One request per read misses ~90 % of the time, and a 60 s poll
// can stay locked on the silent part forever. So a keyboard read asks in short bursts: up to 12 times
// ~150 ms apart (covers one 1.2 s period), and if all miss, waits out the silent stretch and tries one
// more burst (two bursts cover a whole cycle). It stops at the first answer. Only the plain request
// (the summed variant isn't needed), and its silence says "keyboard", not "mouse".
// A keyboard sends no keys while it answers, so a Rainy75 whose dongle also has VIA's 0xFF60 channel is asked
// there, and far less often (rainy75.js, issue #363).
const BURST = 12;
const BURST_STEP_MS = 150;
const timing = { gapMs: 2600 };
const isKeyboard = (d) => /keyboard|kbd/i.test(d.product || '');

// Read by the table instead: Rapoo's VT2 ULTRA V2 and Lofree's Hyzen have their own commands on this collection.
const NOT_AKKO = new Set([0x24ae, 0x388d]);
// Havit MS966WB (320f:2261, cable 222e): the summed form with 02 at byte 32, on the full 64-byte report
// (havit-ms966wb-battery-monitor); FE or FF at byte 3 or 7 of the answer = asleep.
const HAVIT = new Set([0x2261, 0x222e]);
const REQUEST_HAVIT = pad([0x04, 0x20, 0x00, 0x1a, 0x06], 64);
REQUEST_HAVIT[32] = 0x02;
function parseHavit(f) {
  if (f.length >= 10 && f[0] === 0x04 && [f[3], f[7]].some((b) => b === 0xfe || b === 0xff)) return { offline: true };
  return parseReply(f);
}

function matches(logicalDevice) {
  return !NOT_AKKO.has(logicalDevice.vendorId) && !!channelOf(logicalDevice);
}

function parseReply(f) {
  if (f.length < 10 || f[0] !== 0x04 || f[3] !== 0x1a) return null;
  if (f[7] === 0xff || f[7] === 0xfe) return { refused: true };
  if (f[8] > 100) return null; // not a level: keep waiting
  if (f[8] === 0) return { offline: true };
  return { capacity: f[8], charging: f[9] === 1 };
}

async function keyboardBursts(channel, request = REQUEST) {
  for (let round = 0; round < 2; round++) {
    if (round > 0) await new Promise((r) => setTimeout(r, timing.gapMs));
    for (let i = 0; i < BURST; i++) {
      try {
        const r = await exchange(channel, request, parseReply, BURST_STEP_MS);
        if (!r.refused) return r;
      } catch (e) {
        if (!/^timeout/.test(e.message)) throw e;
      }
    }
  }
  throw new Error('timeout waiting for battery response');
}

// Each form in turn until one gives a level. A timeout or a refusal moves on. A 0 ("off") ends it, as
// before, except on Telink's 320f receivers, where the next form may still give the level (issue #11).
async function mouseRead(channel, d) {
  const forms = d.vendorId === CHERRY ? [REQUEST_CHERRY, REQUEST_SUMMED]
    : d.vendorId === LENOVO && LENOVO_M410.has(d.productId) ? LENOVO_FORMS
    : d.vendorId === TELINK ? [REQUEST, REQUEST_SUMMED, REQUEST_SHORT] : [REQUEST, REQUEST_SUMMED];
  let off = null;
  if (d.vendorId === TELINK && HAVIT.has(d.productId)) {
    try {
      const r = await exchange(channel, REQUEST_HAVIT, parseHavit, 2000);
      if (r.capacity) return r;
      off = r; // another maker's mouse on this receiver may still answer the forms below (issue #11)
    } catch (e) {
      if (!/^timeout/.test(e.message)) throw e;
    }
  }
  for (const request of forms) {
    let r;
    try {
      r = await exchange(channel, request, parseReply, 2000);
    } catch (e) {
      if (/^timeout/.test(e.message)) continue;
      throw e;
    }
    if (r.capacity) return r;
    if (r.offline) {
      off = r;
      if (d.vendorId !== TELINK) break;
    }
  }
  if (off) return off;
  throw new Error('timeout waiting for battery response');
}

async function readBattery(logicalDevice) {
  if (rainy75.is(logicalDevice)) return rainy75.readBattery(logicalDevice);
  const channel = channelOf(logicalDevice);
  if (!channel) throw new Error('no command channel');
  const kind = isKeyboard(logicalDevice) ? 'keyboard' : 'mouse';
  let reading;
  try {
    // CHERRY's keyboards (MX-LP 2.1 01b7 / 01b2, PIXIU 75 01e4) take only CHERRY's own form (krisgfx9, on hardware)
    if (kind === 'keyboard') reading = await keyboardBursts(channel, logicalDevice.vendorId === CHERRY ? REQUEST_CHERRY : REQUEST);
    else {
      reading = await mouseRead(channel, logicalDevice);
    }
  } catch (e) {
    if (/^timeout/.test(e.message)) throw new Error(`${kind} is not answering`);
    throw e;
  }
  if (reading.offline) throw new Error(`${kind} is off`);
  return reading;
}

module.exports = { id: 'akko', matches, readBattery, parseReply, isKeyboard, timing, BURST, REQUEST, REQUEST_SUMMED, REQUEST_SHORT, REQUEST_CHERRY };

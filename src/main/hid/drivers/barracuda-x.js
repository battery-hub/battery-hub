// Razer Barracuda X (2022) on its 2.4 GHz dongle (issues #120, #221, #244). The headset is an Airoha
// chip and the dongle a USB bridge to it, so it doesn't speak Razer's usual protocol: it takes Airoha
// "RACE" commands. Mirrored from mehdibouchami/razer-barracuda-x-battery (MIT, src/Protocol.cs), which
// credits KhromotozzDevOut/razer-barracuda-battery-tray for the Macronix framing; HaloBattery reads the
// 0552 the same way and confirmed it on hardware (3822 mV -> 38 %).
//
//   RACE request  50 41 <group> <seq> <body...>
//   RACE reply    50 49 .. .. .. .. .. .. <len lo> <len hi> <group> <0x80|seq> <status> <payload...>
//
//   remote mode   group 0x0E, body 02 E1 01  (only then does the dongle pass commands to the headset;
//                                            in local mode it answers the battery request itself with
//                                            a meaningless value)
//   percent       group 0x08, body 03 21 00 00  reply 50 49 08 .. [10]=21 [11]=01 [12]=len [13]=percent
//   cable         group 0x08, body 03 2A 00 00  reply [10]=2A [11]=01 [13]=01 plugged, 00 not
//   battery       group 0x06, body 01 00 31  reply [13..14] = millivolts, little-endian (fallback)
//   local mode    group 0x0E, body 02 E1 00  always sent on the way out, as Razer's own tool does
//
// Two bridges exist, told apart by product id:
//   0x0552 Macronix: 01 40 enters app mode (answer 01 40 01 01), then 01 80 <len> <race>; replies
//                    01 80 <len> <race frames>.
//   0x0550 YS-Tech:  02 80 <len> <crc lo> <crc hi> <race>, padded to 64 bytes, the CRC-16/XMODEM taken
//                    over the whole report; replies 02 <len> <race frames>. The reference also reads an
//                    'O'/'F' (taken/busy) acknowledgement with HidD_GetInputReport, which node-hid doesn't
//                    have, so here a request that gets no reply is simply sent again.
//
//   0x0555 BlackShark V2 Pro (2023) dongle (issue #503): the YS-Tech frame without the CRC (bytes 3-4 stay
//                    0) and with sequence 0, as Razer Synapse's own headset module sends it (OpenSynapse's
//                    RazerMxicHeadsetProtocol; OpenRazer PR #2862, HaloBattery, blackshark-battery and ferloom
//                    send the same bytes). Remote mode is sent twice, 35 ms apart, without waiting for an
//                    answer, as Synapse does; local mode once on the way out. Captured replies: 21 01 01 4B =
//                    75 %. The dongle also pushes 02 0D 50 49 01 C0 status reports, which don't fit a frame
//                    and are skipped. Not confirmed on hardware yet.
//
//   0x053A / 0x053C Barracuda Pro and Barracuda (2.4) dongles, 0x0539 / 0x053B their cables: the BlackShark's
//                    exchange in the Macronix frame (01 80 <len> <race>, no app mode) with sequence 08. Read on
//                    hardware by HaloBattery (Pro) and a Linux project (2.4); the cable ids are Razer's only.
//   0x0583, 0x0584   newer revisions of those two, and 0x0A49 the BlackShark V2 Pro for Xbox with its switch on
//                    PC: Razer's bundles put them on the BlackShark's class, asked the same way.
//   0x054E           the earlier Barracuda X (2022) dongle, like the 0550 (krisgfx9, on hardware).
//
// The level is the headset's own percentage and charging is its cable flag, both "customer data" GETs
// (group 0x08) answered with op 01 and no 0x80|seq: from nightdevx/barracuda-x-battery (MIT, barracuda.py,
// checked on a 0550) and leag/razer-barracuda (docs/PROTOCOL.md, 0552 captures: GET 21 -> 21 01 01 VV,
// GET 2a -> 2a 01 01 VV; the headset also pushes 21/2a with op 02). Razer's PC software doesn't read this
// headset (its level is in the Razer Audio phone app). When the percentage gets no answer, the voltage is
// read instead and the level taken off a Li-ion curve (checked against Razer's mobile app, 3975 mV =
// 70 %), with charging inferred from several samples: they spread by 12 mV or more, or the lowest is
// 4180 mV or above. Not confirmed on hardware here.
const session = require('../session');

const RAZER = 0x1532;
const MACRONIX = 0x0552;
const YSTECH = 0x0550;
const BLACKSHARK = 0x0555;
const YSTECH_IDS = [YSTECH, 0x054e];
const BLACKSHARK_IDS = [BLACKSHARK, 0x0583, 0x0584, 0x0a49];
const BARRACUDA_PRO_IDS = [0x053a, 0x0539, 0x053c, 0x053b];
const DIRECT_IDS = [...BLACKSHARK_IDS, ...BARRACUDA_PRO_IDS]; // remote mode sent blind, a fixed sequence byte
const PRODUCTS = [MACRONIX, ...YSTECH_IDS, ...DIRECT_IDS];
const fixedSequence = (productId) => (BARRACUDA_PRO_IDS.includes(productId) ? 0x08 : 0x00);
const VENDOR_PAGE = 0xff00;
const REPORT_SIZE = 64;
const REMOTE_MODE = [0x0e, [0x02, 0xe1, 0x01]];
const LOCAL_MODE = [0x0e, [0x02, 0xe1, 0x00]];
const GET_BATTERY = [0x06, [0x01, 0x00, 0x31]];
const PERCENT = 0x21;
const CABLE = 0x2a;
const customGet = (cmd) => [0x08, [0x03, cmd, 0x00, 0x00]];
const SAMPLES = 5;
const SAMPLE_GAP_MS = 300;
const REPLY_TIMEOUT_MS = 800;
const SENDS = 3;
const CHARGE_JITTER_MV = 12;
const CHARGE_VOLTAGE_MV = 4180;
const CURVE = [3300, 3680, 3750, 3790, 3830, 3870, 3910, 3960, 4020, 4080, 4150]; // mV at 0, 10 ... 100 %

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const channelOf = (d) => d.channels.find((c) => c.usagePage === VENDOR_PAGE) || null;

function matches(logicalDevice) {
  return logicalDevice.vendorId === RAZER && PRODUCTS.includes(logicalDevice.productId)
    && !!channelOf(logicalDevice);
}

function crc16Xmodem(bytes) {
  let crc = 0;
  for (const b of bytes) {
    crc ^= b << 8;
    for (let i = 0; i < 8; i++) crc = (crc & 0x8000 ? (crc << 1) ^ 0x1021 : crc << 1) & 0xffff;
  }
  return crc;
}

let sequence = 0;
const nextSequence = () => { sequence = (sequence % 127) + 1; return sequence; };

function frameFor(productId, race) {
  if (productId === MACRONIX) return [0x01, 0x80, race.length, ...race];
  const frame = new Array(REPORT_SIZE).fill(0);
  if (BARRACUDA_PRO_IDS.includes(productId)) {
    [0x01, 0x80, race.length, ...race].forEach((b, i) => { frame[i] = b; });
    return frame;
  }
  frame[0] = 0x02;
  frame[1] = 0x80;
  frame[2] = race.length;
  race.forEach((b, i) => { frame[5 + i] = b; });
  if (BLACKSHARK_IDS.includes(productId)) return frame;
  const crc = crc16Xmodem(frame);
  frame[3] = crc & 0xff;
  frame[4] = crc >> 8;
  return frame;
}

// Which frames answer a request: by default the group and 0x80|seq; a customer-data GET (group 0x08)
// is answered by its command id with op 01 instead.
const answers = (group, seq) => (f) => f[10] === group && f[11] === (0x80 | seq);
const customAnswer = (cmd) => () => (f) => f[2] === 0x08 && f[10] === cmd && f[11] === 0x01;

// One input report can carry several RACE frames back to back (the dongle also sends status events),
// so all of them are walked for the one answering this request.
function findFrame(report, offset, length, match) {
  const end = Math.min(offset + length, report.length);
  for (let pos = offset; pos + 10 <= end;) {
    if (report[pos] !== 0x50 || report[pos + 1] !== 0x49) return null;
    const frameEnd = pos + 10 + (report[pos + 8] | (report[pos + 9] << 8));
    if (frameEnd > end) return null;
    const frame = report.slice(pos, frameEnd);
    if (frame.length >= 13 && match(frame)) return frame;
    pos = frameEnd;
  }
  return null;
}

// The RACE frame in an input report from either bridge, or null.
function replyIn(productId, r, group, seq, match = answers(group, seq)) {
  if (productId === MACRONIX || BARRACUDA_PRO_IDS.includes(productId)) {
    if (r.length < 3 || r[0] !== 0x01 || r[1] !== 0x80) return null;
    return findFrame(r, 3, r[2], match);
  }
  if (r.length < 2 || r[0] !== 0x02) return null;
  return findFrame(r, 2, r[1], match);
}

async function race(channel, dev, productId, [group, body], matchFor = (seq) => answers(group, seq)) {
  const seq = DIRECT_IDS.includes(productId) ? fixedSequence(productId) : nextSequence();
  const match = matchFor(seq);
  const out = frameFor(productId, [0x50, 0x41, group, seq, ...body]);
  for (let send = 0; send < SENDS; send++) {
    await session.write(channel.path, dev, out);
    const deadline = Date.now() + REPLY_TIMEOUT_MS;
    while (Date.now() < deadline) {
      const frame = await session.read(channel.path, dev, Math.max(1, deadline - Date.now()));
      if (!frame.length) break;
      const reply = replyIn(productId, frame, group, seq, match);
      if (reply) return reply;
    }
  }
  return null;
}

async function enterAppMode(channel, dev) {
  await session.write(channel.path, dev, [0x01, 0x40]);
  const deadline = Date.now() + REPLY_TIMEOUT_MS;
  while (Date.now() < deadline) {
    const r = await session.read(channel.path, dev, Math.max(1, deadline - Date.now()));
    if (!r.length) return false;
    if (r[0] === 0x01 && r[1] === 0x40) return r[2] === 0x01 && r[3] === 0x01;
  }
  return false;
}

function millivolts(reply) {
  if (!reply || reply.length < 15 || reply[12] !== 0x00) return null;
  const mv = reply[13] | (reply[14] << 8);
  return mv >= 2500 && mv <= 4500 ? mv : null;
}

// The first value byte of a customer-data reply, or null.
function customValue(reply) {
  if (!reply || reply.length < 14 || reply[12] < 1 || reply.length < 13 + reply[12]) return null;
  return reply[13];
}

function toPercent(mv) {
  if (mv <= CURVE[0]) return 0;
  for (let i = 1; i < CURVE.length; i++) {
    if (mv < CURVE[i]) return (i - 1) * 10 + Math.floor(((mv - CURVE[i - 1]) * 10) / (CURVE[i] - CURVE[i - 1]));
  }
  return 100;
}

function fromSamples(samples) {
  const mv = Math.min(...samples);
  const charging = Math.max(...samples) - mv >= CHARGE_JITTER_MV || mv >= CHARGE_VOLTAGE_MV;
  return { capacity: Math.max(1, toPercent(mv)), charging, voltageMv: mv };
}

async function readDirect(channel, dev, productId) {
  const send = ([group, body]) => session.write(channel.path, dev, frameFor(productId, [0x50, 0x41, group, fixedSequence(productId), ...body]));
  try {
    for (let i = 0; i < 2; i++) { await send(REMOTE_MODE); await sleep(35); }
    const percent = customValue(await race(channel, dev, productId, customGet(PERCENT), customAnswer(PERCENT)));
    if (percent === null || percent > 100) throw new Error('headset is off');
    const cable = customValue(await race(channel, dev, productId, customGet(CABLE), customAnswer(CABLE)));
    return { capacity: percent, charging: cable === 1 };
  } finally {
    await send(LOCAL_MODE).catch(() => {});
  }
}

async function readBattery(logicalDevice) {
  const channel = channelOf(logicalDevice);
  if (!channel) throw new Error('no command channel');
  const { productId } = logicalDevice;
  const dev = await session.acquire(channel.path);
  await session.readQueued(channel.path, dev);
  if (DIRECT_IDS.includes(productId)) return readDirect(channel, dev, productId);
  if (productId === MACRONIX && !(await enterAppMode(channel, dev))) throw new Error('headset is not answering');
  const samples = [];
  let direct = null;
  try {
    const remote = await race(channel, dev, productId, REMOTE_MODE);
    if (!remote) throw new Error('headset is not answering');
    if (remote[12] !== 0x00) throw new Error('headset is off');
    const percent = customValue(await race(channel, dev, productId, customGet(PERCENT), customAnswer(PERCENT)));
    if (percent !== null && percent <= 100) {
      const cable = customValue(await race(channel, dev, productId, customGet(CABLE), customAnswer(CABLE)));
      direct = { capacity: percent, charging: cable === 1 };
    }
    for (let i = 0; !direct && i < SAMPLES; i++) {
      if (i) await sleep(SAMPLE_GAP_MS);
      const mv = millivolts(await race(channel, dev, productId, GET_BATTERY));
      if (mv !== null) samples.push(mv);
    }
  } finally {
    // Back to local mode whatever happened, so the dongle is left the way Razer's software expects.
    await race(channel, dev, productId, LOCAL_MODE).catch(() => {});
  }
  if (direct) return direct;
  if (!samples.length) throw new Error('headset is off');
  return fromSamples(samples);
}

module.exports = {
  id: 'barracuda-x', matches, readBattery, crc16Xmodem, frameFor, replyIn, toPercent, fromSamples,
  customGet, customAnswer, customValue,
};

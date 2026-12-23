// Mice on YJX-chip receivers (issues #85, #112, #157), read the way MCHOSE's "gmouse" web driver
// (mchose.com.cn/gmouse, getBatteryInfo) reads its G-series mice on the same platform. MCHOSE's
// M HUB lists one of these receivers, a8a5:2255, by name. The driver opens the collection
// 0xFF01/0x0010 and writes an unnumbered 64-byte report:
//
//   55 30 a5 0b 2e 01 01 01 00 ...      read battery
//   reply aa 30 .. .. .. .. .. .. <level> <charging>
const { exchange, pad } = require('./exchange');

const VENDORS = new Set([0xa8a4, 0xa8a5, 0xa8a6, 0x249a]);
const REQUEST = pad([0x00, 0x55, 0x30, 0xa5, 0x0b, 0x2e, 0x01, 0x01, 0x01], 65);

const channelOf = (d) => d.channels.find((c) => c.usagePage === 0xff01 && c.usage === 0x10);

// MCHOSE G3 V2 / G3 V2 Pro (issue #443): receiver 3837:4245, cable 418c. Its FF01/0x0010 collection is the
// gmouse one above (vigil-watt read 89 % on a real G3 V2 receiver; MCHOSE-Monitor, WDBM mchose_g3.rs and
// MyFinder mchose_g3v2.py send the same 55 30 and 55 ED). M HUB itself was not reachable to re-read.
// A7e / A7e Pro: receiver 1008, cables 4012 and 4013 (gmouse asks 55 ED on the receiver only). Not confirmed.
const MCHOSE_G3V2 = new Set([0x4245, 0x418c, 0x1008]);
const MCHOSE_A7E_CABLES = new Set([0x4012, 0x4013]);
const isG3v2 = (d) => d.vendorId === 0x3837 && MCHOSE_G3V2.has(d.productId);

function isG3a(logicalDevice) {
  const { vendorId, product, manufacturer } = logicalDevice;
  const mchose = vendorId === 0x3837 || vendorId === 0xa8a4 || vendorId === 0xa8a5
    || /mchose|迈从/i.test(manufacturer + ' ' + product);
  // G3 A revisions share Gmouse, but can have different receiver product ids.
  return mchose && /\bg3\s*a\b/i.test(product);
}

// VGN's YJX mice and receivers (its web driver lists them on 0xFF01/0x0010, type "yongjiaxin"): the
// Dragonfly Y2 and F1 V2 families, cable and receiver, and the Dragonfly3 SE under MCHOSE's 3837:4042.
// MCHOSE's own M HUB lists 3837:4042 as the G3 V2 Pro on its cable (read 2026-12-09); the read is the same
// 55 30, and on a cable MCHOSE's gmouse skips the 55 ED online check, as this path does.
// VGN's own driver asks 55 30 00 ..., tried when the MCHOSE form gets no answer.
const VGN_YJX = new Set([0x1001, 0x1a01, 0x1003, 0x1a03, 0x100a, 0x1a09, 0x100b, 0x1a0a, 0x1017, 0x1a14, 0x1019, 0x1a16]);
const isVgnYjx = (d) => (d.vendorId === 0x391d && VGN_YJX.has(d.productId)) || (d.vendorId === 0x3837 && d.productId === 0x4042);
const VGN_REQUEST = pad([0x00, 0x55, 0x30], 65);

function matches(logicalDevice) {
  return (VENDORS.has(logicalDevice.vendorId) || isG3a(logicalDevice) || isG3v2(logicalDevice) || isVgnYjx(logicalDevice)
    || (logicalDevice.vendorId === 0x3837 && MCHOSE_A7E_CABLES.has(logicalDevice.productId))) && !!channelOf(logicalDevice);
}

// The receiver keeps returning its last battery reading after the mouse switches off.
function parseStatus(f) {
  if (f.length < 9 || f[0] !== 0xaa || f[1] !== 0xed || (f[8] !== 1 && f[8] !== 2)) return null;
  return f[8] === 2;
}

function parseReply(f) {
  if (f.length < 10 || (f[0] !== 0xaa && f[0] !== 0xf0) || f[1] !== 0x30) return null;
  if (f[8] === 0 || f[8] > 100) return { offline: true };
  return { capacity: f[8], charging: f[9] === 1 };
}

// NACODEX receivers (a8a4/a8a5:2167 and their siblings; issues #296, #298, #299, #225) number this
// collection's reports 0xF0, so Windows refuses the unnumbered request with "Cannot write". NACODEX's own
// web driver (nacodex.yjx2012.com, getBatteryInfo, read 2026-12-05) sends F0 30 01 in 64 bytes and reads
// the level and the charge flag from the 30 answer at the same places as above. A collection that took
// this form is asked this way from then on.
const F0_REQUEST = pad([0xf0, 0x30, 0x01], 64);
const f0Paths = new Set();

// Other receivers take a shorter output report on this collection, and Windows refuses a longer one with
// "Cannot write" too. A shorter one is padded to the collection's own length by hidapi, so the request is
// also tried without its trailing zeros.
const trimmed = (request) => request.slice(0, request.length - [...request].reverse().findIndex((b) => b !== 0));
const refused = (e) => /cannot write/i.test(e.message);
function ask(channel, request) {
  if (f0Paths.has(channel.path)) return exchange(channel, F0_REQUEST, parseReply);
  return exchange(channel, request, parseReply).catch((e) => {
    if (!refused(e)) throw e;
    return exchange(channel, F0_REQUEST, parseReply).then((reading) => {
      f0Paths.add(channel.path);
      return reading;
    }, (f0Error) => {
      if (!refused(f0Error)) {
        f0Paths.add(channel.path);
        throw f0Error;
      }
      return exchange(channel, trimmed(request), parseReply);
    });
  });
}

async function readBattery(logicalDevice) {
  const channel = channelOf(logicalDevice);
  if (!channel) throw new Error('no command channel');
  let reading;
  try {
    if (isG3a(logicalDevice) || isG3v2(logicalDevice)) {
      // Receivers that only answer the battery command can still provide a reading.
      const online = await exchange(channel, pad([0x00, 0x55, 0xed], 65), parseStatus).catch((e) => {
        if (/^timeout/.test(e.message)) return null;
        throw e;
      });
      if (online === false) throw new Error('mouse is off');
    }
    reading = await ask(channel, REQUEST).catch((e) => {
      if (!/^timeout/.test(e.message) || !isVgnYjx(logicalDevice)) throw e;
      return ask(channel, VGN_REQUEST);
    });
  } catch (e) {
    if (/^timeout/.test(e.message)) throw new Error('mouse is not answering');
    throw e;
  }
  if (reading.offline) throw new Error('mouse is off');
  return reading;
}

module.exports = { id: 'yjx', matches, readBattery, parseReply, parseStatus, REQUEST, F0_REQUEST, trimmed };

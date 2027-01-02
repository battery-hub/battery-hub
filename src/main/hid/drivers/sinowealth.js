// Mice on the receiver chip with a 0xFFA0 collection next to 0xFFFF ones, which answer the battery
// in feature report 0. Two independent sources read it the same way:
//   - mxw (github.com/korkje/mxw, src/report/battery.rs), reverse engineered from Glorious Core v1
//     for the Glorious Model O, O-, D and D- Wireless (issue #45)
//   - LAMZU's own web driver (lamzu.net, getBatPer), for the LAMZU Maya X and others (issue #146)
//
//   send feature report 0: 00 | 00 00 02 02 00 83 00 ... (64 bytes after the report id)
//   get  feature report 0: 1 status, 4 = 02, 6 = 0x83 echoed, 7 = charging, 8 = percent
//   status: a1 ready, a4 asleep (mxw), anything else not ready yet
//
// MCHOSE's A5 2.4G (issue #115): MCHOSE's own driver for the A5 Pro and A5 Pro Max (DriverCore, its
// "legacy client", read 2026-12-01) lists 2023:f013 as their 1K dongle (f015 the 4K one) and reads it the
// same way: feature report 0 on the interface-2 collection with 65-byte feature reports, the answer
// taken 30 ms later; byte 7 = 1 charging, byte 8 the percent. It doesn't look at the status byte.
const session = require('../session');

const GLORIOUS = 0x258a;
// Model O 2 PRO and D 2 PRO (1K and 4K/8K) and Series 2 PRO (issue #423): Glorious CORE's MouseV2Pro
// handler sends the same 02 02 00 83 read on the 0xFFFF collection of interface 2, the reply the same
// (A1 ok, A4 mouse not found, byte 7 charging, byte 8 level), as three projects decoded it from CORE
// (OpenMouse mouse-protocol with a USBPcap of CORE on a wired 201B: A1 00 02 02 00 83 00 64; wheelguard;
// glorious-web-launcher's copy of CORE's device table). Not confirmed on hardware. CORE 2.1.24 itself,
// read 2026-12-12, puts three more mice on the same handler: Series One PRO Wireless (issue #472) and
// Model O and D PRO Wireless; their own 04 06 reports on 0xFFA0 are skipped there, not the battery.
const GLORIOUS_MODELS = [[0x2011, 0x2022], [0x2013, 0x2024], [0x2012, 0x2023], [0x2014, 0x2025],
  [0x201b, 0x2035], [0x201c, 0x2036], [0x2019, 0x2033], [0x201a, 0x2034], [0x201d, 0x2039],
  [0x2018, 0x2031], [0x2015, 0x2027], [0x2017, 0x2029]]; // [wired, wireless]
// LAMZU's second vendor id 0x37B0 (TACHI, INCA, Maya, PARO, THORN, Atlantis OG and Mini) is read the
// same way in LAMZU's web driver (lamzu.net/Config/env-models.json).
const LAYOUT_VENDORS = new Set([0x373e /* LAMZU */, 0x37b0 /* LAMZU */, 0x2023 /* MCHOSE A5 2.4G */]);
const LENGTH = 65;
const ANSWER_ATTEMPTS = 6;
const ANSWER_WAIT_MS = 50;

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const isWired = (d) => d.vendorId === GLORIOUS && GLORIOUS_MODELS.some(([wired]) => wired === d.productId);
const isGlorious = (d) => d.vendorId === GLORIOUS && GLORIOUS_MODELS.some((pair) => pair.includes(d.productId));
const hasLayout = (d) => d.channels.some((c) => c.usagePage === 0xffa0) && d.channels.some((c) => c.usagePage === 0xffff);
// WLmouse (0x36A7) and the Attack Shark R5 Ultra (373e:0047) show only the 0xFFFF collection, with the
// same exchange: HaloBattery checked a Beast X Max (00 a1 00 02 02 00 83 01 60 = 96 %, charging) and an
// R5 Ultra (91 %); WLmouse's web hub reads all its mice this way, LAMZU's byte for byte.
const FFFF_ONLY_VENDORS = new Set([0x36a7]);
// The R5 Ultra's cable, and the R6, R8 and M5 Ultra receivers and cables: the same exchange in Attack Shark's own web
// driver (getBatPer) with its id list; not confirmed on hardware.
const FFFF_ONLY_PRODUCTS = new Set(['373e:0047', '373e:0046', '373e:0022', '373e:0021', '373e:003b', '373e:003a', '373e:0050', '373e:0051']);
const ffffOnly = (d) => FFFF_ONLY_VENDORS.has(d.vendorId)
  || FFFF_ONLY_PRODUCTS.has(`${(d.vendorId || 0).toString(16)}:${(d.productId || 0).toString(16).padStart(4, '0')}`);
// The 64-byte feature report lives on a 0xFFFF collection (mxw opens interface 2).
// After those, the other vendor collections, usage 1 first, as attack-shark-r6-cli's open_device does:
// an R5 Ultra (issue #265) refused the request on both its 0xFFFF collections and also has 0xFFA0/0x0001.
const channelsOf = (d) => {
  const main = d.channels.filter((c) => c.usagePage === 0xffff || (isGlorious(d) && c.interface === 2))
    .sort((a, b) => (b.interface === 2) - (a.interface === 2));
  if (!FFFF_ONLY_PRODUCTS.has(`${(d.vendorId || 0).toString(16)}:${(d.productId || 0).toString(16).padStart(4, '0')}`)) return main;
  const others = d.channels.filter((c) => c.usagePage >= 0xff00 && !main.includes(c)).sort((a, b) => (b.usage === 1) - (a.usage === 1));
  return [...main, ...others];
};

function matches(logicalDevice) {
  if (isGlorious(logicalDevice)) return channelsOf(logicalDevice).length > 0;
  if (ffffOnly(logicalDevice)) return logicalDevice.channels.some((c) => c.usagePage === 0xffff);
  return LAYOUT_VENDORS.has(logicalDevice.vendorId) && hasLayout(logicalDevice);
}

function request() {
  const r = new Array(LENGTH).fill(0);
  r[3] = 0x02;
  r[4] = 0x02;
  r[6] = 0x83;
  return r;
}

// A reading, { offline } for a sleeping mouse, or null when the answer isn't ready.
// WLmouse also answers ready as A2 (HaloBattery wlmouse.py: "a1|a2 00 02 02 00 83"), so that counts
// for its vendor id only.
const WLMOUSE = 0x36a7;
const MCHOSE = 0x2023;
function parseReply(raw, wired, vendorId) {
  if (raw.length < 9 || raw[6] !== 0x83) return null;
  if (raw[1] === 0xa4) return { offline: true };
  // MCHOSE's driver takes the answer whatever its status byte says, so a level is enough there
  const mchose = vendorId === MCHOSE && raw[8] >= 1 && raw[8] <= 100;
  if (raw[1] !== 0xa1 && !(raw[1] === 0xa2 && vendorId === WLMOUSE) && !mchose) return null;
  if (raw[8] > 100) return null;
  // LAMZU's web driver reads 0 as the mouse being away; Glorious' own shows it as 1 %
  if (raw[8] === 0 && !wired && vendorId && vendorId !== GLORIOUS) return { offline: true };
  return { capacity: Math.max(1, raw[8]), charging: raw[7] === 1 || (wired && raw[8] < 100) };
}

async function readFrom(channel, wired, vendorId) {
  const dev = await session.acquire(channel.path);
  await session.sendFeatureReport(channel.path, dev, request());
  for (let i = 0; i < ANSWER_ATTEMPTS; i++) {
    await sleep(ANSWER_WAIT_MS);
    const reading = parseReply(await session.getFeatureReport(channel.path, dev, 0x00, LENGTH), wired, vendorId);
    if (reading && reading.offline) throw new Error('mouse is off');
    if (reading) return reading;
  }
  throw new Error('timeout waiting for battery response');
}

async function readBattery(logicalDevice) {
  let lastError = new Error('no command channel');
  for (const channel of channelsOf(logicalDevice)) {
    try {
      return await readFrom(channel, isWired(logicalDevice), logicalDevice.vendorId);
    } catch (e) {
      lastError = e;
      if (/is off$/.test(e.message)) break;
    }
  }
  if (/^timeout/.test(lastError.message)) throw new Error('mouse is not answering');
  throw lastError;
}

module.exports = { id: 'sinowealth', matches, readBattery, request, parseReply, channelsOf, GLORIOUS, GLORIOUS_MODELS };

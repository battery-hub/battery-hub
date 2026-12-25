// Audeze Maxwell and Maxwell 2. Protocol recovered by HeadsetControl from Audeze's own app.
//
// Reports are 62 bytes: <report id> <fragment length> <route> <fragment...>. Fragments form a
// stream of messages: 05 <type> <length lo> <length hi> <body...>. Asking for the battery gets
// an acknowledgement, then a result: 05 5D 05 00 D6 0C 00 00 <percent>.
//
// Replies only arrive through HidD_GetInputReport, which node-hid doesn't expose, so a small
// PowerShell script does the exchange and hands back the raw reports.
const { execFile } = require('child_process');
const path = require('path');
const { pad } = require('./exchange');

// Maxwell and Maxwell 2, PC and Xbox; 4b1e is the Xbox Maxwell on USB-C and 4ba9 the Maxwell 2 ANC
// dongle (HeadsetControl PRs #642, #644, both checked on hardware). Skullcandy's PLYR (34f0:3210) and
// Crusher PLYR 720 (34f0:5310) speak the same Airoha RACE framing (HaloBattery skullcandy.py, capture
// of 70 % = Skull-HQ; patalbansishashank/Headroom on the author's PLYR 720). Skullcandy's own Skull-HQ 3.3.1 (read
// 2026-12-25, issue #603) handles all its dongles with one Airoha library: 5310 (Crusher PS), 5320 (Crusher Xbox, the
// 720X), 3210 and 3311 (PLYR), 3221 (SLYR Xbox) and 3223 (SLYR PS). It opens the 0xFF13 collection, asks 0x0CD6 and
// takes the level after the status and the role byte, as here; 5320, 3311, 3221 and 3223 are not confirmed. The Turtle Beach Stealth 500P
// dongle (10f5:2280, issue #510) too: GhouI's tb-battery reader sends these bytes on its FF13 collection and reads
// 05 5D 05 00 D6 0C 00 00 <percent> back from input report 7; the reporter's scan has that collection and caught
// nothing, as a pulled reply would. Swarm II itself wasn't read; its owner confirmed the level on 2.1.1.
// The Stealth 600 Gen 3 transmitters (issue #542): Swarm II's own device list (Device_Json 0.0.0.37) puts
// 223c (600X Gen 3, white Xbox), 2232 (black Xbox), 2275 (purple Xbox), 224c and 225a (PC) and 2238, 2242
// (PlayStation) on one plugin, STEALTH_600. Jcbeleno/tb-stealth600 (tb600.py, from Swarm II's STEALTH_600.dll)
// reads the 224c with exactly this request and takes the level only when the status byte is 0. They are the same kind of Airoha dongle: AryanRogye/stealth600x-tx-recovery reads its NVkeys from Turtle Beach's own
// firmware files (product category AB1565_ULL2_DONGLE) and talks RACE to it on output report 6, replies on input
// report 7, as here. Swarm II asks the newer Stealth 700 Gen 3 and Pro II through its own CoAP tunnel (HaloBattery,
// which holds the 600X back for want of a capture); D6 0C is the chip's own battery request, the one the 500P
// answers. The Stealth 600 Gen 3 transmitters are not confirmed on hardware yet.
// The black and white Xbox ones (2232, 223c) did answer the tunnel's /GSI question, in an owner's capture
// (Wireless-Device-Battery-Monitor #243), so they are asked that first; the others get it when D6 0C stays silent.
const PRODUCTS = new Map([
  [0x3329, new Set([0x4b19, 0x4b18, 0x4b29, 0x4b28, 0x4b1e, 0x4ba9, 0x4b1a])],
  // Alienware Pro Wireless Headset a529: the same question, 58 % on hardware in two projects (xeno-control, maxwin).
  // AW920H a515: its own question, below.
  [0x413c, new Set([0xa529, 0xa515])],
  [0x34f0, new Set([0x3210, 0x5310, 0x5320, 0x3311, 0x3221, 0x3223])],
  [0x10f5, new Set([0x2280, 0x223c, 0x2232, 0x2275, 0x224c, 0x225a, 0x2238, 0x2242])],
]);
// Turtle Beach headsets that Swarm II asks through a CoAP tunnel: a RACE message 99 02 carrying "GET /GSI", answered by
// a JSON text split over the replies, {"OR":"GSI","KVP":{.. "230":"1" linked, "240":"85" percent, "250":"1" charging}}.
//   stealth700  99 42 first, which starts the tunnel; its 250 stays 0 on the cable, so charging isn't said
//               (PaulRichez/halobattery-stealth700 docs/protocol.md, on 2251 and the cable 2253; 2262 is the PC one)
//   proII       Swarm II's own three requests from a capture (HaloBattery TurtleBeachProvider.Tables.cs; owners read a
//               Stealth Pro II, 229b, 229e, 2285, and an Atlas Air, 225e). Neap's FINDINGS.md names the other ids.
//   stealth600  one request with a new id and token each time, sent with HidD_SetOutputReport
const TUNNEL = new Map([
  ...[0x2250, 0x2251, 0x2253, 0x2262, 0x2267].map((id) => [id, 'stealth700']),
  ...[0x229b, 0x229c, 0x229d, 0x229e, 0x2283, 0x2284, 0x2285, 0x2286, 0x2287, 0x2288, 0x2289, 0x225e, 0x2260].map((id) => [id, 'proII']),
]);
const TUNNEL_FIRST = new Set([0x2232, 0x223c]);
const TURTLE_BEACH = 0x10f5;
// These are the headset itself on its cable.
const CABLES = new Map([[0x3329, new Set([0x4b1e, 0x4b1a])], [TURTLE_BEACH, new Set([0x2253, 0x229e, 0x2286, 0x2289, 0x2260])]]);
const onCable = (d) => CABLES.has(d.vendorId) && CABLES.get(d.vendorId).has(d.productId);
const isTunnel = (d) => d.vendorId === TURTLE_BEACH && TUNNEL.has(d.productId);
const isStealth600 = (d) => d.vendorId === TURTLE_BEACH && !isTunnel(d) && d.productId !== 0x2280;
const REPORT_OUT = 0x06;
const REPORT_SIZE = 62;
const ROUTE_HEADSET = 0x80;
const FRAGMENT_OFFSET = 3;
const MARKER = 0x05;
const TYPE_RESPONSE = 0x5b;
const TYPE_RESULT = 0x5d;
const CMD = [0xd6, 0x0c];
const SCRIPT = path.join(__dirname, '..', 'input-report.ps1');
const DIALOG_SCRIPT = path.join(__dirname, '..', 'report-dialog.ps1');
const SCRIPT_TIMEOUT_MS = 6000;

// The collection HeadsetControl uses comes first, then any other vendor collection in case a
// model differs.
const COMMAND = { usagePage: 0xff13, usage: 0x01 };
const preference = (c) => (c.usagePage === COMMAND.usagePage && c.usage === COMMAND.usage ? 2 : Number(c.usagePage >= 0xff00));
const candidates = (logicalDevice) => [...logicalDevice.channels].sort((a, b) => preference(b) - preference(a));

const tunnelChannel = (d) => d.channels.find((c) => c.usagePage === COMMAND.usagePage && c.usage === COMMAND.usage);

function matches(logicalDevice) {
  if (isTunnel(logicalDevice)) return !!tunnelChannel(logicalDevice);
  const products = PRODUCTS.get(logicalDevice.vendorId);
  return !!products && products.has(logicalDevice.productId);
}

// Alienware AW920H (krisgfx9 alienware.cpp, HaloBattery; on hardware): 06 C0 0A, answered in input report 7 by
// 07 C0 0A 09 00 <1 charging in 7> .. level at 6 (at 11 when byte 8 is 1), 13 = XOR of bytes 3-12.
const isAw920 = (d) => d.vendorId === 0x413c && d.productId === 0xa515;
const AW920_STEPS = ['06c00a:s:50:10:40']; // SetOutputReport, as both do; report-dialog.ps1 pads it
function parseAw920(reports) {
  for (const f of reports) {
    if (f.length < 14 || f[1] !== 0xc0 || f[2] !== 0x0a || f[13] !== f.slice(3, 13).reduce((x, b) => x ^ b, 0)) continue;
    const level = f[8] === 1 ? f[11] : f[6];
    if (level >= 1 && level <= 100) return { capacity: level, charging: f[7] === 1 };
  }
  return null;
}

function buildRequest() {
  const body = [...CMD, 0x00];
  const message = [MARKER, 0x5a, body.length, 0x00, ...body];
  return pad([REPORT_OUT, message.length, ROUTE_HEADSET, ...message], REPORT_SIZE);
}

// Walks the reports' message stream for the battery result.
function parseReports(reports) {
  const stream = [];
  for (const report of reports) {
    const length = report[1];
    if (length > 0) stream.push(...report.slice(FRAGMENT_OFFSET, FRAGMENT_OFFSET + length));
  }
  for (let i = 0; i + 4 <= stream.length;) {
    if (stream[i] !== MARKER) { i += 1; continue; }
    const type = stream[i + 1];
    const size = stream[i + 2] | (stream[i + 3] << 8);
    const body = stream.slice(i + 4, i + 4 + size);
    if (body[0] === CMD[0] && body[1] === CMD[1]) {
      if (type === TYPE_RESULT && body.length >= 5 && body[2] === 0x00) {
        // 0 % just after the headset comes on is "not measured yet" (HaloBattery, WDBM), and over 100 is no level
        return body[4] >= 1 && body[4] <= 100 ? { capacity: body[4], charging: null } : { off: true };
      }
      if (type === TYPE_RESPONSE && body[2] !== 0x00) return { off: true };
    }
    i += 4 + size;
  }
  return null;
}

function exchange(channelPath, request = buildRequest()) {
  const hex = request.map((b) => b.toString(16).padStart(2, '0')).join('');
  return new Promise((resolve, reject) => {
    execFile('powershell.exe', ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', SCRIPT, channelPath, hex, String(REPORT_SIZE), '7'],
      { windowsHide: true, timeout: SCRIPT_TIMEOUT_MS }, (err, stdout) => {
        if (err) { reject(new Error('could not read device')); return; }
        resolve(stdout.split(/\r?\n/).filter(Boolean).map((line) => Array.from(Buffer.from(line.trim(), 'hex'))));
      });
  });
}

const GSI = [0xb3, 0x47, 0x53, 0x49];
const race = (type, command, body = []) => [MARKER, type, body.length + 2, 0x00, ...command, ...body];
const hexOf = (message) => [REPORT_OUT, message.length, 0x00, ...message].map((b) => b.toString(16).padStart(2, '0')).join('');
const byte = () => Math.floor(Math.random() * 256);
// The steps report-dialog.ps1 runs: <hex>:<how to send>:<pause>:<reads>:<gap>.
function tunnelSteps(kind) {
  if (kind === 'stealth700') {
    return [`${hexOf(race(0x5a, [0x42, 0x99]))}:w:300:5:0`, `${hexOf(race(0x5a, [0x02, 0x99], [0x40, 0x01, 0x00, 0x01, ...GSI]))}:w:0:30:30`];
  }
  if (kind === 'stealth600') {
    const fresh = Array.from({ length: 10 }, byte); // message id and token: a repeated one may get no answer
    return [`${hexOf(race(0x5a, [0x02, 0x99], [0x48, 0x01, ...fresh, ...GSI]))}:s:0:24:60`];
  }
  const ask = (id, name) => hexOf(race(0x5a, [0x02, 0x99], [0x48, 0x01, ...id, 0, 0, 0, 0, 0, 0, 0, 0x61, 0x00, 0x53, ...name]));
  return [`${ask([0xc0, 0x4a, 0x01], [0x49, 0x6e, 0x66])}:w:0:10:60`, `${ask([0x44, 0x14, 0x04], [0x47, 0x53, 0x49])}:w:0:16:60`,
    `${ask([0x44, 0x11, 0x01], [0x47, 0x53, 0x49])}:w:0:6:60`];
}

// The newest GSI text in the replies: { capacity, charging }, { off } when it says the headset isn't linked, or null.
function parseTunnel(reports, saysCharging = true) {
  const text = reports.filter((r) => r[0] === 0x07 && r[1] > 0)
    .map((r) => String.fromCharCode(...r.slice(FRAGMENT_OFFSET, FRAGMENT_OFFSET + r[1]))).join('');
  const start = text.lastIndexOf('"GSI"');
  if (start < 0) return null;
  const value = (key) => { const m = new RegExp(`"${key}"\\s*:\\s*"?(\\d{1,3})(?=["\\s,}])`).exec(text.slice(start)); return m ? Number(m[1]) : null; };
  if (value(230) === 0) return { off: true };
  const level = value(240);
  if (level === null || level < 1 || level > 100) return null;
  return { capacity: level, charging: saysCharging && value(250) !== null ? value(250) === 1 : null };
}

function dialog(channelPath, steps) {
  return new Promise((resolve, reject) => {
    execFile('powershell.exe', ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', DIALOG_SCRIPT, channelPath, String(REPORT_SIZE), '7', steps.join(','), '-Until', '.GSI.*.240.*}}'],
      { windowsHide: true, timeout: SCRIPT_TIMEOUT_MS + 3000 }, (err, stdout) => {
        if (err) { reject(new Error('could not read device')); return; }
        resolve(stdout.split(/\r?\n/).filter(Boolean).map((line) => Array.from(Buffer.from(line.trim(), 'hex'))));
      });
  });
}

async function readTunnel(logicalDevice, kind) {
  const channel = tunnelChannel(logicalDevice);
  if (!channel) throw new Error('no command channel');
  const reading = parseTunnel(await dialog(channel.path, tunnelSteps(kind)), kind !== 'stealth700');
  if (reading && reading.off) throw new Error('headset is off');
  if (!reading) throw new Error('headset is not answering');
  return onCable(logicalDevice) ? { ...reading, charging: true } : reading;
}

async function readBattery(logicalDevice) {
  if (isTunnel(logicalDevice)) return readTunnel(logicalDevice, TUNNEL.get(logicalDevice.productId));
  if (!isStealth600(logicalDevice)) return readRace(logicalDevice);
  const ways = [() => readRace(logicalDevice), () => readTunnel(logicalDevice, 'stealth600')];
  if (TUNNEL_FIRST.has(logicalDevice.productId)) ways.reverse();
  // Either way's silence can only mean "off" once the other one has been asked too.
  let first;
  try { return await ways[0](); } catch (e) { first = e; }
  try { return await ways[1](); } catch (e) { throw / is off$/.test(first.message) ? first : e; }
}

async function readRace(logicalDevice) {
  let lastError = new Error('no command channel');
  for (const channel of candidates(logicalDevice)) {
    let reports;
    try {
      reports = isAw920(logicalDevice) ? await dialog(channel.path, AW920_STEPS) : await exchange(channel.path);
    } catch (e) {
      lastError = e; // this collection doesn't take the request
      continue;
    }
    const reading = isAw920(logicalDevice) ? parseAw920(reports) : parseReports(reports);
    // The Maxwell on its own USB-C cable (4b1e Xbox, 4b1a PC / PlayStation) always charges there.
    if (reading && !reading.off) return onCable(logicalDevice) ? { ...reading, charging: true } : reading;
    // Only the command collection takes the request, and the headset does not answer there
    // while it is switched off (HeadsetControl reads the silence the same way).
    throw new Error('headset is off');
  }
  throw lastError;
}

module.exports = { id: 'audeze', matches, readBattery, buildRequest, parseReports, parseAw920, candidates, tunnelSteps, parseTunnel, TUNNEL, CABLES };

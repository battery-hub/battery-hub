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
// of 70 % = Skull-HQ; patalbansishashank/Headroom on the author's PLYR 720). The Turtle Beach Stealth 500P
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
const PRODUCTS = new Map([
  [0x3329, new Set([0x4b19, 0x4b18, 0x4b29, 0x4b28, 0x4b1e, 0x4ba9])],
  // Alienware Pro Wireless Headset a529: the same question, 58 % on hardware in two projects (xeno-control, maxwin).
  // AW920H a515: its own question, below.
  [0x413c, new Set([0xa529, 0xa515])],
  [0x34f0, new Set([0x3210, 0x5310])],
  [0x10f5, new Set([0x2280, 0x223c, 0x2232, 0x2275, 0x224c, 0x225a, 0x2238, 0x2242])],
]);
const REPORT_OUT = 0x06;
const REPORT_SIZE = 62;
const ROUTE_HEADSET = 0x80;
const FRAGMENT_OFFSET = 3;
const MARKER = 0x05;
const TYPE_RESPONSE = 0x5b;
const TYPE_RESULT = 0x5d;
const CMD = [0xd6, 0x0c];
const SCRIPT = path.join(__dirname, '..', 'input-report.ps1');
const SCRIPT_TIMEOUT_MS = 6000;

// The collection HeadsetControl uses comes first, then any other vendor collection in case a
// model differs.
const COMMAND = { usagePage: 0xff13, usage: 0x01 };
const preference = (c) => (c.usagePage === COMMAND.usagePage && c.usage === COMMAND.usage ? 2 : Number(c.usagePage >= 0xff00));
const candidates = (logicalDevice) => [...logicalDevice.channels].sort((a, b) => preference(b) - preference(a));

function matches(logicalDevice) {
  const products = PRODUCTS.get(logicalDevice.vendorId);
  return !!products && products.has(logicalDevice.productId);
}

// Alienware AW920H (krisgfx9 alienware.cpp, HaloBattery; on hardware): 06 C0 0A, answered in input report 7 by
// 07 C0 0A 09 00 <1 charging in 7> .. level at 6 (at 11 when byte 8 is 1), 13 = XOR of bytes 3-12.
const isAw920 = (d) => d.vendorId === 0x413c && d.productId === 0xa515;
const AW920_REQUEST = pad([REPORT_OUT, 0xc0, 0x0a], REPORT_SIZE);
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

async function readBattery(logicalDevice) {
  let lastError = new Error('no command channel');
  for (const channel of candidates(logicalDevice)) {
    let reports;
    try {
      reports = await exchange(channel.path, isAw920(logicalDevice) ? AW920_REQUEST : undefined);
    } catch (e) {
      lastError = e; // this collection doesn't take the request
      continue;
    }
    const reading = isAw920(logicalDevice) ? parseAw920(reports) : parseReports(reports);
    // The Xbox Maxwell on its own USB-C cable (4b1e) always charges there.
    if (reading && !reading.off) return logicalDevice.productId === 0x4b1e ? { ...reading, charging: true } : reading;
    // Only the command collection takes the request, and the headset does not answer there
    // while it is switched off (HeadsetControl reads the silence the same way).
    throw new Error('headset is off');
  }
  throw lastError;
}

module.exports = { id: 'audeze', matches, readBattery, buildRequest, parseReports, parseAw920, candidates };

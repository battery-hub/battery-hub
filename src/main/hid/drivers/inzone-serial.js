// SONY INZONE H9 / H7 over the dongle's USB serial port (054c:0e53).
//
// This dongle has no 0xFF04 command collection, so the HID read the INZONE driver does for the
// Buds, the H5 and the H9 II never sees it. Its HID collections are consumer controls (0x000C),
// two vendor pages that never carry a battery frame (0xFF00, and 0xFF03 with feature reports
// 0xA0/0xA1) and 0xFF01 (8 in, 2 out). The control channel is the dongle's USB serial port
// (MI_06, the stock usbser driver): 460800 8N1, DTR and RTS raised - the settings INZONE Hub's
// own serial wrapper applies. It carries the same packets as the HID dongles, unframed:
//
//   request  01 00 FC 08 96 C3 41 04 01 <TID lo> <TID hi> <sum>
//   reply    04 FF 0B 00 96 C3 14 04 10 <TID lo> <TID hi> <charger> <level> <sum>
//
// 41 is to the headset (4) from the PC (1), 04 is the battery event, 01 is GET.
//
// The level byte is 0-100 on battery. While the headset charges the byte carries a +100
// offset: a full H9 answered 0x64 (100) on battery and 0xC8 (200) while charging, and 0x32
// (50) on battery at half charge. The charger byte reads 0x00 and 0x01 with those two.
//
// The exchange runs through the same serial helper as the ATK and Kraken dongles. A serial
// port cannot be shared, so INZONE Hub holding it is reported rather than worked around.
const { execFile } = require('child_process');
const path = require('path');

const VENDOR = 0x054c;
const PRODUCT = 0x0e53;
const VENDOR_HEX = '054C';
const PRODUCT_HEX = '0E53';
const SCRIPT = path.join(__dirname, '..', 'serial-exchange.ps1');
const BAUD = 460800;
const TID = 0x0001;
const REPLY_PREFIX = '04ff0b';
const REPLY_LENGTH = 14;
const ATTEMPTS = 2;
const OFF_SENTINEL = 0xff;

function matches(logicalDevice) {
  return logicalDevice.vendorId === VENDOR && logicalDevice.productId === PRODUCT;
}

const hex = (bytes) => bytes.map((b) => b.toString(16).padStart(2, '0')).join('');
const lowByte = (bytes) => bytes.reduce((a, b) => a + b, 0) & 0xff;

// The 12-byte battery GET. The checksum covers everything after the four-byte header.
function request(tid = TID) {
  const body = [0x01, 0x00, 0xfc, 0x08, 0x96, 0xc3, 0x41, 0x04, 0x01, tid & 0xff, (tid >> 8) & 0xff];
  return [...body, lowByte(body.slice(4))];
}

const REQUEST = request();

// { status, level } of the battery event in what the port returned, or null. The reply can be
// preceded by a notification fragment, so it is looked for rather than assumed at offset 0.
function parseFrame(bytes) {
  for (let at = 0; at + REPLY_LENGTH <= bytes.length; at++) {
    if (bytes[at] !== 0x04 || bytes[at + 1] !== 0xff || bytes[at + 2] !== 0x0b) continue;
    const packet = bytes.slice(at, at + REPLY_LENGTH);
    let sum = 0;
    for (let i = 3; i < 13; i++) sum = (sum + packet[i]) & 0xff;
    if (sum !== packet[13]) continue;
    return { status: packet[11], level: packet[12] };
  }
  return null;
}

// The reading for a battery event, { off: true } when the headset is off, or null when the
// level is not one this protocol uses.
function toReading({ status, level }) {
  if (level === OFF_SENTINEL) return { off: true };
  if (level > 100) {
    const capacity = level - 100;
    return capacity <= 100 ? { capacity, charging: true } : null;
  }
  return { capacity: level, charging: status !== 0 };
}

function exchange() {
  const args = ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', SCRIPT,
    '-Vid', VENDOR_HEX, '-ProductId', PRODUCT_HEX,
    '-Requests', hex(REQUEST),
    '-Baud', String(BAUD), '-Dtr',
    '-FrameLength', String(REQUEST.length),
    '-ReplyPrefix', REPLY_PREFIX, '-ReplyLength', String(REPLY_LENGTH),
    '-TimeoutMs', '1500'];
  return new Promise((resolve, reject) => {
    execFile('powershell.exe', args, { windowsHide: true, timeout: 9000 }, (err, stdout) => {
      if (err && err.code === 4) return reject(new Error('INZONE dongle is not connected'));
      if (err && err.code === 5) return reject(new Error('serial port is busy - close INZONE Hub'));
      if (err) return reject(new Error('headset is not answering'));
      const line = String(stdout).split(/\r?\n/).find((l) => l.trim());
      resolve(line ? Array.from(Buffer.from(line.trim(), 'hex')) : []);
    });
  });
}

// No answer at all means the headset is off, as it does for the other Sony headsets: the dongle
// stays plugged in and silent while the headset is away.
async function readBattery() {
  for (let attempt = 0; attempt < ATTEMPTS; attempt++) {
    const frame = parseFrame(await exchange());
    if (!frame) continue;
    const reading = toReading(frame);
    if (reading.off) throw new Error('headset is off');
    if (!reading) throw new Error('headset is not answering');
    return { ...reading, voltageMv: null };
  }
  throw new Error('headset is off');
}

module.exports = { id: 'inzone-serial', matches, readBattery, request, parseFrame, toReading };

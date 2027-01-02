// Logitech G435 headset on its newer dongle 046d:0adf (issue #204). The dongle passes Airoha "RACE" commands
// to the headset: 64-byte unnumbered reports on FF00/0001, <command> <length> <CRC lo hi> <body>, the CRC-16/
// XMODEM over the whole report with its own bytes zero. From TaskbarVitals (logitech_g435_0adf.cpp, tested on
// hardware with sound playing) and ferloom (logitech_g435.rs), which send the same bytes:
//   84 [01], 85 [01]       open a session
//   80 [50 41 06 01 0D ..] start, then 80 [50 41 0E <seq> 01 E0] / [.. 02 E1 01] / [.. 01 E0]: route commands
//                          to the headset (nothing of this is kept)
//   80 [50 41 06 <seq> 01 00 31]  the cell's voltage: the answer holds 00 07 00 06 <seq> 00 <mV lo hi>
//   85 [02]                always closes the session
// There is no charging flag, and the level is an estimate from the voltage. No answer means the headset is off
// or asleep; it is then left alone for 15 minutes, as ferloom does, so asking doesn't keep it awake (#399).
// The older dongle 046d:0acb needs its bootloader for this and cuts the sound: it isn't read.
// Not confirmed on hardware here.
const session = require('../session');
const { crc16Xmodem } = require('./barracuda-x');
const { fromVoltage } = require('./exchange');

const REPORT_SIZE = 64;
const QUIET_MS = 15 * 60 * 1000;
const CURVE = [[4200, 100], [4150, 95], [4100, 90], [4050, 85], [4000, 80], [3950, 75], [3900, 70], [3850, 62], [3800, 55],
  [3750, 45], [3700, 35], [3650, 25], [3600, 15], [3550, 10], [3500, 5], [3400, 0]];
const START = [0x50, 0x41, 0x06, 0x01, 0x0d, 0x00, 0x25, 0x34, 0x12, 0x5a, 0x5a, 0x01, 0x00, 0x00, 0x00, 0xf0, 0x00, 0x00, 0x00];

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const channelOf = (d) => d.channels.find((c) => c.usagePage === 0xff00 && c.usage === 0x01);
const matches = (d) => d.vendorId === 0x046d && d.productId === 0x0adf && !!channelOf(d);

function buildFrame(command, body) {
  const frame = new Array(REPORT_SIZE).fill(0);
  frame[0] = command;
  frame[1] = body.length;
  body.forEach((b, i) => { frame[4 + i] = b; });
  const crc = crc16Xmodem(frame);
  frame[2] = crc & 0xff;
  frame[3] = crc >> 8;
  return frame;
}

function parseVoltage(frame, seq) {
  for (let i = 0; i + 8 <= frame.length; i++) {
    if (frame[i] !== 0x00 || frame[i + 1] !== 0x07 || frame[i + 2] !== 0x00 || frame[i + 3] !== 0x06 || frame[i + 4] !== seq || frame[i + 5] !== 0x00) continue;
    const mv = frame[i + 6] | (frame[i + 7] << 8);
    if (mv >= 2500 && mv <= 4500) return mv;
  }
  return null;
}

let sequence = 2;
const nextSequence = () => { const seq = sequence; sequence = sequence >= 0x7f ? 2 : sequence + 1; return seq; };
const quietUntil = new Map(); // logical id -> when the headset may be asked again

async function readBattery(logicalDevice) {
  const channel = channelOf(logicalDevice);
  if (!channel) throw new Error('no command channel');
  if (Date.now() < (quietUntil.get(logicalDevice.id) || 0)) throw new Error('headset is off');
  const dev = await session.acquire(channel.path);
  // the leading 0 is the report id Windows wants for an unnumbered report
  const send = async (command, body, wait) => { await session.write(channel.path, dev, [0x00, ...buildFrame(command, body)]); await sleep(wait); };
  let mv = null;
  try {
    await send(0x84, [0x01], 50);
    await send(0x85, [0x01], 50);
    await send(0x80, START, 450);
    await send(0x80, [0x50, 0x41, 0x0e, nextSequence(), 0x01, 0xe0], 120);
    await send(0x80, [0x50, 0x41, 0x0e, nextSequence(), 0x02, 0xe1, 0x01], 120);
    await send(0x80, [0x50, 0x41, 0x0e, nextSequence(), 0x01, 0xe0], 120);
    await session.readQueued(channel.path, dev);
    const seq = nextSequence();
    await send(0x80, [0x50, 0x41, 0x06, seq, 0x01, 0x00, 0x31], 0);
    const deadline = Date.now() + 800;
    while (mv === null && Date.now() < deadline) mv = parseVoltage(await session.read(channel.path, dev, 100), seq);
  } finally {
    await send(0x85, [0x02], 0).catch(() => {});
  }
  if (mv === null) {
    quietUntil.set(logicalDevice.id, Date.now() + QUIET_MS);
    throw new Error('headset is off');
  }
  quietUntil.delete(logicalDevice.id);
  return { capacity: fromVoltage(mv, CURVE), charging: null, voltageMv: mv };
}

module.exports = { id: 'logitech-g435', matches, readBattery, buildFrame, parseVoltage, QUIET_MS };

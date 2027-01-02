// BenQ ZOWIE DW mice (EC-DW, FK-DW, S-DW, U2-DW, ZA-DW ...) on their 4K receiver 04a5:800a (issue
// #339), and the EC-DW on its cable (04a5:800d), as zowie-battery-tray (IgnacioBarb, MIT) reads them;
// that project took the frames from ZOWIE's own "FW update tool for ZOWIE DW mouse".
//   command: output report 0x08, 16 bytes, on the 0xFF03 collection: 08 B4 15 00 ...  (read-only)
//   reply:   input report 0x09, 16 bytes, on the 0xFF04 collection: 09 HH LL 00 C8 ...
//            HHLL = battery voltage in hundredths of a volt; 0 = no mouse on the receiver.
// The mouse gives only its voltage. The level comes from that project's curve, whose three middle
// points are the mouse's own LED thresholds. On the receiver, 4.25 V or more means it is charging.
const session = require('../session');

const VENDOR = 0x04a5;
const RECEIVERS = new Set([0x800a, 0x8008]); // 8008: the standard receiver of the U2 (two projects)
const CABLE = 0x800d;
const LENGTH = 16;
const REQUEST = [0x08, 0xb4, 0x15].concat(new Array(LENGTH - 3).fill(0));
const CHARGING_MV = 4250;
const CURVE = [[3500, 0], [3680, 10], [3760, 25], [3890, 50], [4000, 75], [4200, 100]];
const TIMEOUT_MS = 1500;

const commandChannel = (d) => d.channels.find((c) => c.usagePage === 0xff03);
const replyChannel = (d) => d.channels.find((c) => c.usagePage === 0xff04);

function matches(d) {
  return d.vendorId === VENDOR && (RECEIVERS.has(d.productId) || d.productId === CABLE)
    && !!commandChannel(d) && !!replyChannel(d);
}

function percentOf(mv) {
  if (mv <= CURVE[0][0]) return 0;
  for (let i = 1; i < CURVE.length; i++) {
    const [v1, p1] = CURVE[i];
    if (mv <= v1) {
      const [v0, p0] = CURVE[i - 1];
      return Math.round(p0 + ((p1 - p0) * (mv - v0)) / (v1 - v0));
    }
  }
  return 100;
}

// The battery reply as millivolts, or null for any other frame.
function millivoltsOf(f) {
  if (f.length < 5 || f[0] !== 0x09 || f[1] === 0xe6 || f[4] !== 0xc8) return null;
  return (f[1] * 256 + f[2]) * 10;
}

function readingOf(mv, onCable) {
  if (mv === 0) throw new Error('mouse is off');
  return { capacity: percentOf(mv), charging: onCable || mv >= CHARGING_MV };
}

async function readBattery(d) {
  const command = commandChannel(d);
  const reply = replyChannel(d);
  if (!command || !reply) throw new Error('no command channel');
  const out = await session.acquire(command.path);
  const inp = await session.acquire(reply.path);
  await session.readQueued(reply.path, inp); // drop anything left from before
  await session.write(command.path, out, REQUEST);
  const deadline = Date.now() + TIMEOUT_MS;
  while (Date.now() < deadline) {
    const frame = await session.read(reply.path, inp, Math.max(1, deadline - Date.now()));
    if (frame.length === 0) break;
    const mv = millivoltsOf(frame);
    if (mv != null) return readingOf(mv, d.productId === CABLE);
  }
  throw new Error('mouse is not answering');
}

module.exports = { id: 'zowie', matches, readBattery, percentOf, millivoltsOf };

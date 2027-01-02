// Devices with a simple request/response battery protocol, described as data.
//
// Headset protocols come from HeadsetControl (github.com/Sapd/HeadsetControl) and SteelSeries
// mice from rivalcfg (github.com/flozz/rivalcfg). Offsets match what hidapi returns.
//
//   channel : which HID collection to talk to; omitted means try the vendor collections
//   wired   : reached over its cable, so it can't be off
//   steps   : run in order; each parse returns part of a reading, { offline: true } if the
//             dongle answers but the device is off, or null to keep waiting for the right frame
const { pad, scale, fromVoltage } = require('./exchange');

const OFFLINE = { offline: true };
// Redragon's SinoWealth mice answer 05 90 <state> <percent> on feature report 5: state 11 on battery, 10 with
// the USB cable in (Redragon's own software, ReadPower: nUsbConnect). Full on the cable isn't charging.
const redragonPower = (f) => (f[0] !== 0x05 || f[1] !== 0x90 || (f[2] !== 0x10 && f[2] !== 0x11) || f[3] < 1 || f[3] > 100
  ? null : { capacity: f[3], charging: f[2] === 0x10 && f[3] < 100 });
// ATK's NearLink power-info request on report id rid (see the ATK X1 NearLink entries).
const evisionPower = (rid) => ({
  request: pad([rid, 0x01, 0x00, 0x1a], 64),
  parse: (f) => (f.length < 10 || f[1] !== 0x01 || f[2] !== 0x00 ? null
    : f[8] === 0 ? OFFLINE : { capacity: Math.min(f[8], 100), charging: f[9] > 0 }),
});
// AJAZZ's GET_DEVICE_INFO (0x10), one 24-byte packet of it, as its own driver frames it (ajazz.driveall.cn):
// report 0, AA <cmd> <length> <addr lo> <addr hi> 00 <last packet> 00, zero-padded to the report.
const ajazzInfoRequest = (addr, last) => [0x00, 0xaa, 0x10, 0x18, addr & 0xff, addr >> 8, 0x00, last ? 1 : 0, 0x00];
const STATUS_REQUEST = [0x00, 0xb0];

// AJAZZ's GET_DEVICE_INFO on SONiX 2.4G receivers (ajazz.driveall.cn and its sister driver sites): the first
// 24-byte packet holds the level at info[17] (byte 25) and charging at info[18] (byte 26).
const SONIX_INFO_STEPS = [
  {
    request: ajazzInfoRequest(0, false),
    parse: (f) => (f.length > 26 && f[0] === 0x55 && f[1] === 0x10 && f[3] === 0 && f[4] === 0 && f[25] >= 1 && f[25] <= 100
      ? { capacity: f[25], charging: f[26] === 1 || f[26] === 2 } : null),
  },
  // the second packet, as AJAZZ's driver asks for it too; nothing in it is needed
  { request: ajazzInfoRequest(24, true), parse: (f) => (f[0] === 0x55 && f[1] === 0x10 && f[3] === 24 ? {} : null) },
];
// The makers' sites ask in one 48-byte packet where the reports are 64 bytes long; Windows refuses it on 32-byte ones.
const SONIX_LONG_STEPS = [
  { ...SONIX_INFO_STEPS[0], request: pad([0x00, 0xaa, 0x10, 0x30, 0, 0, 0, 0x01], 65), optional: true, timeoutMs: 500 },
  ...SONIX_INFO_STEPS.map((step) => ({ ...step, request: (reading = {}) => (reading.capacity ? null : step.request) })),
];
const era75 = (frame) => ({
  request: pad([0x00, ...frame], 33), timeoutMs: 1000,
  parse: (f) => (f.length < 10 || f[0] !== frame[0] || f[1] !== 0x16 || f[2] !== 0 || f[5] < 1 ? null : levelIn(f[8], f[9] === 1 || f[9] === 2)),
});
const clampPercent = (v) => Math.min(100, Math.max(0, v));

// MCHOSE's "MC" headset protocol (V9 Pro 2, R9), as its M HUB web driver (buildMCFrame,
// createReadBatteryCommand, parseBatteryResponse) and fuyue521/Wireless-Device-Battery-Monitor-CN
// (tested on a V9 Pro 2) send it (issue #229):
//   55 AA 01 00 01 00 01 0B         read battery: start, version, flags, length, type 00 01, 0x0B
//   55 AA 01 .. .. 00 01 0B <on> <level>   <on> 0 = asleep; level bit 7 = charging
// The headset also pushes 55 AA .. 00 04 22 <on> <level>. A frame with the check flag set carries an
// XOR byte after the body, which the parse doesn't need.
const MC_HEADSET_BATTERY = {
  request: pad([0x55, 0xaa, 0x01, 0x00, 0x01, 0x00, 0x01, 0x0b, 0x00], 64),
  parse(f) {
    if (f.length < 10 || f[0] !== 0x55 || f[1] !== 0xaa || f[5] !== 0x00) return null;
    const reply = f[6] === 0x01 && f[7] === 0x0b;
    const pushed = f[6] === 0x04 && f[7] === 0x22;
    if (!reply && !pushed) return null;
    if (f[8] === 0) return OFFLINE;
    return { capacity: clampPercent(f[9] & 0x7f), charging: !!(f[9] & 0x80) };
  },
};

// AJ179 V2 receiver 249A:5C2F reply: 10 .. byte 12 bit 0 = charging, byte 13 = percent.
function aj179Battery(f) {
  return f.length < 15 || f[0] !== 0x10 || f[13] < 1 || f[13] > 100 ? null
    : { capacity: f[13], charging: (f[12] & 1) === 1 };
}

// AJAZZ's newer web driver (ajazz.mkbms.cn, which AJAZZ's site links for the AF82): GET device info
// 55 AA 80 as an output report with the collection's own report id, answered 55 <AA on USB, else
// 2.4G> 80 20 <flags> <percent> <mode> ..: flags bit 7 plugged in, with bit 6 full (shown as 100),
// without it charging. 55 .. 80 FF FF FF means it couldn't reach the keyboard. Behind a report id the
// answer starts one byte later.
function ajazzMkbms(f) {
  const o = f[1] === 0x55 && f[3] === 0x80 ? 1 : f[0] === 0x55 && f[2] === 0x80 ? 0 : -1;
  if (o < 0 || f.length < o + 40) return null;
  if (f[o + 3] === 0xff && f[o + 4] === 0xff && f[o + 5] === 0xff) return OFFLINE;
  if (f[o + 3] !== 0x20) return null;
  const flags = f[o + 4];
  const plugged = (flags & 0x80) !== 0;
  const full = plugged && (flags & 0x40) !== 0;
  const level = full ? 100 : f[o + 5];
  return level >= 1 && level <= 100 ? { capacity: level, charging: plugged && !full } : null;
}

// ASUS ROG mice, as G-Helper reads them (AsusMouse.cs): 12 07 asks for the battery. The reply is
// 12 07 .. .. <level> .. .. .. .. <charging>, one byte later behind a report id; FF AA = asleep.
function asusMouse(f) {
  const o = f[0] === 0x03 ? 1 : 0;
  if (f[o] === 0xff && f[o + 1] === 0xaa) return OFFLINE; // asleep, or nothing paired to the receiver
  if (f.length < 10 + o || f[o] !== 0x12 || f[o + 1] !== 0x07) return null;
  const charging = f[o + 9] !== 0;
  if (f[o + 4] > 100 || (f[o + 4] === 0 && !charging)) return OFFLINE;
  return { capacity: f[o + 4], charging };
}

// The same reply with the level as 0-4 quarters (Strix Impact II Wireless).
function asusMouseQuarters(f) {
  const r = asusMouse(f);
  if (!r || r === OFFLINE) return r;
  return r.capacity > 4 ? null : { ...r, capacity: r.capacity * 25 };
}

// ---- SteelSeries Arctis ----
const STEELSERIES = 0x1038;
const NOVA_CHANNEL = { usagePage: 0xffc0, usage: 0x01, interface: 3 };
const NOVA_DISCRETE_LEVELS = new Set([0x2202, 0x2206, 0x220a, 0x223a, 0x227a, 0x22a4]); // reports 0-4

// The dongles also push messages of their own (B9 link, BB, B7) on some models, so an answer must repeat
// its question. The link byte of B0 is 3 with the headset on; with it off the dongle repeats the last level.
function novaWireless(f) { // Nova 3P, Nova 5: byte 1 = link, 3 = percent, 4 = charging
  if (f.length < 5 || f[0] !== 0xb0) return null;
  if (f[1] !== 0x03) return OFFLINE;
  return { capacity: clampPercent(f[3]), charging: f[4] === 0x01 };
}

function nova7(f, productId) {
  if (f.length < 4 || f[0] !== 0xb0) return null;
  if (f[1] === 0x01 || f[1] === 0x02 || f[3] === 0x00) return OFFLINE;
  const capacity = NOVA_DISCRETE_LEVELS.has(productId) ? scale(f[2], 0, 4) : clampPercent(f[2]);
  return { capacity, charging: f[3] === 0x01 || f[3] === 0x02 };
}

function arctis7Level() {
  return {
    request: [0x06, 0x18],
    parse: (f) => (f.length < 3 || f[0] !== 0x06 || f[1] !== 0x18 ? null : f[2] === 0 ? OFFLINE : { capacity: clampPercent(f[2]) }),
  };
}

// ---- Logitech headsets: HID++ long report asking for the battery voltage ----
const LOGITECH = 0x046d;
const LOGITECH_CHANNEL = { usagePage: 0xff43, usage: 0x0202 };
const curve = (mv, pct) => mv.map((v, i) => [v, pct[i]]);
const G533_CURVE = curve([4200, 3850, 3790, 3750, 3680, 3330], [100, 50, 30, 20, 5, 0]);
const G535_CURVE = curve([4175, 3817, 3766, 3730, 3664, 3310], [100, 50, 30, 20, 5, 0]);
const G633_CURVE = curve([4100, 3950, 3850, 3750, 3650, 3500, 3450, 3300], [100, 80, 60, 40, 20, 10, 5, 0]);
// The G733's own curves, one per model, from G HUB's battery models (battery_0afe.xml, battery.xml in the
// g733_0ab5 and g733_0b1f depots, read 2026-12-10, issue #402): state of charge = 1 - the energy used down
// to that voltage / the total, sampled at 5 % steps (within 3 points of the full tables). G HUB also
// averages samples and learns an offset, so it can differ by a few percent.
const G733_CURVES = {
  0x0afe: [[3871, 100], [3850, 95], [3836, 90], [3825, 85], [3814, 80], [3805, 75], [3797, 70], [3790, 65], [3783, 60], [3777, 55], [3768, 50], [3755, 45], [3745, 40], [3736, 35], [3725, 30], [3709, 25], [3688, 20], [3683, 15], [3678, 10], [3626, 5], [3460, 0]],
  0x0ab5: [[4175, 100], [4127, 95], [4086, 90], [4054, 85], [4001, 80], [3968, 75], [3944, 70], [3914, 65], [3875, 60], [3840, 55], [3818, 50], [3800, 45], [3783, 40], [3771, 35], [3759, 30], [3744, 25], [3725, 20], [3695, 15], [3675, 10], [3630, 5], [3341, 0]],
  0x0b1f: [[4107, 100], [4063, 95], [4024, 90], [3978, 85], [3961, 80], [3934, 75], [3902, 70], [3860, 65], [3837, 60], [3819, 55], [3804, 50], [3791, 45], [3780, 40], [3769, 35], [3752, 30], [3734, 25], [3719, 20], [3693, 15], [3681, 10], [3640, 5], [3309, 0]],
};
const GPRO_CURVE = curve([4150, 3830, 3780, 3740, 3670, 3320], [100, 50, 30, 20, 5, 0]);
// The PRO X Wireless's own curve, from G HUB's battery model for it (pro_x_wireless_headset_battery.xml,
// pid 0x0aba, in the pro_headset depot, read 2026-12-19, issue #550), sampled like the G733's. GPRO_CURVE
// (HeadsetControl, "similar hardware to G533") read it about 20 points low: 3766 mV gave 26 %, G HUB 47 %.
const PRO_X_WIRELESS_CURVE = [[4102, 100], [4046, 95], [3993, 90], [3950, 85], [3916, 80], [3877, 75], [3838, 70], [3809, 65], [3789, 60], [3772, 55], [3759, 50], [3747, 45], [3736, 40], [3722, 35], [3707, 30], [3687, 25], [3661, 20], [3644, 15], [3549, 10], [3427, 5], [3293, 0]];

function hidppVoltageStep(command, points) {
  return {
    request: pad([0x11, 0xff, ...command], 20),
    parse(f) {
      if (f.length < 7 || (f[0] !== 0x11 && f[0] !== 0x10)) return null;
      // HeadsetControl reads an error answer as the headset being offline. Answers and errors
      // repeat the request's feature index and function, which keeps out G HUB's traffic.
      if (f[2] === 0xff) return f[3] === command[0] && f[4] === command[1] ? OFFLINE : null;
      if (f[2] !== command[0] || f[3] !== command[1]) return null;
      const mv = (f[4] << 8) | f[5];
      if (mv < points[points.length - 1][0]) return OFFLINE; // no real cell reads this low
      return { capacity: fromVoltage(mv, points), charging: f[6] === 0x03, voltageMv: mv };
    },
  };
}

// ---- HyperX ----
const HP = 0x03f0;
const KINGSTON = 0x0951;
const CLOUD_FLIGHT_CHARGING_MV = 0x100b;
const CLOUD_FLIGHT_CURVE = curve([3975, 3900, 3800, 3700, 3648, 0], [100, 80, 50, 25, 8, 0]);

// Charging answers of HyperX's dongles: 1 charging, 2 full. A 0 looks the same as our own question
// handed back, so it isn't taken for an answer and charging stays unknown.
const hyperxCharging = (state) => (state === 1 ? { charging: true } : state === 2 ? { charging: false } : null);

// Cloud III and Cloud II Core: 66 89 gives <mV hi> <mV lo> <level> at bytes 2-4. While the headset is
// asleep or off the dongle answers 66 89 00 00 00 (issue #601), and it can send the same frame before the
// real answer, so it is skipped: with nothing after it the headset isn't answering. 66 8A asks for charging.
function hyperxCloud3Steps() {
  return [
    {
      request: pad([0x66, 0x89], 52),
      parse: (f) => (f.length < 5 || f[0] !== 0x66 || f[1] !== 0x89 || (!f[2] && !f[3] && !f[4]) ? null
        : f[4] > 100 ? OFFLINE : { capacity: f[4] }),
    },
    {
      request: pad([0x66, 0x8a], 52), optional: true, timeoutMs: 400,
      parse: (f) => (f.length < 3 || f[0] !== 0x66 || (f[1] !== 0x8a && f[1] !== 0x0c) ? null : hyperxCharging(f[2])),
    },
  ];
}

// Cloud III S, Stinger 3, MIX 2: 0c 02 03 01 00 <question> on collection 0x01C0, the answer at byte 6.
const hyperx01c0Level = {
  // a level of 0 with nothing behind it is our own question handed back
  request: pad([0x0c, 0x02, 0x03, 0x01, 0x00, 0x06], 52),
  parse: (f) => (f.length < 7 || f[0] !== 0x0c || f[5] !== 0x06 || (!f[6] && !f[7] && !f[8]) ? null
    : f[6] > 100 ? OFFLINE : { capacity: f[6] }),
};
const hyperx01c0Charging = {
  request: pad([0x0c, 0x02, 0x03, 0x01, 0x00, 0x48], 52), optional: true, timeoutMs: 400,
  parse: (f) => (f.length < 7 || f[0] !== 0x0c || f[5] !== 0x48 ? null : hyperxCharging(f[6])),
};

// The Cloud II's level answer has the cell's millivolts at bytes 5-6; all zero is no reading.
const cloud2Level = (f) => ((!f[5] && !f[6] && !f[7]) || f[7] > 100 ? null : { capacity: f[7] });
function cloud2Step(command, parse, length = 52) {
  return {
    request: pad([0x06, 0xff, 0xbb, command, 0x00], length),
    parse(f) {
      if (f.length < 8 || f[0] !== 0x06 || f[1] !== 0xff || f[2] !== 0xbb || f[3] !== command) return null;
      return parse(f);
    },
  };
}

// ---- Corsair "Bragi" headsets: properties read with GET, from HeadsetControl's corsair_void_v2w
// and corsair_virtuoso_xt. A request goes to 0x08 (the receiver) or 0x09 (the headset behind it).
// Replies: [0] 0x01, [1] 0x00 receiver / 0x01 headset, [2] command echo, [3] status, [4..5] value.
// Status 0x05 ("no such property") is the receiver answering for a headset that isn't there.
// The battery is property 0x0f, in tenths of a percent. The reply doesn't repeat the property, so
// a value outside 1-1000 (another program's answer) is skipped, as HeadsetControl does.
const BRAGI_RECEIVER = 0x08;
const BRAGI_HEADSET = 0x09;
const BRAGI_GET = 0x02;

function bragiStep(prefix, target, property, parse) {
  // A leading 0 (65 bytes) is the Linux framing HeadsetControl and OpenLinkHub send; on Windows the Bragi
  // headset receivers only take report id 2 at 64 bytes (issue #514), so their entries pass no prefix.
  const unnumbered = prefix.length > 0;
  return {
    request: pad([...prefix, 0x02, target, BRAGI_GET, property, 0x00], unnumbered ? 65 : 64),
    parse(f) {
      if (f.length < 6 || f[0] !== 0x01 || f[2] !== BRAGI_GET) return null;
      if (f[1] !== (target === BRAGI_HEADSET ? 0x01 : 0x00)) return f[3] === 0x05 ? OFFLINE : null;
      if (f[3] === 0x05) return OFFLINE;
      return f[3] === 0x00 ? parse(f[4] | (f[5] << 8)) : null;
    },
  };
}
const bragiBattery = (value) => (value >= 10 && value <= 1000 ? { capacity: clampPercent(Math.round(value / 10)) } : null);

// OpenLinkHub's framing for Corsair mouse and keyboard dongles and for those devices on their cable
// (slipstream, k65plusWdongle and the *WU packages: transfer(), getBatterLevel()): 00 <target> 02
// <property>, 65 bytes; the reply is <source> 02 <error> <value lo> <value hi>. HaloBattery checked it
// on hardware: 01 02 00 e8 03 = 100 % on a K65 PLUS dongle, 01 02 00 26 02 = 55 % on a Dark Core RGB
// Pro SE. Error 5 = nothing behind the receiver. It differs from the headset framing (bragiStep), whose
// replies these devices' captures don't fit, so the headset framing stays only as a fallback.
// The answer comes from 00 for target 0x08 (the device itself) and from 01 for target 0x09 (the device
// behind the receiver), as HaloBattery checks it; a receiver's own answer to iCUE on this channel is
// not taken for the mouse.
function olhStep(target, property, parse) {
  const source = target - 0x08;
  return {
    request: pad([0x00, target, BRAGI_GET, property], 65),
    parse(f) {
      if (f.length < 5 || f[0] !== source || f[1] !== BRAGI_GET) return null;
      if (f[2] === 0x05) return OFFLINE;
      return f[2] === 0x00 ? parse(f[3] | (f[4] << 8)) : null;
    },
  };
}

function alphaStep(command, parse) {
  return {
    request: pad([0x21, 0xbb, command], 31),
    parse(f, productId, sofar) {
      if (f.length < 4 || f[0] !== 0x21 || f[1] !== 0xbb || f[2] !== command) return null;
      return parse(f, sofar || {});
    },
  };
}

const hyperxAlphaSteps = () => [
  alphaStep(0x03, (f) => (f[3] === 0x01 ? OFFLINE : {})),
  alphaStep(0x0c, (f) => ({ charging: f[3] === 0x01 })),
  // A level of 0 is not a reading: a headset that flat can't answer. HeadsetControl skips the
  // level while charging; with the headset off the dongle answers 0 too.
  alphaStep(0x0b, (f, sofar) => (f[3] > 0 ? { capacity: clampPercent(f[3]) } : sofar.charging ? {} : OFFLINE)),
];

// byte 1: charging flag on top, level in 5% steps from 1. rivalcfg reads a level outside 0-100
// (a raw 0 from the dongle) as the mouse being off.
function aeroxBattery(f) {
  if (f.length < 2) return null;
  const level = ((f[1] & 0x7f) - 1) * 5;
  if (level < 0 || level > 100) return OFFLINE;
  return { capacity: level, charging: !!(f[1] & 0x80) };
}
// A mouse's answer repeats its command; 40 FF is the dongle saying the mouse is away (rivalcfg #187).
// The rest is SteelSeries GG's own traffic on the same channel: 61 .. and AA .. answers, <command> 00 acks
// (steel-mouse issue 23, OpenMouse docs/steelseries-testing.md).
const aeroxMouse = (echo) => (f) => (f.length < 2 ? null
  : f[0] === 0x40 && f[1] === 0xff ? OFFLINE : f[0] !== echo ? null : aeroxBattery(f));

// Domain 0x80 asks a receiver for the headset behind it; 0x00 asks a headset on its own cable.
function razerHeadsetRequest(command, domain = 0x80) {
  const r = pad([0x02, 0x00, 0x60, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, domain, command], 64);
  r[62] = r.slice(0, 62).reduce((x, b) => x ^ b, 0);
  return r;
}

// Razer's AudioValkyrie headsets (BlackShark V3 family): class 0x21 forwarded by the dongle (byte 9 = 0x80),
// reply 02 02 60 00 00 00 05 00 00 80 21 <01 reply | 02 push> 01 <level>; 0xff = the radio link isn't up.
function blackSharkV3Battery(domain = 0x80) {
  return {
    request: razerHeadsetRequest(0x21, domain),
    parse: (f) => (f.length < 14 || f[0] !== 0x02 || f[1] !== 0x02 || f[2] !== 0x60 || (f[9] !== domain && f[9] !== 0x80)
      || f[10] !== 0x21 || (f[11] !== 0x01 && f[11] !== 0x02) || f[12] !== 0x01 ? null
      : f[13] === 0 || f[13] > 100 ? OFFLINE : { capacity: f[13] }),
  };
}

// The same Razer frame from the BlackShark V2 HyperSpeed and Kraken V4 (HaloBattery #86 and the
// Kraken V4 owner; arkady-emelyanov/blackshark-battery dongle.rs; OpenRGB MR 3042). Their replies
// don't always carry the 02 at byte 1 the V3's do, so it isn't required; a cable may answer as 0x80.
function razerMediaTek(domain) {
  return {
    request: razerHeadsetRequest(0x21, domain),
    parse: (f) => (f.length < 14 || f[0] !== 0x02 || (f[2] & 0xe0) !== 0x60 || (f[9] !== domain && f[9] !== 0x80)
      || f[10] !== 0x21 || (f[11] !== 0x01 && f[11] !== 0x02) || f[12] !== 0x01 ? null
      : f[13] === 0 || f[13] > 100 ? OFFLINE : { capacity: f[13] }),
  };
}

// Class 0x2A of the same frame: 1 = on the cable and charging, 0 = not.
function razerCharging(domain = 0x80) {
  return {
    request: razerHeadsetRequest(0x2a, domain), optional: true, timeoutMs: 600,
    parse: (f) => (f.length < 14 || f[0] !== 0x02 || (f[2] & 0xe0) !== 0x60 || (f[9] !== domain && f[9] !== 0x80)
      || f[10] !== 0x2a || (f[11] !== 0x01 && f[11] !== 0x02) || f[12] !== 0x01 || f[13] > 1 ? null : { charging: f[13] === 1 }),
  };
}

// The "Avnera" feature exchange of several headset dongles: a request sent as feature report 0xFF,
// then feature report 0xFF read back until the answer is there (FF 01 = nothing fresh yet).
function avneraStep(request, parse, { wait = 50, tries = 5 } = {}) {
  return { via: 'feature', request: pad(request, 64), reportId: 0xff, length: 64, wait, tries, parse };
}
const LI_ION = curve([4150, 4000, 3900, 3800, 3700, 3600, 3500, 3320], [100, 85, 70, 55, 35, 20, 8, 0]);

// Logitech's newer headsets answer a fixed-index battery request on 0xFFA0 (HeadsetControl #581 for
// the G325, its logitech_gpro_x2_lightspeed legacy request for the PRO X 2).
// GSKY wireless keyboard modules (Red Square Alumix TKL, Dark Project ONIONITE 87): the answer to
// 05 01 01 0a 07 8b is 05 a1 01 0a <..> 8b <..> <..> <level>, after report id 7 when asked that way.
function gskyBattery(f) {
  const o = f[0] === 0x05 ? 0 : f[1] === 0x05 ? 1 : -1;
  if (o < 0 || f.length < o + 9 || f[o + 1] !== 0xa1 || f[o + 2] !== 0x01 || f[o + 3] !== 0x0a || f[o + 5] !== 0x8b) return null;
  const level = f[o + 8];
  return level >= 1 && level <= 100 ? { capacity: level } : null;
}
// Maono Link's C4 answers: C4 <length lo hi> 00 <03|04> then 4-byte entries <id lo hi> <value lo hi>.
function maonoBattery(f) {
  const i = f[0] === 0xc4 ? 0 : (f[0] === 0x4b || f[0] === 0x00) && f[1] === 0xc4 ? 1 : -1;
  if (i < 0 || f.length < i + 9) return null;
  const length = f[i + 1] | (f[i + 2] << 8);
  if (length < 11 || f[i + 3] !== 0x00 || (f[i + 4] !== 0x03 && f[i + 4] !== 0x04)) return null;
  let reading = null;
  for (let k = i + 5; k + 3 < Math.min(f.length, i + length); k += 4) {
    const id = f[k] | (f[k + 1] << 8);
    if (id === 0x0042) reading = { ...reading, ...(f[k + 2] >= 1 && f[k + 2] <= 100 ? { capacity: f[k + 2] } : OFFLINE) };
    if (id === 0x0049 && reading) reading.charging = f[k + 2] === 1;
  }
  return reading;
}
// Genesis' own Zircon 660 Pro software (v1.0, its WillGetBatteryThread): answer 05 24 FA 48, bytes 4-5 the
// battery raw (little-endian, x990/240 = mV), byte 6 charging; 4-6 all zero is "MOUSE OFF". The level is
// its 10 % table, the steps the app shows.
const GENESIS_STEPS = [[4200, 100], [4100, 90], [4000, 80], [3900, 70], [3800, 60], [3700, 50], [3500, 40], [3400, 30], [3200, 20]];
function genesisZircon(f) {
  if (f.length < 7 || f[3] !== 0x48) return null;
  if (!f[4] && !f[5] && !f[6]) return OFFLINE;
  const mv = Math.floor((((f[5] << 8) | f[4]) * 990) / 240);
  const hit = GENESIS_STEPS.find(([v]) => mv >= v);
  return { capacity: hit ? hit[1] : 10, charging: f[6] !== 0 };
}
// SMX (Silver Monkey X) Bonobo V2 RGB, as its web driver (bonoborgb.silvermonkey.com, DeviceControlService,
// read 2026-12-18) reads the answer to 05 24 FA 48: <id> <sum> FA 48 <raw lo> <raw hi>, level
// 100 x (raw - 750) / 235 (about 3.09 to 4.06 V). The frame has no charging flag.
function smxBonobo(f) {
  if (f.length < 6 || f[2] !== 0xfa || f[3] !== 0x48) return null;
  const raw = (f[5] << 8) | f[4];
  if (!raw) return null;
  return { capacity: Math.min(100, Math.max(0, Math.round((100 * (raw - 750)) / 235))) };
}
// MelGeek Hive's 256 protocol: 10 60 answers and F0 B0 pushes, after the report id when there is one.
// Finalmouse XPANEL's cell curve (is(): 3.00-4.38 V -> 0.2-100 %, linear between points).
const FINALMOUSE_CURVE = curve([4380, 4170, 3880, 3740, 3660, 3620, 3000], [100, 75, 50, 25, 10, 5, 0]);
// An input report 5 from the Finalmouse ULX dongle: 05 <2+len> <cmd> <len> <payload>.
function finalmouseBattery(f, productId, reading, report = 0x05) {
  if (f.length < 5 || f[0] !== report || f[1] !== f[3] + 2) return null;
  const cmd = f[2] & 0x7f, len = f[3];
  const charging = reading && typeof reading._charging === 'boolean' ? reading._charging : null;
  const fromMv = (mv) => (mv < 2500 || mv > 4600 ? null : { capacity: fromVoltage(mv, FINALMOUSE_CURVE), charging, voltageMv: mv });
  if (cmd === 0x24 && len >= 1) return f[4] === 0 ? OFFLINE : null; // the mouse isn't linked
  if (cmd === 0x25 && len >= 1) { if (reading) reading._charging = f[4] === 1; return null; }
  if (cmd === 0x26 && len >= 1) {
    if (len >= 3 && !f[4] && !f[5] && !f[6]) return null; // no level and no voltage: not read yet
    if (f[4] <= 100) return { capacity: f[4], charging };
    return len >= 3 ? fromMv(f[5] | (f[6] << 8)) : null;
  }
  if (cmd === 0x05 && len >= 2) return fromMv(f[4] | (f[5] << 8));
  return null;
}

function melgeekBattery(f) {
  const o = [1, 0].find((i) => (f[i] === 0x10 && f[i + 1] === 0x60) || (f[i] === 0xf0 && f[i + 1] === 0xb0));
  if (o === undefined || f.length < o + 11) return null;
  const level = f[o + 10];
  if (level < 1 || level > 100) return null;
  const long = f[o + 2] > 19 && f.length >= o + 17;
  const current = long ? (f[o + 15] | (f[o + 16] << 8)) : 0;
  return { capacity: level, charging: f[o + 9] === 8 || (current > 0 && current < 0x8000) };
}
const LOGITECH_CENTURION = { usagePage: 0xffa0, usage: 0x01, interface: 3 };
// Report 50 of Logitech's newer headsets: 50 23 <length> 00 <payload>. The headset is asked where its battery
// feature 0x0104 is, then for <level> <the level in tens, as G HUB shows it> <state>: 1 and 2 charging, 3 full.
// Behind a receiver the payload goes through its bridge at index 3 (centurionSteps); the bridge event
// 03 00 00 00 and the refusal FF 03 1A mean the headset isn't there. On its own cable there is no bridge
// (centurionCableSteps). Software id 0x0a, so G HUB's own answers (0x0b, 0x0f) are skipped.
const isCenturion = (f, length) => f.length >= length && f[0] === 0x50 && f[1] === 0x23;
const centurionOff = (f) => (f[4] === 0x03 && !f[5] && !f[6] && !f[7]) || (f[4] === 0xff && f[5] === 0x03 && f[6] === 0x1a);
const centurionLevel = (level, state) => (level < 1 || level > 100 ? null : { capacity: level, charging: state === 1 || state === 2 });
function centurionSteps(levelAt = 11) {
  return [{
    request: pad([0x50, 0x23, 0x0a, 0x00, 0x03, 0x1a, 0x00, 0x05, 0x00, 0x00, 0x0a, 0x01, 0x04], 64),
    parse: (f) => (!isCenturion(f, 12) ? null : centurionOff(f) ? OFFLINE
      : f[4] !== 0x03 || f[5] !== 0x10 || f[9] !== 0x00 || f[10] !== 0x0a || f[11] === 0 ? null : { _battery: f[11] }),
  }, {
    request: (reading) => (reading._battery ? pad([0x50, 0x23, 0x08, 0x00, 0x03, 0x1a, 0x00, 0x03, 0x00, reading._battery, 0x0a], 64) : null),
    parse: (f, productId, reading) => (!isCenturion(f, 14) ? null : centurionOff(f) ? OFFLINE
      : f[4] !== 0x03 || f[5] !== 0x10 || f[9] !== reading._battery || f[10] !== 0x0a ? null : centurionLevel(f[levelAt], f[13])),
  }];
}
function centurionCableSteps() {
  return [{
    request: pad([0x50, 0x23, 0x05, 0x00, 0x00, 0x0a, 0x01, 0x04], 64),
    // a length of 5 is our own question handed back
    parse: (f) => (!isCenturion(f, 7) || f[2] === 0x05 || f[4] !== 0x00 || f[5] !== 0x0a || f[6] === 0 ? null : { _battery: f[6] }),
  }, {
    request: (reading) => (reading._battery ? pad([0x50, 0x23, 0x03, 0x00, reading._battery, 0x0a], 64) : null),
    parse: (f, productId, reading) => (!isCenturion(f, 9) || f[4] !== reading._battery || f[5] !== 0x0a ? null : centurionLevel(f[6], f[8])),
  }];
}

// EPOS "Capricorn" datagrams (hiyufan/eposctl, MIT: decompiled from EPOS Gaming Suite, checked on an
// H3PRO dongle): report 1 on FFFF/0001, 01 EB FE 01 00 <kind> <node> <body length> <CRC-8 of the body,
// poly 07 init FF> 00 <group> <command> <values>, all u16 little-endian. Group 12 command 03 is the
// battery percent; node 4 is the headset; kind 3005 means it couldn't reach the headset.
function eposCrc(bytes) {
  let c = 0xff;
  for (const b of bytes) {
    c ^= b;
    for (let i = 0; i < 8; i++) c = c & 0x80 ? ((c << 1) ^ 0x07) & 0xff : (c << 1) & 0xff;
  }
  return c;
}
const EPOS_BATTERY_BODY = [0x12, 0x00, 0x03, 0x00];
function eposBattery(f) {
  if (f.length < 19 || f[0] !== 0x01 || f[1] !== 0xeb || f[2] !== 0xfe) return null;
  const length = f[9] | (f[10] << 8);
  if (length < 4 || 13 + length > f.length || f[13] !== 0x12 || f[14] !== 0 || f[15] !== 0x03 || f[16] !== 0) return null;
  if (f[5] === 0x05 && f[6] === 0x30) return OFFLINE;
  if (length < 6 || f[7] !== 4 || eposCrc(f.slice(13, 13 + length)) !== f[11] || f[17] > 100) return null;
  return { capacity: f[17] };
}

// Jabra's GN protocol: report 5, GET battery (0x46 = GET, 6 bytes) of 0x12 0x02. dst 0x04 is the
// headset behind a Link dongle, 0x08 a headset on its own USB. HeadsetControl jabra_gnp_protocol.hpp.
const JABRA_SEQ = 0x5a;
function jabraStep(dst) {
  return {
    request: pad([0x05, dst, 0x00, JABRA_SEQ, 0x46, 0x12, 0x02], 64),
    parse(f) {
      if (f.length < 9 || f[0] !== 0x05 || (f[4] >> 6) !== 3 || f[3] !== JABRA_SEQ) return null;
      if (f[5] === 0xfe) return [0xf3, 0xf4, 0xf5].includes(f[6]) ? OFFLINE : null;
      if (f[5] !== 0x12 || f[6] !== 0x02) return null;
      return f[8] >= 1 && f[8] <= 100 ? { capacity: f[8], charging: !!(f[7] & 0x01) } : null;
    },
  };
}

// NuPhy IO's GetFunc request for one byte at offset off: 55 05 00 <sum> 01 <off lo> <off hi> 00.
const nuphyFuncRequest = (off) => [0x00, 0x55, 0x05, 0x00, (1 + (off & 0xff) + (off >> 8)) & 0xff, 0x01, off & 0xff, off >> 8, 0x00];
// The battery byte of the keyboard's current mode (NuPhy IO getBatteryState: mode x 64 + 32).
const nuphyOffset = (reading) => ((reading && reading._nuphyMode) || 0) * 64 + 32;

// DAREU's TG firmware reply (tgdevice.js; ALL IN ONE 1.5.8.26 TgUsbHidDevice.GetBatteryStatus/CmdProcess): a
// 65-byte read, or one starting with report id 0x0A or a byte with no low nibble, has the report id first,
// which is dropped. Then byte 0's low nibble 2 = ok, the echo 07 80 at [2]-[3], [6] status (1 charging, 2 fast
// charging), [7] the level, [8] the maximum; the app drops a level or maximum over 100.
function dareuTgBattery(f) {
  const g = f.length === 65 || (f.length > 0 && (f[0] === 0x0a || (f[0] & 0x0f) === 0)) ? f.slice(1) : f;
  if (g.length < 9 || (g[0] & 0x0f) !== 2 || g[2] !== 0x07 || g[3] !== 0x80) return null;
  if (g[7] > 100 || g[8] > 100) return null;
  const charging = g[6] === 1 || g[6] === 2;
  if (g[7] === 0) return charging ? { charging } : OFFLINE;
  return { capacity: g[7], charging };
}

const dareuTg = (reportId, target) => ({
  via: 'feature', request: pad([reportId, target, 0x04, 0x07, 0x80], 65), reportId, length: 65, wait: 50, tries: 6, parse: dareuTgBattery,
});

// Akko's 2.4G keyboard receiver (the Akko entry): feature report 0 comes back with the report-id byte first;
// Akko's own byte numbers start after it.
const akkoData = (f) => (f.length > 0 && f[0] === 0 ? f.slice(1) : f);
const akkoMode = (f) => { const g = akkoData(f); return g.length >= 2 && g[0] === 0xaa && g[1] === 0x55 ? {} : null; };
function akkoBattery(f) {
  const g = akkoData(f);
  if (g.length < 4 || g[0] > 1 || g[1] < 1 || g[1] > 100 || g[2] > 1 || g[3] > 1) return null;
  return g[0] === 1 && g[2] === 0 ? { capacity: g[1], charging: false } : OFFLINE;
}
// ROYALAXE's answer to the same FB: 01 <level> <charging> 01 00 01, or 00 <last level> 00 00 00 00 when it's off.
function royalaxeBattery(f) {
  const g = akkoData(f);
  if (g.length < 6 || g[1] < 1 || g[1] > 100 || g[2] > 1) return null;
  if (g[0] === 0) return OFFLINE;
  return g[0] === 1 && g[3] === 1 && g[4] === 0 && g[5] === 1 ? { capacity: g[1], charging: g[2] === 1 } : null;
}

// Shinetek's status answer (the keyboards on 1a2c:8fff): AA 55 CC 33 0E <level> <link: 0 none, 1 2.4G, 3 cable> <1 charging>.
function shinetekBattery(f, wired) {
  if (f.length < 8 || f[0] !== 0xaa || f[1] !== 0x55 || f[2] !== 0xcc || f[3] !== 0x33 || f[4] !== 0x0e) return null;
  if (f[6] === 0) return wired ? null : OFFLINE;
  if (f[6] > 3 || f[5] < 1 || f[5] > 100) return null; // FF: a moment without a level, as the cable goes in or out
  return f[7] === 1 ? { capacity: f[5], charging: true } : { capacity: f[5] };
}

// ASUS Gear Link's earbud battery reply (the Cetra Open entry): CC 12 12 00 00 <left> <right> <case>.
function cetraOpenLevel(f) {
  if (f.length < 8 || f[0] !== 0xcc) return null;
  if (f[1] === 0xff && f[2] === 0xaa) return OFFLINE;
  if (f[1] !== 0x12 || f[2] !== 0x12) return null; // the receiver's own events (22 ..) and other replies
  const buds = [f[5], f[6]].filter((v) => v >= 1 && v <= 100);
  return buds.length ? { capacity: Math.min(...buds) } : OFFLINE;
}

// ATK HUB's EVISION_V2 keyboard replies (the YOGO 75 PRO entry): AA, byte 2 = FF an error, the request code
// echoed at bytes 5-6, data from byte 8.
const atkEvisionReply = (f, code) => f.length >= 10 && f[0] === 0xaa && f[5] === code && f[6] === 0;
const atkEvisionStart = (f) => (!atkEvisionReply(f, 0x01) ? null : f[2] === 0xff ? OFFLINE : {});
function atkEvisionPower(f) {
  if (!atkEvisionReply(f, 0x02)) return null;
  if (f[2] === 0xff) return OFFLINE;
  const charging = f[9] === 2;
  if (f[8] === 0 && !charging) return OFFLINE;
  return f[8] === 0 ? { charging } : { capacity: Math.min(f[8], 100), charging };
}

// PMO's SDK replies (KRUX Drox): AA <cmd> echoed, 55 at byte 7 when done.
const pmoReply = (f, cmd) => f.length >= 9 && f[0] === 0xaa && f[1] === cmd && f[7] === 0x55;
// PMOHub's battery status (AA 30, length 0x18): {battery: min(100, t[8]), charging: t[9]}.
const PMO_STEPS = [
  { request: pad([0x00, 0xaa, 0x10, 0, 0, 0], 33), parse: (f) => (pmoReply(f, 0x10) ? {} : null) },
  {
    request: pad([0x00, 0xaa, 0x30, 0, 0, 0x18], 33),
    parse: (f) => (!pmoReply(f, 0x30) || f[8] < 1 ? null : { capacity: Math.min(f[8], 100), charging: f.length > 9 && f[9] > 0 }),
  },
  { request: pad([0x00, 0xaa, 0x11, 0, 0, 0], 33), noReply: true, wait: 30, parse: () => null },
];

// The U1 dongle 19f5:2620 refuses NuPhy IO's reads: on a real Air75 V3 ISO Dongle it answered GetBase and
// GetFunc (offsets 20, 60, A0) with AA <cmd> FF <the request's bytes 3-7> and no data, and pushed nothing
// (found by fanatic789, PR #450).
const nuphyRefused = (f, cmd, productId) => productId === 0x2620 && f.length >= 3 && f[0] === 0xaa && f[1] === cmd && f[2] === 0xff;
const NUPHY_NO_LEVEL = 'keyboard gives no battery level over its 2.4 GHz dongle';

// The battery question of BY Tech's keyboard SDK in its plain form (see the VGN V98Pro V4 entry).
const BYTECH_KEYBOARD = {
  request: (() => { const r = pad([0x09, 0x87, 0x00, 0x00, 0x01, 0x00, 0x00], 64); r[63] = 0xff - (r.slice(0, 63).reduce((a, b) => a + b, 0) % 256); return r; })(),
  parse(f) {
    const o = f[0] === 0x09 ? 1 : 0;
    if (f.length < o + 8 || f[o] !== 0x87 || f[o + 1] !== 0 || f[o + 3] !== 0x01 || f[o + 4] !== 0) return null;
    if (f[o + 5] < 2 || f[o + 5] > 56 || f[o + 6] < 1 || f[o + 6] > 100) return null;
    return { capacity: f[o + 6], charging: (f[o + 7] & 0xf0) !== 0 };
  },
};
// Keychron's B3 06 (see the Ultra-Link 8K entry).
const keychronMouse = {
  request: pad([0xb3, 0x06], 64),
  // Keychron Launcher also takes the receiver's pushed status, b6 e2 <mode> <linked> <charging> <level>
  // (its "monitor-base" frame; #164's scan: b6 e2 01 01 00 55 = 85 %, the owner's level)
  parse: (f) => (f.length >= 6 && f[0] === 0xb6 && f[1] === 0xe2
    ? (f[3] !== 1 ? null : f[5] >= 1 && f[5] <= 100 ? { capacity: f[5], charging: f[4] !== 0 } : null)
    : f.length < 21 || f[0] !== 0xb4 || f[1] !== 0x06 ? null
    : (f[20] & 0x7f) === 0 || (f[20] & 0x7f) > 100 ? OFFLINE : { capacity: f[20] & 0x7f, charging: f[20] >= 0x80 }),
};
// Keychron's 1K mouse question (see the Keychron Link entry), at the report's real length and at the short one.
const keychron1k = (length, extra) => ({
  via: 'feature', request: pad([0x51, 0x06], 21), reportId: 0x51, length, wait: 200, tries: 4, ...extra,
  parse: (f) => (f.length < 13 || f[0] !== 0x51 || f[1] !== 0x06 || f[11] < 1 || f[11] > 100 ? null
    : { capacity: f[11], charging: (f[12] & 3) !== 0 }),
});
const KEYCHRON_1K = [keychron1k(1001, { optional: true }), keychron1k(21, { request: (reading = {}) => (reading.capacity ? null : pad([0x51, 0x06], 21)) })];
// NuPhy's sum, over the bytes as sent.
const nuphySum = (f) => (f.slice(4).reduce((a, b) => a + b, 0) & 0xff) === f[3];
// NuPhy IO's GetFunc 05 reply for the battery byte at offset off (see the NuPhy entry):
// AA 05 <key> <sum> 01 <off lo> <off hi> 00 <value XOR key>. The key is 0 on a cable; dongles may use one (MyFinder).
function nuphyBattery(f, off = 0x20, productId) {
  if (nuphyRefused(f, 0x05, productId)) throw new Error(NUPHY_NO_LEVEL);
  if (f.length < 9 || f[0] !== 0xaa || f[1] !== 0x05 || f[4] !== 1 || f[5] !== (off & 0xff) || f[6] !== (off >> 8) || f[7] !== 0) return null;
  if (!nuphySum(f)) return null;
  const value = f[8] ^ f[2];
  const level = value & 0x7f;
  return level >= 1 && level <= 100 ? { capacity: level, charging: (value & 0x80) !== 0 } : null;
}
// GetBase (the current mode), then GetFunc for that mode's battery byte.
const NUPHY_STEPS = [
  {
    request: [0x00, 0x55, 0x04, 0x00, 0x10, 0x10, 0x00, 0x00, 0x00],
    parse(f, p) {
      if (nuphyRefused(f, 0x04, p)) throw new Error(NUPHY_NO_LEVEL);
      if (f.length < 9 || f[0] !== 0xaa || f[1] !== 0x04 || f[5] !== 0 || f[6] !== 0) return null;
      const mode = f[8] ^ f[2];
      return { _nuphyMode: mode <= 7 ? mode : 0 };
    },
  },
  { request: (reading) => nuphyFuncRequest(nuphyOffset(reading)), parse: (f, p, reading) => nuphyBattery(f, nuphyOffset(reading), p) },
];

// MCHOSE QHW battery request (see the K87 V3 entry), with a running sequence byte.
let qhwSeq = 0;
function qhwRequest() {
  const f = [0x4d, 1, 3, 0, 4, 9, 0, (qhwSeq = (qhwSeq + 1) & 0xff)];
  return [...f, f.slice(2).reduce((x, b) => x ^ b, 0)];
}

// HECATE G5 Max reply, as HECATE's own app reads it (Connecter_G5Max::TryHandleDeviceParam, HECATE 1.2.0,
// read 2026-12-01): <report> 35 BB <length, counted from the next byte> 00 <linked> <level> <charge>. On
// the receiver (D0) <linked> 1 is the headset on the air and anything else is the headset off; on the
// cable (E0) it is always there. The level is <level> % 101; charging only when <charge> % 3 == 1 (2 is
// full). A length of 1 is the request read back.
// The G3 MAX dock says 0 there with the headset on (D0 35 BB 0A 00 00 49 00 = 73 %, EdifierGuard's capture), so for
// the G3 MAX only a 0 without a level is off.
function hecateBattery(f, report, linkAlwaysSaid = true) {
  if (f.length < 8 || f[0] !== report || f[1] !== 0x35 || f[2] !== 0xbb || f[3] < 3 || f[4] !== 0) return null;
  if (report === 0xd0 && f[5] !== 1 && (linkAlwaysSaid || f[6] === 0)) return OFFLINE;
  const level = f[6] % 101;
  if (level < 1) return null;
  return f[3] >= 4 ? { capacity: level, charging: f[7] % 3 === 1 } : { capacity: level };
}

// A HECATE G5 Max entry: HECATE's app picks the collections by their Windows path (its device JSON:
// hid_for_device for the request, hid_for_led for the ED 01 wake-up); 0xFF02/0x0002 stays as a fallback.
function hecate(name, productIds, report, query, wake, extra = {}) {
  return {
    // one family, so the headset on its cable joins its receiver's or base's card
    name, family: 'HECATE G5 Max', kind: 'headset', vendorId: 0x35bb, productIds, ...extra,
    channel: [{ path: query }, { usagePage: 0xff02, usage: 0x02 }],
    steps: [{ request: [report, 0x35, 0xbb, 0x01, 0x00], parse: (f) => hecateBattery(f, report, extra.family !== 'HECATE G3 Max') }],
    wake: { channel: { path: wake }, request: [0xed, 0x01], waitMs: 200 },
  };
}

// The Keychron Link-KM's answer to B2: {} when a Nape Pro is linked in one of its slots, OFFLINE when it has a
// slot but isn't linked, null when it has none.
function napeLinked(f) {
  if (f.length < 17 || f[0] !== 0xb2) return null;
  // each slot: vid lo hi, pid lo hi, status (Keychron Launcher: getVpid([re[3],re[2]],[re[5],re[4]])); the
  // Nape Pro is 3434:0440 in Keychron's product list
  const slot = [2, 7, 12].find((o) => ((f[o + 3] << 8) | f[o + 2]) === 0x0440);
  // Paired but not linked: it is off. Another mouse on the same receiver must not lend it its level.
  return slot === undefined ? null : f[slot + 4] === 1 ? {} : OFFLINE;
}

// MCHOSE's 55 65 status, as its M HUB reads it: 2 on battery, 3 charging, 4 full, 26 asleep. A 55 0A
// frame is the dongle saying the headset is off (HeadsetControl fifine_ht6, the same protocol).
// The HyperX Cloud Core (Avnera) battery request: millivolts at 11-12, 05 at 9 while charging.
// Asks the dongle if the headset is on: byte 11 of the answer is 1 on, 3 off (FF 0C 05 .. 03 0E on
// 0951:170B). Optional, as some dongles only hand back FF 01 00 here.
function hyperxCoreLink() {
  return { ...avneraStep([0xff, 0x07, 0x00, 0xfd, 0x04, 0x00, 0x00, 0x02, 0x82, 0x03, 0x05, 0x29, 0x0f, 0x00, 0x00, 0x03, 0x68, 0x10], (f) => (
    f.length < 13 || f[0] !== 0xff || f[1] !== 0x0c || f[2] !== 0x05 ? null : f[11] === 1 ? {} : f[11] === 3 ? OFFLINE : null
  ), { wait: 20, tries: 10 }), optional: true };
}
// NGENUITY's own curves for the Cloud Stinger Core, in 10 % steps.
const TENS = [100, 90, 80, 70, 60, 50, 40, 30, 20, 10, 0];
const STINGER_CORE_CURVE = curve([4121, 4042, 3954, 3905, 3838, 3785, 3763, 3738, 3700, 3651, 3517], TENS);
const STINGER_CORE_CHARGING_CURVE = curve([4130, 4090, 4050, 4000, 3967, 3946, 3930, 3916, 3871, 3831, 3400], TENS);
function hyperxCoreStep(points = CLOUD_FLIGHT_CURVE, chargingPoints = points) {
  return avneraStep([0xff, 0x07, 0x00, 0xfd, 0x04, 0x0c, 0xf1, 0x02, 0x01, 0x04, 0xf0, 0x0c], (f) => {
    if (f.length < 13 || f[0] !== 0xff || f[1] !== 0x12 || f[3] !== 0xfe) return null;
    const mv = f[11] | (f[12] << 8);
    if (mv < MV_MIN || mv > MV_MAX) return mv === 0 ? OFFLINE : null;
    if (f[9] === 0x06 && points !== CLOUD_FLIGHT_CURVE) return { capacity: 100, charging: false, voltageMv: mv }; // full
    return { capacity: fromVoltage(mv, f[9] === 0x05 ? chargingPoints : points), charging: f[9] === 0x05, voltageMv: mv };
  }, { wait: 20, tries: 8 });
}

// Jackrabbit firmware's RAW81 v2 framing (jdlien/ak820-pro, raw81; as the #307 owner's tested reader
// builds it): C6 <session> <sequence hi lo> <CRC-16/CCITT-FALSE of the rest, hi lo> <mask> <25 bytes of the
// command after its 07, each XOR mask>. The dongle treats 5A 5B 5C 61 as window bytes, so none of them may
// appear in the packet or in the 81 + packet byte sum. The keyboard answers 07 13 02 ..: byte 6 bit 3 set =
// no battery, 24-25 the level in permille (LE), 26-27 mV, 30 the state (2 charging, 3 full, 4 USB), byte 5
// the radio module's raw percent.
const RAW81_WINDOW = new Set([0x5a, 0x5b, 0x5c, 0x61]);
function crc16Ccitt(bytes) {
  let crc = 0xffff;
  for (const b of bytes) {
    crc ^= b << 8;
    for (let i = 0; i < 8; i += 1) crc = crc & 0x8000 ? ((crc << 1) ^ 0x1021) & 0xffff : (crc << 1) & 0xffff;
  }
  return crc;
}
function raw81Packet(session, sequence, command) {
  const body = command.slice(1).concat(new Array(25).fill(0)).slice(0, 25);
  let mask = 0;
  while (RAW81_WINDOW.has(mask) || body.some((b) => RAW81_WINDOW.has(b ^ mask))) mask += 1;
  const header = [0xc6, session, sequence >> 8, sequence & 0xff];
  const tail = [mask, ...body.map((b) => b ^ mask)];
  const crc = crc16Ccitt(header.concat(tail));
  return header.concat([crc >> 8, crc & 0xff], tail);
}
function raw81Request() {
  const clean = (bytes) => !bytes.some((b) => RAW81_WINDOW.has(b));
  for (let tries = 0; tries < 4096; tries += 1) {
    const session = 1 + Math.floor(Math.random() * 255);
    const sequence = Math.floor(Math.random() * 65536);
    if (session === 0x81 || !clean([session, sequence >> 8, sequence & 0xff])) continue;
    const packet = raw81Packet(session, sequence, [0x07, 0x13, 0x02]);
    if (clean(packet) && !RAW81_WINDOW.has((0x81 + packet.reduce((a, b) => a + b, 0)) & 0xff)) return packet;
  }
  return null;
}
function raw81Battery(f) {
  if (f.length < 31 || f[0] !== 0x07 || f[1] !== 0x13 || f[2] !== 0x02) return null;
  if (f[6] & 0x08) return null; // no battery
  const permille = f[24] | (f[25] << 8);
  const capacity = permille <= 1000 ? Math.floor((permille + 5) / 10) : (f[5] <= 100 ? f[5] : null);
  if (capacity === null) return null;
  const mv = f[26] | (f[27] << 8);
  return { capacity, charging: f[30] === 2, ...(mv > 0 && mv < 0xffff ? { voltageMv: mv } : {}) };
}

function mchoseStatus(f) {
  if (f.length < 4 || f[0] !== 0x55) return null;
  if (f[1] === 0x0a) return OFFLINE;
  if (f[1] !== 0x65) return null;
  if (f[3] === 26) return OFFLINE;
  if (f[3] < 2 || f[3] > 4 || f[2] < 1) return null;
  return { capacity: clampPercent(f[2]), charging: f[3] === 3 };
}

// Slipstream V2 reply: <endpoint> .. 01 02 <status> <lo> <hi>, tenths of a percent.
const bragiCharge = (value) => (value === 1 ? { charging: true } : value === 2 || value === 3 ? { charging: false } : null);
function slipstreamV2(endpoint, parse = bragiBattery) {
  return (f) => {
    if (f.length < 7 || f[0] !== endpoint || f[2] !== 0x01 || f[3] !== 0x02) return null;
    if (f[4] !== 0x00) return OFFLINE;
    return parse(f[5] | (f[6] << 8));
  };
}

// On its cable it can't be off: an error answer means the other session byte is the right one.
const vanguardCable = (sessionByte) => {
  const step = (property, parse, extra) => ({
    request: pad([0x00, 0x00, 0x01, sessionByte, 0x02, property], 65), ...extra,
    parse: (f) => (f.length < 7 || f[0] !== 0x00 || f[2] > 0x01 || f[3] !== 0x02 || f[4] !== 0x00 ? null : parse(f[5] | (f[6] << 8))),
  });
  return [step(0x0f, bragiBattery), step(0x10, bragiCharge, { optional: true, timeoutMs: 600 })];
};

// LeadJoy's answers: A5 <length> CC <MessagePack> <sum of the bytes before it>. Only what they use is read: small
// maps, short strings and small integers. Returns undefined for anything else.
function readMsgPack(bytes) {
  let i = 0;
  const value = () => {
    const b = bytes[i++];
    if (b === undefined) throw new Error('short');
    if (b <= 0x7f) return b;
    if (b >= 0xe0) return b - 256;
    if ((b & 0xf0) === 0x80) {
      const map = {};
      for (let n = b & 0x0f; n > 0; n--) { const k = value(); map[k] = value(); }
      return map;
    }
    if ((b & 0xf0) === 0x90) return Array.from({ length: b & 0x0f }, value);
    if ((b & 0xe0) === 0xa0) { const n = b & 0x1f; i += n; return String.fromCharCode(...bytes.slice(i - n, i)); }
    if (b === 0xc0) return null;
    if (b === 0xc2 || b === 0xc3) return b === 0xc3;
    if (b === 0xcc || b === 0xd0) return bytes[i++];
    if (b === 0xcd || b === 0xd1) { i += 2; return (bytes[i - 2] << 8) | bytes[i - 1]; }
    throw new Error('unknown type');
  };
  try { return value(); } catch (_) { return undefined; }
}
const mojhonStep = {
  request: pad([0x00, 0xa5, 0x04, 0x04, 0xad], 65),
  parse: (f) => (f.length < 6 || f[0] !== 0xa5 || f[1] !== 0x06 || f[2] !== 0x04
    || f[5] !== ((f[0] + f[1] + f[2] + f[3] + f[4]) & 0xff) ? null : levelIn(f[3], f[4] === 1)),
};
function leadjoyBattery(f) {
  if (f.length < 6 || f[0] !== 0xa5 || f[2] !== 0xcc) return null;
  const message = readMsgPack(Array.from(f.slice(3)));
  if (!message || message.c !== 14 || message.e || !message.r || !(message.r.mb >= 1 && message.r.mb <= 100)) return null;
  return { capacity: message.r.mb, charging: message.r.cs === 1 };
}

// BEITONG's plain frame: 02 15 <percent> .. <1 = charging in the low nibble>. On newer receivers every byte after
// the report id is scrambled: enc(x) = S[high nibble] and the low nibble ^ 8 (krisgfx9 beitong.cpp, confirmed
// on 5128 and 5146); padding stays plain. Both forms are taken, as the ids' lists disagree.
const BEITONG_S = [0x0, 0xa, 0x6, 0xf, 0x1, 0xc, 0x2, 0x9, 0xe, 0x3, 0x7, 0xd, 0x4, 0xb, 0x5, 0x8];
const beitongDecode = (b) => (BEITONG_S.indexOf(b >> 4) << 4) | ((b & 0x0f) ^ 0x08);
function beitongBattery(f) {
  if (f.length < 5 || f[0] !== 0x02 || (f[1] !== 0x15 && f[1] !== 0xad)) return null;
  const [level, state] = f[1] === 0xad ? [beitongDecode(f[2]), beitongDecode(f[4])] : [f[2], f[4]];
  return level < 1 || level > 100 ? null : { capacity: level, charging: (state & 0x0f) === 1 };
}
// The 5146 answers about one question in five while awake.
const beitongStep = (command) => ({ request: pad([0x02, command], 64), timeoutMs: 3000, againMs: 400, parse: beitongBattery });

// Alienware's mice answer C0 0A <length> ..; 03 there means the mouse is asleep.
const alienwareMouse = (parse, asleep = true) => ({
  request: pad([0x00, 0xc0, 0x0a], 65),
  parse: (f) => (f.length < 12 || f[0] !== 0xc0 || f[1] !== 0x0a ? null : f[2] === 0x03 ? (asleep ? OFFLINE : null) : parse(f)),
});
const msiProBattery = (f) => (f.length < 10 || f[6] !== 0x05 || f[8] < 1 || f[8] > 100 ? null : { capacity: f[8], charging: f[9] === 0x01 });
const levelIn = (level, charging) => (level >= 1 && level <= 100 ? { capacity: level, charging } : null);

function blackSharkV3x(command, parse) {
  const request = pad([0x07, 0x00, 0x03, 0x00, 0x00, 0x00, 0x02, 0x07, command], 64);
  request[62] = request.slice(3, 61).reduce((x, b) => x ^ b, 0);
  return {
    via: 'feature', request, reportId: 0x07, length: 64, wait: 50, tries: 4,
    parse(f) {
      if (f.length < 63 || f[0] !== 0x07 || f[1] !== 0x02 || f[2] !== 0x03 || f[7] !== 0x07 || f[8] !== command) return null;
      if (f[62] !== f.slice(3, 61).reduce((x, b) => x ^ b, 0)) return null;
      return parse(f[10]);
    },
  };
}

const blackSharkV3xSteps = () => [
  blackSharkV3x(0x80, (v) => (v >= 1 && v <= 100 ? { capacity: v } : OFFLINE)), blackSharkV3x(0x84, (v) => ({ charging: v === 1 })),
];

function razerAirohaSteps() {
  const ask = (size, command, id, parse, extra) => {
    const request = pad([0x02, id, 0x60, 0x00, 0x00, 0x00, size, ...command], 64);
    request[62] = request.slice(3, 62).reduce((x, b) => x ^ b, 0);
    return {
      request, ...extra,
      parse: (f) => (f.length < 11 || f[0] !== 0x02 || f[1] !== 0x02 || f[2] !== 0x60 || f[7] !== command[0] || f[8] !== command[1] ? null : parse(f)),
    };
  };
  return [
    ask(0, [0x00, 0x87], 0x00, () => ({}), { optional: true, timeoutMs: 600 }),
    ask(0, [0x07, 0x80], 0x00, (f) => (f[10] === 0 ? OFFLINE : { capacity: clampPercent(f[10]) })),
    ask(2, [0x07, 0x84], 0x00, (f) => (f[10] > 5 ? null : { charging: [1, 4, 5].includes(f[10]) }), { optional: true, timeoutMs: 600 }),
  ];
}

// Razer's protocol 40 over feature report 2: 02 <status> <transaction id> 00 00 00 <size> <class> <command>
// <data>, XOR of bytes 3-61 at 62. command = [size, class, command, ...data].
function razerFeature40(command, parse, id) {
  const request = pad([0x02, 0x00, id, 0x00, 0x00, 0x00, ...command], 64);
  request[62] = request.slice(3, 62).reduce((x, b) => x ^ b, 0);
  return {
    via: 'feature', request, reportId: 0x02, length: 64, wait: 110, tries: 4,
    parse: (f, productId, reading) => (f.length < 11 || f[0] !== 0x02 || f[1] !== 0x02 || f[2] !== id
      || f[7] !== command[1] || f[8] !== command[2] ? null : parse(f, productId, reading)),
  };
}

// Armoury Crate's steps for the Strix Go (HaloBattery asus.py), about 160 mV lower while charging.
// Millivolts outside what a Li-ion cell can read are a stray frame (HaloBattery's 2500-4500 check).
const MV_MIN = 2500;
const MV_MAX = 4500;

function strixGo(f) {
  if (f.length < 13 || f[0] !== 0xff) return null;
  if (f[1] === 0x00) return OFFLINE;
  if (f[1] !== 0x1b) return null;
  const charging = f[9] === 0x0a;
  const raw = f[11] | (f[12] << 8);
  if (raw < MV_MIN || raw > MV_MAX) return raw === 0 ? OFFLINE : null;
  const mv = raw - (charging ? 160 : 0);
  const capacity = mv >= 4100 ? 100 : mv >= 3800 ? 75 : mv >= 3700 ? 50 : mv >= 3500 ? 25 : 10;
  return { capacity, charging, voltageMv: mv };
}

function hyperxAlpha2Steps() {
  return [
    { request: pad([0x52, 0x01], 64), parse: (f) => (f.length < 3 || f[0] !== 0x53 || f[1] !== 0x01 ? null : f[2] ? {} : OFFLINE) },
    { request: pad([0x50, 0x02], 64), parse: (f) => (f.length < 4 || f[0] !== 0x51 || f[1] !== 0x02 || f[2] < 1 || f[2] > 100 ? null : { capacity: f[2], charging: f[3] === 1 }) },
  ];
}

// Pulsefire Dart and Haste Wireless: 51 00 02 EC 05 comes while the dongle has no level: not 5 %.
const hyperxHeartbeat = (kind) => ({
  request: pad([0x00, 0x51], 65),
  parse: (f) => (f.length < 6 || f[0] !== 0x51 || f[1] !== 0 || f[2] !== 0 || f[3] !== kind || f[4] < 1 || f[4] > 100 ? null
    : { capacity: f[4], charging: f[5] === 1 }),
});

// ROG keyboards' 12 01 reply (G-Helper AsusKeyboard.cs ParseBattery): 12 01 .. .. .. <level> .. ..
// <charging>, FF AA when asleep, at the start or where the level goes.
function asusKeyboard(f, levelAt) {
  if ((f[0] === 0xff && f[1] === 0xaa) || (f[0] === 0x12 && f[5] === 0xff && f[6] === 0xaa)) return OFFLINE;
  if (f.length < Math.max(9, levelAt + 1) || f[0] !== 0x12 || f[1] !== 0x01) return null;
  if (f[levelAt] < 1 || f[levelAt] > 100) return null;
  return { capacity: f[levelAt], charging: f[8] === 1 };
}

function lofreeFrame(command) {
  const f = new Array(17).fill(0);
  f[0] = 0x08; f[1] = command; f[5] = 0x80;
  f[16] = (0x55 - f.reduce((a, b) => a + b, 0)) & 0xff;
  return f;
}
function lofreeSteps() {
  return [
    { request: lofreeFrame(0x03), parse: (f) => (f.length < 7 || f[0] !== 0x08 || f[1] !== 0x03 ? null : f[6] === 1 ? {} : OFFLINE) },
    { request: lofreeFrame(0x04), parse: (f) => (f.length < 8 || f[0] !== 0x08 || f[1] !== 0x04 || f[6] < 1 || f[6] > 100 ? null : { capacity: f[6], charging: !!f[7] }) },
  ];
}

// The Nordic framing of Darmoshark's N5 and the OGM: a request sums to 0xA1. An answer doesn't have to
// (41 00 8c 01 00 00 1d .. at 29 %, HaloBattery PR #613; the maker's hub never checks it), and byte 3 is 1 or 3.
function nordicRequest(type, last) {
  return pad([0x00, type, 0x00, 0x81, 0x01], 64).concat([last]);
}
function nordicBattery(f) {
  if (f.length < 64 || (f[0] & 0x3f) !== 0x01 || (f[3] !== 0x01 && f[3] !== 0x03)) return null;
  const level = f[6] === 0x15 && f[7] === 0x19 ? f[11] : f[6];
  if (level < 1 || level > 100) return null;
  // 1 and 3 charging, 2 full (darmoshark.cc, Keychron Launcher); anything else isn't a charge state
  const state = level === f[11] && f[6] === 0x15 && f[7] === 0x19 ? f[10] : f[5];
  return state <= 3 ? { capacity: level, charging: state === 1 || state === 3 } : { capacity: level };
}

function aerox3Gen2(opcode) {
  return (f) => (f.length < 3 || f[0] !== opcode || f[2] === 0xff || f[2] > 100 ? null : f[2] === 0 ? OFFLINE : { capacity: f[2], charging: f[1] === 1 });
}

function vaxeeStep(command, parse) {
  return {
    via: 'feature', request: pad([0x0e, 0xa5, command, 0x01, 0x01], 64), reportId: 0x0e, length: 64, wait: 100, tries: 3,
    // 03 at byte 3 acknowledges a write
    parse: (f) => (f.length < 6 || f[0] !== 0x0e || f[1] !== 0xa5 || f[2] !== command || f[3] === 0x03 ? null : parse(f[5])),
  };
}

function ninjutsoStep(command, parse) {
  return {
    via: 'feature', request: pad([0x06, command, 0x00, 0x00, 0x01], 16), reportId: 0x06, length: 16, wait: 30, tries: 4,
    parse: (f) => (f.length < 9 || f[0] !== 0x06 || f[1] !== command ? null : parse(f[8])),
  };
}
const NINJUTSO_CHANNELS = [{ usagePage: 0xff01 }, { usagePage: 0xff00 }, { usagePage: 0xff02 }];
const NINJUTSO_STEPS = [
  ninjutsoStep(0x12, (v) => (v >= 1 && v <= 100 ? { capacity: v } : null)),
  ninjutsoStep(0x11, (v) => ({ charging: v !== 0 })), // NinjaForce: any non-zero value is charging
];
const NINJUTSO_ONLINE = ninjutsoStep(0x13, (v) => (v === 1 ? {} : OFFLINE)); // receivers: is the mouse online

// On the charger these mice say 100 whatever the level is (53 % -> 100 a minute later, HaloBattery #792),
// so the last level from before the cable stays until the mouse says it is full.
let deluxLevel = null;
function deluxBattery(f) {
  if (f.length < 20 || f[0] !== 0x0c || f[2] !== 0x20 || f[18] < 1 || f[18] > 100) return null;
  if (f[19] === 1 && f[18] === 100 && deluxLevel !== null) return { capacity: deluxLevel, charging: true };
  deluxLevel = f[18];
  return { capacity: f[18], charging: f[19] === 1 };
}
const deluxStep = () => ({ via: 'feature', request: deluxRequest, reportId: 0x0c, length: 33, wait: 50, tries: 4, parse: deluxBattery });

let deluxSeq = 0;
function deluxRequest() {
  deluxSeq = (deluxSeq + 1) & 0xff;
  return pad([0x0c, 0x01, 0x20, 0x00, deluxSeq], 33);
}

// YXT mice (vendor b6a4), as YXT's own web driver reads them (device.yxt-tech.com, ReadConnStaBatLev, read
// 2026-12-22; issue #593): feature report 6, 41 bytes with the id, on FF01/0001. Request: byte 3 = 81 (read
// CONNSTA_BATLEV), 4 a sequence number, 8 = 3 (bytes wanted). Answer: 81 at 3, 0 at 5, 8 not 0, then 9 = the
// mouse is linked, 10 = level with bit 7 for charging, 11 = the chip. MarcoVilera/peripheral-battery reads the
// WG9RD the same way; wushuai0802/myfinder-device-battery checked 40c1 on hardware (75 %).
let yxtSeq = 0;
function yxtRequest(selector = 0x00) {
  yxtSeq = (yxtSeq % 255) + 1;
  return pad([0x06, 0x00, selector, 0x81, yxtSeq, 0x00, 0x00, 0x00, 0x03], 41);
}
// On the cable byte 9 is 0 and says nothing: a GB-WM18W on b6a4:4000 sent 06 00 00 81 01 00 00 00 03 00 E4 03 while it
// charged, and its maker's app ignores the byte there (krisgfx9/Wireless-Device-Battery-Monitor, gamebooster.cpp, #4261).
function yxtBattery(f, onCable = false) {
  if (f.length < 12 || f[0] !== 0x06 || f[3] !== 0x81 || f[5] !== 0x00 || f[8] === 0x00) return null;
  if (!f[9] && !f[10] && !f[11]) return null; // our own request read back, no answer yet
  if (!f[9] && !onCable) return OFFLINE;
  const capacity = f[10] & 0x7f;
  return capacity < 1 || capacity > 100 ? null : { capacity, charging: (f[10] & 0x80) !== 0 };
}
const yxtSteps = (onCable) => [{ via: 'feature', request: () => yxtRequest(), reportId: 0x06, length: 41, wait: 120, tries: 5, parse: (f) => yxtBattery(f, onCable) }];
// The CY receiver b832:0011 (issue #640) answers the same question with 10 at byte 2: an owner's USB capture of
// FURYCUBE's own app on a G11 (krisgfx9/Wireless-Device-Battery-Monitor issue #4588, gamebooster.cpp) has
// 06 00 10 81 01 00 00 00 03 -> 06 00 10 81 01 00 00 00 03 01 1F 08 (linked, 31 %), read about 310 ms later.
const CY_STEPS = [{
  via: 'feature', request: () => yxtRequest(0x10), reportId: 0x06, length: 41, wait: 310, tries: 3,
  parse: (f) => (f[2] === 0x10 ? yxtBattery(f) : null),
}];
// [cable, receiver]: the mice in that driver's list. Its keyboards (4100/4101) are left out.
const YXT_MICE = [[0x40a0, 0x40a1, 'Fantech KANATA WIRELESS WG9RD'], [0x4000, 0x4001, 'YXT M100'], [0x4002, 0x4003, 'YXT M120'],
  [0x4080, 0x4081, 'YXT M200'], [0x4090, 0x4091, 'YXT M210'], [0x40a2, 0x40a3, 'YXT M320'], [0x40b0, 0x40b1, 'YXT M400'],
  [0x40c0, 0x40c1, 'YXT M450']];

// ASUS ROG and TUF mice in G-Helper's lists (AsusMouse.cs, Models/*.cs) with a percent-level battery,
// read like the Gladius III AimPoint: 12 07 on interface N, page 0xFF01 when Windows shows it, else
// the interface's collection. Some take a 64-byte report (+ in G-Helper). [wireless, cable, name, iface, 64-byte cable]
const ASUS_MICE = [
  [0x1a1a, 0x1a18, 'ROG Chakram X', 0],
  // The first ROG Chakram (G-Helper Chakram.cs, #437): receiver 18e5, cable 18e3; level in quarters.
  [0x18e5, 0x18e3, 'ROG Chakram', 0, false, true],
  [0x197f, 0x197d, 'ROG Gladius III Wireless', 0],
  [null, 0x1a70, 'ROG Gladius III AimPoint', 0],
  [0x1b0c, 0x1b0a, 'ROG Gladius III AimPoint EVA-02', 0],
  [0x1a94, 0x1a92, 'ROG Harpe Ace Aim Lab Edition', 0],
  [null, 0x1b67, 'ROG Harpe Ace Extreme', 0],
  [null, 0x1b63, 'ROG Harpe Ace Mini', 0, true],
  [null, 0x1c69, 'ROG Harpe II Ace', 0, true],
  [null, 0x1b16, 'ROG Keris II Ace', 0],
  [null, 0x1c0c, 'ROG Keris II Origin', 0, true],
  [null, 0x1d4c, 'ROG Keris II Origin', 0, true],
  [0x1a68, 0x1a66, 'ROG Keris Wireless AimPoint', 0],
  [0x1a24, null, 'MD200', 2],
  [0x1cd3, 0x1cd5, 'ProArt MD301', 3],
  [0x1979, 0x1977, 'ROG Spatha X', 0],
  [0x19f4, null, 'TUF Gaming M4 Wireless', 0],
  [0x1a8d, null, 'TX Gaming Mouse', 0],
  [0x1af5, 0x1af3, 'TX Gaming Mouse Mini', 0],
  [0x1c57, 0x1c56, 'TUF Gaming Mini Miku Edition', 0],
  // These count in quarters (G-Helper KerisWireless.cs, PugioII.cs, GladiusIIWireless.cs; three more projects).
  [0x1960, 0x195e, 'ROG Keris Wireless', 0, false, true],
  [0x1a59, 0x1a57, 'ROG Keris Wireless EVA Edition', 0, false, true],
  [0x1908, 0x1906, 'ROG Pugio II', 0, false, true],
  [0x18a0, null, 'ROG Gladius II Wireless', 2, false, true],
];
// Newer mice from ASUS's own web driver (Gear Link, read 2026-12-22), which has their ids and this layout but not
// the report id a receiver takes: 0, or 3 as on the shared receivers. Not confirmed on hardware.
const ASUS_NEW_MICE = [
  [0x1dbf, 0x1db0, 'ROG Gladius IV Ace'], [0x1e4f, 0x1e4e, 'ROG Gladius IV Ace Max'], [0x1e32, 0x1e2f, 'ROG Harpe II Ace Mini'],
  [0x1e52, 0x1e51, 'ROG Harpe II Ace Mini Demon1 Edition'], [0x1de0, 0x1dde, 'ROG Spatha X 65K'], [0x1e4b, 0x1e4a, 'ROG Harpe II Ace PBZ Edition'],
  [0x1dc2, 0x1dc0, 'ROG Chakram II'], [null, 0x1d7a, 'ROG Harpe II Extreme Edition 20'],
];
// The same for keyboards: 0, or 2 as on the shared receivers. Those marked 'omni' are read through ASUS's shared
// receivers (rog-omni.js), so only their cable is here.
const ASUS_NEW_KEYBOARDS = [
  [[0x1df1, 0x1e3d], [0x1def, 0x1e3b], 'ROG Falchion Ace HE'], [[0x1e05, 0x1e41], [0x1e03, 0x1e3f], 'ROG Falchion Ace TKL HE'],
  [[], [0x1c2f], 'ROG Falcata', 'omni'], [[], [0x1ce8, 0x1e0a, 0x1e5b], 'ROG Strix Morph 96', 'omni'],
  [[0x1da0], [0x1d9e], 'ROG Azoth II'], [[], [0x1da2], 'ROG Azoth Extreme Edition 20', 'omni'], // the Azoth 96 HE (1c10) has its own entry below, read on hardware
  [[0x1d6a], [0x1d68], 'TX75 Analog'], [[], [0x1d45], 'ProArt Keyboard KD300', 'omni'],
];
function asusMice() {
  const entries = [];
  for (const [wireless, cable, name, iface, short, quarters] of ASUS_MICE) {
    const channel = [{ usagePage: 0xff01, interface: iface }, { interface: iface }];
    const parse = quarters ? asusMouseQuarters : asusMouse;
    if (wireless) entries.push({ name: `ASUS ${name}`, kind: 'mouse', vendorId: 0x0b05, productIds: [wireless], channel, steps: [{ request: pad([0x00, 0x12, 0x07], 65), parse }] });
    // On their cable, the mice without a receiver of their own here belong with the ROG OMNI receiver,
    // the Harpe II Ace with its SPEEDNOVA receiver (cable.js pairs them by family).
    const family = wireless || name === 'ROG Gladius III AimPoint' ? undefined : name === 'ROG Harpe II Ace' ? 'ASUS ROG Harpe II Ace' : 'ASUS ROG OMNI receiver';
    if (cable) entries.push({ name: `ASUS ${name} (cable)`, family, kind: 'mouse', wired: true, vendorId: 0x0b05, productIds: [cable], channel, steps: [{ request: pad([0x00, 0x12, 0x07], short ? 64 : 65), parse }] });
  }
  for (const [wireless, cable, name] of ASUS_NEW_MICE) {
    const base = { kind: 'mouse', vendorId: 0x0b05, channel: { usagePage: 0xff01 } };
    if (wireless) entries.push({ ...base, name: `ASUS ${name}`, productIds: [wireless], steps: [{ request: pad([0x00, 0x12, 0x07], 64), reportIds: [0x00, 0x03], parse: asusMouse }] });
    entries.push({ ...base, name: `ASUS ${name} (cable)`, ...(wireless ? {} : { family: 'ASUS ROG Harpe II Ace' }), wired: true, productIds: [cable], steps: [{ request: pad([0x00, 0x12, 0x07], 64), parse: asusMouse }] });
  }
  const shifted = (f) => asusKeyboard(f[0] === 0x02 ? f.slice(1) : f, 5);
  for (const [wireless, cables, name, omni] of ASUS_NEW_KEYBOARDS) {
    const base = { kind: 'keyboard', vendorId: 0x0b05, channel: { usagePage: 0xff00, usage: 0x01 } };
    if (wireless.length) entries.push({ ...base, name: `ASUS ${name}`, productIds: wireless, steps: [{ request: pad([0x00, 0x12, 0x01], 64), reportIds: [0x00, 0x02], parse: shifted }] });
    const family = !omni ? undefined : cables.includes(0x1d45) ? 'ASUS ProArt Keyboard KD300' : cables.includes(0x1c2f) ? 'ASUS ROG Harpe II Ace' : 'ASUS ROG OMNI receiver';
    entries.push({ ...base, name: `ASUS ${name} (cable)`, family, wired: true, productIds: cables, steps: [{ request: pad([0x00, 0x12, 0x01], 64), parse: shifted }] });
  }
  // ROG Strix Carry (AA cells): level in quarters at byte 6 on interface 1, no charging (G-Helper StrixCarry.cs).
  entries.push({
    name: 'ASUS ROG Strix Carry', kind: 'mouse', vendorId: 0x0b05, productIds: [0x18b4], channel: { interface: 1 },
    steps: [{
      request: pad([0x00, 0x12, 0x07], 65),
      parse: (f) => (f[0] === 0xff && f[1] === 0xaa ? OFFLINE : f.length < 7 || f[0] !== 0x12 || f[1] !== 0x07 || f[6] < 1 || f[6] > 4 ? null : { capacity: f[6] * 25 }),
    }],
  });
  // The Harpe II Ace's SPEEDNOVA 8K receiver takes it as report 3, like the OMNI receiver (HaloBattery:
  // 03 12 07 00 00 35 02 14 fd 0e = 53 %).
  // The ROG Strix Impact II Wireless (0x1949, issue #343) answers the same 12 07 with its level in
  // quarters: G-Helper's StrixImpactIIWireless reads packet[5] * 25 (on mi_00). Not confirmed yet.
  entries.push({
    name: 'ASUS ROG Strix Impact II Wireless', kind: 'mouse', vendorId: 0x0b05, productIds: [0x1949],
    channel: [{ usagePage: 0xff01, interface: 0 }, { interface: 0 }],
    steps: [{ request: pad([0x00, 0x12, 0x07], 65), parse: asusMouseQuarters }],
  });
  entries.push({ name: 'ASUS ROG Harpe II Ace (receiver)', family: 'ASUS ROG Harpe II Ace', kind: 'mouse', vendorId: 0x0b05, productIds: [0x1ad0], channel: { usagePage: 0xff01 }, steps: [{ request: pad([0x03, 0x12, 0x07], 64), parse: asusMouse }] });
  // ROG Raikiri II Xbox Wireless controller on its dongle (0b05:1c92, issue #565): the same ROG 12 query as
  // report B0 with 04, on FF03/0001: B0 12 04 00 00 <level> .. <charging at 10>. HaloBattery's Raikiri build
  // (its issue #269) read 65 % on a real dongle while Armoury Crate showed 65 %; the owner's scan here has
  // B0 12 04 00 00 60 .. (96 %, near the 99 % they saw) and B0 FF AA, ROG's "nothing answered". The
  // charging byte is ASUS GearLink's label, seen changing with the cable in HaloBattery's #269. Not confirmed here yet. 1c91 is the pad on
  // its cable, in the same Gear Link table.
  entries.push({
    name: 'ASUS ROG Raikiri II', kind: 'controller', vendorId: 0x0b05, productIds: [0x1c92, 0x1c91],
    channel: { usagePage: 0xff03, usage: 0x01 },
    steps: [{
      request: pad([0xb0, 0x12, 0x04], 64),
      parse: (f) => {
        if (f.length >= 3 && f[0] === 0xb0 && f[1] === 0xff && f[2] === 0xaa) return OFFLINE;
        if (f.length < 11 || f[0] !== 0xb0 || f[1] !== 0x12 || f[2] !== 0x04 || f[5] < 1 || f[5] > 100) return null;
        return { capacity: f[5], charging: f[10] === 1 };
      },
    }],
  });
  return entries;
}

function vgnKing() {
  return {
    request: pad([0x20, 0x11, 0x00, 0x28, 0x01, 0x00, 0x01, 0x00, 0x08], 64),
    parse: (f) => (f.length < 18 || f[0] !== 0x20 || f[8] !== 0x08 || f[17] < 1 || f[17] > 100 ? null : { capacity: f[17] }),
  };
}

// EVGA X20 (issue #518), as EVGA Unleash RGB 1.0.28.0 reads it (EDispNetLib.dll X20HidDevice.GetDeviceBatteryInfo,
// read 2026-12-15): feature report 0, 65 bytes, on the 0xFFFF collection: 00 <status> <packet 00> <device: 02 on
// the 2.4G receiver 3842:2402, 00 on the cable 3842:2420> <size 02> <type 00 device info> <83 DeviceBatteryInfoGet>.
// EVGA sets it, waits 20 ms, gets it back and wants status A1 (A0 busy, A2 failed, A3 unsupported), 10 tries;
// [7] charging (1 = charging), [8] percent (EVGA shows 0 as "?"). Status A4 is the sleeping mouse (OpenRGB
// EVGAMouseController IsAsleepPacket). The ffa0 report 4 frames 04 06 01/00 are EVGA's ConnectWireless notice,
// not a level. Not confirmed on hardware.
function evgaX20Battery(device) {
  return {
    via: 'feature', request: pad([0x00, 0x00, 0x00, device, 0x02, 0x00, 0x83], 65), reportId: 0x00, length: 65, wait: 20, tries: 10,
    parse: (f) => (f.length < 9 ? null : f[1] === 0xa4 ? OFFLINE : f[1] !== 0xa1 || f[8] < 1 || f[8] > 100 ? null
      : { capacity: f[8], charging: f[7] === 1 }),
  };
}

function pulsarFusion2(register, parse) {
  const request = new Array(65).fill(0);
  request[2] = 0x08; request[3] = register; request[4] = 0x01;
  const sum = request.slice(1, 63).reduce((a, b) => a + b, 0);
  request[63] = sum & 0xff; request[64] = sum >> 8;
  return {
    via: 'feature', request, reportId: 0x00, length: 65, wait: 20, tries: 50,
    // Status 05 with the request echoed is the dongle with no mouse (pulsar-mouse-linux _transact).
    parse: (f) => (f.length < 8 || f[2] !== 0x08 || f[3] !== register ? null : f[1] === 0x05 ? OFFLINE : f[1] !== 0x01 ? null : parse(f[7])),
  };
}

const gwolvesOld = (link) => ({
  via: 'feature', request: pad([0x00, 0x00, 0x02, 0x8f, link], 65), reportId: 0x00, length: 65, wait: 50, tries: 4,
  parse: (f) => {
    const i = [0, 1, 2].find((o) => f[o] === 0xa1 && f[o + 1] === 0x02 && f[o + 2] === 0x8f);
    if (i === undefined) return [0, 1, 2].some((o) => f[o] === 0xa0 && f[o + 1] === 0x02 && f[o + 2] === 0x8f) ? OFFLINE : null; // A0: asleep
    if (f.length < i + 6) return null;
    const level = f[i + 5];
    return level >= 1 && level <= 100 ? { capacity: level, charging: f[i + 4] === 1 } : null;
  },
});
const gwolvesNew = {
  via: 'feature', request: pad([0x00, 0x00, 0x00, 0x02, 0x02, 0x00, 0x83], 65), reportId: 0x00, length: 65, wait: 100, tries: 4,
  parse: (f) => {
    const i = [0, 1].find((o) => (f[o] === 0xa1 || f[o] === 0xa2) && f[o + 3] === 0x02 && f[o + 5] === 0x83); // the driver takes both
    if (i === undefined || f.length < i + 8) return null;
    const level = f[i + 7];
    return level >= 1 && level <= 100 ? { capacity: level, charging: f[i + 6] === 1 } : null;
  },
};
const PULSAR_FUSION2_STEPS = [pulsarFusion2(0x81, (v) => (v === 0xff ? OFFLINE : v >= 1 && v <= 100 ? { capacity: v } : null)), { ...pulsarFusion2(0x83, (v) => ({ charging: v === 1 })), optional: true }];

const DEVICES = [
  // Headsets
  {
    name: 'SteelSeries Arctis 1', kind: 'headset', vendorId: STEELSERIES, productIds: [0x12b3, 0x12b6, 0x12d5, 0x12d7],
    channel: { usagePage: 0xff43, usage: 0x0202, interface: 3 },
    steps: [{ request: [0x06, 0x12], parse: (f) => (f.length < 4 || f[0] !== 0x06 || f[1] !== 0x12 ? null : f[2] === 0x01 ? OFFLINE : { capacity: clampPercent(f[3]) }) }],
  },
  {
    name: 'SteelSeries Arctis 7', kind: 'headset', vendorId: STEELSERIES, productIds: [0x1252, 0x1260, 0x1280],
    channel: { usagePage: 0xff43, usage: 0x0202, interface: 5 },
    steps: [arctis7Level()],
  },
  {
    // The 2018 dongle keeps the last level while the headset is off, so the link is asked first: 06 14 ->
    // 06 14 03 = linked (Linux hid-steelseries, HaloBattery). A dongle that doesn't answer it is read as before.
    name: 'SteelSeries Arctis 7 (2018)', family: 'SteelSeries Arctis 7', kind: 'headset', vendorId: STEELSERIES, productIds: [0x12ad],
    channel: { usagePage: 0xff43, usage: 0x0202, interface: 5 },
    steps: [{
      request: [0x06, 0x14], optional: true, timeoutMs: 600,
      parse: (f) => (f.length < 3 || f[0] !== 0x06 || f[1] !== 0x14 ? null : f[2] === 0x03 ? {} : OFFLINE),
    }, arctis7Level()],
  },
  {
    name: 'SteelSeries Arctis 7+', kind: 'headset', vendorId: STEELSERIES, productIds: [0x220e, 0x2212, 0x2216, 0x2236],
    channel: NOVA_CHANNEL,
    steps: [{
      request: STATUS_REQUEST,
      parse: (f) => (f.length < 4 || f[0] !== 0xb0 ? null : f[1] === 0x01 || f[1] === 0x02 ? OFFLINE
        : { capacity: scale(f[2], 0, 4), charging: f[3] === 0x01 }),
    }],
  },
  {
    name: 'SteelSeries Arctis 9', kind: 'headset', vendorId: STEELSERIES, productIds: [0x12c2, 0x12c4],
    channel: { interface: 0 },
    steps: [{
      request: [0x00, 0x20],
      // AA 01 = linked. 55 is no status and 03 the last one kept, both with the headset off
      // (Linux hid-steelseries, Arctis-Sound-Manager arctis_9.yaml).
      parse: (f) => (f.length < 5 ? null : f[0] === 0x55 || f[0] === 0x03 || (f[0] === 0xaa && f[1] !== 0x01) ? OFFLINE
        : f[0] !== 0xaa ? null : f[4] === 0xff ? OFFLINE : { capacity: scale(f[3], 0x64, 0x9a), charging: f[4] === 0x01 }),
    }],
  },
  {
    // 2255 and 2264 are Nova 5X revisions in Arctis-Sound-Manager's nova_5.yaml (not seen by anyone here yet).
    name: 'SteelSeries Arctis Nova 3P/5', kind: 'headset', vendorId: STEELSERIES, productIds: [0x2269, 0x226d, 0x2232, 0x2253, 0x2255, 0x2264],
    channel: NOVA_CHANNEL, steps: [{ request: STATUS_REQUEST, parse: novaWireless }],
  },
  {
    name: 'SteelSeries Arctis Nova 7', kind: 'headset', vendorId: STEELSERIES,
    // 22ab: the WoW edition after its update, in percent (GG's own spec, through Arctis-Sound-Manager)
    productIds: [0x22ab, 0x2202, 0x2206, 0x223a, 0x2258, 0x227a, 0x227e, 0x229e, 0x22a1, 0x22a4, 0x22a5, 0x22a9, 0x22ad, 0x220a, 0x22a7, 0x2298],
    channel: NOVA_CHANNEL, steps: [{ request: STATUS_REQUEST, parse: nova7 }],
  },
  {
    // Arctis Nova 4 and 4X: GG's own spec for the dongle, as Arctis-Sound-Manager writes it down: B0 <link: 3 on>
    // <level 0-4> <1 charging, 2 plugged in, 3 on battery>. Owners' scans of 12f2 show the collection. Not
    // confirmed on hardware.
    name: 'SteelSeries Arctis Nova 4', kind: 'headset', vendorId: STEELSERIES, productIds: [0x12f2, 0x12f6],
    channel: NOVA_CHANNEL,
    steps: [{
      request: STATUS_REQUEST,
      parse: (f) => (f.length < 4 || f[0] !== 0xb0 ? null : f[1] !== 0x03 ? OFFLINE : f[2] > 4 ? null
        : { capacity: scale(f[2], 0, 4), charging: f[3] === 0x01 }),
    }],
  },
  {
    // Arctis Pro Wireless, its base station's command collection (Linux hid-steelseries; an owner's Windows log:
    // 00 41 -> 04 02, 00 40 -> 02 00 = 50 %). The answers don't repeat the question: byte 1 is 02 for the link
    // (04 linked, 02 off) and 00 for the level (0-4). The level is stale while the headset is off, so the link is
    // asked first. No charging flag. Not confirmed on hardware here.
    name: 'SteelSeries Arctis Pro Wireless', kind: 'headset', vendorId: STEELSERIES, productIds: [0x1290],
    channel: { usagePage: 0xff00, usage: 0x01, interface: 0 },
    steps: [
      { request: pad([0x00, 0x41, 0xaa], 33), parse: (f) => (f.length < 2 || f[1] !== 0x02 ? null : f[0] === 0x04 ? {} : f[0] === 0x02 ? OFFLINE : null) },
      { request: pad([0x00, 0x40, 0xaa], 33), parse: (f) => (f.length < 2 || f[1] !== 0x00 || f[0] > 4 ? null : { capacity: f[0] * 25 }) },
    ],
  },
  {
    // Issue #313: "Cannot write". On interface 4 the base station has two vendor collections: 0xFFC0/0x0001
    // takes output report 6 and 0xFF00/0x0001 only report 7 (rigstats SteelSeriesBaseStation.cs, read on
    // hardware with GG's level; Wireless-Device-Battery-Monitor #805), so 06 B0 goes to 0xFFC0 only, short,
    // and hidapi pads it. The reply starts 06 B0: byte 6 the level 0-8, byte 15 01 off / 02 charging on the
    // cable (HeadsetControl, Linux-Arctis-Manager). 225d is a later revision. Not confirmed on hardware here.
    name: 'SteelSeries Arctis Nova Pro Wireless', kind: 'headset', vendorId: STEELSERIES, productIds: [0x12e0, 0x12e5, 0x225d],
    channel: [{ interface: 4, usagePage: 0xffc0, usage: 0x01 }, { interface: 4, usagePage: 0xffc0 }],
    steps: [{
      request: [0x06, 0xb0],
      parse: (f) => (f.length < 16 || f[0] !== 0x06 || f[1] !== 0xb0 ? null : f[15] === 0x01 ? OFFLINE
        : f[6] > 8 || (!f[6] && !f[15]) ? null : { capacity: scale(f[6], 0, 8), charging: f[15] === 0x02 }),
    }],
  },
  {
    name: 'HyperX Cloud Alpha Wireless', kind: 'headset', vendorId: HP, productIds: [0x098d],
    steps: hyperxAlphaSteps(),
  },
  {
    // The same headset on its Kingston-era dongles (HeadsetControl and two more projects list both ids with the
    // same frames). Not confirmed on hardware.
    name: 'HyperX Cloud Alpha Wireless (Kingston)', kind: 'headset', vendorId: KINGSTON, productIds: [0x1743, 0x1765],
    steps: hyperxAlphaSteps(),
  },
  {
    // 1749 is the Cloud Flight for PlayStation (franco314/hyperx-battery, on Windows; HyperHeadset #30).
    name: 'HyperX Cloud Flight', kind: 'headset', vendorId: KINGSTON, productIds: [0x16c4, 0x1723, 0x1749],
    steps: [{
      request: pad([0x21, 0xff, 0x05], 20),
      parse(f) {
        if (f.length !== 15 && f.length !== 20) return null;
        const mv = (f[3] << 8) | f[4];
        if (mv < 3000) return null; // no live cell: another message, or no headset behind the dongle
        return { capacity: fromVoltage(mv, CLOUD_FLIGHT_CURVE), charging: mv > CLOUD_FLIGHT_CHARGING_MV, voltageMv: mv };
      },
    }],
  },
  {
    // The Cloud Flight under HP's vendor id (HyperHeadset #30: an owner's lsusb; the same code path there).
    name: 'HyperX Cloud Flight (HP)', kind: 'headset', vendorId: HP, productIds: [0x0e90],
    steps: [{
      request: pad([0x21, 0xff, 0x05], 20),
      parse(f) {
        if (f.length !== 15 && f.length !== 20) return null;
        const mv = (f[3] << 8) | f[4];
        if (mv < 3000) return null; // no live cell: another message, or no headset behind the dongle
        return { capacity: fromVoltage(mv, CLOUD_FLIGHT_CURVE), charging: mv > CLOUD_FLIGHT_CHARGING_MV, voltageMv: mv };
      },
    }],
  },
  {
    // Issue #180. From windows-taskbar-battery PR #2 (tested on Windows against NGENUITY's level)
    // and nogenuity's classic.rs, which send the same bytes: report 06 with BB 02 at bytes 14-15;
    // the answer (report 0x0b, as the #180 scan saw on ff13) echoes BB 02 at bytes 2-3, level at 7.
    // 1718 is the Kingston-era Cloud II Wireless on the same protocol (HaloBattery #192, HeadsetControl
    // PR #519); 0b92 is only in HyperHeadset's list.
    name: 'HyperX Cloud Flight S', kind: 'headset', vendorId: KINGSTON, productIds: [0x16ea, 0x16eb, 0x1718, 0x0b92],
    channel: { usagePage: 0xff13, usage: 0x01 },
    steps: [{
      request: pad([0x06, 0x00, 0x02, 0x00, 0x9a, 0x00, 0x00, 0x68, 0x4a, 0x8e, 0x0a, 0x00, 0x00, 0x00, 0xbb, 0x02], 62),
      parse: (f) => (f.length < 8 || f[0] === 0x0a || f[2] !== 0xbb || f[3] !== 0x02 ? null
        : f[7] === 0 || f[7] > 100 ? OFFLINE : { capacity: f[7] }),
    }, {
      request: pad([0x06, 0x00, 0x02, 0x00, 0x9a, 0x00, 0x00, 0x68, 0x4a, 0x8e, 0x0a, 0x00, 0x00, 0x00, 0xbb, 0x03], 62),
      optional: true, timeoutMs: 400,
      parse: (f) => (f.length < 5 || f[0] === 0x0a || f[2] !== 0xbb || f[3] !== 0x03 ? null : hyperxCharging(f[4])),
    }],
  },
  {
    // From auto94's HyperX-Cloud-2-Battery-Monitor (MainForm.cpp, tested on the Core on Windows):
    // write 66 89, the reply carries the level at byte 4 (issues #117, #145). The Cloud III answers
    // on 0xFF13/0x0001; for the Core that project takes the collection with the highest usage.
    name: 'HyperX Cloud III Wireless', kind: 'headset', vendorId: HP, productIds: [0x05b7, 0x0c9d, 0x0fcc], // 0fcc: other receiver (HaloBattery, HyperBatteryMonitor)
    channel: { usagePage: 0xff13, usage: 0x01 },
    steps: hyperxCloud3Steps(),
  },
  {
    // 0795 is the id it has while charging (HaloBattery #155, answers too); 069f is only in HyperHeadset.
    name: 'HyperX Cloud II Core Wireless', kind: 'headset', vendorId: HP, productIds: [0x0995, 0x0795, 0x069f],
    steps: hyperxCloud3Steps(),
  },
  {
    // Same project: 0c 02 03 01 00 06 on collection 0x01C0/0x0001, level at byte 6, 0xff while off
    // (issue #33).
    name: 'HyperX Cloud III S Wireless', kind: 'headset', vendorId: HP, productIds: [0x06be, 0x02cc], // 02cc: HaloBattery #106, 89 % = NGENUITY
    channel: { usagePage: 0x01c0, usage: 0x01 },
    steps: [hyperx01c0Level, hyperx01c0Charging],
  },
  {
    // Cloud Stinger 3 and CloudX Stinger 3 Wireless, the Cloud III S's exchange: PC receiver 01c6, PlayStation 03c6
    // (an owner confirmed the level), Xbox 0dc5 (HyperBatteryMonitor). Charging only comes as an event, so
    // it stays unknown. Not confirmed on hardware here.
    name: 'HyperX Cloud Stinger 3 Wireless', kind: 'headset', vendorId: HP, productIds: [0x01c6, 0x03c6, 0x0dc5],
    channel: { usagePage: 0x01c0, usage: 0x01 },
    steps: [hyperx01c0Level],
  },
  {
    // Cloud MIX 2: the same level question (HyperBatteryMonitor, HyperHeadset; an owner's log). No charging
    // source. Not confirmed on hardware.
    name: 'HyperX Cloud MIX 2', kind: 'headset', vendorId: HP, productIds: [0x0fae],
    channel: { usagePage: 0x01c0, usage: 0x01 },
    steps: [hyperx01c0Level],
  },
  {
    name: 'HyperX Cloud II Wireless', kind: 'headset', vendorId: HP, productIds: [0x0696],
    channel: { usagePage: 0xff90, usage: 0x0303, interface: 0 },
    steps: [
      cloud2Step(0x02, cloud2Level),
      cloud2Step(0x03, (f) => ({ charging: f[4] === 1 })),
    ],
  },
  {
    // The HP-era Cloud II Wireless dongle 03f0:018b (issue #87): its 0xFF90/0x0303 collection is not on
    // interface 0 either, so the entry above never matched it (the owner's 2.0.11 scan said "Driver:
    // none"), and its reports are 20 bytes, as the scan's 06 FF BB frames show. HyperHeadset
    // (cloud_ii_wireless_dts.rs) lists 018B and asks 06 FF BB 02 in 20 bytes, level at byte 7. The
    // scan's frames were the headset's own mute and link messages, with no level. Not confirmed yet.
    name: 'HyperX Cloud II Wireless (HP)', kind: 'headset', vendorId: HP, productIds: [0x018b],
    channel: { usagePage: 0xff90, usage: 0x0303 },
    steps: [
      cloud2Step(0x02, cloud2Level, 20),
      cloud2Step(0x03, (f) => ({ charging: f[4] === 1 }), 20),
    ],
  },
  {
    // HyperX Cloud Flight 2 Wireless 03f0:0ac1 (issue #150). NGENUITY can't be read, so this follows two
    // projects that read it on the headset: HyperBatteryMonitor (CloudFlight2Device.cs) asks 50 02 on
    // 0xFF90/0xFF00 and gets 51 02 <percent> <1 = on its cable>; vigil-watt (hyperx-cf2.md, measured
    // against NGENUITY 3.1.0) saw the same 51 02 answer and FB 13 00 <percent> pushed at every 1 % step.
    // The owner's scan caught the FB 0A link pushes on that collection. The two disagree on what FB 0A 00
    // means, so it isn't used. The request is sent short: Windows pads it to the collection's length.
    // Not confirmed yet.
    name: 'HyperX Cloud Flight 2 Wireless', kind: 'headset', vendorId: HP, productIds: [0x0ac1],
    channel: { usagePage: 0xff90, usage: 0xff00 },
    steps: [{
      request: [0x50, 0x02],
      parse(f) {
        if (f.length >= 4 && f[0] === 0x51 && f[1] === 0x02 && f[2] >= 1 && f[2] <= 100) return { capacity: f[2], charging: f[3] === 1 };
        if (f.length >= 4 && f[0] === 0xfb && f[1] === 0x13 && f[3] >= 1 && f[3] <= 100) return { capacity: f[3] };
        return null;
      },
    }],
  },
  {
    // Read like the Cloud II Wireless (auto94's HyperX-Cloud-2-Battery-Monitor, HyperHeadset), but its
    // 0xFF90/0x0303 collection is not on interface 0, so the Cloud II entry never matched it (issue #206).
    // HyperHeadset probes every interface on Windows for the same reason.
    // Its reports are 20 bytes long (the scan in #206 and HyperHeadset's packets), not 52.
    name: 'HyperX Cloud Stinger 2 Wireless', kind: 'headset', vendorId: HP, productIds: [0x0d93],
    channel: { usagePage: 0xff90, usage: 0x0303 },
    steps: [
      cloud2Step(0x02, cloud2Level, 20),
      cloud2Step(0x03, (f) => ({ charging: f[4] === 1 }), 20),
    ],
  },
  {
    // Woken the way HeadsetControl does it without switching to software mode (which pops in the
    // headset): the receiver's firmware and a heartbeat, then a heartbeat to the headset.
    // On Windows (issue #514; HeadsetControl #657, #521) MI_04 FF42:0001 takes a 64-byte output report with
    // id 0x02 and FF42:0002 has none: the 65-byte 00 02 .. write those projects send works on Linux only
    // (the kernel drops the 00), so it is framed like the Virtuoso SE (issue #99, on hardware).
    name: 'Corsair Void Wireless v2, HS80 MAX, Virtuoso MAX', family: 'Corsair Void Wireless v2', kind: 'headset', vendorId: 0x1b1c,
    // 2a03, 2a0f, 2a0c, 2a05, 2a12: Xbox and second ids of the same family in OpenLinkHub's devices.go.
    // 2a1a: the HS80 v2 MAX (HaloBattery #783, 84 % on hardware), where property 10 followed the cable.
    productIds: [0x2a08, 0x0a97, 0x2a02, 0x2a03, 0x2a0f, 0x2a0c, 0x2a05, 0x2a12, 0x2a1a],
    channel: { usagePage: 0xff42, usage: 0x01 },
    steps: [
      bragiStep([], BRAGI_RECEIVER, 0x13, () => ({})),
      bragiStep([], BRAGI_RECEIVER, 0x12, () => ({})),
      bragiStep([], BRAGI_HEADSET, 0x12, () => ({})),
      bragiStep([], BRAGI_HEADSET, 0x0f, bragiBattery),
      // the answer doesn't name its property, so anything but 0-3 is another one's
      { ...bragiStep([], BRAGI_HEADSET, 0x10, bragiCharge), optional: true, timeoutMs: 600 },
    ],
  },
  {
    // Slipstream receivers (issue #46) relay to the mouse or keyboard behind them (target 0x09). With
    // several paired, this reads the first one only. 1b7f (Dark Core RGB Pro SE) and 1ba6 were checked
    // on hardware by HaloBattery; 1b81, 1b66, 1b65, 2b00 and 1b94 are the same dongles in ckb-next and
    // OpenLinkHub's tables.
    name: 'Corsair Slipstream receiver', family: 'Corsair wireless mice', kind: 'mouse', vendorId: 0x1b1c,
    productIds: [0x1bdc, 0x1b7f, 0x1ba6, 0x1b81, 0x1b66, 0x1b65, 0x2b00, 0x1b94],
    channel: { usagePage: 0xff42 },
    steps: [olhStep(BRAGI_HEADSET, 0x0f, bragiBattery)],
    fallbackSteps: [
      bragiStep([0x00], BRAGI_RECEIVER, 0x12, () => ({})),
      bragiStep([0x00], BRAGI_HEADSET, 0x0f, bragiBattery),
    ],
  },
  {
    // The K65 PLUS Wireless dongle (HaloBattery #154, on hardware: 01 02 00 e8 03 = 100 %).
    name: 'Corsair K65 PLUS Wireless (dongle)', family: 'Corsair wireless keyboards', kind: 'keyboard', vendorId: 0x1b1c, productIds: [0x2b07],
    channel: { usagePage: 0xff42, usage: 0x01 }, // the 0x0002 notice channel is never written
    steps: [olhStep(BRAGI_HEADSET, 0x0f, bragiBattery)],
  },
  {
    // Corsair wireless mice on their cable answer for themselves (target 0x08): OpenLinkHub's *WU
    // packages (m75WU and others). 1bb5 (M65 RGB Ultra Wireless) is checked on hardware by
    // HaloBattery #411; the others are the same packages in OpenLinkHub and ckb-next.
    name: 'Corsair wireless mice (cable)', family: 'Corsair wireless mice', kind: 'mouse', wired: true, vendorId: 0x1b1c,
    productIds: [0x1bb5, 0x1bd6, 0x1b80, 0x1b7e, 0x1b4c, 0x1b5e, 0x1bb8, 0x1bdb, 0x2b22, 0x1bf1, 0x2b08, 0x1bf2, 0x1bb2, 0x2b32, 0x2b2e, 0x1b98],
    channel: { usagePage: 0xff42, usage: 0x01 },
    steps: [olhStep(BRAGI_RECEIVER, 0x0f, bragiBattery)],
    fallbackSteps: [bragiStep([0x00], BRAGI_RECEIVER, 0x0f, bragiBattery)],
  },
  {
    // NIGHTSWORD v2 on its cable: OpenLinkHub nightswordv2WU sends the SABRE v3 PRO cable's Slipstream
    // V2 frame (512-byte reports there; hidapi pads the 65-byte write). Level in tenths at bytes 5-6.
    name: 'Corsair NIGHTSWORD v2 (cable)', family: 'Corsair wireless mice', kind: 'mouse', wired: true, vendorId: 0x1b1c, productIds: [0x2b1c],
    channel: { usagePage: 0xff42, usage: 0x01 },
    steps: [{ request: pad([0x00, 0x00, 0x01, 0x01, 0x02, 0x0f], 65), parse: slipstreamV2(0x00) }],
  },
  {
    // Slipstream v2 receiver 2b1b (VANGUARD 96, VANGUARD AIR 99, NIGHTSWORD v2), read on hardware by HaloBattery
    // (#729: 01 00 01 02 00 b4 00 = 18 %). 2b3c is a second one in Corsair's own web hub. It goes silent
    // while the device is on its cable. Not confirmed on hardware here.
    name: 'Corsair Slipstream v2 receiver', family: 'Corsair VANGUARD', kind: 'keyboard', vendorId: 0x1b1c, productIds: [0x2b1b, 0x2b3c],
    channel: { usagePage: 0xff42, usage: 0x01 },
    steps: [{ request: pad([0x00, 0x01, 0x01, 0x01, 0x02, 0x0f], 65), parse: slipstreamV2(0x01) },
      { request: pad([0x00, 0x01, 0x01, 0x01, 0x02, 0x10], 65), parse: slipstreamV2(0x01, bragiCharge), optional: true, timeoutMs: 600 }],
  },
  {
    // VANGUARD 96 on its cable: 00 00 01 00 02 0F, answered with 00 where the receiver has 01 (HaloBattery #729:
    // 00 00 00 02 00 e8 03 = 100 %). The AIR 99 (2b21) is asked with session 1 in OpenLinkHub, the fallback.
    // Its reports are longer than 65 bytes; hidapi pads the write.
    name: 'Corsair VANGUARD (cable)', kind: 'keyboard', wired: true, vendorId: 0x1b1c, productIds: [0x2b0f, 0x2b21],
    channel: { usagePage: 0xff42, usage: 0x01 },
    steps: vanguardCable(0x00), fallbackSteps: vanguardCable(0x01),
  },
  {
    // K57 RGB Wireless on its receiver (BatteryTray's captured frames: 01 02 00 e8 03 = 100 %, property 10 = 03
    // full); the keyboard on its cable is 1b6e, in the entry below.
    name: 'Corsair K57 RGB Wireless', family: 'Corsair wireless keyboards', kind: 'keyboard', vendorId: 0x1b1c, productIds: [0x1b62],
    channel: { usagePage: 0xff42 },
    steps: [olhStep(BRAGI_HEADSET, 0x0f, bragiBattery), { ...olhStep(BRAGI_HEADSET, 0x10, bragiCharge), optional: true, timeoutMs: 600 }],
  },
  {
    // Corsair wireless keyboards on their cable (OpenLinkHub k70coretklWU, k100airWU, k70pmWU and
    // the K65 PLUS and MAKR 75 packages): target 0x08.
    name: 'Corsair wireless keyboards (cable)', family: 'Corsair wireless keyboards', kind: 'keyboard', wired: true, vendorId: 0x1b1c,
    productIds: [0x2b02, 0x2b10, 0x2b11, 0x2b23, 0x1bab, 0x1bb6, 0x2b04, 0x1b6e, 0x1bd3], // 1b6e K57, 1bd3 K70 PRO MINI's second id
    channel: { usagePage: 0xff42, usage: 0x01 },
    steps: [olhStep(BRAGI_RECEIVER, 0x0f, bragiBattery)],
    fallbackSteps: [bragiStep([0x00], BRAGI_RECEIVER, 0x0f, bragiBattery)],
  },
  {
    // 0x0a40 is a Virtuoso SE receiver HeadsetControl doesn't list yet (issue #99); its scan shows
    // the same Bragi replies.
    name: 'Corsair Virtuoso SE and XT', family: 'Corsair HS80 RGB, Virtuoso XT', kind: 'headset', vendorId: 0x1b1c,
    // 0a6b: the HS80 RGB Wireless receiver (HaloBattery, from ST1CKEL/HS80_Control); 0a3f: the Virtuoso
    // SE on its USB cable (OpenLinkHub virtuosoSEWU), which, like 0a3d, answers on 0x09
    // (HeadsetControl corsair_virtuoso_xt resolveTarget).
    // 0a42, 0a44: the first Virtuoso RGB Wireless; 0a73: the HS80 RGB's second receiver (OpenLinkHub,
    // BatteryTray). Not confirmed on hardware.
    productIds: [0x0a3e, 0x0a3d, 0x0a40, 0x0a64, 0x0a6b, 0x0a3f, 0x0a42, 0x0a44, 0x0a73],
    channel: { usagePage: 0xff42, usage: 0x01 },
    steps: [bragiStep([], BRAGI_HEADSET, 0x0f, bragiBattery)],
  },
  {
    name: 'Corsair Void and Virtuoso', kind: 'headset', vendorId: 0x1b1c,
    productIds: [0x1b1c, 0x1b27, 0x0a14, 0x0a16, 0x0a17, 0x0a1d, 0x0a1a, 0x1b2a, 0x1b23, 0x1b29, 0x0a55, 0x0a51, 0x0a52, 0x0a38, 0x0a4f, 0x0a2b, 0x0a75, 0x0a56],
    channel: { usagePage: 0xffc5, usage: 0x01, interface: 3 },
    steps: [{
      request: [0xc9, 0x64],
      parse(f) {
        if (f.length < 5 || f[0] !== 100) return null;
        if (f[4] === 0) return OFFLINE;
        return { capacity: clampPercent(f[2] & 0x7f), charging: f[4] === 4 || f[4] === 5 };
      },
    }],
  },
  {
    name: 'MCHOSE X9', kind: 'headset', vendorId: 0x3837, productIds: [0x6045],
    channel: { usagePage: 0xff90, usage: 0x01 },
    steps: [{
      request: pad([0x55, 0x65, 0x01], 64),
      parse: mchoseStatus,
    }],
  },
  {
    // MCHOSE V9 Turbo (3837:600d, issue #442): the V9 Turbo+'s M HUB read (55 65 01 on FF90). The
    // owner's scan has 55 65 32 02 at 50 % and 55 65 00 1a asleep; Wireless-Device-Battery-Monitor
    // (mchose_x9.rs, via HaloBattery #193/#215) reads 600D the same way, 60 % as M HUB showed. M HUB
    // itself was not reachable to re-read. Not confirmed on hardware here.
    name: 'MCHOSE V9 Turbo', kind: 'headset', vendorId: 0x3837, productIds: [0x600d],
    channel: { usagePage: 0xff90, usage: 0x01 },
    steps: [{ request: pad([0x55, 0x65, 0x01], 64), parse: mchoseStatus }],
  },
  {
    // Misiom Aries Pro (Actions, 39a5:3d21, issue #532): O HUB 1.2.2's ariesProBattery.js opens the
    // FF90/0001 collection, writes 55 70 in 64 bytes and takes the first 64-byte answer that starts
    // 55 70: byte 2 is the level, over 100 is refused. It has no charging or off state. Only this
    // request goes to FF90; FF82 is never touched. Not confirmed on hardware yet.
    name: 'Misiom Aries Pro', kind: 'headset', vendorId: 0x39a5, productIds: [0x3d21],
    channel: { usagePage: 0xff90, usage: 0x01 },
    steps: [{
      request: pad([0x55, 0x70], 64),
      parse: (f) => (f.length < 3 || f[0] !== 0x55 || f[1] !== 0x70 || f[2] < 1 || f[2] > 100 ? null : { capacity: f[2] }),
    }],
  },
  {
    // AULA A700 (C-Media dongle, issues #519, #520): AULA Hub 2.3.39's C-Media Xear Service
    // (CmXearService.exe, battery.rs) writes report 55 65 01 to the headset and reads 55 65 <level>
    // <status>: 2 on battery, 3 charging, 4 full (AULA's UI counts both as charging), 1A
    // disconnected. The owner's scan has 55 65 50 02 (80 %, as the generic reader showed) and
    // 55 65 00 1a, sent by the headset on its own. AULA's own lists name the A700 001f; AULA Hub
    // matches it by name, so 0001 counts only with the name. Not confirmed on hardware yet.
    name: 'AULA A700', kind: 'headset', vendorId: 0x38a6, productIds: [0x0001, 0x001f], product: /A700/i,
    channel: { usagePage: 0xff90, usage: 0x01 },
    steps: [{
      request: pad([0x55, 0x65, 0x01], 64),
      parse: (f) => {
        const reading = mchoseStatus(f);
        return reading && reading !== OFFLINE && f[3] === 4 ? { ...reading, charging: true } : reading;
      },
    }],
  },
  {
    // MCHOSE's "MC" headset protocol (MC_HEADSET_BATTERY above; issue #229).
    name: 'MCHOSE V9 Pro 2', kind: 'headset', vendorId: 0x3837, productIds: [0x6011],
    channel: { usagePage: 0xff07, usage: 0x0222 },
    steps: [MC_HEADSET_BATTERY],
  },
  {
    // MCHOSE R9 (3837:6013, issue #386): M HUB lists it next to the V9 Pro 2 as an MC-protocol
    // headset (MC_HEADSET_MODEL_KEYS, report 0x55, READ_BATTERY 0x0B, battery push 04 22). Its owner's
    // scan has both: 01 0B 01 4B and 04 22 01 4B (75 %, the headset at about 80 %), and 04 22 00 FF
    // while asleep.
    name: 'MCHOSE R9', kind: 'headset', vendorId: 0x3837, productIds: [0x6013],
    channel: { usagePage: 0xff07, usage: 0x0222 },
    steps: [MC_HEADSET_BATTERY],
  },
  {
    // HeadsetControl logitech_astro_a50_gen4 (issue #35): one reply per request, 02 STATUS LEN
    // PAYLOAD, status 0x02 = ok with payload. The base keeps the last level after the headset is
    // off, so the link (0x54, bit 1) is asked first. Battery 0x7c: bit 7 charging, the rest percent.
    // The replies don't say which request they answer, and a late link reply (02 02 01 02) read as the
    // battery showed 2 % now and then (issue #266), so a battery of 3 % or less isn't taken.
    // 002d and 002a are the Xbox edition's ids (WDBM astro.cpp, the same code), not confirmed on hardware.
    name: 'Astro A50 Gen 4', kind: 'headset', vendorId: 0x9886, productIds: [0x002c, 0x002d, 0x002a],
    channel: { usagePage: 0xff32, usage: 0x74 },
    steps: [
      { request: pad([0x02, 0x54, 0x00], 64), parse: (f) => (f.length < 4 || f[0] !== 0x02 || f[1] !== 0x02 ? null : f[3] & 0x02 ? {} : OFFLINE) },
      { request: pad([0x02, 0x7c, 0x00], 64), parse: (f) => (f.length < 4 || f[0] !== 0x02 || f[1] !== 0x02 || (f[3] & 0x7f) <= 3 ? null : { capacity: clampPercent(f[3] & 0x7f), charging: !!(f[3] & 0x80) }) },
    ],
  },
  {
    // HeadsetControl logitech_astro_a50 (Gen 5 base, issue #53): 02 0c LEN 00 CMD HANDLE ...;
    // battery is CMD 0x06, reply byte 6 = percent, byte 8 = docked/charging. Matched on CMD.
    // 0b0b is the A50 X: an owner read 95 % on Windows, as G HUB, and charging on the dock (HaloBattery #793).
    name: 'Astro A50 Gen 5, A50 X', kind: 'headset', vendorId: LOGITECH, productIds: [0x0b1c, 0x0b0b],
    channel: { usagePage: 0xff32 },
    steps: [{
      request: pad([0x02, 0x0c, 0x03, 0x00, 0x06, 0x0c], 64),
      // length 3 is our own question handed back
      parse: (f) => (f.length < 9 || f[0] !== 0x02 || f[1] !== 0x0c || f[2] <= 3 || f[4] !== 0x06 || f[6] > 100 ? null : { capacity: f[6], charging: f[8] !== 0 }),
    }],
  },
  {
    // MCHOSE keyboards on the 3837:3033 2.4G receiver (G75 V2, G87 V2, K87S, K99 V3; issue #50).
    // From MCHOSE's own web driver (M HUB, mchose.com.cn, the CZ SDK "glw" family): an unnumbered
    // 64-byte report on the collection with no usage, 55 <command> 00 <sum of the next four> <size>
    // <offset lo hi> 00. Command 5 reads the func config (getFuncConfig, offset 64 x profile): its
    // byte 32 (40 in the reply, which starts aa 05) is rf_battery in the low 7 bits and isCharging in
    // the top bit (getFuncConfigStructByData). Command 4, asked before 2026-12-01, is the base info,
    // which holds no battery. Profile 0 is read, as Wireless-Device-Battery-Monitor does (checked there
    // on a G75 V2 on this receiver). Not confirmed on hardware here.
    name: 'MCHOSE G75 V2, G87 V2, K87S, K99 V3 (2.4G)', kind: 'keyboard', vendorId: 0x3837, productIds: [0x3033],
    channel: { usagePage: 0x01, usage: null },
    steps: [{
      request: pad([0x00, 0x55, 0x05, 0x00, 0x38, 0x38, 0x00, 0x00, 0x00], 65),
      parse: (f) => (f.length < 41 || f[0] !== 0xaa || f[1] !== 0x05 || f[5] !== 0 || f[6] !== 0 ? null
        : (f[40] & 0x7f) === 0 ? null : { capacity: clampPercent(f[40] & 0x7f), charging: !!(f[40] & 0x80) }),
    }],
  },
  {
    // ASUS ROG Claymore II (issue #212), as G-Helper reads it (seerge/g-helper, ClaymoreII.cs; an owner's
    // log in its issue #5482): unnumbered output 12 01 on interface 1 (0xFF00/0x0001). The reply,
    // without the report id, is 12 01 .. .. .. <percent> .. .. <charging>; FF AA means asleep.
    // Only 12 01 is sent: G-Helper's other commands on this keyboard change its settings.
    // The same 12 01 reads ROG keyboards G-Helper lists with a battery (AsusKeyboard.cs, Models/Azoth.cs,
    // StrixScopeII.cs, StrixScopeRX.cs); HaloBattery confirmed it on an Azoth and an Azoth X: Azoth 1a83 /
    // its dongle 1a85, Azoth X 1c24 / 1c25, Azoth Extreme 1b3f and SE 1cef, Strix Scope II 96 Wireless
    // 1aae, Scope II 96 RX 1b78, Scope RX TKL Wireless 1a07.
    name: 'ASUS ROG Claymore II, Azoth, Strix Scope', kind: 'keyboard', vendorId: 0x0b05,
    productIds: [0x196b, 0x1a83, 0x1a85, 0x1c24, 0x1c25, 0x1b3f, 0x1cef, 0x1aae, 0x1b78, 0x1a07],
    channel: { usagePage: 0xff00, usage: 0x01 },
    steps: [{ request: pad([0x00, 0x12, 0x01], 65), parse: (f) => asusKeyboard(f, 5) }],
  },
  {
    // ASUS ROG Azoth 96 HE on its charging cable (0b05:1c10), seen on hardware: with the keyboard's switch
    // on "off" the cable is the only identity Windows sees; its SPEEDNOVA 8K receiver (1ad0, rog-omni.js)
    // shows nothing then. The same 12 01 on interface 1 (FF00/0001) answers 12 01 .. .. .. 47 .. .. 01 =
    // 71 % and charging. It pairs with the receiver's card through the receiver's family (cable.js).
    name: 'ASUS ROG Azoth 96 HE (cable)', family: 'ASUS ROG Harpe II Ace', kind: 'keyboard', wired: true,
    vendorId: 0x0b05, productIds: [0x1c10],
    channel: { usagePage: 0xff00, usage: 0x01 },
    steps: [{ request: pad([0x00, 0x12, 0x01], 65), parse: (f) => asusKeyboard(f, 5) }],
  },
  {
    // The Falchion family puts the level at byte 10 (byte 5 is a 0-10 gauge there): Falchion 193c / its
    // dongle 193e, Falchion RX LP 1b04 (HaloBattery checked it on hardware).
    name: 'ASUS ROG Falchion', kind: 'keyboard', vendorId: 0x0b05, productIds: [0x193c, 0x193e, 0x1b04],
    channel: { usagePage: 0xff00, usage: 0x01 },
    steps: [{ request: pad([0x00, 0x12, 0x01], 65), parse: (f) => asusKeyboard(f, 10) }],
  },
  {
    // Lofree Flow Lite84 on its Compx receiver (HaloBattery lofree.py, from Lofree's own Control HUB;
    // #165 and #557 on hardware). The VXE frame with the keyboard flag 0x80 at byte 5, summing to 0x55:
    // 08 03 .. 80 .. CA asks if it is on (byte 6 = 1), 08 04 .. 80 .. C9 for the level (6) and charging (7).
    // Its receiver is 3554:fa0a, or Apple's 05ac:024f, both named "2.4G Wireless Receiver".
    name: 'Lofree Flow Lite84', kind: 'keyboard', vendorId: 0x3554, productIds: [0xfa0a], product: /^2\.4G Wireless Receiver$/i,
    channel: { usagePage: 0xff02, usage: 0x02 },
    steps: lofreeSteps(),
  },
  {
    name: 'Lofree Flow Lite84', kind: 'keyboard', vendorId: 0x05ac, productIds: [0x024f], product: /^2\.4G Wireless Receiver$/i,
    channel: { usagePage: 0xff02, usage: 0x02 },
    steps: lofreeSteps(),
  },
  {
    // Alienware Pro Wireless Gaming Keyboard receiver (HaloBattery alienware.py, a USBPcap of Alienware
    // Command Center; on hardware: 92 %, charging followed the cable): feature report 0E A1, answered
    // as input 0E A1 <level> <state>, state 0x04 = charging. The channel also pushes other 0E frames.
    name: 'Alienware Pro Wireless Keyboard', kind: 'keyboard', vendorId: 0x413c, productIds: [0x211d],
    channel: { usagePage: 0xff00, usage: 0x01 },
    steps: [{
      via: 'feature-input', request: pad([0x00, 0x0e, 0xa1], 65),
      parse(f) {
        const o = f[0] === 0x00 ? 1 : 0;
        if (f.length < o + 4 || f[o] !== 0x0e || f[o + 1] !== 0xa1 || f[o + 2] < 1 || f[o + 2] > 100) return null;
        return { capacity: f[o + 2], charging: f[o + 3] === 0x04 };
      },
    }],
  },
  {
    // Red Square Alumix TKL (HaloBattery redsquare.py, from conf.red-square.org; tested by its #460
    // reporter): report 7, settings READ (0x8B), the battery after sleep time and debounce. No charging.
    name: 'Red Square Alumix TKL', kind: 'keyboard', vendorId: 0x342d, productIds: [0xe411], product: /RSQ[ _]20055/i,
    channel: { usagePage: 0xff60, usage: 0x61 },
    steps: [{
      request: pad([0x07, 0x05, 0x01, 0x01, 0x0a, 0x07, 0x8b], 33),
      parse: (f) => (f.length < 10 || f[0] !== 0x07 || f[1] !== 0x05 || f[2] !== 0xa1 || f[6] !== 0x8b || f[9] < 1 || f[9] > 100 ? null
        : { capacity: f[9] }),
    }],
  },
  {
    // GANSS GS3075T on a SONiX 0c45:fefe receiver (HaloBattery gs3075t.py, level and charge measured by
    // its #379 reporter): AA 10 18 after the zero report id; the reply 55 10 18 has the level at byte 25
    // and 0x01 / 0x02 at 26 on the cable (full / charging). hidapi may keep the zero, so both offsets.
    name: 'GANSS GS3075T', kind: 'keyboard', vendorId: 0x0c45, productIds: [0xfefe], product: /GS3075T/i,
    channel: { usagePage: 0xff60, usage: 0x61 },
    steps: [{
      request: pad([0x00, 0xaa, 0x10, 0x18], 33),
      parse(f) {
        const o = f[0] === 0x00 && f[1] === 0x55 ? 1 : 0;
        if (f.length < o + 27 || f[o] !== 0x55 || f[o + 1] !== 0x10 || f[o + 2] !== 0x18) return null;
        const level = f[o + 25];
        return level >= 1 && level <= 100 ? { capacity: level, charging: f[o + 26] === 0x01 || f[o + 26] === 0x02 } : null;
      },
    }],
  },
  {
    // ASUS ROG mice (see asusMouse): the Gladius III AimPoint (issue #118) takes 12 07 unnumbered,
    // the ROG OMNI receiver (issues #86, #424) has its own driver, rog-omni.js.
    name: 'ASUS ROG Gladius III AimPoint', kind: 'mouse', vendorId: 0x0b05, productIds: [0x1a72],
    channel: { usagePage: 0xff01 },
    steps: [{ request: pad([0x00, 0x12, 0x07], 65), parse: asusMouse }],
  },
  {
    // HUAWEI 星跃鼠标 GT 竞技版 CD28-S on its NearLink receiver 12d1:10db (issue #319), as HUAWEI GoPlay 13.0.5.185
    // reads it (HidReadDevicePowerInfo; read 2026-12-10): output report 5 (4 off the receiver) on 0xFFB3/1,
    // 05 <sum lo hi of bytes 3-63> 1A 06; the answer repeats 1A at byte 3, FF or FE at byte 7 is an error,
    // AA at byte 3 means no data. Level at byte 8, state at byte 9 (1 on power, 2 full). The ATK NearLink
    // power info, framed Huawei's way. Not confirmed on hardware.
    name: 'HUAWEI CD28-S (NearLink receiver)', kind: 'mouse', vendorId: 0x12d1, productIds: [0x10db],
    channel: { usagePage: 0xffb3, usage: 0x01 },
    steps: [{
      request: pad([0x05, 0x20, 0x00, 0x1a, 0x06], 64), timeoutMs: 2000,
      parse: (f) => (f.length < 10 || f[0] !== 0x05 || f[3] !== 0x1a || f[7] === 0xff || f[7] === 0xfe ? null
        : f[8] === 0 ? OFFLINE : { capacity: Math.min(f[8], 100), charging: f[9] > 0 }),
    }],
  },
  {
    // MSI VERSA 300 Elite Wireless (issue #154): the battery query MSI's GM31 answers (0F 20) on
    // 0xFF0D/0x00B0. Reply 0F 20 ..., byte 14: bit 7 charging, the rest the percent. MSI Center's
    // 41 80 is never sent.
    name: 'MSI VERSA 300 Elite Wireless', kind: 'mouse', vendorId: 0x0db0, productIds: [0x9e22],
    channel: { usagePage: 0xff0d, usage: 0xb0 },
    steps: [{
      request: pad([0x00, 0x0f, 0x20], 65),
      parse(f) {
        if (f.length < 15 || f[0] !== 0x0f || f[1] !== 0x20 || (f[14] & 0x7f) > 100) return null;
        if (f[14] === 0) return OFFLINE; // level 0 and not charging: asleep or off
        return { capacity: f[14] & 0x7f, charging: !!(f[14] & 0x80) };
      },
    }],
  },
  {
    // MSI Clutch GM31 Lightweight Wireless, receiver and cable: the same question on FF00 (krisgfx9 msi.cpp, on
    // hardware: 0F 20 00 00 23 05 7A 91 00 00 00 00 05 80 56 = 86 %, as MSI Center). Not confirmed here.
    name: 'MSI Clutch GM31 Lightweight Wireless', kind: 'mouse', vendorId: 0x0db0, productIds: [0x0d3c, 0x0d3b],
    channel: { usagePage: 0xff00, usage: 0x01 },
    steps: [{
      request: pad([0x00, 0x0f, 0x20], 65),
      parse: (f) => (f.length < 15 || f[0] !== 0x0f || f[1] !== 0x20 || (f[14] & 0x7f) > 100 ? null
        : f[14] === 0 ? OFFLINE : { capacity: f[14] & 0x7f, charging: !!(f[14] & 0x80) }),
    }],
  },
  {
    // MSI FORGE GK600 TKL WIRELESS and FORGE TKL WIRELESS Frieren: the SONiX question 20 01 with its sum in the
    // last byte (krisgfx9 sonix.cpp, untested there too). No charging state.
    name: 'MSI FORGE GK600 TKL Wireless', kind: 'keyboard', vendorId: 0x0db0, productIds: [0x8a8f, 0x0ca0],
    channel: { usagePage: 0xff60, usage: 0x61 },
    steps: [{
      request: [...pad([0x00, 0x20, 0x01], 32), 0x21],
      parse: (f) => (f.length < 4 || f[0] !== 0x20 || f[1] !== 0x01 || f[2] !== 0x00 || f[3] > 100 ? null : f[3] === 0 ? OFFLINE : { capacity: f[3] }),
    }],
  },
  {
    // Alienware AW620M, AW720M and AW610M: C0 0A on FF00/0001, each with its own offsets. AW620M (gokceonur/
    // aw620m-macos): C0 0A 09 00 00 46 .. 46 00 = 70 % at byte 10, 11 the charge state. AW720M (USER-TOURNE/
    // Tourne-Style): 5 and 4. AW610M (ferloom #1069, checked against AWCC): 10 and 6. All read on hardware there,
    // not confirmed here.
    name: 'Alienware AW620M', kind: 'mouse', vendorId: 0x413c, productIds: [0x302d, 0x302e],
    channel: { usagePage: 0xff00, usage: 0x01 },
    steps: [alienwareMouse((f) => levelIn(f[10], f[11] >= 1 && f[11] <= 3))],
  },
  {
    name: 'Alienware AW720M', kind: 'mouse', vendorId: 0x413c, productIds: [0x3029],
    channel: { usagePage: 0xff00, usage: 0x01 },
    steps: [alienwareMouse((f) => (f[2] < 4 ? null : levelIn(f[5], f[4] === 2)))],
  },
  {
    name: 'Alienware AW610M', kind: 'mouse', vendorId: 0x0461, productIds: [0x4ec0, 0x4e9d],
    channel: { usagePage: 0xff00, usage: 0x01 },
    steps: [alienwareMouse((f) => levelIn(f[10], f[6] === 1), false)],
    fallbackSteps: [alienwareMouse((f) => levelIn(f[10], f[6] === 1), false)], // "try again" while it wakes
  },
  {
    // Gigabyte AORUS M10 INFINITY and ICE, receivers and cables, as Gigabyte's own web app reads them (gimateweb.
    // gigabyte.com, read 2026-12-22): feature report 0 with command 30, answered 30 <percent> <1 = on battery>
    // <1 = full>. Not confirmed on hardware.
    name: 'Gigabyte AORUS M10', kind: 'mouse', vendorId: 0x0414, productIds: [0x7a68, 0x7a75, 0x7a67, 0x7a73],
    channel: [{ usagePage: 0xff90 }, { usagePage: 0xffa0 }],
    steps: [{
      via: 'feature', request: pad([0x00, 0x30], 65), reportId: 0x00, length: 65, wait: 30, tries: 5,
      parse(f) {
        const o = f[0] === 0x30 ? 0 : f[1] === 0x30 ? 1 : -1;
        if (o < 0 || f.length < o + 4 || f[o + 1] < 1 || f[o + 1] > 100) return null;
        return { capacity: f[o + 1], charging: f[o + 2] !== 1 && f[o + 3] !== 1 };
      },
    }],
  },
  {
    // Waizowl OGM 8K receiver (issue #169): the Nordic framing of Darmoshark's N5, whose frames all sum
    // to 0xA1; the frame the scan caught, 1f 00 81 01, does too. 41 00 81 01 asks for the base info;
    // the level is at byte 6, or at 11 when bytes 6-7 are 15 19.
    // 1915:0727 is the 1K receiver (Waizowl's own hub).
    name: 'Waizowl OGM 8K', kind: 'mouse', vendorId: 0x1915, productIds: [0x0728, 0x0727],
    channel: { usagePage: 0xff0a, usage: 0x01 },
    steps: [{ request: nordicRequest(0x41, 0xde), parse: nordicBattery }],
  },
  {
    // The cable gives the level as 100 while the mouse charges, so only the charging is taken (as cable.js does).
    name: 'Waizowl OGM (cable)', family: 'Waizowl OGM 8K', kind: 'mouse', wired: true, vendorId: 0x1915, productIds: [0x0726, 0x07a0, 0x07a2, 0x072c, 0x07a1, 0x07a3],
    channel: { usagePage: 0xff0a, usage: 0x01 },
    steps: [{ request: nordicRequest(0x01, 0x1e), parse: (f) => { const r = nordicBattery(f); return r && (r.capacity < 100 ? r : { charging: true }); } }],
  },
  {
    // 1915:0723 is the Darmoshark N5 receiver, the same frames (HaloBattery #430, 63 %).
    // 0725 is the Darmoshark M5 Pro's "MOJI 8K NRF Dongle" (issue #483): Darmoshark's own web driver (darmoshark.cc,
    // read 2026-12-13) lists it and reads it with this same getPower frame.
    // 0734 is its 8K NRF receiver, in the same list.
    name: 'Darmoshark receiver', family: 'Darmoshark', kind: 'mouse', vendorId: 0x1915, productIds: [0x0723, 0x0725, 0x0734],
    channel: { usagePage: 0xff0a, usage: 0x01 },
    steps: [{ request: nordicRequest(0x41, 0xde), parse: nordicBattery }],
  },
  {
    // Corsair Void Wireless v2 on its cable (1b1c:2a09, issue #106): wired Bragi devices answer as
    // the receiver target (OpenLinkHub, hs80rgbWU).
    name: 'Corsair Void Wireless v2 (cable)', family: 'Corsair Void Wireless v2', kind: 'headset', wired: true, vendorId: 0x1b1c, productIds: [0x2a09],
    channel: { usagePage: 0xff42, usage: 0x01 }, // framed for Windows like the receivers (issue #514)
    steps: [bragiStep([], BRAGI_RECEIVER, 0x0f, bragiBattery)],
  },
  {
    // The AULA F108 Pro's dongle uses Apple's vendor id (05ac:024f, issue #81), so it is matched on
    // its name. As AULA's own F108 Pro driver reads it (DeviceDriver.exe from AULA_F108Pro_Driver_1.0.0.1,
    // read 2026-12-01; its config: "2.4G TYPE-A" 05AC:024F MI_03, "F108Pro Dongle"): on the command
    // collection with 33-byte reports, at most every 15 s, 00 20 01 and zeros with the sum of the bytes
    // at byte 32 (0x21), 33 bytes written; the answer must start 20 01 00; byte 3 is the level (0 no
    // reading, above 100 counts as 100). No charging state, and no reading on the cable. HaloBattery
    // (aula_f108.py) got 00 20 01 00 21 back when the keyboard showed 33 %.
    name: 'AULA F108 Pro (dongle)', kind: 'keyboard', vendorId: 0x05ac, productIds: [0x024f], product: /F108\s*Pro/i,
    channel: { usagePage: 0xff60, usage: 0x61 },
    steps: [{
      request: [0,32,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,33],
      parse: (f) => (f.length >= 4 && f[0] === 0x20 && f[1] === 0x01 && f[2] === 0x00 && f[3] >= 1 ? { capacity: Math.min(f[3], 100) } : null),
    }],
  },
  {
    // AULA S75 Pro on its 2.4G dongle (05ac:024f, product "2.4G Dongle"; issue #81): AULA's S75Pro driver
    // (DeviceDriver.exe Beta 1.0.0.2, config 05AC:024F MI_03, battery cmd 0x20; decompiled by open-aula,
    // not read here) sends the same 20 01 as the F108 Pro; aula-s75-macos tested it on a real S75 Pro,
    // AulaToolkit and aula-s75-pro-linux agree: reply 20 01 00 <percent>, no charging flag. The owner's
    // scan: its FF60 collection answered the zero ping with zeros; 0f 01 fe 0e on FF59 is a fixed answer
    // (same on a HATOR Rockfall 3 at 50 %), not battery. Matched on the exact name: Keychron and MCHOSE
    // also use 05ac:024f. Not confirmed on hardware yet.
    name: 'AULA S75 Pro (dongle)', kind: 'keyboard', vendorId: 0x05ac, productIds: [0x024f], product: /^2\.4G Dongle$/i,
    channel: { usagePage: 0xff60, usage: 0x61 },
    steps: [{
      request: [0,32,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,33],
      parse: (f) => (f.length >= 4 && f[0] === 0x20 && f[1] === 0x01 && f[2] === 0x00 && f[3] >= 1 ? { capacity: Math.min(f[3], 100) } : null),
    }],
  },
  {
    // GANSS GS3104T-PRO on its 2.4G dongle (05ac:024f, product "GS3104T-PRO 2.4G", issue #497), matched on its
    // name: the id is shared with AULA, AJAZZ, Lofree, Keychron and MCHOSE. GANSS's own web driver
    // (ganss.driveall.cn, read 2026-12-14) lists this exact name and reads GET_DEVICE_INFO (AA 10 18) on the FF60
    // collection: level info[17] (byte 25 of the 55 10 reply), charging info[18]. vigil-watt captured the F108
    // Pro query on a real GS3104T-Pro (00 20 01 .. 21 -> 20 01 00 61 .. = 97 %) and X-Battery reads it the same
    // way, so that is asked first and AA 10 when it gets no answer. The reporter's FF60 answered the scan's zero
    // ping with 55 00, the driveall reply header. Not confirmed on hardware yet.
    name: 'GANSS GS3104T-PRO (2.4G dongle)', kind: 'keyboard', vendorId: 0x05ac, productIds: [0x024f], product: /GS3104T/i,
    channel: { usagePage: 0xff60, usage: 0x61 },
    steps: [{
      request: [0,32,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,33],
      parse: (f) => (f.length >= 4 && f[0] === 0x20 && f[1] === 0x01 && f[2] === 0x00 && f[3] >= 1 && f[3] <= 100 ? { capacity: f[3] } : null),
    }],
    fallbackSteps: [{
      request: pad([0x00, 0xaa, 0x10, 0x18], 33),
      parse(f) {
        const o = f[0] === 0x00 && f[1] === 0x55 ? 1 : 0;
        if (f.length < o + 27 || f[o] !== 0x55 || f[o + 1] !== 0x10 || f[o + 3] !== 0 || f[o + 4] !== 0) return null;
        const level = f[o + 25];
        return level >= 1 && level <= 100 ? { capacity: level, charging: f[o + 26] === 0x01 || f[o + 26] === 0x02 } : null;
      },
    }],
  },
  {
    // AULA and EWEADN keyboards on their SONiX 2.4G receiver 0c45:fefe (the scans of issues #109 and #160
    // were taken on the cable, 0c45:8006 / 800a), as AulaToolkit and vigil-watt read them (checked on an
    // X87): output report 0, 20 01 and a last byte that sums the 31 before it; reply 20 01 00 <percent>.
    // AULA's own web hub (aula.driveall.cn, re-checked 2026-12-01) reads the fefe dongles it lists (its HE
    // boards) with GET_DEVICE_INFO instead: AA 10 18 on this collection, the level at byte 25 of the
    // 55 10 reply; that is tried when 20 01 gets no answer (same parse as the GANSS GS3075T entry).
    // The F108 Pro V2, F87 Pro V2D and V2Z dongles have FF68/61 instead, asked only with GET_DEVICE_INFO (hub.aulacn.com).
    name: 'AULA, EWEADN keyboards (SONiX 2.4G receiver)', family: 'AULA keyboards (SONiX)', kind: 'keyboard', vendorId: 0x0c45, productIds: [0xfefe],
    channel: [{ usagePage: 0xff60, usage: 0x61 }, { usagePage: 0xff68, usage: 0x61 }],
    stepsOn: { 0xff68: SONIX_LONG_STEPS },
    steps: [{
      request: [0,32,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,33],
      parse: (f) => (f.length >= 4 && f[0] === 0x20 && f[1] === 0x01 && f[2] === 0x00 && f[3] >= 1 && f[3] <= 100 ? { capacity: f[3] } : null),
    }],
    fallbackSteps: [{
      request: pad([0x00, 0xaa, 0x10, 0x18], 33),
      parse(f) {
        const o = f[0] === 0x00 && f[1] === 0x55 ? 1 : 0;
        if (f.length < o + 27 || f[o] !== 0x55 || f[o + 1] !== 0x10 || f[o + 3] !== 0 || f[o + 4] !== 0) return null;
        const level = f[o + 25];
        return level >= 1 && level <= 100 ? { capacity: level, charging: f[o + 26] === 0x01 || f[o + 26] === 0x02 } : null;
      },
    }],
  },
  {
    // AJAZZ AK820 Pro on its 2.4G dongle 0c45:fdfd (issues #307, #314). AJAZZ's own AK820 Pro driver
    // (DeviceDriver.exe, "AJAZZ AK820Pro" Beta 1.0.0.5, read 2026-12-01) opens VID_0C45&PID_FDFD&MI_03 and,
    // at most every 15 s, builds 00 20 01 in a 65-byte buffer; it uses byte 3 of the answer as the level
    // (0 no reading, above 100 counts as 100) and shows no charging state. The routine that sends it (the
    // same code as in AULA's F108 Pro driver, from the same maker; checked in both) puts the sum of the bytes
    // at byte 32, writes 33 bytes and takes only an answer that starts 20 01 00, as Battery Hub 2.0.10 did.
    // On interface 3, the FF60 collection first. On the units seen so far the dongle answers 20 01 00 with
    // level 0, also to AJAZZ's own app (two owners' USB captures, Wireless-Device-Battery-Monitor #774 and
    // #883), which then shows a bars icon, as the keyboard's own screen does. 2.0.11 read byte 3 of the
    // answer to the app's other request (02, its handshake) as 4 bars from one capture at full battery;
    // two owners then saw 100 % while the keyboard showed 3 and 4 of its 5 bars (#314: Bluetooth said
    // 60 %; #334), so that byte is not the level and the bars were dropped. The card says the dongle
    // gives no level (#314, #333, #334) rather than that the keyboard doesn't answer.
    // An AK820 Pro running jdlien's Jackrabbit QMK firmware (github.com/jdlien/ak820-pro) does answer, over
    // the same dongle, a RAW81 v2 packet carrying HC_CONN 07 13 02; its owner tested this on real hardware
    // (#307: 51 %, 3888 mV). That is tried first, briefly; a stock keyboard doesn't answer it and gets the
    // stock request below, as before.
    name: 'AJAZZ AK820 Pro (2.4G dongle)', kind: 'keyboard', vendorId: 0x0c45, productIds: [0xfdfd],
    channel: [{ interface: 3, usagePage: 0xff60 }, { interface: 3 }],
    steps: [{ request: () => { const p = raw81Request(); return p ? [0x00, ...p] : null; }, parse: raw81Battery, timeoutMs: 400 }],
    fallbackSteps: [{
      request: [0,32,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,33],
      parse(f) {
        if (f.length < 4 || f[0] !== 0x20 || f[1] !== 0x01 || f[2] !== 0x00) return null;
        if (f[3] === 0) throw new Error('keyboard gives no battery level over its 2.4 GHz dongle');
        return { capacity: Math.min(f[3], 100) };
      },
    }],
  },
  {
    // VGN V98Pro V4 keyboards on their 2.4G dongles 391d:2a03 (8K), 2a04 (issue #331), TIMI 2a0a. VGN HUB
    // (drive.vgnlab.com.cn) lists them as "bykeyboard" on 0xFF60/0x61 and reads them with its BY Tech SDK
    // (vendor-bytech, obfuscated): getBatteryStatus, command 0x87, as MyFinder decoded it from that SDK
    // (myfinder-device-battery vgn_v4_keyboard.py; facts only): report 9, 64 bytes, 87 00 00 01 00 00,
    // the last byte 255 minus the sum of the bytes before it (report id included); the answer echoes 87 00
    // .. 01 00, then a length, the level and a flags byte (high nibble set = charging). The owner's scan
    // showed report 9 on this collection with an FE frame, the SDK's own notice. Asked directly here;
    // some dongles may want the SDK's 8K framing (0x66 packets) instead. Not confirmed on hardware.
    name: 'VGN V98Pro V4 (2.4G dongle)', kind: 'keyboard', vendorId: 0x391d, productIds: [0x2a03, 0x2a04, 0x2a0a],
    channel: { usagePage: 0xff60, usage: 0x61 },
    steps: [BYTECH_KEYBOARD],
  },
  {
    // AJAZZ AF82 on its 2.4G dongle (05ac:024f, product "2.4G", maker DaKai; issue #81): as AJAZZ's own
    // web driver reads it (ajazz.mkbms.cn, the AF82 page of a-jazz.com links it): it opens the 0x00C0/1
    // collection (or 0xFF00/0x0E) and writes with the report id of that collection's first output report.
    // That id isn't in the owner's scan, so the ids are tried until Windows takes one. Not confirmed on
    // hardware.
    name: 'AJAZZ AF82 (2.4G dongle)', kind: 'keyboard', vendorId: 0x05ac, productIds: [0x024f], product: /^2\.4G$/i,
    channel: [{ usagePage: 0x00c0, usage: 0x01 }, { usagePage: 0xff00, usage: 0x0e }],
    steps: [{ request: [0x00, 0x55, 0xaa, 0x80], reportIds: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10], parse: ajazzMkbms }],
  },
  {
    // AULA MINI60 HE on its cable (0c45:8032, issue #316; AJAZZ's driveall hub lists this id for AULA):
    // the same GET_DEVICE_INFO as the 0c45:fefc entry below, in one 48-byte packet on the 64-byte reports
    // of 0xFF68, as MyFinder reads the AK980 PRO on its cable (0c45:8039, same collections; confirmed on
    // hardware in its #966): level info[17] (byte 25), charging info[18] == 1. Never the 0xFF67 collection
    // (the lighting and firmware channel). A model without a battery answers 0 and shows nothing. Not
    // confirmed on hardware.
    name: 'AULA MINI60 HE', kind: 'keyboard', vendorId: 0x0c45, productIds: [0x8032], product: /MINI\s*60\s*HE/i,
    channel: { usagePage: 0xff68 },
    steps: [{
      request: pad([0x00, 0xaa, 0x10, 0x30, 0x00, 0x00, 0x00, 0x01, 0x00], 65),
      parse: (f) => (f.length > 26 && f[0] === 0x55 && f[1] === 0x10 && f[3] === 0 && f[4] === 0 && f[25] >= 1 && f[25] <= 100
        ? { capacity: f[25], charging: f[26] === 1 || f[26] === 2 } : null),
    }],
  },
  {
    // AJAZZ AK820 MAX, AULA F87 Pro V2C and other keyboards on the SONiX receiver 0c45:fefc (issue #287), read
    // as AJAZZ's own driver does (ajazz.driveall.cn, its GET_DEVICE_INFO in the layout-classic bundle; it
    // lists 0c45:fefc for the AK820 MAX): the 48-byte device info in two 24-byte packets on the 33-byte
    // reports of 0xFF80/0x0001, request AA 10 18 <addr lo> <addr hi> 00 <last packet> 00, reply
    // 55 10 <len> <addr lo> <addr hi> .. with the info from byte 8: the level is info[17] (byte 25) and
    // charging is info[18] == 1 (byte 26), as its screens show them. The AK820 MAX's scan (#287) shows the
    // protocol on that collection: the dongle's 55 FC 04 "2.4G disconnected" notice. HaloBattery and
    // Wireless-Device-Battery-Monitor read the same byte but sent 00 for the length. Not yet confirmed on
    // hardware.
    // AULA's hub opens the NOVA87, NOVA75 Pro, F75 V2, F87 Pro V2C and F108 Pro V2C dongles on FF68/61 (never FF67)
    // and the NOVA98's on FF80/71; fefd is AJAZZ's AK820 MAX on FF60/61 (AULA's and EWEADN's driveall lists).
    name: 'AJAZZ AK820 MAX, AULA F87 Pro (SONiX 2.4G receiver)', family: 'AULA keyboards (SONiX)', kind: 'keyboard', vendorId: 0x0c45, productIds: [0xfefc, 0xfefd],
    channel: [{ usagePage: 0xff80, usage: 0x01 }, { usagePage: 0xff68, usage: 0x61 }, { usagePage: 0xff80, usage: 0x71 }, { usagePage: 0xff60, usage: 0x61 }],
    steps: SONIX_INFO_STEPS,
  },
  {
    // Weikav NUT75, NUT65 V2 and MOX65 on the SONiX receiver 0c45:fef9 (issue #364): Weikav's own web
    // driver (weikav.driveall.cn, layout-classic bundle, read 2026-12-04) lists fef9 for these three and
    // reads them with the same GET_DEVICE_INFO (batteryLevel info[17], chargeStatus info[18]). It opens
    // any of the pages FF68, FF80, FF60, FF00, FF01, FF1B; #364's receiver has FF60, where its scan caught
    // the 55 FC 04 "2.4G disconnected" notice. Not confirmed on hardware.
    name: 'Weikav NUT75, NUT65 V2, MOX65 (SONiX 2.4G receiver)', kind: 'keyboard', vendorId: 0x0c45, productIds: [0xfef9],
    channel: [{ usagePage: 0xff80, usage: 0x01 }, { usagePage: 0xff60 }],
    steps: SONIX_INFO_STEPS,
  },
  {
    // The receiver 0c45:fefa (AJAZZ AK820 / AK980 / SK98, Epomaker EK65 and TH65, GANSS GS3108T, AULA NOVA87, Langtu
    // T87) in AJAZZ's, Epomaker's and GANSS's driveall drivers: the same read, on the first of these pages. Not
    // confirmed on hardware.
    name: 'AJAZZ, Epomaker, GANSS keyboards (SONiX 2.4G receiver)', family: 'AULA keyboards (SONiX)', kind: 'keyboard', vendorId: 0x0c45, productIds: [0xfefa],
    channel: [{ usagePage: 0xff68, usage: 0x61 }, { usagePage: 0xff80, usage: 0x01 }, { usagePage: 0xff60 }, { usagePage: 0xff00 }, { usagePage: 0xff01 }],
    steps: SONIX_LONG_STEPS,
  },
  {
    // AULA's keyboards on their cable (hub.aulacn.com): F87 Pro V2, F108 Pro V2, F75 V2, F75 Master, NOVA75 Pro, NOVA87,
    // NOVA98, F87S 8K, MG75, F75 HE. The hub always shows the cable as charging. Not confirmed on hardware.
    name: 'AULA keyboards (cable)', manyModels: true, family: 'AULA keyboards (SONiX)', kind: 'keyboard', wired: true, vendorId: 0x38a6,
    productIds: [0x2710, 0x2711, 0x2712, 0x2736, 0x2737, 0x2738, 0x2746, 0x2747, 0x2748, 0x271a, 0x2739, 0x273a, 0x2749, 0x273f, 0x2768, 0x2758,
      0x275c, 0x275a, 0x275e, 0x273b, 0x275d, 0x2908, 0x276d, 0x2729, 0x2742],
    channel: { usagePage: 0xff68, usage: 0x61 },
    steps: [{
      request: pad([0x00, 0xaa, 0x10, 0x30, 0x00, 0x00, 0x00, 0x01, 0x00], 65),
      parse: (f) => (f.length > 26 && f[0] === 0x55 && f[1] === 0x10 && f[3] === 0 && f[4] === 0 ? levelIn(f[25], f[25] < 100) : null),
    }],
  },
  {
    // AULA Era75 (hub.aulacn.com, doReadBattery): fixed frames with their CRC; level at 8, 9 = 1 or 2 charging. Not
    // confirmed on hardware.
    name: 'AULA Era75 (dongle)', family: 'AULA Era75', kind: 'keyboard', vendorId: 0x6d66, productIds: [0x0784],
    channel: { usagePage: 0xff60, usage: 0x61 }, steps: [era75([0x51, 0x16, 0, 0, 0, 0, 0xb5, 0x38])], fallbackSteps: [era75([0x11, 0x16, 0, 0, 0, 0, 0xc2, 0x1b])],
  },
  {
    name: 'AULA Era75 (cable)', family: 'AULA Era75', kind: 'keyboard', wired: true, vendorId: 0x6d67, productIds: [0x0784],
    channel: { usagePage: 0xff60, usage: 0x61 }, steps: [era75([0x51, 0x16, 0, 0, 0, 0, 0xb5, 0x38])], fallbackSteps: [era75([0x11, 0x16, 0, 0, 0, 0, 0xc2, 0x1b])],
  },
  {
    // NuPhy keyboards as NuPhy IO reads them (its web app, drive.nuphy.io, re-checked 2026-12-01), on the
    // collection with no usage (unnumbered 64-byte reports): 55 <cmd> 00 <sum> <len> <off lo> <off hi> 00,
    // the sum the low byte of bytes 4-63; replies start AA <cmd>, data from byte 8. GetBase (04, 16 bytes)
    // gives the current mode at byte 8; the battery is one byte of GetFunc (05) at mode x 64 + 32
    // (getBatteryState): percent in bits 0-6, charging in bit 7. When GetBase gets no answer, offset 0x20
    // (mode 0) is read, as TaskbarVitals nuphy.cpp does (checked on a WH80 on its cable 19f5:a011). NuPhy IO
    // drives the WH80's dongle 8f01 as the keyboard itself (issue #300); the U1 dongle 2620 (#291) it opens
    // only to update its firmware, and it shows a battery only for the WH80. On a real Air75 V3 ISO Dongle
    // (2620; PR #450, issue #448) GetBase and GetFunc were refused (AA <cmd> FF, no data), so that answer says
    // the dongle gives no level, as for the AK820 Pro. Not checked with the Node, Kick75 or Halo Lite on 2620.
    // Dongles not yet confirmed.
    // The Node 75 and Node 100 on their cables (1030-103c, every layout NuPhy IO lists, read 2026-12-04;
    // issue #291) are keyboards to NuPhy IO, read the same way. Not yet confirmed.
    name: 'NuPhy keyboards (NuPhy IO)', kind: 'keyboard', vendorId: 0x19f5,
    productIds: [0xa011, 0x2620, 0x1030, 0x1031, 0x1032, 0x1033, 0x1034, 0x1035, 0x1036, 0x1037, 0x1038, 0x103a, 0x103b, 0x103c],
    channel: { usagePage: 0x01, usage: null },
    steps: NUPHY_STEPS,
    // The runner calls parse(frame, productId, reading): the offset is fixed here, not taken from it (PR #450).
    fallbackSteps: [{ request: nuphyFuncRequest(0x20), parse: (f, p) => nuphyBattery(f, 0x20, p) }],
  },
  {
    // The WH80's dongle: when GetBase gets no answer, the block an owner measured (krisgfx9 docs/nuphy.md): 36 bytes
    // from offset 40, the level at byte 40 of the answer. It says 100 while the cable is in, with no charging flag.
    name: 'NuPhy WH80 (2.4G dongle)', kind: 'keyboard', vendorId: 0x19f5, productIds: [0x8f01],
    channel: { usagePage: 0x01, usage: null },
    steps: NUPHY_STEPS,
    fallbackSteps: [{
      request: [0x00, 0x55, 0x05, 0x00, 0x76, 0x36, 0x40, 0x00, 0x00],
      parse: (f) => (f.length < 64 || f[0] !== 0xaa || f[1] !== 0x05 || f[4] !== 0x36 || f[5] !== 0x40 || f[6] !== 0 || !nuphySum(f) ? null : levelIn((f[40] ^ f[2]) & 0x7f, null)),
    }],
  },
  {
    // Royal Kludge keyboards (K99, R87 Pro V2, R98 Pro GT, R99, T87, T98) on their 19f5 dongles: Royal Kludge's web
    // driver (drive.rkgaming.com) lists them on this same collection, and MyFinder reads the 8f0b (an RK T98) with
    // NuPhy's frames, the data XORed with byte 2. Not confirmed on hardware here.
    name: 'Royal Kludge keyboard (2.4G dongle)', kind: 'keyboard', vendorId: 0x19f5, productIds: [0x8f0b, 0x8f1f, 0x8f21, 0x8f22],
    channel: { usagePage: 0x01, usage: null },
    steps: NUPHY_STEPS,
  },
  {
    // AJAZZ AJ200 / AJ200P "NL AI" mice on their receivers (vendor 0x363c, issue #293), from OpenMouse
    // mouse-protocol (docs/ajazz-aj200p.md, checked on the ED1C receiver) as Wireless-Device-Battery-Monitor
    // documents it (ajazz_aj200p.rs): report 0B, 0B 13 reads identity and battery; the reply 0A or 0B, 13,
    // <length>, 00 = ok, then the payload: [13] charging, [14] level, [16] 1 = on the receiver. The same
    // 0B 13 as ATK's Hechi mice below.
    name: 'AJAZZ AJ200 (NL AI)', kind: 'mouse', vendorId: 0x363c,
    productIds: [0xed00, 0xed05, 0xed08, 0xed0a, 0xed0c, 0xed1c, 0xed1e, 0xed26, 0xfc08, 0xfc0a, 0xfc0c, 0xfc1c, 0xfc1e, 0xfc26],
    channel: { usagePage: 0xffa0, usage: 0x02 },
    steps: [{
      request: [0x0b, 0x13, 0x00],
      parse: (f) => (f.length < 21 || (f[0] !== 0x0a && f[0] !== 0x0b) || f[1] !== 0x13 || f[2] < 18 || f[3] !== 0 || f[18] < 1 || f[18] > 100 ? null
        : { capacity: f[18], charging: f[17] === 1 && f[20] !== 1 }),
    }],
  },
  {
    // AJAZZ AJ179 V2 on its 2.4G receiver 249A:5C2F (XCTECH "Wireless-Receiver"; issues #105, #112,
    // #351), from thumb2086's PR #353, checked on a real mouse. Only MI_02 takes the 32-byte output
    // report, so the entry names the interface. Report 0x10 asks for the battery; the reply echoes it:
    //   10 00 01 0B 4E 36 32 34 84 01 11 01 00 5F 01 00 .. 00 E1
    // byte 13 = percent (seen 13 to 100), byte 12 bit 0 = charging. With the mouse off the receiver can
    // still answer from its cached frame. AJAZZ's own driver only writes settings and never reads it.
    // The output report has no report id, so on Windows the request goes out as report 0 + 32 bytes
    // (issues #405, #112: a VALKYRIE VK M3, model "M220" in bytes 4-7, answered only that way, 67 %
    // six times in a row); the first byte as report 0x10 got no answer there. That old framing stays as
    // the fallback.
    name: 'AJAZZ AJ179 V2', kind: 'mouse', vendorId: 0x249a, productIds: [0x5c2f],
    channel: { interface: 2 },
    steps: [{ request: pad([0x00, 0x10], 33), parse: aj179Battery }],
    fallbackSteps: [{ request: pad([0x10], 32), parse: aj179Battery }],
  },
  {
    // The AJ179 V2 on its cable while it charges (issue #548: the owner saw an "AJAZZ AJ179" appear then).
    // AJAZZ's config.xml (as Ajazzy lists it) gives the AJ179 V2 (N624) the cable ids 248A:5C2E, 5D2E and
    // 5E2E (also in thumb2086's PR #353; #105 was one on 5D2E), with the same 0x10 request on MI_02 as the
    // receiver; Ajazzy reads an AJ179 V2 MAX this way over its cable. Not confirmed on an AJ179 V2 cable.
    name: 'AJAZZ AJ179 V2 (cable)', kind: 'mouse', vendorId: 0x248a, productIds: [0x5c2e, 0x5d2e, 0x5e2e], wired: true,
    channel: { interface: 2 },
    steps: [{ request: pad([0x00, 0x10], 33), parse: aj179Battery }],
    fallbackSteps: [{ request: pad([0x10], 32), parse: aj179Battery }],
  },
  {
    // Keychron Nape Pro trackball (ZMK) on the Link-KM receiver 3434:d026 or its own cable 0440, from
    // nvalis/nape_pro (docs/protocol-reference.md, checked on a real d026), KeychronNapeBatteryWidget and
    // NapeBar: on the raw HID collection 0xFF60/0x61 (32-byte reports), B2 asks the receiver for its three
    // slots (at bytes 2, 7, 12: vid and pid big-endian, then 1 = linked; the Nape Pro is pid 4004), and
    // A7 31, passed to the trackball, answers A7 31 <level> <charging>. A7 31 is only sent once a Nape Pro
    // is linked. d027 (issue #292) is a keyboard-and-mouse receiver like the Link-KM, so it is asked too.
    name: 'Keychron Nape Pro', kind: 'mouse', vendorId: 0x3434, productIds: [0xd026, 0xd027, 0x0440],
    channel: [{ usagePage: 0xff60, usage: 0x61 }, { usagePage: 0xffc1, usage: 0x01 }],
    // With no Nape Pro linked, a mouse on the same receiver (krisgfx9 read an M6 and a BM25 on d026).
    stepsOn: { 0xffc1: [keychronMouse] },
    steps: [
      { request: [0x00, 0xb2], parse: (f, productId) => (productId === 0x0440 ? {} : napeLinked(f)) },
      { request: [0x00, 0xa7, 0x31], silentIsOff: true, parse: (f) => (f.length < 4 || f[0] !== 0xa7 || f[1] !== 0x31 || f[2] < 1 || f[2] > 100 ? null : { capacity: f[2], charging: f[3] === 1 }) },
    ],
  },
  {
    // GameSir Nova 2 Lite on its receiver (3537:1098) or cable (100f), as GameSir's own app reads it (GameSir
    // Connect 1.17.7, model T4N2, sapjoyuniapis.dll SAPJoyUniDevice_GetDeviceInfo; read 2026-12-01): 01 01 on
    // the 0xFF7A collection (64-byte reports, no report id); the first answer that isn't an F4 frame (the
    // controller's state) is the device info: bytes 0-5 the receiver's address, byte 18 the level, FF while
    // charging (no level then). Issue #284. 1040 ("XBOX 360 For Windows", the GameSir Nova Lite) was taken
    // from other projects, isn't in GameSir's app, and didn't answer this on two owners' Nova Lite (issues
    // #428, #438), so it is left out.
    name: 'GameSir Nova 2 Lite', kind: 'controller', vendorId: 0x3537, productIds: [0x1098, 0x100f],
    channel: { usagePage: 0xff7a },
    steps: [{
      request: [0x00, 0x01, 0x01],
      parse: (f) => (f.length < 19 || f[0] === 0xf4 ? null : f[18] === 0xff ? { charging: true } : f[18] >= 1 ? { capacity: Math.min(f[18], 100), charging: false } : null),
    }],
  },
  {
    // GameSir Nova Vision (receiver 10bd, an owner's capture: byte 18 5E = 94 %; cable 1141) and T3XS (cable 105a,
    // receiver 10be): the same question. Byte 18 has the charging flag on top (GameSir's own app); FF, as on the
    // Nova 2 Lite, is charging without a level (the owner's note). Not confirmed on hardware here.
    name: 'GameSir Nova Vision, T3XS', kind: 'controller', vendorId: 0x3537, productIds: [0x10bd, 0x1141, 0x105a, 0x10be],
    channel: { usagePage: 0xff7a },
    steps: [{
      request: [0x00, 0x01, 0x01],
      parse: (f) => (f.length < 19 || f[0] === 0xf4 ? null : f[18] === 0xff ? { charging: true } : levelIn(f[18] & 0x7f, !!(f[18] & 0x80))),
    }],
  },
  {
    // GameSir Cyclone 3 and Nova 3 S, from GameSir's own app as krisgfx9's issue #2787 writes it down: 20 00 04 24,
    // answered 20 00 23 .. with the percent at 21 and 1 at 22 on USB or the dock. Not confirmed on hardware.
    name: 'GameSir Cyclone 3, Nova 3 S', kind: 'controller', vendorId: 0x3537, productIds: [0x10ed, 0x10ef, 0x10e8, 0x10e9],
    channel: { usagePage: 0xff7a },
    steps: [{
      request: pad([0x00, 0x20, 0x00, 0x04, 0x24], 64),
      parse: (f) => (f.length < 23 || f[0] !== 0x20 || f[1] !== 0x00 || f[2] !== 0x23 ? null : levelIn(f[21], f[22] === 1)),
    }],
  },
  {
    // BIGBIG WON Rainbow 2 Pro and Black Shark (413d:2104, 79 % on hardware) and MOJHON Gale 2 (e2b7:122c, as the
    // maker's app): 00 A5 04 04 AD -> A5 06 04 <level> <1 charging> <sum> (ferloom bigbigwon.rs, padtune,
    // vigil-watt). Not confirmed on hardware here.
    name: 'BIGBIG WON Rainbow 2 Pro', kind: 'controller', vendorId: 0x413d, productIds: [0x2104],
    channel: { usagePage: 0xff7a, usage: 0x01 }, steps: [mojhonStep],
  },
  {
    name: 'MOJHON Gale 2', kind: 'controller', vendorId: 0xe2b7, productIds: [0x122c],
    channel: { usagePage: 0xffab, usage: 0x01 }, steps: [mojhonStep],
  },
  {
    // LeadJoy Saber Plus and its siblings on 4131:3519 (HaloBattery #728, 26 % and charging on hardware): A5 framing
    // around MessagePack, {c:14} asks. The pad's own number jumps up while it charges. Not confirmed here.
    name: 'LeadJoy controller', kind: 'controller', vendorId: 0x4131, productIds: [0x3519],
    channel: { usagePage: 0xff80, usage: 0x01 },
    steps: [{ request: pad([0x00, 0xa5, 0x08, 0xcc, 0x81, 0xa1, 0x63, 0x0e, 0x0c], 65), parse: leadjoyBattery }],
  },
  {
    // GameSir Super Nova on its receiver 3537:103E ("Controller (GameSir-Dongle)", issue #430). Its vendor
    // collection 0xFFA0/0x0001 takes output report 07 (32 bytes) and answers on input report 06 (64 bytes):
    //   request 07 03 0A 01      reply 06 <len> 0A 01 .. byte 13 = percent, FF = charging (no level then)
    // From Wireless-Device-Battery-Monitor gamesir_sapjoy.rs (taken from GameSir's own client, confirmed on a
    // NovaPro there) and myfinder-device-battery gamesir.py (same bytes, 103E named "GameSir Super Nova").
    // GameSir Connect itself was only read for the Nova 2 Lite (T4N2). The report 06 frames that come by
    // themselves (the controller's state, as in the owner's scan) don't echo 0A 01 and are not taken.
    name: 'GameSir Super Nova', kind: 'controller', vendorId: 0x3537, productIds: [0x103e, 0x1050, 0x100e], // 1050 Tarantula Pro, 100e NovaPro on its cable
    channel: { usagePage: 0xffa0, usage: 0x01 },
    steps: [{
      request: pad([0x07, 0x03, 0x0a, 0x01], 32),
      parse: (f) => (f.length < 15 || f[0] !== 0x06 || f[2] !== 0x0a || f[3] !== 0x01 ? null
        : f[13] === 0xff ? { charging: true } : f[13] >= 1 ? { capacity: Math.min(f[13], 100), charging: false } : null),
    }],
  },
  {
    // BEITONG BTP-KP70A on its XInput dongle 20bc:5130 (issue #458), as BEITONG's own iControl 1.0.6 reads
    // it (kp70.js, read 2026-12-12): the 0x00FF/0x0003 collection, 64-byte reports, report 2. Its base-info
    // request is header 0x15 (command 5, sub 1); the answer 02 15 <level> .. <charge state, low nibble,
    // 1 = charging>. The owner's scan caught one by itself: 02 15 54 00 .. = 84 %, while Windows' coarse
    // Xbox reading said full. The bytes iControl's native module appends to the request weren't read, so
    // the dongle's own 02 15 reports are taken too. Not confirmed on hardware.
    // The rest of the KP and C family has the same frame in the table in BEITONG's app (vigil-watt's reading of it;
    // KP20D and KP20EB read on hardware elsewhere): the next entry.
    name: 'BEITONG BTP-KP70A', kind: 'controller', vendorId: 0x20bc, productIds: [0x5130],
    channel: { usagePage: 0x00ff, usage: 0x03 },
    steps: [{
      request: pad([0x02, 0x15], 64), timeoutMs: 2000,
      parse: (f) => (f.length < 5 || f[0] !== 0x02 || f[1] !== 0x15 || f[2] < 1 || f[2] > 100 ? null
        : { capacity: f[2], charging: (f[4] & 0x0f) === 1 }),
    }],
  },
  {
    // Cables and receivers: KP20D, KP20DL, KP20EB, KP40D, KP40 Wuthering Waves, KP40E, KP50B-E, KP70A-C, C1-C4.
    name: 'BEITONG KP and C controllers', kind: 'controller', vendorId: 0x20bc,
    productIds: [0x5158, 0x5159, 0x516f, 0x5170, 0x5190, 0x5191, 0x515b, 0x515c, 0x5163, 0x5164, 0x5165, 0x5166, 0x5194, 0x5195,
      0x5133, 0x5134, 0x5149, 0x514a, 0x5150, 0x5151, 0x5152, 0x5153, 0x512f, 0x515f, 0x5160, 0x516d, 0x516e, 0x5173, 0x5174,
      0x518a, 0x518b, 0x518c, 0x518d, 0x519b, 0x519c, 0x519d, 0x519e, 0x5350],
    channel: { usagePage: 0x00ff, usage: 0x03 }, steps: [beitongStep(0x15)],
  },
  {
    // The Pangu is on page FF80 on its receiver 5162.
    name: 'BEITONG Pangu', kind: 'controller', vendorId: 0x20bc, productIds: [0x5161, 0x5162],
    channel: [{ usagePage: 0x00ff }, { usagePage: 0xff80 }], steps: [beitongStep(0x15)],
  },
  {
    // The scrambled frame: KP20A, KP40A/B, KP40F and one sold as KP40D (5128 and 5146 read on hardware elsewhere).
    // 5125 and 5127 were made with both kinds. An awake pad answers only some of the questions.
    name: 'BEITONG KP20A, KP40', kind: 'controller', vendorId: 0x20bc,
    productIds: [0x5126, 0x5128, 0x5145, 0x5146, 0x5154, 0x5155, 0x515d, 0x515e, 0x5169, 0x516a, 0x5125, 0x5127],
    channel: { usagePage: 0x00ff, usage: 0x03 }, steps: [beitongStep(0xad)], fallbackSteps: [beitongStep(0x15)],
  },
  {
    // MCHOSE K87 V3 / G87 V3 on the 2.4G receiver 3837:1015 (issue #305), as MCHOSE's own M HUB reads it
    // (CZ SDK QhwSDK.getBattery, command 2308 = 0x0904, filter 0xFF80/0x0001; re-checked 2026-12-01; also
    // Wireless-Device-Battery-Monitor mchose_qhw.rs): 4D 01 03 00 04 09 00 <seq> <xor of bytes 2-7>; the
    // reply 4D 01 03 02 04 09 00 <seq> <state> <level> has state 0 on battery, 1 charging, 2 full.
    name: 'MCHOSE K87 V3, G87 V3 (2.4G)', kind: 'keyboard', vendorId: 0x3837, productIds: [0x1015],
    channel: { usagePage: 0xff80, usage: 0x01 },
    steps: [{
      request: () => qhwRequest(),
      parse: (f) => (f.length < 10 || f[0] !== 0x4d || f[1] !== 1 || f[2] !== 3 || f[3] !== 2 || f[4] !== 4 || f[5] !== 9
        || f[8] > 2 || f[9] < 1 || f[9] > 100 ? null : { capacity: f[9], charging: f[8] === 1 }),
    }],
  },
  // HECATE G5 Max headset (issue #310), as HECATE's own app reads it (HECATE 1.2.0, Connecter_G5Max and its
  // device files 005_g5max, 024_g5maxdock, 030_g5max_v2; read 2026-12-01): D0 35 BB 01 00 on the receiver,
  // E0 35 BB 01 00 on the cable (also Wireless-Device-Battery-Monitor #386, captured from the app and checked
  // on the headset). A receiver that was just plugged in stays silent until it gets ED 01 on its LED
  // collection; the app sends that when the headset appears, then asks 200 ms later. Here it is sent only
  // when nothing answers, at most every 5 minutes (sent on every poll it made the audio crackle, #929).
  // The receiver a00b; the dock edition's base a228 and the G5 MAX v2's receiver a23f (not yet confirmed).
  hecate('HECATE G5 Max', [0xa00b], 0xd0, /mi_03&col03/i, /mi_03&col04/i),
  hecate('HECATE G5 Max (dock base)', [0xa228], 0xd0, /mi_04&col03/i, /mi_04&col04/i),
  hecate('HECATE G5 MAX v2', [0xa23f], 0xd0, /mi_04&col03/i, /mi_04&col04/i),
  // On the cable: the G5 Max a211, the dock edition's headset a229 and the G5 MAX v2 a23e.
  hecate('HECATE G5 Max (cable)', [0xa211, 0xa229, 0xa23e], 0xe0, /mi_03&col02/i, /mi_03&col03/i, { wired: true }),
  // HECATE G3 Max (issue #453): Edifier's HECATE 1.2.0 and 5.1.3 drive the g3max and g3maxdock device files
  // with the G5 Max code (Connecter_G5Max), on these collections: the dock base a22b and the receiver
  // a226 (asked on col03, woken on col04); on the cable a22a and a225 (col02 / col03). Read 2026-12-10.
  // Not confirmed on hardware.
  hecate('HECATE G3 Max', [0xa22b, 0xa226], 0xd0, /mi_03&col03/i, /mi_03&col04/i, { family: 'HECATE G3 Max' }),
  hecate('HECATE G3 Max (cable)', [0xa22a, 0xa225], 0xe0, /mi_03&col02/i, /mi_03&col03/i, { family: 'HECATE G3 Max', wired: true }),
  {
    // ATK NearLink mice and dongles (issue #129), as ATK's own hub reads them (hub.atk.pro 3.2.34,
    // EVISION controller, class qr extends Aee; read 2026-12-01): every id on collection 0xFFB2/1;
    // <request code lo hi> 1a = power info; the reply starts with the same request code, data from
    // byte 7 holds the level (capped at 100), then charging. The report id is 4 unless the hub's list
    // marks the id as a dongle or NearLink link (init: isWireless -> reportId 5): 108c, the 8K NearLink
    // dongle, gets 5; the X1 NearLink 108b, A9 Ultimate NearLink 11b5 and F1 NearLink 1156 (listed as
    // wired8K) and the other 8K dongle 1179 (listed with no link type) get 4. Each falls back to the
    // other id when Windows refuses the report or nothing answers. Not confirmed on hardware.
    name: 'ATK X1 NearLink', kind: 'mouse', vendorId: 0x373b, productIds: [0x108c],
    channel: [{ usagePage: 0xffb2 }, { usagePage: 0xffb1 }],
    steps: [evisionPower(0x05)], fallbackSteps: [evisionPower(0x04)], fallbackOnRefusal: true,
  },
  {
    name: 'ATK X1 NearLink', kind: 'mouse', vendorId: 0x373b, productIds: [0x108b, 0x1179, 0x11b5, 0x1156],
    channel: [{ usagePage: 0xffb2 }, { usagePage: 0xffb1 }],
    steps: [evisionPower(0x04)], fallbackSteps: [evisionPower(0x05)], fallbackOnRefusal: true,
  },
  {
    // EWEADN's 2.4 GHz receiver 056d:c077 for the DK87, DK68, DK75 and T75 keyboards (issue #350), as
    // EWEADN's own web hub reads it (hub.eweadn.cn/zhwx/web, read 2026-12-03): command getPoorNum 1F as
    // output report 6 of 32 bytes, framed <cmd> <offset lo hi> <length - 7> <16-bit sum lo hi> 00:
    // 1F 00 00 19 38 00 00. The reply starts 1F 00; data byte 7 is the level, 8 the state (0 on
    // battery, 1 charging, 2 full), 9 = 1 a low-battery warning. The hub opens the interface holding
    // 0xFF87 and 0xFF88 without saying which carries report 6, so both are tried. Not confirmed on hardware.
    name: 'EWEADN DK87 / DK68 / DK75 / T75 (2.4 GHz receiver)', kind: 'keyboard', vendorId: 0x056d, productIds: [0xc077],
    channel: [{ usagePage: 0xff87 }, { usagePage: 0xff88 }],
    steps: [{
      request: pad([0x06, 0x1f, 0x00, 0x00, 0x19, 0x38, 0x00, 0x00], 33),
      parse: (f) => {
        const o = f[0] === 0x06 && f[1] === 0x1f ? 1 : f[0] === 0x1f ? 0 : -1;
        if (o < 0 || f[o + 1] !== 0x00 || f.length < o + 10) return null;
        const level = f[o + 7];
        const state = f[o + 8];
        if (state === 2) return { capacity: 100, charging: false };
        return level >= 1 && level <= 100 ? { capacity: level, charging: state === 1 } : null;
      },
    }],
  },
  {
    // Icefall PRO G375 on I-CHIP's 379a:0921 (issue #297), read as I-CHIP's own SDK (@ichipcn/hid-sdk 1.0.11,
    // readBattery) reads it: the same report 6 framing as EWEADN's above, command 1F, read 2 bytes:
    // 1F 00 00 02 <16-bit sum 21 00> 00, on 0xFF87/0x0020. The answer's data is <percent> <charging>, after
    // the result byte 55 (ok). The owner's scan already holds it: 06 1f 00 00 0a e3 00 55 64 01 at 100 %.
    // Full counts as not charging, as elsewhere. Not confirmed on hardware below 100 % yet.
    name: 'Icefall PRO G375 (I-CHIP)', kind: 'keyboard', vendorId: 0x379a, productIds: [0x0921],
    channel: { usagePage: 0xff87, usage: 0x20 },
    steps: [{
      request: pad([0x06, 0x1f, 0x00, 0x00, 0x02, 0x21, 0x00, 0x00], 64),
      parse: (f) => {
        const o = f[0] === 0x06 && f[1] === 0x1f ? 1 : f[0] === 0x1f ? 0 : -1;
        if (o < 0 || f.length < o + 9 || f[o + 6] !== 0x55) return null;
        const level = f[o + 7];
        return level >= 1 && level <= 100 ? { capacity: level, charging: f[o + 8] !== 0 && level < 100 } : null;
      },
    }],
  },
  // AJAZZ NearLink mice: the AJ159 NL P (dongle 6425, cable 6d25) and AJ159 NL (dongle 6426, cable 6d26,
  // issue #345). Ids from AJAZZ's own driver config; frames from alfaisaldev's AJ159 NL P reader,
  // measured on the mouse against AJAZZ's app. Output report 6 on 0xFFB2: 06 <class> <length> 00 00
  // <type> <value>. Class 05 is the read-only info block the app reads at start: the reply's value
  // starts at byte 6, with the product id at bytes 7-8 (zero while the mouse sleeps) and the level at 13.
  // The mouse also pushes 06 fa 03 00 00 03 <level> <charge> every ~30 s (#345's scan: 32 = 50 %);
  // charge 1 means charging, but only the mouse's cable says it truly. Other classes change settings:
  // never sent. The AJ179 NL P (dongle 642e, cable 6d2e, issue #62) is listed in the same AJAZZ driver
  // config on the same interface, with only its pictures and buttons different, so it is read the same way.
  // Not confirmed on hardware.
  ...[[[0x6425, 0x6426, 0x642e], false], [[0x6d25, 0x6d26, 0x6d2e], true]].map(([productIds, wired]) => ({
    name: wired ? 'AJAZZ AJ159 NearLink (cable)' : 'AJAZZ AJ159 NearLink',
    family: 'AJAZZ AJ159 NearLink', kind: 'mouse', vendorId: 0x7768, productIds, wired,
    channel: { usagePage: 0xffb2 },
    steps: [{
      request: pad([0x06, 0x05, 0x01, 0x00, 0x00, 0x00], 64),
      parse: (f) => {
        if (f.length >= 8 && f[0] === 0x06 && f[1] === 0xfa && f[2] === 0x03 && f[5] === 0x03) {
          return f[6] >= 1 && f[6] <= 100 ? { capacity: f[6], charging: wired && f[7] === 1 } : null;
        }
        if (f.length < 14 || f[0] !== 0x06 || f[1] !== 0x05) return null;
        if (f[7] === 0 && f[8] === 0) return null; // an empty block: the mouse sleeps, so it is "not answering"
        return f[13] >= 1 && f[13] <= 100 ? { capacity: f[13] } : null;
      },
    }],
  })),
  ...[[0x3434, 'Keychron Ultra-Link 8K', [0xd028, 0xd029, 0xd05a, // d029: Link-KM Type C
      // the 8K mice on their cable: M6, M5, M3, M3 Mini, M2, M4, M1, M2 Mini, M7 (krisgfx9 read d064 and d060)
      0xd064, 0xd060, 0xd062, 0xd048, 0xd049, 0xd050, 0xd051, 0xd052, 0xd053, 0xd054, 0xd055, 0xd056, 0xd06d]], [0x362d, 'SKN Ultra-Link 8K', [0xd028]], [0x362d, 'Lemokey G1', [0xd033]], // d033: on its cable (csutcliff's keychron-battery-dkms)
    // Keychron's Wireless Link-KM 362d:d107 (Type A, issue #342) / d108 (Type C): the Launcher always uses this
    // 8K mouse protocol when 0xFFC1/0x0001 is there (read 2026-12-13). Not confirmed on hardware.
    [0x362d, 'Keychron Link-KM', [0xd107, 0xd108]],
    // More mice of Keychron's Launcher (main.832c81200faf1239.js, read 2026-12-25): createByMouse takes this "8k"
    // question for every mouse with 0xFFC1/0x0001 unless its own data (static/device/<id>/json/v3.json) names another
    // protocol; these have none. G3, G5, M5 SE, M6 SE, M7, M8, M3 V2, LM7 and the HE mice; Lemokey G2, G4, LM7; SKN's
    // YingLongL and ZHUQUE, JamesDonkey RSR7 Ultra+ (d047). Not confirmed on hardware. These are the mice on their cable,
    // so one is never taken for another's; Keychron's join the card of Keychron's receiver, 362d's pairing isn't known.
    [0x3434, 'Keychron 8K mouse', [0xd06e, 0xd06f, 0xd073, 0xd067, 0xd068, 0xd069, 0xd075, 0xd076, 0xd06b, 0xd06c, 0xd074, 0xd083,
      0xd0a3, 0xd080, 0xd087, 0xd086, 0xd09d, 0xd094, 0xd092, 0xd08c, 0xd07a, 0xd08b, 0xd08d, 0xd091]],
    [0x362d, 'Lemokey 8K mouse', [0xd034, 0xd035, 0xd036, 0xd037, 0xd044, 0xd043, 0xd03f, 0xd040, 0xd048, 0xd049, 0xd050]], [0x362d, 'SKN 8K mouse', [0xd02e, 0xd045, 0xd046, 0xd047]],
    // VGN's "vgn-kc2" mice read the same b3 06 (its web driver; vendor driver decoded): cables and receivers.
    [0x391d, 'VGN (Keychron platform)', [0x103c, 0x103d, 0x1045, 0x1023, 0x1024, 0x1042, 0x1043, 0x1025, 0x1026, 0x1a35, 0x1a36, 0x1a3e, 0x1a20, 0x1a21, 0x1a3b, 0x1a3c, 0x1a22, 0x1a23]],
  ].map(([vendorId, name, productIds]) => ({
    // Keychron's 8K receiver, also sold under Keychron's SKN brand (issue #164). From the Linux
    // keychron-battery-dkms module and HaloBattery issue #373, checked there on a real M6 8K:
    // output report b3 06 on 0xFFC1, the reply b4 06 ... holds level | 0x80 (charging) at byte 20.
    // Windows refuses it as a feature report. Keyboards behind the receiver may not answer.
    name, kind: 'mouse', vendorId, productIds,
    ...(/ 8K mouse$/.test(name) && { wired: true, ...(vendorId === 0x3434 && { family: 'Keychron Ultra-Link 8K' }) }),
    // the JD Jingzao JZM5 behind d107 answers on 008C (JZM5-Battery, measured; issue #342)
    channel: productIds.includes(0xd107) ? [{ usagePage: 0xffc1, usage: 0x01 }, { usagePage: 0x008c, usage: 0x01 }] : { usagePage: 0xffc1, usage: 0x01 },
    steps: [keychronMouse],
  })),
  {
    // Razer BlackShark V3 and V3 Pro, cable and dongle (issue #21). openrazer PR 2794 (from Synapse
    // captures), secbird (checked on a V3 Pro, both PIDs) and Joule (checked on a V3) agree:
    // output report 2 on 0xFF14, 64 bytes, XOR of bytes 0-61 in byte 62:
    //   02 00 60 00 00 00 04 00 00 80 21 00 00 ... <xor>    class 0x21 = battery
    //   reply 02 02 60 00 00 00 05 00 00 80 21 01 01 <level> (01 = reply, 02 = the headset's own push)
    // 0xff means the radio link isn't up. Asking every ~2 s is reported to drop the link; our poll
    // is a minute by default and never under 10 s.
    // The Xbox editions (dongles 0a55 V3 Pro and 0a58 V3, cables 0a4e and 0a51) and the V3 Pro for PlayStation
    // (101b, cable 101c) are the same class, AudioValkyrie on interface 5, in Razer's own bundles; nobody has
    // confirmed those on hardware.
    name: 'Razer BlackShark V3', kind: 'headset', vendorId: 0x1532, productIds: [0x0577, 0x057a, 0x0a55, 0x0a58, 0x101b],
    channel: { usagePage: 0xff14, usage: 0x01 },
    steps: [blackSharkV3Battery(), razerCharging()],
  },
  {
    name: 'Razer BlackShark V3 (cable)', kind: 'headset', wired: true, vendorId: 0x1532, productIds: [0x0576, 0x0579],
    channel: { usagePage: 0xff14, usage: 0x01 },
    steps: [blackSharkV3Battery(), razerCharging()],
    fallbackSteps: [blackSharkV3Battery(0x00), razerCharging(0x00)],
  },
  {
    // Razer's own frame builder puts 00 at byte 9 on a cable.
    name: 'Razer BlackShark V3 for consoles (cable)', family: 'Razer BlackShark V3', kind: 'headset', wired: true, vendorId: 0x1532, productIds: [0x0a4e, 0x0a51, 0x101c],
    channel: { usagePage: 0xff14, usage: 0x01 },
    steps: [blackSharkV3Battery(0x00), razerCharging(0x00)],
  },
  {
    name: 'Razer BlackShark V3 for PlayStation (cable)', kind: 'headset', wired: true, vendorId: 0x1532, productIds: [0x101f],
    channel: { usagePage: 0xff14, usage: 0x01 },
    steps: [blackSharkV3Battery(0x00), razerCharging(0x00)],
  },
  {
    // Razer BlackShark V3 for PlayStation, "BlackShark V3 PS HID" 1532:101E (issue #516). Synapse 4's own
    // module for 101E registers rzDeviceType AudioValkyrie, the BlackShark V3's class, with 101E as its own
    // dongle (OpenSynapse's audit of the Synapse bundles; RazerValkyrieHeadsetProtocol: 21 00 00 with
    // byte 9 = 0x80, reply 21 01 01 <level>). The owner's scan caught Synapse's own EQ read in the same
    // framing on FF14 report 2 (02 02 60 .. 0f 00 00 80 15 01 0b .., XOR in byte 62). 101F is
    // its cable (below). Not confirmed on hardware.
    name: 'Razer BlackShark V3 for PlayStation', kind: 'headset', vendorId: 0x1532, productIds: [0x101e],
    channel: { usagePage: 0xff14, usage: 0x01 },
    steps: [blackSharkV3Battery(), razerCharging()],
  },
  {
    // The X9's protocol behind a C-Media dongle (HeadsetControl mchose_v9_pro, issue #43).
    // 291d:385d is C-Media's generic dongle id, also on the GamePro Skadi (#318) and the Secret Gear SX2
    // Ultra (#488), which don't answer this; MCHOSE's M HUB itself takes only the "V9 PRO", "G9 PRO" and
    // "S9 PRO" names (the S9 PRO, issue #583: M HUB main-CFtD5eBZ.js, read 2026-12-21, same BLK profile).
    // Headset firmware 0024 / dongle 0012 answers 55 65 <level> 00 on battery: an owner's probe on real
    // hardware (#43) got 55 65 28 00 at 40 %, as M HUB showed. So state 0 counts as on battery here.
    name: 'MCHOSE V9 PRO', kind: 'headset', vendorId: 0x291d, productIds: [0x385d], product: /\b[VGS]9\s*PRO\b/i,
    channel: { usagePage: 0xff90 },
    steps: [{
      request: pad([0x55, 0x65, 0x01], 64),
      parse: (f) => mchoseStatus(f) || (f.length >= 4 && f[0] === 0x55 && f[1] === 0x65 && f[3] === 0 && f[2] >= 1 && f[2] <= 100
        ? { capacity: f[2], charging: false } : null),
    }],
  },
  {
    // ENDORFY Viro Wireless on its 2.4G receiver 3738:00ee (issue #401), as ENDORFY's own Viro Studio 1.0.0.4
    // reads it (C-Media's CmHidra SDK; read 2026-12-10): it writes 55 65 01 (64 bytes) to the collection with
    // report 0x55 ("Set Battery HID") and takes 55 65 <level> <state> back, state 3 = charging, 0x1A = no
    // level yet. The same C-Media message as the MCHOSE V9 PRO. Viro Studio's own driver files name 0072
    // (the black Viro Wireless, issue #474) and 00F0 as the same device (read 2026-12-12). Not confirmed on
    // hardware.
    name: 'ENDORFY Viro Wireless', kind: 'headset', vendorId: 0x3738, productIds: [0x00ee, 0x0072, 0x00f0],
    channel: { usagePage: 0xff13, usage: 0x01 },
    steps: [{ request: pad([0x55, 0x65, 0x01], 64), parse: mchoseStatus }],
  },
  {
    name: 'Logitech G633, G933', kind: 'headset', vendorId: LOGITECH, productIds: [0x0a5c, 0x0a89, 0x0a5b, 0x0a87],
    channel: LOGITECH_CHANNEL, steps: [hidppVoltageStep([0x08, 0x0a], G633_CURVE)],
  },
  ...Object.entries(G733_CURVES).map(([pid, points]) => ({
    name: 'Logitech G733', kind: 'headset', vendorId: LOGITECH, productIds: [Number(pid)],
    channel: LOGITECH_CHANNEL, steps: [hidppVoltageStep([0x08, 0x0a], points)],
  })),
  {
    name: 'Logitech G533', kind: 'headset', vendorId: LOGITECH, productIds: [0x0a66],
    channel: { ...LOGITECH_CHANNEL, interface: 3 }, steps: [hidppVoltageStep([0x07, 0x01], G533_CURVE)],
  },
  {
    name: 'Logitech G535', kind: 'headset', vendorId: LOGITECH, productIds: [0x0ac4],
    // HeadsetControl writes to the media-key collection, which Windows refused on one PC (issue
    // #143, "Cannot write to hid device"); the HID++ long collection comes first.
    channel: [LOGITECH_CHANNEL, { usagePage: 0x0c, usage: 0x01, interface: 3 }], steps: [hidppVoltageStep([0x05, 0x0d], G535_CURVE)],
  },
  {
    name: 'Logitech G PRO', kind: 'headset', vendorId: LOGITECH, productIds: [0x0aa7, 0x0aaa, 0x0afb, 0x0afc],
    channel: LOGITECH_CHANNEL, steps: [hidppVoltageStep([0x06, 0x0d], GPRO_CURVE)],
  },
  {
    name: 'Logitech PRO X Wireless', kind: 'headset', vendorId: LOGITECH, productIds: [0x0aba],
    channel: LOGITECH_CHANNEL, steps: [hidppVoltageStep([0x06, 0x0d], PRO_X_WIRELESS_CURVE)],
  },

  {
    // FIFINE HT6 (HeadsetControl fifine_ht6.hpp, PR #628 on hardware): the MCHOSE X9 protocol.
    name: 'FIFINE HT6', kind: 'headset', vendorId: 0x3142, productIds: [0x00c3],
    channel: { usagePage: 0xff90, usage: 0x01 },
    steps: [{ request: pad([0x55, 0x65, 0x01, 0x00], 64), parse: mchoseStatus }],
  },
  {
    // Corsair HS80 RGB Wireless (0a69) and Virtuoso RGB Wireless XT (0a62) on their cable answer for
    // themselves (target 0x08): HaloBattery for the HS80, HeadsetControl corsair_virtuoso_xt resolveTarget.
    name: 'Corsair HS80 RGB, Virtuoso XT (cable)', family: 'Corsair HS80 RGB, Virtuoso XT', kind: 'headset', wired: true, vendorId: 0x1b1c, productIds: [0x0a69, 0x0a62, 0x0a41, 0x0a43], // 0a41, 0a43: the first Virtuoso RGB
    channel: { usagePage: 0xff42, usage: 0x01 },
    steps: [bragiStep([], BRAGI_RECEIVER, 0x0f, bragiBattery)],
  },
  {
    // Corsair SABRE v3 PRO (issue #249), Slipstream V2: 00 <endpoint> 01 01 02 0F, 513 bytes to the
    // receiver (endpoint 1), 65 on the cable (endpoint 0); reply <endpoint> .. 01 02 <status> <lo> <hi>,
    // tenths. HaloBattery corsair.py sabre_v3 (#543: 01 00 01 02 00 ac 03 = 94 %).
    name: 'Corsair SABRE v3 PRO', kind: 'mouse', vendorId: 0x1b1c, productIds: [0x2b42],
    channel: { usagePage: 0xff42, usage: 0x01 },
    steps: [{ request: pad([0x00, 0x01, 0x01, 0x01, 0x02, 0x0f], 513), parse: slipstreamV2(0x01) },
      { request: pad([0x00, 0x01, 0x01, 0x01, 0x02, 0x10], 513), parse: slipstreamV2(0x01, bragiCharge), optional: true, timeoutMs: 600 }],
  },
  {
    name: 'Corsair SABRE v3 PRO (cable)', kind: 'mouse', wired: true,
    // The others are the PureVector editions in Corsair's own web hub. Not confirmed on hardware.
    vendorId: 0x1b1c, productIds: [0x2b43, 0x2b3f, 0x2b44, 0x2b40, 0x2b45, 0x2b41],
    channel: { usagePage: 0xff42, usage: 0x01 },
    steps: [{ request: pad([0x00, 0x00, 0x01, 0x01, 0x02, 0x0f], 65), parse: slipstreamV2(0x00) },
      { request: pad([0x00, 0x00, 0x01, 0x01, 0x02, 0x10], 65), parse: slipstreamV2(0x00, bragiCharge), optional: true, timeoutMs: 600 }],
  },
  {
    name: 'Razer BlackShark V2 HyperSpeed, Kraken V4 (dongle)', family: 'Razer BlackShark V2 HyperSpeed, Kraken V4', kind: 'headset', vendorId: 0x1532, productIds: [0x0565, 0x056c],
    channel: { usagePage: 0xff14, usage: 0x01 },
    steps: [razerMediaTek(0x80), razerCharging(0x80)],
  },
  {
    // On the cable; the V2 HyperSpeed's dongle goes quiet while it is plugged in. 0567 is the Kraken V4
    // Pro headset on its cable (Sebax95's detector, the same frame Synapse sends); its dock is left out.
    name: 'Razer BlackShark V2 HyperSpeed, Kraken V4, Kraken V4 Pro (cable)', family: 'Razer BlackShark V2 HyperSpeed, Kraken V4', kind: 'headset', wired: true, vendorId: 0x1532, productIds: [0x056e, 0x056b, 0x0567],
    channel: { usagePage: 0xff14, usage: 0x01 },
    steps: [razerMediaTek(0x00), razerCharging(0x00)],
  },
  {
    // EPOS BTD 800 Bluetooth dongle (1395:0382, issue #324) with an EPOS headset behind it: the battery
    // request EPOS Gaming Suite sends (kind 4 to node 4, group 12 command 03). The owner's scan caught the
    // answer EPOS's own app got, 01 EB FE 01 00 01 00 04 00 06 00 F8 00 12 00 03 00 64 00 = 100 % (CRC
    // checked), so the layout is confirmed on this dongle; our own request is not confirmed yet.
    name: 'EPOS BTD 800', kind: 'headset', vendorId: 0x1395, productIds: [0x0382],
    channel: { usagePage: 0xffff, usage: 0x01 },
    steps: [{ request: [0x01, 0xeb, 0xfe, 0x01, 0x00, 0x04, 0x00, 0x04, 0x00, 0x04, 0x00, eposCrc(EPOS_BATTERY_BODY), 0x00, ...EPOS_BATTERY_BODY], parse: eposBattery }],
  },
  {
    // Checked on a real dongle: class 0x21 answers 02 02 60 .. 80 80 21 01 01 5f = 95%, and class
    // 0x2a answers 00 in byte 13 off the cable and 01 on it (a sweep of 0x00-0x3f, only 0x2a moved).
    name: 'Razer Barracuda X Chroma', kind: 'headset', vendorId: 0x1532, productIds: [0x0574],
    channel: { usagePage: 0xff14, usage: 0x01 },
    steps: [razerMediaTek(0x80), {
      request: razerHeadsetRequest(0x2a),
      // 0x2a says "on the cable"; shown as charging even at 100%, as Logitech's full state is.
      parse: (f) => (f.length < 14 || f[0] !== 0x02 || f[10] !== 0x2a || f[12] !== 0x01 || f[13] > 1 ? null
        : { charging: f[13] === 1 }),
    }],
  },
  {
    // Razer BlackShark V2 Pro (2020) and Nari: the Avnera exchange (HaloBattery blackshark2020.py with
    // real frames; Modzeleczek/RazerNariBatteryLevel). Reply FF 0F 05 FE ...: byte 11 power state
    // (09 charging, 06 charge complete), 12-13 millivolts big-endian, 0 when off.
    // 0536 is the Barracuda X (2021) dongle (openrazer #1753 #2380; nightdevx/barracuda-x-battery): the
    // same Avnera collections (FF00 with the 64-byte feature report, FFC0 sending report 64 link status
    // 01 / 03, as DiabloFox/Razer-Audio-PC decoded from Synapse) as in its owner's scan (issue #326).
    // Not confirmed on hardware for 0536.
    name: 'Razer BlackShark V2 Pro (2020), Nari, Barracuda X (2021)', kind: 'headset', vendorId: 0x1532, productIds: [0x0528, 0x051c, 0x0536],
    channel: { usagePage: 0xff00, usage: 0x01 },
    steps: [avneraStep([0xff, 0x0a, 0x00, 0xfd, 0x04, 0x12, 0xf1, 0x02, 0x05], (f, productId) => {
      if (f.length < 14 || f[0] !== 0xff || f[1] !== 0x0f || f[3] !== 0xfe) return null;
      const mv = (f[12] << 8) | f[13];
      if (mv === 0) return OFFLINE;
      const nari = productId === 0x051c;
      if (f[11] === 0x06 || (nari && f[9] === 0x06)) return { capacity: 100, charging: false, voltageMv: mv };
      return { capacity: fromVoltage(mv, LI_ION), charging: f[11] === 0x09 || (nari && f[9] === 0x05), voltageMv: mv };
    }, { wait: 100 })],
  },
  {
    // Razer Nari Essential dongle 1532:051e (issue #412; headset 051f). Synapse's device bundles register
    // 051A, 051C and 051E as the same AudioAvneraDevice (A1mAssist/OpenSynapse, RazerAvnera65Protocol.cs,
    // from Synapse 4's module): the Nari's request, reply FF 0F 05 FE 12 04 1F 08 05. Synapse shows byte 14
    // (in steps 100/80/50/30/10; TaskbarVitals and ferloom razer_nari.rs read it too), not the millivolts,
    // so that is the level here; millivolts are the fallback. Owner's scan has the Nari's collections.
    // Not confirmed on hardware.
    // 051a is the Nari Ultimate, in the same Synapse class. Not confirmed on hardware either.
    name: 'Razer Nari Essential, Nari Ultimate', kind: 'headset', vendorId: 0x1532, productIds: [0x051e, 0x051a],
    channel: { usagePage: 0xff00, usage: 0x01 },
    steps: [avneraStep([0xff, 0x0a, 0x00, 0xfd, 0x04, 0x12, 0xf1, 0x02, 0x05], (f) => {
      if (f.length < 15 || f[0] !== 0xff || f[1] !== 0x0f || f[3] !== 0xfe) return null;
      const mv = (f[12] << 8) | f[13];
      if (mv === 0) return OFFLINE;
      if (f[11] === 0x06 || f[9] === 0x06) return { capacity: 100, charging: false, voltageMv: mv };
      const capacity = f[14] >= 1 && f[14] <= 100 ? f[14] : fromVoltage(mv, LI_ION);
      return { capacity, charging: f[11] === 0x09 || f[9] === 0x05, voltageMv: mv };
    }, { wait: 100 })],
  },
  {
    // Razer BlackShark V3 X HyperSpeed, dongle and cable (HaloBattery blackshark_v3x.py, #280 on
    // hardware; everyoneexe/blackshark-linux PROTOCOL.md): feature report 7 on 0xFF82 only, XOR of
    // bytes 3-60 in byte 62. Command 0x80 is the level, 0x84 charging; byte 1 = 0x01 means busy.
    name: 'Razer BlackShark V3 X HyperSpeed', kind: 'headset', vendorId: 0x1532, productIds: [0x057d, 0x057c],
    channel: { usagePage: 0xff82, usage: 0x01 },
    steps: blackSharkV3xSteps(),
  },
  // The same class in Razer's own bundles (rzDevice25ValkyrieT3): the V3 X for Xbox (dongle 0a5b, cable 0a54)
  // and for PlayStation (1021, 1022), and the Barracuda V2 X (05b2, 05b3). Not confirmed on hardware.
  ...[['Razer BlackShark V3 X HyperSpeed for Xbox', 0x0a5b, 0x0a54], ['Razer BlackShark V3 X HyperSpeed for PlayStation', 0x1021, 0x1022],
    ['Razer Barracuda V2 X', 0x05b2, 0x05b3]].flatMap(([name, dongle, cable]) => [
    { name, kind: 'headset', vendorId: 0x1532, productIds: [dongle], channel: { usagePage: 0xff82, usage: 0x01 }, steps: blackSharkV3xSteps() },
    { name: `${name} (cable)`, kind: 'headset', wired: true, vendorId: 0x1532, productIds: [cable], channel: { usagePage: 0xff82, usage: 0x01 }, steps: blackSharkV3xSteps() },
  ]),
  {
    // Razer Barracuda V2 Pro, from Razer's class for it (rzDevice40HeadsetAiroha): output report 2 on interface
    // 3, 02 00 60 00 00 <size hi lo> <class> <command> <data>, XOR of bytes 3-61 at 62, answered as input
    // report 2 with 02 at byte 1. 00 87 wakes it (through the dongle with E0 as transaction id: 0 = no
    // headset), 07 80 is the level, 07 84 charging (1, 4, 5). Not confirmed on hardware.
    name: 'Razer Barracuda V2 Pro', kind: 'headset', vendorId: 0x1532, productIds: [0x0592],
    channel: [{ interface: 3, usagePage: 0xff14 }, { interface: 3, usagePage: 0xff00 }, { interface: 3, usagePage: 0xff82 }],
    steps: razerAirohaSteps(),
  },
  {
    name: 'Razer Barracuda V2 Pro (cable)', kind: 'headset', wired: true, vendorId: 0x1532, productIds: [0x0593],
    channel: [{ interface: 3, usagePage: 0xff14 }, { interface: 3, usagePage: 0xff00 }, { interface: 3, usagePage: 0xff82 }],
    steps: razerAirohaSteps(),
  },
  {
    // Razer Hammerhead V3 X HyperSpeed earbuds on their dongle (HaloBattery read 0a64 on hardware, 94/94 %):
    // feature report 2, the link first (byte 10: bit 0 left, bit 1 right), then both levels, FF = none. The card
    // shows the lower linked bud; there is no charging flag. The other ids are the same class (rzDevice40) in
    // Razer's bundles: V3 HyperSpeed 0a61 (issue #361), for Xbox 0a68, PlayStation 0a6c, Kuromi 0a81.
    name: 'Razer Hammerhead V3 HyperSpeed', kind: 'headset', vendorId: 0x1532, productIds: [0x0a64, 0x0a61, 0x0a68, 0x0a6c, 0x0a81],
    channel: { usagePage: 0xff82, usage: 0x01 },
    steps: [
      razerFeature40([0x01, 0x18, 0x9a, 0x01], (f) => (f[9] !== 0x01 ? null : f[10] & 0x03 ? { _buds: f[10] & 0x03 } : OFFLINE), 0x02),
      razerFeature40([0x00, 0x07, 0x80], (f, productId, reading) => {
        const levels = [reading._buds & 1 ? f[9] : 0xff, reading._buds & 2 ? f[10] : 0xff].filter((v) => v >= 1 && v <= 100);
        return levels.length ? { capacity: Math.min(...levels) } : null;
      }, 0x03),
    ],
  },
  {
    // Kraken V4 Pro on its OLED hub: the Kraken V4's frame, on interface 4 and FF00 (an owner checked level and
    // charging against Synapse, openrazer #2965). The hub also pushes link frames (20) every few seconds.
    name: 'Razer Kraken V4 Pro (hub)', family: 'Razer BlackShark V2 HyperSpeed, Kraken V4', kind: 'headset', vendorId: 0x1532, productIds: [0x0568],
    channel: { interface: 4, usagePage: 0xff00, usage: 0x01 },
    steps: [razerMediaTek(0x80), razerCharging(0x80)],
  },
  {
    // Kraken Kitty V3 Pro: the Kraken V4 family's class in Razer's bundles (AudioBastetT1, interface 5); openrazer
    // PR #2882 sends the same frame. Not confirmed on hardware.
    name: 'Razer Kraken Kitty V3 Pro', kind: 'headset', vendorId: 0x1532, productIds: [0x0588],
    channel: { usagePage: 0xff14, usage: 0x01 },
    steps: [razerMediaTek(0x80), razerCharging(0x80)],
  },
  {
    name: 'Razer Kraken Kitty V3 Pro (cable)', kind: 'headset', wired: true, vendorId: 0x1532, productIds: [0x0587],
    channel: { usagePage: 0xff14, usage: 0x01 },
    steps: [razerMediaTek(0x00), razerCharging(0x00)],
  },
  {
    // ASUS ROG Strix Go 2.4 (HaloBattery asus.py, frames from its #190 reporter): the Avnera exchange,
    // millivolts at 11-12, byte 9 0x0A charging, in Armoury Crate's steps.
    name: 'ASUS ROG Strix Go 2.4', kind: 'headset', vendorId: 0x0b05, productIds: [0x18d6],
    steps: [avneraStep([0xff, 0x08, 0x00, 0xfd, 0x04, 0x12, 0xf1, 0x03, 0x52, 0x01], strixGo, { wait: 35, tries: 3 })],
  },
  {
    // ASUS ROG Delta II (issue #325), Delta II KJP, Pelta and Cetra SpeedNova, as G-Helper reads them
    // (seerge/g-helper, AsusHeadset.ReadBattery, Models/DeltaII.cs, Pelta.cs, CetraSpeedNova.cs):
    // report CC on the FF00 collection (64 bytes). CC 12 07 answers CC 12 07 .. .. <sleep timer>
    // <percent>; CC 12 08 answers <charging 0/1> in byte 5. An answer FF AA (in bytes 1-2 or 5-6) means
    // the headset is off; the receiver also sends events of its own, which are skipped. Measured the same
    // on a Delta II by two projects (erictsai168168/delta2-battery, measureer/ROGDeltaTray, both MIT).
    // Pelta and Cetra SpeedNova only from G-Helper.
    name: 'ASUS ROG Delta II, Pelta', kind: 'headset',
    // 1e1b, 1e1d Pelta v2 and its cable, 1b82 the Pelta's cable, 1e6b Delta II PBZ: ASUS's own Gear Link tables. Not
    // confirmed on hardware.
    vendorId: 0x0b05, productIds: [0x1afa, 0x1d41, 0x1b84, 0x1e1b, 0x1e1d, 0x1b82, 0x1e6b],
    channel: { usagePage: 0xff00, usage: 0x01 },
    steps: [{
      request: pad([0xcc, 0x12, 0x07], 64),
      parse: (f) => (f.length < 9 || f[0] !== 0xcc ? null
        : (f[1] === 0xff && f[2] === 0xaa) || (f[1] === 0x12 && f[2] === 0x07 && f[5] === 0xff && f[6] === 0xaa) ? OFFLINE
          : f[1] !== 0x12 || f[2] !== 0x07 || f[6] > 100 ? null : { capacity: f[6] }),
    }, {
      request: pad([0xcc, 0x12, 0x08], 64), optional: true,
      parse: (f) => (f.length < 6 || f[0] !== 0xcc ? null : f[1] === 0xff && f[2] === 0xaa ? {}
        : f[1] !== 0x12 || f[2] !== 0x08 ? null : f[5] === 0xff ? {} : { charging: f[5] === 1 }),
    }],
  },
  {
    // ASUS ROG Cetra SpeedNova earbuds 0b05:1ad3 (G-Helper Models/CetraSpeedNova.cs): CC 12 07 has left,
    // right, case at bytes 6-8; CC 12 08 the charging bits, 1 left, 2 right. The card shows the lower earbud.
    name: 'ASUS ROG Cetra SpeedNova', kind: 'headset', vendorId: 0x0b05, productIds: [0x1ad3],
    channel: { usagePage: 0xff00, usage: 0x01 },
    steps: [{
      request: pad([0xcc, 0x12, 0x07], 64),
      parse(f) {
        if (f.length < 9 || f[0] !== 0xcc) return null;
        if (f[1] === 0xff && f[2] === 0xaa) return OFFLINE;
        if (f[1] !== 0x12 || f[2] !== 0x07) return null;
        if (f[5] === 0xff && f[6] === 0xaa) return OFFLINE;
        const buds = [f[6], f[7]].filter((v) => v >= 1 && v <= 100);
        return buds.length ? { capacity: Math.min(...buds) } : OFFLINE;
      },
    }, {
      request: pad([0xcc, 0x12, 0x08], 64), optional: true,
      parse: (f) => (f.length < 6 || f[0] !== 0xcc ? null : f[1] === 0xff && f[2] === 0xaa ? {}
        : f[1] !== 0x12 || f[2] !== 0x08 ? null : f[5] === 0xff ? {} : { charging: (f[5] & 0x03) !== 0 }),
    }],
  },
  {
    // ASUS ROG CETRA OPEN WIRELESS 0b05:1cac (issue #479), as ASUS's own Gear Link web driver reads it
    // (gearlink.asus.com/view/7340, page 1.00.23, read 2026-12-12): report CC on the FF00 collection,
    // <get 12> <key> 00 00, answered with the same four bytes and the values from byte 5. Key 0x12 is the
    // battery: left, right, case (above 100 = not there); key 0x11 the charging state: 1 left, 2 right, 3
    // both. FF AA is the firmware's error. The same framing Gear Link uses for the Delta II above (key 7).
    // The card shows the lower earbud. Not confirmed on hardware.
    // 1d18 is the Cetra True Wireless II OLED, the same keys in its own Gear Link page.
    name: 'ASUS ROG Cetra Open Wireless', kind: 'headset', vendorId: 0x0b05, productIds: [0x1cac, 0x1d18],
    channel: { usagePage: 0xff00, usage: 0x01 },
    steps: [{
      request: pad([0xcc, 0x12, 0x12, 0x00, 0x00], 64),
      parse: cetraOpenLevel,
    }, {
      request: pad([0xcc, 0x12, 0x11, 0x00, 0x00], 64),
      parse: (f) => (f.length < 6 || f[0] !== 0xcc || f[1] !== 0x12 || f[2] !== 0x11 ? null : { charging: (f[5] & 0x03) !== 0 }),
    }],
  },
  {
    // ROG Delta II X: not the Delta II's key 7 but the Cetra Open's 12 (level at 5) and 11 (Gear Link's table for
    // it, view/7653). Not confirmed on hardware.
    name: 'ASUS ROG Delta II X', kind: 'headset', vendorId: 0x0b05, productIds: [0x1de5],
    channel: { usagePage: 0xff00, usage: 0x01 },
    steps: [{
      request: pad([0xcc, 0x12, 0x12, 0x00, 0x00], 64),
      parse: (f) => (f.length < 6 || f[0] !== 0xcc ? null : f[1] === 0xff && f[2] === 0xaa ? OFFLINE
        : f[1] !== 0x12 || f[2] !== 0x12 || f[5] < 1 || f[5] > 100 ? null : { capacity: f[5] }),
    }, {
      request: pad([0xcc, 0x12, 0x11, 0x00, 0x00], 64), optional: true, timeoutMs: 800,
      parse: (f) => (f.length < 6 || f[0] !== 0xcc || f[1] !== 0x12 || f[2] !== 0x11 ? null : { charging: f[5] === 1 }),
    }],
  },
  {
    name: 'ASUS ROG Strix Go 2.4 (cable)', kind: 'headset', wired: true, vendorId: 0x0b05, productIds: [0x18d7],
    steps: [avneraStep([0xff, 0x08, 0x00, 0xfd, 0x04, 0x12, 0xf1, 0x03, 0x52, 0x01], (f) => {
      const reading = strixGo(f);
      return reading && !reading.offline ? { ...reading, charging: true } : reading;
    }, { wait: 35, tries: 3 })],
  },
  {
    // ASUS TUF Gaming H3 Wireless (HaloBattery asus.py, its maintainer's headset: 3904 mV = 75 % in
    // Armoury Crate): FF 12 05 FE ... byte 9 0x05 charging / 0x03 battery / 0x0A no information yet.
    name: 'ASUS TUF Gaming H3 Wireless', kind: 'headset', vendorId: 0x0b05, productIds: [0x1963],
    steps: [avneraStep([0xff, 0x07, 0x00, 0xfd, 0x04, 0x0c, 0xf1, 0x02, 0x01], (f) => {
      if (f.length < 13 || f[0] !== 0xff || f[1] !== 0x12 || f[3] !== 0xfe || f[9] === 0x0a) return null;
      const mv = f[11] | (f[12] << 8);
      if (mv < MV_MIN || mv > MV_MAX) return mv === 0 ? OFFLINE : null;
      return { capacity: Math.min(100, Math.ceil(fromVoltage(mv, LI_ION) / 25) * 25), charging: f[9] === 0x05, voltageMv: mv };
    }, { wait: 50, tries: 4 })],
  },
  {
    // HyperX Cloud Core Wireless (HyperHeadset issue #59, the owner's Windows logs; HaloBattery
    // hyperx_cloud_core.py): only millivolts, so the level is the Cloud Flight's curve. The answer
    // lives about 30 ms, so it is read often.
    name: 'HyperX Cloud Core Wireless', kind: 'headset', vendorId: KINGSTON, productIds: [0x173f, 0x1740],
    channel: { usagePage: 0xff00, usage: 0x01 },
    steps: [hyperxCoreLink(), hyperxCoreStep()],
  },
  {
    // HyperX Cloud Stinger Core Wireless (issue #526): the Cloud Core's request and answer, as
    // HyperBatteryMonitor reads it on the PC dongle 0951:170b, the PlayStation dongle 03f0:0a93 (its
    // PR #6, checked by an owner) and the DTS one 03f0:0a8e (PR #16). The newer dongles can hand back
    // an old answer first, so it is asked a few times. Not confirmed on hardware here.
    name: 'HyperX Cloud Stinger Core Wireless', kind: 'headset', vendorId: KINGSTON, productIds: [0x170b, 0x1713], // 1713: PlayStation, not confirmed
    channel: { usagePage: 0xff00, usage: 0x01 },
    steps: [hyperxCoreLink(), hyperxCoreStep(STINGER_CORE_CURVE, STINGER_CORE_CHARGING_CURVE)],
  },
  {
    name: 'HyperX Cloud Stinger Core Wireless (HP)', family: 'HyperX Cloud Stinger Core Wireless', kind: 'headset', vendorId: HP, productIds: [0x0a93, 0x0a8e, 0x0b93], // 0b93: PlayStation, not confirmed
    channel: { usagePage: 0xff00, usage: 0x01 },
    steps: [hyperxCoreLink(), hyperxCoreStep(STINGER_CORE_CURVE, STINGER_CORE_CHARGING_CURVE)],
  },
  {
    // HyperX Cloud Alpha 2 Wireless (HeadsetControl hyperx_cloud_alpha_2_wireless.hpp, PR #590 on
    // Windows 11; HaloBattery): 52 01 asks if the headset is on (53 01 <on>), 50 02 for the battery
    // (51 02 <level> <charging>).
    name: 'HyperX Cloud Alpha 2 Wireless', kind: 'headset', vendorId: HP, productIds: [0x08be],
    channel: { usagePage: 0xff13, usage: 0xff00 },
    steps: hyperxAlpha2Steps(),
  },
  {
    // SteelSeries Arctis Nova Pro Omni (HeadsetControl PR #584, Windows) and Nova Elite (HaloBattery
    // #138: 31 % = GG): 01 B0 as report 1; level at 6, status at 15 (01 off, 02 charging, 08 on).
    // The Elite reports 0 % when the headset is off.
    // 2270 is the Sage & Gold Elite, 2246 the Elite's station on its rear USB ports: owners run both on the
    // Elite's profile (Arctis-Sound-Manager #101, #110); the level wasn't checked there.
    name: 'SteelSeries Arctis Nova Pro Omni, Nova Elite', kind: 'headset', vendorId: STEELSERIES, productIds: [0x2290, 0x2244, 0x2270, 0x2246],
    channel: { usagePage: 0xffc0, usage: 0x01, interface: 3 },
    steps: [{
      request: pad([0x01, 0xb0], 64),
      // byte 14 is the link: 1 off on both; on the Omni 2 is searching and 4 paired but off (8 = connected)
      parse: (f, productId) => (f.length < 16 || f[0] !== 0x01 || f[1] !== 0xb0 ? null
        : f[14] === 0x01 || (productId === 0x2290 && (f[14] === 0x02 || f[14] === 0x04)) ? OFFLINE
        : f[6] > 100 ? null : f[15] === 0x01 || f[6] === 0 ? OFFLINE : { capacity: f[6], charging: f[15] === 0x02 }),
    }],
  },
  {
    // SteelSeries Arctis GameBuds (HeadsetControl steelseries_arctis_gamebuds.hpp; Arctis-Sound-Manager,
    // confirmed by a USB capture): 00 B0 -> B0 .. .. <left state> <right state> <left %> <right %>,
    // state 2 docked, 3 out of the case. The card shows the lower bud out of the case (HeadsetControl
    // counts only those); both docked reads as off.
    // 2317 is the GameBuds X for Xbox (Arctis-Sound-Manager #202, its owner: B0 01 01 03 03 0C 56 0A).
    name: 'SteelSeries Arctis GameBuds', kind: 'headset', vendorId: STEELSERIES, productIds: [0x230a, 0x2317],
    channel: NOVA_CHANNEL,
    steps: [{
      request: STATUS_REQUEST,
      parse(f) {
        if (f.length < 7 || f[0] !== 0xb0) return null;
        const buds = [[f[3], f[5]], [f[4], f[6]]].filter(([state, level]) => state === 3 && level >= 1 && level <= 100);
        return buds.length ? { capacity: Math.min(...buds.map(([, level]) => level)), charging: false } : OFFLINE;
      },
    }],
  },
  {
    // Logitech G325 LIGHTSPEED (HeadsetControl #581, the owner's capture against G HUB; HaloBattery
    // #232): 50 23 0B 00 03 1A 00 03 00 07 0A, then 50 23 0B 00 03 10 00 06 00 07 0A <raw> <G HUB %> <state>.
    // Newer firmware can keep the battery at another index than 7, so it is looked up first (HeadsetControl
    // centurion.hpp); the fixed question is the fallback.
    name: 'Logitech G325', kind: 'headset', vendorId: LOGITECH, productIds: [0x0b21],
    channel: LOGITECH_CENTURION,
    // Its level is the second byte, checked against G HUB.
    steps: centurionSteps(12),
    fallbackSteps: [{
      request: pad([0x50, 0x23, 0x0b, 0x00, 0x03, 0x1a, 0x00, 0x03, 0x00, 0x07, 0x0a], 64),
      parse: (f) => (f.length < 14 || f[0] !== 0x50 || f[1] !== 0x23 || f[2] !== 0x0b || f[5] !== 0x10 || f[9] !== 0x07 ? null
        : centurionLevel(f[12], f[13])),
    }],
  },
  {
    // Logitech G522 LIGHTSPEED 046d:0b18 (issue #436, confirmed there), HeadsetControl's G522 and Centurion
    // code (PR #501, tested on a G522 against G HUB captures).
    name: 'Logitech G522', kind: 'headset', vendorId: LOGITECH, productIds: [0x0b18],
    channel: LOGITECH_CENTURION, steps: centurionSteps(),
  },
  {
    // On its cable: ferloom's test holds an owner's replies, 50 23 06 00 00 0B 05 00 03 (battery at 5) and
    // 50 23 06 00 05 0B 43 46 02 = 67 %, charging. Not confirmed on hardware here.
    name: 'Logitech G522 (cable)', family: 'Logitech G522', kind: 'headset', wired: true, vendorId: LOGITECH, productIds: [0x0b19],
    channel: LOGITECH_CENTURION, steps: centurionCableSteps(),
  },
  {
    // HeadsetControl logitech_gpro_x3_lightspeed.hpp (PR #618); a real reply, 50 23 0B 00 03 10 00 06 00 05 0A
    // 5C 5A 00 = 92 %, is in HaloBattery PR #752. Not confirmed on hardware here.
    name: 'Logitech G PRO X 3', kind: 'headset', vendorId: LOGITECH, productIds: [0x0b45],
    channel: LOGITECH_CENTURION, steps: centurionSteps(),
  },
  {
    // ASTRO A20 X: its transmitter 0b35 has the collection on interface 5 and the same bridge, the headset
    // on its cable 0b2e on interface 3 (HeadsetControl PR #641, replies from a real headset on Windows:
    // 78 % through the transmitter, 70 % charging on the cable). Not confirmed on hardware here.
    name: 'Logitech ASTRO A20 X', kind: 'headset', vendorId: LOGITECH, productIds: [0x0b35],
    channel: { usagePage: 0xffa0, usage: 0x01, interface: 5 }, steps: centurionSteps(),
  },
  {
    name: 'Logitech ASTRO A20 X (cable)', family: 'Logitech ASTRO A20 X', kind: 'headset', wired: true, vendorId: LOGITECH, productIds: [0x0b2e],
    channel: LOGITECH_CENTURION, steps: centurionCableSteps(),
  },
  {
    // Logitech G PRO X 2 LIGHTSPEED (issue #256). HeadsetControl (PRs #512, #538, #593) first asks the headset
    // through the receiver's bridge (index 3) where its battery feature 0x0104 is, then reads the battery
    // at that index, as for the G522 but with the one-byte 51 framing; the fixed index 4 it used before
    // (buildLegacyBatteryRequest) is the fallback. 51 05 .. 00 is the bridge's "headset off" event, 51 03
    // an acknowledgement.
    name: 'Logitech G PRO X 2', kind: 'headset', vendorId: LOGITECH, productIds: [0x0af7],
    channel: LOGITECH_CENTURION,
    steps: [{
      request: pad([0x51, 0x0a, 0x00, 0x03, 0x1a, 0x00, 0x05, 0x00, 0x00, 0x0a, 0x01, 0x04], 64),
      parse: (f) => (f.length < 11 || f[0] !== 0x51 ? null
        : f[1] === 0x05 && f[4] === 0x00 && f[6] === 0x00 ? OFFLINE
          : f[3] !== 0x03 || f[4] !== 0x10 || f[8] !== 0x00 || f[9] !== 0x0a || !f[10] ? null : { _battery: f[10] }),
    }, {
      request: (reading) => (reading._battery ? pad([0x51, 0x08, 0x00, 0x03, 0x1a, 0x00, 0x03, 0x00, reading._battery, 0x0a], 64) : null),
      parse: (f, productId, reading) => (f.length < 13 || f[0] !== 0x51 ? null
        : f[1] === 0x05 && f[4] === 0x00 && f[6] === 0x00 ? OFFLINE
          : f[3] !== 0x03 || f[4] !== 0x10 || f[8] !== reading._battery || f[9] !== 0x0a || f[10] < 1 || f[10] > 100 ? null
            : { capacity: f[10], charging: f[12] === 1 || f[12] === 2 }),
    }],
    fallbackSteps: [{
      request: pad([0x51, 0x08, 0x00, 0x03, 0x1a, 0x00, 0x03, 0x00, 0x04, 0x0a], 64),
      parse(f) {
        if (f.length < 13 || f[0] !== 0x51) return null;
        if (f[1] === 0x05 && f[6] === 0x00) return OFFLINE;
        if (f[1] !== 0x0b || f[8] !== 0x04) return null;
        return f[10] >= 1 && f[10] <= 100 ? { capacity: f[10], charging: f[12] === 0x02 } : null;
      },
    }],
  },
  {
    // Dark Project ONIONITE 87 on its 2.4G receiver 342d:e411 (issues #484, #486): Dark Project's own WEB LAB
    // (software.darkproject.eu, read 2026-12-13; dongle "GskyWirelessModuleSeries", collection ff60:0061)
    // asks 05 01 01 0a 07 8b as report 0 and stores the answer's "batteryvalue" (byte 8 after the report),
    // though it doesn't show it. The Red Square Alumix TKL above answers the same request with its real
    // level. Report 7 framing (Red Square's) is the fallback. No charging flag. Not confirmed on hardware.
    name: 'Dark Project ONIONITE 87 (2.4G)', kind: 'keyboard', vendorId: 0x342d, productIds: [0xe411], product: /ONIONITE/i,
    channel: { usagePage: 0xff60, usage: 0x61 },
    steps: [{ request: pad([0x00, 0x05, 0x01, 0x01, 0x0a, 0x07, 0x8b], 33), timeoutMs: 2500, parse: gskyBattery }],
    fallbackSteps: [{ request: pad([0x07, 0x05, 0x01, 0x01, 0x0a, 0x07, 0x8b], 33), timeoutMs: 2500, parse: gskyBattery }],
    fallbackOnRefusal: true,
  },
  {
    // Maono PD100W wireless mic on its receiver "Maono Wireless Mic RX" 352f:0414 (issue #408), as Maono Link
    // 4.8.3 asks it (MaonoDevicesInfo pid_0414 PD100XW.dll; read 2026-12-10): a 64-byte C4 frame on the
    // receiver's interface 3, C4 <length 9> 00 00 04 <id lo hi> <0x10000 - sum, lo hi>; the answer lists
    // 4-byte <id> <value> entries, id 0x0042 the mic's level. C4 is the report id as well as the header;
    // the 65-byte 00 C4 framing is the fallback when Windows refuses that. Not confirmed on hardware.
    name: 'Maono PD100W', kind: 'headset', vendorId: 0x352f, productIds: [0x0414],
    channel: { interface: 3, path: /mi_03&col0[2-9]/i },
    steps: [{ request: pad([0xc4, 0x09, 0x00, 0x00, 0x04, 0x42, 0x00, 0xed, 0xfe], 64), timeoutMs: 1500, parse: maonoBattery }],
    fallbackSteps: [{ request: pad([0x00, 0xc4, 0x09, 0x00, 0x00, 0x04, 0x42, 0x00, 0xed, 0xfe], 65), timeoutMs: 1500, parse: maonoBattery }],
    fallbackOnRefusal: true,
  },
  {
    // "USB Receiver" 1919:1919 (issue #277): its scan held feature report 5 05 01 02 .., the answer to
    // command 01 in the report-5 family of the Redragon M690 PRO (OpenMouse-Project/mouse-protocol USBPcap
    // captures, 258a:002e/002f): 05 80 is the link check (05 80 01 linked, 00 off), 05 90 the status.
    // Exactly 8 bytes, as that firmware answers no other length. Not confirmed on hardware.
    name: 'Mouse on 1919:1919 receiver', kind: 'mouse', vendorId: 0x1919, productIds: [0x1919],
    channel: { usagePage: 0xff00, usage: 0x01 },
    steps: [
      { via: 'feature', request: pad([0x05, 0x80], 8), reportId: 0x05, length: 8, wait: 60, tries: 3,
        parse: (f) => (f[0] !== 0x05 || f[1] !== 0x80 ? null : f[2] === 0x01 ? {} : OFFLINE) },
      { via: 'feature', request: pad([0x05, 0x90], 8), reportId: 0x05, length: 8, wait: 30, tries: 3, parse: redragonPower },
    ],
  },
  {
    // Yealink BT51 Bluetooth dongle 6993:b204 (issue #459), as Yealink USB Connect 4.42.11.0 asks it
    // (libyealinkusbsdk.dll GetBatery; read 2026-12-13). RC8 framing, 64-byte reports: C8 <channel << 3 |
    // scrambled << 2 | last << 1 | first> <length lo, packet index in the top 6 bits> <data>. The request
    // is message 0x0231 on channel 2 (16-byte header, p4 = 2); the dongle acks it there and the headset's
    // level comes as notification 0x000A on channel 7: 02 <dev id 4 bytes> <percent> <charge state, 1 =
    // charging> ... Not confirmed on hardware.
    name: 'Yealink BT51 (headset)', kind: 'headset', vendorId: 0x6993, productIds: [0xb204],
    channel: { usagePage: 0xff00 },
    steps: [{
      request: pad([0xc8, 0x13, 0x10, 0x00, 0x31, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02], 64), timeoutMs: 2000,
      parse: (f) => (f.length < 15 || f[0] !== 0xc8 || (f[1] >> 3) !== 7 || !(f[1] & 1) || (f[1] & 4)
        || ((f[2] | (f[3] << 8)) & 0x3ff) < 16 || f[4] !== 0x0a || f[5] !== 0x00 || f[8] !== 0x02
        || f[13] < 1 || f[13] > 100 ? null : { capacity: f[13], charging: f[14] === 1 }),
    }],
  },
  {
    // Genesis Zircon 660 Pro on its 2.4G dongle 331a:502e (issue #485), as Genesis' own Zircon 660 Pro software
    // asks it: output report 5, 33 bytes, 05 24 FA 48, on the collection with no usage on page 01 (the app's
    // ini names 502e and the cable 5031, where it just shows 100 %). Not confirmed on hardware yet.
    name: 'Genesis Zircon 660 Pro', kind: 'mouse', vendorId: 0x331a, productIds: [0x502e],
    channel: [{ usagePage: 0x01, usage: null }, { usagePage: 0x01, usage: 0 }],
    steps: [{ request: [0x05, 0x24, 0xfa, 0x48, ...new Array(29).fill(0)], parse: genesisZircon }],
  },
  {
    // SMX Bonobo V2 RGB (issue #530): its web driver's device list gives 248a:8373 for the 2.4G receiver and
    // 248a:fb01 for the mouse on its cable (the app shows it charging there). Output report 5, 33 bytes,
    // 05 24 FA 48 (24 = 66 XOR the sum), on the usage page 1 collection with no usage, like the Genesis
    // Zircon 660 Pro. Not confirmed on hardware yet.
    name: 'SMX Bonobo V2 RGB', kind: 'mouse', vendorId: 0x248a, productIds: [0x8373],
    channel: [{ usagePage: 0x01, usage: null }, { usagePage: 0x01, usage: 0 }],
    steps: [{ request: [0x05, 0x24, 0xfa, 0x48, ...new Array(29).fill(0)], parse: smxBonobo }],
  },
  {
    name: 'SMX Bonobo V2 RGB (cable)', kind: 'mouse', wired: true, vendorId: 0x248a, productIds: [0xfb01],
    channel: [{ usagePage: 0x01, usage: null }, { usagePage: 0x01, usage: 0 }],
    steps: [{ request: [0x05, 0x24, 0xfa, 0x48, ...new Array(29).fill(0)], parse: (f) => { const r = smxBonobo(f); return r && { ...r, charging: true }; } }],
  },
  {
    // MelGeek's MG-Dongle 0416:e324 (issue #441), as MelGeek Hive (hive.melgeek.com, its Rust WASM core read
    // with wabt on 2026-12-14) asks it on its "256" protocol: 10 60, zero-padded; the answer repeats 10 60,
    // byte 2 its length (over 19: the long form), byte 9 the link (8 USB, 9 2.4G), byte 10 the level (Hive
    // takes it only up to 100), long form bytes 15-16 the current (above 0: charging). The dongle also
    // pushes F0 B0 frames with the same layout. Hive sends with report F0 when the dongle has it, else its
    // largest report; the owner's scan doesn't show which, so the ids are tried in turn. Not confirmed.
    name: 'MelGeek keyboard (MG-Dongle)', kind: 'keyboard', vendorId: 0x0416, productIds: [0xe324],
    channel: [{ usagePage: 0xff01 }, { usagePage: 0xff00 }],
    steps: [{ request: [0x00, 0x10, 0x60], reportIds: [0xf0, 0, 1, 2, 3, 4, 5, 6, 7, 8], timeoutMs: 1700, parse: melgeekBattery }],
  },
  {
    // Jabra Link 390 (HeadsetControl PR #632, 2e51 on Windows) and Link 380 (PR #596, 24c7).
    name: 'Jabra Link 390', kind: 'headset', vendorId: 0x0b0e, productIds: [0x2e50, 0x2e51, 0x2e56, 0x2e57],
    channel: { usagePage: 0xff00, usage: 0x05 }, steps: [jabraStep(0x04)],
  },
  {
    name: 'Jabra Link 380', kind: 'headset', vendorId: 0x0b0e, productIds: [0x24c7, 0x24c8, 0x24c9, 0x24ca, 0x24e9],
    channel: { usagePage: 0xff00, usage: 0x01 }, steps: [jabraStep(0x04)],
  },
  {
    // On their own USB: Evolve3 75 (HeadsetControl PR #632, 2548 on Windows), Evolve2 65 Flex (2519).
    name: 'Jabra Evolve3 75', kind: 'headset', vendorId: 0x0b0e, productIds: [0x2546, 0x2547, 0x2548],
    channel: { usagePage: 0xff00, usage: 0x05 }, steps: [jabraStep(0x08)],
  },
  {
    name: 'Jabra Evolve2 65 Flex', kind: 'headset', vendorId: 0x0b0e, productIds: [0x2517, 0x2518, 0x2519],
    channel: { usagePage: 0xff00, usage: 0x01 }, steps: [jabraStep(0x08)],
  },
  {
    // Lenovo Wireless VoIP Headset (HeadsetControl lenovo_wireless_voip.hpp, PR #497): feature report
    // 24 01, answered as input 27 01 <error> .. .. .. .. <level>.
    name: 'Lenovo Wireless VoIP Headset', kind: 'headset', vendorId: 0x17ef, productIds: [0xa07d],
    channel: { usagePage: 0xff07, usage: 0x0222 },
    steps: [{
      via: 'feature-input', request: pad([0x24, 0x01], 61),
      parse: (f) => (f.length < 8 || f[0] !== 0x27 || f[1] !== 0x01 ? null : f[2] !== 0 ? OFFLINE
        : f[7] >= 1 && f[7] <= 100 ? { capacity: f[7] } : null),
    }],
  },
  {
    // Logitech G321 LIGHTSPEED receiver (G321 Studio LightspeedConnection.cs, MIT; Wireless Device
    // Battery Monitor logitech_g321.rs, PR #107 tried on hardware): feature 24 2B 00 (67 bytes) on
    // FF00:0212, answered as input 27 2B 00 0B <address x6> <version x4> <level>. No charging flag;
    // no answer = headset off. Nothing goes to its FF0B collection.
    name: 'Logitech G321', kind: 'headset', vendorId: LOGITECH, productIds: [0x0b39],
    channel: { usagePage: 0xff00, usage: 0x0212, interface: 3 },
    steps: [{
      via: 'feature-input', request: pad([0x24, 0x2b, 0x00], 67), timeoutMs: 800,
      parse: (f) => (f.length < 15 || f[0] !== 0x27 || f[1] !== 0x2b || f[2] !== 0x00 || f[3] !== 0x0b ? null
        : f[14] >= 1 && f[14] <= 100 ? { capacity: f[14] } : null),
    }],
  },
  {
    // Plantronics / Poly BT600 dongle with a Voyager headset (HeadsetControl plantronics_bt600.hpp,
    // PR #536 checked live; HaloBattery #328 = Poly's app). Each read replays the attach first (it
    // changes nothing), then asks for the battery: level out of <count - 1> steps.
    name: 'Poly BT600 (Voyager headsets)', kind: 'headset', vendorId: 0x047f, productIds: [0x02ee, 0x02f7],
    channel: { usagePage: 0xffa2, usage: 0x03 },
    steps: [
      { noReply: true, wait: 100, request: [0x06, 0x01], parse: () => null },
      { noReply: true, wait: 150, request: pad([0x07, 0x01, 0x01, 0x10, 0x07, 0x00, 0x00, 0x00, 0x01, 0x01, 0x02], 64), parse: () => null },
      { noReply: true, wait: 150, request: pad([0x07, 0x01, 0x01, 0x10, 0x07, 0x20, 0x00, 0x00, 0x01, 0x01, 0x02], 64), parse: () => null },
      {
        request: pad([0x07, 0x01, 0x01, 0x10, 0x06, 0x20, 0x00, 0x00, 0x02, 0x0a, 0x1a], 64),
        parse(f) {
          if (f.length < 14 || f[0] !== 0x07 || f[1] !== 0x01 || f[2] !== 0x01 || f[3] !== 0x10) return null;
          if (f[5] !== 0x02 || f[8] !== 0x03 || f[9] !== 0x0a || f[10] !== 0x1a || f[12] < 2 || f[11] >= f[12]) return null;
          return { capacity: clampPercent(Math.round((f[11] / (f[12] - 1)) * 100)), charging: f[13] !== 0 };
        },
      },
    ],
  },
  {
    // JBL Quantum 810 and 910 (Visner-org/jbl-quantum-battery, tested): two read-only feature reports,
    // 0x68 = headset on, 0x49 = level in 5 % steps (kept from before when off, so 0x68 comes first).
    name: 'JBL Quantum 810, 910', kind: 'headset', vendorId: 0x0ecb, productIds: [0x2069, 0x2088],
    channel: { usagePage: 0xff13 },
    steps: [
      { via: 'feature', reportId: 0x68, length: 2, wait: 0, tries: 1, parse: (f) => (f[0] !== 0x68 ? null : f[1] === 1 ? {} : OFFLINE) },
      { via: 'feature', reportId: 0x49, length: 2, wait: 0, tries: 1, parse: (f) => (f[0] !== 0x49 || f[1] < 1 || f[1] > 100 ? null : { capacity: f[1] }) },
    ],
  },
  {
    // JBL Quantum 350 Wireless receiver (issue #280): the same two feature reports, on the generic-desktop
    // collection with no usage (krisgfx9/Wireless-Device-Battery-Monitor's JBL driver; HaloBattery
    // jbl_quantum350.py). The Quantum 360X (20a5, issue #281) shows the same collection and is tried
    // the same way; not yet confirmed. No charging byte.
    name: 'JBL Quantum 350, 360X Wireless', kind: 'headset', vendorId: 0x0ecb, productIds: [0x206b, 0x20a5],
    channel: { usagePage: 0x0001, usage: null },
    steps: [
      { via: 'feature', reportId: 0x68, length: 2, wait: 0, tries: 1, parse: (f) => (f[0] !== 0x68 ? null : f[1] === 1 ? {} : OFFLINE) },
      { via: 'feature', reportId: 0x49, length: 2, wait: 0, tries: 1, parse: (f) => (f[0] !== 0x49 || f[1] < 1 || f[1] > 100 ? null : { capacity: f[1] }) },
    ],
  },

  {
    // SteelSeries Apex Pro TKL Wireless (2024: 1644, 2023: 1630) and Apex Pro Mini Wireless (1624) dongles
    // (GUHPY/SteelSeries-OpenGG ApexProtocol.cs, aw2p/APEX protocol.py; replies seen on hardware): BC asks if
    // the keyboard is linked (BC 01), D2 for the battery, in the Aerox's 5 % steps (OpenGG notes the scale is
    // unchecked). GG's own device specifications (SteelSeriesEngine build 70d240b7, decrypted in
    // zfzfh/steelseriesgg-linux docs/development/gg-keyboard-apis.md) give 1630 (apex_pro_tkl_wireless_dongle)
    // and 1632 (apex_pro_tkl_wireless_keyboard), the 2023 TKL, the same base as 1644/1646
    // (base_apex_2022_wireless): read_battery_status 0x92, +0x40 through a dongle, read_connection_status
    // 0xBC not tunneled. OpenRGB handles all four alike on interface 3 FFC0 (issue #523).
    name: 'SteelSeries Apex Pro Wireless', family: 'SteelSeries Apex Pro Wireless', kind: 'keyboard', vendorId: STEELSERIES, productIds: [0x1644, 0x1624, 0x1630],
    channel: { usagePage: 0xffc0, usage: 0x01, interface: 3 },
    steps: [
      { request: pad([0x00, 0xbc], 65), parse: (f) => (f.length < 2 || f[0] !== 0xbc ? null : f[1] === 0x01 ? {} : OFFLINE) },
      { request: pad([0x00, 0xd2], 65), parse: (f) => (f.length < 2 || f[0] !== 0xd2 ? null : aeroxBattery(f)) },
    ],
  },
  {
    name: 'SteelSeries Apex Pro TKL Wireless (cable)', family: 'SteelSeries Apex Pro Wireless', kind: 'keyboard', wired: true, vendorId: STEELSERIES, productIds: [0x1646, 0x1632, 0x1626], // 1626: Apex Pro Mini, same base in GG's spec
    channel: { usagePage: 0xffc0, usage: 0x01, interface: 3 },
    steps: [{ request: pad([0x00, 0x92], 65), parse: (f) => (f.length < 2 || f[0] !== 0x92 ? null : aeroxBattery(f)) }],
  },

  // Mice
  {
    name: 'EVGA X20', kind: 'mouse', vendorId: 0x3842, productIds: [0x2402],
    channel: [{ usagePage: 0xffff, usage: null }, { usagePage: 0xffff }], // the scan: ffff:---- and ffff:0001
    steps: [evgaX20Battery(0x02)],
  },
  {
    name: 'EVGA X20 (cable)', kind: 'mouse', vendorId: 0x3842, productIds: [0x2420], wired: true,
    channel: [{ usagePage: 0xffff, usage: null }, { usagePage: 0xffff }],
    steps: [evgaX20Battery(0x00)],
  },
  {
    // ATK "Hechi" mice (ATK's web hub, class Fr; vendor driver decoded, not hardware-confirmed): output
    // report 0B. 0B 14 asks if the mouse is awake (byte 4 = 0: asleep or off), 0B 13 for its info: byte 17
    // charging, 18 the level. ATK A9 PRO MAX 1147, its 1K dongle 1148 and 8K dongle 1196.
    name: 'ATK A9 PRO MAX (Hechi)', kind: 'mouse', vendorId: 0x373b, productIds: [0x1147, 0x1148, 0x1196],
    channel: { usagePage: 0xffa0, usage: 0x02 },
    steps: [
      { request: pad([0x0b, 0x14], 64), parse: (f) => (f.length < 5 || f[0] !== 0x0b || f[1] !== 0x14 ? null : f[4] === 0 ? OFFLINE : {}) },
      { request: pad([0x0b, 0x13], 64), parse: (f) => (f.length < 19 || f[0] !== 0x0b || f[1] !== 0x13 || f[18] < 1 ? null : { capacity: Math.min(f[18], 100), charging: f[17] === 1 }) },
    ],
  },
  {
    // DAREU's TG receivers with report id 0: "USB 2.4G Receiver" 260D:0042 (issue #434; EK75, EK75 PRO, A80,
    // COOL 98) and 0037 (Z82 PRO, EK87 PRO, EK81 MAX, EK106 PRO, DK108 PRO, Z68, A98, EK98 PRO, FK98, DK87 PRO,
    // EK21, FLEX 75), as DAREU's own software reads the keyboard behind them: the ALL IN ONE app 1.5.8.26
    // (TgUsbHidDevice.GetBatteryStatus, read 2026-12-14) and the web driver (dr.dareu.com tgdevice.js). Feature
    // report 0, 65 bytes, on the 0x000C/0x0001 collection: <target> 04 07 80, the target 0x10 for the first
    // slot. The app sends 04 as the length, the web driver 03; both read the same 4-byte answer. Not
    // confirmed on hardware.
    name: 'DAREU 2.4G receiver (TG)', kind: 'keyboard', vendorId: 0x260d, productIds: [0x0042, 0x0037, 0x0112], // 0112: its web driver's list
    channel: { usagePage: 0x000c, usage: 0x01 },
    steps: [dareuTg(0x00, 0x10)], fallbackSteps: [dareuTg(0x0a, 0x10)], fallbackOnRefusal: true, // 0A: krisgfx9, on an EK75 Pro
  },
  {
    // DAREU's TG mouse receiver 260D:1131 (A980 PRO, A980 PRO MAX, A950 AIR on TG firmware), read the same way
    // with report id 0x0A (ALL IN ONE get_ReportId and the web driver's FwType 1). Not confirmed on hardware.
    name: 'DAREU 2.4G mouse receiver (TG)', kind: 'mouse', vendorId: 0x260d, productIds: [0x1131],
    channel: { usagePage: 0x000c, usage: 0x01 },
    steps: [dareuTg(0x0a, 0x10)],
  },
  // The same frame from dr.dareu.com's list: the FLEX 87's receivers, and keyboards and mice on their cable, where the
  // target is 00 (krisgfx9 read 0046). Not confirmed on hardware.
  {
    name: 'DAREU FLEX 87 (TG)', family: 'DAREU 2.4G receiver (TG)', kind: 'keyboard', vendorId: 0x260d, productIds: [0x0210, 0x0211],
    channel: { usagePage: 0x000c, usage: 0x01 }, steps: [dareuTg(0x0a, 0x10)],
  },
  {
    name: 'DAREU keyboards (cable)', manyModels: true, family: 'DAREU 2.4G receiver (TG)', kind: 'keyboard', wired: true, vendorId: 0x260d,
    productIds: [0x0030, 0x0043, 0x0046, 0x0051, 0x0056, 0x0060, 0x0070, 0x0136, 0x0161, 0x0178, 0x0206],
    channel: { usagePage: 0x000c, usage: 0x01 }, steps: [dareuTg(0x00, 0x00)], fallbackSteps: [dareuTg(0x0a, 0x00)], fallbackOnRefusal: true,
  },
  {
    name: 'DAREU mice (cable)', family: 'DAREU 2.4G mouse receiver (TG)', kind: 'mouse', wired: true, vendorId: 0x260d,
    productIds: [0x1130, 0x1148, 0x1166, 0x1129, 0x1150, 0x1151, 0x1147, 0x1169],
    channel: { usagePage: 0x000c, usage: 0x01 }, steps: [dareuTg(0x0a, 0x00)],
  },
  {
    // Akko's "2.4G Wireless Keyboard" receiver 25A7:2420 (issue #456), as Akko's own web driver reads it
    // (web.akkogear.com, read 2026-12-10: filter {type "DeviceYZW", 9639/9248, usage page 1, usage 6}, class
    // ZF, feature report 0, 64 bytes). It sends FD and reads back AA 55 (a keyboard is on 2.4G), then every
    // 2 s sends FB and reads back <1 = can read> <level> <0 = online> <can write>. It has no charging flag,
    // and while the keyboard is away it keeps the last level: krisgfx9 (Wireless-Device-Battery-Monitor,
    // docs/akko_keyboard_receiver.md) measured 01 3A 00 01 awake, 01 3D 01 01 idle and 00 3D 01 00 asleep.
    // ROYALAXE keyboards come with the same receiver (R108 / Y97, issue #642: no answer with FD first). An R87's
    // owner recorded it with FB alone (s0ng1v/Octans issue #142): 01 5A 00 01 00 01 = 90 %, 01 5F 01 01 00 01 =
    // 95 % on the charger, 00 55 00 00 00 00 switched off, so FB is asked by itself when FD gets no AA 55.
    // Not confirmed on hardware here.
    name: 'Akko 2.4G receiver', kind: 'keyboard', vendorId: 0x25a7, productIds: [0x2420],
    channel: { usagePage: 0x0001, usage: 0x0006 },
    steps: [
      { via: 'feature', request: pad([0x00, 0xfd], 65), reportId: 0x00, length: 65, wait: 20, tries: 4, parse: akkoMode },
      { via: 'feature', request: pad([0x00, 0xfb], 65), reportId: 0x00, length: 65, wait: 20, tries: 4, parse: akkoBattery },
    ],
    fallbackSteps: [
      { via: 'feature', request: pad([0x00, 0xfb], 65), reportId: 0x00, length: 65, wait: 20, tries: 4, parse: royalaxeBattery },
    ],
  },
  // Keyboards on Shinetek's platform. AJAZZ's own web driver (ajazz.shinetek-ic.net, page-9c57e487fba44e27.js, read
  // 2026-12-27) opens FF02/0002 of the shared receiver 8fff and of each cable and writes AA 55 CC 33 0E on report 0
  // (getDeviceStatusAndBattery). Owners' frames agree: an AK820 Max Plus on the receiver 0E 42 01 00 = 66 % (BrimDeck
  // #613), a LANGTU T98 0E 4E 01 = 78 %, FF as the cable goes in (vigil-watt's docs), an Attack Shark X98 on 8fff
  // (krisgfx9's semico.cpp). Byte 7 stayed 0 on that T98 while it charged, so 0 there isn't taken as "not charging".
  // Several makers' keyboards share the receiver. Its mice are asked another way that nobody has measured: left out, as
  // are 9fff (issue #647) and 7fff (issue #374, answers nothing). Not confirmed on hardware here.
  ...[['Shinetek keyboard receiver', [0x8fff], false], ['AJAZZ AK820 (cable)', [0xa128], true], ['AJAZZ AK108 V2 (cable)', [0xa143], true],
    ['AJAZZ AK820 MAX (cable)', [0xa036, 0xa206, 0xa207, 0xa208], true], ['Attack Shark X98 (cable)', [0xa034], true]].map(([name, productIds, wired]) => ({
    name, family: 'Shinetek keyboard', manyModels: true, kind: 'keyboard', vendorId: 0x1a2c, productIds, wired,
    channel: { usagePage: 0xff02, usage: 0x0002 },
    steps: [{ request: pad([0x00, 0xaa, 0x55, 0xcc, 0x33, 0x0e], 65), parse: (f) => shinetekBattery(f, wired) }],
  })),
  {
    // ATK YOGO 75 PRO keyboard on its 2.4G dongle 373B:11FF (issue #444), as ATK's own ATK HUB reads it (v3.2.35,
    // read 2026-12-09: device table "0x11ff":"yogo_75pro", EVISION_V2 keyboard controller). On 0xFF60/0x61 it
    // writes 32-byte frames AA <cmd> <offset lo> <offset hi> <length> <request code lo> <hi> 00..: first
    // AA 10 (start), then AA 30 (power_info). A reply echoes the request code at bytes 5-6, byte 2 = FF is an
    // error, and its data starts at byte 8: the level (capped at 100), then 2 = charging. ATK HUB tries a
    // 64-byte frame when 32 gets no answer. Not confirmed on hardware.
    name: 'ATK YOGO 75 PRO (dongle)', family: 'ATK YOGO 75', kind: 'keyboard', vendorId: 0x373b, productIds: [0x11ff, 0x1200],
    channel: { usagePage: 0xff60, usage: 0x61 },
    steps: [
      { request: pad([0x00, 0xaa, 0x10, 0, 0, 0, 0x01, 0x00], 33), parse: atkEvisionStart },
      { request: pad([0x00, 0xaa, 0x30, 0, 0, 0, 0x02, 0x00], 33), parse: atkEvisionPower },
    ],
    fallbackSteps: [
      { request: pad([0x00, 0xaa, 0x10, 0, 0, 0, 0x01, 0x00], 65), parse: atkEvisionStart },
      { request: pad([0x00, 0xaa, 0x30, 0, 0, 0, 0x02, 0x00], 65), parse: atkEvisionPower },
    ],
  },
  {
    // KRUX Drox keyboard on its 2.4G dongle 3299:2736 (issue #332). Krux's web driver (krux.tech/drox-soft, read
    // 2026-12-10) talks to this id in PMO's AA frames on 0xFF60/0x61: AA <cmd> <offset lo hi> <length>,
    // answered with the same header and 55 (done) or 0F (failed) at byte 7. Its command list names
    // 0x30 = battery status; PMO's own hub (pmohub.cn, the same code) reads it as start AA 10, AA 30 with
    // length 0x18, level at byte 8, then stop AA 11. Without the start the keyboard answers 0F. Not
    // confirmed on hardware.
    name: 'KRUX Drox (dongle)', kind: 'keyboard', vendorId: 0x3299, productIds: [0x2736],
    channel: { usagePage: 0xff60, usage: 0x61 },
    steps: PMO_STEPS,
  },
  {
    // PMO's shared 2.4G receiver 36b0:3002 (Aurora 80, PMO P75, WAVE 75, PMO 80; issue #342): PMOHub 2.1.11
    // (pmohub.cn, read 2026-12-13) lists it as RECEIVER_24G and reads it with these same AA frames on
    // 0xFF60/0x61. Not confirmed on hardware.
    name: 'PMO keyboard (2.4G receiver)', kind: 'keyboard', vendorId: 0x36b0, productIds: [0x3002],
    channel: { usagePage: 0xff60, usage: 0x61 },
    steps: PMO_STEPS,
  },
  {
    // A Keychron mouse behind the Keychron Link 3434:d030 (issue #72). Keychron's Launcher (launcher.keychron.com,
    // read 2026-12-13) talks to it through the Link's "bridge" collection 0x008C/0x0001 with its 1K mouse
    // protocol: feature report 0x51 06 (20 data bytes), 200 ms, then GetFeature 0x51: 06 <version 2> <vid 2>
    // <pid 2> .. <mode at 10> <level at 11> <state at 12, non-zero charging>. Keychron keyboards on the Link
    // have no battery command (Keychron's QMK firmware), so they give no reading. Not confirmed on hardware.
    // The report is 1001 bytes long there, so Windows refuses a shorter read (krisgfx9, on a real M3); the short one
    // stays as the second try. The cables of the M3, M1, M3 Mini, M2, M2 Mini, M6 and M7 take the same command.
    name: 'Keychron mouse (Keychron Link)', family: 'Keychron 1K mouse', kind: 'mouse', vendorId: 0x3434, productIds: [0xd030, 0xd031],
    channel: { usagePage: 0x008c, usage: 0x0001 },
    steps: KEYCHRON_1K,
  },
  {
    name: 'Keychron 1K mouse (cable)', family: 'Keychron 1K mouse', kind: 'mouse', wired: true, vendorId: 0x3434,
    productIds: [0xd033, 0xd035, 0xd036, 0xd03b, 0xd03d, 0xd03f, 0xd044], channel: { usagePage: 0x008c, usage: 0x0001 }, steps: KEYCHRON_1K,
  },
  {
    // ATK "Waizowl" mice (ATK's web hub, class Qr; vendor driver decoded, not hardware-confirmed): report
    // 2, 0E 81 01 = get control data; byte 5 the level, 6 the state (1 charging, 2 asleep or not linked).
    // ATK's hub sends and reads it as FEATURE report 2 (class I$ promiseRun: sendFeatureReport, then
    // receiveFeatureReport); it checks only the command id, byte 3. ATK Duckbill ELITE 1282, 8K dongle 1283.
    name: 'ATK Duckbill ELITE (Waizowl)', kind: 'mouse', vendorId: 0x373b, productIds: [0x1282, 0x1283],
    channel: { usagePage: 0xff02, usage: 0x02 },
    steps: [{
      via: 'feature', request: pad([0x02, 0x0e, 0x81, 0x01], 64), reportId: 0x02, length: 64, wait: 20, tries: 5,
      parse: (f) => (f.length < 7 || f[0] !== 0x02 || f[3] !== 0x01 ? null
        : f[6] === 2 ? OFFLINE : f[5] < 1 || f[5] > 100 ? null : { capacity: f[5], charging: f[6] === 1 }),
    }],
  },
  {
    // MCHOSE's newer mice (M HUB newMouseFilters; vendor driver decoded, MyFinder implements it, not
    // hardware-confirmed): output report 4D 01 01 00 00 09 00 00 08 = read device info; the reply echoes
    // 00 09 at 4-5, byte 19 charge state, 20 the level (0 = not linked), FF at 8 = not ready yet.
    name: 'MCHOSE A5 V3, A7 V3, K7 V2, R7 Ultra, V7 Pro, G3 V3', kind: 'mouse', vendorId: 0x3837,
    productIds: [0x1014, 0x1016, 0x1018, 0x101c, 0x101d, 0x4026, 0x4027, 0x4028, 0x4029, 0x402a, 0x4030, 0x4031, 0x4032, 0x4033, 0x4034, 0x4035, 0x4037, 0x4038, 0x403a, 0x403b, 0x403d, 0x403e, 0x4041,
      0x4036, 0x403c, 0x403f, 0x4040, 0x4043], // cables: R7 Ultra, K7 V2 Ultra, A7 Magnetic, K5 V2, A7 V4 Ultra+ (M HUB)
    channel: [{ usagePage: 0xff01 }, { usagePage: 0xff0b }],
    steps: [{
      request: pad([0x4d, 0x01, 0x01, 0x00, 0x00, 0x09, 0x00, 0x00, 0x08], 64),
      parse: (f) => (f.length < 21 || f[0] !== 0x4d || f[4] !== 0x00 || f[5] !== 0x09 || f[8] === 0xff ? null
        : f[20] === 0 || f[20] > 100 ? null : { capacity: f[20], charging: f[19] === 1 }), // M HUB retries a 0 before calling it off
    }],
  },
  {
    // VGN "ldMs" mice (VGN's web driver, class Wr; vendor driver decoded, not hardware-confirmed): report
    // A0, A0 02 25 = power, level at byte 3. Dragonfly F1 V2 Extreme 101b / receiver 1a18, Falcon3 Extreme
    // 102e / 1a2a, Falcon3 Extreme+ 1037 / 1a29.
    name: 'VGN Dragonfly F1 V2 Extreme, Falcon3 Extreme', kind: 'mouse', vendorId: 0x391d, productIds: [0x101b, 0x1a18, 0x102e, 0x1a2a, 0x1037, 0x1a29],
    channel: { usagePage: 0xffa0, usage: 0x02 },
    steps: [{ request: pad([0xa0, 0x02, 0x25], 33), parse: (f) => (f.length < 4 || f[0] !== 0xa0 || f[1] !== 0x02 || f[2] !== 0x25 || f[3] < 1 || f[3] > 100 ? null : { capacity: f[3] }) }],
  },
  {
    // VGN "king" mice (VGN's web driver, class Zd; vendor driver decoded, not hardware-confirmed): report
    // 0x20 with the user-config read 08; the reply echoes 08 at byte 8, the level at 17.
    name: 'VGN (king)', kind: 'mouse', vendorId: 0x372e, productIds: [0x10ac, 0x10ad],
    channel: { usagePage: 0xff10, usage: 0x10 },
    steps: [vgnKing()],
  },
  {
    name: 'VGN (king)', kind: 'mouse', vendorId: 0x9981, productIds: [0x6002, 0x7002],
    channel: { usagePage: 0xff10, usage: 0x10 },
    steps: [vgnKing()],
  },
  {
    // Pulsar's Sonix "Fusion2" dongles and mice (pulsar-mouse-linux feinmann8k.py, xlite_v4_wireless.py,
    // fusion2_8k_dongle.py, x3.py; on hardware: dongle 88 %, X3 on its cable 87 % and charging): feature
    // report 0 on interface 3, register 08/81 read with a 16-bit sum at the end; level at byte 6 (7 with
    // the report id), FF = the dongle has no mouse; register 83 gives charging.
    name: 'Pulsar Xlite V4, X3, Feinmann (Fusion2)', kind: 'mouse', vendorId: 0x3710, productIds: [0x5402, 0x5403, 0x5404, 0x3401, 0x3409, 0x3410],
    channel: { interface: 3 },
    steps: PULSAR_FUSION2_STEPS,
  },
  {
    // Zebronics' Compx receiver 3554:fc0a doesn't speak the VXE frame: it keeps the level in feature
    // report 6, 06 00 02 00 <counter> <percent> 14 80 (TaskbarVitals zebronics.cpp, a local capture).
    // That capture only ever saw 64 (100 %), and a similar feature report 6 on other Compx receivers
    // turned out to stay at 100 % (issue #6), so it is on the not-confirmed list until an owner checks it.
    name: 'Zebronics receiver', kind: 'mouse', vendorId: 0x3554, productIds: [0xfc0a],
    channel: { usagePage: 0xff02, usage: 0x02 },
    steps: [{ via: 'feature', reportId: 0x06, length: 8, wait: 0, tries: 2, parse: (f) => (f.length < 6 || f[0] !== 0x06 || f[5] < 1 || f[5] > 100 ? null : { capacity: f[5] }) }],
  },
  {
    // Darmoshark M3 XS Pro on its cable (HaloBattery #430, 63 %, which calls it the N5; Darmoshark's own list says M3 XS Pro): the receiver's 41 00 81 01 as 01 00 81 01,
    // so the last byte is 0x1E to keep the frame's sum at 0xA1 (the receiver 1915:0723 is on the OGM entry).
    name: 'Darmoshark M3 XS Pro (cable)', family: 'Darmoshark', kind: 'mouse', wired: true, vendorId: 0x1915, productIds: [0x073c],
    channel: { usagePage: 0xff0a, usage: 0x01 },
    steps: [{ request: nordicRequest(0x01, 0x1e), parse: nordicBattery }],
  },
  {
    // SteelSeries Aerox 3 Wireless Gen 2 (rivalcfg branch device_aerox3_wireless_gen2; the #276 owner's
    // traces D2 00 61 00 = 97 %, 92 01 64 00): plain percent at byte 2, charging at 1, 0xFF = not known yet.
    name: 'SteelSeries Aerox 3 Wireless Gen 2', kind: 'mouse', vendorId: STEELSERIES, productIds: [0x1890],
    channel: { interface: 3 },
    steps: [{ request: [0x00, 0xd2], parse: aerox3Gen2(0xd2) }],
  },
  {
    name: 'SteelSeries Aerox 3 Wireless Gen 2 (cable)', kind: 'mouse', wired: true, vendorId: STEELSERIES, productIds: [0x1892],
    channel: { interface: 3 },
    steps: [{ request: [0x00, 0x92], parse: aerox3Gen2(0x92) }],
  },
  {
    // Rival 650 Wireless (rivalcfg rival650.py): the Rival 3 Wireless's request, on interface 0.
    name: 'SteelSeries Rival 650 Wireless', kind: 'mouse', vendorId: STEELSERIES, productIds: [0x1726],
    channel: { interface: 0 },
    steps: [{ request: [0x00, 0xaa, 0x01], parse: (f) => (f.length < 3 ? null : f[0] === 0 || f[0] > 100 || (f[0] === 0x40 && f[1] === 0xff) ? OFFLINE : { capacity: f[0], charging: !!f[2] }) }],
  },
  {
    // The Rival 650 on its cable (172b): the same request; a silent read isn't the mouse being off.
    name: 'SteelSeries Rival 650 Wireless (cable)', kind: 'mouse', wired: true, vendorId: STEELSERIES, productIds: [0x172b],
    channel: { interface: 0 },
    steps: [{ request: [0x00, 0xaa, 0x01], parse: (f) => (f.length < 3 || f[0] === 0 || f[0] > 100 || (f[0] === 0x40 && f[1] === 0xff) ? null : { capacity: f[0], charging: !!f[2] }) }],
  },
  {
    // Rival Pro (rivalcfg PR #294, captured from GG and tested by its author): 92 00 <mouse %> ...
    // GG's own spec for this base station covers the Sensei Pro, Sensei Pro Mini, Rival Pro and Rival Pro Mini, on
    // 1880 and the travel dongle 1882 (OpenMouse; 1882 not seen on hardware).
    name: 'SteelSeries Rival Pro, Sensei Pro', kind: 'mouse', vendorId: STEELSERIES, productIds: [0x1880, 0x1882],
    channel: [{ usagePage: 0xffc0, usage: 0x01 }, { interface: 2 }],
    steps: [{ request: [0x00, 0x92], parse: (f) => (f.length < 3 || f[0] !== 0x92 || f[2] < 1 || f[2] > 100 ? null : { capacity: f[2] }) }],
  },
  ...asusMice(),
  {
    // HyperX Pulsefire Haste 2 Wireless and Haste 2 Core Wireless (NGENUITY's protocol; fuyue521's notes,
    // level = NGENUITY on 0ab5 and 0f98; HaloBattery hyperx_ngenuity.py): the Cloud Alpha 2's two steps
    // on 0xFF00/0x0001.
    name: 'HyperX Pulsefire Haste 2 Wireless', kind: 'mouse', vendorId: HP, productIds: [0x0f98, 0x0ab5, 0x0299], // 0299: revision 2
    channel: { usagePage: 0xff00, usage: 0x01 },
    steps: hyperxAlpha2Steps(),
    fallbackSteps: hyperxAlpha2Steps(), // a waking mouse can leave the first question unanswered (krisgfx9 #376)
  },
  {
    // On its cable (0d97) 52 01 answers 0 although the mouse is there (OpenMouse hyperx-pulsefire-haste-2-s.md,
    // krisgfx9 #376), so only the battery is asked.
    name: 'HyperX Pulsefire Haste 2 Wireless (cable)', kind: 'mouse', wired: true, vendorId: HP, productIds: [0x0d97, 0x0f97], // 0f97: revision 2
    channel: { usagePage: 0xff00, usage: 0x01 },
    steps: hyperxAlpha2Steps().slice(1),
  },
  // The same two questions on the rest of the family: Haste 2 Mini, Saga Pro (tested on hardware, ferloom #553;
  // its cable is on FF13) and Haste 2 S (its owner's reply 51 02 2F 00 1C 00 E8 0E = 47 %, ferloom #201; on
  // FF90/FF00). None is confirmed on hardware here.
  ...[['HyperX Pulsefire Haste 2 Mini Wireless', 0x0da0, 0x0ba0, [{ usagePage: 0xff00, usage: 0x01 }]],
    ['HyperX Pulsefire Saga Pro Wireless', 0x06bf, 0x04bf, [{ usagePage: 0xff00, usage: 0x01 }, { usagePage: 0xff13 }]],
    ['HyperX Pulsefire Haste 2 S Wireless', 0x0bb8, 0x0ab8, [{ usagePage: 0xff90, usage: 0xff00 }]],
  ].flatMap(([name, dongle, cable, channel]) => [
    { name, kind: 'mouse', vendorId: HP, productIds: [dongle], channel, steps: hyperxAlpha2Steps(), fallbackSteps: hyperxAlpha2Steps() },
    { name: `${name} (cable)`, kind: 'mouse', wired: true, vendorId: HP, productIds: [cable], channel, steps: hyperxAlpha2Steps().slice(1) },
  ]),
  {
    // The first Pulsefire Haste Wireless: the Dart's question, answered 51 00 00 09 <percent> <0, 1 charging, 2
    // full> (an owner's replies in ferloom #1049). 51 .. 02 EC is an error, not a level. Not confirmed here.
    name: 'HyperX Pulsefire Haste Wireless', kind: 'mouse', vendorId: HP, productIds: [0x028e, 0x048e],
    channel: [{ usagePage: 0xff00 }, { usagePage: 0xff13 }],
    steps: [hyperxHeartbeat(0x09)],
  },
  {
    // HyperX Pulsefire Dart (santeri3700's reverse engineering, from captures): the heartbeat 00 51,
    // answered 51 00 00 03 <percent> <charging 1 / full 2>. 16e1 is the dongle, 16e2 the cable.
    name: 'HyperX Pulsefire Dart', kind: 'mouse', vendorId: KINGSTON, productIds: [0x16e1, 0x16e2],
    channel: [{ usagePage: 0xff00 }, { usagePage: 0xff13 }],
    steps: [hyperxHeartbeat(0x03)],
  },
  {
    // The Dart under HP's vendor id, from NGENUITY's tables. Not confirmed on hardware.
    name: 'HyperX Pulsefire Dart (HP)', kind: 'mouse', vendorId: HP, productIds: [0x068e, 0x088e],
    channel: [{ usagePage: 0xff00 }, { usagePage: 0xff13 }],
    steps: [hyperxHeartbeat(0x03)],
  },
  {
    // MSI VERSA PRO WIRELESS (HaloBattery msi.py parse_pro_reply, tested by its reporter): 00 0D B0 01 .. 05
    // on 0x00FF/0x0001; reply byte 6 = 05, level at 8, 9 = 01 on external power.
    name: 'MSI VERSA PRO Wireless', kind: 'mouse', vendorId: 0x0db0, productIds: [0x1fc6],
    channel: { usagePage: 0x00ff, usage: 0x01 },
    steps: [{
      request: pad([0x00, 0x0d, 0xb0, 0x01, 0x00, 0x00, 0x00, 0x05], 65),
      parse: msiProBattery,
    }],
  },
  {
    // MSI STRIKE PRO WIRELESS keyboard: the same frame (HaloBattery, on hardware). Not confirmed here.
    name: 'MSI STRIKE PRO Wireless', kind: 'keyboard', vendorId: 0x0db0, productIds: [0x1620],
    channel: { usagePage: 0x00ff, usage: 0x01 },
    steps: [{ request: pad([0x00, 0x0d, 0xb0, 0x01, 0x00, 0x00, 0x00, 0x05], 65), parse: msiProBattery }],
  },
  {
    // NZXT Lift Elite Wireless (HaloBattery nzxt.py, a USBPcap of CAM, #148; both links confirmed):
    // 4E 02 81 00 B0, reply 4E 02 97 ...: level 16-bit at 17-18, charging bit 0 of byte 22. Silent while
    // NZXT CAM is open.
    name: 'NZXT Lift Elite Wireless', kind: 'mouse', vendorId: 0x1e71, productIds: [0x2101, 0x2129],
    channel: { usagePage: 0xffca, usage: 0x01 },
    steps: [{
      request: pad([0x4e, 0x02, 0x81, 0x00, 0xb0], 64),
      parse(f) {
        if (f.length < 27 || f[0] !== 0x4e || f[1] !== 0x02 || f[2] !== 0x97) return null;
        const level = f[17] | (f[18] << 8);
        return level >= 1 && level <= 100 ? { capacity: level, charging: !!(f[22] & 1) } : null;
      },
    }],
  },
  {
    // Cooler Master MM712 (checked by HaloBattery) and MM731 on their shared receiver 01b7 or cables
    // (syntactic-spice/coolermaster-usb-protocol, riVFerd/MM731-Controller): 46 81, reply 47 81 <model>
    // ... level at 10, charging at 11.
    name: 'Cooler Master MM712, MM731', kind: 'mouse', vendorId: 0x2516, productIds: [0x01b7, 0x0169, 0x0167],
    channel: { usagePage: 0xff0a, interface: 3 },
    steps: [{
      request: [0x00, 0x46, 0x81, 0x00],
      parse: (f) => (f.length < 12 || f[0] !== 0x47 || f[1] !== 0x81 || f[10] < 1 || f[10] > 100 ? null : { capacity: f[10], charging: !!f[11] }),
    }],
  },
  {
    // VAXEE wireless dongles (ryanlewis/mousebatt protocol.rs, stuffz/mouse-battery-monitor; HaloBattery
    // vaxee.py on an E1 Wireless): feature report 0E A5 0B 01 01 -> value at 5 in 5 % steps; 0x10 = charging.
    name: 'VAXEE wireless', kind: 'mouse', vendorId: 0x3057, productIds: [0x1001, 0x1002, 0x2001, 0x2002],
    channel: { usagePage: 0xff05 },
    steps: [vaxeeStep(0x0b, (v) => (v >= 1 && v <= 20 ? { capacity: v * 5 } : null)), { ...vaxeeStep(0x10, (v) => ({ charging: v !== 0 })), optional: true }],
  },
  {
    // CROCIRIS X7 receiver (TaskbarVitals crociris.cpp, from the vendor's WebHID hub; 97 % on hardware):
    // AA 12, reply 55 12 <len> 00 <charging> <percent> <full> <link>; link low nibble 1 = linked.
    name: 'CROCIRIS X7', kind: 'mouse', vendorId: 0x36f9, productIds: [0xaa20],
    channel: { usagePage: 0xff0a, usage: 0x01 },
    steps: [{
      request: pad([0x00, 0xaa, 0x12, 0x00, 0x00], 65),
      parse: (f) => (f.length < 8 || f[0] !== 0x55 || f[1] !== 0x12 ? null
        : (f[7] & 0x0f) !== 1 || f[5] === 0 ? OFFLINE : f[5] > 100 ? null : { capacity: f[5], charging: !!f[4] }),
    }],
  },
  {
    // DARKRIM SHADOW (TaskbarVitals docs/darkrim.md, from DARKRIM's app and hardware): a fixed request
    // with its CRC, reply FE 03 10 00 02 .. <b> at byte 11: low 7 bits percent, top bit charging.
    name: 'DARKRIM SHADOW', kind: 'headset', vendorId: 0x3654, productIds: [0x6901],
    channel: { usagePage: 0xff02, usage: 0x02, interface: 3 },
    steps: [{
      request: pad([0x00, 0xfe, 0x03, 0x10, 0x00, 0x01, 0x00, 0x01, 0x02, 0x00, 0x01, 0x00, 0x9b, 0x15], 65),
      parse: (f) => (f.length < 12 || f[0] !== 0xfe || f[1] !== 0x03 || f[2] !== 0x10 || f[4] !== 0x02 || (f[11] & 0x7f) < 1 || (f[11] & 0x7f) > 100 ? null
        : { capacity: f[11] & 0x7f, charging: !!(f[11] & 0x80) }),
    }],
  },
  {
    // Ninjutso Sora V3 (OpenMouse's ninjutso codecs; HaloBattery: both links matched NinjaForce):
    // feature report 6, 16 bytes; 06 12 = level, 06 11 = charging; the value at byte 8.
    // Its 2.4G receiver is eb02 (#379): NinjaForce (ninjaforce.co, read 2026-12-10) sends report 6 to whichever
    // collection declares it and, on its receivers (eb01, eb02, eb03), first asks 06 13 whether the mouse is
    // online (byte 8 = 1). Windows refused report 6 on the receiver's 0xFF01, so 0xFF00 and 0xFF02 follow.
    name: 'Ninjutso Sora V3', kind: 'mouse', vendorId: 0x093a, productIds: [0xe010],
    channel: NINJUTSO_CHANNELS, steps: NINJUTSO_STEPS,
  },
  {
    name: 'Ninjutso Sora V3', kind: 'mouse', vendorId: 0x093a, productIds: [0xeb02, 0xeb03],
    channel: NINJUTSO_CHANNELS, steps: [NINJUTSO_ONLINE, ...NINJUTSO_STEPS],
  },
  {
    // Ninjutso TEN / TEN AIR receiver 093a:eb01 (issue #445): OpenMouse's mouse-protocol (from the JavaScript
    // of Ninjutso's NinjaForce web panel; not checked on hardware there) puts it in the Sora V3's protocol
    // group, read the same way. The owner's scan saw feature 6 all zeros, which is what it returns before
    // a request is set. NinjaForce itself was not reachable to re-read. Not confirmed on hardware.
    name: 'Ninjutso TEN', kind: 'mouse', vendorId: 0x093a, productIds: [0xeb01],
    channel: NINJUTSO_CHANNELS, steps: [NINJUTSO_ONLINE, ...NINJUTSO_STEPS],
  },
  // G-Wolves VUK on its 8K Receiver-N (33e4:3917, issue #375) and its cable (3908). G-Wolves' web driver
  // (mouse.xyz) marks the VUK "old protocol"; its getOldBattery (read in a copy of that driver's code):
  // feature report 0 of 64 bytes, 00 02 8F <1 on the receiver, 0 on the cable>, then the reply
  // A1 02 8F .. <charging> <level> (with or without a byte before it). The collection is the one with the
  // 64-byte feature report (0xFFFF here). Not confirmed on hardware.
  // The HTX Mini on its 8K Receiver-N 33e4:2717 (issue #578) and its cable 2708 is old protocol too
  // (mouse.fit 1.0.0.56 env-models.json: "HTX Mini", IsNewProtocol 0, PIDWireless 2717, PIDWired 2708).
  ...[['G-Wolves VUK', [0x3917], 1, false], ['G-Wolves VUK', [0x3908], 0, true],
    ['G-Wolves HTX Mini', [0x2717], 1, false], ['G-Wolves HTX Mini', [0x2708], 0, true]].map(([family, productIds, link, wired]) => ({
    name: wired ? `${family} (cable)` : family, family, kind: 'mouse', vendorId: 0x33e4, productIds, wired,
    channel: { usagePage: 0xffff },
    steps: [gwolvesOld(link)],
  })),
  // G-Wolves' "new protocol" mice (issue #546: Fenrir Pro on its 8K Receiver-N 33e4:3617). G-Wolves' web
  // driver (mouse.fit, 1.0.0.56, read 2026-12-19) lists them with XVI 1 and IsNewProtocol 1 and reads
  // them with getBatPer: feature report 0 of 64 bytes, 00 00 02 02 00 83 (byte 2 = WiredDeviceID, 2 for
  // all of them, on the receiver and the cable), 100 ms, then the reply A1 .. .. 02 .. 83 <charging>
  // <level %> (with or without a byte before it). No match means the mouse is asleep. Same 0xFFFF
  // collection as the VUK; #546's channels match #375's. 3817 is the shared 8K receiver (HTM Plus's own).
  // Not confirmed on hardware.
  ...[
    ['G-Wolves Fenrir Pro', [0x3617], false], ['G-Wolves Fenrir Pro (cable)', [0x3608], true],
    ['G-Wolves HSK Pro 2.0', [0x6817], false], ['G-Wolves HSK Pro 2.0 (cable)', [0x6808], true],
    ['G-Wolves HTXU', [0x5617], false], ['G-Wolves HTXU (cable)', [0x5608], true],
    ['G-Wolves mouse (8K receiver)', [0x3817], false, 'G-Wolves HTM Plus'], ['G-Wolves HTM Plus (cable)', [0x3808], true, 'G-Wolves HTM Plus'],
  ].map(([name, productIds, wired, family]) => ({
    name, ...(family ? { family } : {}), kind: 'mouse', vendorId: 0x33e4, productIds, wired,
    channel: { usagePage: 0xffff },
    steps: [gwolvesNew],
  })),
  // Pwnage mice (issue #629: Trinity CF on its dongle 3662:2006). Pwnage's own web hub (pwnage.com/pages/drivers-hub,
  // hub-3.5.5.min.js, read 2026-12-25) lists each mouse's cable and dongle id and reads all five with one question:
  // feature report 0 of 64 bytes, answered A1 with bytes 4 and 5 repeated; A0 = busy or no mouse, asked again. The
  // bytes are the G-Wolves ones: renanleonel (windows-taskbar-battery pwnage.rs) caught A1 00 02 02 00 83 00 58 on
  // 2006 while the hub showed 88 %, .. 01 49 on the cable 2005 (73 %, charging) and A0 with the mouse off. It is the
  // 0xFFFF collection without a usage, not 0xFFFF/0x0001. The Symm 3 is a CompX mouse (kysona.js). Not confirmed here.
  ...[['StormBreaker V2', 0x2002, 0x2001], ['StormBreaker Max CF', 0x2004, 0x2003], ['Trinity CF', 0x2006, 0x2005],
    ['StormBreaker V3', 0x2008, 0x2007], ['Vanta', 0x200a, 0x200b]].flatMap(([model, dongle, wired]) => [[dongle, false], [wired, true]].map(([id, onCable]) => ({
    name: `Pwnage ${model}${onCable ? ' (cable)' : ''}`, family: `Pwnage ${model}`, kind: 'mouse', vendorId: 0x3662, productIds: [id], wired: onCable,
    channel: [{ usagePage: 0xffff, usage: null }, { usagePage: 0xffff, usage: 0 }],
    steps: [gwolvesNew],
  }))),
  ...YXT_MICE.flatMap(([cable, receiver, family]) => [[receiver, false], [cable, true]].map(([id, wired]) => ({
    name: wired ? `${family} (cable)` : family, family, kind: 'mouse', ...(wired ? { wired: true } : {}), vendorId: 0xb6a4, productIds: [id],
    // asked a second time when nothing came: the 40c1 only answers after a first read of the report
    channel: { usagePage: 0xff01, usage: 0x01 }, steps: yxtSteps(wired), fallbackSteps: yxtSteps(wired),
  }))),
  {
    // Not confirmed on hardware; the mouse of #640 isn't named, so other mice may use this receiver too.
    name: 'FURYCUBE G11 (CY receiver)', kind: 'mouse', vendorId: 0xb832, productIds: [0x0011],
    channel: { usagePage: 0xff01, usage: 0x01 }, steps: CY_STEPS,
  },
  {
    // Delux M800 Pro / Kmart wireless mouse receiver and cable (fuyue521 misc_mice.cpp; OpenMouse's kmart,
    // confirmed on 5b2f): feature report 0C 01 20 00 <sequence> (the sequence must change), level at 18,
    // state at 19 (1 charging, 2 full).
    name: 'Delux M800 Pro', kind: 'mouse', vendorId: 0x248a, productIds: [0x5b2f, 0x5b2e],
    channel: { usagePage: 0xff00, usage: 0x01 },
    steps: [deluxStep()],
    fallbackSteps: [deluxStep()], // the first answer can be empty until it is asked again (OpenMouse, M800Control)
  },
  {
    // Redragon M690 PRO receiver (OpenMouse redragon, verified on firmware 2.95/2.97; BrimDeck): feature
    // report 5, 8 bytes. 05 80 asks if the mouse is linked, 05 90 for the status: 05 90 11 <percent>.
    // Its receiver calls itself "M690-PRO" (OpenMouse); other mice share its id (the entry below).
    name: 'Redragon M690 PRO', kind: 'mouse', vendorId: 0x258a, productIds: [0x002f], product: /M690/i,
    channel: { usagePage: 0xff00, usage: 0x01, interface: 1 },
    steps: [
      { via: 'feature', request: pad([0x05, 0x80], 8), reportId: 0x05, length: 8, wait: 60, tries: 3, parse: (f) => (f[0] !== 0x05 || f[1] !== 0x80 ? null : f[2] === 1 ? {} : OFFLINE) },
      { via: 'feature', request: pad([0x05, 0x90], 8), reportId: 0x05, length: 8, wait: 30, tries: 3, parse: redragonPower },
    ],
  },
  {
    // Redragon M602-KS and other mice on the same SinoWealth receiver id (258a:002f, issue #271). Redragon's
    // own M602-KS software (Redragon_M602KS_Software.exe, Cfg.ini PID 002E / PID2 002F; read 2026-12-05)
    // asks only the status: SetFeature 05 90 00.. (8 bytes), 20 ms, GetFeature report 5. It never asks
    // 05 80. The level is confirmed by the owner in #271; with the mouse off the receiver may go on giving
    // the last one, but no scan shows that state yet.
    name: 'Redragon M602-KS', kind: 'mouse', vendorId: 0x258a, productIds: [0x002f],
    channel: { usagePage: 0xff00, usage: 0x01, interface: 1 },
    steps: [
      { via: 'feature', request: pad([0x05, 0x90], 8), reportId: 0x05, length: 8, wait: 30, tries: 3, parse: redragonPower },
    ],
  },
  {
    name: 'SteelSeries Rival 3 Wireless', kind: 'mouse', vendorId: STEELSERIES, productIds: [0x1830, 0x1872],
    channel: { interface: 3 },
    // The answer has no command in it: a 16-bit level and the charging byte (19 00 00 = 25 %). 40 FF is a
    // SteelSeries dongle without its mouse; anything else out of shape belongs to another question.
    steps: [{
      request: [0x00, 0xaa, 0x01],
      parse: (f, productId) => (f.length < 3 ? null : f[0] > 100 || f[1] === 0xff ? OFFLINE
        : f[0] === 0 || f[1] !== 0 || (productId === 0x1830 && f[2] > 1) ? null : { capacity: f[0], charging: !!f[2] }),
    }],
  },
  {
    name: 'SteelSeries Aerox and Prime Wireless', kind: 'mouse', vendorId: STEELSERIES,
    productIds: [0x1838, 0x1878, 0x1852, 0x185c, 0x1860, 0x1858, 0x1874, 0x1840, 0x1848],
    channel: { interface: 3 },
    steps: [{ request: [0x00, 0xd2], parse: aeroxMouse(0xd2) }],
    fallbackSteps: [{ request: [0x00, 0xd2], parse: aeroxMouse(0xd2) }], // asked again: with GG open one question can get lost
  },
  {
    name: 'SteelSeries Aerox and Prime Wireless (cable)', kind: 'mouse', wired: true, vendorId: STEELSERIES,
    productIds: [0x183a, 0x187a, 0x1854, 0x185e, 0x1862, 0x185a, 0x1876, 0x1842, 0x184a],
    channel: { interface: 3 },
    steps: [{ request: [0x00, 0x92], parse: aeroxMouse(0x92) }],
    fallbackSteps: [{ request: [0x00, 0x92], parse: aeroxMouse(0x92) }],
  },
  {
    // Finalmouse UltralightX dongle 361d:0100 (issue #571), from Finalmouse's own XPANEL web app (WebHID,
    // read 2026-12-20): output report 4 = <2+len> <80|cmd> <len> <payload>, answers on input report 5 as
    // <2+len> <cmd> <len> <payload>. XPANEL asks "all" (cmd 60) and takes the battery from the burst:
    // 26 = state of charge (> 100 = none) + mV, 05 = cell mV (XPANEL's own curve), 25 = charging, 24 = link
    // (0 = mouse not linked). The owner's scan has the dongle's own 0D frames (signal strength, -22 dBm),
    // not the battery. Which of 26 / 05 the ULX firmware sends isn't known, so either is taken; the short
    // request is padded by Windows to the collection's own length. Not confirmed on hardware yet.
    name: 'Finalmouse UltralightX', kind: 'mouse', vendorId: 0x361d, productIds: [0x0100],
    channel: { usagePage: 0xff00, usage: 0x01 },
    steps: [{ request: [0x04, 0x02, 0xe0, 0x00], parse: finalmouseBattery, timeoutMs: 3000 }],
    fallbackSteps: [{ request: [0x04, 0x02, 0x85, 0x00], parse: finalmouseBattery, timeoutMs: 3000 }],
  },
  {
    // Fractal Design Scape headset on its dongle 36bc:0001 (issue #566), from Fractal's own Adjust Pro web
    // app (WebHID, classes BTDongle and Headset, read 2026-12-20): output report 2 = <device> <command> on
    // the FF00/0001 collection, answered on input report 2 as <device> <command> <status 0> <data>.
    // F1 21 = the headset's state through the dongle: battery % at data[14], 1 at data[18] while the headset
    // is linked, 1 at data[22] on its cable. The dongle's own 11 21 "connected" byte flaps with the radio
    // (scapectl, on hardware), so it isn't asked. Not confirmed on hardware here yet.
    name: 'Fractal Design Scape', kind: 'headset', vendorId: 0x36bc, productIds: [0x0001],
    channel: { usagePage: 0xff00, usage: 0x01 },
    steps: [
      {
        request: [0x02, 0xf1, 0x21],
        parse(f) {
          if (f.length < 20 || f[0] !== 0x02 || f[1] !== 0xf1 || f[2] !== 0x21 || f[3] !== 0) return null;
          if (f[19] !== 1) return OFFLINE; // off, out of range or on its stand
          return f[15] < 1 || f[15] > 100 ? null : { capacity: f[15], charging: f.length > 23 ? f[23] === 1 : null };
        },
      },
    ],
  },
  ...require('./table-more')({
    OFFLINE, levelIn, nordicRequest, nordicBattery, vaxeeStep, ninjutsoSteps: NINJUTSO_STEPS, finalmouseBattery, pulsarSteps: PULSAR_FUSION2_STEPS, gwolvesOld, gwolvesNew,
    sonixSteps: SONIX_INFO_STEPS, pmoReply, atkEvisionStart, atkEvisionPower, bytechKeyboard: BYTECH_KEYBOARD,
  }),
  ...require('./table-audio')({ OFFLINE, levelIn, jabraStep, eposCrc, maonoBattery, mchoseStatus, hecate }),
];

// An entry with `product` (a regex on the HID product string) only claims a device whose name fits:
// for ids a maker shares between products, or borrows from another company (Apple's 05ac).
// Such entries come before any entry for the same ids without one.
function find(logicalDevice) {
  const name = String(logicalDevice.product || '');
  return DEVICES.find((d) => d.vendorId === logicalDevice.vendorId && d.productIds.includes(logicalDevice.productId)
    && (!d.product || d.product.test(name))) || null;
}

// The card's icon type for a device this table reads (issue #499: an AULA F75 dongle named "2.4G ..."
// got the plug icon); null when the entry says nothing the icons know.
const ICON_KINDS = new Set(['mouse', 'keyboard', 'headset', 'controller']);
function iconKind(logicalDevice) {
  const entry = find(logicalDevice);
  return entry && ICON_KINDS.has(entry.kind) ? entry.kind : null;
}

module.exports = { DEVICES, find, iconKind };

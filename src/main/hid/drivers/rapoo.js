// Rapoo's second-generation VT mice (24ae:1413, 24ae:1417; issues #51, #197), as rapoo-tray
// (Iris-0109, checked on hardware), FerrisPulse and pedro3z0/rapoo-software-linux read them. The
// mouse sends input report 7 on 0xFF00/0x0002 by itself every few seconds while it moves:
//   07 <link: 0x2_ dongle, 0x1_ cable> <dpi stage> <dpi x> <dpi y> <flags> <percent> ...
// charging is bit 1 of the flags. To make it send one now, "unlock" 06 A5 A3 (33 bytes) is written on
// 0xFF00/0x000E. Feature report 0x2B is never read: on Rapoo it drops the link until a replug.
const { execFile } = require('child_process');
const path = require('path');
const session = require('../session');

const VENDOR = 0x24ae;
// 14a9 (VT9 Pro V2) and 4613 (the VT7 on its cable) push the same report 7 (HaloBattery rapoo.py,
// #193 and #235 on a VT7). 14a1 is the VT0 Air MAX's dongle and 46a1 the mouse on its cable (issue #388):
// Rapoo's own web driver (hub.rapoo.cn, driver "VT_nrf54L") reads its report 7 the same way, percent at
// f[8], and pedro3z0/rapoo-software-linux saw it every ~3 s on a 14a1.
// 1414 is the VT9's receiver and 4614 its cable (Rapoo's AHUB manifest "VT9": productId [17940, 5140],
// Dongle_NordicL5, driver VT_nrf54L; issue #513). Wireless-Device-Battery-Monitor captured
// 07 10 03 40 06 40 06 01 64 ... (16-byte report, 100 %) on a 1414 and 07 12 ... 02 64 on the 4614 cable (charging).
// Rapoo's Telink mice (the MT760 family) push a different frame on the same channel, report 0xBB:
//   BB B0 <mode> <cpi> <cpi> <valid> <percent> ...
// Rapoo's AHUB web driver (Telink8273_Mouse, as X-Battery quotes it) only listens for it: byte 5 = 1 means
// byte 6 is the level (2: while charging), 0 that it isn't. MyFinder captured BB B0 01 40 06 01 58 (88 %) from an MT760
// receiver (1870); the MT760PRO NearLink receiver 186a (issue #413) sent BB B0 02 00 00 01 31 01 at 49 %
// (owner: 50 %). The first VT9 PRO 4K's receiver 1205 (issue #466) sends it every few seconds:
// BB B0 51 00 19 01 63 at the owner's 99 %, and nothing at all while the mouse lies still (its first scan was
// empty; OpenMouse measured the same on a 1205). So right after a start, with nothing queued yet, it is heard
// longer and the card waits: after the update to 2.1.2 its owner's card said "not answering". Nothing is
// written to these. Charging isn't known for this frame. Not confirmed on hardware.
// Rapoo's V700DIY keyboards push a third frame on the same channel, report 0xBD, about every 5 s:
//   BD 01 00 6E 64 64 00 <state: 01 battery, 02 charging> <percent> <15 changing bytes>
// The V700DIY-98's receiver 1905 (issue #439): its owner's Set up profile reads byte 8 of this 24-byte
// report and shows the right level (86 %); so does the V700-DIY 87's owner for receiver 1906 (issue #446,
// 69 %). The layout and the charging byte are from
// Wireless-Device-Battery-Monitor (rapoo_v700.rs, captured live on a V700DIY-75, receiver 1907).
// Rapoo's web driver was not reachable here. Nothing is written. The built-in read is not confirmed on hardware.
// 187b (issue #404) isn't in Rapoo's AHUB list, but its collections are those of the listed MT-series Telink
// receivers (1870-1876, 186c: ff00:000e control, ffef update), and AHUB only listens there for BB B0.
// It has no ff00:0002, so it is heard on ff00:000e, and nothing is written to it. Not confirmed.
// 3.0: the rest of Rapoo's VT mice, receivers and cables, from the list in its AHUB web driver (hid.rapoo.cn, all on
// ff00:0002 with report 7; the parse is confirmed on the ids above), and the RT mice, whose bytes are the same.
const ids = (text) => text.trim().split(/\s+/).map((id) => parseInt(id, 16));
const VT_LIST = ids(`
  1b17 1b18 1b19 1b12 1b13 1b0c 1b0d 1b14 1b0e 1b0f 1b15 1b10 1b11 14a2 1b0a 1b09 1b04 1b06 1b07 1b03 1b05 1b02
  1b0b 1b08 1b01 1475 1476 146d 146e 1477 1470 1471 1478 1473 1474 144a 144b 14a5 14a6 14a7 14a8 14aa 14a4 146a
  1468 145d 1462 1464 145b 1460 1459 146c 1466 1453 1410 1420 1415 1444 1422 1423 1412 1411 1421 1451 1452 1416
  1418 1b20 1b21 1b24 4b17 4b18 4b19 4b12 4b13 4b0c 4b0d 4b14 4b0e 4b0f 4b15 4b10 4b11 46a2 4b0a 4b09 4b04 4b06
  4b07 4b03 4b05 4b02 4b0b 4b08 4b01 4675 4676 466d 466e 4677 4670 4671 4678 4673 4674 464a 464b 46a5 46a6 46a7
  46a8 46aa 46a4 466a 4668 465d 4662 4664 465b 4660 4659 466c 4666 4653 4610 4620 4615 4644 4622 4623 4612 4611
  4621 4651 4652 4616 4618 4b20 4b21 4617 46a9`);
// Older VT mice that send BB frames by themselves (krisgfx9 read 185a, 1200, 1233 and 4433): VT9 PRO 1K, VT9 Air,
// VT3 Pro, VT3 Pro Max, VT1 Pro Max. And the MT550-MT770L office mice and more V700DIY / A83 Air keyboards, which
// send on ff00:000e. All only listened to.
const OLD_VT = ids('185a 1200 1215 4415 1244 1233 4433');
const ON_CONTROL = ids('4506 1874 4504 1872 4507 1876 4500 1870 4503 1871 4520 186c 4c00 1c00 1907 1924 4805 4806 4807 4824');
const LISTEN_ONLY = new Set([0x186a, 0x1205, 0x1905, 0x1906, 0x187b, ...OLD_VT, ...ON_CONTROL]);
const PRODUCTS = new Set([0x1413, 0x1414, 0x1417, 0x14a1, 0x14a9, 0x4613, 0x4614, 0x46a1, ...VT_LIST, ...LISTEN_ONLY]);
const UNLOCK = [0x06, 0xa5, 0xa3].concat(new Array(30).fill(0));
const TIMEOUT_MS = 4000;
// The VT3 MAX (1417, issue #285) sends report 7 only every 6-10 s while idle, as
// Wireless-Device-Battery-Monitor measured on one (rapoo.rs, issue #424 there), so it is heard longer.
const SLOW_PUSHERS = new Set([0x1417, 0x1414, 0x186a, 0x1205, 0x1905, 0x1906, 0x187b, ...OLD_VT, ...ON_CONTROL]); // 186a: one frame in three ~10 s scan windows; 1905/1906: ~5 s
const SLOW_TIMEOUT_MS = 10500;
const RARE_PUSHERS = new Set([0x186a, 0x187b, 0x1205, ...OLD_VT, ...ids('4506 1874 4504 1872 4507 1876 4500 1870 4503 1871 4520 186c 4c00 1c00')]);
const REPOKE_MS = 1000;

const STATUS_ON_CONTROL = new Set([0x187b, ...ON_CONTROL]);
const statusChannel = (d) => d.channels.find((c) => c.usagePage === 0xff00 && c.usage === 0x02)
  || (STATUS_ON_CONTROL.has(d.productId) ? d.channels.find((c) => c.usagePage === 0xff00 && c.usage === 0x0e) : undefined);
// A receiver can list ff00:0002 twice, and the mouse may report on either one (HaloBattery, on a 185a), so
// all of them are heard. That may be why the VT9 PRO 4K's receiver (issue #466) stays silent on some PCs.
const statusChannels = (d) => {
  const listed = d.channels.filter((c) => c.usagePage === 0xff00 && c.usage === 0x02);
  return listed.length ? listed : [statusChannel(d)].filter(Boolean);
};
const commandChannel = (d) => d.channels.find((c) => c.usagePage === 0xff00 && c.usage === 0x0e);

function matches(d) {
  return d.vendorId === VENDOR && PRODUCTS.has(d.productId) && !!statusChannel(d);
}

function parseStatus(f) {
  if (f.length >= 7 && f[0] === 0xbb && f[1] === 0xb0) {
    // 2 = charging (BB B0 71 84 03 02 5F from a VT1 Pro Max on its cable); then the level can be 7F, unknown
    if ((f[5] !== 1 && f[5] !== 2) || f[6] < 1 || f[6] > 100) return null;
    return f[5] === 2 ? { capacity: f[6], charging: true } : { capacity: f[6] };
  }
  if (f.length >= 9 && f[0] === 0xbd) return (f[7] === 1 || f[7] === 2) && f[8] >= 1 && f[8] <= 100 ? { capacity: f[8], charging: f[7] === 2 } : null;
  if (f.length < 9 || f[0] !== 0x07) return null;
  if ((f[1] & 0xf0) > 0x20 || (f[1] & 0x0f) > 2) return null; // low nibble: 0 receiver, 1 Bluetooth, 2 cable
  if (f.length === 19 && (f[1] & 0x0f) === 0 && !(f[18] & 0x80)) return null; // the receiver says no mouse is linked
  if (f[8] < 2 || f[8] > 100) return null; // reads 0 or 1 for a moment after plugging in
  return { capacity: f[8], charging: !!(f[7] & 0x02) };
}

// The MT760PRO's NearLink receiver 186a is "MT760 NL" in Rapoo's A HUB Office 1.0.2 (rapoo.cn, 2026-12-07;
// RapooDevice.dll: receiver 186a, cable 4510, ChipType 10 = NearLink 2K). Its Mouse::getElectricity (message
// 0x7DA of the MT760 NL table) writes output report BA F7 F8 on ff00:000e (BA report, F7 = NearLink over the
// receiver, F8 = battery), waits 50 ms and reads input report BA (32 bytes) with HidD_GetInputReport, again
// while the status is 2 (busy):  <1 ok | 2 busy> <state: 1 battery, 2 slow charge, 3 fast charge> <percent>
// Read from the program, not confirmed on hardware (issue #413). If it doesn't answer, the card still waits
// for the BB frame the mouse sends on its own.
const ASK = new Map([[0x186a, [0xba, 0xf7, 0xf8]]]);
const ASK_REPORT = 0xba;
const ASK_SIZES = [32, 33]; // the program's 32; 33 if Windows wants the report id counted on top
const ASK_TRIES = 4;
const SCRIPT = path.join(__dirname, '..', 'get-input-report.ps1');
const SCRIPT_TIMEOUT_MS = 4000;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// Windows puts the report id first; the program's status byte follows it.
function parseAnswer(r) {
  const f = r[0] === ASK_REPORT ? r.slice(1) : r;
  if (f.length < 3 || f[0] !== 1) return null; // 2 = still asking the mouse
  if (f[1] < 1 || f[1] > 3 || f[2] < 1 || f[2] > 100) return null;
  return { capacity: f[2], charging: f[1] >= 2 };
}

let askSize = ASK_SIZES[0];
function getInputReport(channelPath, size) {
  return new Promise((resolve, reject) => {
    execFile('powershell.exe', ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', SCRIPT, channelPath, String(ASK_REPORT), String(size)],
      { windowsHide: true, timeout: SCRIPT_TIMEOUT_MS }, (err, stdout) => {
        if (err) { reject(new Error('mouse is not answering')); return; }
        resolve(Array.from(Buffer.from(stdout.trim(), 'hex')));
      });
  });
}

async function readAnswer(channelPath) {
  try {
    return await getInputReport(channelPath, askSize);
  } catch (e) {
    const other = ASK_SIZES.find((n) => n !== askSize);
    const r = await getInputReport(channelPath, other);
    askSize = other;
    return r;
  }
}

// Each answer is a PowerShell call (1-3 s, up to 8 s when both report sizes time out), so asking gets
// a budget, and the read as a whole a limit below hid-client.js's 20 s.
const ASK_BUDGET_MS = 5000;
const READ_LIMIT_MS = 17000;

async function ask(d, request) {
  const command = commandChannel(d);
  if (!command) return null;
  const out = await session.acquire(command.path);
  await session.write(command.path, out, request); // only the 3 bytes, as the program's hid_write sends them
  const stop = Date.now() + ASK_BUDGET_MS;
  for (let i = 0; i < ASK_TRIES && Date.now() < stop; i += 1) {
    await sleep(50);
    const reading = parseAnswer(await readAnswer(command.path));
    if (reading) return reading;
  }
  return null;
}

async function readBattery(d) {
  const started = Date.now();
  const status = statusChannel(d);
  if (!status) throw new Error('no status channel');
  const heard = [{ path: status.path, dev: await session.acquire(status.path) }];
  for (const c of statusChannels(d)) {
    if (c.path === status.path) continue;
    try { heard.push({ path: c.path, dev: await session.acquire(c.path) }); } catch { /* the first one is enough */ }
  }
  // The mouse also reports on its own, so the newest report waiting is a reading too. A mouse that can be
  // asked is asked first: only the answer carries the charging state, and a pushed BB frame waiting in the
  // queue could be old (issue #413: a wrong level while it charged from the PC, where A HUB said charging).
  const queued = [];
  for (const { path: p, dev } of heard) queued.push(...(await session.readQueued(p, dev)).map(parseStatus).filter(Boolean));
  const request = ASK.get(d.productId);
  if (request && process.platform === 'win32') {
    try { const answer = await ask(d, request); if (answer) return answer; } catch { /* not taken: use the frames */ }
  }
  if (queued.length) return queued[queued.length - 1];
  const command = LISTEN_ONLY.has(d.productId) ? null : commandChannel(d);
  const out = command ? await session.acquire(command.path) : null;
  // Asking costs a PowerShell call per answer; the whole read stays well inside the worker's 20 s limit.
  const deadline = Math.min(Date.now() + (SLOW_PUSHERS.has(d.productId) ? SLOW_TIMEOUT_MS : TIMEOUT_MS), started + READ_LIMIT_MS);
  let nextPoke = 0;
  while (Date.now() < deadline) {
    if (out && Date.now() >= nextPoke) {
      await session.write(command.path, out, UNLOCK);
      nextPoke = Date.now() + REPOKE_MS;
    }
    for (const { path: p, dev } of heard) {
      const reading = parseStatus(await session.read(p, dev, Math.round(100 / heard.length)));
      if (reading) return reading;
    }
  }
  // The MT760PRO (186a) sends its level only now and then (issue #413: one frame while it was switched off
  // and on during a scan, nothing for minutes on the card). Rapoo's web driver only listens; A HUB Office's
  // BA F7 F8 above is asked first. Until something comes, the card waits instead of failing.
  if (RARE_PUSHERS.has(d.productId)) throw new Error('waiting for the mouse to send its level');
  throw new Error('mouse is not answering');
}

module.exports = { id: 'rapoo', matches, readBattery, parseStatus, parseAnswer, ASK, UNLOCK };

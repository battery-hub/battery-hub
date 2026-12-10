// SONY INZONE H9 / H7 over the dongle's serial port, from readings taken on an INZONE H9:
// 0x32 (50) on battery at half charge, 0x64 (100) on battery at full, and 0xC8 (200) while
// it charged, with the charger byte reading 0x01.
const test = require('node:test');
const assert = require('node:assert');
const Module = require('node:module');

// The reply the dongle gave at 50% on battery.
const REPLY = '04ff0b0096c314041001000032b4';
const bytes = (hex) => Array.from(Buffer.from(hex, 'hex'));

// The driver spawns powershell for each read; the tests replace that with a scripted answer.
let childStdout = '';
let childError = null;
const load = Module._load;
Module._load = function (request, ...rest) {
  if (request === 'node-hid') return {};
  if (request === 'child_process') {
    return {
      execFile: (cmd, args, options, callback) => setImmediate(() => callback(childError, childStdout, '')),
    };
  }
  return load.call(this, request, ...rest);
};
const driver = require('../src/main/hid/drivers/inzone-serial');
const { detectDriver } = require('../src/main/hid/drivers');
Module._load = load;

const H9 = { id: 's', vendorId: 0x054c, productId: 0x0e53, channels: [] };

async function withAnswer({ stdout = '', error = null }, fn) {
  const before = { childStdout, childError };
  childStdout = stdout;
  childError = error;
  try {
    await fn();
  } finally {
    childStdout = before.childStdout;
    childError = before.childError;
  }
}

test('inzone-serial: the battery request for TID 1 matches the protocol notes', () => {
  assert.deepEqual(driver.request(), [0x01, 0x00, 0xfc, 0x08, 0x96, 0xc3, 0x41, 0x04, 0x01, 0x01, 0x00, 0xa0]);
});

test('inzone-serial: the captured reply reads status 0 and level 50', () => {
  assert.deepEqual(driver.parseFrame(bytes(REPLY)), { status: 0x00, level: 0x32 });
});

test('inzone-serial: the reply is found even after a notification fragment', () => {
  const packet = bytes(REPLY);
  assert.deepEqual(driver.parseFrame([0x04, 0xff, 0x09, ...packet]), { status: 0x00, level: 0x32 });
});

test('inzone-serial: a bad checksum is not mistaken for a battery reply', () => {
  const packet = bytes(REPLY);
  packet[13] = (packet[13] + 1) & 0xff;
  assert.equal(driver.parseFrame(packet), null);
});

test('inzone-serial: the level is 0-100 on battery and carries a +100 offset while charging', () => {
  assert.deepEqual(driver.toReading({ status: 0x00, level: 0x32 }), { capacity: 50, charging: false });
  assert.deepEqual(driver.toReading({ status: 0x00, level: 0x64 }), { capacity: 100, charging: false });
  assert.deepEqual(driver.toReading({ status: 0x00, level: 0x00 }), { capacity: 0, charging: false });
  assert.deepEqual(driver.toReading({ status: 0x01, level: 0xc8 }), { capacity: 100, charging: true });
  assert.deepEqual(driver.toReading({ status: 0x01, level: 0x96 }), { capacity: 50, charging: true });
});

test('inzone-serial: 0xFF means the headset is off, and anything beyond the two ranges is no reading', () => {
  assert.deepEqual(driver.toReading({ status: 0x00, level: 0xff }), { off: true });
  assert.equal(driver.toReading({ status: 0x00, level: 0xc9 }), null);
});

test('inzone-serial: matches only the H9 / H7 dongle', () => {
  assert.equal(driver.matches(H9), true);
  assert.equal(driver.matches({ ...H9, productId: 0x0ec2 }), false, 'INZONE Buds');
  assert.equal(driver.matches({ ...H9, productId: 0x0ce6 }), false, 'DualSense');
  assert.equal(driver.matches({ ...H9, vendorId: 0x046d }), false, 'Logitech');
});

test('inzone-serial: the driver list keeps the Sony products apart', () => {
  assert.equal(detectDriver(H9).id, 'inzone-serial');
  assert.equal(detectDriver({ vendorId: 0x054c, productId: 0x0ec2, channels: [{ path: 'p', usagePage: 0xff04, usage: 0x0001 }] }).id, 'inzone');
  assert.equal(detectDriver({ vendorId: 0x054c, productId: 0x0ce6, channels: [{ path: 'd', usagePage: 0x0001, usage: 0x0005 }] }).id, 'playstation');
});

test('inzone-serial: reads the level from the helper', async () => {
  await withAnswer({ stdout: REPLY + '\r\n' }, async () => {
    assert.deepEqual(await driver.readBattery(H9), { capacity: 50, charging: false, voltageMv: null });
  });
});

test('inzone-serial: a charging reply is marked as charging', async () => {
  const charging = '04ff0b0096c3140410010001c84b';
  await withAnswer({ stdout: charging }, async () => {
    const reading = await driver.readBattery(H9);
    assert.equal(reading.capacity, 100);
    assert.strictEqual(reading.charging, true);
  });
});

test('inzone-serial: no answer twice means the headset is off', async () => {
  await withAnswer({ stdout: '' }, async () => {
    await assert.rejects(driver.readBattery(H9), /^Error: headset is off$/);
  });
});

test('inzone-serial: the helper\u2019s exit codes become the poller\u2019s usual messages', async () => {
  await withAnswer({ error: { code: 4 } }, async () => {
    await assert.rejects(driver.readBattery(H9), /^Error: INZONE dongle is not connected$/);
  });
  await withAnswer({ error: { code: 5 } }, async () => {
    await assert.rejects(driver.readBattery(H9), /^Error: serial port is busy - close INZONE Hub$/);
  });
  await withAnswer({ error: new Error('boom') }, async () => {
    await assert.rejects(driver.readBattery(H9), /^Error: headset is not answering$/);
  });
});

// The dongle calls itself "INZONE H9 / INZONE H7", which has none of the words the icon rules
// look for, so the icon comes from the driver id, as it does for MCHOSE and Audeze.
test('inzone-serial: the headset gets the headset icon', () => {
  const fs = require('node:fs');
  const path = require('node:path');
  const vm = require('node:vm');
  const context = {};
  vm.runInNewContext(fs.readFileSync(path.join(__dirname, '..', 'src', 'renderer', 'icons.js'), 'utf8'), context);
  assert.equal(vm.runInContext("iconFor('INZONE H9 / INZONE H7', 'inzone-serial')", context), 'headset');
  assert.equal(vm.runInContext("iconFor('INZONE H9 / INZONE H7', null)", context), 'plug');
});

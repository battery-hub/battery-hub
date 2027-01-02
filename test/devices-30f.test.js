// New devices for 3.0: what an independent review found, one test for each fix.
const assert = require('node:assert');
const { test } = require('node:test');
const Module = require('node:module');

class FakeDevice {
  constructor(answer) { this.answer = answer; this.queue = []; this.sent = []; }
  async read() { if (!this.queue.length) await new Promise((r) => setTimeout(r, 5)); return Buffer.from(this.queue.shift() || []); }
  async write(bytes) { this.sent.push(Array.from(bytes)); this.queue.push(...(this.answer(Array.from(bytes), this.sent.length) || [])); return bytes.length; }
  async close() {}
}
const devices = new Map();
const scripts = []; // what PowerShell was asked to run
let scriptOutput = () => '';
const load = Module._load;
Module._load = function (request, ...rest) {
  if (request === 'node-hid') return { HIDAsync: { open: async (path) => devices.get(path) } };
  if (request === 'child_process' || request === 'node:child_process') {
    return { ...load.call(this, request, ...rest), execFile: (file, args, options, done) => { scripts.push(args); done(null, scriptOutput(args)); } };
  }
  return load.call(this, request, ...rest);
};
const { detectDriver } = require('../src/main/hid/drivers');
const table = require('../src/main/hid/drivers/table');
const { familyOf, cableMembers, belongsToCard } = require('../src/main/hid/cable');
Module._load = load;

const frame = (bytes, length = 64) => bytes.concat(new Array(length - bytes.length).fill(0));
let paths = 0;
function setup(vendorId, productId, usagePage, usage, answer) {
  const path = `30f-${paths++}`;
  devices.set(path, new FakeDevice(answer));
  const device = { id: `${vendorId}:${productId}:f${paths}`, vendorId, productId, product: '', channels: [{ path, usagePage, usage, interface: 1 }] };
  return { read: () => detectDriver(device).readBattery(device), sent: devices.get(path).sent };
}

test('BEITONG 5146 answers one question in five: it is asked again inside the same read', async () => {
  const d = setup(0x20bc, 0x5146, 0xff, 3, (q, count) => (count % 5 ? [] : [frame([2, 0x15, 84, 0, 1])]));
  assert.deepEqual(await d.read(), { capacity: 84, charging: true });
  assert.equal(d.sent.length, 5);
});

test('VANGUARD AIR 99 on its cable: an error for session 0 leads to session 1', async () => {
  const d = setup(0x1b1c, 0x2b21, 0xff42, 1, (q) => [frame(q[3] === 0 ? [0, 0, 0, 2, 3, 0, 0] : q[5] === 0x0f ? [0, 0, 1, 2, 0, 0x20, 0x03] : [0, 0, 1, 2, 0, 1, 0])]);
  assert.deepEqual(await d.read(), { capacity: 80, charging: true });
});

test('HECATE G5M PRO charging without a level is waiting, not away; INZONE Mouse-A off by its link', async () => {
  const bc = frame([0xa1, 2]); bc.splice(26, 8, 2, 0x25, 1, 0xbc, 2, 0x26, 1, 1);
  await assert.rejects(setup(0x35bb, 0xd3f9, 0xffa0, 2, () => [bc]).read(), /waiting/);
  const inzone = (link) => (q) => [frame([0xa0, q[2], 0, 1, q[2] === 3 ? link : 2])];
  await assert.rejects(setup(0x054c, 0x0faf, 0xff90, 0xff00, inzone(0xdd)).read(), /is off/);
  assert.equal((await setup(0x054c, 0x0faf, 0xff90, 0xff00, inzone(0xcc)).read()).capacity, 65);
});

test('Lofree Hyzen: the conversation is ended for a keyboard that is off too', async () => {
  const d = setup(0x388d, 0x0025, 0xff1c, 0x92, (q) => [frame([4, 0, 0, q[3]], 32)]);
  await assert.rejects(d.read(), /is off/);
  assert.deepEqual(d.sent.map((q) => q[3]), [1, 0xaa, 2]);
});

test('SONiX receivers with 64-byte reports get the one long packet', async () => {
  const answer = (q) => { if (q[3] !== 0x30) return []; const f = frame([0x55, 0x10, 0x30]); f[25] = 71; return [f]; };
  for (const pid of [0xfefa, 0xfefe]) assert.deepEqual(await setup(0x0c45, pid, 0xff68, 0x61, answer).read(), { capacity: 71, charging: false });
});

test('other Lenovo devices on FF1C keep the general questions', async () => {
  const d = setup(0x17ef, 0x6000, 0xff1c, 0x92, () => []);
  await assert.rejects(d.read());
  assert.ok(d.sent.length && d.sent.every((q) => q[1] !== 0x32 && q[1] !== 0x52), JSON.stringify(d.sent.map((q) => q[1])));
});

test('Stealth 600 Gen 3 switched off stays "off"; the AW920H is asked with SetOutputReport', async () => {
  const headset = (vendorId, productId) => {
    const device = { id: 'x', vendorId, productId, product: '', channels: [{ path: 'p', usagePage: 0xff13, usage: 1, interface: 5 }] };
    return detectDriver(device).readBattery(device);
  };
  await assert.rejects(headset(0x10f5, 0x224c), /headset is off/);
  scripts.length = 0;
  scriptOutput = () => '07c00a09000 15f00001c105f0206'.replace(' ', '');
  assert.deepEqual(await headset(0x413c, 0xa515), { capacity: 95, charging: false });
  assert.ok(scripts[0].some((a) => /report-dialog/.test(a)) && scripts[0].some((a) => /^06c00a:s:/.test(a)));
});

test('cables many models share, and VGN mice and keyboards, are kept apart', () => {
  const device = (vendorId, productId) => ({ id: `${vendorId}:${productId}:`, vendorId, productId, product: '' });
  const keyboard = { id: `${0x391d}:${0x2a05}:`, driverId: 'gearhub' };
  assert.deepEqual(cableMembers(keyboard, [keyboard], [{ device: device(0x391d, 0x1028), driverId: 'gearhub' }]), []);
  const mouse = { id: `${0x391d}:${0x1a04}:`, driverId: 'gearhub' };
  assert.equal(cableMembers(mouse, [mouse], [{ device: device(0x391d, 0x1028), driverId: 'gearhub' }]).length, 1);
  const aula = { id: `${0x0c45}:${0xfefc}:`, driverId: 'tabled' };
  assert.equal(belongsToCard(device(0x0c45, 0x8009), 'tabled', [aula]), false, 'another wired keyboard can still be added');
  assert.equal(familyOf(device(0x258a, 0x019d), 'tabled').manyModels, true);
});

test('GamePower ULTIMA (#613): asked on its only vendor channel, as its own software does', () => {
  const channels = [{ usagePage: 0x000c, usage: 1, path: 'a' }, { usagePage: 0xff02, usage: 2, path: 'b' }]; // the owner's scan
  const device = { id: 'x', vendorId: 0x0600, productId: 0x036c, product: 'ULTIMA 2.4G', channels };
  assert.equal(detectDriver(device).id, 'tabled');
  const [step] = table.find(device).steps;
  assert.deepEqual(step.request.slice(0, 4), [0x55, 0x65, 0x01, 0x00]);
  assert.equal(step.request.length, 64);
  assert.deepEqual(step.parse([0x55, 0x65, 80, 2]), { capacity: 80, charging: false });
  assert.deepEqual(step.parse([0x55, 0x65, 80, 3]), { capacity: 80, charging: true });
  assert.ok(step.parse([0x55, 0x65, 0, 0x1a])); // no level yet: the same "off" as the headset gone
  assert.equal(step.parse([0x55, 0x65, 0, 0x1a]), step.parse([0x55, 0x0a, 0, 0]));
  assert.equal(step.parse([0x55, 0x6f, 1, 0]), null); // its other answers aren't a level
});

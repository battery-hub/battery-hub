const test = require('node:test');
const assert = require('node:assert');
const Module = require('node:module');

const load = Module._load;
Module._load = function (request, ...rest) {
  if (request === 'node-hid') return {};
  return load.call(this, request, ...rest);
};
const { groupDevices, parseContainers, instanceOfPath } = require('../src/main/hid/catalog');
const { identityOf, planSerialMoves } = require('../src/main/identity');
Module._load = load;

const GUID = '#{4d1e55b2-f16f-11cf-88cb-001111000030}';
const path = (mi, col, instance) => `\\\\?\\hid#vid_3554&pid_f58a&mi_${mi}&col${col}#${instance}${GUID}`;
const collection = (p, usagePage, serialNumber = '') =>
  ({ vendorId: 0x3554, productId: 0xf58a, product: 'Wireless Mouse', serialNumber, path: p, usagePage, usage: 1, interface: 0 });

const REG = [
  '',
  'HKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Enum\\HID\\VID_3554&PID_F58A&MI_00\\8&1111aaaa&0&0000',
  '    ContainerID    REG_SZ    {aaaaaaaa-0000-11ef-90b2-e848b8c82000}',
  '',
  'HKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Enum\\HID\\VID_3554&PID_F58A&MI_02&Col01\\8&2222aaaa&0&0000',
  '    ContainerID    REG_SZ    {aaaaaaaa-0000-11ef-90b2-e848b8c82000}',
  '',
  'HKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Enum\\HID\\VID_3554&PID_F58A&MI_00\\8&3333bbbb&0&0000',
  '    ContainerID    REG_SZ    {bbbbbbbb-0000-11ef-90b2-e848b8c82000}',
  '',
  'HKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Enum\\HID\\VID_3554&PID_F58A&MI_02&Col01\\8&4444bbbb&0&0000',
  '    ContainerID    REG_SZ    {bbbbbbbb-0000-11ef-90b2-e848b8c82000}',
  '',
].join('\r\n');

test('a HID path maps to its registry instance id', () => {
  assert.equal(instanceOfPath(path('02', '01', '8&2222aaaa&0&0000')), 'HID\\VID_3554&PID_F58A&MI_02&COL01\\8&2222AAAA&0&0000');
  assert.equal(instanceOfPath('/dev/hidraw0'), null);
});

test('two identical dongles without a serial become two devices, each with all its collections', () => {
  const byInstance = parseContainers(REG);
  const containerOf = (p) => byInstance.get(instanceOfPath(p)) || null;
  const raw = [
    collection(path('00', '01', '8&1111aaaa&0&0000').replace('&col01', ''), 0x01),
    collection(path('02', '01', '8&2222aaaa&0&0000'), 0xff00),
    collection(path('00', '01', '8&3333bbbb&0&0000').replace('&col01', ''), 0x01),
    collection(path('02', '01', '8&4444bbbb&0&0000'), 0xff00),
  ];
  const devices = groupDevices(raw, containerOf);
  assert.equal(devices.length, 2);
  assert.deepEqual(devices.map((d) => d.id), [`${0x3554}:${0xf58a}:~aaaaaaaa0000`, `${0x3554}:${0xf58a}:~bbbbbbbb0000`]);
  for (const d of devices) assert.deepEqual(d.channels.map((c) => c.usagePage), [0x01, 0xff00]);
  // the container part is no Bluetooth address
  for (const d of devices) assert.equal(identityOf(d), null);
  assert.equal(identityOf({ id: devices[0].id }), null);
});

test('a serial still decides, and without a container id the old id stays', () => {
  const withSerial = groupDevices([collection('x', 0x01, 'ABC'), collection('y', 0xff00, 'ABC')], () => 'aaaaaaaa-0000');
  assert.deepEqual(withSerial.map((d) => d.id), [`${0x3554}:${0xf58a}:ABC`]);
  const unknown = groupDevices([collection('x', 0x01), collection('y', 0xff00)], () => null);
  assert.deepEqual(unknown.map((d) => d.id), [`${0x3554}:${0xf58a}:`]);
});

test('a card saved under the old serial-less id moves to the one connected device of that model', () => {
  const old = `${0x3554}:${0xf58a}:`;
  const live = groupDevices([collection(path('02', '01', '8&2222aaaa&0&0000'), 0xff00)], () => 'aaaaaaaa-0000-11ef');
  const moves = planSerialMoves({ [old]: { id: old } }, live);
  assert.deepEqual(moves.map((m) => [m.from.id, m.to.id]), [[old, live[0].id]]);
});

test('a collection that lost its serial (#536) keeps the serialless id and still joins its device', () => {
  const raw = [collection('a', 0x01, 'SER1'), collection('b', 0xff00, 'SER1'), collection('c', 0x01)];
  const devices = groupDevices(raw, () => 'aaaaaaaa-0000');
  assert.deepEqual(devices.map((d) => d.id), [`${0x3554}:${0xf58a}:SER1`, `${0x3554}:${0xf58a}:`]);
  assert.deepEqual(devices[0].channels.map((c) => c.path), ['a', 'b']);
});

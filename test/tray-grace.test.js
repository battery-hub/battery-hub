const test = require('node:test');
const assert = require('node:assert');
const Module = require('module');

// A device that just went offline keeps its per-device icon for a while, drawn as "not connected",
// so switching dongle to cable doesn't make the icon vanish and come back.
const made = [];
const files = [];
class FakeTray {
  constructor() { this.tip = ''; this.alive = true; made.push(this); }
  on() {}
  setImage() {}
  setToolTip(text) { this.tip = text; }
  setContextMenu() {}
  getBounds() { return {}; }
  destroy() { this.alive = false; }
}
const load = Module._load;
Module._load = function (request, ...rest) {
  if (request === 'electron') return { Tray: FakeTray, Menu: { buildFromTemplate: (t) => t }, nativeImage: { createFromPath: (p) => { files.push(p); return {}; } } };
  if (request === './lang') return { tr: (text) => text };
  return load.call(this, request, ...rest);
};
const tray = require('../src/main/tray');
Module._load = load;
tray.start();
tray.setMode('perDevice');
tray.setGraceMs(80);

const tips = () => made.filter((t) => t.alive).map((t) => t.tip);
const kb = (over) => ({ name: 'Azoth', capacity: 71, charging: false, offline: false, product: 'ROG AZOTH 96 HE', deviceType: 'keyboard', ...over });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

test('an icon that goes offline stays as "Not connected" for the grace time, then goes', async () => {
  tray.updateDevice('kb', kb());
  assert.deepEqual(tips(), ['Azoth: 71%']);
  tray.updateDevice('kb', kb({ offline: true }));
  assert.deepEqual(tips(), ['Azoth: Disconnected · last 71%']);
  assert.ok(files.some((f) => /tray-keyboard-70\.png$/.test(f)), 'the picture it had, greyed out');
  await wait(150);
  assert.ok(!tips().some((t) => t.startsWith('Azoth')), 'after the grace time it is offline like any other device');
});

test('back within the grace time: the same icon shows the level again', async () => {
  tray.updateDevice('kb', kb());
  tray.updateDevice('kb', kb({ offline: true }));
  tray.updateDevice('kb', kb({ capacity: 70, charging: true }));
  assert.deepEqual(tips(), ['Azoth: Charging, 70%']);
  await wait(150);
  assert.deepEqual(tips(), ['Azoth: Charging, 70%'], 'the old timer does not take it away');
});

test('a device that was already offline gets no grace time', () => {
  tray.updateDevice('old', kb({ name: 'Old', offline: true, capacity: 50 }));
  assert.ok(!tips().some((t) => t.startsWith('Old')));
});

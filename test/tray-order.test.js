const test = require('node:test');
const assert = require('node:assert');
const Module = require('module');

// Per-device tray icons: no icon for a device that isn't connected, and the icons follow the cards'
// order. Windows puts each new icon to the left of the others, so what shows left to right is the
// live icons from newest to oldest.
const made = [];
let created = 0;
class FakeTray {
  constructor() { this.tip = ''; this.alive = true; made.push(this); created += 1; }
  on() {}
  setImage() {}
  setToolTip(text) { this.tip = text; }
  setContextMenu(menu) { this.menu = menu; }
  getBounds() { return {}; }
  destroy() { this.alive = false; }
}
const load = Module._load;
Module._load = function (request, ...rest) {
  if (request === 'electron') return { Tray: FakeTray, Menu: { buildFromTemplate: (t) => t }, nativeImage: { createFromPath: () => ({}) } };
  if (request === './lang') return { tr: (text) => text };
  return load.call(this, request, ...rest);
};
const tray = require('../src/main/tray');
tray.setGraceMs(0); // these tests look at the icons without the grace time
Module._load = load;
tray.start();

const leftToRight = () => made.filter((t) => t.alive).reverse().map((t) => t.tip);
const dev = (name, capacity, extra = {}) => ({ name, capacity, charging: false, offline: false, ...extra });

test('per-device icons follow the urgent order: lowest battery first, then charging', () => {
  tray.setMode('perDevice');
  tray.updateDevice('mouse', dev('Mouse', 80, { order: 0 }));
  tray.updateDevice('headset', dev('Headset', 30, { order: 1 }));
  tray.updateDevice('pad', dev('Pad', 50, { charging: true, order: 2 }));
  assert.deepEqual(leftToRight(), ['Headset: 30%', 'Mouse: 80%', 'Pad: Charging, 50%']);
});

test('the order follows a change of levels without making new icons', () => {
  const before = created;
  tray.updateDevice('mouse', dev('Mouse', 20, { order: 0 }));
  assert.deepEqual(leftToRight(), ['Mouse: 20%', 'Headset: 30%', 'Pad: Charging, 50%']);
  assert.equal(created, before, 'icons are repainted, not made again');
});

test('a device that is not connected has no icon, and gets one back when it returns', () => {
  tray.updateDevice('headset', dev('Headset', 30, { offline: true, order: 1 }));
  assert.deepEqual(leftToRight(), ['Mouse: 20%', 'Pad: Charging, 50%']);
  tray.updateDevice('headset', dev('Headset', 29, { order: 1 }));
  assert.deepEqual(leftToRight(), ['Mouse: 20%', 'Headset: 29%', 'Pad: Charging, 50%']);
});

test('the user\'s own order, and a drag on the dashboard', () => {
  tray.setSortMode('manual');
  assert.deepEqual(leftToRight(), ['Mouse: 20%', 'Headset: 29%', 'Pad: Charging, 50%']);
  tray.setOrders({ pad: { order: 0 }, mouse: { order: 1 }, headset: { order: 2 } });
  assert.deepEqual(leftToRight(), ['Pad: Charging, 50%', 'Mouse: 20%', 'Headset: 29%']);
  assert.deepEqual(tray.list().map((d) => d.name), ['Pad', 'Mouse', 'Headset'], 'the flyout gets the same order');
});

test('with nothing connected, one Battery Hub icon stays to open the app from', () => {
  for (const id of ['mouse', 'headset', 'pad']) tray.updateDevice(id, dev(id, 40, { offline: true }));
  assert.deepEqual(leftToRight(), ['Battery Hub']);
  tray.updateDevice('mouse', dev('Mouse', 40));
  assert.deepEqual(leftToRight(), ['Mouse: 40%']);
});

test('turned off, the tray draws nothing until it is turned on again', () => {
  tray.hideAll();
  assert.deepEqual(leftToRight(), []);
  tray.setShowType(false);
  tray.setSortMode('urgent');
  tray.updateDevice('mouse', dev('Mouse', 39)); // a late reading doesn't bring the icons back
  tray.setMode('list');
  tray.setMode('perDevice');
  assert.deepEqual(leftToRight(), []);
  tray.start();
  assert.deepEqual(leftToRight(), ['Mouse: 39%'], 'on again: the icons show at once');
});

test('list mode lists the connected devices in the cards\' order', () => {
  tray.setMode('list');
  tray.updateDevice('mouse', dev('Mouse', 60));
  tray.updateDevice('headset', dev('Headset', 10));
  tray.updateDevice('pad', dev('Pad', 50, { offline: true }));
  const tip = made.filter((t) => t.alive).pop().tip;
  assert.equal(tip, ['Battery Hub', 'Headset: 10%', 'Mouse: 60%'].join('\n'));
});

const test = require('node:test');
const assert = require('node:assert');
const { toItems, hold } = require('../src/main/taskbar-items');

const dev = (id, extra) => ({ id, name: id, product: id, capacity: 50, charging: false, offline: false, ...extra });
const opts = { threshold: 20, tr: (t) => t };

test('only connected devices with a level are listed, in the order given', () => {
  const items = toItems([dev('b'), dev('off', { offline: true }), dev('new', { capacity: null }), dev('a')], opts);
  assert.deepEqual(items.map((i) => i.id), ['b', 'a']);
});

test('low is at or under the threshold, never while charging', () => {
  const items = toItems([dev('a', { capacity: 20 }), dev('b', { capacity: 5, charging: true }), dev('c', { capacity: 21 })], opts);
  assert.deepEqual(items.map((i) => i.low), [true, false, false]);
  assert.equal(items[1].title, 'b: Charging, 5%');
});

test('the icon follows the chosen icon, then the name', () => {
  const kind = (extra) => toItems([dev('x', extra)], opts)[0].kind;
  assert.equal(kind({ product: 'USB Receiver', name: 'Infiniarc mouse' }), 'mouse');
  assert.equal(kind({ product: 'PRO X 2 LIGHTSPEED', driverId: 'tabled' }), 'headset');
  assert.equal(kind({ product: 'USB Receiver', customIcon: 'keyboard' }), 'keyboard');
  assert.equal(kind({ product: 'USB Receiver', customIcon: 'camera' }), 'battery');
});

test('a device that drops offline is held for a while, then goes', () => {
  const both = hold([], [dev('a'), dev('b')], opts, 1000);
  assert.deepEqual(both.map((i) => i.id), ['a', 'b']);
  const dropped = hold(both, [dev('a', { offline: true }), dev('b')], opts, 31000);
  assert.deepEqual(dropped.map((i) => i.id), ['a', 'b']);
  const later = hold(dropped, [dev('a', { offline: true }), dev('b')], opts, 92000);
  assert.deepEqual(later.map((i) => i.id), ['b']);
});

test('a removed or hidden device goes at once', () => {
  const both = hold([], [dev('a'), dev('b')], opts, 1000);
  assert.deepEqual(hold(both, [dev('b')], opts, 2000).map((i) => i.id), ['b']);
});

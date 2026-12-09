// The taskbar strip is laid over the taskbar's own rectangle: the part of a display's bounds the
// work area does not cover. These tests pin that geometry for every taskbar edge, for the
// auto-hide case (no strip at all), and for a display that is not the primary one.
const test = require('node:test');
const assert = require('node:assert');
const { taskbarRect } = require('../src/main/taskbar');

const display = (bounds, workArea) => ({ bounds, workArea });

test('a bottom taskbar is the strip under the work area', () => {
  const r = taskbarRect(display(
    { x: 0, y: 0, width: 1920, height: 1080 },
    { x: 0, y: 0, width: 1920, height: 1032 },
  ));
  assert.equal(r.edge, 'bottom');
  assert.equal(r.x, 0);
  assert.equal(r.y, 1032);
  assert.equal(r.width, 1920);
  assert.equal(r.thick, 48);
});

test('a top taskbar is the strip above the work area', () => {
  const r = taskbarRect(display(
    { x: 0, y: 0, width: 1920, height: 1080 },
    { x: 0, y: 40, width: 1920, height: 1040 },
  ));
  assert.equal(r.edge, 'top');
  assert.equal(r.x, 0);
  assert.equal(r.y, 0);
  assert.equal(r.thick, 40);
});

test('a left taskbar is the strip beside the work area', () => {
  const r = taskbarRect(display(
    { x: 0, y: 0, width: 1920, height: 1080 },
    { x: 54, y: 0, width: 1866, height: 1080 },
  ));
  assert.equal(r.edge, 'left');
  assert.equal(r.x, 0);
  assert.equal(r.y, 0);
  assert.equal(r.thick, 54);
  assert.equal(r.height, 1080);
});

test('a right taskbar is the strip beside the work area, on multi-monitor offsets too', () => {
  const r = taskbarRect(display(
    { x: 1920, y: -200, width: 2560, height: 1440 },
    { x: 1920, y: -200, width: 2512, height: 1440 },
  ));
  assert.equal(r.edge, 'right');
  assert.equal(r.x, 1920 + 2512);
  assert.equal(r.thick, 48);
});

test('the thickest edge wins when more than one has a strip', () => {
  // Left 80, top 48, bottom 48, right 0 — the left edge is the taskbar.
  const r = taskbarRect(display(
    { x: 0, y: 0, width: 1920, height: 1080 },
    { x: 80, y: 48, width: 1840, height: 984 },
  ));
  assert.equal(r.edge, 'left');
  assert.equal(r.thick, 80);
});

test('a hidden (auto-hide) or absent taskbar leaves no strip', () => {
  const r = taskbarRect(display(
    { x: 0, y: 0, width: 1920, height: 1080 },
    { x: 0, y: 0, width: 1920, height: 1080 },
  ));
  assert.equal(r, null);
});
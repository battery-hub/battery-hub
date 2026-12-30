const test = require('node:test');
const assert = require('node:assert');
const Module = require('module');

// A pinned tray icon stays pinned: Windows 11 remembers "show on the taskbar" per icon, and knows a
// GUID icon by its GUID. The icons have fixed GUIDs by number, both modes use the first ones, and an
// icon that isn't needed is removed and comes back with the same GUID.
Object.defineProperty(process, 'platform', { value: 'win32' });

const made = [];
let serial = 0;
const ghosts = new Set();   // GUIDs still held by an icon from a run that didn't close
const placeOf = new Map();  // GUID -> x on the taskbar, for an icon the user moved (pinned)
class FakeTray {
  constructor(img, guid) {
    this.guid = guid; this.alive = true; this.tip = '';
    this.ghosted = ghosts.delete(guid);
    serial += 1; this.serial = serial;
    made.push(this);
  }
  on() {}
  setImage() {}
  setToolTip(text) { this.tip = text; }
  setContextMenu(menu) { this.menu = menu; }
  // Windows puts a new icon left of the others.
  getBounds() {
    if (this.ghosted) return { x: 0, y: 0, width: 0, height: 0 };
    return { x: placeOf.has(this.guid) ? placeOf.get(this.guid) : 1000 - 20 * this.serial, y: 0, width: 16, height: 16 };
  }
  destroy() { this.alive = false; }
}
let words = { 'Open Battery Hub': 'Open Battery Hub', 'Quit Battery Hub': 'Quit Battery Hub' };
const load = Module._load;
Module._load = function (request, ...rest) {
  if (request === 'electron') return { Tray: FakeTray, Menu: { buildFromTemplate: (t) => t }, nativeImage: { createFromPath: () => ({}) } };
  if (request === './lang') return { tr: (text) => words[text] || text };
  return load.call(this, request, ...rest);
};
delete require.cache[require.resolve('../src/main/tray')];
const tray = require('../src/main/tray');
tray.setGraceMs(0); // these tests look at the icons without the grace time
Module._load = load;

const G = [0, 1, 2, 3].map((n) => tray.guidFor(n));
const live = () => made.filter((t) => t.alive);
const liveGuids = () => live().map((t) => t.guid).sort();
const dev = (name, capacity, extra = {}) => ({ name, capacity, charging: false, offline: false, ...extra });
const byTip = (tip) => live().find((t) => t.tip === tip);

test('an icon\'s GUID is fixed by its number and the program\'s path', () => {
  assert.match(G[0], /^[0-9a-f]{8}-[0-9a-f]{4}-5[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
  assert.equal(tray.guidFor(0), G[0], 'the same on every start');
  assert.equal(new Set(G).size, 4, 'one per icon');
  assert.notEqual(tray.guidFor(0, 'D:\\Elsewhere\\Battery Hub.exe'), tray.guidFor(0, 'C:\\Apps\\Battery Hub.exe'),
    'another path gets other GUIDs (Windows refuses a GUID from a second path of an unsigned program)');
  assert.equal(tray.guidFor(0, 'C:\\APPS\\Battery Hub.exe'), tray.guidFor(0, 'c:\\apps\\battery hub.exe'));
});

test('on at start, one icon (the first) even with no device', () => {
  tray.setMode('perDevice');
  tray.start();
  assert.deepEqual(liveGuids(), [G[0]]);
  assert.equal(live()[0].tip, 'Battery Hub');
});

test('switching views keeps the same icons: the list view is the first icon', () => {
  tray.updateDevice('mouse', dev('Mouse', 80, { order: 0 }));
  tray.updateDevice('headset', dev('Headset', 30, { order: 1 }));
  tray.updateDevice('pad', dev('Pad', 50, { order: 2 }));
  assert.deepEqual(liveGuids(), [G[0], G[1], G[2]].sort());
  for (let i = 0; i < 3; i++) {
    tray.setMode('list');
    assert.deepEqual(liveGuids(), [G[0]]);
    assert.equal(live()[0].tip, ['Battery Hub', 'Headset: 30%', 'Pad: 50%', 'Mouse: 80%'].join('\n'));
    tray.setMode('perDevice');
    assert.deepEqual(liveGuids(), [G[0], G[1], G[2]].sort());
  }
  assert.ok(made.every((t) => G.slice(0, 3).includes(t.guid)), 'no icon with another GUID was ever made');
});

test('fewer devices hide the last icons; they come back with their GUIDs', () => {
  tray.updateDevice('pad', dev('Pad', 50, { offline: true, order: 2 }));
  tray.updateDevice('headset', dev('Headset', 30, { offline: true, order: 1 }));
  assert.deepEqual(liveGuids(), [G[0]]);
  tray.updateDevice('pad', dev('Pad', 50, { order: 2 }));
  tray.updateDevice('headset', dev('Headset', 30, { order: 1 }));
  assert.deepEqual(liveGuids(), [G[0], G[1], G[2]].sort());
});

test('turned off and on, the same icons come back; nothing shows while off', () => {
  tray.hideAll();
  assert.deepEqual(live(), []);
  tray.updateDevice('mouse', dev('Mouse', 79, { order: 0 }));
  assert.deepEqual(live(), []);
  tray.start();
  assert.deepEqual(liveGuids(), [G[0], G[1], G[2]].sort());
});

test('the cards go to the icons by their place on the taskbar: a pinned icon keeps its place', () => {
  // The user pinned icon 0 at the right end; icons 1 and 2 sit left of it, 2 leftmost.
  placeOf.set(G[0], 900); placeOf.set(G[1], 500); placeOf.set(G[2], 400);
  tray.setMode('list'); tray.setMode('perDevice'); // repaint all
  assert.equal(byTip('Headset: 30%').guid, G[2], 'the most urgent card: leftmost icon');
  assert.equal(byTip('Pad: 50%').guid, G[1]);
  assert.equal(byTip('Mouse: 79%').guid, G[0], 'the last card: the pinned icon at the right');
  placeOf.clear();
});

test('a change of language repaints the device menus', () => {
  words = { 'Open Battery Hub': 'Abrir Battery Hub', 'Quit Battery Hub': 'Salir de Battery Hub' };
  tray.setSortMode('manual'); tray.setSortMode('urgent'); // any repaint
  for (const t of live()) assert.ok(t.menu.some((item) => item.label === 'Abrir Battery Hub'), t.tip);
  words = {};
});

test('an icon a crashed run left behind is cleared and the icon made again', () => {
  tray.hideAll();
  tray.updateDevice('kb', dev('Keyboard', 60, { order: 3 }));
  ghosts.add(G[3]);
  tray.start();
  const fourth = made.filter((t) => t.guid === G[3]);
  assert.equal(fourth.length, 2, 'made, found missing, made again');
  assert.equal(fourth[0].alive, false);
  assert.equal(fourth[1].alive, true);
  tray.hideAll(); tray.start();
  assert.equal(made.filter((t) => t.guid === G[3]).length, 3, 'checked only once a run');
});

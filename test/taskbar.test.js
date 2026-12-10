// The taskbar strip is drawn by taskbar-strip.exe in a window it makes a child of the taskbar. These
// tests pin what the app tells it (each device's picture, text and tone, in the helper's line
// format) and, from the helper's source, that the strip sits right next to the notification area and
// steps past other programs' readouts there (TrafficMonitor's) rather than covering them.
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const { chipOf, itemLines, styleLine, update, current } = require('../src/main/taskbar');

const ASSETS = path.join(__dirname, '../assets');
const mouse = { name: 'MX Master 3S', product: 'MX Master 3S', driverId: 'hidpp', capacity: 85, charging: false, offline: false };

test('a device shows its tray picture and its level, toned like the flyout', () => {
  assert.deepEqual(chipOf(mouse), { file: 'tray-mouse-85.png', text: '85%', tone: 'ok', name: 'MX Master 3S' });
  assert.equal(chipOf({ ...mouse, capacity: 18 }).tone, 'warn');
  assert.equal(chipOf({ ...mouse, capacity: 7 }).tone, 'bad');
  assert.deepEqual(chipOf({ ...mouse, capacity: 40, charging: true }), { file: 'tray-mouse-charging.png', text: '40%', tone: 'charging', name: 'MX Master 3S' });
});

test('a device that is off keeps its last level, greyed, or says Off in the chosen language', () => {
  assert.deepEqual(chipOf({ ...mouse, offline: true }), { file: 'tray-mouse-offline.png', text: '85%', tone: 'off', name: 'MX Master 3S' });
  const none = chipOf({ ...mouse, capacity: null }, (t) => (t === 'Off' ? 'Desligado' : t));
  assert.equal(none.text, 'Desligado');
  assert.equal(none.tone, 'off');
  assert.equal(chipOf({ ...mouse, capacity: 30, charging: true, offline: true }).file, 'tray-mouse-offline.png', 'an off device is never shown charging');
});

test('every picture a chip can ask for exists, for dark and light taskbars', () => {
  const kinds = [{}, { customIcon: 'mouse' }, { customIcon: 'keyboard' }, { customIcon: 'headset' }, { customIcon: 'controller' }];
  for (const k of kinds) {
    for (const s of [{ capacity: 0 }, { capacity: 53 }, { capacity: 100 }, { capacity: 50, charging: true }, { capacity: null }, { capacity: 50, offline: true }]) {
      const { file } = chipOf({ name: 'x', product: 'Gizmo', ...k, ...s });
      for (const dir of ['tray', 'tray-light']) assert.ok(fs.existsSync(path.join(ASSETS, dir, file)), `${dir}/${file}`);
    }
  }
});

test('the helper gets one line per device between items and end, and a name cannot break the format', () => {
  const lines = itemLines([mouse, { ...mouse, name: 'Bad\tname\nhere', capacity: 9 }]);
  assert.equal(lines[0], 'items');
  assert.equal(lines.at(-1), 'end');
  assert.equal(lines.length, 4);
  assert.deepEqual(lines[1].split('\t'), ['dev', 'tray-mouse-85.png', '85%', 'ok', 'MX Master 3S']);
  assert.deepEqual(lines[2].split('\t'), ['dev', 'tray-mouse-10.png', '9%', 'bad', 'Bad name here']);
  assert.deepEqual(itemLines([]), ['items', 'end'], 'no devices: the strip hides');
});

test('the strip keeps the devices it was last given, in order, for a helper that starts late', () => {
  update([{ name: 'B', capacity: 10 }, { name: 'A', capacity: 90 }]);
  assert.deepEqual(current().map((d) => d.name), ['B', 'A']);
});

test('the look chosen in Settings reaches the helper, and odd values fall back to the defaults', () => {
  // The defaults as store.js writes them, read from its source (requiring it needs electron-store).
  const src = fs.readFileSync(path.join(__dirname, '../src/main/store.js'), 'utf8');
  const val = (k) => {
    const m = src.match(new RegExp(`^  ${k}: ('?[\\w]+'?)`, 'm'));
    const v = m[1].replace(/'/g, '');
    return v === 'true' ? true : v === 'false' ? false : v;
  };
  const defaults = Object.fromEntries(['taskbarPosition', 'taskbarTextSize', 'taskbarPill', 'taskbarShowIcon', 'taskbarColorLevels'].map((k) => [k, val(k)]));
  assert.deepEqual(defaults, { taskbarPosition: 'tray', taskbarTextSize: 'medium', taskbarPill: true, taskbarShowIcon: true, taskbarColorLevels: true });
  assert.equal(styleLine(defaults), 'style medium 1 1 1 tray', 'the defaults: as the strip first looked');
  assert.equal(styleLine({ taskbarTextSize: 'large', taskbarPill: false, taskbarShowIcon: false, taskbarColorLevels: false, taskbarPosition: 'left' }),
    'style large 0 0 0 left');
  assert.equal(styleLine({ taskbarTextSize: 'huge', taskbarPill: true, taskbarShowIcon: true, taskbarColorLevels: true, taskbarPosition: 'middle' }),
    'style medium 1 1 1 tray', 'a size and a place the strip does not know fall back to the defaults');
  assert.equal(styleLine(), 'style medium 0 0 0 tray', 'nothing chosen yet: the helper keeps its own defaults');
});

test('the helper reads every style the app sends, and can sit at the left end', () => {
  const src = fs.readFileSync(path.join(__dirname, '../src/main/batteries/TaskbarStrip.cs'), 'utf8');
  for (const s of ['"small"', '"large"', '"left"']) assert.ok(src.includes(s), s);
  assert.match(src, /atLeft \? LeftEdge\(b\)/);
  assert.match(src, /"ReBarWindow32"/, 'at the left end, past left-aligned taskbar buttons');
  assert.match(src, /Color\.FromArgb\(1, 0, 0, 0\)/, 'with no pill the chip still takes clicks');
});

test('the app never names another program on screen', () => {
  for (const f of ['index.html', 'i18n-strings.js', 'app.js', 'flyout.html', 'flyout.js']) {
    const text = fs.readFileSync(path.join(__dirname, '../src/renderer', f), 'utf8');
    assert.ok(!/TrafficMonitor/i.test(text), f);
  }
});

test('a chip whose picture is missing still shows its level, and the helper never leaks a font', () => {
  const src = fs.readFileSync(path.join(__dirname, '../src/main/batteries/TaskbarStrip.cs'), 'utf8');
  assert.match(src, /font\.Dispose\(\)/, 'the font is made once per draw and released');
  assert.match(src, /ForgetPictures\(\)/, 'pictures are not kept loaded for the whole run');
  assert.match(src, /img != null && showIcon/, 'a missing picture draws nothing, the text still does');
});

test('the helper draws inside the taskbar, right next to the notification area', () => {
  const src = fs.readFileSync(path.join(__dirname, '../src/main/batteries/TaskbarStrip.cs'), 'utf8');
  assert.match(src, /SetParent\(Handle, taskbar\)/, 'a child of the taskbar, not a window laid over it');
  assert.match(src, /FindWindow\("Shell_TrayWnd"/);
  assert.match(src, /"TrayNotifyWnd"/, 'anchored to the notification area');
  assert.match(src, /RightEdge\(b\) - width - GAP/, 'ends just left of it');
  assert.match(src, /p == explorer/, 'Explorer\'s own windows are not stepped past');
  assert.match(src, /r\.L < edge && r\.R > edge - width - GAP/, 'another program\'s readout there is stepped past');
  assert.match(src, /UpdateLayeredWindow/, 'drawn with per-pixel transparency');
  assert.match(src, /"tray-light" : "tray"/, 'follows a light taskbar');
});

test('the helper is built with the others, with its Windows 8+ manifest, and kept out of git', () => {
  const build = fs.readFileSync(path.join(__dirname, '../scripts/build-batteries.js'), 'utf8');
  assert.match(build, /TaskbarStrip\.cs/);
  assert.match(build, /win32manifest:\$\{STRIP_MANIFEST\}/);
  const manifest = fs.readFileSync(path.join(__dirname, '../src/main/batteries/TaskbarStrip.manifest'), 'utf8');
  assert.match(manifest, /4a2f28e3-53b9-4441-ba9c-d69d4a4a6e38/, 'Windows 8 declared: layered child windows');
  const ignore = fs.readFileSync(path.join(__dirname, '../.gitignore'), 'utf8');
  assert.match(ignore, /^src\/main\/taskbar-strip\.exe$/m);
});

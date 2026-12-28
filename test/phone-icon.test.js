const test = require('node:test');
const assert = require('node:assert');
const fs = require('fs');
const path = require('path');
const { ICON_PATHS, TRAY_KINDS, iconFor, deviceIconName } = require('../src/renderer/icons');

test('a phone over Bluetooth gets the phone icon from the type Windows gives it', () => {
  const system = require('../src/main/system-batteries');
  // An iPhone 12 over Bluetooth LE: its name says nothing the icons know, Windows' container category does.
  const [d] = system.parseScan('[{"id":"bt:BTHLE\\\\Dev_40d3a029c46c","name":"iPhone 12","kind":"bluetooth","capacity":81,"connected":true,"type":"phone"}]');
  assert.equal(d.type, 'phone');
  assert.equal(iconFor(d.name, 'system'), 'plug', 'the name alone gave the plug');
  assert.equal(deviceIconName({ product: d.name, driverId: 'system', deviceType: d.type }), 'phone');
  assert.equal(deviceIconName({ product: d.name, driverId: 'system', deviceType: 'phone', customIcon: 'speaker' }), 'speaker', 'a chosen icon still wins');
});

test('the phone icon can be picked by hand and has its tray pictures', () => {
  assert.ok(ICON_PATHS.phone);
  assert.ok(TRAY_KINDS.includes('phone'));
  const app = fs.readFileSync(path.join(__dirname, '../src/renderer/app.js'), 'utf8');
  assert.match(app, /\['phone', 'Phone'\]/);
  for (const dir of ['tray', 'tray-light']) {
    for (const state of ['0', '55', '100', 'charging', 'offline']) {
      assert.ok(fs.existsSync(path.join(__dirname, '..', 'assets', dir, `tray-phone-${state}.png`)), `${dir}/tray-phone-${state}.png`);
    }
  }
});

test('the Windows reader reads the container category and only takes Communication.Phone from it', () => {
  const src = fs.readFileSync(path.join(__dirname, '../src/main/batteries/SystemBatteries.cs'), 'utf8');
  assert.match(src, /Key\("78c34fc8-104a-4aca-9ea4-524d52996e57", 90\)/); // DEVPKEY_DeviceContainer_Category
  assert.match(src, /"Communication\.Phone"\) >= 0\) return "phone"/);
});

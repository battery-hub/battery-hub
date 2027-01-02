// The Microsoft Store (MSIX) build: src/main/msix.js, and the package settings in packaging/store.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('fs');
const path = require('path');
const msix = require('../src/main/msix');
const { checkVersion } = require('../src/main/diagnostics');

const ROOT = path.join(__dirname, '..');

test('msix: only a Windows process inside a package is the Store copy', () => {
  assert.equal(msix.isStore({ platform: 'win32', windowsStore: true }), true);
  assert.equal(msix.isStore({ platform: 'win32' }), false);
  assert.equal(msix.isStore({ platform: 'linux', windowsStore: true }), false);
});

test('msix: the helper\'s answer is read from its last line', () => {
  assert.deepEqual(msix.parseHelperOutput('Enabled\r\n'), { state: 'Enabled' });
  assert.deepEqual(msix.parseHelperOutput('DisabledByUser'), { state: 'DisabledByUser' });
  assert.deepEqual(msix.parseHelperOutput('error: Element not found.\r\n'), { error: 'Element not found.' });
  assert.deepEqual(msix.parseHelperOutput(''), { error: 'no answer' });
  assert.equal(msix.isOn('Enabled'), true);
  assert.equal(msix.isOn('EnabledByPolicy'), true);
  assert.equal(msix.isOn('DisabledByUser'), false);
});

test('msix: the startup task is asked by its id, and a failed run is an error, not a state', async () => {
  if (!fs.existsSync(path.join(ROOT, 'src', 'main', 'startup-task.exe'))) return; // built on Windows only
  const calls = [];
  const ok = await msix.startupTask('enable', (file, args, opts, cb) => { calls.push(args); cb(null, 'Enabled\r\n'); });
  assert.deepEqual(ok, { state: 'Enabled' });
  assert.deepEqual(calls[0], [msix.STARTUP_TASK_ID, 'enable']);
  const failed = await msix.startupTask('state', (file, args, opts, cb) => cb(Object.assign(new Error('exit 1'), { code: 1 }), 'error: Element not found.\r\n'));
  assert.deepEqual(failed, { error: 'Element not found.' });
});

test('store package: appx only, no update feed, identity from identity.js, and its own manifest', () => {
  const config = require('../packaging/store/store.config.js');
  const { IDENTITY } = require('../packaging/store/identity');
  assert.deepEqual(config.win.target, [{ target: 'appx', arch: ['x64'] }]);
  assert.equal(config.publish, null);
  assert.equal(config.appx.identityName, IDENTITY.identityName);
  assert.equal(config.appx.publisher, IDENTITY.publisher);
  assert.equal(config.appx.publisherDisplayName, 'Battery Hub');
  assert.equal(config.appx.displayName, IDENTITY.displayName, 'the package name must be the name reserved in Partner Center');
  assert.equal(config.afterPack, require('../package.json').build.afterPack, 'the same files go in as in the installer');
  // The normal installer is untouched.
  assert.equal(require('../package.json').build.win.target, 'nsis');
});

test('store package: the manifest declares the startup task msix.js turns on and off', () => {
  const manifest = fs.readFileSync(path.join(ROOT, 'packaging', 'store', 'AppxManifest.xml'), 'utf8');
  assert.match(manifest, new RegExp(`TaskId="${msix.STARTUP_TASK_ID}"`));
  assert.match(manifest, /Enabled="false"/, 'off until the person turns Launch at login on');
  assert.match(manifest, /<rescap:Capability Name="runFullTrust" \/>/);
  // Every ${...} must be one electron-builder fills in, or the build stops.
  const known = ['identityName', 'arch', 'publisher', 'version', 'displayName', 'publisherDisplayName', 'description', 'logo',
    'resourceLanguages', 'minVersion', 'maxVersionTested', 'applicationId', 'executable', 'backgroundColor',
    'square150x150Logo', 'square44x44Logo', 'lockScreen', 'defaultTile', 'splashScreen', 'capabilities', 'extensions'];
  for (const [, name] of manifest.matchAll(/\$\{([a-zA-Z0-9]+)\}/g)) assert.ok(known.includes(name), name);
});

test('store package: every tile Windows asks for is there', () => {
  const files = fs.readdirSync(path.join(ROOT, 'packaging', 'store', 'appx'));
  for (const name of ['StoreLogo', 'Square44x44Logo', 'Square150x150Logo', 'Wide310x150Logo']) {
    assert.ok(files.includes(`${name}.scale-100.png`), name);
  }
  assert.ok(files.includes('Square44x44Logo.targetsize-24_altform-unplated.png'));
});

test('diagnostics: a Store copy behind GitHub is told to update from the Store, as a warning', async () => {
  const store = await checkVersion('2.0.13', async () => '2.0.14', true);
  assert.equal(store.status, 'warn');
  assert.match(store.fix, /Microsoft Store/);
  const installer = await checkVersion('2.0.13', async () => '2.0.14');
  assert.equal(installer.status, 'fail');
  assert.equal((await checkVersion('2.0.14', async () => '2.0.14', true)).status, 'ok');
});

test('the new Store messages are translated', () => {
  const { BH_STRINGS } = require('../src/renderer/i18n-strings');
  for (const text of ['Windows has startup turned off for Battery Hub.', 'Turn Battery Hub on in Windows Settings > Apps > Startup.',
    'Open Startup settings', 'Updates come from the Microsoft Store. Open it and check for updates.']) {
    for (const lang of ['ru', 'es', 'zh', 'zh-TW', 'he', 'pt']) assert.ok(BH_STRINGS[lang][text], `${lang}: ${text}`);
  }
});

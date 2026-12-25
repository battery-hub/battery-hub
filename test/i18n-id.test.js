const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { BH_STRINGS } = require('../src/renderer/i18n-strings');
const { bhTranslate, resolveLanguage } = require('../src/renderer/i18n-core');
const { writeManifest } = require('../src/main/package-check');
const { runChecks, verdictOf, checkDevice, checkPython, checkCrashes } = require('../src/main/diagnostics');

const id = (text) => bhTranslate(text, 'id');
const RENDERER = path.join(__dirname, '../src/renderer');
const SCRIPTS = ['app.js', 'detail.js', 'support.js', 'flyout.js'];
const PAGES = ['index.html', 'flyout.html'];
const NOT_TEXT = new Set([
  'Enter', 'Escape', 'Home', 'End', 'Tab', 'Battery Hub',
  'English', 'Español', 'Português (Brasil)', 'Bahasa Indonesia', '中文', 'עברית',
  'Mouse', 'Keyboard', 'Headset', 'Controller', 'Speaker', 'Case',
]);
const HOLE = '\u0001';

const read = (f) => fs.readFileSync(path.join(RENDERER, f), 'utf8');
const withoutComments = (src) => src.replace(/\/\*[\s\S]*?\*\//g, '').split('\n').filter((l) => !/^\s*\/\//.test(l)).join('\n');
const squash = (t) => t.replace(/\s+/g, ' ').trim();
const translated = (t) => id(t) !== t || squash(t) in BH_STRINGS.id;

function literals(src) {
  const re = /'((?:[^'\\\n]|\\.)*)'|"((?:[^"\\\n]|\\.)*)"|`((?:[^`\\]|\\.)*)`/g;
  const found = [];
  let m;
  while ((m = re.exec(src))) {
    const raw = m[1] !== undefined ? m[1] : m[2] !== undefined ? m[2] : m[3];
    found.push({ text: raw.replace(/\\'/g, "'").replace(/\\"/g, '"') });
  }
  return found;
}

function htmlTexts(html) {
  const body = html.replace(/<(script|style)[\s\S]*?<\/\1>/g, '').replace(/\$\{(?:[^{}]|\{[^{}]*\})*\}/g, HOLE);
  const found = [];
  for (const x of body.matchAll(/>([^<>]+)</g)) found.push(squash(x[1]));
  for (const x of body.matchAll(/(?:title|placeholder|aria-label|alt)="([^"]+)"/g)) found.push(squash(x[1]));
  return found.filter((t) => /[A-Za-z]{2}/.test(t) && !NOT_TEXT.has(t));
}

function assertAllTranslated(where, texts) {
  const missing = [...new Set(texts)].filter((t) => !translated(t));
  assert.deepEqual(missing, [], `${where}: missing Indonesian translation`);
}

function tempPackage() {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'bh-i18n-id-'));
  fs.mkdirSync(path.join(root, 'src'));
  fs.writeFileSync(path.join(root, 'package.json'), '{}');
  fs.writeFileSync(path.join(root, 'src', 'main.js'), 'one');
  return root;
}

function deps(root, extra = {}) {
  return {
    root, packaged: true, version: '2.1.4', userData: root, logFile: path.join(root, 'no-such.log'),
    fetcher: async () => ({ ok: true, json: async () => ({ tag_name: 'v2.1.4' }) }),
    enumerate: async () => [{}, {}, {}, {}],
    windowsSelfTest: async () => ({ ok: true, count: 4 }),
    devices: { a: { id: '13652:62858:serial', product: 'VXE', driverId: 'kysona', lastReadingAt: Date.now() } },
    ...extra,
  };
}

function shown(result) {
  const out = [result.verdict.title, result.verdict.detail];
  for (const c of result.checks) {
    if (!c.id.startsWith('device:')) out.push(c.title);
    out.push(c.detail);
    if (c.fix) out.push(c.fix);
  }
  return out;
}

test('Indonesian is selected for id, id-ID, and legacy in locales without matching unrelated codes', () => {
  assert.equal(resolveLanguage('system', 'id-ID'), 'id');
  assert.equal(resolveLanguage('system', 'id'), 'id');
  assert.equal(resolveLanguage('system', 'in-ID'), 'id');
  assert.equal(resolveLanguage('system', 'in'), 'id');
  assert.equal(resolveLanguage('system', 'inh'), 'en');
  assert.equal(resolveLanguage('id', 'en-US'), 'id');
  assert.equal(resolveLanguage('es', 'id-ID'), 'es');
  assert.equal(resolveLanguage(undefined, 'id-ID'), 'id');
});

test('Indonesian catalog keeps every key non-empty and free of em dashes', () => {
  assert.deepEqual(Object.keys(BH_STRINGS.id).sort(), Object.keys(BH_STRINGS.es).sort());
  for (const [key, value] of Object.entries(BH_STRINGS.id)) {
    assert.ok(value && value.trim(), `Empty Indonesian translation: ${key}`);
    assert.ok(!value.includes('—'), `Unexpected em dash in Indonesian translation: ${key}`);
  }
});

test('Indonesian covers pages, renderer scripts, and built HTML', () => {
  for (const f of PAGES) assertAllTranslated(f, htmlTexts(read(f)));
  for (const f of SCRIPTS) {
    const src = withoutComments(read(f));
    const fixed = literals(src)
      .filter(({ text }) => !text.includes('${') && !text.includes('<'))
      .map(({ text }) => text)
      .filter((t) => /^[A-Z]/.test(t) && /[a-z]{2}/.test(t) && !/[=;{}]/.test(t) && !NOT_TEXT.has(t));
    assertAllTranslated(f, fixed);
    const built = literals(src)
      .filter(({ text }) => /<[a-z/]/i.test(text))
      .flatMap(({ text }) => htmlTexts(text))
      .filter((t) => !t.includes(HOLE));
    assertAllTranslated(`${f} HTML`, built);
  }
});

test('Indonesian formats durations, notifications, direct reports, and calibration patterns', () => {
  assert.equal(id('  Settings  '), '  Pengaturan  ');
  assert.equal(id('Updated 40s ago'), 'Diperbarui 40 dtk lalu');
  assert.equal(id('~1d 16h left'), '~1 hr 16 j tersisa');
  assert.equal(id('~7h'), '~7 j');
  assert.equal(id('5m ago'), '5 mnt lalu');
  assert.equal(id('2d ago'), '2 hr lalu');
  assert.equal(id('s remaining'), ' dtk tersisa');
  assert.equal(id('MX Master 4 is at 15%. Time to charge.'), 'MX Master 4 tersisa 15%. Waktunya mengisi daya.');
  assert.equal(id('MX Master 4 is charging (15%).'), 'MX Master 4 sedang mengisi daya (15%).');
  assert.equal(id('MX Master 4 is charged (100%).'), 'MX Master 4 sudah penuh (100%).');
  assert.equal(id('Pad: last reading 3 days ago. The next one comes when Battery Hub can read it again.'),
    'Pad: pembacaan terakhir 3 hari lalu. Berikutnya akan muncul saat Battery Hub bisa membacanya lagi.');
  assert.equal(id('Channel 0xff00, input report 85, seen 3 times'), 'Saluran 0xff00, laporan input 85, terlihat 3 kali');
  assert.equal(id('Scan failed: This device is no longer saved'), 'Pemindaian gagal: Perangkat ini sudah tidak tersimpan');
  assert.equal(id("Sent as report #12. Replies show up in Settings → Help → Your reports, and you'll get a notification."),
    'Terkirim sebagai laporan #12. Balasan akan muncul di Pengaturan → Bantuan → Laporan saya, dan notifikasi akan dikirim.');
  assert.equal(id('Sent as report #12. The device will be added to the list.'),
    'Terkirim sebagai laporan #12. Perangkat akan ditambahkan ke daftar.');
  assert.equal(id("It couldn't be sent: This device is no longer saved"),
    'Tidak dapat dikirim: Perangkat ini sudah tidak tersimpan');
  assert.equal(id("Your reports couldn't be loaded: offline"),
    'Laporan tidak dapat dimuat: offline');
  assert.equal(id('Something new'), 'Something new');
});

test('Indonesian translates diagnostics in healthy, warning, failure, and device states', async () => {
  const root = tempPackage();
  await writeManifest(root, '2.1.4');
  assertAllTranslated('healthy', shown(await runChecks(deps(root))));
  assertAllTranslated('source', shown(await runChecks(deps(root, { packaged: false }))));

  fs.writeFileSync(path.join(root, 'src', 'main.js'), 'changed');
  const log = path.join(root, 'app.log');
  const when = new Date().toISOString();
  fs.writeFileSync(log, Array.from({ length: 11 }, () => `[${when}] ERROR something broke`).join('\n'));
  const bad = await runChecks(deps(root, {
    logFile: log,
    fetcher: async () => ({ ok: true, json: async () => ({ tag_name: 'v9.0.0' }) }),
    enumerate: async () => { throw new Error('worker exited'); },
    windowsSelfTest: async () => ({ ok: false, error: 'blocked' }),
    userData: path.join(root, 'no', 'such', 'folder'),
  }));
  assertAllTranslated('failures', shown(bad));
  assertAllTranslated('offline', shown(await runChecks(deps(root, { fetcher: async () => { throw new Error('offline'); } }))));
  fs.rmSync(root, { recursive: true });

  const pyFound = await checkPython([{ driverId: 'mchose', product: 'MCHOSE' }], async () => true);
  const pyMissing = await checkPython([{ driverId: 'mchose', product: 'MCHOSE' }], async () => false);
  assertAllTranslated('python', [pyFound, pyMissing].flatMap((c) => [c.title, c.detail, c.fix].filter(Boolean)));

  const now = Date.now();
  const min = (n) => now - n * 60000;
  const devices = [
    { id: 'a:1', product: 'VXE', online: false },
    { id: 'a:2', product: 'VXE', online: false, lastError: 'headset is off' },
    { id: 'a:3', product: 'VXE', lastError: 'not connected' },
    { id: 'a:4', product: 'VXE', lastError: 'waiting for headset update' },
    { id: 'a:5', product: 'VXE', lastError: 'needs Python + hid module' },
    { id: 'a:6', product: 'VXE', lastError: 'timed out', lastReadingAt: min(30) },
    { id: 'a:7', product: 'VXE', lastError: 'something odd' },
    { id: 'a:8', product: 'VXE' },
    { id: 'a:9', product: 'VXE', lastReadingAt: now },
    { id: 'a:10', product: 'VXE', lastReadingAt: min(5) },
    { id: 'a:11', product: 'VXE', lastReadingAt: min(180) },
    { id: 'a:12', product: 'VXE', lastReadingAt: min(60 * 24 * 4) },
  ];
  assertAllTranslated('devices', devices.flatMap((d) => {
    const c = checkDevice(d, now);
    return [c.detail, c.fix].filter(Boolean);
  }));

  const verdicts = [
    verdictOf([{ status: 'ok', side: null }]),
    verdictOf([{ status: 'fail', side: 'pc' }]),
    verdictOf([{ status: 'warn', side: 'app' }]),
    verdictOf([{ status: 'warn', side: 'pc' }]),
  ];
  assertAllTranslated('verdicts', verdicts.flatMap((v) => [v.title, v.detail]));

  const ended = [
    '[2026-11-24T17:55:31.044Z] ERROR child-process-gone: {"type":"Utility","reason":"crashed","exitCode":-1,"serviceName":"network.mojom.NetworkService"}',
    '[2026-11-24T17:55:31.046Z] ERROR child-process-gone: {"type":"GPU","reason":"crashed","exitCode":-1,"serviceName":"GPU"}',
  ];
  assert.equal(id(checkCrashes(ended).detail),
    'Tidak ada dalam seminggu terakhir. Aplikasi ditutup dari luar 1 kali (Windows dimatikan atau diakhiri lewat Task Manager), dan ini tidak dihitung.');
  assert.equal(id('Last read just now.'), 'Terakhir dibaca baru saja.');
  assert.equal(id('Last read 5 min ago.'), 'Terakhir dibaca 5 mnt lalu.');
  assert.equal(id('Last read 3 h ago.'), 'Terakhir dibaca 3 j lalu.');
  assert.equal(id('Last read 4 days ago.'), 'Terakhir dibaca 4 hari lalu.');
});

// Draws the README pictures, one set per README language, into .github/readme:
//   banner-<lang>.jpg  the headline beside the 3.0 window
//   tour-<lang>.png    the tray panel, and a week of battery history
//
//   npx electron scripts/build-readme-art.js <folder with the 3.0 source>
//
// The app in them is the real 3.0 interface with sample devices (src/renderer/mock.js), so the folder
// must be a checkout of the v3.0.0 tag or later: it needs src/renderer and rust/app. Everything is
// drawn offscreen; no window opens.
const { app, BrowserWindow, nativeTheme } = require('electron');
const fs = require('fs');
const os = require('os');
const path = require('path');

const ROOT = path.join(__dirname, '..');
const OUT = path.join(ROOT, '.github', 'readme');
const SOURCE = path.resolve(process.argv.slice(2).find((a) => !a.startsWith('-')) || ROOT);
const TMP = fs.mkdtempSync(path.join(os.tmpdir(), 'battery-hub-art-'));
const UI = path.join(TMP, 'ui');
const SCALE = 2;
const url = (p) => 'file:///' + p.replace(/\\/g, '/');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// Headline and its size, line under it; tray title and line; history title and line.
const TEXT = {
  en: { h: 'Know before it dies.', size: 50, p: 'The battery of your mouse, keyboard, headset and controller, always next to the clock.', tray: ['Next to the clock.', 'One icon for each device. Click one to see them all.'], week: ['A week to look back on.', 'How fast it drains, and when you last charged it.'] },
  es: { h: 'Entérate antes de que se apague.', size: 42, p: 'La batería de tu ratón, teclado, auriculares y mando, siempre junto al reloj.', tray: ['Junto al reloj.', 'Un icono por dispositivo. Haz clic en uno para verlos todos.'], week: ['Una semana de historial.', 'Lo rápido que se gasta y cuándo lo cargaste por última vez.'] },
  zh: { h: '没电之前，先知道。', size: 44, p: '鼠标、键盘、耳机和手柄的电量，始终显示在时钟旁边。', tray: ['就在时钟旁边。', '每个设备一个图标，点击即可查看全部。'], week: ['回看一整周。', '耗电有多快，上次什么时候充的电。'] },
  he: { rtl: true, h: 'לדעת לפני שנגמר.', size: 50, p: 'הסוללה של העכבר, המקלדת, האוזניות והשלט, תמיד ליד השעון.', tray: ['ליד השעון.', 'סמל לכל מכשיר. לחיצה על אחד מציגה את כולם.'], week: ['שבוע שלם אחורה.', 'כמה מהר הסוללה נגמרת, ומתי הטענתם לאחרונה.'] },
  pt: { h: 'Saiba antes que acabe.', size: 46, p: 'A bateria do seu mouse, teclado, headset e controle, sempre ao lado do relógio.', tray: ['Ao lado do relógio.', 'Um ícone para cada dispositivo. Clique em um para ver todos.'], week: ['Uma semana de histórico.', 'A velocidade com que descarrega e quando foi a última recarga.'] },
  ru: { h: 'Узнайте раньше, чем сядет.', size: 40, p: 'Заряд мыши, клавиатуры, гарнитуры и геймпада всегда рядом с часами.', tray: ['Рядом с часами.', 'По значку на устройство. Нажмите на любой, чтобы увидеть все.'], week: ['История за неделю.', 'Как быстро садится и когда вы заряжали в последний раз.'] },
};

// ---------- the 3.0 interface, as the final app shows it ----------

function prepareUi() {
  fs.mkdirSync(path.join(UI, 'design'), { recursive: true });
  const copy = (from, to, filter) => {
    for (const f of fs.readdirSync(from)) if (filter.test(f)) fs.copyFileSync(path.join(from, f), path.join(to, f));
  };
  const rust = path.join(SOURCE, 'rust', 'app');
  if (!fs.existsSync(path.join(rust, 'ui'))) throw new Error(`no 3.0 source in ${SOURCE}: give the folder of a v3.0.0 checkout`);
  copy(path.join(SOURCE, 'src', 'renderer'), UI, /\.\w+$/);
  copy(path.join(rust, 'ui'), UI, /\.css$/);
  copy(path.join(rust, 'ui'), path.join(UI, 'design'), /\.(svg|png)$/);
  copy(path.join(rust, 'src'), UI, /^(theme|design)\.js$/);
  const index = fs.readFileSync(path.join(UI, 'index.html'), 'utf8');
  const flyout = fs.readFileSync(path.join(UI, 'flyout.html'), 'utf8');
  for (const lang of Object.keys(TEXT)) {
    // Dates follow Windows where the app has no format of its own: here, Windows in the README's language.
    fs.writeFileSync(path.join(UI, `sample-${lang}.js`), `window.__BATTERY_HUB_PREVIEW__ = false; window.__BATTERY_HUB_LOCAL__ = false;
for (const f of ['toLocaleDateString', 'toLocaleTimeString', 'toLocaleString']) { const real = Date.prototype[f]; Date.prototype[f] = function (l, o) { return real.call(this, l || '${lang}', o); }; }
{ const hub = window.batteryHub, get = hub.getSettings; hub.getSettings = async () => ({ ...await get(), language: '${lang}' });
  window.batteryHub = new Proxy(hub, { get: (t, k) => k in t ? t[k] : /^on[A-Z]/.test(k) ? () => () => {} : k === 'relayAvailable' ? async () => false : async () => undefined }); }
window.batteryHub.listSavedDevices().then((d) => { d.mouse.customName = 'VXE NordicMouse'; d.keyboard.customIcon = 'keyboard'; });`);
    fs.writeFileSync(path.join(UI, `index-${lang}.html`), index.replace('<script src="mock.js"></script>',
      `<script src="mock.js"></script><script src="sample-${lang}.js"></script><script src="theme.js"></script><script src="design.js"></script>`));
    const turbo = TEXT[lang].rtl ? '\u200eMCHOSE V9 Turbo+\u200e' : 'MCHOSE V9 Turbo+';
    const rows = [['c', 'DualSense Controller', 14, false, 'controller'], ['h', turbo, 40, false, 'headset'], ['k', 'Keychron K3 Pro', 67, true, 'keyboard'], ['m', 'VXE NordicMouse', 95, false, 'mouse']]
      .map(([id, name, capacity, charging, icon]) => ({ id, name, product: name, manufacturer: '', capacity, charging, offline: false, customIcon: icon, icon }));
    fs.writeFileSync(path.join(UI, `tray-${lang}.js`), `window.batteryHub = { onFlyoutData() {}, onFlyoutOpen() {}, onFlyoutClose() {}, getFlyoutData: async () => (${JSON.stringify(rows)}), openApp() {}, hideFlyout() {}, getSettings: async () => ({ language: '${lang}' }) };`);
    fs.writeFileSync(path.join(UI, `flyout-${lang}.html`), flyout.replace('<script src="i18n-strings.js">', `<script src="tray-${lang}.js"></script><script src="i18n-strings.js">`));
  }
}

async function open(file, width, height, transparent) {
  const win = new BrowserWindow({
    width: width * SCALE, height: height * SCALE, show: false, frame: false, transparent, useContentSize: true,
    webPreferences: { offscreen: true, partition: path.basename(file) },
  });
  await win.loadFile(file);
  win.webContents.setZoomFactor(SCALE);
  return win;
}

// A picture that didn't load would be drawn as a broken image.
async function checkImages(win, name) {
  const broken = await win.webContents.executeJavaScript('[...document.images].filter((i) => i.offsetWidth && !i.naturalWidth).map((i) => i.src)');
  if (broken.length) throw new Error(`${name}: missing ${broken.join(', ')}`);
}

async function save(win, name, rect) {
  await checkImages(win, name);
  let image = await win.webContents.capturePage();
  if (rect) image = image.crop(Object.fromEntries(Object.entries(rect).map(([k, v]) => [k, Math.round(v * SCALE)])));
  const file = path.join(TMP, `${name}.png`);
  fs.writeFileSync(file, image.toPNG());
  return image;
}

async function photograph(lang) {
  const [win, tray] = await Promise.all([open(path.join(UI, `index-${lang}.html`), 822, 700, false), open(path.join(UI, `flyout-${lang}.html`), 320, 246, true)]);
  const js = (code) => win.webContents.executeJavaScript(code);
  const rect = (code) => js(`(() => { const r = ${code}; return { x: r.x, y: r.y, width: r.width, height: r.height }; })()`);
  await win.webContents.insertCSS('.update-banner { display: none !important; }');
  await sleep(2500);
  await save(tray, `tray-${lang}`);
  await save(win, `window-${lang}`);
  await js("[...document.querySelectorAll('.device-card')].find((c) => /NordicMouse/.test(c.textContent)).click()");
  await sleep(900);
  await js("document.querySelector('#detail-range').lastElementChild.click()");
  await sleep(700);
  // The first two rows of numbers, then the chart with its heading.
  await save(win, `numbers-${lang}`, await rect(`(() => { const a = document.querySelector('#detail-left').closest('dl').getBoundingClientRect(), t = document.querySelector('#detail-left').parentElement.getBoundingClientRect(), b = document.querySelector('#detail-updated').parentElement.getBoundingClientRect(); return { x: a.x, y: t.y, width: a.width, height: b.bottom - t.y }; })()`));
  await js("document.querySelector('#detail-chart').scrollIntoView({ block: 'center' })");
  await sleep(900);
  await save(win, `chart-${lang}`, await rect(`(() => { const a = document.querySelector('#detail-range').parentElement.getBoundingClientRect(), c = document.querySelector('#detail-chart').getBoundingClientRect(); return { x: a.x, y: a.y, width: a.width, height: c.bottom - a.y }; })()`));
  win.destroy();
  tray.destroy();
}

// ---------- the pictures ----------

const shot = (name) => url(path.join(TMP, `${name}.png`));
const asset = (p) => url(path.join(ROOT, 'assets', p));
const base = (lang, t, css, body) => `<!doctype html><html lang="${lang}" dir="${t.rtl ? 'rtl' : 'ltr'}"><head><meta charset="utf-8"><style>
@font-face { font-family: Schibsted; src: url('${url(path.join(ROOT, 'docs', 'fonts', 'schib.woff2'))}'); font-weight: 400 900; unicode-range: U+0000-00FF, U+2000-206F; }
* { box-sizing: border-box; margin: 0; }
body { color: #f5f4f1; font-family: Schibsted, 'Segoe UI', sans-serif; overflow: hidden; }
:lang(ru), :lang(he) { font-family: 'Segoe UI', sans-serif; }
:lang(zh) { font-family: 'Microsoft YaHei UI', sans-serif; }
h1, h2 { font-weight: 700; letter-spacing: ${lang === 'zh' || t.rtl ? '0' : '-.03em'}; text-wrap: balance; }
p { color: #b3b2b6; text-wrap: pretty; }
${css}</style></head><body>${body}</body></html>`;

const banner = (lang, t) => base(lang, t, `
body { width: 830px; height: 400px; position: relative; background: #161618; }
.text { position: absolute; inset-inline-start: 40px; top: 0; width: 330px; height: 400px; display: flex; flex-direction: column; justify-content: center; }
.brand { display: flex; align-items: center; gap: 12px; font-size: 18px; font-weight: 700; margin-bottom: 28px; }
.brand img { width: 40px; }
h1 { font-size: ${t.size}px; line-height: 1.06; }
p { margin-top: 18px; font-size: 17px; line-height: 1.5; }
.window { position: absolute; inset-inline-start: 410px; top: 40px; width: 500px; border-radius: 12px; box-shadow: 0 0 0 1px #ffffff1c; }`,
`<div class="text"><div class="brand"><img src="${asset('brand/watcher-tile.png')}"><span dir="ltr">Battery Hub</span></div><h1>${t.h}</h1><p>${t.p}</p></div>
<img class="window" src="${shot(`window-${lang}`)}">`);

const tour = (lang, t) => base(lang, t, `
html, body { background: transparent; }
body { width: 830px; height: 500px; display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
.tile { position: relative; height: 500px; padding: 30px; border-radius: 28px; background: #252528; overflow: hidden; }
h2 { font-size: 26px; line-height: 1.15; }
p { margin-top: 8px; font-size: 15px; line-height: 1.45; }
.panel { position: absolute; left: 30px; bottom: 86px; width: 349px; border-radius: 14px; box-shadow: 0 0 0 1px #ffffff14; }
.taskbar { position: absolute; left: 30px; right: 30px; bottom: 30px; height: 44px; border-radius: 12px; background: #1b1b1d; display: flex; direction: ltr; align-items: center; justify-content: flex-end; gap: 14px; padding: 0 18px; font-size: 14px; color: #d6d5d8; }
.taskbar img { width: 20px; height: 20px; }
.chart, .numbers { position: absolute; left: 30px; width: 349px; }
.chart { bottom: 24px; }
.numbers { bottom: 274px; }`,
`<div class="tile"><h2>${t.tray[0]}</h2><p>${t.tray[1]}</p><img class="panel" src="${shot(`tray-${lang}`)}">
<div class="taskbar">${['controller-15', 'headset-40', 'keyboard-charging', 'mouse-95'].map((i) => `<img src="${asset(`tray/tray-${i}.png`)}">`).join('')}<span>21:40</span></div></div>
<div class="tile"><h2>${t.week[0]}</h2><p>${t.week[1]}</p><img class="numbers" src="${shot(`numbers-${lang}`)}"><img class="chart" src="${shot(`chart-${lang}`)}"></div>`);

async function draw(name, html, width, height, encode) {
  const page = path.join(TMP, `${name}.html`);
  fs.writeFileSync(page, html);
  const win = await open(page, width, height, true);
  await sleep(1200);
  await checkImages(win, name);
  const image = await win.webContents.capturePage();
  win.destroy();
  const file = path.join(OUT, `${name}.${encode === 'jpg' ? 'jpg' : 'png'}`);
  fs.writeFileSync(file, encode === 'jpg' ? image.toJPEG(90) : image.toPNG());
  const { width: w, height: h } = image.getSize();
  console.log(`wrote ${path.basename(file)} (${w}x${h}, ${Math.round(fs.statSync(file).size / 1024)} KB)`);
}

app.setPath('userData', path.join(TMP, 'profile'));
app.disableHardwareAcceleration();
app.on('window-all-closed', () => {});
nativeTheme.themeSource = 'dark';
app.whenReady().then(async () => {
  prepareUi();
  const langs = Object.keys(TEXT);
  await Promise.all(langs.map(photograph));
  await Promise.all(langs.flatMap((l) => [draw(`banner-${l}`, banner(l, TEXT[l]), 830, 400, 'jpg'), draw(`tour-${l}`, tour(l, TEXT[l]), 830, 500, 'png')]));
}).catch((e) => { console.error(e); process.exitCode = 1; }).finally(() => {
  // Electron still holds the profile folder, so only that one stays behind in the temporary files.
  for (const f of fs.readdirSync(TMP)) if (f !== 'profile') fs.rmSync(path.join(TMP, f), { recursive: true, force: true });
  app.exit(process.exitCode || 0);
});

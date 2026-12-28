// Build-time icon generator. Renders the Battery Hub app icon on a canvas via a
// hidden Electron window and writes assets/icon.png (256) + assets/icon.ico (multi-size).
const { app, BrowserWindow } = require('electron');
const fs = require('fs');
const path = require('path');
const { flat } = require('./brand-marks');
const { TRAY_KINDS, levelTone } = require('../src/renderer/icons');

const ASSETS = path.join(__dirname, '..', 'assets');
if (!fs.existsSync(ASSETS)) fs.mkdirSync(ASSETS, { recursive: true });

// Sizes up to 32px are the hand-tuned marks from brand-marks.js; a render shrunk that far turns
// to mush. Larger sizes come from the 3D render in assets/brand, halved stepwise for quality.
const BRAND = path.join(ASSETS, 'brand');
const toDataUrl = (type, data) => `data:${type};base64,${Buffer.from(data).toString('base64')}`;
const rasterScript = (src, size) => `
(async () => {
  const im = new Image();
  im.src = ${JSON.stringify(src)};
  await im.decode();
  let from = im, w = im.naturalWidth;
  while (w > size * 2) {
    w = Math.ceil(w / 2);
    const step = document.createElement('canvas'); step.width = step.height = w;
    const sx = step.getContext('2d'); sx.imageSmoothingQuality = 'high';
    sx.drawImage(from, 0, 0, w, w);
    from = step;
  }
  const c = document.createElement('canvas'); c.width = c.height = size;
  const x = c.getContext('2d'); x.imageSmoothingQuality = 'high';
  x.drawImage(from, 0, 0, size, size);
  return c.toDataURL('image/png');
})()
`.replace(/\bsize\b/g, String(size));
async function raster(win, src, size) {
  const url = await win.webContents.executeJavaScript(rasterScript(src, size));
  return Buffer.from(url.split(',')[1], 'base64');
}

// Horizontal battery glyph used for the system-tray icons: white shell + terminal, an
// inner fill bar sized to capacity and coloured by state, a bolt overlay when charging.
// ink: the shell's colour, white for a dark taskbar and near-black for a light one (issue #377).
const INK = { dark: ['#ffffff', 'rgba(255,255,255,0.55)', 'rgba(255,255,255,0.22)'], light: ['#202020', 'rgba(32,32,32,0.55)', 'rgba(32,32,32,0.22)'] };
const trayDrawScript = (size, fill, color, charging, offline, ink = INK.dark) => `
(() => {
  const s = ${size};
  const c = document.createElement('canvas'); c.width = s; c.height = s;
  const x = c.getContext('2d');
  x.clearRect(0, 0, s, s);
  const shell = ${JSON.stringify(offline ? ink[1] : ink[0])};
  const bx = s * 0.09, by = s * 0.28, bw = s * 0.74, bh = s * 0.44;
  const rad = s * 0.09;
  const round = (px, py, pw, ph, r) => {
    x.beginPath();
    x.moveTo(px + r, py);
    x.arcTo(px + pw, py, px + pw, py + ph, r);
    x.arcTo(px + pw, py + ph, px, py + ph, r);
    x.arcTo(px, py + ph, px, py, r);
    x.arcTo(px, py, px + pw, py, r);
    x.closePath();
  };
  x.lineWidth = s * 0.055;
  x.strokeStyle = shell;
  round(bx, by, bw, bh, rad);
  x.stroke();
  const nubW = s * 0.06, nubH = bh * 0.42;
  round(bx + bw + s * 0.02, by + (bh - nubH) / 2, nubW, nubH, s * 0.03);
  x.fillStyle = shell; x.fill();
  const pad = s * 0.07;
  const ix = bx + pad, iy = by + pad;
  const iw = (bw - pad * 2), ih = bh - pad * 2;
  ${offline ? '' : `
  const frac = Math.max(0.06, Math.min(1, ${fill} / 100));
  round(ix, iy, iw * frac, ih, s * 0.04);
  x.fillStyle = ${JSON.stringify(color)}; x.fill();`}
  ${charging ? `
  const u = s / 24;
  const p = [[13,3],[7,13],[11,13],[10,21],[17,9],[13,9]];
  const bs = u * 0.62;
  x.save();
  x.translate(s*0.5 - 12*bs, s*0.5 - 12*bs);
  x.beginPath();
  x.moveTo(p[0][0]*bs, p[0][1]*bs);
  for (let i = 1; i < p.length; i++) x.lineTo(p[i][0]*bs, p[i][1]*bs);
  x.closePath();
  x.fillStyle = ${JSON.stringify(ink[0])};
  x.strokeStyle = ${JSON.stringify(color)}; x.lineWidth = s * 0.05; x.lineJoin = 'round';
  x.stroke(); x.fill();
  x.restore();` : ''}
  return c.toDataURL('image/png');
})()
`;

// A simple device picture drawn on a 32-unit grid with a level bar under it, in the same colours,
// and a bolt in the corner while charging. Plain strokes and fills, so it stays sharp at 16px.
const DRAW_TRAY_KIND = `function drawTrayKind(x, s, kind, fill, color, charging, offline, inks) {
  const u = s / 32;
  const ink = offline ? inks[1] : inks[0];
  x.save(); x.scale(u, u);
  x.strokeStyle = ink; x.fillStyle = ink; x.lineWidth = 2.5; x.lineCap = 'round'; x.lineJoin = 'round';
  const rr = (a, b, w, h, r) => { x.beginPath(); x.roundRect(a, b, w, h, r); };
  const line = (...p) => { x.beginPath(); x.moveTo(p[0], p[1]); for (let i = 2; i < p.length; i += 2) x.lineTo(p[i], p[i + 1]); x.stroke(); };
  if (kind === 'mouse') {
    rr(10.25, 1.75, 11.5, 19.5, 5.75); x.stroke();
    line(16, 5.5, 16, 9);
  } else if (kind === 'keyboard') {
    rr(2.25, 5.25, 27.5, 15.5, 3); x.stroke();
    for (const k of [7, 11.5, 16, 20.5, 25]) x.fillRect(k - 1.25, 8.75, 2.5, 2.5);
    line(10, 16, 22, 16);
  } else if (kind === 'headset') {
    x.beginPath(); x.arc(16, 13, 10.5, Math.PI, 0); x.stroke();
    rr(4.25, 12, 6.5, 10, 2.5); x.fill();
    rr(21.25, 12, 6.5, 10, 2.5); x.fill();
  } else if (kind === 'controller') {
    rr(2.75, 6.75, 26.5, 14, 7); x.stroke();
    line(6.5, 13.75, 12.5, 13.75); line(9.5, 10.75, 9.5, 16.75);
    for (const [a, b] of [[20.5, 11.75], [24, 15.25]]) { x.beginPath(); x.arc(a, b, 1.6, 0, 7); x.fill(); }
  } else if (kind === 'mic') {
    rr(12, 1.5, 8, 13, 4); x.fill();
    x.beginPath(); x.arc(16, 10.5, 7.5, 0, Math.PI); x.stroke();
    line(16, 18, 16, 21.5);
  } else if (kind === 'speaker') {
    x.beginPath(); x.moveTo(4, 9); x.lineTo(8, 9); x.lineTo(14, 3.5); x.lineTo(14, 20.5); x.lineTo(8, 15); x.lineTo(4, 15); x.closePath(); x.fill(); x.stroke();
    x.beginPath(); x.arc(15, 12, 5.5, -0.8, 0.8); x.stroke();
    x.beginPath(); x.arc(15, 12, 10, -0.8, 0.8); x.stroke();
  } else if (kind === 'camera') {
    rr(2.75, 6.25, 26.5, 15.5, 3); x.stroke();
    line(11, 6, 13, 2.75, 19, 2.75, 21, 6);
    x.beginPath(); x.arc(16, 14, 4.25, 0, 7); x.stroke();
  } else if (kind === 'pen') {
    line(22.5, 2.5, 27.5, 7.5, 10.5, 20.5, 4.5, 21.5, 5.5, 15.5, 22.5, 2.5);
    line(19.5, 5.5, 24.5, 10.5);
  } else if (kind === 'phone') {
    rr(9.75, 1.75, 12.5, 20, 2.5); x.stroke();
    line(14.5, 17.5, 17.5, 17.5);
  } else { // plug
    line(12, 2, 12, 7); line(20, 2, 20, 7);
    x.beginPath(); x.moveTo(7.5, 7); x.lineTo(24.5, 7); x.lineTo(24.5, 11); x.arc(16, 11, 8.5, 0, Math.PI); x.closePath(); x.fill(); x.stroke();
    line(16, 19, 16, 22);
  }
  // the level bar
  rr(3, 25, 26, 6, 3); x.fillStyle = inks[2]; x.fill();
  if (!offline) { rr(3, 25, Math.max(6, 26 * Math.min(1, fill / 100)), 6, 3); x.fillStyle = color; x.fill(); }
  if (charging) {
    x.beginPath();
    [[25, 0.5], [19.5, 10], [23.5, 10], [22, 17], [29, 7], [25, 7]].forEach(([a, b], i) => (i ? x.lineTo(a, b) : x.moveTo(a, b)));
    x.closePath(); x.lineWidth = 2.2; x.strokeStyle = '#202020'; x.stroke(); x.fillStyle = color; x.fill();
  }
  x.restore();
}`;
const trayKindScript = (size, kind, fill, color, charging, offline, ink = INK.dark) => `
(() => {
  ${DRAW_TRAY_KIND}
  const c = document.createElement('canvas'); c.width = ${size}; c.height = ${size};
  drawTrayKind(c.getContext('2d'), ${size}, ${JSON.stringify(kind)}, ${fill}, ${JSON.stringify(color)}, ${charging}, ${offline}, ${JSON.stringify(ink)});
  return c.toDataURL('image/png');
})()
`;

function buildIco(pngBuffers) {
  // pngBuffers: array of { size, buffer }
  const count = pngBuffers.length;
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0);      // reserved
  header.writeUInt16LE(1, 2);      // type: icon
  header.writeUInt16LE(count, 4);  // image count

  const dir = Buffer.alloc(16 * count);
  let offset = 6 + 16 * count;
  pngBuffers.forEach((img, i) => {
    const b = i * 16;
    dir.writeUInt8(img.size >= 256 ? 0 : img.size, b + 0); // width
    dir.writeUInt8(img.size >= 256 ? 0 : img.size, b + 1); // height
    dir.writeUInt8(0, b + 2);   // palette
    dir.writeUInt8(0, b + 3);   // reserved
    dir.writeUInt16LE(1, b + 4);  // planes
    dir.writeUInt16LE(32, b + 6); // bpp
    dir.writeUInt32LE(img.buffer.length, b + 8);  // size of data
    dir.writeUInt32LE(offset, b + 12);            // offset
    offset += img.buffer.length;
  });

  return Buffer.concat([header, dir, ...pngBuffers.map((p) => p.buffer)]);
}

app.whenReady().then(async () => {
  const win = new BrowserWindow({ show: false, webPreferences: { offscreen: true } });
  await win.loadURL('data:text/html,<html><body></body></html>');

  const render = toDataUrl('image/png', fs.readFileSync(path.join(BRAND, 'watcher.png')));
  const mark = (size, mood) => toDataUrl('image/svg+xml', flat(size, mood));
  const pngs = [];
  for (const size of [16, 20, 24, 32]) pngs.push({ size, buffer: await raster(win, mark(size), size) });
  for (const size of [48, 64, 128, 256]) pngs.push({ size, buffer: await raster(win, render, size) });
  const big = pngs[pngs.length - 1].buffer;
  fs.writeFileSync(path.join(ASSETS, 'icon.png'), big);
  fs.writeFileSync(path.join(ASSETS, 'icon.ico'), buildIco(pngs));
  const RENDERER = path.join(__dirname, '..', 'src', 'renderer');
  fs.writeFileSync(path.join(RENDERER, 'watcher.png'), big);          // About page, empty state
  fs.writeFileSync(path.join(RENDERER, 'app-icon.png'), pngs[3].buffer); // title bar

  // --- Pre-render the system-tray battery glyphs to static PNGs (one per 5% bucket,
  // plus charging + offline). Rendering these once at build time means the running app
  // never touches a canvas / hidden window / per-update COM image for the tray, which was
  // crashing Windows' shell COM layer (combase.dll). At runtime tray.js just loads a file.
  const TRAY_DIR = path.join(ASSETS, 'tray');
  if (!fs.existsSync(TRAY_DIR)) fs.mkdirSync(TRAY_DIR, { recursive: true });
  const trayColor = (p) => ({ low: '#ff3b30', mid: '#ff9f0a', high: '#34c759' })[levelTone(p)];
  const variants = [];
  for (let p = 0; p <= 100; p += 5) variants.push({ file: `tray-${p}.png`, fill: p, color: trayColor(p), charging: false, offline: false });
  variants.push({ file: 'tray-charging.png', fill: 100, color: '#34c759', charging: true, offline: false });
  variants.push({ file: 'tray-offline.png', fill: 0, color: '#8e8e93', charging: false, offline: true });
  // assets/tray for a dark taskbar, assets/tray-light (dark ink) for a light one (issue #377).
  for (const [dir, ink] of [[TRAY_DIR, INK.dark], [path.join(ASSETS, 'tray-light'), INK.light]]) {
    if (!fs.existsSync(dir)) fs.mkdirSync(dir, { recursive: true });
    for (const v of variants) {
      const dataUrl = await win.webContents.executeJavaScript(trayDrawScript(32, v.fill, v.color, v.charging, v.offline, ink));
      fs.writeFileSync(path.join(dir, v.file), Buffer.from(dataUrl.split(',')[1], 'base64'));
    }
    // The same states with the device's type beside an upright battery (issues #213, #236), so
    // several per-device icons can be told apart: tray-mouse-55.png, tray-headset-charging.png, ...
    for (const kind of TRAY_KINDS) {
      for (const v of variants) {
        const dataUrl = await win.webContents.executeJavaScript(trayKindScript(32, kind, v.fill, v.color, v.charging, v.offline, ink));
        fs.writeFileSync(path.join(dir, v.file.replace(/^tray-/, `tray-${kind}-`)), Buffer.from(dataUrl.split(',')[1], 'base64'));
      }
    }
  }

  // The face in the tray: 16px plus an @2x file, which Windows picks up on scaled displays.
  for (const mood of ['full', 'low', 'sleep', 'charge']) {
    fs.writeFileSync(path.join(TRAY_DIR, `mood-${mood}.png`), await raster(win, mark(16, mood), 16));
    fs.writeFileSync(path.join(TRAY_DIR, `mood-${mood}@2x.png`), await raster(win, mark(32, mood), 32));
  }

  console.log(`Wrote assets/icon.png, icon.ico, renderer icons, and ${variants.length} tray glyphs + mood faces`);
  app.quit();
});

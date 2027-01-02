const { app, BrowserWindow, ipcMain, nativeTheme, Menu, shell, net, Notification, dialog } = require('electron');
const path = require('path');
const fs = require('fs');
const { autoUpdater } = require('electron-updater');
const msix = require('./msix');
const loginItem = require('./login-item');

// The Microsoft Store copy (an MSIX package): the Store updates it and its startup is a startup task.
const IS_STORE = msix.isStore();

// ---- Windows stability switches (must run before app 'ready') ----
// This app lives in the tray and hides/shows its window constantly. Chromium's native
// window-occlusion tracking is a well-known source of random access-violation crashes in
// exactly that scenario (seen here as faults in textinputframework.dll / combase.dll), so
// turn it off. Also drop GPU compositing to hardware only when available — a lightweight
// dashboard doesn't need it and it removes a whole class of driver-level crashes.
app.commandLine.appendSwitch('disable-features', 'CalculateNativeWinOcclusion');
app.disableHardwareAcceleration();

// ---- crash logging & resilience ----
// Everything the app logs (and any fatal error) goes to a file next to the settings so
// crashes leave a trail instead of a window that just vanishes.
const LOG_FILE = path.join(app.getPath('userData'), 'battery-hub.log');
// Keep the log from growing for ever: past 1 MB, keep the newest quarter.
try {
  if (fs.statSync(LOG_FILE).size > 1024 * 1024) {
    const text = fs.readFileSync(LOG_FILE, 'utf8');
    fs.writeFileSync(LOG_FILE, text.slice(text.indexOf('\n', text.length - 256 * 1024) + 1));
  }
} catch (_) {}
const printError = console.error.bind(console);
function logLine(tag, msg) {
  const line = `[${new Date().toISOString()}] ${tag} ${msg}\n`;
  try { fs.appendFileSync(LOG_FILE, line); } catch (_) {}
  if (tag === 'ERROR' || tag === 'FATAL') printError(line.trim());
}
// What the other modules report with console.error goes to the log too. A problem that comes back on
// every poll is written once in ten minutes, so it can't fill the file.
const SAME_ERROR_MS = 10 * 60 * 1000;
const loggedAt = new Map();
console.error = (...args) => {
  const text = args.map((a) => (a instanceof Error ? a.stack || a.message : String(a))).join(' ');
  const now = Date.now();
  if (now - (loggedAt.get(text) || -Infinity) < SAME_ERROR_MS) return;
  if (loggedAt.size > 200) loggedAt.clear();
  loggedAt.set(text, now);
  logLine('WARN', text);
  printError(text);
};
// A stray exception in a callback (a bad HID frame, a tray redraw race) must never take
// the whole app down — log it and keep running.
process.on('uncaughtException', (err) => logLine('FATAL', `uncaughtException: ${err && err.stack || err}`));
process.on('unhandledRejection', (reason) => logLine('ERROR', `unhandledRejection: ${reason && reason.stack || reason}`));

Menu.setApplicationMenu(null);
// Required on Windows for toast notifications to display. Without a registered Start-menu
// shortcut Windows shows this string as the toast's app name, so keep it human-readable.
// The Store copy already has the package's own id; another one would split it from its Start entry.
if (!IS_STORE) app.setAppUserModelId('Battery Hub');

const { detectDriver } = require('./hid/drivers');
const hidClient = require('./hid/hid-client');
const unconfirmed = require('./hid/unconfirmed');
// Single instance — a second launch just focuses the running window. Crucially we
// `return` here so a second instance does NOT run any of the setup below: otherwise it
// would briefly boot its own poller (fighting the primary for the mouse's exclusive HID
// handle) and tray before quitting — a race that can crash both. `return` is valid at the
// top level of a CommonJS module (Node wraps it in a function). It comes before the settings
// are opened, so only one copy of the app ever checks or repairs that file.
const gotLock = app.requestSingleInstanceLock();
if (!gotLock) {
  app.quit();
  return;
}

// A damaged settings file is set aside and the last good copy used (settings-file.js); without this
// the app never started again. One that can't be read at all is left alone: say so and stop.
const settingsFile = require('./settings-file');
const SETTINGS_FILE = path.join(app.getPath('userData'), 'battery-hub.json');
let settingsState;
try {
  settingsState = settingsFile.prepare(SETTINGS_FILE);
} catch (e) {
  logLine('FATAL', `settings file can't be read: ${e && e.message}`);
  dialog.showErrorBox('Battery Hub', `Battery Hub can't read its settings file, so it stopped to keep your settings safe.\n\n${SETTINGS_FILE}\n${e && e.message}\n\nAnother program may be using it. Try again in a moment.`);
  app.exit(1);
  return;
}
if (settingsState.kept) logLine('ERROR', `settings file was damaged (${settingsState.status}), kept as ${settingsState.kept}`);

const store = require('./store');
const poller = require('./poller');
const usbWatch = require('./usb-watch');
const tray = require('./tray');
const flyout = require('./flyout');
const system = require('./system-batteries');
const diagnostics = require('./diagnostics');
const notifier = require('./notifier');
const relay = require('./relay').create(store);
const { tr } = require('./lang');
const { offLabel } = require('../renderer/estimate'); // shared with the window, so the tray says the same

const ICON = path.join(__dirname, '..', '..', 'assets', 'icon.png');
let mainWindow = null;
// A window closed to the tray is kept for this long, so reopening it soon is instant, then freed:
// its page alone holds about 100 MB. Reopening after that rebuilds it in about half a second.
const FREE_WINDOW_MS = 30 * 1000;
let freeWindowTimer = null;
let downloadedUpdate = null; // told again to a rebuilt window, so its Restart & install still shows
let isQuitting = false;

app.on('second-instance', () => { if (app.isReady()) showWindow(); }); // a window can't be built before 'ready'

const windowColor = () => (nativeTheme.shouldUseDarkColors ? '#1f2226' : '#eceff0');

function applyTheme() {
  const theme = store.getSetting('theme') || 'system';
  nativeTheme.themeSource = theme; // 'system' | 'light' | 'dark'
  if (mainWindow && !mainWindow.isDestroyed()) mainWindow.setBackgroundColor(windowColor());
}

const loginItemOptions = () => ({
  // Run from source (electron.exe), Windows must also be told which app folder to open.
  baseArgs: app.isPackaged ? [] : [app.getAppPath()],
  startMinimized: !!store.getSetting('startMinimized'),
});

async function applyLoginItem() {
  if (IS_STORE) return applyStartupTask();
  loginItem.write(app, !!store.getSetting('launchAtLogin'), loginItemOptions());
}

// At a start: startup switched off (or on again) in Task Manager stays that way, and the app's switch
// shows it (login-item.js).
function syncLoginItem() {
  const want = !!store.getSetting('launchAtLogin');
  const on = loginItem.sync(app, want, loginItemOptions());
  if (on !== want) store.setSettings({ launchAtLogin: on });
}

// The Store copy starts with Windows through its startup task. The person can turn that off in Task
// Manager or Settings > Apps > Startup, and then only they can turn it back on there: the switch
// follows what Windows will really do, and points them there when asking was refused.
// Start minimized needs nothing here: a start with that setting on is a hidden start (whenReady).
async function applyStartupTask({ ask = true } = {}) {
  const want = !!store.getSetting('launchAtLogin');
  const result = await msix.startupTask(ask ? (want ? 'enable' : 'disable') : 'state');
  if (result.error) { logLine('ERROR', `startup task: ${result.error}`); return; }
  const on = msix.isOn(result.state);
  if (on !== want) store.setSettings({ launchAtLogin: on });
  if (ask && want && !on) {
    logLine('INFO', `startup task: Windows answered ${result.state}`);
    // Not awaited: the switch flips back at once, and the note stays open beside it.
    const parent = mainWindow && !mainWindow.isDestroyed() ? mainWindow : undefined;
    dialog.showMessageBox(parent, {
      type: 'info',
      message: tr('Windows has startup turned off for Battery Hub.'),
      detail: tr('Turn Battery Hub on in Windows Settings > Apps > Startup.'),
      buttons: [tr('Open Startup settings'), tr('Cancel')],
      defaultId: 0,
      cancelId: 1,
    }).then(({ response }) => { if (response === 0) shell.openExternal('ms-settings:startupapps'); });
  }
}

// The tray's devices from the readings the last run saved (see where the tray starts).
function seedTray() {
  for (const device of Object.values(store.getDevices())) {
    if (!device.hidden) pushTray(device);
  }
}

// Single place that fans a device update out to the UI, tray, and notifications.
function broadcast(deviceState) {
  if (mainWindow && !mainWindow.isDestroyed()) {
    mainWindow.webContents.send('battery-update', deviceState);
  }
  try { notifier.check(deviceState); } catch (e) { logLine('ERROR', `notifier failed: ${e && e.stack || e}`); }
  pushTray(deviceState);
}

// What the tray shows for one card: its icon, tooltip and menu.
function pushTray(deviceState) {
  if (store.getSetting('trayEnabled')) {
    const reading = deviceState.lastReading;
    try {
      tray.updateDevice(deviceState.id, {
        name: deviceState.customName || deviceState.product || 'Device',
        capacity: reading ? reading.capacity : null,
        charging: !!(reading && reading.charging) && deviceState.online !== false,
        offline: deviceState.online === false,
        offLabel: offLabel(deviceState),
        readAt: deviceState.lastReadingAt || null,
        product: deviceState.product,
        driverId: deviceState.driverId,
        customIcon: deviceState.customIcon,
        deviceType: deviceState.deviceType,
        order: deviceState.order,
      });
      flyout.update(tray.list());
    } catch (e) { logLine('ERROR', `tray update failed: ${e && e.stack || e}`); }
  }
}

const SETTINGS_BACKUP_EVERY_MS = 6 * 60 * 60 * 1000; // besides the copy each start makes

// The settings file was damaged at this start: say what happened. Whatever the alert settings say,
// because those may be the ones that were lost.
function tellSettingsState() {
  if (!settingsState.kept) return;
  notifier.post({
    title: 'Settings file was damaged',
    body: settingsState.status === 'restored'
      ? 'Battery Hub went back to its last good copy. The damaged file was kept.'
      : 'Battery Hub started with fresh settings, so add your devices again. The damaged file was kept.',
    icon: ICON,
  });
}

const STALE_CHECK_MS = 30 * 60 * 1000;

// Old reading alerts (notifier.checkStale), for every saved device. The device keeps which reading
// was alerted, so a restart doesn't repeat it.
function checkStaleReadings() {
  for (const device of Object.values(store.getDevices())) {
    try {
      const patch = notifier.checkStale(device);
      if (patch) store.upsertDevice(device.id, patch);
    } catch (e) { logLine('ERROR', `old reading check failed: ${e && e.message}`); }
  }
}

function restartPoller() {
  poller.restart(broadcast);
}

function showWindow() {
  clearTimeout(freeWindowTimer);
  if (!mainWindow || mainWindow.isDestroyed()) {
    createWindow(true);
    return;
  }
  if (mainWindow.isMinimized()) mainWindow.restore();
  mainWindow.show();
  mainWindow.focus();
}

// Windows ending the session (or the whole app being ended) stops the pages too: by the end of this
// delay the app itself is gone, so only a real crash gets a new window.
const REBUILD_DELAY_MS = 1000;
const REBUILD_LIMIT = 3;
const REBUILD_WINDOW_MS = 5 * 60 * 1000;
let rebuiltAt = [];

function createWindow(forceShow) {
  const startMinimized = !forceShow && (store.getSetting('startMinimized') || process.argv.includes('--hidden'));

  mainWindow = new BrowserWindow({
    width: 960,
    height: 660,
    minWidth: 720,
    minHeight: 500,
    show: false,
    // Solid on purpose. A see-through frameless window lets clicks and title-bar drags fall
    // through to whatever is behind it. Real glass is only on the tray flyout.
    backgroundColor: windowColor(),
    frame: false,
    titleBarStyle: 'hidden',
    icon: ICON,
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false,
    },
  });

  mainWindow.loadFile(path.join(__dirname, '..', 'renderer', 'index.html'));

  mainWindow.once('ready-to-show', () => {
    if (!startMinimized) mainWindow.show();
  });
  mainWindow.webContents.on('did-finish-load', () => {
    if (downloadedUpdate) mainWindow.webContents.send('update-event', downloadedUpdate);
  });
  const own = mainWindow;
  own.on('closed', () => { if (mainWindow === own) mainWindow = null; });

  // A window whose page crashed stays blank: build a new one if it was open. One closed to the tray is
  // only freed, and opening it builds it again. A page that keeps crashing is left alone.
  own.webContents.on('render-process-gone', () => setTimeout(() => {
    if (isQuitting || sessionEnding || own.isDestroyed()) return;
    const wasOpen = own.isVisible();
    const now = Date.now();
    rebuiltAt = rebuiltAt.filter((t) => now - t < REBUILD_WINDOW_MS);
    if (wasOpen && rebuiltAt.length >= REBUILD_LIMIT) return;
    const bounds = own.getBounds();
    own.destroy();
    if (!wasOpen) return;
    rebuiltAt.push(now);
    createWindow(true);
    mainWindow.setBounds(bounds);
  }, REBUILD_DELAY_MS));

  // Close-to-tray: hide instead of quitting, unless the user really quit. Blur first so no
  // text control still owns the Windows input (TSF) context when the window vanishes.
  mainWindow.on('close', (e) => {
    if (!isQuitting && store.getSetting('closeToTray') && store.getSetting('trayEnabled')) {
      e.preventDefault();
      try { if (!mainWindow.webContents.isDestroyed()) mainWindow.blurWebView(); } catch (_) {}
      mainWindow.hide();
      clearTimeout(freeWindowTimer);
      freeWindowTimer = setTimeout(() => {
        if (mainWindow && !mainWindow.isDestroyed() && !mainWindow.isVisible()) mainWindow.destroy();
      }, FREE_WINDOW_MS);
    } else if (!isQuitting) {
      // Not staying in the tray, so closing the window is quitting.
      quitApp();
    }
  });
}

function quitApp() {
  isQuitting = true;
  flyout.destroy();
  system.stopWatching();
  tray.hideAll();
  poller.stop();
  usbWatch.stop();
  hidClient.stop();
  app.quit();
}

// Surface renderer/GPU/utility process crashes so a blanked window leaves a trail. Not while Windows
// is ending the session (shutdown, restart, sign-out): it stops every process then, and those aren't
// crashes. The support check also skips a whole-app end it finds in the log (diagnostics.js).
// Only a window hears it, so every window listens (query-session-end comes first, but the end can still
// be called off after that one).
let sessionEnding = false;
app.on('browser-window-created', (e, win) => {
  win.on('session-end', () => {
    if (!sessionEnding) logLine('INFO', 'Windows is ending the session');
    sessionEnding = true;
  });
});
app.on('render-process-gone', (e, wc, details) => { if (!sessionEnding) logLine('FATAL', `render-process-gone: ${JSON.stringify(details)}`); });
// The app only ever shows its own pages, so nothing in a window may go to a website or open a new
// one. Links meant for the browser go through app:open-external.
app.on('web-contents-created', (e, contents) => {
  contents.on('will-navigate', (event) => event.preventDefault());
  contents.setWindowOpenHandler(() => ({ action: 'deny' }));
});

app.on('child-process-gone', (e, details) => { if (!sessionEnding) logLine('ERROR', `child-process-gone: ${JSON.stringify(details)}`); });

app.whenReady().then(() => {
  logLine('INFO', `app ready (v${app.getVersion()}) — logging to ${LOG_FILE}`);
  applyTheme();
  // The Store copy only reads its startup task here: Windows may have changed it since.
  if (IS_STORE) applyStartupTask({ ask: false });
  else syncLoginItem();
  // Opening the app (tray double-click or menu) closes the tray panel, which the first click opened.
  tray.setHandlers(() => { flyout.hide(); showWindow(); }, quitApp, (bounds) => flyout.toggle(bounds, tray.list()));
  tray.setShowType(store.getSetting('trayShowType'));
  tray.setSortMode(store.getSetting('sortMode'));
  tray.setMode(store.getSetting('trayMode'));
  // The tray starts on the readings the last run saved, instead of the app's own icon until this run's
  // first reading (issue #468). Not through broadcast(): an old reading must not raise an alert again.
  seedTray();
  if (store.getSetting('trayEnabled')) tray.start();
  tray.watchTaskbarTheme(nativeTheme);
  // The installer opens the window whatever the startup setting. Started hidden, there is no window
  // until it is opened from the tray.
  // Start minimized is about the start with Windows, which passes --hidden: opening the app by hand shows
  // the window. The Store's startup task can't pass anything, so there every start is a hidden one.
  // Without tray icons a hidden start would leave the app running with nothing to open it from.
  const startHidden = !process.argv.includes('--show') && store.getSetting('trayEnabled')
    && (process.argv.includes('--hidden') || (IS_STORE && store.getSetting('startMinimized')));
  if (!startHidden) createWindow(true);
  scheduleUpdateChecks();
  scheduleReplyChecks();
  poller.setCardsChangedHandler((droppedId) => {
    if (droppedId) {
      notifier.reset(droppedId);
      tray.removeDevice(droppedId);
      flyout.update(tray.list());
    }
    if (mainWindow && !mainWindow.isDestroyed()) mainWindow.webContents.send('devices-changed');
  });
  poller.start(broadcast);
  tellSettingsState();
  setInterval(() => {
    try { settingsFile.backup(SETTINGS_FILE); } catch (e) { logLine('ERROR', `settings copy failed: ${e && e.message}`); }
  }, SETTINGS_BACKUP_EVERY_MS);
  // Windows says when a HID device comes or goes: a device on its charging cable shows in seconds.
  usbWatch.start(() => poller.onUsbChange());
  // A device with no reading sends no updates, so its old reading alert is checked on a clock.
  checkStaleReadings();
  setInterval(checkStaleReadings, STALE_CHECK_MS);

  app.on('activate', () => {
    if (BrowserWindow.getAllWindows().length === 0) createWindow(true);
    else showWindow();
  });
});

app.on('window-all-closed', () => {
  // With close-to-tray the window hides rather than closes, so this only fires on a
  // real quit. Keep running on macOS convention; on Windows we quit.
  if (process.platform !== 'darwin' && isQuitting) app.quit();
});

app.on('before-quit', () => { isQuitting = true; });

// ---- IPC: devices ----

const SYSTEM_SOURCE = { bluetooth: 'Bluetooth', xinput: 'Xbox wireless', misiom: 'Misiom driver' };

// The device type a table entry knows, for devices the table reader reads (issue #499).
const tableKindOf = (d) => {
  const driver = detectDriver(d);
  if (driver && driver.id === 'razer') return require('./hid/drivers/razer').kindOf(d.productId);
  return driver && driver.id === 'tabled' ? require('./hid/drivers/table').iconKind(d) : null;
};

// A ROG receiver says what is on it only when asked (a keyboard or a mouse), so Add device asks the same
// read-only question the card will: the icon and the name are right from the start. Never fails.
async function receiverKind(d) {
  const rogOmni = require('./hid/drivers/rog-omni');
  if (!rogOmni.matches(d)) return null;
  try {
    await Promise.race([rogOmni.readBattery(d), new Promise((_, no) => setTimeout(() => no(new Error('slow')), 3000))]);
  } catch (_) { /* asleep or silent: the card learns it at its first reading */ }
  return rogOmni.onReceiver(d);
}

ipcMain.handle('devices:list-live', async () => {
  const [devices, systemDevices] = await Promise.all([hidClient.enumerate({ fresh: true }), system.scan()]);
  // A receiver split into its devices is offered as those devices, not as itself.
  const hid = (await Promise.all(devices.filter((d) => !d.expanded).map(async (d) => ({ d, named: await receiverKind(d) })))).map(({ d, named }) => ({
    id: d.id,
    serialNumber: d.serialNumber,
    vendorId: d.vendorId,
    productId: d.productId,
    product: (named && named.product) || d.product,
    manufacturer: d.manufacturer,
    channelCount: d.channels.length,
    suggestedDriver: detectDriver(d) ? detectDriver(d).id : null,
    ...((d.deviceType || (named && named.deviceType) || tableKindOf(d)) ? { deviceType: d.deviceType || (named && named.deviceType) || tableKindOf(d) } : {}), // a receiver's device, or what its table entry reads
  }));
  const fromWindows = systemDevices.map((d) => ({
    id: d.id,
    product: d.name,
    manufacturer: SYSTEM_SOURCE[d.kind],
    channelCount: 0,
    suggestedDriver: 'system',
    ...(d.type ? { deviceType: d.type } : {}), // what Windows made of it: keyboard or mouse
  }));
  // Supported devices first: nobody should have to hunt for them among hubs and receivers.
  return [...fromWindows, ...hid]
    .filter((d) => !poller.isClaimed(d))
    .sort((a, b) => Number(!!b.suggestedDriver) - Number(!!a.suggestedDriver));
});

ipcMain.handle('devices:list-saved', () => store.getDevices());

ipcMain.handle('devices:add', (evt, { id, driverId, profile, product, manufacturer, deviceType }) => {
  const saved = store.upsertDevice(id, {
    driverId, profile: profile || null, product, manufacturer, hidden: false,
    ...(deviceType ? { deviceType } : {}),
  });
  restartPoller();
  return saved;
});

ipcMain.handle('devices:remove', (evt, id) => {
  store.removeDevice(id);
  notifier.reset(id);
  tray.removeDevice(id);
  flyout.update(tray.list());
  restartPoller();
  return true;
});

// The tray icons and the flyout follow the cards' order.
ipcMain.handle('devices:reorder', (evt, ids) => {
  const saved = store.reorderDevices(ids);
  tray.setOrders(saved);
  flyout.update(tray.list());
  return saved;
});

ipcMain.handle('devices:rename', (evt, { id, name }) => {
  const clean = (name || '').trim();
  const saved = store.upsertDevice(id, { customName: clean || null });
  restartPoller();
  return saved;
});

// Custom device icon (null = fall back to the auto-derived icon). No poller restart is needed:
// the device's tray picture is switched straight away.
ipcMain.handle('devices:set-icon', (evt, { id, icon }) => {
  const saved = store.upsertDevice(id, { customIcon: icon || null });
  try { tray.setDeviceIcon(id, icon || null); flyout.update(tray.list()); } catch (e) { logLine('ERROR', `tray icon change failed: ${e && e.stack || e}`); }
  return saved;
});

// Old reading alert for one device: days its last reading may age (null = off, the default).
ipcMain.handle('devices:set-stale-alert', (evt, { id, days }) => {
  const saved = store.upsertDevice(id, { staleAlertDays: notifier.staleDaysOf(days) });
  checkStaleReadings();
  return saved;
});

// Low battery level for one device (null = use the level in Settings).
ipcMain.handle('devices:set-alert', (evt, { id, threshold }) => {
  const n = Number(threshold);
  const value = threshold == null || Number.isNaN(n) ? null : Math.max(5, Math.min(95, Math.round(n)));
  return store.upsertDevice(id, { alertThreshold: value });
});

// Hide a device without forgetting it: the poller skips hidden devices, so this also
// drops its tray icon and pending notification state. Unhiding restores all of it.
ipcMain.handle('devices:set-hidden', (evt, { id, hidden }) => {
  const saved = store.upsertDevice(id, { hidden: !!hidden });
  if (hidden) {
    notifier.reset(id);
    tray.removeDevice(id);
  }
  restartPoller();
  return saved;
});

// A Cancel can come while the device is still being looked up, before the scan itself exists, so
// it is remembered here as well as sent to the scan.
let captureCancelled = false;
ipcMain.handle('devices:capture', (evt, id) => poller.withPollingPaused(async () => {
  captureCancelled = false;
  const live = (await hidClient.enumerate()).find((d) => d.id === id);
  if (captureCancelled) return [];
  if (!live) throw new Error('device not connected');
  return hidClient.capture(live);
}));
ipcMain.handle('devices:cancel-capture', () => {
  captureCancelled = true;
  return hidClient.cancelCapture();
});

ipcMain.handle('devices:poll-now', async () => {
  const results = [];
  await poller.pollOnce((deviceState) => {
    results.push(deviceState);
    broadcast(deviceState);
  }, { force: true });
  return results;
});

// ---- IPC: settings ----

ipcMain.handle('settings:get', () => store.getSettings());

ipcMain.handle('settings:set', async (evt, patch) => {
  store.setSettings(patch);

  if ('theme' in patch) applyTheme();
  // Awaited: the Store copy's switch then shows what Windows answered (applyStartupTask).
  if ('launchAtLogin' in patch || (!IS_STORE && 'startMinimized' in patch)) await applyLoginItem();
  if ('pollIntervalSec' in patch) restartPoller();
  if ('notifyStale' in patch || 'notifyStaleDays' in patch) checkStaleReadings();
  if ('trayEnabled' in patch && !patch.trayEnabled) tray.hideAll();
  if ('trayEnabled' in patch && patch.trayEnabled) { tray.start(); restartPoller(); }
  if ('trayShowType' in patch) tray.setShowType(patch.trayShowType);
  if ('sortMode' in patch) {
    tray.setSortMode(patch.sortMode);
    flyout.update(tray.list());
  }
  if ('trayMode' in patch) tray.setMode(patch.trayMode); // draws nothing while the tray is off

  return store.getSettings();
});

// ---- IPC: in-app auto-update (electron-updater) ----
// Downloads the update in the background (differential via blockmap — not the whole exe)
// straight from the public GitHub release, then installs it on restart.

autoUpdater.autoDownload = true;           // start downloading as soon as an update is found
autoUpdater.autoInstallOnAppQuit = true;   // also install silently if the user just quits
autoUpdater.logger = { info: (m) => logLine('INFO', `updater: ${m}`), warn: (m) => logLine('INFO', `updater: ${m}`), error: (m) => logLine('ERROR', `updater: ${m}`), debug: () => {} };

function sendUpdate(payload) {
  if (payload.status === 'downloaded') downloadedUpdate = payload;
  if (mainWindow && !mainWindow.isDestroyed()) mainWindow.webContents.send('update-event', payload);
}

autoUpdater.on('checking-for-update', () => sendUpdate({ status: 'checking' }));
autoUpdater.on('update-available', (info) => sendUpdate({ status: 'available', version: info && info.version }));
autoUpdater.on('update-not-available', () => sendUpdate({ status: 'not-available', version: app.getVersion() }));
autoUpdater.on('download-progress', (p) => sendUpdate({ status: 'downloading', percent: Math.round(p.percent || 0) }));
autoUpdater.on('update-downloaded', (info) => sendUpdate({ status: 'downloaded', version: info && info.version }));
autoUpdater.on('error', (err) => sendUpdate({ status: 'error', message: (err && err.message) || String(err) }));

ipcMain.handle('app:version', () => app.getVersion());

const supportDeps = () => ({
  root: app.getAppPath(),
  packaged: app.isPackaged,
  store: IS_STORE,
  version: app.getVersion(),
  userData: app.getPath('userData'),
  logFile: LOG_FILE,
  fetcher: net.fetch,
  enumerate: hidClient.enumerate,
  windowsSelfTest: system.selfTest,
  devices: store.getDevices(),
  reported: store.getSetting('reportedDevices') || {},
});

// Remembers that this PC opened a report on a piece of hardware, so it isn't sent again.
ipcMain.handle('support:mark-reported', (evt, hardware) => {
  if (typeof hardware !== 'string' || !/^[0-9A-F]{4}:[0-9A-F]{4}$/.test(hardware)) return;
  store.setSettings({ reportedDevices: { ...(store.getSetting('reportedDevices') || {}), [hardware]: Date.now() } });
});

// "It works": opens the filled-in form, and remembers the device so the card doesn't come back.
// A built-in device nobody has confirmed on hardware yet: its card asks whether the level is right.
ipcMain.handle('support:is-unconfirmed', (evt, id) => unconfirmed.isUnconfirmed(id));

ipcMain.handle('support:works-report', async (evt, id) => {
  const device = store.getDevices()[id];
  if (!device) throw new Error('This device is no longer saved');
  const live = await hidClient.enumerate().catch(() => []);
  const capacity = device.lastReading ? device.lastReading.capacity : null;
  const result = diagnostics.worksReport(supportDeps(), { ...device, capacity }, live.find((d) => d.id === id));
  store.setSettings({ confirmedDevices: { ...(store.getSetting('confirmedDevices') || {}), [id]: Date.now() } });
  return result;
});

ipcMain.handle('support:run', () => diagnostics.runChecks(supportDeps()));

// Reports sent without a GitHub account (relay.js): sending, the list with its replies, answering.
ipcMain.handle('support:relay-available', () => relay.available());
ipcMain.handle('support:send-direct', (evt, form, hardware) => {
  if (!form || typeof form !== 'object' || !form.fields) throw new Error('Nothing to send');
  return relay.send(form, hardware);
});
ipcMain.handle('support:my-reports', () => relay.list());
ipcMain.handle('support:reply', (evt, number, text) => relay.reply(Number(number), String(text || '')));

// A reply to a report sent from here: a notification that opens the window on Your reports.
const REPLY_FIRST_CHECK_MS = 2 * 60 * 1000;
const REPLY_CHECK_EVERY_MS = 3 * 60 * 60 * 1000;
function scheduleReplyChecks() {
  if (!relay.available()) return;
  const check = () => relay.checkReplies((report) => {
    if (!store.getSetting('notifyEnabled')) return;
    const note = new Notification({ title: tr('New reply to your report'), body: `#${report.number} ${report.title}`, icon: ICON });
    note.on('click', () => { showWindow(); if (mainWindow) mainWindow.webContents.send('show-my-reports'); });
    note.show();
  }).catch((e) => logLine('INFO', `relay: reply check failed: ${e && e.message}`));
  setTimeout(check, REPLY_FIRST_CHECK_MS);
  setInterval(check, REPLY_CHECK_EVERY_MS);
}

ipcMain.handle('support:device-report', async (evt, request) => {
  const live = await hidClient.enumerate().catch(() => []);
  return diagnostics.deviceReport(supportDeps(), request, live.find((d) => d.id === request.id));
});

// The app itself looks for updates: a copy that starts hidden and lives in the tray has no window to
// ask for it. Shortly after start, then a few times a day.
const UPDATE_FIRST_CHECK_MS = 60 * 1000;
const UPDATE_CHECK_EVERY_MS = 6 * 60 * 60 * 1000;
function scheduleUpdateChecks() {
  if (!app.isPackaged || IS_STORE) return; // the Store updates its copy
  // Once an update is downloaded there is nothing more to find, and a later check that fails
  // offline would hide the Restart and install button.
  const check = () => downloadedUpdate ? null : autoUpdater.checkForUpdates().catch((e) => logLine('INFO', `updater: check failed: ${e && e.message}`));
  setTimeout(check, UPDATE_FIRST_CHECK_MS);
  setInterval(check, UPDATE_CHECK_EVERY_MS);
}

ipcMain.handle('app:check-updates', async () => {
  if (!app.isPackaged) return { status: 'dev', version: app.getVersion() };
  if (IS_STORE) return { status: 'store', version: app.getVersion() };
  // Already downloaded: another check could only hide its Restart and install button (a window asks for
  // one each time it opens, and offline it fails).
  if (downloadedUpdate) { sendUpdate(downloadedUpdate); return { ...downloadedUpdate }; }
  try {
    await autoUpdater.checkForUpdates(); // progress/results arrive via the 'update-event' channel
    return { status: 'checking', version: app.getVersion() };
  } catch (e) {
    return { status: 'error', message: e.message, version: app.getVersion() };
  }
});

ipcMain.handle('app:install-update', () => {
  if (IS_STORE) return;
  isQuitting = true;
  setImmediate(() => autoUpdater.quitAndInstall());
});

ipcMain.handle('app:open-external', (evt, url) => {
  if (/^https:\/\//i.test(url)) return shell.openExternal(url);
});

// ---- IPC: window controls ----

ipcMain.on('window:minimize', () => {
  if (mainWindow && !mainWindow.isDestroyed()) mainWindow.minimize();
});
ipcMain.on('window:close', () => {
  if (mainWindow && !mainWindow.isDestroyed()) mainWindow.close();
});
ipcMain.on('app:quit', () => quitApp());

// ---- IPC: tray flyout ----

ipcMain.handle('flyout:data', () => flyout.current());
ipcMain.on('flyout:hide', () => flyout.hide());

// ---- IPC: personal test tools ----
// local-tools.js is git-ignored, so this does nothing in a release.

let localTools = null;
try { localTools = require('./local-tools'); } catch (_) {}
ipcMain.handle('local-tools:list', () => (localTools ? localTools.list() : null));
ipcMain.on('local-tools:run', (evt, id) => { if (localTools) localTools.run(id); });
ipcMain.on('flyout:open-app', () => {
  flyout.hide();
  showWindow();
});

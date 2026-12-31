// The main process's side of following the receiver of an 8BitDo Ultimate 2.4G (hid/drivers/ultimate-24g.js).
//
// The reader process notices by itself when the controller is switched on or off, so its card is read again right
// then, instead of at the next poll or device list. It also notices what the device list can't tell while the
// controller is on, the path of its receiver, which is kept with the card for the next start.
//
// While the controller is off the reader holds the receiver, and as long as it is held Windows can't see the
// controller. So whichever way the app ends, and before the PC sleeps, the reader lets go of it first. An app that
// is killed can't; then the receiver is let go when Battery Hub next runs, or by plugging it in again.
const { app, BaseWindow, powerMonitor } = require('electron');
const hidClient = require('./hid/hid-client');
const poller = require('./poller');
const store = require('./store');

const DRIVER = 'ultimate24g';
const SESSION_END_MS = 400;
const AGAIN_MS = 2000;
const TIMES = 5;
let win = null;

const cards = () => Object.values(store.getDevices()).filter((c) => !c.hidden && c.driverId === DRIVER);

async function readNow(onUpdate) {
  for (let left = TIMES; left > 0; left--) {
    // A poll that is running may be past the card already.
    await poller.withPollingPaused(async () => {});
    await poller.pollOnce(onUpdate, { only: cards().map((c) => c.id) });
    // Windows takes a moment to list a controller that has just come on, and a list made in between has neither
    // it nor its receiver.
    if (!cards().some((c) => c.lastError === 'not connected')) return;
    await new Promise((r) => setTimeout(r, AGAIN_MS));
  }
}

function start(onUpdate, logLine) {
  const known = cards().find((c) => c.receiverPath);
  if (known) hidClient.setReceiver(known.receiverPath);

  hidClient.onController(({ watching, receiver, news, log }) => {
    if (log) logLine('INFO', `controller: ${log}`);
    if (watching) waitForSessionEnd();
    if (receiver) {
      for (const card of cards()) if (card.receiverPath !== receiver) store.upsertDevice(card.id, { receiverPath: receiver });
    }
    if (news) readNow(onUpdate).catch((e) => logLine('ERROR', `controller: its card could not be read: ${e && e.message}`));
  });

  app.on('will-quit', (e) => {
    if (!hidClient.isWatching()) return;
    e.preventDefault();
    hidClient.letGo().then(() => app.quit());
  });
  powerMonitor.on('suspend', () => hidClient.letGo()); // the next poll starts over
}

// Nothing is quit when Windows shuts down, restarts or signs the person out: it only tells the windows, and in the
// tray there may be none. So there is one for this, never shown, once there is something to let go.
function waitForSessionEnd() {
  if (win || process.platform !== 'win32') return;
  win = new BaseWindow({ show: false, skipTaskbar: true });
  win.on('query-session-end', () => hidClient.letGo());
  win.on('session-end', () => {
    if (!hidClient.isWatching()) return;
    hidClient.letGo();
    // Windows may end the app as soon as this returns, so it stays here while the reader does it.
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, SESSION_END_MS);
  });
}

module.exports = { start };

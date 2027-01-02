const { driverById, detectDriver } = require('./hid/drivers');
const { identityOf, sameMaker, routesOf, planMerges, planReceiverMoves, planSerialMoves } = require('./identity');
const cable = require('./hid/cable');
const system = require('./system-batteries');
const hidClient = require('./hid/hid-client');
const monitor = require('./monitor');
const store = require('./store');
const { pushHistory, isFalseZero, withoutFalseZeros } = require('./history');
const { isExpectedFailure } = require('./diagnostics');

// What drivers throw when a receiver or dongle reports the device itself is switched off.
const TURNED_OFF = /\bis off$/i;
// What they throw when a receiver or dongle got no answer from the device. Only a device that has
// answered before counts as off: one that never has may not speak the protocol at all.
const NOT_ANSWERING = /\bis not answering$/i;
// Mice and keyboards nap shortly after the last touch, and the receiver then answers as it does for a
// switched-off one. Measured on a VXE R1 Pro against the pointer: it naps about 10 s after the mouse
// stops, and from about 30 s it gives the very same answers as when it is switched off. So one that
// answered within this long is taken to be napping and keeps its normal look; after it, it really is
// asleep or off. Headsets don't nap, so their off counts straight away.
const NAP_MS = 2 * 60 * 1000;
// While a device naps it is looked at this often instead of once a poll, so any moment of use is
// seen and a mouse that is in use, with pauses, doesn't drift into looking away.
const NAP_RECHECK_MS = 15 * 1000;
let napTimer = null;
const FORCE_WAIT_MS = 15000;

const isAwayMessage = (message) => TURNED_OFF.test(message) || NOT_ANSWERING.test(message);

// True when the device's receiver or dongle says it isn't there and that should show on its card.
function isAway(message, lastReadingAt, now = Date.now()) {
  if (!TURNED_OFF.test(message) && !(NOT_ANSWERING.test(message) && lastReadingAt)) return false;
  if (/^headset\b/i.test(message)) return true;
  return !lastReadingAt || now - lastReadingAt >= NAP_MS;
}

// True when the receiver says the device isn't there but it answered recently enough to be napping.
function isNapping(message, lastReadingAt, now = Date.now()) {
  return isAwayMessage(message) && !isAway(message, lastReadingAt, now) && !!lastReadingAt && now - lastReadingAt < NAP_MS;
}

// A device shown as away stays that way until it answers: a read that just timed out says nothing new,
// and a receiver busy trying to reach a sleeping mouse can make the odd read end that way.
function stillAway(saved, message) {
  return saved.online === false && isAwayMessage(saved.lastError || '') && /timeout|timed out/i.test(message);
}

let timer = null;
let polling = false; // guard: HID channels allow only one opener at a time, so never
                     // let an interval tick and a manual Refresh poll overlap.
let holds = 0;       // something else needs the devices to itself (a calibration scan)

// Short in-memory history of recent capacity readings per device, used to infer
// charging for devices that don't expose a hardware charging flag: a battery that
// climbs by at least two points within the window, and hasn't gone down since, is
// being charged. One point up is often just noise (40, 39, 40). A rise across a long
// silence (the device was off or asleep) or a big jump in one step is a battery
// recovering after rest or a reconnect, not charging, so either starts over. So does any drop: a level
// that settles again after a recovery (55, 60, 59, 59) would otherwise stay "charging" for the rest of
// the window. Levels that only come
// in coarse steps (an Xbox controller's 5, 35, 65, 100; Bluetooth devices that count in tens) move
// by a whole step at a time, so a step between two such levels isn't a jump.
const trend = new Map(); // id -> { c, at }[] (most recent last)
const TREND_WINDOW_MS = 30 * 60 * 1000;
const TREND_GAP_MS = 20 * 60 * 1000;
const TREND_MAX_STEP = 5;
const TREND_MIN_RISE = 2;

function inferCharging(id, capacity, now = Date.now()) {
  let history = trend.get(id) || [];
  const prev = history[history.length - 1];
  const step = prev ? Math.abs(capacity - prev.c) : 0;
  const coarse = prev && capacity % 5 === 0 && prev.c % 5 === 0;
  if (prev && (capacity < prev.c || now - prev.at > TREND_GAP_MS || (step > TREND_MAX_STEP && !coarse))) history = [];
  history = history.filter((r) => now - r.at <= TREND_WINDOW_MS);
  history.push({ c: capacity, at: now });
  trend.set(id, history);
  if (history.length < 2) return false;
  const last = history[history.length - 1].c;
  return last - history[0].c >= TREND_MIN_RISE && last >= history[history.length - 2].c;
}

// A guessed "charging" can't outlive the readings it came from: when the device goes off,
// comes back, or the app starts again, it is cleared until new readings show a climb.
function clearGuessedCharging(id) {
  trend.delete(id);
  const cfg = store.getDevices()[id];
  if (cfg && cfg.lastReading && cfg.lastReading.charging) {
    store.upsertDevice(id, { lastReading: { ...cfg.lastReading, charging: false } });
  }
}

// The device on its charging cable, under its own wired id (see hid/cable.js): read there. A known
// cable id is taken as it answers, and counts as charging unless the device says otherwise or is
// full; an id that may be the receiver's is only taken when it says it is charging.
async function readOnCable(card, members) {
  for (const member of members) {
    if (!member.driverId) continue;
    try {
      const reading = await hidClient.readBattery(member.driverId, { ...member.device, savedAs: card.id }, null);
      if (member.family.cable === true) {
        const charging = reading.charging === null || reading.charging === undefined ? reading.capacity < 100 : reading.charging;
        return { reading: { ...reading, charging } };
      }
      if (reading.charging === true) return { reading };
    } catch (_) {
      // Not readable on its cable: the card's own connection may still answer.
    }
  }
  return { pluggedIn: members.some((m) => m.family.cable === true && !m.family.manyModels) };
}

// Cards that came back online without a level yet: their next reading still has the time they were off
// before it (commitReading). A headset says it is on before it sends its level, and a first read can fail.
const backWithoutLevel = new Set();
function noteComingBack(id) {
  if ((store.getDevices()[id] || {}).online === false) backWithoutLevel.add(id);
}

// On its cable with no level to be had there or from its receiver: the last level, charging.
function commitPluggedIn(id, onUpdate) {
  if (!isTracked(id)) return;
  noteComingBack(id);
  trend.delete(id);
  const cfg = store.getDevices()[id];
  const last = cfg.lastReading;
  const patch = last
    ? { lastReading: { ...last, charging: last.capacity < 100 }, online: true, lastError: null, failedReads: 0 }
    : { online: true, lastError: 'charging on its cable', failedReads: 0 };
  store.upsertDevice(id, patch);
  onUpdate({ ...cfg, ...patch });
}

// A read can take seconds, so the user may remove or hide a device while one is in flight.
// Writing the late result back would resurrect a removed device as a ghost entry, or put a
// hidden device's tray icon back.
function isTracked(id) {
  const cfg = store.getDevices()[id];
  return !!cfg && !cfg.hidden;
}

const UNKNOWN_GAP_MS = 30 * 60 * 1000;
const readThisRun = new Set();

// A 0 % straight after a clearly higher level is a receiver answering for a device that is asleep or off
// (history.js): the read then counts as "is off". A card left on such a 0 % by an older version gets its
// last real level back.
function offInsteadOfZero(id, reading) {
  const cfg = store.getDevices()[id];
  if (!cfg || !reading || reading.capacity !== 0) return null;
  const history = withoutFalseZeros(cfg.history);
  const saved = cfg.lastReading && { c: cfg.lastReading.capacity, t: cfg.lastReadingAt };
  const last = history[history.length - 1] || saved;
  if (!isFalseZero(last, reading.capacity, reading.charging === true)) return null;
  if (saved && saved.c === 0) {
    store.upsertDevice(id, { history, lastReading: { ...cfg.lastReading, capacity: last.c, charging: false }, lastReadingAt: last.t });
  }
  return new Error(`${cfg.deviceType || 'device'} is off`);
}

// Persist a fresh reading and push it to the renderer. Shared by the poll path and
// the event-driven monitor path.
function commitReading(id, reading, onUpdate) {
  if (!isTracked(id)) return;
  const charging = reading.charging === null || reading.charging === undefined
    ? inferCharging(id, reading.capacity)
    : reading.charging;
  const cfg = store.getDevices()[id] || { id };
  const now = Date.now();
  // Off or gone since the last point. While Battery Hub itself wasn't running nobody knows, so a long
  // gap before the first reading of a run counts the same.
  const last = (cfg.history || [])[(cfg.history || []).length - 1];
  const away = cfg.online === false || backWithoutLevel.has(id) || (!readThisRun.has(id) && !!last && now - last.t > UNKNOWN_GAP_MS);
  readThisRun.add(id);
  backWithoutLevel.delete(id);
  const patch = {
    lastReading: { ...reading, charging },
    lastReadingAt: now,
    lastError: null,
    failedReads: 0,
    online: true,
    history: pushHistory(cfg.history, reading.capacity, charging, now, away),
  };
  store.upsertDevice(id, patch);
  onUpdate({ ...cfg, ...patch });
}

// Run fn with polling held off, after any poll already in flight has finished. A poll during
// a calibration scan would swallow the frames the scan is listening for.
async function withPollingPaused(fn) {
  holds += 1;
  try {
    while (polling) await new Promise((r) => setTimeout(r, 50));
    return await fn();
  } finally {
    holds -= 1;
  }
}

let systemScan = null; // a Refresh's Windows scan, while it runs

async function pollOnce(onUpdate, { force = false, only = null } = {}) {
  // A refresh the user asked for waits its turn; a routine poll just skips this round.
  for (let waited = 0; force && polling && waited < FORCE_WAIT_MS; waited += 50) await new Promise((r) => setTimeout(r, 50));
  if (polling || holds > 0) return;
  polling = true;
  try {
    if (force) {
      invalidateLiveCache(); // manual Refresh always re-scans USB
      // The Windows and Bluetooth scan can take several seconds; device reads don't need it, so it
      // runs alongside them and only the cards read through Windows wait for it.
      systemScan = system.scan().catch(() => {});
    }
    await pollAllDevices(onUpdate, only);
    if (systemScan) await systemScan;
  } finally {
    systemScan = null;
    polling = false;
    if (usbChanged) {
      usbChanged = false;
      setTimeout(onUsbChange, 0);
    }
  }
}

// Looks at napping devices again soon. Only while the regular polling runs, and only one at a time.
function scheduleNapCheck(onUpdate, ids) {
  if (!timer || !ids.length) return;
  clearTimeout(napTimer);
  napTimer = setTimeout(() => {
    napTimer = null;
    pollOnce(onUpdate, { only: ids }).catch((e) => console.error('nap check failed:', e && e.stack || e));
  }, NAP_RECHECK_MS);
}

// Headsets on their USB cable (only the MCHOSE V9 Turbo+ is known to say so): its reader reports
// "cable" while that device is there, and the dongle's "off" means nothing then.
const headsetOnCable = new Set();

function onHeadsetStatus(id, state, onUpdate) {
  if (!isTracked(id)) return;
  if (state === 'cable') headsetOnCable.add(id);
  if (state === 'uncabled') headsetOnCable.delete(id);
  if (headsetOnCable.has(id)) {
    commitPluggedIn(id, onUpdate);
    return;
  }
  // This headset never says it is charging; the guess starts over whenever it comes and goes.
  if (state === 'connected' || state === 'disconnected' || state === 'off' || state === 'uncabled') clearGuessedCharging(id);
  let patch;
  if (state === 'connected') {
    patch = { online: true };
    if (store.getDevices()[id].lastError === 'not connected') patch.lastError = null;
  } else if (state === 'disconnected') patch = { online: false, lastError: 'not connected' };
  else if (state === 'off') patch = { online: false, lastError: 'headset is off' };
  else if (state === 'python-missing') patch = { online: true, lastError: 'needs Python + hid module' };
  else patch = { online: true };
  if (patch.online) noteComingBack(id);
  store.upsertDevice(id, patch);
  onUpdate({ ...store.getDevices()[id] });
}

// A level from a headset on its cable: charging unless full.
function onHeadsetReading(id, reading, onUpdate) {
  const onCable = headsetOnCable.has(id);
  if (!onCable && offInsteadOfZero(id, reading)) return; // its own off message says the rest
  commitReading(id, onCable ? { ...reading, charging: reading.capacity < 100 } : reading, onUpdate);
}

// Enumerating every HID device (HID.devices()) is one of the most crash-prone node-hid
// calls on Windows, so we don't re-scan USB every poll. A device's channel paths are
// stable while it stays plugged in, so we cache the scan and only refresh it periodically
// or when a read fails (which is when a path may have changed — e.g. the mouse switching
// to its wired charging identity).
const LIVE_TTL_MS = 5 * 60 * 1000;
let liveCache = null;
let liveCacheAt = 0;
let wantFresh = false; // a manual Refresh also asks receivers for their pairings again

async function getLiveDevices(force) {
  if (!force && liveCache && (Date.now() - liveCacheAt) < LIVE_TTL_MS) return liveCache;
  const fresh = wantFresh;
  wantFresh = false;
  try {
    liveCache = await hidClient.enumerate({ fresh });
  } catch (e) {
    wantFresh = wantFresh || fresh; // still owed to the next list
    throw e;
  }
  liveCacheAt = Date.now();
  return liveCache;
}
function invalidateLiveCache() { liveCache = null; wantFresh = true; identifyFailedAt.clear(); }

// Resolve a pollable device to a reading. Tries the exact saved id plus any live sibling
// the same driver recognises (the mouse's wired charging identity), reading each until one
// answers. Returns { status: 'ok'|'no-candidates'|'stale'|'error', ... }.
async function attemptRead(cfg, driver, liveList) {
  const exact = liveList.find((d) => d.id === cfg.id);
  // A sibling is from the same maker and isn't another card's device.
  const vendorId = exact ? exact.vendorId : Number(String(cfg.id).split(':')[0]);
  const claimed = new Set(Object.values(store.getDevices()).filter((c) => c.id !== cfg.id).flatMap((c) => routesOf(c).map((r) => r.id)));
  const siblings = driver.hasWiredIdentity
    ? liveList.filter((d) => d.id !== cfg.id && d.vendorId === vendorId && !claimed.has(d.id) && driver.matches(d))
    : [];
  const candidates = [exact, ...siblings].filter(Boolean);
  if (candidates.length === 0) return { status: 'no-candidates' };

  let lastError = null;
  for (const candidate of candidates) {
    try {
      // A sibling is read for this card, so the driver is told which card it stands in for.
      const device = candidate === exact ? candidate : { ...candidate, savedAs: cfg.id };
      const reading = await hidClient.readBattery(cfg.driverId, device, cfg.profile);
      return { status: 'ok', reading };
    } catch (e) {
      lastError = e;
      // A card made with Set up keeps its own profile. When that read fails and Battery Hub has since
      // learned to read the device itself, its own reader gets a turn (issue #413: a Rapoo MT760PRO card
      // from Set up kept timing out after the built-in reader for it came out).
      const builtIn = cfg.driverId === 'generic' ? detectDriver(candidate) : null;
      if (builtIn) {
        try {
          return { status: 'ok', reading: await hidClient.readBattery(builtIn.id, candidate, null) };
        } catch (e2) {
          lastError = e2;
        }
      }
    }
  }
  // Couldn't reach the device at the path we cached: unplugged, or moved to another port.
  const stale = /cannot open|could not read|could not (get|send) feature report/i.test(lastError.message);
  return { status: stale ? 'stale' : 'error', error: lastError };
}

const identities = new Map(); // live device -> identity it reported, which needs a device read
// live device -> when identify last went unanswered. Asked again after LIVE_TTL_MS, or on a manual
// Refresh: a sleeping device would otherwise hold up every poll for its timeouts.
const identifyFailedAt = new Map();
let onCardsChanged = () => {};
const setCardsChangedHandler = (fn) => { onCardsChanged = fn; };

async function identityOfLive(device, driver) {
  const known = identityOf(device);
  if (known || !driver.needsIdentify) return known;
  const key = `${device.id}|${device.channels[0].path}`;
  if (identities.has(key)) return identities.get(key);
  const failedAt = identifyFailedAt.get(key);
  const since = failedAt === undefined ? Infinity : Date.now() - failedAt;
  if (since >= 0 && since < LIVE_TTL_MS) return null;
  try {
    identities.set(key, await hidClient.identify(driver.id, device));
    identifyFailedAt.delete(key);
  } catch (e) {
    // A device that refused has answered: asking again gets the same answer. Except HID++ 2.0
    // error 8 (busy), which passes: that waits like a timeout. A refusal outlasts a Refresh.
    if (/^device refused/.test(e.message) && !/\(error 8\)$/.test(e.message)) identities.set(key, null);
    else identifyFailedAt.set(key, Date.now());
  }
  return identities.get(key) ?? null;
}

// Everything connected right now that can be read, as routes.
async function liveRoutes(live) {
  const routes = [];
  for (const device of live) {
    const driver = detectDriver(device);
    if (driver) routes.push({ id: device.id, driverId: driver.id, profile: null, identity: await identityOfLive(device, driver) });
  }
  for (const found of system.list()) routes.push({ id: found.id, driverId: 'system', profile: null, identity: identityOf(found) });
  return routes;
}

// Keeps one card per physical device: joins cards that turn out to be the same device, and
// attaches a new connection (plugging in the cable) to the card it belongs to.
async function reconcile(live) {
  let changed = false;
  for (const { from, to } of planReceiverMoves(store.getDevices(), live)) {
    // The receiver's serial says nothing about which device this is, so its identity stays behind.
    store.moveDevice(from.id, to.id, { product: to.product, identity: null });
    trend.delete(from.id);
    onCardsChanged(from.id);
    changed = true;
  }
  for (const { from, to } of planSerialMoves(store.getDevices(), live)) {
    store.moveDevice(from.id, to.id, {});
    trend.delete(from.id);
    onCardsChanged(from.id);
    changed = true;
  }
  const routes = await liveRoutes(live);
  for (const route of routes) {
    if (route.identity && store.getDevices()[route.id]) store.upsertDevice(route.id, { identity: route.identity });
  }
  for (const { keep, drop } of planMerges(store.getDevices())) {
    for (const card of drop) {
      store.mergeDevices(keep.id, card.id);
      trend.delete(card.id);
      onCardsChanged(card.id);
      changed = true;
    }
  }
  const claimed = new Set(Object.values(store.getDevices()).flatMap((c) => routesOf(c).map((r) => r.id)));
  for (const route of routes) {
    if (!route.identity || claimed.has(route.id)) continue;
    const card = Object.values(store.getDevices()).find((c) => identityOf(c) === route.identity && sameMaker(c, route));
    if (!card) continue;
    const { identity, ...link } = route;
    store.upsertDevice(card.id, { links: [...(card.links || []), link] });
    claimed.add(route.id);
    changed = true;
  }
  if (changed) onCardsChanged(null);
}

// True for a connected device that already belongs to a card, so Add device can leave it out.
function isClaimed(device) {
  const cards = Object.values(store.getDevices());
  if (cards.some((c) => routesOf(c).some((r) => r.id === device.id))) return true;
  // A card's device on its cable, or a chip that comes with its receiver: part of that card. Add
  // device lists short entries without collections, with the driver already worked out; never let
  // this check take the list down.
  try {
    const driverId = device.suggestedDriver !== undefined ? device.suggestedDriver
      : Array.isArray(device.channels) ? (detectDriver(device) || {}).id || null : null;
    if (cable.belongsToCard(device, driverId, cards)) return true;
  } catch (e) {
    console.error('cable check failed:', e && e.message);
  }
  const identity = identityOf(device);
  return !!identity && cards.some((c) => identityOf(c) === identity && sameMaker(c, device));
}

// Windows-reported batteries come from a watcher that keeps running.
function readWindowsRoute(route) {
  // No scan yet, or none lately (the watcher hung or was stopped): the card keeps its last level with
  // that level's age, instead of an old scan passed on as a new reading.
  if (!system.hasScanned()) return { status: 'pending' };
  const found = system.get(route.id);
  if (found && found.connected) return { status: 'ok', reading: { capacity: found.capacity, charging: typeof found.charging === 'boolean' ? found.charging : null } };
  return { status: 'no-candidates', remembered: found ? found.capacity : null };
}


async function pollAllDevices(onUpdate, only = null) {
  // Windows not listing USB devices says nothing about the ones it reads itself (Bluetooth, Xbox) or a
  // headset with its own reader, so those are still read. A card read over USB keeps what it shows.
  let live = [];
  let usbListed = true;
  try {
    live = await getLiveDevices(false);
  } catch (e) {
    usbListed = false;
    console.error('listing USB devices failed:', e && e.message);
  }
  if (usbListed) await reconcile(live);
  // A card saved as "Unknown device" takes the name the device list now gives it (Razer ids, #336).
  const before = store.getDevices();
  for (const d of live) {
    if (before[d.id] && before[d.id].product === 'Unknown device' && d.product !== 'Unknown device') store.upsertDevice(d.id, { product: d.product });
  }
  const saved = store.getDevices();
  const usesWindows = Object.values(saved).some((c) => !c.hidden && routesOf(c).some((r) => system.isSystemId(r.id)));
  // The Bluetooth LE devices saved cards read directly: only those are asked on the reader's timer.
  const bleMacs = [...new Set(Object.values(saved).filter((c) => !c.hidden)
    .flatMap((c) => routesOf(c).map((r) => (/^ble:([0-9A-F]{12})$/i.exec(r.id) || [])[1]).filter(Boolean)))]
    .map((mac) => mac.toUpperCase()).sort();
  if (usesWindows) system.startWatching({ ble: bleMacs });
  else system.stopWatching();
  let rescannedThisPoll = false; // force at most one fresh USB scan per poll
  const withDrivers = (list) => list.map((device) => ({ device, driverId: (detectDriver(device) || {}).id || null }));
  let liveDrivers = withDrivers(live);
  const napping = [];

  const away = (card) => card.online === false || !!card.lastError;
  const order = Object.keys(saved).sort((a, b) => Number(away(saved[a])) - Number(away(saved[b])));
  for (const id of order) {
    if (only && !only.includes(id)) continue;
    const cfg = saved[id];
    if (!isTracked(id)) continue;
    const routes = routesOf(cfg);

    // Event-driven devices (headset): a long-lived subprocess owns the connection and
    // pushes readings on its own schedule (self-manages connect/disconnect), so we just
    // make sure it's running and reflect the last known state — no on-demand poll.
    if (routes.length === 1 && driverById(cfg.driverId).eventDriven) {
      if (!monitor.isActive(id)) {
        clearGuessedCharging(id); // a "charging" saved before the app started is only an old guess
        headsetOnCable.delete(id); // a new reader says "cable" again if it still is
        monitor.start(
          id,
          (reading) => onHeadsetReading(id, reading, onUpdate),
          (state) => onHeadsetStatus(id, state, onUpdate)
        );
      }
      const dev = store.getDevices()[id];
      if (!dev.lastReading && !dev.lastError) {
        const patch = { online: true, lastError: 'waiting for headset update' };
        store.upsertDevice(id, patch);
        onUpdate({ ...store.getDevices()[id] });
      } else {
        onUpdate({ ...dev });
      }
      continue;
    }

    // On its charging cable the device shows up under its own wired id, and its receiver may say it
    // is off or keep repeating an old level: the cable is read first, and the card shows it charging.
    const members = cable.cableMembers(cfg, Object.values(store.getDevices()), liveDrivers);
    let pluggedIn = false;
    if (members.length) {
      const viaCable = await readOnCable(cfg, members);
      if (viaCable.reading) {
        commitReading(id, viaCable.reading, onUpdate);
        continue;
      }
      pluggedIn = viaCable.pluggedIn;
    }

    // Try each connection, best first, until one answers.
    let result = null;
    let skippedUsb = false; // a connection of this card could not be looked at
    for (const route of routes) {
      let attempt;
      if (!usbListed && !system.isSystemId(route.id)) { skippedUsb = true; continue; }
      if (system.isSystemId(route.id)) {
        if (systemScan) await systemScan;
        attempt = readWindowsRoute(route);
        // A card added before Windows' device type was read gets it now (issue #378); a type the
        // owner picked by hand (customIcon) still wins in the icon.
        const found = system.get(route.id);
        if (attempt.status === 'ok' && found && found.type && !cfg.deviceType) {
          store.upsertDevice(id, { deviceType: found.type });
          cfg.deviceType = found.type;
        }
      } else {
        const driver = driverById(route.driverId);
        const target = { ...cfg, ...route, profile: route.profile };
        // Poll-based devices (mouse, calibrated generic). Try the cached USB scan first; if the
        // device can't be found or read, the cache may be stale (device reconnected, or the
        // mouse switched to its wired charging identity), so refresh the scan once and retry.
        attempt = await attemptRead(target, driver, live);
        // Only re-scan when the device is MISSING from the cache or its cached path no longer
        // works (it may have reconnected or switched to its wired charging identity). A read
        // 'error' means we found it but it didn't answer (e.g. the mouse is asleep) — re-scanning
        // wouldn't help and would defeat the cache every poll, so we leave it and keep the
        // last-known value.
        if ((attempt.status === 'no-candidates' || attempt.status === 'stale') && !rescannedThisPoll) {
          rescannedThisPoll = true;
          try {
            live = await getLiveDevices(true);
            liveDrivers = withDrivers(live);
          } catch (e) {
            usbListed = false;
            skippedUsb = true;
            console.error('listing USB devices failed:', e && e.message);
            continue;
          }
          attempt = await attemptRead(target, driver, live);
        }
      }
      // A card the table reader reads gets the type its entry knows (issue #499: a keyboard on a "2.4G"
      // dongle showed the plug icon); a type already set, or an icon picked by hand, still wins.
      if (attempt.status === 'ok' && ['tabled', 'razer'].includes(route.driverId) && !cfg.deviceType) {
        const liveDevice = live.find((d) => d.id === route.id);
        const kind = liveDevice && (route.driverId === 'razer' ? require('./hid/drivers/razer').kindOf(liveDevice.productId) : require('./hid/drivers/table').iconKind(liveDevice));
        if (kind) { store.upsertDevice(id, { deviceType: kind }); cfg.deviceType = kind; }
      }
      // A keyboard read on a ROG receiver: the card is that keyboard, not "ROG Speednova 8K Receiver".
      if (attempt.status === 'ok' && ['rog-omni', 'tabled'].includes(route.driverId)) {
        const named = require('./hid/drivers/rog-omni').onReceiver(live.find((d) => d.id === route.id));
        if (named) {
          const patch = {};
          if (!cfg.deviceType) patch.deviceType = named.deviceType;
          if (named.product && /receiver/i.test(cfg.product || '')) patch.product = named.product;
          if (Object.keys(patch).length) { store.upsertDevice(id, patch); Object.assign(cfg, patch); }
        }
      }
      if (attempt.status === 'ok') { result = attempt; break; }
      // "Found it but it didn't answer" says more than "isn't there".
      if (!result || result.status === 'no-candidates') result = { ...result, ...attempt };
    }

    if (skippedUsb && (!result || !['ok', 'pending'].includes(result.status))) continue; // not known, so nothing changes
    if (result.status === 'pending') { sawPending = true; continue; } // the first Windows scan is still running
    if (pluggedIn) {
      // On its cable: charging unless full, whatever its receiver says.
      if (result.status === 'ok') commitReading(id, { ...result.reading, charging: result.reading.charging === true || result.reading.capacity < 100 }, onUpdate);
      else commitPluggedIn(id, onUpdate);
      continue;
    }
    const off = result.status === 'ok' && offInsteadOfZero(id, result.reading);
    if (off) result = { status: 'error', error: off };
    if (result.status === 'ok') {
      commitReading(id, result.reading, onUpdate);
    } else if (!isTracked(id)) {
      trend.delete(id);
    } else if (result.status === 'no-candidates') {
      trend.delete(id);
      // Windows remembers the last level of a sleeping device: better than an empty card.
      if (typeof result.remembered === 'number' && !store.getDevices()[id].lastReading) {
        commitReading(id, { capacity: result.remembered, charging: false }, () => {});
      }
      const patch = { lastError: 'not connected', online: false };
      store.upsertDevice(id, patch);
      onUpdate({ ...store.getDevices()[id] });
    } else if (isAway(result.error.message, store.getDevices()[id].lastReadingAt)) {
      // Its receiver or dongle is there but the device isn't: off, or asleep for a long while.
      trend.delete(id);
      store.upsertDevice(id, { lastError: result.error.message, online: false, failedReads: 0 });
      onUpdate({ ...store.getDevices()[id] });
    } else if (stillAway(store.getDevices()[id], result.error.message)) {
      onUpdate({ ...store.getDevices()[id] });
    } else {
      // A "charging" saved before the app started: the cable may be long gone, and only a reading can tell.
      if (!readThisRun.has(id)) clearGuessedCharging(id);
      const saved = store.getDevices()[id];
      const expected = isExpectedFailure(result.error.message, Boolean(saved.lastReadingAt));
      const patch = { lastError: result.error.message, online: true, failedReads: expected ? 0 : (saved.failedReads || 0) + 1 };
      // A device whose receiver gives no level at all: an old reading (the 1EA7 link flag read as a
      // percent before 2.1.0) would only mislead.
      if (/ no battery level /.test(result.error.message) && saved.lastReading) {
        trend.delete(id);
        Object.assign(patch, { lastReading: null, lastReadingAt: null });
      }
      noteComingBack(id);
      store.upsertDevice(id, patch);
      onUpdate({ ...store.getDevices()[id] });
      if (isNapping(result.error.message, saved.lastReadingAt)) napping.push(id);
    }
  }
  scheduleNapCheck(onUpdate, napping);
}

// A HID device came or went (usb-watch.js): scan USB again and read the cards now, so a device
// switching to its charging cable shows in seconds. A poll already running is followed by another.
// A device that keeps coming and going (some Bluetooth mice) is read at most this often for it.
const USB_POLL_GAP_MS = 5000;
let pollUpdate = null;
let usbChanged = false;
let lastUsbPoll = 0;
let usbTimer = null;
function onUsbChange() {
  liveCache = null;
  if (!timer || !pollUpdate) return;
  if (polling || holds > 0) { usbChanged = true; return; }
  const wait = lastUsbPoll + USB_POLL_GAP_MS - Date.now();
  if (wait > 0) {
    if (!usbTimer) usbTimer = setTimeout(() => { usbTimer = null; onUsbChange(); }, wait);
    return;
  }
  lastUsbPoll = Date.now();
  pollOnce(pollUpdate).catch((e) => console.error('poll after a USB change failed:', e && e.stack || e));
}

// A card read through Windows waits for Windows' first device scan, which a start's first poll usually
// beats; then it would wait a whole poll interval for its first reading (issue #468). So while a poll
// finds such a card waiting, it is read again a few seconds later, a bounded number of times.
const PENDING_RETRY_MS = 3000;
const PENDING_RETRIES = 10;
let sawPending = false;
let pendingLeft = 0;
let pendingTimer = null;

function start(onUpdate) {
  stop();
  pollUpdate = onUpdate;
  const intervalMs = Math.max(10, store.getPollIntervalSec()) * 1000;
  // A rejection here must never bubble up as an unhandledRejection (modern Node treats
  // that as fatal and would kill the whole app). Swallow + log; the next tick retries.
  const safePoll = () => {
    sawPending = false;
    return pollOnce(onUpdate)
      .catch((e) => console.error('poll cycle failed:', e && e.stack || e))
      .then(() => {
        if (!sawPending || !timer || pendingLeft <= 0 || pendingTimer) return;
        pendingLeft -= 1;
        pendingTimer = setTimeout(() => { pendingTimer = null; if (timer) safePoll(); }, PENDING_RETRY_MS);
        pendingTimer.unref?.();
      });
  };
  pendingLeft = PENDING_RETRIES;
  safePoll();
  timer = setInterval(safePoll, intervalMs);
}

function stop() {
  if (timer) clearInterval(timer);
  timer = null;
  clearTimeout(pendingTimer);
  pendingTimer = null;
  pendingLeft = 0;
  clearTimeout(usbTimer);
  usbTimer = null;
  clearTimeout(napTimer);
  napTimer = null;
  monitor.stopAll();
}

function restart(onUpdate) {
  start(onUpdate);
}

module.exports = { start, stop, restart, pollOnce, onUsbChange, withPollingPaused, isClaimed, setCardsChangedHandler, isAway, isNapping, inferCharging };

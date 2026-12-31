// When a Rainy75 may be asked for its battery level over the air. While it answers it sends no keys, and an answer
// that gets lost can hold them up for a second or two (hid/drivers/rainy75.js). No level is worth that in the middle
// of a game, so it is asked
//
//   - when nobody has touched the PC's keyboard or mouse for two minutes, but before the keyboard dozes off, three
//     minutes after the last key. After an answer not again for hours;
//   - after a Refresh, because somebody wants to know now: as soon as they have taken their hands off keyboard and
//     mouse for two seconds, and only within ten seconds. A keyboard that was just added counts as one too.
//
// The rest of the time the card shows the last level and how old it is.
//
// The keyboard this was tried on answers the first request while it is awake. Issue #407 measured one that takes a
// request only in short windows (0.2 s wide, 1.2 s apart, three of them every 5.2 s), so a silent one is asked again,
// TRIES times at most. The steps are longer than a lost answer can hold the keys up. So whoever comes back gets a key
// through in between, and then nothing more is sent: that the PC sees no input is no proof that nobody is typing.
const { powerMonitor } = require('electron');
const hidClient = require('./hid/hid-client');
const poller = require('./poller');
const store = require('./store');
const { routesOf } = require('./identity');

const MINUTE = 60 * 1000;
const LOOK_MS = 5000;
const ALONE_S = 120;
const DOZES_S = 170;
const TRIES = 8;
const STEP_MS = 3000;
const REST_MS = 240 * MINUTE; // after an answer
const SHORT_REST_MS = 60 * MINUTE; // while it charges, or when it is getting low
const LOW = 30;
const SILENT_MS = [10 * MINUTE, 20 * MINUTE, 40 * MINUTE, 60 * MINUTE]; // after staying silent once, twice, ...
const GAP_MS = MINUTE; // from one time to the next

const WANTED_MS = 10 * 1000;
const HANDS_OFF_S = 2;
const LOOK_NOW_MS = 500;
const STILL_NEW_MS = 30 * MINUTE; // a Refresh leaves a level alone that is no older than this

const DONGLE = /^12815:20616:/; // 320f:5088

let update = () => {};
let log = () => {};
let askedAt = 0;
let notBefore = 0;
let silent = 0; // times in a row without an answer
let asking = false;
let wantedUntil = 0;
let quick = null;
const met = new Set(); // cards that never had a level and were asked for one

const findCard = () => Object.values(store.getDevices())
  .find((c) => !c.hidden && c.online !== false && routesOf(c).some((r) => DONGLE.test(r.id)));
// Since then, or for ever when the clock was set back meanwhile.
const since = (then, now) => (then && then <= now ? now - then : Infinity);

function secondsAlone() {
  try { return powerMonitor.getSystemIdleTime(); } catch (_) { return 0; }
}

function look() {
  const card = findCard();
  const now = Date.now();
  if (!card || asking || since(askedAt, now) < GAP_MS) return;
  if (!card.lastReadingAt && !met.has(card.id)) { met.add(card.id); want(now); }
  const alone = secondsAlone();
  if (now < wantedUntil) {
    if (alone >= HANDS_OFF_S) ask(card, alone, 'after a Refresh');
    return;
  }
  const { capacity = 100, charging = false } = card.lastReading || {};
  const rest = charging || capacity <= LOW ? SHORT_REST_MS : REST_MS;
  if (now < notBefore || since(card.lastReadingAt, now) < rest) return;
  if (alone >= ALONE_S && alone < DOZES_S) ask(card, alone, 'in a break');
}

function want(now) {
  wantedUntil = now + WANTED_MS;
  clearInterval(quick);
  quick = setInterval(() => {
    if (Date.now() < wantedUntil) look(); else clearInterval(quick);
  }, LOOK_NOW_MS);
}

async function ask(card, alone, why) {
  asking = true;
  wantedUntil = 0;
  const from = Date.now();
  // With nobody there the idle time grows with the clock.
  const cameBack = () => secondsAlone() + 1 < alone + Math.floor((Date.now() - from) / 1000);
  let answer = null;
  let said = 'no answer';
  let times = 0;
  try {
    while (!answer && times < TRIES) {
      if (times) {
        await new Promise((r) => setTimeout(r, askedAt + STEP_MS - Date.now()));
        if (cameBack() || (findCard() || {}).id !== card.id) break;
      }
      askedAt = Date.now();
      times += 1;
      answer = await hidClient.askKeyboard();
    }
    if (answer) said = answer.noLevel ? 'its firmware has no level to give' : `${answer.capacity} %${answer.charging ? ', charging' : ''}`;
  } catch (e) { said = `failed: ${e.message}`; }
  silent = answer ? 0 : silent + 1;
  notBefore = Date.now() + (answer ? SHORT_REST_MS : SILENT_MS[Math.min(silent, SILENT_MS.length) - 1]);
  if (answer && answer.noLevel) notBefore = Date.now() + REST_MS;
  asking = false;
  log('INFO', `keyboard: asked ${times === 1 ? 'once' : `${times} times`} ${why}, PC untouched for ${alone} s: ${said} (${Date.now() - from} ms)`);
  if (!answer) return;
  // The next poll takes the answer to the card (rainy75.js). A poll that is running now may be past it already.
  await poller.withPollingPaused(async () => {});
  await poller.pollOnce(update, { only: [card.id] });
}

// The Refresh button.
function refresh() {
  const card = findCard();
  const now = Date.now();
  if (card && since(card.lastReadingAt, now) >= STILL_NEW_MS) want(now);
}

function start(onUpdate, logLine) {
  update = onUpdate;
  log = logLine;
  setInterval(look, LOOK_MS);
}

module.exports = { start, refresh };

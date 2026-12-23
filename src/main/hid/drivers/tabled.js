// Runs the devices described in table.js.
//
// A step is a request and a parser. By default the request is written as an output report and the
// answer read from input reports (exchange). A step can say otherwise:
//   via: 'feature'        sends the request (if any) as a feature report, then reads feature report
//                         `reportId` (`length` bytes) up to `tries` times, `wait` ms apart
//   via: 'feature-input'  sends the request as a feature report, then reads input reports
//   via: 'listen'         asks nothing: the newest report the device sent by itself since the last read, else
//                         one that comes within `timeoutMs`
//   noReply: true         writes the request and waits `wait` ms: a setup frame with nothing to read
//   request               may be a function, for a frame that changes every time (a sequence number);
//                         it may return null to skip the step (an earlier step already has the level)
//   reportIds             report ids to put in the request's first byte, tried in turn while Windows
//                         refuses the write ("Cannot write"): for a vendor whose own app takes the id
//                         from the collection's report descriptor, which the scans don't show. The id
//                         Windows took is tried first next time.
//   optional: true        the step may stay unanswered or be refused: what the other steps read still counts,
//                         and an "off" it answers after the level is known doesn't undo that level
//   againMs               asks again that often while it waits for the answer
//   silentIsOff: true     no answer means the device is off, so no other collection is asked for it
// An entry's fallbackSteps run when its steps got no answer at all: a second framing for a device
// whose sources disagree. With fallbackOnRefusal they also run when Windows refuses the request
// ("Cannot write", or "could not send feature report"), e.g. a report id the collection doesn't have.
const { exchange } = require('./exchange');
const session = require('../session');
const table = require('./table');

const READ_SLICE_MS = 100;
const REFUSED = /cannot write|could not (send|get) feature report/i; // node-hid's words
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// The collections a table entry names, in the order named (a list is tried rule by rule); with
// none named, every vendor collection is a candidate.
function channelsFor(logicalDevice, entry) {
  const rules = entry.channel ? [].concat(entry.channel) : null;
  if (!rules) return logicalDevice.channels.filter((c) => c.usagePage >= 0xff00);
  // usage: null asks for the collection Windows gives no usage for; path: a pattern for the Windows
  // device path (its "mi_03&col03" part), as some vendors' own apps pick their collections.
  const fits = (rule, c) => (rule.usagePage === undefined || c.usagePage === rule.usagePage)
    && (rule.usage === undefined || (rule.usage === null ? c.usage == null : c.usage === rule.usage))
    && (rule.interface === undefined || c.interface === rule.interface)
    && (rule.path === undefined || rule.path.test(String(c.path || '')));
  const found = [];
  for (const rule of rules) for (const c of logicalDevice.channels) if (fits(rule, c) && !found.includes(c)) found.push(c);
  return found;
}

function matches(logicalDevice) {
  const entry = table.find(logicalDevice);
  return !!entry && channelsFor(logicalDevice, entry).length > 0;
}

async function featureRead(channel, step, request, accept) {
  let dev = await session.acquire(channel.path);
  if (request) await session.sendFeatureReport(channel.path, dev, request);
  // hidapi hands the buffer size to Windows unpadded, and Windows wants at least the collection's
  // feature report length: a bigger buffer is fine for most devices and only the report's own bytes
  // come back. Some receivers refuse any buffer but their own length (the Redragon M602-KS receiver
  // 258a:002f answers a scan only at 8 bytes, issue #271), so a refused padded read is asked again
  // at the step's own length.
  let length = Math.max(step.length || 0, 65);
  for (let i = 0; i < (step.tries || 4); i++) {
    await sleep(step.wait ?? 50);
    let frame;
    try {
      frame = await session.getFeatureReport(channel.path, dev, step.reportId, length);
    } catch (e) {
      if (!step.length || length === step.length) throw e;
      length = step.length;
      dev = await session.acquire(channel.path);
      if (request) {
        // a request made fresh each time (the Delux M800's sequence number must change) is made again
        const again = typeof step.request === 'function' ? step.request() || request : request;
        await session.sendFeatureReport(channel.path, dev, again);
        await sleep(step.wait ?? 50);
      }
      frame = await session.getFeatureReport(channel.path, dev, step.reportId, length);
    }
    const result = accept(frame);
    if (result !== null && result !== undefined) return result;
  }
  throw new Error('timeout waiting for battery response');
}

async function featureThenInput(channel, step, request, accept) {
  const dev = await session.acquire(channel.path);
  await session.readQueued(channel.path, dev); // a late reply to an old request is stale
  await session.sendFeatureReport(channel.path, dev, request);
  const deadline = Date.now() + (step.timeoutMs || 1500);
  while (Date.now() < deadline) {
    const frame = await session.read(channel.path, dev, READ_SLICE_MS);
    if (frame.length === 0) continue;
    const result = accept(frame);
    if (result !== null && result !== undefined) return result;
  }
  throw new Error('timeout waiting for battery response');
}

const takenReportId = new Map(); // collection path -> the report id Windows took a write with
async function exchangeTryingIds(channel, step, request, accept) {
  const known = takenReportId.get(channel.path);
  const ids = known === undefined ? step.reportIds : [known, ...step.reportIds.filter((id) => id !== known)];
  for (let i = 0; i < ids.length; i++) {
    try {
      const result = await exchange(channel, [ids[i], ...request.slice(1)], accept, step.timeoutMs);
      takenReportId.set(channel.path, ids[i]);
      return result;
    } catch (e) {
      const refused = /cannot write/i.test(e.message);
      if (!refused) takenReportId.set(channel.path, ids[i]); // written, just no answer
      if (!refused || i === ids.length - 1) throw e;
    }
  }
  throw new Error('Cannot write: no report id was taken');
}

const WAITING = 'waiting for the device to send its level'; // not a failure: it sends one now and then
async function listen(channel, step, accept) {
  const dev = await session.acquire(channel.path);
  const queued = (await session.readQueued(channel.path, dev)).map(accept).filter(Boolean);
  if (queued.length) return queued[queued.length - 1];
  const deadline = Date.now() + (step.timeoutMs || 1500);
  while (Date.now() < deadline) {
    const result = accept(await session.read(channel.path, dev, READ_SLICE_MS));
    if (result) return result;
  }
  throw new Error(WAITING);
}

async function runStep(channel, step, productId, reading) {
  const request = typeof step.request === 'function' ? step.request(reading) : step.request;
  if (request === null) return {}; // a step the earlier ones made needless
  const accept = (frame) => step.parse(frame, productId, reading);
  if (step.via === 'listen') return listen(channel, step, accept);
  if (step.via === 'feature') return featureRead(channel, step, request, accept);
  if (step.via === 'feature-input') return featureThenInput(channel, step, request, accept);
  if (step.reportIds) return exchangeTryingIds(channel, step, request, accept);
  if (step.noReply) {
    const dev = await session.acquire(channel.path);
    await session.write(channel.path, dev, request);
    await sleep(step.wait ?? 50);
    return {};
  }
  return exchange(channel, request, accept, step.timeoutMs, step.againMs);
}

async function runSteps(channel, entry, steps, productId) {
  const reading = { charging: null };
  for (const step of steps) {
    let part;
    try {
      part = await runStep(channel, step, productId, reading);
    } catch (e) {
      if (step.silentIsOff && /^timeout/.test(e.message)) throw new Error(`${entry.kind} is off`);
      if (!step.optional) throw e;
      part = {};
    }
    if (part.offline && step.optional && typeof reading.capacity === 'number') continue;
    if (part.offline) throw new Error(`${entry.kind} is off`);
    Object.assign(reading, part);
  }
  if (typeof reading.capacity !== 'number') throw new Error('waiting for device to report');
  // a step may pass something to the next (a key starting with _); it isn't part of the reading
  for (const key of Object.keys(reading)) if (key.startsWith('_')) delete reading[key];
  return reading;
}

async function readChannel(channel, entry, productId) {
  const own = entry.stepsOn && entry.stepsOn[channel.usagePage]; // a collection the maker reads another way
  if (own) return runSteps(channel, entry, own, productId);
  try {
    return await runSteps(channel, entry, entry.steps, productId);
  } catch (e) {
    const refused = entry.fallbackOnRefusal && REFUSED.test(e.message);
    if (!entry.fallbackSteps || !(refused || /^timeout/.test(e.message))) throw e;
    return runSteps(channel, entry, entry.fallbackSteps, productId);
  }
}

// An entry's wake: a request a silent receiver needs before it answers (HECATE's ED 01), sent to its own
// collection when nothing answered, at most once per WAKE_COOLDOWN_MS for each collection, and then the
// read is tried once more.
const WAKE_COOLDOWN_MS = 5 * 60 * 1000;
const lastWake = new Map();
async function wake(logicalDevice, entry) {
  const [channel] = channelsFor(logicalDevice, { channel: entry.wake.channel });
  if (!channel || Date.now() - (lastWake.get(channel.path) || 0) < WAKE_COOLDOWN_MS) return false;
  lastWake.set(channel.path, Date.now());
  try {
    const dev = await session.acquire(channel.path);
    await session.write(channel.path, dev, entry.wake.request);
  } catch (_) {
    return false;
  }
  await sleep(entry.wake.waitMs ?? 200);
  return true;
}

async function readBattery(logicalDevice) {
  // Cards for HS6209 receivers (1EA7 and others) saved while the table read them have their own driver now.
  const hs6209 = require('./hs6209');
  if (hs6209.matches(logicalDevice)) return hs6209.readBattery(logicalDevice);
  // The same for ASUS's SPEEDNOVA receiver, which can hold a keyboard as well as a mouse.
  const rogOmni = require('./rog-omni');
  if (rogOmni.matches(logicalDevice)) return rogOmni.readBattery(logicalDevice);
  const entry = table.find(logicalDevice);
  if (!entry) throw new Error('unsupported device');
  let lastError = new Error('no command channel');
  let silent = false;
  for (let attempt = 0; attempt < 2; attempt++) {
    for (const channel of channelsFor(logicalDevice, entry)) {
      try {
        return await readChannel(channel, entry, logicalDevice.productId);
      } catch (e) {
        lastError = e;
        if (/^timeout/.test(e.message)) silent = true;
        // the dongle answered (off, or no level to give): no other channel will do better
        if (/ is off$| no battery level /.test(e.message)) break;
      }
    }
    if (attempt > 0 || !silent || !entry.wake || / is off$| no battery level /.test(lastError.message)) break;
    if (!(await wake(logicalDevice, entry))) break;
  }
  // Several of these protocols have no "off" answer: the dongle just stays silent, which
  // HeadsetControl and rivalcfg both read as the device being unavailable.
  if (silent && !entry.wired && !/ is off$| no battery level /.test(lastError.message)) throw new Error(`${entry.kind} is not answering`);
  throw lastError;
}

module.exports = { id: 'tabled', matches, readBattery, channelsFor, runSteps, WAKE_COOLDOWN_MS, lastWake };

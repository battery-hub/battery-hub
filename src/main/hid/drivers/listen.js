// Hears every collection a device's frame can arrive on. A receiver can list the same page and usage twice, and
// the mouse then sends on either one, so listening only on the first can stay silent for good (Rapoo's 185a in
// HaloBattery; the VT9 PRO 4K's receiver in issue #466, where a scan, which hears every channel, had the frame).
const session = require('../session');

// The first channel has to open; the others are extra.
async function open(channels) {
  const [first, ...rest] = channels;
  const heard = [{ path: first.path, dev: await session.acquire(first.path) }];
  for (const c of rest) {
    if (heard.some((h) => h.path === c.path)) continue;
    try { heard.push({ path: c.path, dev: await session.acquire(c.path) }); } catch { /* the first one is enough */ }
  }
  return heard;
}

// Runs fn on each collection. One that fails is left out from then on; when none is left, its error is thrown.
async function each(heard, fn) {
  for (const h of [...heard]) {
    try {
      const result = await fn(h);
      if (result) return result;
    } catch (e) {
      if (heard.length === 1) throw e;
      heard.splice(heard.indexOf(h), 1);
    }
  }
  return null;
}

// The newest reading among the frames waiting since the last poll, or null. All are emptied, and the first
// collection with a reading counts: next() stops at the first one, so the other's copy can be a poll old.
async function queued(heard, parse) {
  let latest = null;
  await each(heard, async ({ path, dev }) => {
    let own = null;
    for (const frame of await session.readQueued(path, dev)) own = parse(frame) || own;
    latest = latest || own;
  });
  return latest;
}

// One round over all of them, sliceMs in total. The first reading, or null.
function next(heard, parse, sliceMs = 100) {
  const wait = Math.max(10, Math.round(sliceMs / heard.length));
  return each(heard, async ({ path, dev }) => parse(await session.read(path, dev, wait)));
}

module.exports = { open, queued, next };

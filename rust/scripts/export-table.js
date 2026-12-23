'use strict';
// Writes what the Electron app's device table (src/main/hid/drivers/table.js) says, as JSON, for the
// Rust test drivers::table::tests::the_table_is_the_electron_apps to compare with the Rust table.
// Run it with every port of a table change:
//   node rust/scripts/export-table.js "<the Electron app's folder>/src/main/hid/drivers/table.js"
const fs = require('node:fs');
const path = require('node:path');

const file = path.resolve(process.argv[2] || path.join(__dirname, '../../src/main/hid/drivers/table.js'));
const { DEVICES } = require(file);

// A pattern as Rust writes it: /x/i is (?i)x, and "\/" needs no escape there.
const pattern = (re) => (re ? (re.flags.includes('i') ? '(?i)' : '') + re.source.replace(/\\\//g, '/') : null);
const list = (x) => (x == null ? null : Array.isArray(x) ? x : [x]);

const rule = (r) => ({
  page: r.usagePage ?? null,
  // node-hid leaves a usage of 0 out, so 0 can only mean the collection without one
  usage: r.usage === undefined ? 'any' : r.usage || 'none',
  interface: r.interface ?? null,
  path: pattern(r.path),
});

// A request made for each read is compared by what it gives before anything was read, unless that
// changes from one call to the next (a sequence number).
function request(q) {
  if (q == null) return null;
  if (typeof q !== 'function') return Array.from(q);
  try {
    const [a, b] = [q({}), q({})].map((r) => (r == null ? null : Array.from(r)));
    if (a === null) return 'skipped';
    return JSON.stringify(a) === JSON.stringify(b) ? a : 'changes';
  } catch { return 'changes'; }
}

const step = (s) => ({
  via: s.via || 'exchange',
  request: request(s.request),
  noReply: !!s.noReply,
  reportId: s.reportId || 0,
  reportIds: list(s.reportIds),
  length: s.length || 0,
  wait: s.wait ?? 50,
  tries: s.tries || 4,
  timeout: s.timeoutMs || 1500,
  optional: !!s.optional,
  again: s.againMs ?? null,
  silentIsOff: !!s.silentIsOff,
});

const out = DEVICES.map((e) => ({
  name: e.name,
  family: e.family ?? null,
  kind: e.kind,
  vendorId: e.vendorId,
  productIds: e.productIds,
  product: pattern(e.product),
  wired: !!e.wired,
  manyModels: !!e.manyModels,
  channel: e.channel ? list(e.channel).map(rule) : null,
  steps: e.steps.map(step),
  fallbackSteps: e.fallbackSteps ? e.fallbackSteps.map(step) : null,
  fallbackOnRefusal: !!e.fallbackOnRefusal,
  stepsOn: Object.entries(e.stepsOn || {}).map(([page, steps]) => ({ page: Number(page), steps: steps.map(step) })),
  wake: e.wake ? { channel: list(e.wake.channel).map(rule), request: Array.from(e.wake.request), wait: e.wake.waitMs ?? 200 } : null,
}));
const to = path.join(__dirname, '../hub-core/src/drivers/table/electron-table.json');
fs.writeFileSync(to, `[\n${out.map((e) => JSON.stringify(e)).join(',\n')}\n]\n`);
console.log(`${out.length} entries -> ${path.relative(process.cwd(), to)}`);

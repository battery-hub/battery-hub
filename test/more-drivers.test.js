const test = require('node:test');
const assert = require('node:assert');
const { detectDriver } = require('../src/main/hid/drivers');
const rapoo = require('../src/main/hid/drivers/rapoo');
const gearhub = require('../src/main/hid/drivers/gearhub');
const bytech = require('../src/main/hid/drivers/bytech');

const ch = (usagePage, usage) => ({ usagePage, usage, path: `${usagePage}:${usage}` });

test('Rapoo VT mice report their level in input report 7', () => {
  assert.equal(detectDriver({ vendorId: 0x24ae, productId: 0x1413, channels: [ch(0xff00, 0x0e), ch(0xff00, 0x02)] }).id, 'rapoo');
  assert.deepEqual(rapoo.parseStatus([0x07, 0x21, 1, 0x20, 0x03, 0x20, 0x03, 0x02, 77]), { capacity: 77, charging: true });
  assert.deepEqual(rapoo.parseStatus([0x07, 0x11, 1, 0x20, 0x03, 0x20, 0x03, 0x00, 55]), { capacity: 55, charging: false });
  assert.equal(rapoo.parseStatus([0x07, 0x21, 1, 0, 0, 0, 0, 0, 1]), null);
  assert.equal(rapoo.parseStatus([0x07, 0x31, 1, 0, 0, 0, 0, 0, 50]), null);
  assert.equal(rapoo.UNLOCK.length, 33);
});

test('YICHIP GearHub receivers hold the mouse and keyboard levels', () => {
  const layout = [ch(0xffff, 1), ch(0xffff, 2), ch(1, 2)];
  assert.equal(detectDriver({ vendorId: 0x3151, productId: 0x4026, channels: layout }).id, 'gearhub');
  assert.notEqual((detectDriver({ vendorId: 0x3151, productId: 0x1020, channels: [ch(0xffbc, 0x88)] }) || {}).id, 'gearhub');
  assert.deepEqual(gearhub.parseReply([0, 1, 0, 0x2d, 1, 0, 1], 'mouse'), { capacity: 45 });
  assert.deepEqual(gearhub.parseReply([0, 1, 80, 0x2d, 0, 0, 1], 'keyboard'), { capacity: 80 });
  assert.equal(gearhub.parseReply([0, 1, 80, 0x2d, 0, 1, 1], 'mouse').offline, true);
  assert.equal(gearhub.parseReply([0, 0, 0, 0, 0, 0, 0], 'mouse'), null);
  assert.equal(gearhub.REQUEST.length, 65);
});

test('BY Tech mice answer basic info in feature report 3', () => {
  assert.equal(detectDriver({ vendorId: 0x372e, productId: 0x1014, channels: [ch(0xff00, 1), ch(0xff06, 1)] }).id, 'bytech');
  assert.equal(bytech.REQUEST[1], (0x50 + 0x02 + 0x4f + 0x81) & 0xff);
  assert.deepEqual(bytech.parseReply([0x03, 0, 0, 0, 0x02, 0, 64]), { capacity: 64, charging: false });
  assert.deepEqual(bytech.parseReply([0x03, 0, 0, 0, 0x02, 0, 0xe4]), { capacity: 100, charging: false });
  assert.equal(bytech.parseReply([0x03, 0, 0, 0, 0x0a, 0, 64]), null);
});

test('Bloody wireless mice answer with report 6 on 0xFF01', () => {
  const bloody = require('../src/main/hid/drivers/bloody');
  assert.equal(detectDriver({ vendorId: 0x1956, productId: 0x3031, channels: [ch(0xff02, 1), ch(0xff01, 1), ch(0xff00, 1)] }).id, 'bloody');
  assert.deepEqual(bloody.parseStatus([0x06, 0x56, 81, 0]), { capacity: 81, charging: false });
  assert.deepEqual(bloody.parseStatus([0x06, 0x56, 81, 1]), { capacity: 81, charging: true });
  assert.equal(bloody.parseStatus([0x06, 0x56, 0xff, 0]).offline, true);
  assert.equal(bloody.parseStatus([0x06, 0x57, 81, 0]), null);
});

test('Darmoshark answers feature report 0x51, Telink mice get a summed retry, AULA receivers answer 20 01', () => {
  const darmoshark = require('../src/main/hid/drivers/darmoshark');
  assert.equal(detectDriver({ vendorId: 0x248a, productId: 0xff12, channels: [ch(0x008c, 1), ch(1, 2)] }).id, 'darmoshark');
  assert.notEqual((detectDriver({ vendorId: 0x248a, productId: 0x5c2e, channels: [ch(0x008c, 1)] }) || {}).id, 'darmoshark');
  const reply = [0x51, 0x06, 1, 0, 0, 0, 0, 0, 0, 0, 0, 67].concat(new Array(9).fill(0));
  assert.deepEqual(darmoshark.parseReply(reply), { capacity: 67 });
  assert.equal(darmoshark.parseReply([0x51, 0x06, 0].concat(new Array(18).fill(0))), null);
  const akko = require('../src/main/hid/drivers/akko');
  assert.deepEqual(akko.REQUEST_SUMMED.slice(0, 5), [0x04, 0x20, 0x00, 0x1a, 0x06]);
  const aula = require('../src/main/hid/drivers/table').DEVICES.find((e) => e.vendorId === 0x0c45 && e.productIds.includes(0xfefe) && !e.product).steps[0];
  assert.equal(aula.request.length, 33);
  assert.equal(aula.request.slice(1, 32).reduce((a, b) => a + b, 0) & 0xff, aula.request[32]);
  assert.deepEqual(aula.parse([0x20, 0x01, 0x00, 76]), { capacity: 76 });
});

test('a Bluetooth LE battery read joins the same device seen as HID', () => {
  const { identityOf } = require('../src/main/identity');
  assert.equal(identityOf({ id: 'ble:D228599C0140' }), 'mac:d228599c0140');
  assert.equal(identityOf({ id: 'bt:BTHLE\Dev_d228599c0140\8&1420c792&0&d228599c0140' }), 'mac:d228599c0140');
});

test('CHERRY EVision wireless keyboards check link with 0xAA and read battery with 0x9A on 0xFF1C/0x0092', async () => {
  const cherry = require('../src/main/hid/drivers/cherry');
  const session = require('../src/main/hid/session');
  assert.equal(detectDriver({ vendorId: 0x046a, productId: 0x0144, channels: [ch(1, 6), ch(0xff1c, 0x92)] }).id, 'cherry');
  assert.equal(detectDriver({ vendorId: 0x046a, productId: 0x0142, channels: [ch(1, 6), ch(0xff1c, 0x92)] }).id, 'cherry');
  assert.equal(detectDriver({ vendorId: 0x046a, productId: 0x00ea, channels: [ch(1, 6), ch(0xff1c, 0x92)] }).id, 'akko');
  assert.equal(detectDriver({ vendorId: 0x38ee, productId: 0x0024, channels: [ch(1, 2), ch(0xff1c, 0x92)] }).id, 'akko');
  assert.equal(cherry.ONLINE_REQUEST.length, 64);
  assert.deepEqual(cherry.ONLINE_REQUEST.slice(0, 4), [0x04, 0xaa, 0x00, 0xaa]);
  assert.equal(cherry.BATTERY_9A_REQUEST.length, 64);
  assert.deepEqual(cherry.BATTERY_9A_REQUEST.slice(0, 5), [0x04, 0xa0, 0x00, 0x9a, 0x06]);
  assert.deepEqual(cherry.parseOnline([0x04, 0xaa, 0x00, 0xaa, 0, 0, 0, 0x00, 0xff]), { online: true });
  assert.deepEqual(cherry.parseOnline([0x04, 0xaa, 0x00, 0xaa, 0, 0, 0, 0x00, 0x00]), { online: false });
  assert.deepEqual(cherry.parseOnline([0x04, 0xaa, 0x00, 0xaa, 0, 0, 0, 0xff, 0x00]), { unsupported: true });
  assert.equal(cherry.parseOnline([0x04, 0xaa, 0x00, 0x9a, 0, 0, 0, 0x00, 0xff]), null);
  const parse9a = cherry.parseBattery(0x9a);
  assert.deepEqual(parse9a([0x04, 0xa0, 0x00, 0x9a, 0x06, 0, 0, 0x00, 0x31, 0x00]), { capacity: 49, charging: false });
  assert.deepEqual(parse9a([0x04, 0xa0, 0x00, 0x9a, 0x06, 0, 0, 0x00, 70, 0x01]), { capacity: 70, charging: true });
  assert.equal(parse9a([0x04, 0xa0, 0x00, 0x9a, 0x06, 0, 0, 0xff, 0x00, 0x00]).unsupported, true);
  assert.equal(parse9a([0x04, 0xa0, 0x00, 0x9a, 0x06, 0, 0, 0x00, 0x00, 0x00]).offline, true);
  assert.equal(parse9a([0x04, 0xa0, 0x00, 0x1a, 0x06, 0, 0, 0x00, 49, 0x00]), null);
  // Wired K63W Pro (046A:0142) skips 0xAA and reads 0x9A directly
  const saved = { ...session };
  const sent = [];
  Object.assign(session, {
    acquire: async () => ({}),
    readQueued: async () => [],
    write: async (_p, _d, bytes) => { sent.push(bytes[3]); },
    read: async () => [0x04, 0xa0, 0x00, 0x9a, 0x06, 0, 0, 0x00, 0x46, 0x01],
  });
  try {
    const res = await cherry.readBattery({ vendorId: 0x046a, productId: 0x0142, channels: [ch(0xff1c, 0x92)] });
    assert.deepEqual(sent, [0x9a]);
    assert.deepEqual(res, { capacity: 70, charging: true });
  } finally {
    Object.assign(session, saved);
  }
});

test('Telink 320f mice: a refused or "off" answer tries the next form, up to 04 1C 00 1A 02 (issue #11)', async () => {
  const akko = require('../src/main/hid/drivers/akko');
  const session = require('../src/main/hid/session');
  assert.deepEqual(akko.REQUEST_SHORT.slice(0, 5), [0x04, 0x1c, 0x00, 0x1a, 0x02]);
  assert.deepEqual(akko.parseReply([0x04, 0x00, 0x00, 0x1a, 0x06, 0, 0, 0xff, 0x00, 0x00]), { refused: true });
  assert.deepEqual(akko.parseReply([0x04, 0x1c, 0x00, 0x1a, 0x02, 0, 0, 0, 0x5d, 0x00]), { capacity: 93, charging: false });
  const saved = { ...session };
  const run = async (vendorId, answers) => {
    const sent = [];
    let next = null;
    Object.assign(session, {
      acquire: async () => ({}),
      readQueued: async () => [],
      write: async (p, dev, req) => { sent.push(req.slice(0, 5)); next = answers(req); },
      read: async () => { const f = next; next = null; return f || []; },
    });
    try {
      const d = { vendorId, productId: 0x2261, product: 'Wireless Gaming Mouse', channels: [{ usagePage: 0xff1c, usage: 0x92, path: 'p' }] };
      return { result: await akko.readBattery(d).catch((e) => e.message), sent };
    } finally { Object.assign(session, saved); }
  };
  const telink = (req) => (req[1] === 0x1c ? [0x04, 0x1c, 0x00, 0x1a, 0x02, 0, 0, 0, 0x5d, 0]
    : req[1] === 0x00 ? [0x04, 0x00, 0x00, 0x1a, 0x06, 0, 0, 0xff, 0, 0] : [0x04, 0x20, 0x00, 0x1a, 0x06, 0, 0, 0, 0, 0]);
  const t = await run(0x320f, telink);
  assert.deepEqual(t.result, { capacity: 93, charging: false });
  assert.equal(t.sent.length, 4); // the 2261 is asked the Havit MS966WB form first
  const a = await run(0x38ee, () => [0x04, 0x00, 0x00, 0x1a, 0x06, 0, 0, 0, 0, 0]);
  assert.equal(a.result, 'mouse is off'); // Akko's own receivers: a 0 still ends it
  assert.equal(a.sent.length, 1);
});

test('the Bluetooth LE reader keeps the last full list line, even from a run stopped early (issue #329)', () => {
  const { lastList } = require('../src/main/system-batteries');
  const out = '[{"id":"ble:AA","name":"Deco","kind":"bluetooth","capacity":55,"connected":true}]\r\n[{"id":"ble:AA","name":"Deco","kind":"bluetooth","capacity":55,"connected":true},{"id":"ble:BB","name":"x","kind":"bluetooth","capacity":40,"connected":true}]\r\n[{"id":"ble:A';
  assert.deepEqual(lastList(out).map((d) => d.id), ['ble:AA', 'ble:BB']);
  assert.equal(lastList(''), null);
  assert.deepEqual(lastList('[]'), []);
});

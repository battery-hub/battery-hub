// Check of 2026-12-27: Shinetek keyboards (AJAZZ's own web driver), #649 (Arctis Pro Wireless), #648 (Nova 4X).
const test = require('node:test');
const assert = require('node:assert');
const table = require('../src/main/hid/drivers/table');
const cable = require('../src/main/hid/cable');
const { IDS } = require('../src/main/hid/unconfirmed');

const frame = (hex) => { const b = hex.split(' ').map((x) => parseInt(x, 16)); return [...b, ...new Array(64 - b.length).fill(0)]; };
// the receiver's collections, as an owner's report lists them
const channels = [{ usagePage: 0xff02, usage: 2, interface: 0, path: 'a' }, { usagePage: 1, usage: 6, interface: 1, path: 'b' }, { usagePage: 0xff01, usage: 0xff01, interface: 3, path: 'c' }];
const find = (productId) => table.find({ vendorId: 0x1a2c, productId, product: '2.4 Wireless Device', channels });

test('Shinetek keyboards: AA 55 CC 33 0E on FF02, with the frames their owners recorded', () => {
  const [step] = find(0x8fff).steps;
  assert.deepStrictEqual(step.request.slice(0, 7), [0x00, 0xaa, 0x55, 0xcc, 0x33, 0x0e, 0x00]);
  assert.strictEqual(step.request.length, 65);
  assert.deepStrictEqual(step.parse(frame('aa 55 cc 33 0e 42 01 00')), { capacity: 66 }); // AK820 Max Plus
  assert.deepStrictEqual(step.parse(frame('aa 55 cc 33 0e 4e 01')), { capacity: 78 }); // LANGTU T98
  assert.deepStrictEqual(step.parse(frame('aa 55 cc 33 0e 57 01 01')), { capacity: 87, charging: true });
  assert.strictEqual(step.parse(frame('aa 55 cc 33 0e ff 01')), null); // the cable going in
  assert.ok(step.parse(frame('aa 55 cc 33 0e 42 00')).offline); // no keyboard behind the receiver
  assert.strictEqual(step.parse(frame('aa 55 cc 33 0f 42 01')), null); // another command's answer
  assert.deepStrictEqual(find(0xa036).steps[0].parse(frame('aa 55 cc 33 0e 64 03 00')), { capacity: 100 }); // on its cable
  assert.strictEqual(find(0xa036).steps[0].parse(step.request.slice(1)), null); // our own question read back
});

test('Shinetek: the ids are not confirmed, and 7fff and 9fff are not claimed (#374, #647)', () => {
  for (const id of ['8fff', 'a034', 'a036', 'a128', 'a143', 'a206', 'a207', 'a208']) {
    assert.ok(find(parseInt(id, 16)), id);
    assert.ok(IDS.has(`1a2c:${id}`), id);
  }
  assert.ok(!find(0x7fff) && !find(0x9fff));
});

test('Shinetek: a keyboard on its cable joins the receiver\'s card, but can still be added by itself', () => {
  const card = { id: `${0x1a2c}:${0x8fff}:`, driverId: 'tabled', product: '' };
  const wired = { device: { id: `${0x1a2c}:${0xa036}:`, vendorId: 0x1a2c, productId: 0xa036, product: '' }, driverId: 'tabled' };
  assert.deepStrictEqual(cable.cableMembers(card, [card], [wired]).map((m) => m.device.productId), [0xa036]);
  assert.ok(!cable.belongsToCard(wired.device, 'tabled', [card]));
});

test('Arctis Pro Wireless 1038:1290: the frames its owner\'s scan caught read as the 100 % they saw (#649)', () => {
  const entry = table.find({ vendorId: 0x1038, productId: 0x1290, channels: [{ usagePage: 0xffc0, usage: 1, interface: 0 }, { usagePage: 0xff00, usage: 1, interface: 0 }] });
  const [link, level] = entry.steps;
  assert.deepStrictEqual(link.parse(frame('04 02')), {});
  assert.ok(link.parse(frame('02 02')).offline);
  assert.strictEqual(link.parse(frame('04 00')), null); // the level's answer, not the link's
  assert.deepStrictEqual(level.parse(frame('04 00')), { capacity: 100 });
  assert.strictEqual(level.parse(frame('04 02')), null);
});

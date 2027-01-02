// Review of 2026-12-28: YXT mice on their cable.
const test = require('node:test');
const assert = require('node:assert');
const table = require('../src/main/hid/drivers/table');

const frame = (hex) => { const b = hex.split(' ').map((x) => parseInt(x, 16)); return [...b, ...new Array(41 - b.length).fill(0)]; };
const find = (productId) => table.find({ vendorId: 0xb6a4, productId, channels: [{ usagePage: 0xff01, usage: 0x01, path: 'a' }] });

test('YXT mice: on the cable the link byte is 0 and does not mean off (frames of a GB-WM18W)', () => {
  const onCable = frame('06 00 00 81 01 00 00 00 03 00 e4 03');
  for (const steps of [find(0x4000).steps, find(0x4000).fallbackSteps, find(0x40a0).steps]) {
    assert.deepStrictEqual(steps[0].parse(onCable, 0x4000), { capacity: 100, charging: true });
    assert.strictEqual(steps[0].parse(steps[0].request(), 0x4000), null); // our own question read back
    assert.strictEqual(steps[0].parse(frame('06')), null); // asleep: an empty report
  }
});

test('YXT mice: on the receiver a link byte of 0 is still off, whatever the product id', () => {
  const [step] = find(0x4001).steps;
  assert.ok(step.parse(frame('06 00 00 81 01 00 00 00 03 00 e4 03'), 0x4001).offline);
  assert.deepStrictEqual(step.parse(frame('06 00 00 81 01 00 00 00 03 01 64 03'), 0x4001), { capacity: 100, charging: false });
  assert.deepStrictEqual(step.parse(frame('06 00 00 81 01 00 00 00 03 01 e4 03'), 0x4001), { capacity: 100, charging: true });
});

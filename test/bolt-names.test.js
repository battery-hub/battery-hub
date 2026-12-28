const test = require('node:test');
const assert = require('node:assert');
const ls = require('../src/main/hid/drivers/lightspeed');
const { isPlaceholderName } = require('../src/main/hid/names');

// Read from an MX Anywhere 3S (wpid b037) on a Bolt receiver: the name's first answer gives its length,
// 14, but has room for 13 characters; the answer to 02 carries the rest.
const PAIRING = [0x51, 0x02, 0x37, 0xb0, 0x31, 0x17, 0xc2, 0x26, 0x01, 0x01, 0x02, 0x0a, 0x01, 0x00, 0x00, 0x00];
const NAME_01 = [0x61, 0x01, 0x0e, ...Buffer.from('MX Anywhere 3')];
const NAME_02 = [0x61, 0x02, 0x53, ...new Array(13).fill(0)];

test('Bolt name longer than one answer: 0x60+slot with 01, then 02 for the rest', () => {
  assert.equal(NAME_01.length, 16); // a long report's params
  assert.equal(ls.parseBoltName(NAME_01), null, 'a cut name is never shown');
  assert.equal(ls.parseBoltName(NAME_01, NAME_02), 'MX Anywhere 3S');
  assert.equal(ls.parseBoltName([0x62, 0x01, 0x09, ...Buffer.from('MX Keys S'), 0, 0, 0, 0]), 'MX Keys S');
  assert.equal(ls.parseBoltName([0x61, 0x01, 0x00, 0, 0]), null);
});

test('Bolt scan asks for the rest of a long name and names the card with it', async () => {
  ls._reset();
  const bolt = { id: '1133:50504:', vendorId: 0x046d, productId: 0xc548, product: 'USB Receiver',
    channels: [{ path: 's', usagePage: 0xff00, usage: 0x01 }, { path: 'l', usagePage: 0xff00, usage: 0x02 }] };
  const asked = [];
  const ask = () => async (sub, p1 = 0) => {
    asked.push([sub, p1]);
    if (sub === 0x51) return PAIRING;
    if (sub === 0x61 && p1 === 0x01) return NAME_01;
    if (sub === 0x61 && p1 === 0x02) return NAME_02;
    throw new Error('register error 8');
  };
  const [, mouse] = await ls.expandReceivers([bolt], { ask });
  assert.deepEqual([mouse.id, mouse.product, mouse.deviceType], ['1133:50504::b037', 'MX Anywhere 3S', 'mouse']);
  assert.deepEqual(asked.filter(([s]) => s === 0x61), [[0x61, 0x01], [0x61, 0x02]]);

  // when the rest doesn't come, the cut name is not used: the card keeps its stand-in name
  ls._reset();
  asked.length = 0;
  const [, short] = await ls.expandReceivers([bolt], { ask: () => async (sub, p1 = 0) => {
    asked.push([sub, p1]);
    if (sub === 0x51) return PAIRING;
    if (sub === 0x61 && p1 === 0x01) return NAME_01;
    throw new Error('timeout waiting for register reply');
  } });
  assert.equal(short.product, 'Logitech mouse');
  ls._reset();
});

test('a receiver made for one product names the card after it (K65 PLUS dongle), others keep their name', () => {
  const table = require('../src/main/hid/drivers/table');
  const ch = [{ path: 'a', usagePage: 0xff42, usage: 0x01 }];
  assert.equal(table.cardName({ vendorId: 0x1b1c, productId: 0x2b07, product: 'K65 PLUS Wireless Receiver', channels: ch }), 'K65 PLUS Wireless');
  assert.equal(table.cardName({ vendorId: 0x1b1c, productId: 0x1b7f, product: 'CORSAIR SLIPSTREAM WIRELESS USB Receiver', channels: ch }), null, 'a Slipstream receiver can hold any mouse');
  assert.equal(table.cardName({ vendorId: 0x1234, productId: 0x5678, product: 'x', channels: ch }), null);
});

test('stand-in names are known, so a card saved under one can take the real name later', () => {
  for (const name of ['Unknown device', 'Logitech mouse', 'Logitech keyboard', 'Logitech device']) assert.equal(isPlaceholderName(name), true, name);
  for (const name of ['MX Anywhere 3S', 'K65 PLUS Wireless Receiver', '', null]) assert.equal(isPlaceholderName(name), false, String(name));
});

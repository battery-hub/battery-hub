const test = require('node:test');
const assert = require('node:assert');
const cable = require('../src/main/hid/cable');

const dev = (vendorId, productId, extra = {}) => ({ id: `${vendorId}:${productId}:`, vendorId, productId, ...extra });
const card = (vendorId, productId, driverId, extra = {}) => ({ id: `${vendorId}:${productId}:`, driverId, ...extra });

test('a table entry and its "(cable)" entry are one family, the cable one marked', () => {
  const wireless = cable.familyOf(dev(0x1038, 0x1838), 'tabled'); // Aerox 3 Wireless dongle
  const wired = cable.familyOf(dev(0x1038, 0x183a), 'tabled'); // on its cable
  assert.equal(wireless.key, wired.key);
  assert.equal(wired.cable, true);
  assert.notEqual(wireless.cable, true);
});

test('families named across differently named entries: Corsair mice, keyboards, headsets, Apex Pro', () => {
  const same = (a, b) => assert.equal(cable.familyOf(dev(a[0], a[1]), 'tabled').key, cable.familyOf(dev(b[0], b[1]), 'tabled').key);
  same([0x1b1c, 0x1bdc], [0x1b1c, 0x1bb5]); // Slipstream receiver, M65 RGB Ultra Wireless on its cable
  same([0x1b1c, 0x2b07], [0x1b1c, 0x2b10]); // K65 PLUS dongle, a wireless keyboard on its cable
  same([0x1b1c, 0x2a08], [0x1b1c, 0x2a09]); // Void Wireless v2
  same([0x1b1c, 0x0a6b], [0x1b1c, 0x0a69]); // HS80 RGB Wireless
  same([0x1038, 0x1644], [0x1038, 0x1646]); // Apex Pro TKL Wireless
  same([0x1038, 0x1630], [0x1038, 0x1632]); // Apex Pro TKL Wireless (2023), #523
});

test('Razer: "<model> wired" pairs with "<model> wireless" and "<model> receiver"', () => {
  const wired = cable.familyOf(dev(0x1532, 0x007a), 'razer'); // viper ultimate wired
  const wireless = cable.familyOf(dev(0x1532, 0x007b), 'razer'); // viper ultimate wireless
  assert.equal(wired.key, wireless.key);
  assert.equal(wired.cable, true);
  assert.equal(wireless.cable, false);
  assert.equal(cable.familyOf(dev(0x1532, 0x0073), 'razer').key, cable.familyOf(dev(0x1532, 0x0072), 'razer').key); // mamba wireless wired / receiver
});

test('Glorious, the MCHOSE V9 Turbo+ headset and the same-driver makers', () => {
  assert.equal(cable.familyOf(dev(0x258a, 0x2011), 'sinowealth').cable, true);
  assert.equal(cable.familyOf(dev(0x258a, 0x2022), 'sinowealth').key, cable.familyOf(dev(0x258a, 0x2011), 'sinowealth').key);
  assert.equal(cable.familyOf(dev(0x3837, 0x6009), null).cable, true);
  assert.equal(cable.familyOf(dev(0x3837, 0x6008), null).companion, true);
  assert.equal(cable.familyOf(dev(0x3837, 0x600a), 'mchose').key, cable.familyOf(dev(0x3837, 0x6009), null).key);
  const vxe = cable.familyOf(dev(0x3554, 0xf58c), 'kysona');
  assert.equal(vxe.key, cable.familyOf(dev(0x3554, 0xf58a), 'kysona').key);
  assert.equal(vxe.cable, null);
  assert.equal(cable.familyOf(dev(0x046d, 0xc547), 'hidpp'), null); // Logitech proves it with the unit id instead
});

test('cableMembers: only for the one card of its family, never another card\'s device or the dongle', () => {
  const mouse = card(0x3554, 0xf58a, 'kysona');
  const live = [
    { device: dev(0x3554, 0xf58a), driverId: 'kysona' },
    { device: dev(0x3554, 0xf58c), driverId: 'kysona' },
  ];
  assert.deepEqual(cable.cableMembers(mouse, [mouse], live).map((m) => m.device.productId), [0xf58c]);
  // a second VXE card: can't tell which one is on the cable
  assert.deepEqual(cable.cableMembers(mouse, [mouse, card(0x3554, 0xf58b, 'kysona')], live), []);
  // the wired id is a card of its own: it is that card's
  assert.deepEqual(cable.cableMembers(mouse, [mouse, card(0x3554, 0xf58c, 'other')], live), []);
  // a hidden second card doesn't count
  assert.equal(cable.cableMembers(mouse, [mouse, card(0x3554, 0xf58b, 'kysona', { hidden: true })], live).length, 1);
});

test('cableMembers puts a known cable id first and leaves out companions and receivers', () => {
  const headset = card(0x3837, 0x600a, 'mchose');
  const live = [
    { device: dev(0x3837, 0x6008), driverId: null },
    { device: dev(0x3837, 0x6009), driverId: null },
  ];
  assert.deepEqual(cable.cableMembers(headset, [headset], live).map((m) => m.device.productId), [0x6009]);
  const razer = card(0x1532, 0x007a, 'razer'); // a card for the wired id: the receiver isn't its cable
  assert.deepEqual(cable.cableMembers(razer, [razer], [{ device: dev(0x1532, 0x007b), driverId: 'razer' }]), []);
});

test('Add device leaves out a card\'s cable id and the chip that comes with its receiver', () => {
  const headset = card(0x3837, 0x600a, 'mchose');
  assert.equal(cable.belongsToCard(dev(0x3837, 0x6009), null, [headset]), true);
  assert.equal(cable.belongsToCard(dev(0x3837, 0x6008), null, [headset]), true);
  assert.equal(cable.belongsToCard(dev(0x3837, 0x6009), null, []), false);
  // a same-maker id that may be another device stays addable
  assert.equal(cable.belongsToCard(dev(0x3554, 0xf58c), 'kysona', [card(0x3554, 0xf58a, 'kysona')]), false);
});

test('every "(cable)" entry in the table has a wireless partner in its family', () => {
  const { DEVICES } = require('../src/main/hid/drivers/table');
  // (entries that share an id with another are told apart by product name, which isn't known here)
  const key = (e) => (cable.familyOf({ vendorId: e.vendorId, productId: e.productIds[0] }, 'tabled') || {}).key;
  const lonely = DEVICES.filter((e) => e.wired)
    .filter((e) => !DEVICES.some((o) => !o.wired && key(o) === key(e)))
    .filter((e) => key(e) !== cable.familyOf({ vendorId: 0x1915, productId: 0xff10 }, 'darmoshark').key) // its receiver has a driver of its own
    .filter((e) => key(e) !== cable.familyOf({ vendorId: 0x0b05, productId: 0x1ace }, 'rog-omni').key) // so has the ROG OMNI receiver
    .filter((e) => key(e) !== cable.familyOf({ vendorId: 0x0b05, productId: 0x1d54 }, 'rog-omni').key) // and the KD300's
    .filter((e) => key(e) !== cable.familyOf({ vendorId: 0x3554, productId: 0xfa09 }, 'compx').key) // and AULA's F68's
    .filter((e) => !['Lemokey 8K mouse', 'SKN 8K mouse'].includes(e.name)); // which receiver is theirs isn't known: joined to none
  assert.deepEqual(lonely.map((e) => e.name), []);
});

test('every Razer "wired" id has a receiver or wireless id in its family', () => {
  const razer = require('../src/main/hid/drivers/razer-devices');
  const fam = (pid) => cable.familyOf({ vendorId: 0x1532, productId: pid }, 'razer');
  const lonely = razer.filter(([pid]) => fam(pid).cable === true)
    .filter(([pid]) => !razer.some(([other]) => other !== pid && fam(other).key === fam(pid).key && fam(other).cable !== true));
  assert.deepEqual(lonely.map(([, , name]) => name), []);
});

test('Attack Shark G3 Pro cable 1d57:212c pairs with the Xenta receiver 1d57:fa60', () => {
  const receiver = card(0x1d57, 0xfa60, 'beken');
  const other = card(0x1d57, 0xfa61, 'beken');
  const wired = card(0x1d57, 0x212c, 'beken');
  assert.deepEqual(cable.familyOf(dev(0x1d57, 0xfa60), 'beken'), { key: 'beken:1d57', cable: false });
  assert.deepEqual(cable.familyOf(dev(0x1d57, 0x212c), 'beken'), { key: 'beken:1d57', cable: true });
  const live = [
    { device: dev(0x1d57, 0xfa60), driverId: 'beken' },
    { device: dev(0x1d57, 0x212c), driverId: 'beken' },
  ];
  assert.deepEqual(cable.cableMembers(receiver, [receiver], live).map((m) => m.device.productId), [0x212c]);
  assert.equal(cable.belongsToCard(dev(0x1d57, 0x212c), 'beken', [receiver]), true);
  assert.equal(cable.belongsToCard(dev(0x1d57, 0x212c), 'beken', []), false);
  // Two active Beken cards: ambiguous, never auto-paired; a hidden second card doesn't block pairing
  assert.deepEqual(cable.cableMembers(receiver, [receiver, other], live), []);
  assert.equal(cable.belongsToCard(dev(0x1d57, 0x212c), 'beken', [receiver, other]), false);
  assert.deepEqual(cable.cableMembers(receiver, [receiver, card(0x1d57, 0xfa61, 'beken', { hidden: true })], live).map((m) => m.device.productId), [0x212c]);
  // Standalone cable card: never hijacked by receiver card, never polls the receiver as its cable
  assert.deepEqual(cable.cableMembers(receiver, [receiver, wired], live), []);
  assert.deepEqual(cable.cableMembers(wired, [wired], live), []);
  // A second Xenta receiver is never treated as a cable
  assert.deepEqual(cable.cableMembers(receiver, [receiver], [
    { device: dev(0x1d57, 0xfa60), driverId: 'beken' },
    { device: dev(0x1d57, 0xfa65), driverId: 'beken' },
  ]), []);
});

// A wireless device on its charging cable often shows up under a second identity: its own wired
// product id, with another name, next to its receiver. The receiver then says the device is off, or
// keeps repeating the last level it heard. This says which identities are one device, so its card
// can read the cable and show it charging.
//
// familyOf(device, driverId) -> { key, cable } or null
//   key    identities with the same key are the same kind of device from one maker
//   cable  true: the device on its cable; false: its receiver or dongle; null: can't tell which
//          (both ids are read by the same driver, which doesn't say)
//   manyModels: true for a cable id many keyboards share, wired-only ones too: that one is connected doesn't say
//          this card's keyboard is on its cable, only a level read there does
//   companion: true for an id that comes with the receiver itself and is never read
//
// Where it comes from:
//   - the table's "(cable)" entries, paired with their wireless entry by name or by `family`
//   - Razer's names (OpenRazer's "<model> wired", "<model> wireless", "<model> receiver")
//   - the pairs a driver lists (Glorious, CHERRY MX 3.0S, the ATK N9 headsets, the IO Nova SE, the Attack Shark G3 Pro)
//   - the MCHOSE V9 Turbo+ headset, seen on hardware: dongle 3837:600a (with the radio chip
//     3837:6008 "V9 Turbo"), and the headset on its cable 3837:6009 "MCHOSE V9 Turbo+ HEADSET"
//   - otherwise, for drivers that read one maker's mice or keyboards on both the receiver and the
//     cable: every id of that maker the driver reads (cable unknown). Such an id is only taken for
//     a card when it says it is charging, which a receiver of a device on battery doesn't.
const table = require('./drivers/table');
const razerDevices = require('./drivers/razer-devices');
const { GLORIOUS, GLORIOUS_MODELS } = require('./drivers/sinowealth');
const { CABLES: BEKEN_CABLES } = require('./drivers/beken');

const hex4 = (n) => (n || 0).toString(16).padStart(4, '0');
const idOf = (vendorId, productId) => `${hex4(vendorId)}:${hex4(productId)}`;

const EXPLICIT = new Map([
  ['3837:600a', { key: 'family:MCHOSE V9 Turbo+', cable: false }],
  ['3837:6008', { key: 'family:MCHOSE V9 Turbo+', cable: false, companion: true }],
  ['3837:6009', { key: 'family:MCHOSE V9 Turbo+', cable: true }],
  // CHERRY MX 3.0S Wireless (akko.js): dongle 00ea, cable 00e3
  ['046a:00ea', { key: 'family:CHERRY MX 3.0S Wireless', cable: false }],
  ['046a:00e3', { key: 'family:CHERRY MX 3.0S Wireless', cable: true }],
  // The 8BitDo Ultimate 2.4G's receiver, which has another id in X mode, in D mode and with the controller off
  // (ultimate-24g.js). Its driver takes whichever of them is there, so one card covers them all.
  ['2dc8:3106', { key: 'family:8BitDo Ultimate 2.4G', cable: false, companion: true }],
  ['2dc8:3013', { key: 'family:8BitDo Ultimate 2.4G', cable: false, companion: true }],
  ['2dc8:3109', { key: 'family:8BitDo Ultimate 2.4G', cable: false, companion: true }],
  // CHERRY XTRFY 1K mouse receiver and the M64 Wireless on its cable (kysona.js)
  ['046a:0330', { key: 'family:CHERRY XTRFY mice', cable: false }],
  ['046a:0332', { key: 'family:CHERRY XTRFY mice', cable: true }],
  // Pwnage Symm 3 (kysona.js)
  ['3662:2012', { key: 'family:Pwnage Symm 3', cable: false }],
  ['3662:2011', { key: 'family:Pwnage Symm 3', cable: true }],
  // ATK N9 PRO and N9 Ultra (atk-serial.js): dongle, cable
  ['373b:11cb', { key: 'family:ATK N9 PRO', cable: false }],
  ['373b:11ca', { key: 'family:ATK N9 PRO', cable: true }],
  ['373b:1204', { key: 'family:ATK N9 Ultra', cable: false }],
  ['373b:1203', { key: 'family:ATK N9 Ultra', cable: true }],
  // Xenta/Beken 2.4G receivers and wired cables (beken.js)
  ['1d57:fa60', { key: 'beken:1d57', cable: false }],
  ['1d57:fa61', { key: 'beken:1d57', cable: true }],
  ['1d57:fa65', { key: 'beken:1d57', cable: false }],
  ['1d57:2015', { key: 'beken:1d57', cable: true }],
  ['1d57:212c', { key: 'beken:1d57', cable: true }],
  ...[...BEKEN_CABLES].map((id) => [idOf(0x1d57, id), { key: 'beken:1d57', cable: true }]),
  // Attack Shark R5 Ultra, R6, R8 and M5 Ultra (sinowealth.js)
  ...[['0047', '0046', 'R5 Ultra'], ['0022', '0021', 'R6'], ['003b', '003a', 'R8'], ['0050', '0051', 'M5 Ultra']].flatMap(([rx, wired, model]) => [
    [`373e:${rx}`, { key: `family:Attack Shark ${model}`, cable: false }], [`373e:${wired}`, { key: `family:Attack Shark ${model}`, cable: true }]]),
  // Cosmic Byte Aether: dongle and cable (cosmic-byte.js)
  ['248a:5b4a', { key: 'family:Cosmic Byte Aether', cable: false }],
  ['248a:5b49', { key: 'family:Cosmic Byte Aether', cable: true }],
  // ASUS ROG OMNI receiver (rog-omni.js); the ASUS mice on their cable name it as their family in table.js
  ['0b05:1ace', { key: 'family:ASUS ROG OMNI receiver', cable: false }],
  ['0b05:1ad0', { key: 'family:ASUS ROG Harpe II Ace', cable: false }], // the SPEEDNOVA receiver, rog-omni.js too
  ['1532:057d', { key: 'family:Razer BlackShark V3 X HyperSpeed', cable: false }],
  ['1532:057c', { key: 'family:Razer BlackShark V3 X HyperSpeed', cable: true }],
  ['1532:053a', { key: 'family:Razer Barracuda Pro', cable: false }],
  ['1532:0583', { key: 'family:Razer Barracuda Pro', cable: false }],
  ['1532:0539', { key: 'family:Razer Barracuda Pro', cable: true }],
  ['1532:053c', { key: 'family:Razer Barracuda', cable: false }],
  ['1532:0584', { key: 'family:Razer Barracuda', cable: false }],
  ['1532:053b', { key: 'family:Razer Barracuda', cable: true }],
  ['03f0:028e', { key: 'family:HyperX Pulsefire Haste Wireless', cable: false }],
  ['03f0:048e', { key: 'family:HyperX Pulsefire Haste Wireless', cable: true }],
  // Pairs that share one table entry (3.0 research, wave 1)
  ['0b05:1c92', { key: 'family:ASUS ROG Raikiri II', cable: false }],
  ['0b05:1c91', { key: 'family:ASUS ROG Raikiri II', cable: true }],
  ['0b05:1e1b', { key: 'family:ASUS ROG Pelta v2', cable: false }],
  ['0b05:1e1d', { key: 'family:ASUS ROG Pelta v2', cable: true }],
  ['0b05:1b84', { key: 'family:ASUS ROG Pelta', cable: false }],
  ['0b05:1b82', { key: 'family:ASUS ROG Pelta', cable: true }],
  ['0db0:0d3c', { key: 'family:MSI Clutch GM31', cable: false }],
  ['0db0:0d3b', { key: 'family:MSI Clutch GM31', cable: true }],
  ['0414:7a68', { key: 'family:Gigabyte AORUS M10 INFINITY', cable: false }],
  ['0414:7a67', { key: 'family:Gigabyte AORUS M10 INFINITY', cable: true }],
  ['0414:7a75', { key: 'family:Gigabyte AORUS M10 ICE', cable: false }],
  ['0414:7a73', { key: 'family:Gigabyte AORUS M10 ICE', cable: true }],
  ['413c:302d', { key: 'family:Alienware AW620M', cable: false }],
  ['413c:302e', { key: 'family:Alienware AW620M', cable: true }],
  ['0461:4ec0', { key: 'family:Alienware AW610M', cable: false }],
  ['0461:4e9d', { key: 'family:Alienware AW610M', cable: true }],
  ['3537:10bd', { key: 'family:GameSir Nova Vision', cable: false }],
  ['3537:1141', { key: 'family:GameSir Nova Vision', cable: true }],
  ['3537:10be', { key: 'family:GameSir T3XS', cable: false }],
  ['3537:105a', { key: 'family:GameSir T3XS', cable: true }],
  ['0b05:1d54', { key: 'family:ASUS ProArt Keyboard KD300', cable: false }], // its receiver, rog-omni.js
  // ATK's Holtek mice on their cable (atk-holtek.js), VGN's Dragonfly mice on theirs (their receivers: gearhub.js),
  // and a MCHOSE A7e with its receiver (yjx.js)
  ...['10d8', '10ec', '112d', '100d', '10c6'].map((id) => [`373b:${id}`, { key: 'atkHoltek:373b', cable: true }]),
  ...['1004', '1008', '1015', '1028', '102f', '1048'].map((id) => [`391d:${id}`, { key: 'gearhub:391d', cable: true }]),
  ['258a:019d', { key: 'compx:3554', cable: true, manyModels: true }], // AULA F68 on its cable; its receiver is compx.js's
  ['3837:4012', { key: 'yjx:3837', cable: true }],
  ['3837:4013', { key: 'yjx:3837', cable: true }],
  ['3329:4b18', { key: 'family:Audeze Maxwell Xbox', cable: false }],
  ['3329:4b1e', { key: 'family:Audeze Maxwell Xbox', cable: true }],
  ['3329:4b19', { key: 'family:Audeze Maxwell', cable: false }],
  ['3329:4b1a', { key: 'family:Audeze Maxwell', cable: true }],
  // Turtle Beach transmitters, and the headset on its cable (audeze.js)
  ...[['Stealth 700 Gen 3', ['2250', '2251', '2262', '2267'], '2253'], ['Stealth Pro II (white)', ['229b', '229c', '229d'], '229e'],
    ['Stealth Pro II (Xbox)', ['2283', '2284', '2285'], '2286'], ['Stealth Pro II (PC)', ['2287', '2288'], '2289'], ['Atlas Air', ['225e'], '2260']]
    .flatMap(([model, receivers, wired]) => [...receivers.map((id) => [id, false]), [wired, true]].map(([id, cable]) => [`10f5:${id}`, { key: `family:Turtle Beach ${model}`, cable }])),
]);

// Drivers that read one maker's mice or keyboards both on the receiver and on the cable.
const SAME_DRIVER_ON_CABLE = new Set(['kysona', 'compx', 'mchose-mouse', 'sinowealth', 'beken', 'bitmouse', 'yjx',
  'akko', 'cherry', 'rapoo', 'glorious-v2', 'gearhub', 'bytech', 'bloody', 'atkHoltek', 'controllers']);

// "viper ultimate wired" and "viper ultimate wireless" are one mouse; so are "mamba wireless receiver"
// and "mamba wireless wired".
const RAZER_SUFFIX = / (wired|wireless|receiver)( alt)?$/;
const RAZER_RECEIVERS = new Map([[0x00e8, 'naga v3 pro wireless']]); // OpenRazer calls it "naga v3 pro hyperspeed"
function razerFamily(productId) {
  const found = razerDevices.find(([pid]) => pid === productId);
  if (!found) return null;
  const name = RAZER_RECEIVERS.get(productId) || found[2];
  const suffix = RAZER_SUFFIX.exec(name);
  return { key: `razer:${name.replace(RAZER_SUFFIX, '')}`, cable: suffix ? suffix[1] === 'wired' : null };
}

function familyOf(device, driverId) {
  if (!device || typeof device.vendorId !== 'number' || typeof device.productId !== 'number') return null;
  const explicit = EXPLICIT.get(idOf(device.vendorId, device.productId));
  if (explicit) return explicit;
  // PixArt's receiver 093a:522c and cable 622c belong to mice of several makers: only the AULA SC900 Pro is known
  // on both (cosmic-byte.js), and only its name pairs them.
  if (device.vendorId === 0x093a && (device.productId === 0x522c || device.productId === 0x622c)) {
    return /^sc900 ?pro$/i.test(device.product || '') ? { key: 'family:AULA SC900 Pro', cable: device.productId === 0x622c } : null;
  }
  if (driverId === 'tabled') {
    const entry = table.find(device);
    if (!entry) return null;
    return { key: `family:${entry.family || entry.name.replace(/ \(cable\)$/, '')}`, cable: entry.wired ? true : null,
      ...(entry.manyModels && { manyModels: true }) };
  }
  if (driverId === 'darmoshark') return { key: 'family:Darmoshark', cable: false };
  if (driverId === 'turtle-beach') {
    const tb = require('./drivers/turtle-beach');
    return { key: `family:${tb.NAMES[device.productId] || 'Turtle Beach'}`, cable: tb.CABLES.has(device.productId) };
  }
  if (driverId === 'rawm') return { key: 'family:RAWM', cable: require('./drivers/rawm').CABLES.has(device.productId) };
  if (driverId === 'zowie') return { key: 'family:ZOWIE DW', cable: device.productId === 0x800d }; // EC-DW on its cable
  if (driverId === 'razer') return razerFamily(device.productId);
  if (driverId === 'sinowealth' && device.vendorId === GLORIOUS) {
    const index = GLORIOUS_MODELS.findIndex((pair) => pair.includes(device.productId));
    if (index >= 0) return { key: `glorious:${index}`, cable: GLORIOUS_MODELS[index][0] === device.productId };
  }
  if (driverId === 'gearhub' && device.vendorId === 0x391d && device.productId >> 8 === 0x2a) return { key: 'gearhub:391d keyboards', cable: null };
  if (SAME_DRIVER_ON_CABLE.has(driverId)) return { key: `${driverId}:${hex4(device.vendorId)}`, cable: null };
  return null;
}

// A card's id is "vendor:product:serial" in decimal for a device it reads directly.
function deviceOfCard(card) {
  const parts = String(card.id || '').split(':');
  if (parts.length !== 3) return null;
  const [vendorId, productId] = parts.map(Number);
  // the product name tells apart table entries that share an id
  return Number.isInteger(vendorId) && Number.isInteger(productId) ? { vendorId, productId, product: card.product || '' } : null;
}

const familyOfCard = (card) => {
  const device = deviceOfCard(card);
  return device ? familyOf(device, card.driverId) : null;
};

// The connected ids that are this card's device on its cable (or may be): same family, not a route
// of any card, and this card the only one of its family, so two devices of one kind are never
// mixed up. live: [{ device, driverId }]. Known cable ids come first.
function cableMembers(card, cards, live) {
  const family = familyOfCard(card);
  if (!family || family.cable === true) return [];
  const sameFamily = cards.filter((c) => !c.hidden && (familyOfCard(c) || {}).key === family.key);
  if (sameFamily.length !== 1) return [];
  const claimed = new Set(cards.flatMap((c) => [c.id, ...(c.links || []).map((l) => l.id)]));
  return live
    .filter(({ device }) => device.id !== card.id && !claimed.has(device.id))
    .map(({ device, driverId }) => ({ device, driverId, family: familyOf(device, driverId) }))
    .filter((m) => m.family && m.family.key === family.key && !m.family.companion && m.family.cable !== false)
    .sort((a, b) => Number(b.family.cable === true) - Number(a.family.cable === true));
}

// True for a connected id that belongs to a card as its cable identity (or comes with its receiver),
// so Add device can leave it out. A card that is itself a cable id takes no other cable: that is a second device.
function belongsToCard(device, driverId, cards) {
  const family = familyOf(device, driverId);
  if (!family || family.manyModels || (family.cable !== true && !family.companion)) return false;
  const same = cards.filter((c) => !c.hidden).map(familyOfCard).filter((f) => f && f.key === family.key);
  return same.length === 1 && (family.companion === true || same[0].cable !== true);
}

module.exports = { familyOf, familyOfCard, cableMembers, belongsToCard };

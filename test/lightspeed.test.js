// One Lightspeed receiver, several devices: each paired device gets its own card.
// Byte fixtures are what the G913 TKL / G502 X receiver (046d:c547) sent while investigating #210.
const test = require('node:test');
const assert = require('node:assert');
const Module = require('node:module');

const load = Module._load;
Module._load = function (request, ...rest) {
  if (request === 'node-hid') return {};
  return load.call(this, request, ...rest);
};
const lightspeed = require('../src/main/hid/drivers/lightspeed');
const { identityOf, planMerges, planReceiverMoves } = require('../src/main/identity');
Module._load = load;

const hex = (t) => t.split(' ').map((b) => parseInt(b, 16));

test('pairing info: wireless PID and kind from the bytes the G913 TKL / G502 X receiver sent', () => {
  assert.deepEqual(lightspeed.parsePairing(hex('20 07 08 40 8e 11 00 01 b3')), { wpid: 0x408e, kind: 1 });
  assert.deepEqual(lightspeed.parsePairing(hex('21 08 08 40 9f 11 00 02 b1')), { wpid: 0x409f, kind: 2 });
  assert.equal(lightspeed.parsePairing(hex('22 00 00 00 00 00 00 00')), null);
});

test('device name: length then ASCII', () => {
  const name = [0x40, 8, ...Buffer.from('G913 TKL')];
  assert.equal(lightspeed.parseName(name), 'G913 TKL');
  assert.equal(lightspeed.parseName([0x41, 0]), null);
  // what the receiver actually answered for slots 1 and 2 (after 11 ff 83 b5)
  assert.equal(lightspeed.parseName(hex('40 08 47 39 31 33 20 54 4b 4c 00 00 00 00 00 00')), 'G913 TKL');
  assert.equal(lightspeed.parseName(hex('41 09 47 35 30 32 20 58 20 4c 53 00 00 00 00 00')), 'G502 X LS');
});

test('a child keeps its id across slots and takes the receiver short name', () => {
  const parent = { id: '1133:50503:ABC', vendorId: 0x046d, productId: 0xc547, serialNumber: 'ABC', product: 'USB Receiver', manufacturer: 'Logitech', channels: [] };
  const a = lightspeed.childOf(parent, { slot: 1, wpid: 0x408e, kind: 1, name: 'G913 TKL' });
  const b = lightspeed.childOf(parent, { slot: 2, wpid: 0x408e, kind: 1, name: 'G913 TKL' });
  assert.equal(a.id, '1133:50503:ABC:408e');
  assert.equal(a.id, b.id);
  assert.equal(a.product, 'G913 TKL');
  assert.deepEqual(a.receiver, { slot: 1, wpid: 0x408e, kind: 1 });
  assert.equal(a.identity, undefined);
  assert.equal(lightspeed.childOf(parent, { slot: 2, wpid: 0x409f, kind: 2, name: null }).product, 'Logitech mouse');
});

test('a child carries the device type from the pairing info', () => {
  const parent = { id: 'R', vendorId: 0x046d, productId: 0xc547, channels: [] };
  assert.equal(lightspeed.childOf(parent, { slot: 1, wpid: 0x408e, kind: 1, name: 'G913 TKL' }).deviceType, 'keyboard');
  assert.equal(lightspeed.childOf(parent, { slot: 2, wpid: 0x409f, kind: 2, name: 'G502 X LS' }).deviceType, 'mouse');
  assert.ok(!('deviceType' in lightspeed.childOf(parent, { slot: 3, wpid: 0x4001, kind: 4, name: null })));
});

test('only receivers that hold several devices, with both HID++ collections, are targets', () => {
  const ch = [{ usagePage: 0xff00, usage: 1 }, { usagePage: 0xff00, usage: 2 }];
  assert.equal(lightspeed.isTarget({ vendorId: 0x046d, productId: 0xc547, channels: ch }), true);
  assert.equal(lightspeed.isTarget({ vendorId: 0x046d, productId: 0xc548, channels: ch }), true);
  assert.equal(lightspeed.isTarget({ vendorId: 0x046d, productId: 0xc52b, channels: ch }), false);
  assert.equal(lightspeed.isTarget({ vendorId: 0x046d, productId: 0xc547, channels: [ch[1]] }), false);
});

test('children of a receiver whose serial looks like a Bluetooth address are never merged', () => {
  const serial = '0123456789ab';
  const live = { id: `1133:50503:${serial}:408e`, serialNumber: serial };
  assert.equal(identityOf(live), null);
  const saved = { a: { id: `1133:50503:${serial}:408e` }, b: { id: `1133:50503:${serial}:409f` } };
  assert.equal(identityOf(saved.a), null);
  assert.deepEqual(planMerges(saved), []);
  const livePair = { a: { id: `1133:50503:${serial}:408e`, serialNumber: serial }, b: { id: `1133:50503:${serial}:409f`, serialNumber: serial } };
  assert.deepEqual(planMerges(livePair), []);
  assert.equal(identityOf({ id: `1133:50503:${serial}` }), `mac:${serial}`); // unchanged for others
});

// ---- the receiver's card from before ----

test("a receiver's old card moves to the device in its lowest slot, the one it was reading", () => {
  const parentId = '1133:50503:ABC';
  const parent = { id: parentId, expanded: true };
  const mouse = { id: `${parentId}:409f`, product: 'G502 X LS', receiver: { slot: 2, wpid: 0x409f, kind: 2 } };
  const keyboard = { id: `${parentId}:408e`, product: 'G913 TKL', receiver: { slot: 1, wpid: 0x408e, kind: 1 } };
  const card = { id: parentId, driverId: 'hidpp', customName: 'Desk' };
  const moves = planReceiverMoves({ [parentId]: card }, [parent, mouse, keyboard]);
  assert.deepEqual(moves, [{ from: card, to: keyboard }]);
});

test('a receiver card stays where it is when there is nowhere to move it', () => {
  const parentId = '1133:50503:ABC';
  const keyboard = { id: `${parentId}:408e`, product: 'G913 TKL', receiver: { slot: 1, wpid: 0x408e, kind: 1 } };
  const card = { id: parentId, driverId: 'hidpp' };
  // the receiver could not be asked for its devices
  assert.deepEqual(planReceiverMoves({ [parentId]: card }, [{ id: parentId }]), []);
  // the device already has a card of its own
  const own = { id: keyboard.id, driverId: 'hidpp' };
  assert.deepEqual(planReceiverMoves({ [parentId]: card, [own.id]: own }, [{ id: parentId, expanded: true }, keyboard]), []);
  // ...or belongs to another card as one of its connections
  const other = { id: 'x', driverId: 'hidpp', links: [{ id: keyboard.id, driverId: 'hidpp' }] };
  assert.deepEqual(planReceiverMoves({ [parentId]: card, x: other }, [{ id: parentId, expanded: true }, keyboard]), []);
  // a card read by another driver is the user's own setup
  const generic = { id: parentId, driverId: 'generic' };
  assert.deepEqual(planReceiverMoves({ [parentId]: generic }, [{ id: parentId, expanded: true }, keyboard]), []);
  // no card for the receiver
  assert.deepEqual(planReceiverMoves({}, [{ id: parentId, expanded: true }, keyboard]), []);
});

// ---- expanding a receiver into its devices ----

const RECEIVER = {
  id: '1133:50503:ABC', vendorId: 0x046d, productId: 0xc547, serialNumber: 'ABC', product: 'USB Receiver', manufacturer: 'Logitech',
  channels: [{ path: 'short', usagePage: 0xff00, usage: 1 }, { path: 'long', usagePage: 0xff00, usage: 2 }],
};
const KEYBOARD = { pairing: hex('20 07 08 40 8e 11 00 01 b3'), name: [0x40, 8, ...Buffer.from('G913 TKL')] };
const MOUSE = { pairing: hex('21 08 08 40 9f 11 00 02 b1'), name: [0x41, 9, ...Buffer.from('G502 X LS')] };

// Answers per sub-address; anything not listed is an empty slot (the receiver's 0x8F error).
function receiverAnswering(slots, calls = []) {
  const table = {};
  slots.forEach((dev, i) => {
    if (!dev) return;
    table[0x20 + i] = [0x20 + i, ...dev.pairing.slice(1)];
    table[0x40 + i] = [0x40 + i, ...dev.name.slice(1)];
  });
  return () => async (sub) => {
    calls.push(sub);
    if (table[sub]) return table[sub];
    throw new Error('register error 9');
  };
}
const failing = (message, calls = []) => () => async (sub) => { calls.push(sub); throw new Error(message); };

test('a receiver lists one child per paired device, after the receiver itself', async () => {
  lightspeed._reset();
  const out = await lightspeed.expandReceivers([RECEIVER], { ask: receiverAnswering([KEYBOARD, MOUSE]) });
  assert.deepEqual(out.map((d) => d.id), ['1133:50503:ABC', '1133:50503:ABC:408e', '1133:50503:ABC:409f']);
  assert.equal(out[0].expanded, true);
  assert.deepEqual(out.slice(1).map((d) => d.receiver.slot), [1, 2]);
  assert.deepEqual(out.slice(1).map((d) => d.product), ['G913 TKL', 'G502 X LS']);
  assert.equal(out[1].expanded, undefined);
});

test('non-target devices are never asked', async () => {
  lightspeed._reset();
  const calls = [];
  const unifying = { ...RECEIVER, id: '1133:50475:B', productId: 0xc52b };
  const other = { ...RECEIVER, id: '4660:1:C', vendorId: 0x1234, productId: 0xc547 };
  const out = await lightspeed.expandReceivers([unifying, other], { ask: receiverAnswering([KEYBOARD], calls) });
  assert.deepEqual(calls, []);
  assert.deepEqual(out, [unifying, other]);
});

test('a receiver with nothing paired is returned as it is', async () => {
  lightspeed._reset();
  const out = await lightspeed.expandReceivers([RECEIVER], { ask: receiverAnswering([]) });
  assert.deepEqual(out, [RECEIVER]);
});

test('a second listing does not ask again, a fresh one does', async () => {
  lightspeed._reset();
  const calls = [];
  const ask = receiverAnswering([KEYBOARD, MOUSE], calls);
  await lightspeed.expandReceivers([RECEIVER], { ask });
  const asked = calls.length;
  const again = await lightspeed.expandReceivers([RECEIVER], { ask });
  assert.equal(calls.length, asked);
  assert.equal(again.length, 3);
  await lightspeed.expandReceivers([RECEIVER], { ask, fresh: true });
  assert.ok(calls.length > asked);
});

test('slots swapped on a fresh listing keep the same child ids', async () => {
  lightspeed._reset();
  const first = await lightspeed.expandReceivers([RECEIVER], { ask: receiverAnswering([KEYBOARD, MOUSE]) });
  const swapped = await lightspeed.expandReceivers([RECEIVER], { ask: receiverAnswering([MOUSE, KEYBOARD]), fresh: true });
  const slotOf = (list, id) => list.find((d) => d.id === id).receiver.slot;
  assert.deepEqual(swapped.map((d) => d.id).sort(), first.map((d) => d.id).sort());
  assert.equal(slotOf(swapped, '1133:50503:ABC:408e'), 2);
  assert.equal(slotOf(swapped, '1133:50503:ABC:409f'), 1);
});

test('no answer keeps the previous children', async () => {
  lightspeed._reset();
  await lightspeed.expandReceivers([RECEIVER], { ask: receiverAnswering([KEYBOARD, MOUSE]) });
  const out = await lightspeed.expandReceivers([RECEIVER], { ask: failing('timeout waiting for register reply'), fresh: true });
  assert.deepEqual(out.map((d) => d.id), ['1133:50503:ABC', '1133:50503:ABC:408e', '1133:50503:ABC:409f']);
});

test('an I/O failure keeps the previous children', async () => {
  lightspeed._reset();
  assert.deepEqual(await lightspeed.expandReceivers([RECEIVER], { ask: failing('could not write') }), [RECEIVER]);
  await lightspeed.expandReceivers([RECEIVER], { ask: receiverAnswering([KEYBOARD]), fresh: true });
  const out = await lightspeed.expandReceivers([RECEIVER], { ask: failing('could not write'), fresh: true });
  assert.deepEqual(out.map((d) => d.id), ['1133:50503:ABC', '1133:50503:ABC:408e']);
});

test('unpairing everything drops the children', async () => {
  lightspeed._reset();
  await lightspeed.expandReceivers([RECEIVER], { ask: receiverAnswering([KEYBOARD, MOUSE]) });
  assert.deepEqual(await lightspeed.expandReceivers([RECEIVER], { ask: receiverAnswering([]), fresh: true }), [RECEIVER]);
  assert.deepEqual(await lightspeed.expandReceivers([RECEIVER], { ask: receiverAnswering([KEYBOARD]) }).then((l) => l.length), 2);
});

test('an unplugged receiver is forgotten', async () => {
  lightspeed._reset();
  const calls = [];
  const ask = receiverAnswering([KEYBOARD], calls);
  await lightspeed.expandReceivers([RECEIVER], { ask });
  await lightspeed.expandReceivers([], { ask });
  const asked = calls.length;
  await lightspeed.expandReceivers([RECEIVER], { ask });
  assert.ok(calls.length > asked);
});

test('serialize runs calls on one key one at a time', async () => {
  lightspeed._reset();
  const log = [];
  const step = (name, fail) => async () => {
    log.push(`${name}+`);
    await new Promise((r) => setTimeout(r, 10));
    log.push(`${name}-`);
    if (fail) throw new Error('boom');
  };
  const a = lightspeed.serialize('k', step('a', true));
  const b = lightspeed.serialize('k', step('b'));
  const c = lightspeed.serialize('other', step('c'));
  await assert.rejects(a, /boom/);
  await b;
  await c;
  const order = log.filter((e) => e[0] !== 'c');
  assert.deepEqual(order, ['a+', 'a-', 'b+', 'b-']);
  assert.ok(log.indexOf('c+') < log.indexOf('a-')); // another key does not wait
});

// ---- the register exchange itself ----

test('register requests and replies match what the receiver sent', () => {
  const pad20 = (b) => b.concat(new Array(20 - b.length).fill(0));
  assert.deepEqual(lightspeed.request(0x20), [0x10, 0xff, 0x83, 0xb5, 0x20, 0x00, 0x00]);
  const reply = pad20([0x11, 0xff, 0x83, 0xb5, 0x20, 0x07, 0x08, 0x40, 0x8e]);
  assert.equal(lightspeed.replyTo(reply, 0x20)[0], 0x20);
  assert.equal(lightspeed.parsePairing(lightspeed.replyTo(reply, 0x20)).wpid, 0x408e);
  assert.equal(lightspeed.replyTo(reply, 0x21), null);
  assert.throws(() => lightspeed.replyTo([0x10, 0xff, 0x8f, 0x83, 0xb5, 0x09, 0x00], 0x20), /register error 9/);
  assert.equal(lightspeed.replyTo(pad20([0x11, 0x01, 0x83, 0xb5, 0x20]), 0x20), null); // a device's own report
  assert.equal(lightspeed.replyTo([0x10, 0x01, 0x8f, 0x83, 0xb5, 0x09, 0x00], 0x20), null);
});

// ---- from the final review ----

const failingAt = (answers, badSub, message) => () => {
  const ask = answers();
  return async (sub) => { if (sub === badSub) throw new Error(message); return ask(sub); };
};

test('an I/O failure partway through keeps the previous children', async () => {
  lightspeed._reset();
  await lightspeed.expandReceivers([RECEIVER], { ask: receiverAnswering([KEYBOARD, MOUSE]) });
  const out = await lightspeed.expandReceivers([RECEIVER], { ask: failingAt(receiverAnswering([KEYBOARD, MOUSE]), 0x21, 'could not write'), fresh: true });
  assert.deepEqual(out.map((d) => d.id), ['1133:50503:ABC', '1133:50503:ABC:408e', '1133:50503:ABC:409f']);
});

test('a slot that only timed out keeps the device it had', async () => {
  lightspeed._reset();
  await lightspeed.expandReceivers([RECEIVER], { ask: receiverAnswering([KEYBOARD, MOUSE]) });
  const out = await lightspeed.expandReceivers([RECEIVER], { ask: failingAt(receiverAnswering([KEYBOARD, MOUSE]), 0x21, 'timeout waiting for register reply'), fresh: true });
  assert.deepEqual(out.map((d) => d.id), ['1133:50503:ABC', '1133:50503:ABC:408e', '1133:50503:ABC:409f']);
  assert.equal(out[2].receiver.slot, 2);
});

test('a device found in a new slot is not also kept in the old one that timed out', async () => {
  lightspeed._reset();
  await lightspeed.expandReceivers([RECEIVER], { ask: receiverAnswering([KEYBOARD, MOUSE]) });
  const moved = failingAt(receiverAnswering([KEYBOARD, null, MOUSE]), 0x21, 'timeout waiting for register reply');
  const out = await lightspeed.expandReceivers([RECEIVER], { ask: moved, fresh: true });
  assert.deepEqual(out.map((d) => d.id), ['1133:50503:ABC', '1133:50503:ABC:408e', '1133:50503:ABC:409f']);
  assert.equal(out[2].receiver.slot, 3);
});

test('two c547 receivers without a serial (one id): each is asked for its own devices (#487)', async () => {
  lightspeed._reset();
  const p = (hash, col, n) => `\\\\?\\HID#VID_046D&PID_C547&MI_02&Col0${col}#8&${hash}&0&000${n}#{4d1e55b2-f16f-11cf-88cb-001111000030}`;
  const both = {
    id: '1133:50503:', vendorId: 0x046d, productId: 0xc547, serialNumber: '', product: 'USB Receiver', manufacturer: 'Logitech',
    channels: [
      { path: p('aaaa', 1, 0), usagePage: 0xff00, usage: 1 }, { path: p('aaaa', 2, 1), usagePage: 0xff00, usage: 2 },
      { path: p('bbbb', 1, 0), usagePage: 0xff00, usage: 1 }, { path: p('bbbb', 2, 1), usagePage: 0xff00, usage: 2 },
    ],
  };
  const PROX = { pairing: hex('20 07 08 40 93 11 00 02 b1'), name: [0x40, 5, ...Buffer.from('PRO X')] };
  const G515 = { pairing: hex('20 07 08 40 b4 11 00 01 b1'), name: [0x40, 11, ...Buffer.from('G515 LS TKL')] };
  const asked = [];
  const ask = (receiver) => {
    const path = receiver.channels[0].path;
    asked.push(path);
    return receiverAnswering([path.includes('aaaa') ? PROX : G515])();
  };
  const out = await lightspeed.expandReceivers([both], { ask });
  assert.deepEqual(out.map((d) => d.id), ['1133:50503:', '1133:50503::4093', '1133:50503::40b4']);
  assert.deepEqual(out.slice(1).map((d) => d.product), ['PRO X', 'G515 LS TKL']);
  assert.ok(out[1].channels.every((c) => c.path.includes('aaaa')));
  assert.ok(out[2].channels.every((c) => c.path.includes('bbbb')));
  assert.equal(asked.length, 2);
  // the G515's receiver unplugged: its card goes, the PRO X stays without asking again
  const one = { ...both, channels: both.channels.slice(0, 2) };
  const again = await lightspeed.expandReceivers([one], { ask });
  assert.deepEqual(again.map((d) => d.id), ['1133:50503:', '1133:50503::4093']);
  assert.equal(asked.length, 3); // one receiver alone is keyed by its id, as before: asked once more
  const third = await lightspeed.expandReceivers([one], { ask });
  assert.deepEqual(third.map((d) => d.id), ['1133:50503:', '1133:50503::4093']);
  assert.equal(asked.length, 3);
});

// Issue #619: a PRO X2 SUPERSTRIKE on its c54d receiver and on its cable (c0a8) stayed two cards, because the
// receiver's card said nothing about which mouse it was. Split per device, the mouse is asked in its slot, and
// its unit id is the one the cable gives (49a0f6c0, also the cable's USB serial). The wireless PID is made up.
test('a mouse on a c54d receiver and on its own cable becomes one card (#619)', async () => {
  const { identityFromInfo } = require('../src/main/hid/drivers/hidpp');
  lightspeed._reset();
  const receiver = { ...RECEIVER, id: '1133:50509:365E39523036', productId: 0xc54d, serialNumber: '365E39523036' };
  const mouse = { pairing: hex('20 07 08 40 b1 11 00 02 b3'), name: [0x40, 11, ...Buffer.from('PRO X2 SUPE')] };
  const live = await lightspeed.expandReceivers([receiver], { ask: receiverAnswering([mouse]) });
  const child = live.find((d) => d.receiver);
  assert.equal(child.id, '1133:50509:365E39523036:40b1');

  const old = { id: receiver.id, driverId: 'hidpp', product: 'USB Receiver', identity: 'mac:365e39523036' };
  const cable = { id: '1133:49320:49A0F6C0', driverId: 'hidpp', product: 'PRO X2 SUPERSTRIKE' };
  const moves = planReceiverMoves({ [old.id]: old, [cable.id]: cable }, live);
  assert.deepEqual(moves.map((m) => [m.from.id, m.to.id]), [[old.id, child.id]]);

  const identity = identityFromInfo(hex('03 49 a0 f6 c0 00 06 40 b1 c0 a8 00 00 01'));
  const moved = { ...old, id: child.id, product: child.product, identity: null };
  assert.equal(identityOf(moved), null); // the receiver's serial no longer stands for the mouse
  const cards = { [child.id]: { ...moved, identity }, [cable.id]: { ...cable, identity } };
  const plans = planMerges(cards);
  assert.equal(plans.length, 1);
  assert.deepEqual([plans[0].keep.id, ...plans[0].drop.map((c) => c.id)].sort(), [cable.id, child.id].sort());
});

// More table entries: the mice added for 3.0 (research wave 1, .claude/notes/research). Each one says where its
// bytes come from. None of them is confirmed on hardware by us (unconfirmed.js). table.js passes its helpers in.
const { pad } = require('./exchange');
const { percentOf } = require('./zowie');

module.exports = ({ OFFLINE, levelIn, nordicRequest, nordicBattery, vaxeeStep, ninjutsoSteps, finalmouseBattery, pulsarSteps, gwolvesOld, gwolvesNew,
  sonixSteps, pmoReply, atkEvisionStart, atkEvisionPower, bytechKeyboard }) => {
  const charging = (reading) => (reading && reading.capacity ? { ...reading, charging: true } : reading);
  const onCable = (step) => ({ ...step, parse: (...args) => charging(step.parse(...args)) });

  // Ninjutso Sora V2 and Sprime PM1 (NinjaForce; read on a Sora V2 by krisgfx9): feature report 5, 05 15 ..: level at
  // 9 (0 = 100), charging at 10, full at 11, 12 = online on a receiver, always 0 on a cable.
  const soraV2 = (length, wired) => ({
    via: 'feature', request: pad([0x05, 0x15, 0x00, 0x00, 0x01, 0x00, 0x00, length], 32), reportId: 0x05, length: 32, wait: 60, tries: 4,
    parse(f) {
      if (f.length < 13 || f[0] !== 0x05 || f[1] !== 0x15 || f[9] > 100) return null;
      if (!f[9] && !f[10] && !f[11] && !f[12]) return null; // the question read back, or a sleeping mouse
      if (!wired && !f[12]) return null;
      return { capacity: f[9] || 100, charging: f[10] !== 0 };
    },
  });
  const soraV2Entry = (name, productIds, wired) => ({
    name: wired ? `${name} (cable)` : name, family: name, kind: 'mouse', wired, vendorId: 0x1915, productIds,
    channel: { usagePage: 0xffa0, usage: 0x01 }, steps: [soraV2(0x04, wired)], fallbackSteps: [soraV2(0x00, wired)],
  });

  // Finalmouse Starlight X (XPANEL): the UltralightX's payloads with report 1 out and report 2 in.
  const slx = { request: [0x01, 0x02, 0xe0, 0x00], timeoutMs: 3000, parse: (f, id, reading) => finalmouseBattery(f, id, reading, 0x02) };
  const slxEntry = (name, productIds, wired) => ({
    name, family: 'Finalmouse Starlight X', kind: 'mouse', wired, vendorId: 0x361d, productIds, channel: [{ usagePage: 0xff00, usage: 0x01 }, { usagePage: 0xff00 }],
    steps: [{ request: [0x01, 0x02, 0xb9, 0x00], noReply: true, wait: 30, parse: () => null }, slx],
  });

  // Scyrox's 395a mice (S-center 2.0; ScyroxTray): 08 2E, the checksum at the end: level at 4, 5 = charging, 6 = the
  // mouse is connected, 62 = 0 when all is well. Pushes (0E, 20, 2A) are skipped.
  const scyrox = {
    request: pad([0x08, 0x2e], 63).concat([0x36]),
    parse: (f) => (f.length < 63 || f[0] !== 0x08 || f[1] !== 0x2e || f[62] !== 0 ? null
      : f[6] !== 1 ? (f[4] ? OFFLINE : null) : levelIn(f[4], f[5] === 1)),
  };
  const odd = [0x03, 0x05, 0x07, 0x09, 0x0b, 0x0d, 0x0f, 0x11, 0x13, 0x15];

  // AULA's mice (hub.aulacn.com, its HX SDK, 0B 81 = status): 17 charging, 18 level, 19 full.
  const aulaMouse = {
    request: pad([0x0b, 0x81], 8),
    parse: (f) => (f.length < 20 || f[0] !== 0x0b || f[1] !== 0x81 ? null : levelIn(f[18], f[17] === 1 && f[19] !== 1)),
  };
  const aulaMice = (name, vendorId, productIds, wired) => ({
    name, family: 'AULA mice', kind: 'mouse', wired, vendorId, productIds, channel: { usagePage: 0xffa8, usage: 0x02 }, steps: [aulaMouse],
  });

  // G-Wolves models on the old protocol (mouse.fit env-models.json, IsNewProtocol 0): [cable, receivers, name].
  const GWOLVES_OLD = [
    [0x7904, [0x7913], 'HT-S2'], [0x7908, [0x7917], 'HT-S2 Pro'], [0x3708, [0x3717], 'Fenrir Max'], [0x5308, [0x5317], 'HTS Ultra'],
    [0x7704, [0x7713], 'HTR'], [0x7708, [0x7717], 'HTR Pro'], [0x5808, [0x5817, 0x5807], 'HSK Pro'], [0x5408, [0x5417, 0x5407], 'HTS Plus'],
    [0x5708, [0x5717, 0x5707], 'HTX'], [0x5908, [0x5917, 0x5907], 'HSK Plus'], [0x7204, [0x7203], 'HSK Lite'], [0x5804, [0x5803], 'HSK Pro ACE'],
    [0x5404, [0x5403], 'HTS Plus ACE'], [0x5704, [0x5703], 'HTX ACE'], [0x5904, [0x5903], 'HSK Plus ACE'], [0x001a, [0x00aa], 'HT-S ACE'],
  ];
  const gwolves = ([cable, receivers, model]) => [[receivers, 1, false], [[cable], 0, true]].map(([productIds, link, wired]) => ({
    name: `G-Wolves ${model}${wired ? ' (cable)' : ''}`, kind: 'mouse', wired, vendorId: 0x33e4, productIds, channel: { usagePage: 0xffff }, steps: [gwolvesOld(link)],
  }));

  // Darmoshark's 8K generation: the receiver is asked straight (01), and 03 .. 00 is its answer for a sleeping mouse.
  const darmosharkV2 = {
    request: nordicRequest(0x01, 0x1e),
    parse: (f) => (f.length >= 64 && f[0] === 0x01 && f[2] === 0x87 && f[3] === 0x03 && f[4] === 0 ? OFFLINE : nordicBattery(f)),
  };
  // Waizowl TRIAINA 8K (owlnest.waizowl.com): the same frame with the level at 11 and 4 = awake.
  const triaina = (type, last) => ({
    request: nordicRequest(type, last),
    parse: (f) => (f.length < 64 || (f[0] & 0x3f) !== 0x01 || (f[3] !== 1 && f[3] !== 3) ? null : f[4] !== 1 ? OFFLINE : levelIn(f[11], null)),
  });
  const NORDIC = { usagePage: 0xff0a, usage: 0x01 };

  // DAREU's TG frame and Keychron's are in table.js. HECATE G5M PRO Dual 8K (krisgfx9, on hardware): A1 02 .. holds
  // 02 25 01 <level> 02 26 01 <state>; BC = charging with no level given.
  const g5mPro = {
    request: pad([0xa0, 0x02], 64),
    parse: (f) => (f.length < 34 || f[0] !== 0xa1 || f[1] !== 0x02 || f[27] !== 0x25 || f[31] !== 0x26 ? null
      : f[29] === 0xbc ? { _noLevel: true } : levelIn(f[29], (f[33] === 1 || f[33] === 3) && f[29] < 100)),
  };
  // Sony INZONE Mouse-A (HaloBattery; inzone-mac PROTOCOL.md): A0 04 = four steps, A0 09 = 1 while charging.
  const inzoneMouse = (index, parse, extra) => ({
    request: pad([0x00, 0xa0, index], 65), ...extra, parse: (f) => (f.length < 5 || f[0] !== 0xa0 || f[1] !== index || !f[3] ? null : parse(f[4])),
  });
  const inzoneSteps = [
    inzoneMouse(0x03, (v) => (v === 0xdd ? OFFLINE : v === 0xcc ? {} : null), { optional: true, timeoutMs: 600 }), // the link
    inzoneMouse(0x04, (v) => (v > 3 ? null : { capacity: [15, 40, 65, 90][v] })), inzoneMouse(0x09, (v) => ({ charging: v === 1 }), { optional: true })];
  // ROCCAT Kone Pro Air (OpenMouse, on hardware): 90 0A 04 .. <charging at 6> .. <level at 10>; 90 0A 03 = asleep.
  const konePro = {
    request: pad([0x00, 0x90, 0x0a], 65),
    parse: (f) => (f.length < 11 || f[0] !== 0x90 || f[1] !== 0x0a ? null : f[2] === 0x03 ? OFFLINE : f[2] !== 0x04 ? null : levelIn(f[10], f[6] === 1)),
  };
  // AULA SC580SE (F's reader, on hardware): feature report 0C, level at 18, 19 = 1 charging, 2 full.
  const sc580se = {
    via: 'feature', request: pad([0x0c, 0x01, 0x20, 0x00, 0x01], 33), reportId: 0x0c, length: 33, wait: 40, tries: 3,
    parse: (f) => (f.length < 22 || f[0] !== 0x0c || f[2] !== 0x20 || f[3] !== 0 || !f[6] || !f[21] ? null : levelIn(f[18], f[19] === 1)),
  };
  // Pulsar ZywOo The Chosen X (bb.pulsar.gg): B4 = battery; A3 no mouse, A7 not ready, so it is asked again.
  const chosenX = {
    request: pad([0x00, 0xb4], 65), timeoutMs: 700,
    parse: (f) => (f[0] === 0xa3 ? OFFLINE : f.length < 7 || f[0] !== 0xb4 ? null : levelIn(f[1], f[6] === 1)),
  };
  // ZOWIE EC-CW (two projects, D0 0F 55 EC on hardware): <mV lo hi> <level> EC. Only A5 03 is ever sent: other
  // commands restart the receiver and unpair the mouse.
  const ecCw = (wired) => ({
    request: pad([0x00, 0xa5, 0x03], 65),
    parse(f) {
      if (f.length < 4 || f[3] !== 0xec) return null;
      const mv = f[0] | (f[1] << 8);
      if (mv === 0) return OFFLINE;
      if (mv < 2500 || mv > 4500 || f[2] > 100) return null;
      return { capacity: f[2] || percentOf(mv), charging: wired ? true : null, voltageMv: mv };
    },
  });
  const VENDOR_PAGES = [{ usagePage: 0x00ff }, ...Array.from({ length: 256 }, (_, i) => ({ usagePage: 0xff00 + i }))];
  // Xiaomi Mi Mouse 4 Pro (krisgfx9, on hardware).
  const xiaomi = {
    request: pad([0x00, 0x00, 0x16], 33),
    parse(f) { const o = f[0] === 0x16 ? 0 : f[1] === 0x16 ? 1 : -1; return o < 0 || f[o + 1] !== 0x02 || f[o + 2] !== 0x01 ? null : levelIn(f[o + 3], null); },
  };
  // MCHOSE G3, the first one (an owner's capture and mchose_battery_tray): 09 0A 05 <level>, FF while charging, about
  // every 48 s; 09 0A 02 00 = asleep. There is nothing to ask.
  const mchoseG3 = { via: 'listen', parse: (f) => (f.length < 4 || f[0] !== 0x09 || f[1] !== 0x0a ? null : f[2] === 0x02 && f[3] === 0 ? OFFLINE : f[2] === 0x05 ? levelIn(f[3], false) : null) };
  // Rapoo's own web driver: the SE mice send report 8 with the level at 8, the M510 Silent report BC with it at 6.
  const rapooSe = { via: 'listen', parse: (f) => (f.length < 19 || f[0] !== 0x08 || !(f[18] & 0x80) ? null : levelIn(f[8], f[7] === 2)) };
  const rapooM510 = { via: 'listen', parse: (f) => (f.length < 7 || f[0] !== 0xbc || f[1] === 0xff || (f[5] !== 1 && f[5] !== 2) ? null : levelIn(f[6], f[5] === 2)) };
  const rapooUltraV2 = {
    request: pad([0x04, 0xb3, 0x00, 0xad, 0x06], 64),
    parse: (f) => (f.length < 10 || f[0] !== 0x04 || f[3] !== 0xad || f[7] !== 0 ? null : levelIn(f[8], f[9] === 1)),
  };
  // VGN's "ry-mouse" mice on their cable (hub.vgnlab.com); their receivers are in gearhub.js.
  const vgnRy = {
    via: 'feature', request: pad([0x00, 0x8a, 0, 0, 0, 0, 0, 0, 0x75], 65), reportId: 0x00, length: 65, wait: 30, tries: 4,
    parse: (f) => (f.length < 3 || f[1] === 0x8a && f[8] === 0x75 ? null : levelIn(f[2], true)),
  };
  // Royal Kludge MG6 Pro (drive.rkgaming.com): mV at 4-5, level at 6-7, 10 = on the cable.
  const mg6 = {
    request: pad([0x00, 0x00, 0x01, 0x01, 0x02, 0x01], 65),
    parse: (f) => (f.length < 11 || (f[0] & 0x1f) !== 1 || (f[1] & 0x0f) !== 1 || f[2] !== 2 || !(f[3] & 0x10) ? null : levelIn(f[6] | (f[7] << 8), f[10] === 1)),
  };
  // IQUNIX Q101 (ez.iqunix.com): ATK's Holtek form: asked with a feature report, answered with an input report.
  const q101 = {
    via: 'feature-input', request: pad([0x00, 0x82], 9),
    parse: (f) => (f.length < 10 || f[0] !== 0x82 ? null : f[9] !== 1 ? OFFLINE : levelIn(f[8] & 0x7f, f[8] >= 0x80)),
  };
  // AJAZZ's SONiX keyboards on their cable (ajazz.driveall.cn): the whole device info in one 48-byte packet, level at 25,
  // charging at 26 (MyFinder read the 8039 so); on 32-byte reports in two packets, as on the dongles.
  // Up to six pages are asked twice each, and a whole read may take 12 s: a short wait for each.
  const SONIX_WAIT = { timeoutMs: 700 };
  const sonixCable = {
    request: pad([0x00, 0xaa, 0x10, 0x30, 0, 0, 0, 0x01], 65), ...SONIX_WAIT,
    parse: (f) => (f.length < 27 || f[0] !== 0x55 || f[1] !== 0x10 || f[3] || f[4] ? null : levelIn(f[25], f[26] === 1 || f[26] === 2)),
  };
  const SONIX_PAGES = [{ usagePage: 0xff68 }, { usagePage: 0xff80 }, { usagePage: 0xff60 }, { usagePage: 0xff00 }, { usagePage: 0xff01 }, { usagePage: 0xff1b }];
  // AJAZZ's mice on SONiX chips (the same driver): A0 = the mouse's info, 24 the mode, 25 the level, 26 charging. It
  // sends 55 FB 02 <charging> <level> by itself.
  const sonixMouse = (length, data, last) => ({
    request: pad([0x00, 0xaa, 0xa0, data, 0, 0, 0, last], length), ...SONIX_WAIT,
    parse: (f) => (f.length < 5 || f[0] !== 0x55 ? null
      : f[1] === 0xfb && f[2] === 0x02 ? levelIn(f[4], f[3] === 1)
        : f.length < 27 || f[1] !== 0xa0 ? null : levelIn(f[25], f[26] === 1)),
  });
  const SONIX_MOUSE = { steps: [sonixMouse(65, 0x38, 1)], fallbackSteps: [sonixMouse(33, 0x18, 0)], fallbackOnRefusal: true };
  // ATK's "HFD" keyboards (ATK HUB): AA FD asks a receiver whether the keyboard is there, 02 96 24 the level.
  const hfdLink = { request: pad([0x00, 0xaa, 0xfd], 33), parse: (f) => ((f[0] !== 0xaa && f[0] !== 0x55) || f[1] !== 0xfd ? null : f[2] === 1 ? {} : f[2] === 2 ? OFFLINE : null) };
  const hfdLevel = { request: pad([0x00, 0x02, 0x96, 0x24], 33), parse: (f) => (f.length < 5 || f[0] !== 0x02 || f[1] !== 0x96 || f[2] !== 0x24 ? null : levelIn(f[3], f[4] !== 0)) };
  // VGN's mice on BY Tech's SDK (hub.vgnlab.com, vendor-bytech): the hello, then 08 02 = status, sums included. 5 mode,
  // 6 linked, 7 level with charging on top; bit 7 of byte 4 is an error, bit 4 of byte 3 another frame form.
  const bytechMouse = [
    { request: [0x08, 0xfd, 0x00, 0xfa], optional: true, timeoutMs: 400, parse: (f) => (f[0] === 0x08 && f[1] === 0xfd ? {} : null) },
    {
      request: [0x08, 0x02, 0x00, 0x00, 0x00, 0xf5],
      parse(f) {
        if (f.length < 7 || f[0] !== 0x08 || (f[1] !== 0x29 && f[2] !== 0) || (f[3] & 0x10)) return null;
        if (f[1] === 0x29 && f[2] === 0x05) return levelIn(f[5] & 0x7f, f[5] >= 0x80);
        if (f[1] !== 0x02 || (f[4] & 0x80) || f.length < 8) return null;
        return f[6] !== 1 ? OFFLINE : levelIn(f[7] & 0x7f, f[7] >= 0x80);
      },
    },
  ];
  // PMO's keyboards on their cable (krisgfx9, on a Wave 75): the dongle's frames, 64 bytes long. The charging byte
  // stayed 0 on a charging keyboard; on this cable it charges anyway.
  const pmoCable = [
    { request: pad([0x00, 0xaa, 0x10, 0, 0, 0x38], 65), parse: (f) => (pmoReply(f, 0x10) ? {} : null) },
    { request: pad([0x00, 0xaa, 0x30, 0, 0, 0x18], 65), parse: (f) => (pmoReply(f, 0x30) ? levelIn(f[8], true) : null) },
    { request: pad([0x00, 0xaa, 0x11, 0, 0, 0x38], 65), noReply: true, wait: 30, parse: () => null },
  ];
  // WOB Rainy75 V2 (three projects): BE BB 06 <level> <state> ED about every 5 seconds. They differ on state 1; 2 is
  // charging in all of them.
  const rainyV2 = {
    via: 'listen', timeoutMs: 6000,
    parse: (f) => (f.length < 6 || f[0] !== 0xbe || f[1] !== 0xbb || ![0x06, 0x00, 0x0a, 0x0e].includes(f[2]) || f[5] !== 0xed ? null : levelIn(f[3], f[4] === 2)),
  };
  // Lofree Hyzen (Lofree's own web driver; f-hub and HaloBattery have the full frames): 01 starts, AA = is the
  // keyboard there, 1A = the level at 8, 02 ends. No charging flag.
  const hyzen = (command) => pad([0x04, 0x00, 0x00, command], 32);
  const hyzenReply = (f, command) => f.length >= 9 && f[0] === 0x04 && f[3] === command;
  const hyzenSteps = (receiver) => [
    { request: hyzen(0x01), noReply: true, wait: 30, parse: () => null },
    ...(receiver ? [{ request: hyzen(0xaa), parse: (f) => (!hyzenReply(f, 0xaa) ? null : f[8] ? {} : { _off: true }) }] : []),
    { request: (reading = {}) => (reading._off ? null : hyzen(0x1a)), parse: (f) => (hyzenReply(f, 0x1a) ? levelIn(f[8], receiver ? null : true) : null) },
    { request: hyzen(0x02), noReply: true, wait: 30, parse: () => null },
    ...(receiver ? [{ request: (reading = {}) => { if (reading._off) throw new Error('keyboard is off'); return null; }, parse: () => null }] : []), // only once it is ended
  ];
  // Attack Shark X3 Air and R1 PRO (the maker's web driver, "ch585"): report 3, <model> 40|41 <state> <level>, sent by
  // the mouse; 3 = charging. Nobody has shown yet that it comes without that page open.
  const ch585 = (model) => ({ via: 'listen', parse: (f) => (f.length < 5 || f[0] !== 0x03 || !model.includes(f[1]) || (f[2] !== 0x40 && f[2] !== 0x41) ? null : levelIn(f[4], f[3] === 3)) });
  // AULA F68 on its cable (AULA's and MCHOSE's hubs send the same): 87 = read, level at 8, high nibble of 9 = charging.
  const aulaF68 = {
    via: 'feature', request: pad([0x06, 0x87, 0x00, 0x00, 0x01, 0x00, 0x02], 520), reportId: 0x06, length: 520, wait: 50, tries: 4,
    parse: (f) => (f.length < 10 || f[0] !== 0x06 ? null : levelIn(f[8], (f[9] >> 4) === 1)),
  };
  const keyboard = (name, vendorId, productIds, channel, steps, extra = {}) => ({ name, kind: 'keyboard', vendorId, productIds, channel, steps, ...extra });
  const FF60 = { usagePage: 0xff60, usage: 0x61 };
  const mouse = (name, vendorId, productIds, channel, steps, extra = {}) => ({ name, kind: 'mouse', vendorId, productIds, channel, steps, ...extra });
  const cable = (family) => ({ family, wired: true });

  return [
    keyboard('AJAZZ, AULA, Epomaker keyboards (SONiX) (cable)', 0x0c45, [0x8009, 0x800a, 0x800d, 0x800f, 0x8029, 0x8033, 0x8039, 0x8043, 0x8044, 0x8045, 0x8046, 0x8049,
      0x8050, 0x8051, 0x8052, 0x8053, 0x8054, 0x8070, 0x8099, 0x809b, 0x80a0, 0x80b0, 0x80b1, 0x80b2], SONIX_PAGES, [sonixCable],
    { fallbackSteps: sonixSteps.map((step) => ({ ...step, ...SONIX_WAIT })), fallbackOnRefusal: true, manyModels: true, ...cable('AULA keyboards (SONiX)') }),
    mouse('AJAZZ mouse (SONiX receiver)', 0x0c45, [0xfef8], SONIX_PAGES, SONIX_MOUSE.steps, { ...SONIX_MOUSE, family: 'AJAZZ mouse (SONiX)' }),
    mouse('AJAZZ mouse (SONiX) (cable)', 0x0c45, [0xfb00, 0xfb01], SONIX_PAGES, SONIX_MOUSE.steps, { ...SONIX_MOUSE, ...cable('AJAZZ mouse (SONiX)') }),
    // BY Tech keyboards read with the V98Pro V4's question (VGN HUB's and ATK HUB's lists).
    ...[['VGN V87Pro V2', 0x391d, 0x2a06, 0x2015], ['VGN V108Pro', 0x391d, 0x2a08, 0x2018], ['ATK V75X Ultra', 0x373b, 0x124b, 0x1247]].flatMap(([name, vendorId, dongle, wired]) => [
      keyboard(name, vendorId, [dongle], FF60, [bytechKeyboard]), keyboard(`${name} (cable)`, vendorId, [wired], FF60, [bytechKeyboard], cable(name))]),
    ...[['Dragonfly F1 V2 SE+', 0x1a2e, 0x1033], ['Dragonfly F1 V2 Pro+', 0x1a37, 0x103e], ['Dragonfly 3 Plus', 0x1a4a, 0x1059], ['Dragonfly M3 SE+', 0x1a44, 0x1053]].flatMap(([name, receiver, wired]) => [
      mouse(`VGN ${name}`, 0x391d, [receiver], { usagePage: 0xff04, usage: 0x01 }, bytechMouse),
      mouse(`VGN ${name} (cable)`, 0x391d, [wired], { usagePage: 0xff04, usage: 0x01 }, bytechMouse, cable(`VGN ${name}`))]),
    keyboard('ATK YOGO 75 (cable)', 0x373b, [0x119b, 0x119c], FF60, [
      { request: pad([0x00, 0xaa, 0x10, 0, 0, 0, 0x01], 33), parse: atkEvisionStart }, { request: pad([0x00, 0xaa, 0x30, 0, 0, 0, 0x02], 33), parse: atkEvisionPower }], cable('ATK YOGO 75')),
    keyboard('ATK A87 PRO, A98, A98 Pro', 0x373b, [0x111f, 0x114e, 0x1152], FF60, [hfdLink, hfdLevel]),
    keyboard('ATK A87 PRO, A98, A98 Pro (cable)', 0x373b, [0x111e, 0x114d, 0x1151], FF60, [hfdLevel], cable('ATK A87 PRO, A98, A98 Pro')),
    keyboard('PMO keyboard (cable)', 0x36b0, [0x3009, 0x3004, 0x302b, 0x3012], FF60, pmoCable, { manyModels: true, ...cable('PMO keyboard (2.4G receiver)') }),
    keyboard('WOB Rainy75 V2', 0x36b0, [0x3071], FF60, [rainyV2]), keyboard('WOB Rainy75 V2 (cable)', 0x36b0, [0x3075], FF60, [rainyV2], cable('WOB Rainy75 V2')),
    keyboard('Lofree Hyzen', 0x388d, [0x0025], { usagePage: 0xff1c, usage: 0x92 }, hyzenSteps(true)),
    keyboard('Lofree Hyzen (cable)', 0x388d, [0x0024, 0x0029], { usagePage: 0xff1c, usage: 0x92 }, hyzenSteps(false), cable('Lofree Hyzen')),
    keyboard('AULA F68 (cable)', 0x258a, [0x019d], { usagePage: 0xff00, usage: 0x01 }, [aulaF68], { family: 'AULA F68', wired: true }),
    mouse('Attack Shark X3 Air, R1 PRO', 0x1a86, [0xfa60], undefined, [ch585([0x53, 0x51])]),
    mouse('Attack Shark X3 Air, R1 PRO (cable)', 0x1a86, [0xfab2, 0xfab1], undefined, [ch585([0x53, 0x51])], cable('Attack Shark X3 Air, R1 PRO')),
    soraV2Entry('Ninjutso Sora V2', [0xae1c, 0xae8c, 0xae8a], false),
    soraV2Entry('Ninjutso Sora V2', [0xae11, 0xae12, 0xae13, 0xae14, 0xae15, 0xae16], true),
    soraV2Entry('Sprime PM1', [0xac1c, 0xad8c], false), soraV2Entry('Sprime PM1', [0xac11, 0xac12, 0xac13], true),
    mouse('Ninjutso TEN (cable)', 0x093a, [0xe020, 0xea01], [{ usagePage: 0xff01 }, { usagePage: 0xff00 }, { usagePage: 0xff02 }], ninjutsoSteps, cable('Ninjutso TEN')),
    mouse('Ninjutso Sora V3 (cable)', 0x093a, [0xe021], [{ usagePage: 0xff01 }, { usagePage: 0xff00 }, { usagePage: 0xff02 }], ninjutsoSteps, cable('Ninjutso Sora V3')),
    slxEntry('Finalmouse Starlight X', [0x0300, 0x0301], false), slxEntry('Finalmouse Starlight X (cable)', [0x0310, 0x0311], true),
    mouse('Scyrox V12L, V12M, V6s, V8s, V10, LX', 0x395a, odd.map((id) => id + 1), { usagePage: 0xff00, usage: 0x02 }, [scyrox], { family: 'Scyrox' }),
    mouse('Scyrox V12L, V12M, V6s, V8s, V10, LX (cable)', 0x395a, odd, { usagePage: 0xff00, usage: 0x02 }, [scyrox], cable('Scyrox')),
    // Pulsar's eS dongle speaks VAXEE's frames (its vMouse page; HaloBattery #794 on a 5602).
    mouse('Pulsar eS Xlite, eS X2', 0x3710, [0x5602], [{ usagePage: 0xff05 }, { usagePage: 0xff00 }],
      [vaxeeStep(0x0b, (v) => (v >= 1 && v <= 20 ? { capacity: v * 5 } : null)), { ...vaxeeStep(0x10, (v) => ({ charging: v === 1 })), optional: true }]),
    mouse('Pulsar eS Xlite, eS X2 (cable)', 0x3710, [0x9604, 0x9605], [{ usagePage: 0xff05 }, { usagePage: 0xff00 }],
      [vaxeeStep(0x0b, (v) => (v >= 1 && v <= 20 ? { capacity: v * 5, charging: true } : null))], cable('Pulsar eS Xlite, eS X2')),
    mouse('Pulsar X2 V3 (cable)', 0x3710, [0x3402, 0x3406, 0x3404], [{ interface: 3 }, { usagePage: 0xffff, usage: 0x01 }], pulsarSteps, cable('Pulsar Xlite V4, X3, Feinmann (Fusion2)')),
    mouse('Pulsar ZywOo The Chosen X', 0x3710, [0x5405], { usagePage: 0x0001, usage: 0x0000 }, [chosenX], { fallbackSteps: [chosenX] }),
    mouse('Pulsar ZywOo The Chosen X (cable)', 0x3710, [0x7401, 0x7402], { usagePage: 0x0001, usage: 0x0000 }, [chosenX], { fallbackSteps: [chosenX], ...cable('Pulsar ZywOo The Chosen X') }),
    // VAXEE's mice on their cable (mousepulse and OpenMouse read 1004 and 1010 there), and newer ids from Pulsar's page.
    mouse('VAXEE wireless (8K)', 0x3057, [0x4000, 0x8000], { usagePage: 0xff05 },
      [vaxeeStep(0x0b, (v) => (v >= 1 && v <= 20 ? { capacity: v * 5 } : null)), { ...vaxeeStep(0x10, (v) => ({ charging: v !== 0 })), optional: true }], { family: 'VAXEE wireless' }),
    mouse('VAXEE wireless (cable)', 0x3057, [0x1003, 0x1004, 0x1005, 0x1006, 0x1007, 0x1008, 0x1009, 0x1010, 0x1011, 0x1012, 0x1013, 0x1014, 0x1015, 0x1016, 0x1017],
      { usagePage: 0xff05 }, [vaxeeStep(0x0b, (v) => (v >= 1 && v <= 20 ? { capacity: v * 5, charging: true } : null))], cable('VAXEE wireless')),
    ...GWOLVES_OLD.flatMap(gwolves),
    // Two sources saw the Fenrir answer two different frames, so the second is asked when the first gets no answer.
    mouse('G-Wolves Fenrir', 0x33e4, [0x3517], { usagePage: 0xffff }, [gwolvesOld(1)], { fallbackSteps: [gwolvesNew] }),
    mouse('G-Wolves Fenrir (cable)', 0x33e4, [0x3508], { usagePage: 0xffff }, [gwolvesOld(0)], { fallbackSteps: [gwolvesNew], ...cable('G-Wolves Fenrir') }),
    // Hitscan Hyperlight's 8K dongle takes G-Wolves' newer frame (89 % on hardware); its 1K receiver is in kysona.js.
    mouse('Hitscan Hyperlight', 0x3770, [0x0300, 0x0136, 0x0194], [{ usagePage: 0xffff }, { usagePage: 0xff00 }], [gwolvesNew]),
    // Darmoshark (darmoshark.cc product list; OpenMouse read 0801 and 0808).
    mouse('Darmoshark 8K receiver', 0x1915, [0x0801, 0x0805], NORDIC, [darmosharkV2], { family: 'Darmoshark', fallbackSteps: [{ request: nordicRequest(0x41, 0xde), parse: nordicBattery }] }),
    mouse('Darmoshark mice (cable)', 0x1915, [0x0722, 0x072d, 0x0733, 0x0735, 0x0736, 0x0737, 0x0738, 0x073a, 0x073d, 0x073e, 0x073f, 0x0740, 0x0744, 0x0745, 0x0749,
      0x0802, 0x0803, 0x0806, 0x0807, 0x0808, 0x0809, 0x080a, 0x0811, 0x0812, 0x0814, 0x0815, 0x0816, 0x0817, 0x0818, 0x0819], NORDIC, [darmosharkV2], cable('Darmoshark')),
    mouse('Waizowl TRIAINA 8K', 0x1915, [0x3301], NORDIC, [triaina(0x41, 0xde)]),
    mouse('Waizowl TRIAINA 8K (cable)', 0x1915, [0x3302], NORDIC, [onCable(triaina(0x01, 0x1e))], cable('Waizowl TRIAINA 8K')),
    mouse('Lemokey LM7 Air', 0x362d, [0xd041], NORDIC, [{ request: nordicRequest(0x01, 0x1e), parse: nordicBattery }]),
    // Keychron's 4K mice (Keychron Launcher; krisgfx9 read d038): the same frame.
    mouse('Keychron 4K mouse', 0x3434, [0xd038], NORDIC, [{ request: nordicRequest(0x41, 0xde), parse: nordicBattery }]),
    mouse('Keychron 4K mouse (cable)', 0x3434, [0xd03c, 0xd037, 0xd041, 0xd040, 0xd045, 0xd046,
      0xd077, 0x2801], NORDIC, // d077 G3 Air, 2801 LM7 Air
      [{ request: nordicRequest(0x01, 0x1e), parse: nordicBattery }], cable('Keychron 4K mouse')),
    aulaMice('AULA mice (AULA Receiver)', 0x38a6, [0x28f9, 0x28fd, 0x28e9, 0x2ee4, 0x2ee8, 0x2f1a, 0x2f04], false),
    aulaMice('AULA V3 Ultra B', 0x384c, [0x1258], false),
    aulaMice('AULA mice (cable)', 0x38a6, [0x28f7, 0x28fb, 0x2f1e, 0x28ff, 0x28e7, 0x2ee0, 0x2ef4, 0x2ef6, 0x2efc, 0x2efe, 0x2ef2, 0x2eee, 0x28e8, 0x2f08, 0x2f20, 0x2f0a,
      0x2f0e, 0x2f14, 0x2f18, 0x2ef8, 0x2efa, 0x2f22, 0x2ee6, 0x2f0c, 0x2f10, 0x2ee2], true),
    aulaMice('AULA V3 Ultra B (cable)', 0x384c, [0x2262], true),
    mouse('AULA SC580SE', 0x248d, [0x5b5f], { usagePage: 0xff00, usage: 0x01 }, [sc580se]),
    mouse('AULA SC580SE (cable)', 0x248d, [0x5b5e], { usagePage: 0xff00, usage: 0x01 }, [sc580se], cable('AULA SC580SE')),
    mouse('BenQ ZOWIE EC-CW', 0x04a5, [0x8006], VENDOR_PAGES, [ecCw(false)]),
    mouse('BenQ ZOWIE EC-CW (cable)', 0x04a5, [0x8005], VENDOR_PAGES, [ecCw(true)], cable('BenQ ZOWIE EC-CW')),
    mouse('HECATE G5M PRO Dual 8K', 0x35bb, [0xd3f9], { usagePage: 0xffa0, usage: 0x02 }, [g5mPro]),
    mouse('HECATE G5M PRO Dual 8K (cable)', 0x35bb, [0xd3f8], { usagePage: 0xffa0, usage: 0x02 }, [g5mPro], cable('HECATE G5M PRO Dual 8K')),
    mouse('Sony INZONE Mouse-A', 0x054c, [0x0faf], { usagePage: 0xff90, usage: 0xff00 }, inzoneSteps),
    mouse('Sony INZONE Mouse-A (cable)', 0x054c, [0x0fae], { usagePage: 0xff00, usage: 0x01 }, inzoneSteps, cable('Sony INZONE Mouse-A')),
    mouse('ROCCAT Kone Pro Air', 0x1e7d, [0x2c8e], { usagePage: 0xff00 }, [konePro]),
    mouse('ROCCAT Kone Pro Air (cable)', 0x1e7d, [0x2c92], { usagePage: 0xff13 }, [konePro], cable('ROCCAT Kone Pro Air')),
    mouse('Xiaomi Mi Mouse 4 Pro', 0x2717, [0x50fc], { usagePage: 0xff03 }, [xiaomi]),
    mouse('MCHOSE G3', 0x258a, [0x0138], { usagePage: 0xff02, usage: 0x02 }, [mchoseG3], { product: /^Wireless Mouse$/i }),
    mouse('Rapoo VT1 SE, VT7 SE', 0x24ae, [0x1a11, 0x1a00], { usagePage: 0xff00, usage: 0x0f }, [rapooSe]),
    mouse('Rapoo VT1 SE, VT7 SE (cable)', 0x24ae, [0x4a11, 0x4a00], { usagePage: 0xff00, usage: 0x0f }, [rapooSe], cable('Rapoo VT1 SE, VT7 SE')),
    mouse('Rapoo M510 Silent', 0x24ae, [0x18df], { usagePage: 0xff00, usage: 0x0e }, [rapooM510]),
    mouse('Rapoo VT2 ULTRA V2', 0x24ae, [0x1472], { usagePage: 0xff1c, usage: 0x92 }, [rapooUltraV2]),
    mouse('Rapoo VT2 ULTRA V2 (cable)', 0x24ae, [0x4672], { usagePage: 0xff1c, usage: 0x92 }, [rapooUltraV2], cable('Rapoo VT2 ULTRA V2')),
    mouse('VGN Dragonfly', 0x391d, [0x1004, 0x1008, 0x1015, 0x1028, 0x102f, 0x1048], { usagePage: 0xffff, usage: 0x02 }, [vgnRy]),
    mouse('Royal Kludge MG6 Pro', 0x2e3c, [0x00a6, 0x00e6], { usagePage: 0xff00, usage: 0x01 }, [mg6]),
    mouse('Royal Kludge MG6 Pro (cable)', 0x2e3c, [0x00a5, 0x00e5], { usagePage: 0xfff2, usage: 0x01 }, [mg6], cable('Royal Kludge MG6 Pro')),
    mouse('IQUNIX Q101', 0x3869, [0x7d68], { usagePage: 0xff10, usage: 0x01 }, [q101]),
    mouse('IQUNIX Q101 (cable)', 0x3869, [0x6cbe], { usagePage: 0xff10, usage: 0x01 }, [{ ...q101, parse: (f) => (f.length < 9 || f[0] !== 0x82 ? null : levelIn(f[8] & 0x7f, f[8] >= 0x80)) }], cable('IQUNIX Q101')),
  ];
};

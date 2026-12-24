// More table entries: headsets, earbuds and microphones added for 3.0 (research wave 1, .claude/notes/research), and
// the Inphic mice. Each one says where its bytes come from. None of them is confirmed on hardware by us
// (unconfirmed.js). table.js passes its helpers in.
const { pad, fromVoltage } = require('./exchange');

module.exports = ({ OFFLINE, levelIn, jabraStep, eposCrc, maonoBattery, mchoseStatus, hecate }) => {
  const headset = (name, vendorId, productIds, channel, steps, extra = {}) => ({ name, kind: 'headset', vendorId, productIds, channel, steps, ...extra });
  const cable = (family) => ({ family, wired: true });
  const feature = (reportId, length, parse, extra) => ({ via: 'feature', reportId, length, wait: 0, tries: 1, parse, ...extra });
  // Two earbuds or two transmitters: the lower of the ones that are there.
  const lowest = (levels, charging) => {
    const there = levels.filter((v) => v >= 1 && v <= 100);
    return there.length ? levelIn(Math.min(...there), charging) : OFFLINE;
  };

  // JBL "HIDV3" (Quantum 520 to 950; WDBM jbl.cpp from QuantumENGINE 2.9.4, jblq650d.py and MyJBxHeadsetControl on a
  // 650): feature report 88 asks for a key, input report 86 answers <key at 11> <size at 13> <value at 15>. Key 35 =
  // the link (bit 7), asked first because the dongle answers the battery from memory while the headset is off. Key 0D =
  // bit 7 charging, and the level: percent in JBL's own code, bars 0-6 in the 650 projects. So up to 6 it counts as
  // bars, unless this model has already sent more than 6.
  const sendsPercent = new Set();
  const jblAsk = (key, parse) => ({
    via: 'feature-input', request: [0x88, 0x00, 0xdd, 0x01, 0x00, 0x01, 0x00, 0x02, 0x00, key, 0x00],
    parse: (f, id) => (f.length < 16 || f[0] !== 0x86 || f[2] !== 0xdd || f[3] !== 0x01 || (f[10] & 0x80) || f[11] !== key || f[12] !== 0 || !(f[13] | f[14]) ? null : parse(f[15], id)),
  });
  const jblLink = jblAsk(0x35, (v) => (v & 0x80 ? {} : OFFLINE));
  const jblLevel = jblAsk(0x0d, (v, id) => {
    const level = v & 0x7f;
    if (level > 100) return null;
    if (level > 6) sendsPercent.add(id);
    const capacity = sendsPercent.has(id) ? level : Math.max(5, Math.round((level * 100) / 6));
    return levelIn(capacity, !!(v & 0x80));
  });
  const jbl = (model, receiver, wired) => [
    headset(`JBL Quantum ${model} Wireless`, 0x0ecb, [receiver], { usagePage: 0xff12 }, [jblLink, jblLevel]),
    headset(`JBL Quantum ${model} Wireless (cable)`, 0x0ecb, [wired], { usagePage: 0xff12 }, [jblLevel], cable(`JBL Quantum ${model} Wireless`)),
  ];

  // Astro A50 Gen 3 (WDBM astro.cpp; 0015 on hardware): the Gen 4's link and battery questions, and when the base
  // refuses the battery one (status 1), 72 01 01: <02 04 at 15> then the level, bit 7 charging. 72 means something else
  // on a Gen 4, so it is only sent after that refusal. Some bases have no report id: the same frames behind a 00.
  const astro3 = (lead) => {
    const at = (parse) => (f, id, reading) => (f.length < 4 || f[0] !== 0x02 ? null : parse(f, reading));
    const ask = (bytes) => pad([...lead, ...bytes], 64 + lead.length);
    return [
      { request: ask([0x02, 0x54]), parse: at((f) => (f[1] !== 0x02 ? null : f[3] & 0x03 ? { _docked: !!(f[3] & 0x01) } : OFFLINE)) },
      { request: ask([0x02, 0x7c]), parse: at((f) => (f[1] === 0x01 ? {} : f[1] !== 0x02 || (f[3] & 0x7f) <= 3 ? null : levelIn(f[3] & 0x7f, !!(f[3] & 0x80)))) },
      {
        request: (reading) => (reading.capacity ? null : ask([0x02, 0x72, 0x01, 0x01])),
        parse: at((f, reading) => (f[1] !== 0x02 || (f[2] & 0x3f) < 16 || f[15] !== 0x02 || f[16] !== 0x04 ? null
          : levelIn(f[17] & 0x7f, !!(f[17] & 0x80) || (!!reading && !!reading._docked && (f[17] & 0x7f) < 100)))),
      },
    ];
  };

  // Poly BT700 (HeadsetControl plantronics_bt700.hpp, PR #650 on Windows 11 with a Voyager Focus 2): the BT600's
  // messages without its first step, each write 504 bytes long.
  const poly = (bytes, extra) => ({ request: pad([0x07, 0x01, 0x01, 0x10, ...bytes], 504), ...extra });
  const bt700Steps = [
    poly([0x07, 0x00, 0x00, 0x00, 0x01, 0x01, 0x02], { noReply: true, wait: 150, parse: () => null }),
    poly([0x07, 0x20, 0x00, 0x00, 0x01, 0x01, 0x02], { noReply: true, wait: 150, parse: () => null }),
    poly([0x06, 0x20, 0x00, 0x00, 0x02, 0x0a, 0x1a], {
      parse: (f) => (f.length < 14 || f[1] !== 0x01 || f[2] !== 0x01 || f[3] !== 0x10 || f[5] !== 0x02 || f[8] !== 0x03 || f[9] !== 0x0a || f[10] !== 0x1a
        || f[12] < 2 || f[11] >= f[12] ? null : { capacity: Math.round((f[11] / (f[12] - 1)) * 100), charging: f[13] !== 0 }),
    }),
  ];

  // EPOS H3PRO Hybrid (HeadsetControl epos_h3pro_hybrid.hpp, eposctl): the BTD 800's datagram, headset = target 5 on
  // the dongle and 1 on the cable. The level moves in steps of 20 %.
  const eposBody = [0x12, 0x00, 0x03, 0x00];
  const epos = (target, from) => ({
    request: pad([0x01, 0xeb, 0xfe, 0x01, 0x00, 0x04, 0x00, target, 0x00, 0x04, 0x00, eposCrc(eposBody), 0x00, ...eposBody], 64),
    parse(f) {
      if (f.length < 19 || f[0] !== 0x01 || f[1] !== 0xeb || f[2] !== 0xfe) return null;
      const length = f[9] | (f[10] << 8);
      if (length < 4 || 13 + length > f.length || f[13] !== 0x12 || f[15] !== 0x03) return null;
      if (f[5] === 0x05 && f[6] === 0x30) return OFFLINE;
      if (length < 6 || f[7] !== from || eposCrc(f.slice(13, 13 + length)) !== f[11]) return null;
      return levelIn(f[17], null);
    },
  });

  // Turtle Beach Kone XP Air and the ROCCAT it comes from (konexp PROTOCOL-XP-AIR.md, WDBM, on hardware): feature report
  // 6, <target> <command> 07; byte 3 = 08 ready, 00 busy. The dongle answers nothing before the link check (04, 05).
  const xpAir = (target, command, op, parse) => ({
    via: 'feature', request: pad([0x06, target, command, op], 30), reportId: 0x06, length: 30, wait: 90, tries: 8,
    parse: (f) => (f.length < 14 || f[0] !== 0x06 || f[2] !== command || f[3] !== 0x08 ? null : parse(f)),
  });
  const xpAirLevel = (target) => xpAir(target, 0x44, 0x07, (f) => (f[6] > 1 ? null : levelIn(f[7], target === 0 || f[6] === 0)));
  const xpAirSteps = [xpAir(0, 0x00, 0x04, () => ({})), xpAir(0, 0x00, 0x05, (f) => (f[13] === 1 ? {} : OFFLINE)), xpAirLevel(1)];

  // ROCCAT Syn Max Air (WDBM roccat.cpp, on hardware): millivolts and a charging byte.
  const SYN_CURVE = [[4080, 100], [4040, 97], [4000, 92], [3960, 86], [3920, 78], [3900, 74], [3880, 70], [3840, 66], [3820, 63], [3800, 60],
    [3780, 53], [3760, 45], [3740, 34], [3720, 26], [3700, 20], [3680, 15], [3660, 11], [3640, 7], [3600, 3], [3500, 0]];
  const synMax = {
    request: pad([0x00, 0x8a, 0x07, 0x06, 0x01], 65),
    parse(f) {
      if (f.length < 11 || f[0] !== 0x8a || f[1] !== 0x83 || f[2] !== 0x06 || f[3] !== 0x02) return null;
      const mv = f[6] | (f[7] << 8);
      return mv < 2500 || mv > 4500 ? null : { capacity: Math.max(1, fromVoltage(mv, SYN_CURVE)), charging: f[10] === 1, voltageMv: mv };
    },
  };

  // Sony PULSE Explore on the PlayStation Link adapter (WDBM playstation_link.cpp, against Sony's app): 82 = linked,
  // A0 = the name, B0 byte 55 = both earbuds, 0-15 each. The PULSE Elite shares the adapter and isn't understood yet.
  const nibble = (n) => Math.floor((n * 100 + 7) / 15);
  const pulseSteps = [
    feature(0x82, 64, (f) => (f[0] !== 0x82 ? null : f[1] === 0 ? OFFLINE : {})),
    feature(0xa0, 64, (f) => {
      if (f[0] !== 0xa0) return null;
      if (!String.fromCharCode(...f.slice(1, 14)).startsWith('PULSE Explore')) throw new Error('headset gives no battery level over this adapter yet');
      return {};
    }),
    feature(0xb0, 64, (f) => (f.length < 56 || f[0] !== 0xb0 ? null : lowest([nibble(f[55] & 0x0f), nibble(f[55] >> 4)], null))),
  ];

  // HATOR's headsets (hator.io, its headset page): CD out, CE back. The link answer has one byte more in some firmware.
  const hatorSteps = [
    {
      request: pad([0xcd, 0x07, 0xaa, 0x5a, 0xcc, 0x80, 0x51, 0x01, 0x02], 64),
      parse(f) {
        if (f.length < 11 || f[0] !== 0xce || f[2] !== 0xaa || f[3] !== 0xcc) return null;
        const on = f[8] === 0x02 && f[9] <= 1 ? f[9] : f[1] === 0x09 && f[6] === 0 && f[9] === 0x02 && f[10] <= 1 ? f[10] : null;
        return on === null ? null : on ? {} : OFFLINE;
      },
    },
    {
      request: pad([0xcd, 0xee, 0x80, 0x00, 0x06, 0x00, 0xff, 0x01, 0x02, 0xfe, 0x07, 0xaa], 64), timeoutMs: 3000,
      parse: (f) => (f.length < 11 || f[0] !== 0xce || f[1] !== 0xea || f[6] !== 0xff || f[9] !== 0x07 ? null : levelIn(f[10] & 0x7f, !!(f[10] & 0x80))),
    },
  ];

  // Akko Verge S9 Ultra (HaloBattery #505, its owner's captures): the last two bytes are a CRC over the frame.
  const verge = (command, crc, parse) => ({
    request: [...pad([0x02, command, 0x01], 62), ...crc],
    parse: (f) => (f.length < 5 || f[0] !== 0x02 || f[1] !== command || f[2] !== 0x01 ? null : parse(f)),
  });
  const vergeSteps = [
    verge(0x10, [0x4b, 0x43], (f) => (f[4] === 1 ? {} : OFFLINE)),
    verge(0x12, [0x71, 0x12], (f) => (f[3] !== 0 ? null : levelIn(f[4], null))),
  ];

  // C-Media's 55 65 message under other names. IQUNIX: FE = not connected, FF = no answer yet.
  const cmedia = (last, parse = mchoseStatus) => ({ request: pad([0x55, 0x65, last], 64), parse });
  const iqunix = (f) => (f[2] === 0xfe && f[0] === 0x55 && f[1] === 0x65 ? OFFLINE : f[2] > 100 ? null : mchoseStatus(f));
  const aulaA9 = (f) => { const r = mchoseStatus(f); return r && r !== OFFLINE && f[3] === 4 ? { ...r, charging: true } : r; };
  const FF90 = { usagePage: 0xff90, usage: 0x01 };

  // HECATE GX03 Ultra and GX05 Master earbuds (Octans, MyFinder): which buds are there, then a level for each.
  const budsStep = {
    request: [0xd0, 0x35, 0xbb, 0x01, 0x00],
    parse(f) {
      if (f.length < 8 || f[0] !== 0xd0 || f[1] !== 0x35 || f[2] !== 0xbb || f[3] < 4) return null;
      const buds = [f[5] & 1 ? f[6] : 0, f[5] & 2 ? f[7] : 0];
      return lowest(buds.map((b) => b & 0x7f), buds.some((b) => b & 0x80));
    },
  };
  // Edifier Halo Space (a capture in Octans' tests): the level comes XORed with A5, the last byte is a sum.
  const haloSpace = {
    request: pad([0x2e, 0xaa, 0xec, 0xd0, 0x00, 0x00, 0x66], 64),
    parse: (f) => (f.length < 8 || f[0] !== 0x2f || f[1] !== 0xbb || f[2] !== 0xec || f[3] !== 0xd0
      || (f.slice(1, 7).reduce((a, b) => a + b, 0) & 0xff) !== f[7] ? null : levelIn(f[6] ^ 0xa5, null)),
  };
  // iKF V11 Pro and relatives (iKF Hub's own code; 90 % on hardware in WDBM). A "taken" notice comes first.
  const ikf = {
    request: pad([0x02, 0x55, 0x80, 0x00, 0x06, 0x00, 0xff, 0x01, 0x02, 0xfa, 0x0c, 0xaa], 64), timeoutMs: 2500,
    parse: (f) => (f.length < 14 || f[0] !== 0x03 || f[1] !== 0x55 || !(f[2] & 0x80) || f[6] !== 0xff || f[9] !== 0x0c || f[9 + f[8]] !== 0xaa ? null : levelIn(f[10], null)),
  };
  // VGN Siren V2 (VGN's VHUB, through three projects): ten steps.
  const siren = {
    request: pad([0x02, 0x0b, 0x01], 65),
    parse: (f) => (f.length < 5 || f.length >= 64 || f[0] !== 0x02 || f[1] !== 0x0b || f[2] !== 0x01 ? null
      : f[4] === 0xff ? levelIn(10, null) : f[4] <= 9 ? levelIn((f[4] + 1) * 10, null) : null),
  };

  // Wireless microphones. Two transmitters show as one card with the lower level. None of them says "charging".
  const larkA1 = {
    via: 'feature', request: pad([0x05, 0x03, 0xaa, 0xdd, 0x1f, 0x00, 0x00, 0xef], 64), reportId: 0x05, length: 64, wait: 30, tries: 5,
    parse: (f) => (f.length < 11 || f[0] !== 0x05 || f[2] !== 0xbb || f[3] !== 0xdd || f[4] !== 0x1f ? null : lowest([f[7] ? f[9] : 0, f[8] ? f[10] : 0], null)),
  };
  const larkM2 = {
    request: pad([0x55, 0xaa, 0xdd, 0x10, 0x40, 0x00, 0x00, 0x27], 64),
    parse: (f) => (f.length < 11 || f[0] !== 0x55 || f[1] !== 0xbb || f[2] !== 0xdd || f[3] !== 0x10 || f[4] !== 0x80 ? null : lowest([f[7] ? f[9] : 0, f[8] ? f[10] : 0], null)),
  };
  // RODE Wireless GO II (micdock PROTOCOL.md, open-rode): 0B and 0C = the two transmitters; status 41 ok, 4E not linked.
  const rodeGo = (which, then) => ({
    request: pad([0x09, which, 0x01], 37),
    parse: (f, id, reading) => (f.length < 26 || f[0] !== 0x0a || f[1] !== which || (f[2] !== 0x41 && f[2] !== 0x4e) ? null : then(f[2] === 0x41 ? f[25] : 0, reading)),
  });
  // RODE Wireless Micro (riteRoad): byte 3 = 0 when that transmitter isn't connected.
  const rodeMicro = (which, then) => ({
    request: pad([0x01, 0x55, which], 2017),
    parse: (f, id, reading) => (f.length < 13 || f[0] !== 0x02 || f[1] !== 0x55 || f[12] !== which ? null : then(f[3] ? f[10] : 0, reading)),
  });
  const bothTransmitters = (step, a, b) => [step(a, (v) => ({ _first: v })), step(b, (v, reading) => lowest([v, (reading && reading._first) || 0], null))];
  const maono = { request: pad([0xc4, 0x09, 0x00, 0x00, 0x04, 0x42, 0x00, 0xed, 0xfe], 64), parse: maonoBattery };

  // Inphic mice on the HS6219 receiver (inphic-mouse-linux-config, an X9 PRO): the receiver answers for the mouse.
  const inphic = {
    request: pad([0x0e, 0x20], 16), timeoutMs: 600,
    parse: (f) => (f.length < 10 || f[0] !== 0x0e || f[1] !== 0x20 ? null : !(f[9] & 0x80) ? OFFLINE : levelIn(f[8] & 0x7f, !!(f[8] & 0x80))),
  };

  const JBL_V1 = [
    feature(0x68, 2, (f) => (f[0] !== 0x68 ? null : f[1] === 1 ? {} : OFFLINE)),
    feature(0x49, 2, (f) => (f[0] !== 0x49 ? null : levelIn(f[1], null))),
  ];
  const GN = { usagePage: 0xff00, usage: 0x01 };
  const EPOS = { usagePage: 0xffff, usage: 0x01 };
  const G2 = { family: 'HECATE G2 MAX' };

  return [
    ...jbl('520', 0x218d, 0x218e), ...jbl('520X', 0x21a7, 0x21a9), ...jbl('650', 0x2125, 0x2126), ...jbl('650X', 0x213b, 0x213d),
    ...jbl('850', 0x219a, 0x219b), ...jbl('950', 0x2127, 0x2128), ...jbl('950X', 0x213e, 0x2140),
    // The 810 / 910 reports (JBL's own HIDV1); 610 and 910P were read by their owners, the 800 too.
    headset('JBL Quantum 610, 800, 910P Wireless', 0x0ecb, [0x205c, 0x203e, 0x20a2], [{ usagePage: 0xff13 }, { usagePage: 0xff00, usage: 0x01 }], JBL_V1),
    headset('JBL Quantum 360 Wireless', 0x0ecb, [0x2115], { usagePage: 0x0001, usage: null }, JBL_V1),
    headset('Astro A50 Gen 3', 0x9886, [0x0015, 0x0014, 0x0018, 0x001d, 0x0026], [{ usagePage: 0xff32, usage: 0x74 }, { usagePage: 0xff32 }], astro3([]),
      { fallbackSteps: astro3([0x00]), fallbackOnRefusal: true }),
    headset('Poly BT700 (Voyager headsets)', 0x047f, [0x02e6], { usagePage: 0xffa2, usage: 0x03 }, bt700Steps),
    headset('EPOS H3PRO Hybrid', 0x1395, [0x0303], EPOS, [epos(5, 4)]),
    headset('EPOS H3PRO Hybrid (cable)', 0x1395, [0x0101], EPOS, [epos(1, 0)], cable('EPOS H3PRO Hybrid')),
    // Jabra (jabridge, HARDWARE_TESTING.md): 245e, 2465 and 1142 were read on hardware; an Engage base is address 1.
    headset('Jabra Link 370', 0x0b0e, [0x245e, 0x245d, 0x24ae], GN, [jabraStep(0x04)]),
    headset('Jabra Evolve 75', 0x0b0e, [0x2465, 0x2466, 0x2467, 0x246c, 0x246d, 0x246e], { usagePage: 0xff00 }, [jabraStep(0x08)]),
    headset('Jabra Evolve 65', 0x0b0e, [0x030b, 0x030c, 0x0311, 0x030d, 0x030e, 0x0310], { usagePage: 0xff00 }, [jabraStep(0x08)]),
    headset('Jabra Engage 75', 0x0b0e, [0x1142, 0x1110, 0x1112, 0x1113, 0x111d, 0x111e, 0x111f, 0x1120, 0x1140, 0x1141, 0x114a, 0x114b, 0x114c, 0x114d], GN, [jabraStep(0x01)]),
    headset('Jabra Engage 65', 0x0b0e, [0x1118, 0x111a, 0x111b, 0x1121, 0x1122, 0x1123, 0x1124, 0x1146, 0x1147, 0x1148, 0x114e, 0x114f, 0x1150, 0x1151], GN, [jabraStep(0x01)]),
    headset('Jabra Engage 45 SE', 0x0b0e, [0x1126], GN, [jabraStep(0x01)]),
    { ...headset('ROCCAT Kone XP Air', 0x1e7d, [0x2cb6], { usagePage: 0xff03, usage: 0xff00 }, xpAirSteps), kind: 'mouse' },
    { ...headset('ROCCAT Kone XP Air (cable)', 0x1e7d, [0x2cb2], { usagePage: 0xff03, usage: 0xff00 }, [xpAirLevel(0)], cable('ROCCAT Kone XP Air')), kind: 'mouse' },
    { ...headset('Turtle Beach Kone XP Air', 0x10f5, [0x5017], { usagePage: 0xff03, usage: 0xff00 }, xpAirSteps), kind: 'mouse' },
    headset('ROCCAT Syn Max Air', 0x1e7d, [0x3a3f], GN, [synMax]),
    headset('Sony PULSE Explore', 0x054c, [0x0ecc], { usagePage: 0xff01, usage: 0x20 }, pulseSteps),
    headset('HATOR Hypergang 3 EVO, Hyperpunk 3 EVO, Phoenix 3', 0x379a, [0x6008, 0x6608, 0x6611, 0x6308, 0x6311], { usagePage: 0xff05, usage: 0x01 }, hatorSteps),
    headset('Akko Verge S9 Ultra', 0x36eb, [0x1087], { interface: 3 }, vergeSteps),
    headset('ATK Neptune N9 V2', 0x373b, [0x1262, 0x12d4, 0x12d6], FF90, [cmedia(0x01)]),
    headset('ATK Neptune N9 V2 (cable)', 0x373b, [0x1261, 0x12d3, 0x12d5], FF90, [cmedia(0x01)], cable('ATK Neptune N9 V2')),
    headset('IQUNIX ITX Pro', 0x3869, [0x771a], FF90, [cmedia(0x01, iqunix)]),
    headset('IQUNIX ITX Pro (cable)', 0x3869, [0x60ea], FF90, [cmedia(0x01, iqunix)], cable('IQUNIX ITX Pro')),
    // GamePower ULTIMA (#613): GamePower's own ULTIMA software v11 (C-Media XearONE, read 2026-12-24) writes 55 65 01 to the
    // collection with report 55 and takes 55 65 <level> <state> back, 1A = no level. The dongle's only such channel is FF02/2.
    headset('GamePower ULTIMA', 0x0600, [0x036c], { usagePage: 0xff02, usage: 0x02 }, [cmedia(0x01)]),
    headset('AULA A9', 0x38a6, [0x001d], FF90, [cmedia(0x00, aulaA9)]),
    // The Dark Project HS5 V2 echoes the 01 and puts the level after it (28 % on hardware). Only by its name: other
    // headsets on this Actions dongle id stay silent (issue #131).
    headset('Dark Project HS5 V2', 0x10d6, [0xb011], FF90, [cmedia(0x01, (f) => (f.length < 4 || f[0] !== 0x55 || f[1] !== 0x65 || f[2] !== 0x01 ? null : levelIn(f[3], null)))], { product: /DP-HS-1015/i }),
    hecate('HECATE G2 MAX', [0xa239], 0xd0, /mi_03&col02/i, /mi_03&col03/i, G2),
    hecate('HECATE G2 MAX (cable)', [0xa238], 0xe0, /mi_03&col02/i, /mi_03&col03/i, { ...G2, wired: true }),
    hecate('HECATE G4 MAX', [0xa22d, 0xa22c], 0xd0, /mi_03&col02/i, /mi_03&col03/i, { family: 'HECATE G4 MAX' }),
    headset('HECATE GX03 Ultra, GX05 Master', 0x35bb, [0xa217, 0xa221], [{ path: /mi_04&col03/i }, { usagePage: 0xff02, usage: 0x02 }], [budsStep]),
    headset('Edifier Halo Space', 0x2d99, [0xe049], { usagePage: 0xff14, usage: 0x01 }, [haloSpace]),
    headset('iKF V11 Pro, V11 Turbo, Yingci Pro', 0x38b1, [0x3411, 0x3418, 0x3419, 0x341a], GN, [ikf]),
    headset('VGN Siren V2', 0x391d, [0x0003, 0x0006, 0x0010], { usagePage: 0x008c, usage: 0x01 }, [siren]),
    headset('Fractal Design Scape (cable)', 0x36bc, [0x2001], GN, [{
      request: [0x02, 0xf1, 0x21],
      parse: (f) => (f.length < 24 || f[0] !== 0x02 || f[1] !== 0xf1 || f[2] !== 0x21 || f[3] !== 0 ? null : levelIn(f[15], f[23] === 1)),
    }], cable('Fractal Design Scape')),
    headset('Maono PD200W, DGM20W', 0x352f, [0x040e, 0x041a], { usagePage: 0x000c, usage: 0x01, interface: 3 }, [maono]),
    headset('Maono PD100W (cable)', 0x352f, [0x0417], { interface: 3, path: /mi_03&col0[2-9]/i }, [maono], cable('Maono PD100W')),
    headset('Hollyland Lark A1', 0x3547, [0x0407], { path: /col04/i }, [larkA1]),
    headset('Hollyland Lark M2', 0x3547, [0x0007, 0x0008], FF90, [larkM2]),
    headset('RODE Wireless GO II', 0x19f7, [0x002a], undefined, bothTransmitters(rodeGo, 0x0b, 0x0c)),
    headset('RODE Wireless Micro', 0x19f7, [0x006a], [{ path: /mi_00/i }, { interface: 0 }], bothTransmitters(rodeMicro, 0x01, 0x02)),
    { ...headset('Inphic mice', 0x32c2, [0x0027], { usagePage: 0xff0f, usage: 0x01 }, [inphic]), kind: 'mouse' },
  ];
};

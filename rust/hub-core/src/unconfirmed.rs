//! Devices Battery Hub reads with a built-in driver that nobody has confirmed on real hardware yet
//! ("not confirmed yet" in the README). After a day of readings, their card asks whether the level
//! is right, so an owner can confirm it in one click. Add every new device here; take it out once
//! someone confirms it (and drop "not confirmed yet" from the README and the site).
//!
//! Port of src/main/hid/unconfirmed.js (upgrade-electron e3ecfb6).

/// 'vvvv:pppp' (lowercase hex), as in unconfirmed.js IDS.
pub const IDS: &[&str] = &[
    "248a:5c2e", // AJAZZ AJ179 V2 on its cable (#548, AJAZZ config.xml via Ajazzy, table.js)
    "248a:5d2e", // AJAZZ AJ179 V2 on its cable (#548, AJAZZ config.xml via Ajazzy, table.js)
    "248a:5e2e", // AJAZZ AJ179 V2 on its cable (#548, AJAZZ config.xml via Ajazzy, table.js)
    "1038:1630", // SteelSeries Apex Pro TKL Wireless (2023) dongle (#523, GG device table, table.js)
    "1038:1632", // SteelSeries Apex Pro TKL Wireless (2023) on its cable (#523, GG device table, table.js)
    "093a:eb01", // Ninjutso TEN / TEN AIR receiver (#445, table.js)
    "03f0:018b", // HyperX Cloud II Wireless HP-era dongle (README, CHANGELOG, table.js)
    "04a5:800a", // BenQ ZOWIE DW mice 4K receiver (README, CHANGELOG, zowie.js)
    "04a5:800d", // BenQ ZOWIE EC-DW cable (README, CHANGELOG, zowie.js)
    "056d:c077", // EWEADN DK87/DK68/DK75/T75 receiver (README, CHANGELOG, table.js)
    "03f0:0ac1", // HyperX Cloud Flight 2 Wireless (#150, table.js)
    "046d:0b39", // Logitech G321 LIGHTSPEED receiver (#84, table.js)
    "0b05:1cac", // ASUS ROG Cetra Open Wireless (#479, ASUS Gear Link CC 12 12 / 12 11)
    "0b05:18e5", // ASUS ROG Chakram receiver (#437, table.js, quarters)
    "0b05:18e3", // ASUS ROG Chakram cable (#437)
    "0b05:1949", // ASUS ROG Strix Impact II Wireless (README, CHANGELOG, table.js)
    "0b05:1c92", // ASUS ROG Raikiri II dongle (#565, table.js: B0 12 04 on FF03, HaloBattery #269)
    "0b05:1ad3", // ASUS ROG Cetra SpeedNova (README, CHANGELOG, ledger)
    "0b05:1afa", // ASUS ROG Delta II
    "0b05:1b84", // ASUS ROG Pelta (README, CHANGELOG, ledger)
    "0b05:1d41", // ASUS ROG Delta II KJP (CHANGELOG, ledger, table.js)
    "0c45:8032", // AULA MINI60 HE cable (README, CHANGELOG, table.js)
    "0c45:fdfd", // AJAZZ AK820 Pro 2.4G dongle (ledger 'unconfirmed on hw'; unsure)
    "0c45:fef9", // Weikav NUT75, NUT65 V2, MOX65 receiver (README, CHANGELOG, table.js)
    "0c45:fefc", // AJAZZ AK820 MAX, AULA F87 Pro V2C SONiX receiver (README, CHANGELOG, table.js)
    "0ecb:20a5", // JBL Quantum 360X Wireless (README, CHANGELOG, table.js)
    "1038:12e0", // SteelSeries Arctis Nova Pro Wireless (table.js 'Not confirmed on hardware here'; unsure, README may list plain)
    "1038:12e5", // SteelSeries Arctis Nova Pro Wireless (table.js 'Not confirmed on hardware here'; unsure, README may list plain)
    "1038:225d", // SteelSeries Arctis Nova Pro Wireless (table.js 'Not confirmed on hardware here'; unsure, README may list plain)
    "10f5:5002", // Turtle Beach Burst II Air cable (README, CHANGELOG, turtle-beach.js)
    "10f5:5004", // Turtle Beach Burst II Air receiver (README, CHANGELOG, turtle-beach.js)
    "10f5:5012", // Turtle Beach Pure Air transmitter (#552, turtle-beach.js: Swarm II puts it beside the Burst II Air)
    "10f5:5010", // Turtle Beach Pure Air cable (#552, Swarm II device list)
    "1532:052c", // Razer Kraken V3 Pro
    "1532:0536", // Razer Barracuda X (2021) 2.4 GHz dongle (README, CHANGELOG, table.js)
    "1532:0552", // Razer Barracuda X (2022) dongles, own request (CHANGELOG 'not confirmed here yet', barracuda-x.js; unsure, README lists it plain)
    "19f5:1030", // NuPhy Node 75 / Node 100 cable id (README, CHANGELOG, table.js)
    "19f5:1031", // NuPhy Node 75 / Node 100 cable id (README, CHANGELOG, table.js)
    "19f5:1032", // NuPhy Node 75 / Node 100 cable id (README, CHANGELOG, table.js)
    "19f5:1033", // NuPhy Node 75 / Node 100 cable id (README, CHANGELOG, table.js)
    "19f5:1034", // NuPhy Node 75 / Node 100 cable id (README, CHANGELOG, table.js)
    "19f5:1035", // NuPhy Node 75 / Node 100 cable id (README, CHANGELOG, table.js)
    "19f5:1036", // NuPhy Node 75 / Node 100 cable id (README, CHANGELOG, table.js)
    "19f5:1037", // NuPhy Node 75 / Node 100 cable id (README, CHANGELOG, table.js)
    "19f5:1038", // NuPhy Node 75 / Node 100 cable id (README, CHANGELOG, table.js)
    "19f5:103a", // NuPhy Node 75 / Node 100 cable id (README, CHANGELOG, table.js)
    "19f5:103b", // NuPhy Node 75 / Node 100 cable id (README, CHANGELOG, table.js)
    "19f5:103c", // NuPhy Node 75 / Node 100 cable id (README, CHANGELOG, table.js)
    "19f5:2620", // NuPhy Node series U1 dongle (README, CHANGELOG, table.js)
    "19f5:8f01", // NuPhy WH80 dongle (README, CHANGELOG, table.js)
    "1b1c:1b50", // CORSAIR K63 Wireless receiver (README, CHANGELOG, corsair-nxp.js)
    "24ae:1205", // Rapoo VT9 PRO 4K (first version) receiver (#466, BB B0 frame as Rapoo AHUB listens)
    "24ae:14a1", // Rapoo VT0 Air MAX dongle (#388, rapoo.js)
    "24ae:46a1", // Rapoo VT0 Air MAX on its cable (#388, rapoo.js)
    "24ae:1414", // Rapoo VT9 receiver (#513, rapoo.js report 7)
    "24ae:4614", // Rapoo VT9 on its cable (#513, rapoo.js report 7)
    "3842:2402", "3842:2420", // EVGA X20 2.4G receiver and cable (#518, EVGA Unleash RGB)
    "38a6:0001", "38a6:001f", // AULA A700 headset (#519, AULA Hub 2.3.39 C-Media Xear Service: 55 65 01)
    "1915:232a", // RAWM Receiver (#522, RAWM Hub Web 2.0: QUERY frames, JSON battery)
    "39a5:3d21", // Misiom Aries Pro (#532, O HUB 1.2.2 ariesProBattery.js: 55 70 on FF90)
    "248a:8373", "248a:fb01", // SMX Bonobo V2 RGB receiver and cable (#530, its web driver: 05 24 FA 48)
    "0951:170b", "03f0:0a93", "03f0:0a8e", // HyperX Cloud Stinger Core Wireless dongles (#526, the Cloud Core's Avnera request)
    "1532:101e", // Razer BlackShark V3 for PlayStation (#516, Synapse AudioValkyrie class 0x21 on FF14)
    "24ae:186a", // Rapoo MT760PRO NearLink receiver (#413, rapoo.js BB frame)
    "24ae:1905", // Rapoo V700DIY-98 receiver (#439, rapoo.js BD frame)
    "24ae:1906", // Rapoo V700-DIY 87 receiver (#446, rapoo.js BD frame)
    "258a:2033", // Glorious Model O 2 PRO 1K receiver (#423, sinowealth.js)
    "258a:2034", // Glorious Model D 2 PRO 1K receiver (#423, sinowealth.js)
    "258a:2035", // Glorious Model O 2 PRO 4K/8K receiver (#423, sinowealth.js)
    "258a:2036", // Glorious Model D 2 PRO 4K/8K receiver (#423, sinowealth.js)
    "258a:2039", // Glorious Series 2 PRO receiver (#423, sinowealth.js)
    "258a:2019", // Glorious Model O 2 PRO 1K cable (#423, sinowealth.js)
    "258a:201a", // Glorious Model D 2 PRO 1K cable (#423, sinowealth.js)
    "258a:201b", // Glorious Model O 2 PRO 4K/8K cable (#423, sinowealth.js)
    "258a:201c", // Glorious Model D 2 PRO 4K/8K cable (#423, sinowealth.js)
    "258a:201d", // Glorious Series 2 PRO cable (#423, sinowealth.js)
    "1ea7:0064", // HS6209 receiver, B5 01 status (mouse-battery-tray, acer-popgo-companion)
    "1ea7:0066", // HS6209 receiver, B5 01 status (mouse-battery-tray, acer-popgo-companion)
    "1ea7:0067", // HS6209 receiver, same collections as 32c2:0066 (#588)
    "1ea7:0169", // HS6209 receiver, B5 01 status (mouse-battery-tray, acer-popgo-companion)
    "32c2:0012", // HS6209 receiver, Havit MS65WB (#543), B5 01 status like 32c2:0018
    "32c2:0018", // HS6209 receiver, B5 01 status (mouse-battery-tray, acer-popgo-companion)
    "32c2:0064", // HS6209 receiver, B5 01 status (mouse-battery-tray, acer-popgo-companion)
    "32c2:0066", // HS6209 receiver, B5 01 status (mouse-battery-tray, acer-popgo-companion)
    "145f:0326", // HS6209 receiver, B5 01 status (mouse-battery-tray, acer-popgo-companion)
    "2b89:0043", // HS6209 receiver, B5 01 status (mouse-battery-tray, acer-popgo-companion)
    "352f:0414", // Maono PD100W receiver (#408, Maono Link 4.8.3)
    "1919:1919", // mouse receiver (#277, Redragon report-5 family)
    "6993:b204", // Yealink BT51 (#459, Yealink USB Connect 4.42.11)
    "1915:0725", // Darmoshark M5 Pro 8K receiver (#483, Darmoshark web driver)
    "373b:1010", // FGG MADLIONS MAD G dongle (FGG HUB)
    "373b:1242", // ATK A87 Ultra 2.4G (#341, ATK HUB BYKB SDK)
    "373b:1244", // ATK A98 Ultra 2.4G (ATK HUB BYKB SDK)
    "373b:1255", // ATK RS8 Neo 2.4G (ATK HUB BYKB SDK)
    "24ae:187b", // Rapoo MT-series Telink receiver (#404, listen only)
    "342d:e411", // GSKY 2.4G keyboard receiver (Red Square, ONIONITE 87 #484)
    "36b0:3002", // PMO 2.4G receiver (#342, PMOHub 2.1.11)
    "3434:d030", // Keychron mouse on the Keychron Link (#72, Keychron Launcher)
    "362d:d107", // Keychron Link-KM Type A (#342)
    "362d:d108", // Keychron Link-KM Type C
    "3554:f54c", // Redragon King Pro 4K (#432, Redragon's own software: level from the voltage)
    "3554:f54f", // Redragon King Pro 4K (#432, Redragon's own software: level from the voltage)
    "3554:f54d", // Redragon King Pro 4K (#432, Redragon's own software: level from the voltage)
    "3554:f517", // Scyrox S-center mice (#506, Scyrox's S-center: level from the voltage)
    "3554:f5f4", // Scyrox S-center mice (#506, Scyrox's S-center: level from the voltage)
    "3554:f5f7", // Scyrox S-center mice (#506, Scyrox's S-center: level from the voltage)
    "3554:f515", // Scyrox S-center mice (#506, Scyrox's S-center: level from the voltage)
    "3554:f5f6", // Scyrox S-center mice (#506, Scyrox's S-center: level from the voltage)
    "41e4:1003", // MCHOSE G7 Max (#511, MCHOSE's G7 MAX driver: feature report 3, 03 22 50 00 02 4F 81)
    "41e4:1204", // MCHOSE G7 Max (#511, MCHOSE's G7 MAX driver: feature report 3, 03 22 50 00 02 4F 81)
    "093a:822a", // Glorious Model O 2 Wireless cable (#502, Glorious CORE 2.1.24: listens for 06 FB <level> <charging>)
    "093a:824d", // Glorious Model D 2 Wireless (#502, Glorious CORE 2.1.24: listens for 06 FB <level> <charging>)
    "093a:824a", // Glorious Model D 2 Wireless cable (#502, Glorious CORE 2.1.24: listens for 06 FB <level> <charging>)
    "093a:826d", // Glorious Model O 2 Mini Wireless (#502, Glorious CORE 2.1.24: listens for 06 FB <level> <charging>)
    "093a:826a", // Glorious Model O 2 Mini Wireless cable (#502, Glorious CORE 2.1.24: listens for 06 FB <level> <charging>)
    "10f5:2232", // Turtle Beach Stealth 600 Gen 3 transmitter, black Xbox (#542, audeze.js: Airoha D6 0C on FF13, like the 500P)
    "10f5:2275", // Stealth 600 Gen 3 transmitter, purple Xbox (#542, Swarm II STEALTH_600 plugin)
    "10f5:224c", // Stealth 600 Gen 3 transmitter, PC (#542, tb-stealth600 tb600.py reads it this way)
    "10f5:225a", // Stealth 600 Gen 3 transmitter, PC white (#542, Swarm II STEALTH_600 plugin)
    "10f5:2238", // Stealth 600 Gen 3 transmitter, PlayStation (#542, Swarm II STEALTH_600 plugin)
    "10f5:2242", // Stealth 600 Gen 3 transmitter, PlayStation (#542, Swarm II STEALTH_600 plugin)
    "10f5:223c", // Turtle Beach Stealth 600X Gen 3 transmitter in Xbox mode (#542, same)
    "1532:0555", // Razer BlackShark V2 Pro (2023) dongle (#503, barracuda-x.js: Synapse's PA frame, no CRC)
    "260d:0037", // DAREU TG keyboard receiver (#434, ALL IN ONE)
    "260d:1131", // DAREU TG mouse receiver (#434, ALL IN ONE)
    "373e:0084", // LunaFury TYPE33 8K receiver (#422, mouse.lunafury.games getBatPer)
    "331a:502e", // Genesis Zircon 660 Pro 2.4G (#485, Genesis' own software)
    "3537:10b7", "3537:10b9", "3537:10cd", "3537:10ce", "3537:10fd", "3537:10fe", "3537:10c7", "3537:10c8", "3537:10c9", "3537:10ca", "3537:10cb", "3537:10cc", "3537:1032", "3537:1034", "3537:1036", "3537:1037", "3537:0913", "3537:0914", "3537:0929", "3537:092a", "3537:0927", "3537:0928", "3537:10fb", "3537:10fc", // GameSir G7 Pro 8K / Cyclone 2 ids from GameSir Connect 1.17.7 (#512, #495)
    "3537:0575", // GameSir Cyclone 2 (#495, GameSir Connect 1.17.7: report 0x12 bytes 35/36)
    "3537:101d", // GameSir Cyclone 2 (#495, GameSir Connect 1.17.7: report 0x12 bytes 35/36)
    "3537:102a", // GameSir Cyclone 2 (#495, GameSir Connect 1.17.7: report 0x12 bytes 35/36)
    "3537:1053", // GameSir Cyclone 2 (#495, GameSir Connect 1.17.7: report 0x12 bytes 35/36)
    "3537:100b", // GameSir Cyclone 2 (#495, GameSir Connect 1.17.7: report 0x12 bytes 35/36)
    "3537:1033", // GameSir G7 Pro 8K (#512, heartbeat 0F F2 00, report 0x12 bytes 35/36)
    "3537:1035", // GameSir G7 Pro 8K (#512, heartbeat 0F F2 00, report 0x12 bytes 35/36)
    "3537:10c5", // GameSir G7 Pro 8K (#512, heartbeat 0F F2 00, report 0x12 bytes 35/36)
    "3537:10c6", // GameSir G7 Pro 8K (#512, heartbeat 0F F2 00, report 0x12 bytes 35/36)
    "3537:10b8", // GameSir G7 Pro 8K (#512, heartbeat 0F F2 00, report 0x12 bytes 35/36)
    "3537:6701", // GameSir G7 Pro 2.4G dongle, PC mode (#560, 0F 0B then 0F F2, report 0x12)
    "361d:0100", // Finalmouse UltralightX dongle (#571, XPANEL: report 4 ask all, report 5 cmd 26/05)
    "36bc:0001", // Fractal Design Scape dongle (#566, Adjust Pro: 02 11 21, 02 F1 21 data[14])
    "20bc:5130", // BEITONG BTP-KP70A XInput dongle (#458, BEITONG iControl 1.0.6 kp70.js)
    "258a:2031", // Glorious Series One PRO Wireless receiver (#472, Glorious CORE 2.1.24)
    "258a:2018", // Glorious Series One PRO Wireless cable (#472, Glorious CORE 2.1.24)
    "258a:2027", // Glorious Model O PRO Wireless receiver (Glorious CORE 2.1.24)
    "258a:2015", // Glorious Model O PRO Wireless cable (Glorious CORE 2.1.24)
    "258a:2029", // Glorious Model D PRO Wireless receiver (Glorious CORE 2.1.24)
    "258a:2017", // Glorious Model D PRO Wireless cable (Glorious CORE 2.1.24)
    "260d:1174", // DAREU A950 Air (#392, kysona.js since 2.0.10)
    "260d:1175", // DAREU A950 Air receiver (#392, kysona.js)
    "25a7:2420", // Akko 2.4G Wireless Keyboard receiver (#456, Akko web driver FD/FB feature report 0)
    "25a7:fa4a", // Ardor Gaming Renegade receiver (#406, kysona.js tenths)
    "25a7:fa07", // Redragon M901P-KS receiver/cable (CHANGELOG 2.0.11 'not confirmed yet', ledger; README no longer marks it; unsure)
    "25a7:fa08", // Redragon M901P-KS receiver/cable (CHANGELOG 2.0.11 'not confirmed yet', ledger; README no longer marks it; unsure)
    "33e4:3908", // G-Wolves VUK cable (README, CHANGELOG, table.js)
    "33e4:3617", // G-Wolves Fenrir Pro 8K Receiver-N (#546) (mouse.fit getBatPer, table.js)
    "33e4:3608", // G-Wolves Fenrir Pro cable (mouse.fit getBatPer, table.js)
    "33e4:6817", // G-Wolves HSK Pro 2.0 receiver (mouse.fit getBatPer, table.js)
    "33e4:6808", // G-Wolves HSK Pro 2.0 cable (mouse.fit getBatPer, table.js)
    "33e4:5617", // G-Wolves HTXU receiver (mouse.fit getBatPer, table.js)
    "33e4:5608", // G-Wolves HTXU cable (mouse.fit getBatPer, table.js)
    "33e4:3817", // G-Wolves shared 8K receiver (mouse.fit getBatPer, table.js)
    "33e4:3808", // G-Wolves HTM Plus cable (mouse.fit getBatPer, table.js)
    "248a:5b4a", // Cosmic Byte Aether dongle (#579, Orbit AetherDriver 1.6.0: input report 9 byte 1, cosmic-byte.js)
    "248a:5b49", // Cosmic Byte Aether cable (#579, cosmic-byte.js)
    "33e4:2717", // G-Wolves HTX Mini 8K Receiver-N (#578, mouse.fit old protocol 00 02 8F 01, table.js)
    "33e4:2708", // G-Wolves HTX Mini cable (mouse.fit old protocol 00 02 8F 00, table.js)
    "3554:fc0a", // Zebronics receiver: level only ever seen at 100 % (table.js, TaskbarVitals)
    "3537:100f", // GameSir Nova 2 Lite / Nova 2 / Nova Lite receiver and cable (README, CHANGELOG, table.js)
    "046a:0330", // CHERRY XTRFY 1K mouse receiver (#594, kysona.js)
    "046a:0332", // CHERRY XTRFY M64 Wireless cable (kysona.js)
    "b6a4:40a1", "b6a4:40a0", "b6a4:4001", "b6a4:4000", "b6a4:4003", "b6a4:4002", "b6a4:4081", "b6a4:4080", "b6a4:4091", "b6a4:4090", "b6a4:40a3", "b6a4:40a2", "b6a4:40b1", "b6a4:40b0", "b6a4:40c1", "b6a4:40c0", // Fantech WG9RD and other YXT mice (#593, device.yxt-tech.com, table.js)
    "260d:0042", // DAREU 2.4G receiver, TG firmware (#434, table.js, dr.dareu.com)
    "39a5:3ff1", // Misiom Alpha Pro through Misiom's audio driver (#421, SystemBatteries.cs, card id audio:39a5:3ff1)
    "37d7:6001", // Flydigi Controller Charging Dock 2 Pro (#373, controllers.js, Space Station 4.2.3.1)
    "3206:7015", // Misiom Scorpio through Misiom's audio driver (#451, SystemBatteries.cs, card id audio:3206:7015)
    "35bb:a22b", // HECATE G3 Max dock base (#453, table.js, HECATE 1.2.0 / 5.1.3)
    "35bb:a226", // HECATE G3 Max receiver (#453)
    "35bb:a22a", // HECATE G3 Max dock edition on its cable (#453)
    "35bb:a225", // HECATE G3 Max on its cable (#453)
    "3738:00ee", // ENDORFY Viro Wireless (#401, table.js, Viro Studio 1.0.0.4)
    "3738:0072", // ENDORFY Viro Wireless, black (#474; Viro Studio's driver lists it with 00ee)
    "3738:00f0", // ENDORFY Viro Wireless, a third receiver Viro Studio's driver lists with 00ee
    "0db0:0d4c", // MSI GM41 receiver (#155, msi-gm41.js, MSI Center 2.0.76)
    "0db0:0d4b", // MSI GM41 on its cable (#155)
    "12d1:10db", // HUAWEI CD28-S NearLink receiver (#319, table.js, HUAWEI GoPlay 13.0.5.185)
    "258a:0150", // BASIKE BA-KEY391 / RK receiver (#89, compx, RK Keyboard Software 4.6)
    "3299:2736", // KRUX Drox dongle (#332, PMO AA frames from Krux's web driver)
    "372e:106c", // keyboards on BY Tech's 8K Wireless Receiver (#273, bytech-8k.js, AULA HUB)
    "373b:11ff", // ATK YOGO 75 PRO 2.4G dongle (#444, table.js, ATK HUB)
    "3537:103e", // GameSir Super Nova receiver (#430, table.js)
    "3537:1098", // GameSir Nova 2 Lite / Nova 2 / Nova Lite receiver and cable (README, CHANGELOG, table.js)
    "35bb:d3fb", // HECATE G3M PRO receiver (#391, kysona.js)
    "35bb:a00b", // HECATE G5 Max receiver
    "35bb:a211", // HECATE G5 Max
    "35bb:a228", // HECATE G5 Max dock edition base (README, CHANGELOG, table.js)
    "35bb:a229", // HECATE G5 Max dock edition headset on cable (README, table.js)
    "35bb:a23e", // HECATE G5 MAX v2 cable (README, table.js)
    "35bb:a23f", // HECATE G5 MAX v2 receiver (README, table.js)
    "373b:108b", // ATK NearLink mice/dongles (CHANGELOG, table.js 'Not confirmed on hardware'; unsure, README lists plain)
    "373b:108c", // ATK NearLink mice/dongles (CHANGELOG, table.js 'Not confirmed on hardware'; unsure, README lists plain)
    "373b:1156", // ATK NearLink mice/dongles (CHANGELOG, table.js 'Not confirmed on hardware'; unsure, README lists plain)
    "373b:1179", // ATK NearLink mice/dongles (CHANGELOG, table.js 'Not confirmed on hardware'; unsure, README lists plain)
    "373b:11b5", // ATK NearLink mice/dongles (CHANGELOG, table.js 'Not confirmed on hardware'; unsure, README lists plain)
    "379a:0921", // Icefall PRO G375, I-CHIP (#297, table.js)
    "379a:a006", // HATOR HELLYBERRY HK75WL dongle (README, CHANGELOG, compx.js)
    "3837:201b", // MCHOSE G87 V2 1K receiver (#591, M HUB: 13 4A 01 on ff02:0002, compx.js)
    "3837:3033", // MCHOSE G75 V2/G87 V2/K87S/K99 V3 2.4G receiver, command 5 (CHANGELOG, table.js; unsure, README lists it plain)
    "3837:4245", // MCHOSE G3 V2 / G3 V2 Pro receiver (#443, yjx.js)
    "3837:418c", // MCHOSE G3 V2 / G3 V2 Pro on its cable (#443, yjx.js)
    "3837:6013", // MCHOSE R9 headset (README, CHANGELOG, table.js)
    "3837:600d", // MCHOSE V9 Turbo headset dongle (#442, table.js)
    "391d:2a03", // VGN V98Pro V4 2.4G dongles (README, CHANGELOG, table.js)
    "391d:2a04", // VGN V98Pro V4 2.4G dongles (README, CHANGELOG, table.js)
    "391d:2a0a", // VGN V98Pro V4 2.4G dongles (README, CHANGELOG, table.js)
    "7768:6425", // AJAZZ AJ159 NL P / AJ159 NL NearLink dongles (README, CHANGELOG, table.js)
    "7768:6426", // AJAZZ AJ159 NL P / AJ159 NL NearLink dongles (README, CHANGELOG, table.js)
    "7768:642e", // AJAZZ AJ179 NL P NearLink dongle (#62, table.js)
    "7768:6d25", // AJAZZ AJ159 NL P / AJ159 NL cables (README, CHANGELOG, table.js)
    "7768:6d26", // AJAZZ AJ159 NL P / AJ159 NL cables (README, CHANGELOG, table.js)
    "7768:6d2e", // AJAZZ AJ179 NL P cable (#62, table.js)
    "046d:0b45", // Logitech G PRO X 3 (3.0 research, wave 1)
    "046d:0adf", // Logitech G435, newer dongle (3.0 research, wave 1)
    "046d:0b0b", // ASTRO A50 X (3.0 research, wave 1)
    "046d:0b19", // Logitech G522 cable (3.0 research, wave 1)
    "046d:0b35", // ASTRO A20 X (3.0 research, wave 1)
    "046d:0b2e", // ASTRO A20 X (3.0 research, wave 1)
    "1532:0a55", // BlackShark V3 (Pro) for Xbox (3.0 research, wave 1)
    "1532:0a58", // BlackShark V3 (Pro) for Xbox (3.0 research, wave 1)
    "1532:0a4e", // BlackShark V3 (Pro) for Xbox (3.0 research, wave 1)
    "1532:0a51", // BlackShark V3 (Pro) for Xbox (3.0 research, wave 1)
    "1532:101b", // BlackShark V3 (Pro) for PlayStation (3.0 research, wave 1)
    "1532:101c", // BlackShark V3 (Pro) for PlayStation (3.0 research, wave 1)
    "1532:101f", // BlackShark V3 (Pro) for PlayStation (3.0 research, wave 1)
    "1532:0a5b", // BlackShark V3 X for consoles (3.0 research, wave 1)
    "1532:0a54", // BlackShark V3 X for consoles (3.0 research, wave 1)
    "1532:1021", // BlackShark V3 X for consoles (3.0 research, wave 1)
    "1532:1022", // BlackShark V3 X for consoles (3.0 research, wave 1)
    "1532:05b2", // Barracuda V2 X (3.0 research, wave 1)
    "1532:05b3", // Barracuda V2 X (3.0 research, wave 1)
    "1532:0592", // Barracuda V2 Pro (3.0 research, wave 1)
    "1532:0593", // Barracuda V2 Pro (3.0 research, wave 1)
    "1532:0a64", // Hammerhead V3 HyperSpeed family (3.0 research, wave 1)
    "1532:0a61", // Hammerhead V3 HyperSpeed family (3.0 research, wave 1)
    "1532:0a68", // Hammerhead V3 HyperSpeed family (3.0 research, wave 1)
    "1532:0a6c", // Hammerhead V3 HyperSpeed family (3.0 research, wave 1)
    "1532:0a81", // Hammerhead V3 HyperSpeed family (3.0 research, wave 1)
    "1532:0568", // Kraken V4 Pro hub (3.0 research, wave 1)
    "1532:0588", // Kraken Kitty V3 Pro (3.0 research, wave 1)
    "1532:0587", // Kraken Kitty V3 Pro (3.0 research, wave 1)
    "1532:051a", // Nari Ultimate (3.0 research, wave 1)
    "1532:053a", // Barracuda Pro and Barracuda 2.4 (3.0 research, wave 1)
    "1532:0539", // Barracuda Pro and Barracuda 2.4 (3.0 research, wave 1)
    "1532:053c", // Barracuda Pro and Barracuda 2.4 (3.0 research, wave 1)
    "1532:053b", // Barracuda Pro and Barracuda 2.4 (3.0 research, wave 1)
    "1532:0583", // Barracuda Pro and Barracuda 2.4 (3.0 research, wave 1)
    "1532:0584", // Barracuda Pro and Barracuda 2.4 (3.0 research, wave 1)
    "1532:0a49", // BlackShark V2 Pro for Xbox (3.0 research, wave 1)
    "1532:054e", // Barracuda X (2022), earlier dongle (3.0 research, wave 1)
    "1532:02c9", // BlackWidow V4 Low Profile HyperSpeed (3.0 research, wave 1)
    "1532:02cc", // BlackWidow V4 Low Profile HyperSpeed (3.0 research, wave 1)
    "1532:02b4", // BlackWidow V4 Pro 75% (3.0 research, wave 1)
    "1532:02b3", // BlackWidow V4 Pro 75% (3.0 research, wave 1)
    "1532:02c2", // Pro Type Ergo (3.0 research, wave 1)
    "1532:02c4", // Pro Type Ergo (3.0 research, wave 1)
    "1532:027b", // Pro Type Ultra (3.0 research, wave 1)
    "1532:0277", // Pro Type Ultra (3.0 research, wave 1)
    "1532:02f5", // Reclusa Mini (3.0 research, wave 1)
    "1532:02f4", // Reclusa Mini (3.0 research, wave 1)
    "1532:00ef", // DeathAdder V4 Pro Carbon Fiber (3.0 research, wave 1)
    "1532:00f0", // DeathAdder V4 Pro Carbon Fiber (3.0 research, wave 1)
    "1532:b005", // Viper V4 and DeathAdder V4 HyperSpeed (3.0 research, wave 1)
    "1532:b007", // Viper V4 and DeathAdder V4 HyperSpeed (3.0 research, wave 1)
    "1532:b00a", // Basilisk V3 Pro 35K Xbox edition (3.0 research, wave 1)
    "1532:b00b", // Basilisk V3 Pro 35K Xbox edition (3.0 research, wave 1)
    "1038:12f2", // Arctis Nova 4, 4X (3.0 research, wave 1)
    "1038:12f6", // Arctis Nova 4, 4X (3.0 research, wave 1)
    "1038:1290", // Arctis Pro Wireless (3.0 research, wave 1)
    "1038:2270", // Arctis Nova Elite, other ids (3.0 research, wave 1)
    "1038:2246", // Arctis Nova Elite, other ids (3.0 research, wave 1)
    "1038:2317", // Arctis GameBuds X (3.0 research, wave 1)
    "1038:22ab", // Arctis Nova 7 WoW after its update (3.0 research, wave 1)
    "1038:1626", // Apex Pro Mini Wireless cable (3.0 research, wave 1)
    "1038:1882", // Sensei Pro / Rival Pro travel dongle (3.0 research, wave 1)
    "0951:1743", // Cloud Alpha Wireless, Kingston dongles (3.0 research, wave 1)
    "0951:1765", // Cloud Alpha Wireless, Kingston dongles (3.0 research, wave 1)
    "0951:1713", // Cloud Stinger Core Wireless, PlayStation dongles (3.0 research, wave 1)
    "03f0:0b93", // Cloud Stinger Core Wireless, PlayStation dongles (3.0 research, wave 1)
    "03f0:01c6", // Cloud Stinger 3 Wireless (3.0 research, wave 1)
    "03f0:03c6", // Cloud Stinger 3 Wireless (3.0 research, wave 1)
    "03f0:0dc5", // Cloud Stinger 3 Wireless (3.0 research, wave 1)
    "03f0:0fae", // Cloud MIX 2 (3.0 research, wave 1)
    "03f0:0299", // Pulsefire Haste 2 Wireless, revision 2 (3.0 research, wave 1)
    "03f0:0f97", // Pulsefire Haste 2 Wireless, revision 2 (3.0 research, wave 1)
    "03f0:0da0", // Pulsefire Haste 2 Mini Wireless (3.0 research, wave 1)
    "03f0:0ba0", // Pulsefire Haste 2 Mini Wireless (3.0 research, wave 1)
    "03f0:06bf", // Pulsefire Saga Pro Wireless (3.0 research, wave 1)
    "03f0:04bf", // Pulsefire Saga Pro Wireless (3.0 research, wave 1)
    "03f0:0bb8", // Pulsefire Haste 2 S Wireless (3.0 research, wave 1)
    "03f0:0ab8", // Pulsefire Haste 2 S Wireless (3.0 research, wave 1)
    "03f0:028e", // Pulsefire Haste Wireless (3.0 research, wave 1)
    "03f0:048e", // Pulsefire Haste Wireless (3.0 research, wave 1)
    "03f0:068e", // Pulsefire Dart (HP) (3.0 research, wave 1)
    "03f0:088e", // Pulsefire Dart (HP) (3.0 research, wave 1)
    "03f0:01bf", // HyperX Instant Pair receiver (3.0 research, wave 1)
    "03f0:01c5", // HyperX Instant Pair receiver (3.0 research, wave 1)
    "1b1c:2a1a", // Corsair Void Wireless v2, HS80 MAX, Virtuoso MAX (3.0 research, wave 1)
    "1b1c:2b1b", // Corsair Slipstream v2 receiver (3.0 research, wave 1)
    "1b1c:2b3c", // Corsair Slipstream v2 receiver (3.0 research, wave 1)
    "1b1c:2b0f", // Corsair VANGUARD (cable) (3.0 research, wave 1)
    "1b1c:2b21", // Corsair VANGUARD (cable) (3.0 research, wave 1)
    "1b1c:1b62", // Corsair K57 RGB Wireless (3.0 research, wave 1)
    "1b1c:1b6e", // Corsair wireless keyboards (cable) (3.0 research, wave 1)
    "1b1c:1bd3", // Corsair wireless keyboards (cable) (3.0 research, wave 1)
    "1b1c:0a42", // Corsair Virtuoso SE and XT (3.0 research, wave 1)
    "1b1c:0a44", // Corsair Virtuoso SE and XT (3.0 research, wave 1)
    "1b1c:0a73", // Corsair Virtuoso SE and XT (3.0 research, wave 1)
    "0db0:0d3c", // MSI Clutch GM31 Lightweight Wireless (3.0 research, wave 1)
    "0db0:0d3b", // MSI Clutch GM31 Lightweight Wireless (3.0 research, wave 1)
    "0db0:8a8f", // MSI FORGE GK600 TKL Wireless (3.0 research, wave 1)
    "0db0:0ca0", // MSI FORGE GK600 TKL Wireless (3.0 research, wave 1)
    "413c:302d", // Alienware AW620M (3.0 research, wave 1)
    "413c:302e", // Alienware AW620M (3.0 research, wave 1)
    "413c:3029", // Alienware AW720M (3.0 research, wave 1)
    "0461:4ec0", // Alienware AW610M (3.0 research, wave 1)
    "0461:4e9d", // Alienware AW610M (3.0 research, wave 1)
    "0414:7a68", // Gigabyte AORUS M10 (3.0 research, wave 1)
    "0414:7a75", // Gigabyte AORUS M10 (3.0 research, wave 1)
    "0414:7a67", // Gigabyte AORUS M10 (3.0 research, wave 1)
    "0414:7a73", // Gigabyte AORUS M10 (3.0 research, wave 1)
    "3537:10bd", // GameSir Nova Vision, T3XS (3.0 research, wave 1)
    "3537:1141", // GameSir Nova Vision, T3XS (3.0 research, wave 1)
    "3537:105a", // GameSir Nova Vision, T3XS (3.0 research, wave 1)
    "3537:10be", // GameSir Nova Vision, T3XS (3.0 research, wave 1)
    "3537:10ed", // GameSir Cyclone 3, Nova 3 S (3.0 research, wave 1)
    "3537:10ef", // GameSir Cyclone 3, Nova 3 S (3.0 research, wave 1)
    "3537:10e8", // GameSir Cyclone 3, Nova 3 S (3.0 research, wave 1)
    "3537:10e9", // GameSir Cyclone 3, Nova 3 S (3.0 research, wave 1)
    "413d:2104", // BIGBIG WON Rainbow 2 Pro (3.0 research, wave 1)
    "e2b7:122c", // MOJHON Gale 2 (3.0 research, wave 1)
    "4131:3519", // LeadJoy controller (3.0 research, wave 1)
    "20bc:5158", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:5159", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:516f", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:5170", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:5190", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:5191", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:515b", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:515c", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:5163", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:5164", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:5165", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:5166", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:5194", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:5195", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:5133", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:5134", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:5149", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:514a", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:5150", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:5151", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:5152", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:5153", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:512f", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:515f", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:5160", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:516d", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:516e", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:5173", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:5174", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:518a", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:518b", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:518c", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:518d", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:519b", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:519c", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:519d", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:519e", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:5350", // BEITONG KP and C controllers (3.0 research, wave 1)
    "20bc:5161", // BEITONG Pangu (3.0 research, wave 1)
    "20bc:5162", // BEITONG Pangu (3.0 research, wave 1)
    "20bc:5126", // BEITONG KP20A, KP40 (3.0 research, wave 1)
    "20bc:5128", // BEITONG KP20A, KP40 (3.0 research, wave 1)
    "20bc:5145", // BEITONG KP20A, KP40 (3.0 research, wave 1)
    "20bc:5146", // BEITONG KP20A, KP40 (3.0 research, wave 1)
    "20bc:5154", // BEITONG KP20A, KP40 (3.0 research, wave 1)
    "20bc:5155", // BEITONG KP20A, KP40 (3.0 research, wave 1)
    "20bc:515d", // BEITONG KP20A, KP40 (3.0 research, wave 1)
    "20bc:515e", // BEITONG KP20A, KP40 (3.0 research, wave 1)
    "20bc:5169", // BEITONG KP20A, KP40 (3.0 research, wave 1)
    "20bc:516a", // BEITONG KP20A, KP40 (3.0 research, wave 1)
    "20bc:5125", // BEITONG KP20A, KP40 (3.0 research, wave 1)
    "20bc:5127", // BEITONG KP20A, KP40 (3.0 research, wave 1)
    "1b1c:0a41", // Corsair HS80 RGB, Virtuoso XT (cable) (3.0 research, wave 1)
    "1b1c:0a43", // Corsair HS80 RGB, Virtuoso XT (cable) (3.0 research, wave 1)
    "1b1c:2b3f", // Corsair SABRE v3 PRO (cable) (3.0 research, wave 1)
    "1b1c:2b44", // Corsair SABRE v3 PRO (cable) (3.0 research, wave 1)
    "1b1c:2b40", // Corsair SABRE v3 PRO (cable) (3.0 research, wave 1)
    "1b1c:2b45", // Corsair SABRE v3 PRO (cable) (3.0 research, wave 1)
    "1b1c:2b41", // Corsair SABRE v3 PRO (cable) (3.0 research, wave 1)
    "0b05:1e1b", // ASUS ROG Delta II, Pelta (3.0 research, wave 1)
    "0b05:1e1d", // ASUS ROG Delta II, Pelta (3.0 research, wave 1)
    "0b05:1b82", // ASUS ROG Delta II, Pelta (3.0 research, wave 1)
    "0b05:1e6b", // ASUS ROG Delta II, Pelta (3.0 research, wave 1)
    "0b05:1d18", // ASUS ROG Cetra Open Wireless (3.0 research, wave 1)
    "0b05:1de5", // ASUS ROG Delta II X (3.0 research, wave 1)
    "0b05:1960", // ASUS ROG Keris Wireless (3.0 research, wave 1)
    "0b05:195e", // ASUS ROG Keris Wireless (cable) (3.0 research, wave 1)
    "0b05:1a59", // ASUS ROG Keris Wireless EVA Edition (3.0 research, wave 1)
    "0b05:1a57", // ASUS ROG Keris Wireless EVA Edition (cable) (3.0 research, wave 1)
    "0b05:1908", // ASUS ROG Pugio II (3.0 research, wave 1)
    "0b05:1906", // ASUS ROG Pugio II (cable) (3.0 research, wave 1)
    "0b05:18a0", // ASUS ROG Gladius II Wireless (3.0 research, wave 1)
    "0b05:1dbf", // ASUS ROG Gladius IV Ace (3.0 research, wave 1)
    "0b05:1db0", // ASUS ROG Gladius IV Ace (cable) (3.0 research, wave 1)
    "0b05:1e4f", // ASUS ROG Gladius IV Ace Max (3.0 research, wave 1)
    "0b05:1e4e", // ASUS ROG Gladius IV Ace Max (cable) (3.0 research, wave 1)
    "0b05:1e32", // ASUS ROG Harpe II Ace Mini (3.0 research, wave 1)
    "0b05:1e2f", // ASUS ROG Harpe II Ace Mini (cable) (3.0 research, wave 1)
    "0b05:1e52", // ASUS ROG Harpe II Ace Mini Demon1 Edition (3.0 research, wave 1)
    "0b05:1e51", // ASUS ROG Harpe II Ace Mini Demon1 Edition (cable) (3.0 research, wave 1)
    "0b05:1de0", // ASUS ROG Spatha X 65K (3.0 research, wave 1)
    "0b05:1dde", // ASUS ROG Spatha X 65K (cable) (3.0 research, wave 1)
    "0b05:1e4b", // ASUS ROG Harpe II Ace PBZ Edition (3.0 research, wave 1)
    "0b05:1e4a", // ASUS ROG Harpe II Ace PBZ Edition (cable) (3.0 research, wave 1)
    "0b05:1dc2", // ASUS ROG Chakram II (3.0 research, wave 1)
    "0b05:1dc0", // ASUS ROG Chakram II (cable) (3.0 research, wave 1)
    "0b05:1d7a", // ASUS ROG Harpe II Extreme Edition 20 (cable) (3.0 research, wave 1)
    "0b05:1df1", // ASUS ROG Falchion Ace HE (3.0 research, wave 1)
    "0b05:1e3d", // ASUS ROG Falchion Ace HE (3.0 research, wave 1)
    "0b05:1def", // ASUS ROG Falchion Ace HE (cable) (3.0 research, wave 1)
    "0b05:1e3b", // ASUS ROG Falchion Ace HE (cable) (3.0 research, wave 1)
    "0b05:1e05", // ASUS ROG Falchion Ace TKL HE (3.0 research, wave 1)
    "0b05:1e41", // ASUS ROG Falchion Ace TKL HE (3.0 research, wave 1)
    "0b05:1e03", // ASUS ROG Falchion Ace TKL HE (cable) (3.0 research, wave 1)
    "0b05:1e3f", // ASUS ROG Falchion Ace TKL HE (cable) (3.0 research, wave 1)
    "0b05:1c2f", // ASUS ROG Falcata (cable) (3.0 research, wave 1)
    "0b05:1ce8", // ASUS ROG Strix Morph 96 (cable) (3.0 research, wave 1)
    "0b05:1e0a", // ASUS ROG Strix Morph 96 (cable) (3.0 research, wave 1)
    "0b05:1e5b", // ASUS ROG Strix Morph 96 (cable) (3.0 research, wave 1)
    "0b05:1da0", // ASUS ROG Azoth II (3.0 research, wave 1)
    "0b05:1d9e", // ASUS ROG Azoth II (cable) (3.0 research, wave 1)
    "0b05:1da2", // ASUS ROG Azoth Extreme Edition 20 (cable) (3.0 research, wave 1)
    "0b05:1c10", // ASUS ROG Azoth 96 HE (cable) (3.0 research, wave 1)
    "0b05:1d6a", // ASUS TX75 Analog (3.0 research, wave 1)
    "0b05:1d68", // ASUS TX75 Analog (cable) (3.0 research, wave 1)
    "0b05:1d45", // ASUS ProArt Keyboard KD300 (cable) (3.0 research, wave 1)
    "0b05:18b4", // ASUS ROG Strix Carry (3.0 research, wave 1)
    "0b05:1c91", // ASUS ROG Raikiri II (3.0 research, wave 1)
    "0db0:1620", // MSI STRIKE PRO Wireless (3.0 research, wave 1)
    "1b1c:2b2a", // Corsair SABRE v2 PRO (3.0 research, wave 1)
    "1b1c:2b34", // Corsair SABRE v2 PRO (3.0 research, wave 1)
    "1b1c:2b35", // Corsair SABRE v2 PRO (3.0 research, wave 1)
    "1b1c:2b28", // Corsair SABRE v2 PRO (3.0 research, wave 1)
    "1b1c:2b29", // Corsair SABRE v2 PRO (3.0 research, wave 1)
    "1b1c:2b25", // Corsair SABRE v2 PRO (3.0 research, wave 1)
    "17ef:6198", // Lenovo Legion M410 (3.0 research, wave 1)
    "17ef:6197", // Lenovo Legion M410 (3.0 research, wave 1)
    "413c:a529", // Alienware headsets (3.0 research, wave 1)
    "413c:a515", // Alienware headsets (3.0 research, wave 1)
    "0b05:1d54", // ASUS ProArt KD300 receiver (3.0 research, wave 1)
    "37d7:2414", // Flydigi Direwolf 4 (3.0 research, wave 1)
    "37d7:2601", // Flydigi Direwolf 4 (3.0 research, wave 1)
    "2dc8:2067", // 8BitDo Ultimate 3C+ (3.0 research, wave 1)
    "2dc8:2069", // 8BitDo Ultimate 3C+ (3.0 research, wave 1)
    "2dc8:6009", // 8BitDo Pro 3 (3.0 research, wave 1)
    "2dc8:202e", // 8BitDo Ultimate 3-mode, Retro 87 (3.0 research, wave 1)
    "2dc8:2028", // 8BitDo Ultimate 3-mode, Retro 87 (3.0 research, wave 1)
    "20bc:5073", // BEITONG Zeus 2 / T9 (3.0 research, wave 1)
    "20bc:5074", // BEITONG Zeus 2 / T9 (3.0 research, wave 1)
    "20bc:5076", // BEITONG Zeus 2 / T9 (3.0 research, wave 1)
    "20bc:5077", // BEITONG Zeus 2 / T9 (3.0 research, wave 1)
    "20bc:500b", // BEITONG Zeus 2 / T9 (3.0 research, wave 1)
    "20bc:502c", // BEITONG Zeus 2 / T9 (3.0 research, wave 1)
    "20bc:502f", // BEITONG Zeus 2 / T9 (3.0 research, wave 1)
    "20bc:5104", // BEITONG Zeus 2 / T9 (3.0 research, wave 1)
    "20bc:5105", // BEITONG Zeus 2 / T9 (3.0 research, wave 1)
    "20bc:5106", // BEITONG Zeus 2 / T9 (3.0 research, wave 1)
    "20bc:5107", // BEITONG Zeus 2 / T9 (3.0 research, wave 1)
    "17ef:61eb", // Lenovo Legion Go controllers (3.0 research, wave 1)
    "17ef:61ec", // Lenovo Legion Go controllers (3.0 research, wave 1)
    "17ef:61ed", // Lenovo Legion Go controllers (3.0 research, wave 1)
    "17ef:61ee", // Lenovo Legion Go controllers (3.0 research, wave 1)
    "3537:108e", // GameSir K2 8K (3.0 research, wave 1)
    "3537:109f", // GameSir K2 8K (3.0 research, wave 1)
    "9886:0062", // ASTRO A30 (README, CHANGELOG, logitech-f2.js, ledger)
];

/// 'vvvv:pppp' (lowercase hex) for a saved device id ("vendor:product:serial", decimal), or None for
/// a device that isn't a USB one (Bluetooth, Xbox wireless). unconfirmed.js hardwareOf:
/// `/^(\d+):(\d+)(?::|$)/`; a device read through its maker's audio driver, "audio:vvvv:pppp"
/// (dddee42), is that id.
pub fn hardware_of(device_id: &str) -> Option<String> {
    if let Some(hw) = device_id.strip_prefix("audio:") {
        let hex = |s: &str| s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        return hw.split_once(':').filter(|(v, p)| hex(v) && hex(p)).map(|_| hw.to_string());
    }
    let mut parts = device_id.splitn(3, ':');
    let vendor = parts.next()?;
    let product = parts.next()?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(vendor) || !digits(product) {
        return None;
    }
    let vendor: u64 = vendor.parse().ok()?;
    let product: u64 = product.parse().ok()?;
    Some(format!("{vendor:04x}:{product:04x}"))
}

/// A saved device on the list: its card asks whether the level is right after a day.
pub fn is_unconfirmed(device_id: &str) -> bool {
    hardware_of(device_id).is_some_and(|hw| IDS.contains(&hw.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    // test/unconfirmed.test.js
    #[test]
    fn a_saved_usb_device_id_maps_to_its_hardware_id() {
        assert_eq!(hardware_of("14391:24595:").as_deref(), Some("3837:6013"));
        assert_eq!(hardware_of("6940:6992:ABC123").as_deref(), Some("1b1c:1b50"));
        assert_eq!(hardware_of("bt:AA:BB"), None);
        assert_eq!(hardware_of(""), None);
        assert_eq!(hardware_of("6940:6992").as_deref(), Some("1b1c:1b50"));
        assert_eq!(hardware_of("6940:6992x"), None);
    }

    // upgrade-electron b76fcf1 (the 2026-12-05 to-check sweep).
    #[test]
    fn the_devices_added_on_2026_12_05_are_asked_about() {
        for id in ["03f0:0ac1", "24ae:14a1", "24ae:46a1", "260d:1174", "260d:1175", "35bb:d3fb", "379a:0921", "7768:642e", "7768:6d2e"] {
            assert!(IDS.contains(&id), "{id}");
        }
    }

    #[test]
    fn the_r9_and_the_k63_wireless_are_asked_about_a_confirmed_v9_turbo_plus_is_not() {
        assert!(is_unconfirmed("14391:24595:"));
        assert!(is_unconfirmed("6940:6992:"));
        assert!(!is_unconfirmed("14391:24586:")); // 3837:600a, tested on real hardware
        for id in IDS {
            assert!(id.len() == 9 && id.as_bytes()[4] == b':', "{id}");
            assert!(id.chars().enumerate().all(|(i, c)| i == 4 || c.is_ascii_digit() || ('a'..='f').contains(&c)), "{id}");
        }
    }

    // upgrade-electron 63d261c..094dd7c (2026-12-09): the new devices are asked about; the Razer Nari
    // Essential is confirmed by its owner (#412) and GameSir 3537:1040 is no longer read (#428, #438).
    #[test]
    fn the_devices_added_on_2026_12_09_are_asked_about() {
        for id in ["093a:eb01", "24ae:1905", "24ae:1906", "260d:0042", "373b:11ff", "3837:4245", "3837:418c", "3837:600d"] {
            assert!(IDS.contains(&id), "{id}");
        }
        assert!(!IDS.contains(&"1532:051e") && !IDS.contains(&"3537:1040"));
    }

    // upgrade-electron f976486 (2026-12-10): the BASIKE / RK receiver, KRUX Drox and the AULA 8K receiver.
    #[test]
    fn the_devices_added_on_2026_12_10_are_asked_about() {
        for id in ["258a:0150", "3299:2736", "372e:106c"] {
            assert!(IDS.contains(&id), "{id}");
        }
    }

    // test/research-1210 'Misiom Alpha Pro through Misiom's driver is a Windows route and not
    // confirmed yet (#421)'; unconfirmed.js hardwareOf `/^audio:([0-9a-f]{4}:[0-9a-f]{4})$/`
    #[test]
    fn a_device_read_through_its_makers_audio_driver_is_its_usb_id() {
        assert_eq!(hardware_of("audio:39a5:3ff1").as_deref(), Some("39a5:3ff1"));
        assert_eq!(hardware_of("audio:39A5:3ff1"), None, "lowercase only, as the JS pattern");
        assert_eq!(hardware_of("audio:39a5:3ff1:0"), None);
        assert_eq!(hardware_of("audio:39a5"), None);
        assert_eq!(hardware_of("audio:"), None);
        assert!(is_unconfirmed("audio:39a5:3ff1"));
        assert!(is_unconfirmed("audio:3206:7015"));
    }

    #[test]
    fn the_list_matches_unconfirmed_js() {
        assert_eq!(IDS.len(), 529);
        assert!(!IDS.contains(&"1532:0550"), "the Barracuda X 2.4 dongle, confirmed by its owner (#480)");
    }

    // upgrade-electron 4b74364 (2026-12-12): the first VT9 PRO 4K's receiver is asked about; the AULA
    // S75 Pro is confirmed by its owner (#81).
    #[test]
    fn the_devices_of_2026_12_12() {
        assert!(IDS.contains(&"24ae:1205"));
        assert!(!IDS.contains(&"05ac:024f"));
    }
}

# Changelog

All notable changes to this project are documented here. Versions follow
[semantic versioning](https://semver.org/); each entry corresponds to a
[GitHub release](https://github.com/battery-hub/battery-hub/releases).

## [Unreleased]

### Added
- Per-device tray icons: a device that goes offline keeps its icon for 30 seconds, greyed out with the level it had, before it is gone like any other offline device. Switching a keyboard from its dongle to its cable no longer makes the icon vanish and return. The card stays one card.
- A keyboard read on a ROG SPEEDNOVA receiver is named ROG AZOTH 96 HE (not "ROG Speednova 8K Receiver") and gets the keyboard icon.
- ASUS ROG Azoth 96 HE on its charging cable (0b05:1c10): level and charging, read on hardware (71 %, charging). With the keyboard's switch on "off" only the cable shows up, so Set up found nothing to scan. The cable joins the card of its SPEEDNOVA 8K receiver.

## [3.0.0] - 2026-12-30

The app is rewritten in Rust. Its source is at the `v3.0.0` tag, in `rust/`.

### Added
- About 1,200 new USB ids: hundreds of mice, keyboards, headsets, controllers and microphones, and many devices on their charging cable, so the card can show them charging. They come from the makers' own software and from other open projects. None of them is confirmed on hardware here yet, and the app says so; the full list is in the README.
  - Razer Wolverine V3 Pro, V4 Pro and Raiju V3 Pro Signature controllers. On the dongle they are asked only every 20 minutes, because each question would keep the controller awake.
  - Headsets and earbuds: JBL Quantum, Turtle Beach Stealth 700 Gen 3, Stealth Pro II and Atlas Air, Razer BlackShark for Xbox and PlayStation, Barracuda and Kraken, HyperX, SteelSeries, ASTRO A50 Gen 3, A50 X and A20 X, Jabra, Poly, EPOS, ROCCAT, Sony PULSE Explore, HATOR, HECATE, iKF, IQUNIX and ATK.
  - Mice: G-Wolves, Pulsar, Ninjutso, Finalmouse Starlight X, Scyrox, VAXEE, Darmoshark, ZOWIE, RAWM, Rapoo, Keychron, Attack Shark, VGN, AULA, ASUS ROG, MSI, Alienware and Gigabyte.
  - Keyboards: AJAZZ and AULA on their cable, Royal Kludge, ATK, VGN, PMO, WOB Rainy75 V2, Lofree Hyzen, ASUS ROG, Razer and DAREU.
  - Controllers of GameSir, BEITONG, BIGBIG WON, LeadJoy, 8BitDo, Flydigi and Lenovo, Switch pads of other makers; wireless microphones of RODE, Hollyland and Maono.
- Traditional Chinese (繁體中文), by KenT0311 (#622). Windows set to Chinese for Taiwan, Hong Kong or Macau gets it by itself; it can also be chosen in Settings.
- ASTRO A30 headset on two more of its dongles (9886:0050 and 004f, issue #279), and on all of them the level the headset sends by itself when it changes, for example when the charging cable goes in or out. Not confirmed on hardware yet.
- GamePower ULTIMA headset on its 2.4G dongle (0600:036c, issue #613): level and charging, asked the way GamePower's own software asks. Not confirmed on hardware yet.
- Skullcandy Crusher PLYR 720X (issue #603) and SLYR Pro Wireless headsets on their dongles, and a second PLYR dongle: level, asked the way Skullcandy's own Skull-HQ asks. Not confirmed on hardware yet.
- Pwnage StormBreaker V2, V3 and Max CF, Trinity CF, Vanta and Symm 3 mice, on their dongle and cable (issue #629): level and charging, asked the way Pwnage's own web hub asks. Not confirmed on hardware yet.
- Incott mice on Incott's 8K receiver (093a:522c), and the AULA SC900 Pro on its dongle and cable: level and charging, from what the mouse sends by itself while it is used. Not confirmed on hardware yet.
- More 8K mice of Keychron's platform (Keychron G and M series, Lemokey G2, G4 and LM7, SKN, JamesDonkey RSR7 Ultra+): level and charging, asked the way Keychron's own Launcher asks. Not confirmed on hardware yet.
- FURYCUBE G11 mouse, and others on the same 2.4G receiver (b832:0011, issue #640): level and charging, asked the way FURYCUBE's own app asks. Not confirmed on hardware yet.
- Keyboards on Shinetek's 2.4G receiver (1a2c:8fff), such as the AJAZZ AK820 Max Plus, Attack Shark X98 and LANGTU T75 and T98, and the AJAZZ AK820, AK820 MAX, AK108 V2 and Attack Shark X98 on their cable: level, and charging when the keyboard reports it, asked the way AJAZZ's own web driver asks. Not confirmed on hardware yet.
- Lunacy Another One mouse on its 2.4G dongle (093a:522c, issue #611): level and charging, from what the mouse sends by itself. Not confirmed on hardware yet.

### Fixed
- After a restart, a device that hasn't answered yet no longer shows as charging from the last time Battery Hub ran.
- A mouse whose receiver has two identical channels could show the level it had one reading earlier.
- A Logitech PRO X2 SUPERSTRIKE, and other mice on the same receiver (046D:C54D), no longer stay two cards when the mouse is also on its charging cable ([#619](https://github.com/battery-hub/battery-hub/issues/619)). Not confirmed on hardware yet.
- Mice of YXT's platform on their cable, such as the Fantech KANATA WIRELESS WG9RD, showed as off when added from the cable. Not confirmed on hardware yet.
- Keychron mice on the Keychron Link (3434:d030): Windows refused the read because the report is longer than Battery Hub asked for. Not confirmed on hardware yet.
- NuPhy WH80 on its dongle: the level is read from the place an owner measured, and dongles that scramble their answer are understood. Not confirmed on hardware yet.
- ROYALAXE keyboards on their 2.4G receiver (25a7:2420, issue #642) showed "not answering": they are now asked the way an owner of an R87 recorded, with level and charging. An Akko keyboard on the same receiver that has gone to sleep shows as off, not as "not answering". Not confirmed on hardware yet.

### Changed
- Confirmed by their owners: mice on the HS6209 receiver 1ea7:0066, and the AJAZZ AK820 Pro running the Jackrabbit QMK firmware on its 2.4G dongle.

## [2.1.4] - 2026-12-24

### Fixed
- A mouse whose receiver has two identical channels could stay on "waiting" for good, although Set up saw its level (Rapoo VT9 PRO 4K, issue #466): both channels are heard now, also for devices added with Set up. Not confirmed on hardware yet.
- A headset or mouse that is asleep or off could show 0 % and put a drop to zero in its history (HyperX Cloud III Wireless, issue #601): some receivers answer for a sleeping device with zeros. A 0 % straight after a clearly higher level now counts as asleep or off, for every device, and false zeros already saved leave the chart with the next reading.
- HyperX Cloud III Wireless and Cloud II Core Wireless (issue #601): the zeros their dongle sends for a sleeping headset are no longer read as a level at all. The Cloud III, Cloud III S, Cloud II Core and Cloud Flight S are now also asked whether they are charging.
- SteelSeries headsets that are switched off (Arctis 9, Arctis 7 2018, Arctis 7+, Nova 3P, Nova 5, Nova 7, Nova Pro Omni) could go on showing their last level, 0 % or 100 %, because the dongle repeats an old answer. Battery Hub now looks at the dongle's own link flag.
- With SteelSeries GG or Corsair iCUE open, an answer meant for that program could be taken for the battery (0 %, or a mouse shown asleep while in use). Only the answer to Battery Hub's own question counts now.
- Charging now shows on Razer BlackShark V3, V3 Pro, V2 HyperSpeed, Kraken V4 and Nari headsets, Corsair SABRE v3 PRO, NVIDIA SHIELD controllers, the Fractal Design Scape, Darmoshark and Rapoo mice, and AULA keyboards that report it as state 2. Headsets that go quiet on their cable (BlackShark V3 family, V2 HyperSpeed, Kraken V4, Audeze Maxwell for Xbox) and the HyperX Pulsefire Haste 2 no longer show as off while they charge.
- Logitech mice and keyboards that stop giving a level while they charge now keep the last one and show as charging. Older Unifying devices: three in-between levels and fast charging are read.
- Wrong levels: Attack Shark X6 and X3 and the first Fantech Helios XD3 (ten times too low), HyperX Pulsefire Dart (a false 5 %), copies of the DualShock 4 (a fixed 5 %), Delux M800 Pro (100 % as soon as the cable went in), Audeze Maxwell (0 % right after switching on), ASUS ROG Cetra SpeedNova (only the left earbud).
- A Steam Controller (2026) in any of its puck's four slots is found, not only in the first. A ROG keyboard on ASUS's SPEEDNOVA receiver (0b05:1ad0) is read, not only a mouse. The Waizowl OGM 8K and Razer Lancehead Wireless answer where they showed as not answering.
- These come from a check of every supported device in every state, against the makers' own software, other projects' recordings and owners' scans; most of them are not confirmed on hardware yet.

### Changed
- Confirmed by their owners: two Logitech devices on one Bolt receiver (046d:c548), an MX Keys S and an MX Master 3S, each on its own card.

## [2.1.3] - 2026-12-22

### Added
- AJAZZ AK820 Pro running the Jackrabbit QMK firmware, on its 2.4G dongle (0c45:fdfd, issue #307): level, charging and voltage, asked with the firmware's own RAW81 message, which its owner tested on the real keyboard. A keyboard on AJAZZ's stock firmware is asked the old way, as before.
- ASUS ROG Raikiri II Xbox Wireless controller on its dongle (0b05:1c92, issue #565): level and charging, asked with ROG's battery query on the dongle's control channel, as tested with Armoury Crate side by side in another project. Not confirmed on hardware yet.
- GameSir G7 Pro on its 2.4G dongle in PC mode (3537:6701, issue #560): Windows' own reading for it is a fixed 10 %. Battery Hub now asks the pad the way GameSir's app asks the G7 Pro. Not confirmed on hardware yet.
- Finalmouse UltralightX on its dongle (361d:0100, issue #571): level, asked the way Finalmouse's own XPANEL web app asks it. Not confirmed on hardware yet.
- Fractal Design Scape headset on its dongle (36bc:0001, issue #566): level, asked the way Fractal's own Adjust Pro web app asks it. Not confirmed on hardware yet.
- MCHOSE S9 PRO headset on its C-Media dongle (291d:385d, issue #583): level and charging, asked the same way as the V9 PRO (MCHOSE's own M HUB reads both with one message). Not confirmed on hardware yet.
- Cosmic Byte Aether mouse on its 2.4G dongle (248a:5b4a, issue #579): level, as Cosmic Byte's own Orbit web app reads it (the level the mouse sends by itself); on its cable (5b49) it shows as charging. Not confirmed on hardware yet.
- G-Wolves HTX Mini on its 8K Receiver-N (33e4:2717, issue #578) and its cable (2708): level and charging, asked the way G-Wolves' own web driver asks this model (the same way as the VUK). Not confirmed on hardware yet.
- CHERRY XTRFY K63W Pro on its USB cable (046a:0142): level and charging, tested on the real keyboard. By Tsuki-07 (#564).
- Attack Shark G3 Pro on its 2.4G receiver (1d57:fa60) and its cable (1d57:212c): level and charging, tested on the real mouse. By serge-create (#582).
- MCHOSE G87 V2 keyboard on its 1K 2.4G receiver (3837:201b, issue #591): level and charging, asked the way MCHOSE's own M HUB asks it. Not confirmed on hardware yet.
- 2.4G mice on the receiver 1ea7:0067 (issue #588): level, asked the same way as the other HS6209 receivers, whose layout it shares. Not confirmed on hardware yet.
- CHERRY XTRFY mice on their 1K receiver (046a:0330, issue #594), and the M64 Wireless on its cable (046a:0332): level and charging, asked the same way as the other mice on Compx receivers. Not confirmed on hardware yet.
- Fantech KANATA WIRELESS WG9RD on its 2.4G receiver (b6a4:40a1, issue #593) and its cable (40a0), and the other mice YXT's own web driver supports: level and charging, asked the way that driver asks them. Not confirmed on hardware yet.

### Fixed
- MCHOSE V9 PRO on its C-Media dongle (291d:385d, issue #43): newer headset firmware (0024) answers the battery request with a state byte of 0 on battery, which Battery Hub threw away, so the card said "not answering". An owner's test on real hardware got 55 65 28 00 at 40 %, as MCHOSE M HUB showed; that answer now counts as the level, on battery.
- Two Logitech devices on one Bolt receiver (046d:c548, issue #569), such as an MX Keys S and an MX Master 3S, showed as one "USB Receiver" card. Each paired device now gets its own card, as on Lightspeed receivers; Bolt keeps its pairing list at other receiver registers (as Solaar reads them). Not confirmed on hardware yet.
- Rapoo MT760PRO on its NearLink receiver (issue #413): while it charged from the PC, the card could show an old level from a frame the mouse had pushed earlier. Battery Hub now asks the mouse first, as Rapoo's A HUB Office does; its answer carries the charging state. Not confirmed on hardware yet.
- With the Windows taskbar at the top (or on a side) of the screen, the tray panel opened at the bottom of the screen (issue #567). It now opens next to the taskbar.
- A damaged settings file no longer stops Battery Hub from starting. The damaged file is kept beside it, and the app goes back to the last good copy it saved (it now keeps one), or starts with fresh settings, and tells you which.
- A device that got stuck while being read (some do when they lose power mid-answer) stayed unreadable until Battery Hub was restarted. The device reader now restarts itself after the second read in a row that never came back.
- Low battery and charging alerts could come from a level saved days ago, right after Battery Hub started. They now wait for a level read since the start.
- "Fully charged" only came after unplugging. It now comes when the device reaches 100 % on its cable, once per charge.
- A device could stay marked as charging, with no charger, after its level rose a little and settled one point lower. Any drop now ends the guess.
- Two different devices whose makers gave them the same dummy serial number (000000000000) were joined into one card.
- If the Windows battery watcher stopped answering, Bluetooth and Xbox cards kept showing its last level as fresh. The card now shows the age of that level, and the watcher is started again.
- When Windows failed to list the USB devices, Bluetooth and Xbox cards were not read either. They are now, and the log says why the list failed.
- Start with Windows, switched off in Task Manager or Windows Settings, came back on at the next start. It now stays off, and the switch in Battery Hub shows it.
- NVIDIA SHIELD controller: its battery request was sent in pieces, so it never answered. Not confirmed on hardware yet.
- Sony INZONE H9 / H7 on their serial dongle: a slow first answer was cut off too early.
- The "Restart and install" button could disappear after an update was downloaded, for example when the window was reopened offline.
- A window whose page crashed stayed blank. It is now opened again. Windows shutting down is no longer logged as a crash.
- "Time left" on headsets and controllers came out far too long, because the hours they were switched off counted too. It now counts the time they are on.
- The battery history kept about 4 days, or only hours when a level flickered by one point. It now keeps the 7 days it shows.
- Spanish, Chinese and Hebrew: the texts that still showed in English (sending a report, the check in Help, setting up a device, old reading alerts) are translated.
- Setting up a device: going back during a scan and opening another device could show the first scan on the second. Leaving the page now ends the scan.
- The language list was unreadable in the light theme, and small grey text was too faint in both themes.
- Start minimized also hid the window when you opened Battery Hub yourself. It now only applies to the start with Windows (in the Microsoft Store copy, still to every start).
- Two identical dongles without a serial number, such as two of the same mouse, showed as one device and only one was read. Each now gets its own card. By onkeld2313 (#551).
- Rapoo VT9 PRO 4K, first version, on its receiver (24ae:1205, issue #466): the mouse sends its level only while it moves, so after a start or an update the card could say it is not answering. Battery Hub now listens longer and says it is waiting for the mouse to send its level. Not confirmed on hardware yet.

### Changed
- Confirmed by their owners: AirPods Max over Bluetooth, in steps of 10 % (the headphones only broadcast their level in tens); MCHOSE G7 Max on its receiver (41e4:1001). MCHOSE's M HUB rounds its level to tens, Battery Hub shows the exact one.
- Remove on a card asks for a second click, because it also deletes the name, the settings and the history.
- A card that can't be read says why in plain words instead of the driver's own error. The error itself is still in the support check.
- Screen readers get the name and state of every switch, and the level on every card.
- The old reading alert no longer tells you to connect the device another way.
- Battery colours are the same everywhere: red up to 20 %, orange up to 45 %, as on the cards. The tray panel turned orange only at 20 % and red at 10 %, and the tray face at 25 % and 10 %.

## [2.1.2] - 2026-12-19

### Added
- SteelSeries Apex Pro TKL Wireless (2023) on its cable (1038:1632, issue #523) and its 2.4G dongle (1630): level and charging, asked the same way as the newer Apex Pro TKL Wireless (SteelSeries GG lists both as one keyboard family). Not confirmed on hardware yet.
- EVGA X20 mouse on its 2.4G receiver (3842:2402) and on its cable (3842:2420), issue #518: level and charging, asked the way EVGA's own Unleash RGB asks. Not confirmed on hardware yet.
- Razer BlackShark V3 for PlayStation on its dongle (1532:101E, issue #516): level, asked the same way as the BlackShark V3 (Synapse treats both as one headset family). Not confirmed on hardware yet.
- AULA A700 headset on its dongle (38a6:0001, issues #519, #520): level, charging and off, asked the way AULA Hub's own headset service asks. Not confirmed on hardware yet.
- RAWM mice on the RAWM Receiver (1915:232a, issue #522): level and charging, asked the way RAWM's own web hub asks. Not confirmed on hardware yet.
- HyperX Cloud Stinger Core Wireless on its PC, PlayStation and DTS dongles (0951:170b, 03f0:0a93, 03f0:0a8e, issue #526): level and charging, asked like the Cloud Core Wireless. Not confirmed on hardware yet.
- Misiom Aries Pro headset on its dongle (39a5:3d21, issue #532): level, asked the way Misiom's own O HUB asks. Not confirmed on hardware yet.
- SMX (Silver Monkey X) Bonobo V2 RGB mouse on its 2.4G receiver (248a:8373) and on its cable (248a:fb01), issue #530: level, asked the way SMX's own web driver asks. Not confirmed on hardware yet.
- Turtle Beach Stealth 600X Gen 3 on its transmitter (10f5:223c, issue #542), and the other Stealth 600 Gen 3 transmitters for Xbox, PC and PlayStation (10f5:2232, 2275, 224c, 225a, 2238, 2242): the level, asked with the same Airoha battery request as the Stealth 500P. No charging state on the transmitter. Not confirmed on hardware yet.
- Older Logitech Unifying mice and keyboards that use HID++ 1.0 (issue #529): Battery Hub only spoke HID++ 2.0, so these were never read. It now reads their battery register the way Solaar does: a level in percent, or in four steps on the oldest ones. Not confirmed on hardware yet.
- Havit MS65WB mouse on its HS6209 receiver (32c2:0012, issue #543): level, asked the same way as the other HS6209 receivers. Not confirmed on hardware yet.
- G-Wolves Fenrir Pro on its 8K Receiver-N (33e4:3617, issue #546) and its cable (3608), and G-Wolves' other mice on the same newer protocol: HSK Pro 2.0 (6817, cable 6808), HTXU (5617, cable 5608), HTM Plus (cable 3808) and the shared 8K receiver (3817). Level and charging, asked the way G-Wolves' own web driver asks these models. Not confirmed on hardware yet.
- Turtle Beach Pure Air mouse on its transmitter (10f5:5012, issue #552) and its cable (5010): level and charging, asked the same way as the Burst II Air (Turtle Beach's Swarm II puts both mice on the same platform). Not confirmed on hardware yet.

### Fixed
- AJAZZ AJ179 V2 while it charges on its cable (248a:5c2e, 5d2e, 5e2e, issue #548): it showed up as a separate "AJAZZ AJ179" that Battery Hub could not read. The cable is now read with the same battery request as the receiver and joins the mouse's card. Not confirmed on hardware yet.
- Logitech PRO X Wireless headset (046d:0aba, issue #550): the level read about 20 points low (26 % where G HUB showed 47 %). Battery Hub turned the headset's voltage into a percent with a curve made for other Logitech headsets; it now uses the PRO X Wireless's own battery curve from G HUB. Not confirmed on hardware yet.
- Razer DeathAdder V2 X HyperSpeed (1532:009c, issue #536) and other devices where Windows doesn't give one part of the device its serial number: that part was listed as a separate device, so the card the owner added lacked the one part Razer's battery request goes to ("could not send feature report"). The card now also gets that part. Not confirmed on hardware yet.
- On some PCs the device list could time out ("Windows took too long to list your USB devices", issues #355, #533), so no device showed up. A device that doesn't answer can hold one of the few background threads the USB reader has for several seconds; with a few of them, the device list had to wait behind them. The reader now has more of these threads, so the list always gets one.
- Rapoo MT760PRO on its NearLink receiver (24ae:186a, issue #413): Battery Hub now asks the mouse for its level the way Rapoo's own A HUB Office does, instead of only waiting for the mouse to send it now and then. Not confirmed on hardware yet.
- Two Logitech LIGHTSPEED receivers of the same kind plugged in at once (such as a G515 keyboard's and a PRO X mouse's, issue #487): this receiver has no serial number, so Battery Hub saw them as one and only asked the first for its devices. Each receiver is now asked on its own, so the second one's device shows up in Add device too.
- GameSir Cyclone 2 and G7 Pro 8K (issues #495, #512): Battery Hub now sends the same "keep-alive" message GameSir Connect sends before the pad reports its level, tries each of the pad's vendor channels, and knows all 28 G7 Pro 8K ids GameSir Connect lists (it knew 4). A Cyclone 2 receiver with no pad behind it now shows "off" instead of "not answering". Not confirmed on hardware yet.

### Changed
- Confirmed by their owners: the Glorious Model O 2 Wireless on its receiver (093a:822d), the FGG MADLIONS MAD G on its MAG 1K dongle (373b:100f), the Corsair Virtuoso MAX again on 2.1.1, the Turtle Beach Stealth 500P on its dongle (10f5:2280), the MelGeek MG-Dongle (0416:e324) and the Logitech G522 LIGHTSPEED headset (046d:0b18).
- Claw's Nexus Air mouse on its receiver (3554:F512) is now named in the device list: its owner reports Battery Hub reads it, the same way as the VXE mice on Compx receivers.
- Device list: the Fevell Z1 (04f3:026f) works with Set up, as its owner reports (#554).

## [2.1.1] - 2026-12-15

### Added
- Razer Mouse Dock Pro: its card now shows which mouse is on the dock under its name (such as "Basilisk V3 Pro"), as the dock reports it (issue #336, an idea and the command from its owner).
- Genesis Zircon 660 Pro on its 2.4G dongle (331a:502e, issue #485): level (in 10 % steps) and charging, asked the way Genesis' own Zircon 660 Pro software asks it. Not confirmed on hardware yet.
- LunaFury TYPE33 on its 8K receiver (373e:0084, issue #422): LunaFury's own web driver asks it for the battery exactly as Battery Hub asks LAMZU-style receivers, so it is now listed. Not confirmed on hardware yet.
- Darmoshark M5 Pro on its MOJI 8K receiver (1915:0725, issue #483), read as Darmoshark's own web driver reads it. Not confirmed on hardware yet.
- FGG MADLIONS MAD G on its MAG 1K dongle (373b:100f / 1010, issue #492), read as FGG's own FGG HUB reads it, with charging. Not confirmed on hardware yet.
- Redragon King Pro 4K (M916-PRO-4K, 3554:f54c / f54f, issue #432): the level is worked out from the mouse's voltage, as Redragon's own software does. Not confirmed on hardware yet.
- Glorious Series One PRO Wireless (258a:2031 and its cable 2018, issue #472), Model O PRO Wireless and Model D PRO Wireless: Glorious CORE reads them the same way as the Model O 2 PRO. Not confirmed on hardware yet.
- Rapoo VT9 PRO 4K (the first version) on its receiver (24ae:1205, issue #466): level, from the message the mouse sends by itself, read the way Rapoo's own AHUB driver reads its Telink mice (the owner's scan reads 99 % at their 99 %). Nothing is written to it. Not confirmed on hardware yet.
- Rapoo VT9 on its receiver (24ae:1414, issue #513) and its cable (4614): read like the other VT mice, from the level the mouse sends, as Rapoo's own web driver lists it. Not confirmed on hardware yet.
- Rapoo MT-series mouse on receiver 24ae:187b (issue #404): Battery Hub listens for the level it sends now and then, as Rapoo's own driver does for its MT760 family. Not confirmed on hardware yet.
- Mice on the USB Receiver 1919:1919 (issue #277), asked the way the Redragon M690 PRO family is. Not confirmed on hardware yet.
- Keychron mice behind the Keychron Link (3434:d030, issue #72) and the Wireless Link-KM (362d:d107 / d108, issue #342), asked the way Keychron's Launcher asks them. Not confirmed on hardware yet.
- The Logitech G PRO 2 LIGHTSPEED receiver (046d:c543, issue #489) is known as a single-device receiver, so its card joins the mouse's cable card.
- MelGeek keyboards on the MG-Dongle (0416:e324, issue #441), asked the way MelGeek Hive asks the dongle, with charging. Not confirmed on hardware yet.
- PMO keyboards (Aurora 80, PMO P75, WAVE 75, PMO 80) on PMO's 2.4G receiver 36b0:3002 (issue #342), read as PMOHub reads them, with charging. Not confirmed on hardware yet.
- Dark Project ONIONITE 87 on its 2.4G receiver (342d:e411, issues #484, #486), asked the way Dark Project's own WEB LAB asks it. No charging flag. Not confirmed on hardware yet.
- ATK A87 Ultra, A98 Ultra and RS8 Neo keyboards on their 8K receivers (373b:1242 / 1244 / 1255, issue #341), read as ATK HUB reads them. Before, the A87 Ultra's receiver was taken for an ATK mouse and showed "asleep". Not confirmed on hardware yet.
- SONY INZONE H9 and H7, the first versions (054c:0e53, issue #475): level and charging over the dongle's serial port, the way INZONE Hub talks to it, from @xunmo1 (pull request #461), tested on a real H9. A serial port can't be shared, so the level shows while INZONE Hub is closed. The H7, which uses the same dongle, isn't confirmed yet.
- ASUS ROG Cetra Open Wireless (0b05:1cac, issue #479): both earbuds' levels (the card shows the lower one) and charging, asked the way ASUS's own Gear Link web app asks. Not confirmed on hardware yet.
- Logitech G522 LIGHTSPEED (046d:0b18, issue #436): level and charging, asked through the receiver the way HeadsetControl, tested on a G522, asks. Not confirmed on hardware yet.
- ENDORFY Viro Wireless on its other receivers (3738:0072, the black headset, issue #474, and 3738:00f0), which ENDORFY's own Viro Studio installs as the same device as the 00ee already read. Not confirmed on hardware yet.
- Maono PD100W mic through its Wireless Mic RX receiver (352f:0414, issue #408), asked the way Maono Link asks it. Not confirmed on hardware yet.
- Yealink BT51 Bluetooth dongle (6993:b204, issue #459): the headset's level, asked the way Yealink USB Connect asks it. Not confirmed on hardware yet.
- GameSir Cyclone 2 (3537:0575, issue #495, and the ids GameSir Connect lists for it): level and charging from the messages the controller sends by itself, read where GameSir's own GameSir Connect reads them. Nothing is written to it. Not confirmed on hardware yet.
- GameSir G7 Pro 8K (3537:1033, 1035, 10c5, 10c6, 10b8, issue #512): its real level and charging, read the way GameSir Connect does (its 0F F2 00 heartbeat, then report 0x12). Before, only its Xbox side was seen, which always says full, so it showed 100%. Not confirmed on hardware yet.
- MCHOSE G7 Max on its receiver (41e4:1001, also 1003 and the cable 1204; issue #511): level and charging, asked the way MCHOSE's own G7 MAX driver does. Not confirmed on hardware yet.
- GANSS GS3104T-PRO on its 2.4G dongle (05ac:024f, issue #497), told apart from the AULA, AJAZZ and Lofree boards on the same id by its name, and asked the way GANSS's own web driver and two projects tested on this keyboard do. Not confirmed on hardware yet.
- Glorious Model O 2 Wireless (093a:822d, issue #502), Model D 2 Wireless and Model O 2 Mini Wireless, on their receivers and cables: Battery Hub listens for the level the mouse sends about once a minute, as Glorious CORE does (nothing is written to it), so the first reading can take a minute. Not confirmed on hardware yet.
- Turtle Beach Stealth 500P on its dongle (10f5:2280, issue #510): the level, asked with the same Airoha battery request as the Audeze Maxwell. No charging state on the dongle. Not confirmed on hardware yet.
- Razer BlackShark V2 Pro (2023) on its 2.4 GHz dongle (1532:0555, issue #503): level and charging, asked the way Razer Synapse does. Not confirmed on hardware yet.
- BEITONG BTP-KP70A on its XInput dongle (20bc:5130, issue #458): level and charging, as BEITONG's own iControl app reads them, instead of Windows' coarse Xbox reading. Not confirmed on hardware yet.

### Changed
- Scyrox Turbo 8K and other Scyrox mice (receivers 3554:f517, f5f4, f5f7; cables f515, f5f6; issue #506): the level is worked out from the mouse's voltage, as Scyrox's S-center does, so it matches the app instead of the mouse's rougher own number. Not confirmed on hardware yet.
- A keyboard, mouse, headset or controller on a receiver with a plain name ("2.4G Dongle") gets its own icon instead of the plug, from what Battery Hub knows it reads (issue #499). Cards already added get it at their next reading; an icon you picked yourself stays.
- DAREU mice on Compx receivers (such as the A950 Air, issue #392): the second charging state DAREU's own ALL IN ONE app shows with a charging bolt now shows as charging too.
- GameSir Nova 2 Lite: a level the controller reports above 100 shows as 100, as GameSir Connect does, instead of no reading.
- DAREU 2.4G receivers with TG firmware (issue #434): asked the way DAREU's own ALL IN ONE app asks them, which also checks the answer more strictly, and two more receivers are known: 260d:0037 (keyboards such as the EK87 PRO, Z82 PRO and A98) and 260d:1131 (mice such as the A980 PRO and A950 AIR on TG firmware). Not confirmed on hardware yet.
- Pulsar mice (such as the TenZ 2.0 on the LINK 2 dongle, issue #467): the level is now worked out from the battery voltage the mouse sends, the way Pulsar's own configurator does, so it matches what Pulsar's software shows.
- Logitech G PRO X 2 LIGHTSPEED (issue #256): the headset is first asked where its battery feature is, as HeadsetControl now does, and the fixed position is only the fallback.
- KRUX Drox: charging now shows too (byte 9 of the battery answer, as PMOHub reads it).
- Confirmed by their owners: XP-Pen tablets over Bluetooth (Deco mini7W V2, issue #329), the AULA S75 Pro on its 2.4G dongle (issue #81) and the Redragon M602-KS on its receiver (issue #271) and the Razer Barracuda X (2022) on its 2.4 GHz dongle 1532:0550 (issue #480). The Keychron M3 on the Keychron Link works when added with Set up (issue #460).

### Fixed
- Telink mice on 320f receivers (issue #11): when the mouse refused the first way of asking, or answered it with 0, Battery Hub said "off" without trying the others. It now tries each, including the shorter request Telink's own software was seen sending. Not confirmed on hardware yet.
- XP-Pen tablets over Bluetooth (issue #329) could drop out of Add device and their card when other paired Bluetooth devices were slow to answer: the tablet is now read first, what was read is kept even if the Bluetooth read runs long, and one failed subscription no longer stops it.
- CORSAIR Virtuoso MAX, HS80 MAX and Void Wireless v2 (issue #514): Windows refused every request with "Cannot write to hid device", because it went out in the form Linux takes. It is now sent the way Windows expects for these receivers (like the Virtuoso SE, which works). Not confirmed on hardware yet.
- Send device report no longer points a keyboard to another product's report just because they share a USB id (05ac:024f and others told apart by name): the name has to match too (issue #497).
- BY Tech mice (PIAO, EWEADN and others on 372e): while charging below full they showed "not answering"; the top bit of their level byte is the charging flag, as MCHOSE's driver for the same chip reads it.
- Mice on HS6209 2.4G receivers (1ea7:0064 / 0066 / 0169, 32c2:0018 / 0064 / 0066, UGREEN 2b89:0043, Trust GXT 929 HELOX 145f:0326; issues #48, #447, #457, #395, #399, #64, #238, #302, #493) showed only whether the mouse was on. They now show its level, asked with the status command two open projects use on real hardware (mouse-battery-tray and acer-popgo-companion), with the Windows control-transfer fallback for receivers that ignore a plain write. These receivers send no charging flag. Not confirmed on these mice yet.
- CORSAIR K63 Wireless on its receiver (issue #387): Battery Hub's own request went out in a form the keyboard ignores, so it only showed a level while iCUE was open. It is now sent the way ckb-next sends it.
- Headsets that share the generic C-Media receiver id 291d:385d with the MCHOSE V9 PRO (such as the Secret Gear SX2 Ultra, issue #488, and the GamePro Skadi, issue #318) were taken for a V9 PRO and showed "headset is not answering". Only a receiver that calls itself V9 PRO (or G9 PRO) is read that way now.
- A device that came back with another serial number (the ROG OMNI RECEIVER, issue #424) showed "not connected" on its card while Add device offered it as a new device, and adding it again made one more card each time. Its card now follows it, when it is the only one of its kind connected.
- At start, the tray showed Battery Hub's own icon until each device's first reading, which for a device read through Windows took a whole poll interval (issue #468, thanks @linlinglin for the detailed write-up). The tray now starts on the last saved readings, and a card that waits for Windows' first scan is read again a few seconds later.
- A card made with Set up before Battery Hub could read the device itself (a Rapoo MT760PRO, issue #413) kept its own way of reading, and kept timing out. When that read fails, Battery Hub's own reader for the device now gets a turn.
- Set up scans showed only the first 32 bytes of each message, which hid a level further in (the GameSir Cyclone 2's is byte 36). A message with data past byte 32 now shows up to its last data byte, within 64.

## [2.1.0] - 2026-12-10

### Added
- MCHOSE V9 Turbo headset on its dongle (3837:600d, issue #442): level and charging, asked the way MCHOSE's M HUB asks the V9 Turbo+ (the owner's scan shows the same answer, 50 %). Not confirmed on hardware yet.
- Rapoo V700DIY-98 keyboard on its 2.4G receiver (24ae:1905, issue #439): Battery Hub listens for the level and charging the keyboard sends by itself (the same byte its owner's Set up profile reads), and writes nothing to it. No Set up needed. Not confirmed on hardware yet.
- Rapoo V700-DIY 87 keyboard on its 2.4G receiver (24ae:1906, issue #446): read the same way as the V700DIY-98, from the level byte its owner's Set up profile reads. No Set up needed. Not confirmed on hardware yet.
- MCHOSE G3 V2 and G3 V2 Pro mice on their receiver and cable (3837:4245 / 418c, issue #443): level and charging, asked the way MCHOSE's gmouse web driver asks its G-series mice (the same read as the G3 A; another project checked it on a real G3 V2). Not confirmed on hardware yet.
- ATK YOGO 75 PRO keyboard on its 2.4G dongle (373b:11ff, issue #444): level and charging, asked the way ATK's own ATK HUB asks it. Not confirmed on hardware yet.
- DAREU keyboards on the 2.4G receiver 260d:0042 (issue #434): level and charging, asked the way DAREU's own web driver asks the keyboard behind this receiver. Not confirmed on hardware yet.
- Ninjutso TEN / TEN AIR on its receiver (093a:eb01, issue #445): level and charging, read the same way as the Sora V3 (from Ninjutso's NinjaForce web panel, as another project read it). Not confirmed on hardware yet.
- AULA keyboards on BY Tech's 8K Wireless Receiver (372e:106c, such as the AULA HERO 68 XS, issues #273, #337): level and charging, asked the way AULA's own web driver (AULA HUB) asks them. The battery message in one owner's scan decodes to the level they saw. Not confirmed on hardware yet.
- BASIKE BA-KEY391 and Royal Kludge keyboards on the 2.4G receiver 258a:0150 (issue #89): level and charging, asked the way Royal Kludge's own RK software asks this receiver. Not confirmed on hardware yet.
- Misiom Alpha Pro headset on its 2.4G dongle (39a5:3ff1, issue #421): level, read the way Misiom's own O HUB reads it, through Misiom's audio driver (so that driver, installed with O HUB, must be there). It appears in Add device. Not confirmed on hardware yet.
- AirPods Max and Beats headphones (Studio3, Solo3, BeatsX, Powerbeats3; issues #452, #286): Windows gets no level for them, so Battery Hub now listens, while they are connected, to the short status signal they send out (the one an iPhone's battery pop-up uses), and shows the level in steps of 10 %, with charging. Nothing is sent to them. Not confirmed on hardware yet.
- Misiom Scorpio headset on its 2.4G dongle (3206:7015, issue #451): read like the Alpha Pro, through Misiom's audio driver, the way Misiom's O HUB reads it. Not confirmed on hardware yet.
- HECATE G3 Max headset on its dock base, receiver and cable (35bb:a22b, a226, a22a, a225; issue #453): level and charging, asked the way Edifier's HECATE app asks it (the same as the G5 Max). Not confirmed on hardware yet.
- ENDORFY Viro Wireless headset on its 2.4G receiver (3738:00ee, issue #401): level and charging, asked the way ENDORFY's own Viro Studio asks it. Not confirmed on hardware yet.
- HUAWEI CD28-S (星跃鼠标 GT) mouse on its NearLink receiver (12d1:10db, issue #319): level and charging, asked the way HUAWEI GoPlay asks it. Not confirmed on hardware yet.
- MSI GM41 Lightweight Wireless on its receiver and cable (0db0:0d4c / 0d4b, issue #155): level and charging, from the message the mouse sends by itself, read the way MSI Center reads it. Nothing is written to it. Not confirmed on hardware yet.
- Flydigi Controller Charging Dock 2 Pro (37d7:6001, issue #373): while a controller sits on the dock, the dock's card shows its level in steps of 20 %, as Flydigi Space Station shows it. Nothing is written to it. Not confirmed on hardware yet.
- Akko keyboards on Akko's "2.4G Wireless Keyboard" receiver (25a7:2420, issue #456), read the way Akko's own web driver reads them. Not confirmed on hardware yet.
- XP-Pen pen tablets over Bluetooth, such as the Deco mini7W V2 (issue #329): level and charging, asked over XP-Pen's own Bluetooth channel the way XP-Pen's driver asks it (Windows shows no level for them). Not confirmed on hardware yet.
- KRUX Drox keyboard on its 2.4G dongle (3299:2736, issue #332): level, asked in the commands of Krux's own web driver, read the way PMO's hub (the same software) reads it. Not confirmed on hardware yet.

### Changed
- The Razer Nari Essential on its USB dongle (1532:051e, issue #412) is confirmed: its owner reports it works.
- Logitech G733 (046d:0ab5, 0afe, 0b1f, issue #402): the level now follows Logitech's own battery curve for each G733 model, from G HUB. On one owner's headset the same voltage showed 54 % and now shows 83 %, close to what G HUB shows.
- Razer devices that give Windows no name (the Mouse Dock Pro, the DeathAdder V3 Pro dongle; issues #336, #259) are named from Battery Hub's Razer list instead of "Unknown device"; saved cards take the name too.

### Fixed
- Settings → Run check: when Windows took too long to list the USB devices, the check said the device reader didn't start and suggested reinstalling Battery Hub (issue #355). It now says Windows was slow, and suggests restarting Battery Hub and unplugging unused USB hubs or receivers.
- Generic 2.4G mice on the 1EA7 receiver (1ea7:0064 / 0066, issues #447, #457, #395, #48): the card showed a level that never changed. The byte it came from only says whether the mouse is on (seen in dumps of a real Fantech Raigor III), and this receiver gives no battery level. The card now says so, and shows when the mouse is off.
- Razer wireless mice (issue #411, also #336): when Razer Synapse or Chroma answered first, or the dongle said "failed", Battery Hub gave up with "device did not accept the request". It now asks again, the way Razer's own software does, and if it still fails, the card says what the dongle answered.
- Ninjutso Sora V3 on its 2.4G receiver (093a:eb02, issue #379): the card said it could not send to the device. Battery Hub asked the receiver on one collection only; it now tries the others too, as Ninjutso's NinjaForce panel does, and first asks the receiver whether the mouse is on. Not confirmed on hardware yet.
- Rapoo MT760PRO on its NearLink receiver (24ae:186a, issue #413): the card said "mouse is not answering". This mouse sends its level only now and then, and nothing can ask it for one (Rapoo's own web driver only listens too), so the card now waits for it and keeps the last level. Not confirmed on hardware yet.
- NuPhy Air75 V3 on its U1 dongle (19f5:2620, issue #448): the card said the keyboard wasn't answering. The dongle does answer, but it refuses NuPhy IO's battery read (an error and no data, seen on a real Air75 V3), and NuPhy IO itself shows no battery for this keyboard. The card now says the keyboard gives no battery level over its dongle. Thanks @fanatic789 (PR #450), who found it on a real keyboard.
- NuPhy keyboards: when a keyboard didn't answer the mode question, the second try checked its answer against the wrong place (the product id was taken as the battery's offset), so it could never read a level. It now checks offset 0x20, as intended (found by fanatic789 in PR #450). Not confirmed on hardware yet.

## [2.0.13] - 2026-12-08

### Added
- ASUS ROG Chakram (the first one) on its receiver and cable (0b05:18e5 / 18e3, issue #437): level and charging, read as G-Helper reads it. This mouse gives its level in quarters, so it shows 25, 50, 75 or 100 %. Not confirmed on hardware yet.
- Rapoo MT760PRO on its NearLink receiver (24ae:186a, issue #413): Battery Hub listens for the level the mouse sends by itself, as Rapoo's own driver does, and writes nothing to it. Not confirmed on hardware yet.
- Razer Nari Essential headset on its USB dongle (1532:051e, issue #412), read the way Razer Synapse reads the Nari, with the level Synapse shows. Not confirmed on hardware yet.
- Glorious Model O 2 PRO and Model D 2 PRO, 1K and 4K/8K, on their receivers and cables (258a:2035 and siblings, issue #423): level and charging, asked the way Glorious CORE asks them (read out of CORE by other projects; the same read as the first Model O Wireless). Not confirmed on hardware yet.
- AULA S75 Pro on its 2.4G dongle (05ac:024f, "2.4G Dongle", issue #81): level, asked the way AULA's own S75 Pro driver asks it (the same as the F108 Pro; read out of that driver by other projects, one of them on a real S75 Pro). No charging state. Not confirmed on hardware yet.
- ASUS ROG Azoth and other ROG keyboards on the ROG OMNI receiver (0b05:1ace, issues #86, #424): level and charging, asked the way G-Helper asks them (report 2, next to the mouse on report 3). The receiver shows a mouse when one is on, else its keyboard. Not confirmed on hardware yet.
- GameSir Super Nova on its receiver (3537:103e, issue #430): level and charging, asked the way GameSir's own client asks the Super Nova and NovaPro (read out of it by other projects). Not confirmed on hardware yet.

### Changed
- The G-Wolves VUK on its 8K Receiver-N (33e4:3917, issue #375) is confirmed: its owner reports it works.
- The AJAZZ AF82 on its 2.4G dongle (05ac:024f, issue #81) is confirmed: its owner reports it works.
- Logitech mice on a one-device LIGHTSPEED receiver (046d:c539, issue #243) joining their cable and receiver into one card is confirmed: the G903's owner reports one card, and charging shows on it.
- The issue bot no longer reopens an issue its reporter closed with "Close with comment" (issue #375): the comment comes a moment before the closing, and it was taken for a new reply.
- The issue bot hides a comment that tells people to download and run a program (issue #418: a fake "Bluetooth cache fix" that installed a trojan), and warns readers under it. It also catches such a command when the web address is hidden inside it (issue #438).
- The Razer Mouse Dock Pro (1532:00a4, issue #336) is confirmed: its owner reports it works (level and charging of a Basilisk V3 Pro on the dock). The card still says "Unknown device" for the docked mouse.

### Fixed
- The GameSir Nova Lite on its receiver (3537:1040, issues #428, #438) showed "controller is not answering". Its id came from other projects, isn't in GameSir's own app, and two owners' controllers don't answer that read, so Battery Hub no longer claims it.
- Redragon M602-KS on its receiver (258a:002f, issue #271) said "could not get feature report": the receiver only answers when it is asked at its own report size (8 bytes), as the scan showed. Battery Hub now asks again at that size when the bigger request is refused. The Delux M800 (248a:5b2e / 5b2f, issue #428) showed the same message and gets the same second try. Not confirmed on hardware yet.
- The Ardor Gaming Renegade mouse on its 2.4G receiver (25a7:fa4a, issue #406) showed a tenth of its level (7 % for 70 %): its receiver counts in tens, as Ardor's own utility shows. Not confirmed on hardware yet.
- The Wobkey Rainy75 on its 2.4 GHz dongle (320f:5088, issues #65, #407) now gets read: its dongle only answers in short windows (about 0.2 s, every 1.2 s, with a pause of almost 3 s every few windows), so one question per read nearly always missed. A keyboard read now asks up to 12 times in a quick burst, and once more after the pause, and stops at the first answer. Not confirmed on hardware yet.
- A tray icon you set to show on the taskbar stays there when you switch the tray between one icon per device and a single list icon, when a device disconnects, and when you turn the tray off and on. Each tray icon now has a fixed identity that Windows remembers, and the list view uses the first per-device icon, so a pin carries over between the views. Per-device icons get the cards in the order they really sit on the taskbar, and the tray shows at once when it is turned on and stays hidden while it is off. After this update Windows sees the icons as new, so pin the one you want once more.
- AJAZZ AJ179 V2 receiver (249a:5c2f, issues #405, #112): on some Windows PCs the mouse showed "not answering". The battery request now goes out the way Windows expects for this receiver, with the old way kept as a second try. The same receiver also serves other brands' mice, such as the VALKYRIE VK M3. Not confirmed on hardware yet.

## [2.0.12] - 2026-12-05

### Added
- A device on the "not confirmed yet" list asks, after a day of readings, whether its level is right. One click tells us it works (with or without a GitHub account), so it can be marked as tested; "No, it's wrong" asks for the real level and sends a device report. Until now only devices set up with the scan asked this.
- Rapoo VT0 Air MAX on its dongle (24ae:14a1, issue #388) and its cable: level and charging, read from the status message Rapoo's own web driver reads for this model (the same as the VT3 MAX). Not confirmed on hardware yet.
- HyperX Cloud Flight 2 Wireless (03f0:0ac1, issue #150): level and charging, asked the way two other projects read it on the headset (HyperX's NGENUITY can't be read). Not confirmed on hardware yet.
- Logitech G321 LIGHTSPEED headset on its receiver (046d:0b39, issue #84): level, asked the way G321 Studio and another battery app read it (G HUB can't be read). The receiver gives no charging flag. Not confirmed on hardware yet.
- HECATE G3M PRO mouse on its receiver (35bb:d3fb, issue #391): level and charging, asked the way HECATE's own software asks it (read out of that software by two other projects, each on a real mouse). Not confirmed on hardware yet.
- Icefall PRO G375 (379a:0921, issue #297): level and charging, asked as I-CHIP's own software kit asks. The owner's scan already holds that answer at 100 %. Not confirmed on hardware below full yet.
- AJAZZ AJ179 NL P on its NearLink dongle and cable (7768:642e, 6d2e; issue #62): level, read like the AJ159 NL P, which AJAZZ's own driver lists the same way. Not confirmed on hardware yet.
- CORSAIR K63 Wireless on its USB receiver (1b1c:1b50, issue #387): level and charging, read with the battery message the open-source ckb-next reads for this keyboard, which the owner's scan already holds ("High" in iCUE). Like iCUE, it gives only a rough level, so the card shows 15, 30, 50 or 100 %. Not confirmed on hardware yet.
- MCHOSE R9 headset (3837:6013, issue #386): level and charging, asked the way MCHOSE's own M HUB asks it (the same messages as the V9 Pro 2). Its owner's scan already holds those answers: 75 % with the headset at about 80 %. Not confirmed in Battery Hub yet.
- AJAZZ AJ179 V2 on its 2.4G receiver (249a:5c2f; issues #105, #112, #351): level and charging. Thanks @thumb2086 (PR #353), who worked it out and checked it on a real mouse.
- Weikav NUT75, NUT65 V2 and MOX65 on their 2.4G receiver (0c45:fef9, issue #364): level and charging, asked the way Weikav's own web driver asks them. Not confirmed on hardware yet.
- NuPhy Node 75 and Node 100 on their cables (issue #291): level and charging, read like the WH80, as NuPhy IO lists them. Not confirmed on hardware yet.
- G-Wolves VUK on its 8K Receiver-N (33e4:3917, issue #375) and its cable: level and charging, asked the way G-Wolves' own web driver asks this model. Not confirmed on hardware yet.
- Turtle Beach Burst II Air on its receiver (10f5:5004, issue #366) and its cable: level and charging, read the way Turtle Beach's own Swarm II software reads them (worked out of that software by another project, which read the level on a real mouse). Not confirmed in Battery Hub yet.
- BenQ ZOWIE DW mice (EC-DW, FK-DW, S-DW, U2-DW, ZA-DW) on their 4K receiver (04a5:800a, issue #339), and the EC-DW on its cable: level and charging, read with the one read-only message ZOWIE's own firmware update tool uses (decoded by another project, which tested it on an EC2-DW). The mouse gives only its voltage, so the level is worked out from it, using the mouse's own LED thresholds. Not confirmed on hardware yet.
- AJAZZ AJ159 NL and AJ159 NL P on their NearLink dongles and cables (7768:6426, 6425, 6d26, 6d25; issue #345): level, asked with the read-only info request AJAZZ's own app sends at start (measured on an AJ159 NL P by another project), and taken from the level the mouse sends by itself every half minute. Not confirmed on hardware yet.
- EWEADN DK87, DK68, DK75 and T75 keyboards on their 2.4 GHz receiver (056d:c077, issue #350): level and charging, asked as EWEADN's own web hub asks. Not confirmed on hardware yet.
- Razer Mouse Dock Pro (1532:00a4, issue #336): the docked mouse's level and charging, asked through the dock as Razer's mice are. Its owner read it this way with a Basilisk V3 Pro (100 %, not charging); not confirmed in Battery Hub yet.
- ASUS ROG Strix Impact II Wireless on its receiver (0b05:1949, issue #343): level and charging, read as G-Helper reads it. This mouse gives its level in quarters, so it shows 25, 50, 75 or 100 %. Not confirmed on hardware yet.
- HATOR Pulsar 3 Wireless (379a:3907, issue #376), the non-PRO model: already read through its receiver, now on the device list. Its owner checked the level by hand.

### Changed
- The EPOS BTD 800 dongle (1395:0382, issue #324) is confirmed: its owner reports it works.
- After an empty scan, the Set up tips and the issue bot no longer tell people to switch to Bluetooth.

### Fixed
- Bluetooth keyboards and mice whose name doesn't say what they are (issue #378, a HATOR Rockfall 3 TKL listed as "Rockfall 3 WL") got the plug icon. Battery Hub now asks Windows what it made of the device: a keyboard or a mouse, and picks the icon from that. A card added earlier gets it on its next reading; an icon picked by hand still wins.
- Tray icons on a light taskbar (issue #377): the battery and device pictures were white, so they nearly vanished. With Windows' mode set to Light, they're now drawn in dark ink. Battery Hub follows the taskbar's own setting, which can differ from the apps' one.
- Razer mice on their dongles (issues #340, #359, #361): when no reading came back, the card showed "could not send feature report", the error of a part of the dongle that never takes the battery question, and hid what the mouse's own part answered. The most telling error is shown now, the mouse's part is asked first, and an answer that says "not handled yet" is waited out (as OpenRazer does) instead of counting as a refusal.
- HyperX Cloud II Wireless on its newer HP dongle (03f0:018b, issue #87): it was never read, because its battery channel isn't where the older dongle has it. It now gets its own entry with the shorter messages this dongle uses (HyperHeadset reads it the same way). Not confirmed on hardware yet.
- AJAZZ AK820 Pro on its 2.4 GHz dongle (0c45:fdfd; issues #314, #334, #358): 2.0.11 showed 100 % while the keyboard's own screen showed 3 or 4 of its 5 bars. The answer it was read from is not the battery after all, so that reading is gone: the card says again that the keyboard gives no battery level over its dongle.
- Wobkey Rainy75 and other keyboards on the Telink 2.4G dongle (320f:5088; issues #65, #363): the card said "mouse is not answering". It now says keyboard. The keyboard only answers for a moment after a key press (an owner checked this on real hardware), so it is asked once per read instead of twice, sending fewer messages to a dongle that also carries the typing. Once it has answered, its card keeps the last level while it sleeps.
- Logitech G keyboards (seen on the G913 TKL) got the mouse icon when no icon was picked by hand. The name is now checked for "keyboard" first, and a device on a LIGHTSPEED receiver takes its type (keyboard or mouse) from the receiver when it is added. A card added with an earlier version keeps its icon until it is added again. Thanks @rurute (PR #338), tested on a real G913 TKL and G502 X.
- NACODEX mice (AJAZZ NJ07 and others on a8a5/a8a4 receivers, issues #299, #225): the card said "Cannot write to hid device", also after 2.0.10. These receivers number their messages, and Battery Hub's battery request had none, so Windows refused it. It is now also sent the way NACODEX's own web driver sends it. Not confirmed on hardware yet.
- Redragon M602-KS on its receiver (258a:002f, issue #271): it shares the receiver id with the M690 PRO and was asked the M690 PRO's way, with a link question the M602-KS's own software never asks. It is now asked only the battery question, as Redragon's M602-KS software asks it, and "on the cable" counts as charging (also for the M690 PRO). Not confirmed on hardware yet.
- Zebronics mouse receiver (3554:fc0a): the one capture its reading comes from only ever saw 100 %, and a similar reading on other receivers turned out to stay at 100 %. It is now on the "not confirmed yet" list, so after a day its card asks whether the level is right.
- The Set up and Recalibrate items in a device card's menu did nothing when clicked; they now open the scan (issue #271). Thanks @n3rtix (PR #354), tested on a real NuPhy WH80 receiver.
- Logitech mice on a one-device LIGHTSPEED receiver (046d:c539 and c53f, issue #243, G903): the mouse on its cable and the receiver showed as two cards. The receiver now asks the mouse which unit it is, the same way the cable does, so both join into one card (as the per-device cards of the c547 receiver already did). The two join once the mouse has answered on each, the receiver while the mouse is wireless. Not confirmed on hardware yet.

## [2.0.11] - 2026-12-02

### Added
- ASUS ROG Delta II on its 2.4 GHz receiver (0b05:1afa, issue #325): level and charging, read as G-Helper reads it (two other projects measured the same on a Delta II). With the same read, not confirmed yet: the Delta II KJP, ROG Pelta and ROG Cetra SpeedNova.
- Razer Kraken V3 Pro on its HyperSpeed dongle (1532:052c, issue #315): level (in 10 % steps, as the headset reports it) and charging. The dongle has no battery over HID: it is read through the dongle's own serial port, as Razer Synapse reads it (from captures of Synapse; an owner confirmed it in another project). While Razer Synapse is open the headset isn't read, because only one program can use that port and Synapse would lose the headset. Not confirmed on hardware here yet.
- Razer Barracuda X (2021) on its 2.4 GHz dongle (1532:0536, issue #326): read like the BlackShark V2 Pro (2020) and Nari, whose dongle it matches (the same collections, and the same headset link messages in its owner's scan). Not confirmed on hardware yet.
- EPOS BTD 800 Bluetooth dongle (1395:0382, issue #324): the headset's level, asked the way EPOS Gaming Suite asks (its protocol, decoded by another project). The owner's scan caught the dongle's battery answer to EPOS's own app (100 %), so the answer is read exactly as it came; our own request is not confirmed yet.
- AJAZZ AF82 on its 2.4G dongle (05ac:024f, issue #81): level and charging, asked as AJAZZ's own web driver for the AF82 asks. That driver picks the message number from the dongle's description, which Battery Hub's scans don't record, so the numbers are tried in turn until Windows takes one. Not confirmed on hardware yet.
- AULA MINI60 HE on its cable (0c45:8032, issue #316): level and charging, with the same device-info request as AULA's other SONiX keyboards (another project confirmed it on hardware on a keyboard with the same layout). A model without a battery shows nothing. Not confirmed on hardware yet.
- VGN V98Pro V4 keyboards on their 2.4 GHz dongles (391d:2a03, 2a04, 2a0a; issue #331): level and charging, with the battery command of VGN's own driver (decoded by another project) on the collection where the owner's scan showed that driver's messages. Not confirmed on hardware yet.
- Razer Barracuda X Chroma on its dongle (1532:0574, issue #124): level from class 0x21, as the BlackShark V2 HyperSpeed and Kraken V4, and charging from class 0x2a (on the cable or not). Thanks @jcondori (PR #323), tested on a real dongle.

### Changed
- Double-clicking a tray icon opens Battery Hub's window (a single click still opens the small panel).
- Razer headsets (Barracuda, BlackShark, Kraken, Nari) get the headset icon; their names don't say "headset".
- VXE, ATK and other mice on Compx receivers: a mouse that naps (its receiver stops seeing it about 10 seconds after the last move) no longer turns into "Asleep or off" after two minutes or disappears from the tray. As VXE's own app (V HUB) shows it, it keeps its card and tray icon with its last level until it answers again.
- The tray follows the cards: its icons (and the list in single-icon mode, and the panel that opens from the tray) are in the same order as the cards, most urgent first or your own order. A device that isn't connected no longer shows a gray icon: it is hidden until it comes back. With nothing connected, one Battery Hub icon stays so the app can always be opened.

### Fixed
- AJAZZ AK820 Pro on its 2.4 GHz dongle (0c45:fdfd; issues #314, #333, #334): the card said the keyboard wasn't answering. The dongle does answer, but its percentage is always 0, also to AJAZZ's own app (USB captures by two owners in another project). The keyboard's battery bars (1 to 4, as on its own screen) are now read from the dongle's other answer and shown in four steps (25, 50, 75 and 100 %). Seen only at full battery so far: not confirmed yet.
- MCHOSE V9 Turbo+ headset: when it stops answering (switched off, or resting in its charging base, where it doesn't talk to the PC at all), the card now says it is off after two unanswered questions a few seconds apart. Before, after the app started it kept showing the last level as if it were current. Checked on a real V9 Turbo+ in its base. While it sits in the base nothing on the PC says it is charging (MCHOSE's own app reads the battery only from the headset too), so the card shows its last level and "Turned off".
- MCHOSE V9 Turbo+ headset: "Charging" now comes from the headset itself. MCHOSE's own app (M HUB) reads a charging state in the same frame as the level, which Battery Hub ignored, so it guessed charging from the level rising. The headset is now also asked for its battery the way M HUB asks, so the card fills in right away instead of at the next change. Checked on a real V9 Turbo+ (30 %, on battery, answered within a second).
- MCHOSE G75 V2, G87 V2, K87S and K99 V3 on the 2.4G receiver 3837:3033 (issue #50): the level is now read from the block MCHOSE's M HUB reads it from (command 5). The block asked before (command 4) holds no battery. Not confirmed on hardware yet.
- Razer Barracuda X (2022) on its 2.4 GHz dongle (issues #120, #221): the level is now the headset's own percentage and "Charging" its own cable flag, as two projects read it on real headsets. Before, both were worked out from the voltage. The voltage is still used if the headset doesn't answer. Not confirmed on hardware here yet.
- NuPhy WH80 and its dongle (issues #300, #291): the battery is read for the keyboard's current mode, as NuPhy's own app (NuPhy IO) reads it. Before, only the first mode's battery byte was read.
- Checked again against the makers' own software: SteelSeries Arctis Nova Pro Wireless (issue #313) is asked only on the collection that takes the request, and only its answer is read; Keychron Ultra-Link 8K also takes the level the receiver sends on its own (issue #164); the Keychron Nape Pro shows charging only when the trackball says so; AULA and EWEADN keyboards on the 0c45:fefe receiver are asked the way AULA's own web hub asks when the older request gets no answer.
- Read from the makers' own Windows software (downloaded only to read how it checks the battery, never run, then deleted):
  - HECATE G5 Max (issue #310): read as HECATE's own app reads it. "Headset not on the air" now shows as off instead of an old level, and "full" no longer shows as charging. Each collection is chosen the way the app chooses it. A receiver that stays silent after being plugged in gets the app's wake-up once (at most every 5 minutes). Added from the app, not yet confirmed: the dock edition's headset on its cable (35bb:a229) and the G5 MAX v2 (35bb:a23f, a23e).
  - GameSir Nova 2 Lite (issue #284): the answer was only taken when the receiver's address started with 01, which depends on the receiver; it is now taken as GameSir Connect takes it.
  - 8BitDo: the Ultimate 2C (issue #309) is no longer read. 8BitDo's own software never reads its battery, and 8BitDo's code in SDL gives it none. The Ultimate 2 on its 2.4G dongle is asked only once it says it is an Ultimate 2 on its dongle, as 8BitDo's software checks first.
  - HATOR HELLYBERRY HK75WL (issue #274): charging follows HATOR's own rule, a keyboard the receiver can't reach shows as off, and the receiver's answer is recognised for every keyboard. (HATOR's app itself doesn't show this keyboard's battery.)
  - Redragon M901P-KS (issue #92): Battery Hub reads it as Redragon's own software does. On its cable (25a7:fa08) the level is now scaled like on its receiver (0-10, shown x10).
  - MCHOSE A5 2.4G (issue #115): MCHOSE's own driver reads this receiver exactly as Battery Hub does; its answer now counts even when the status byte differs from other mice of this kind.
  - AULA F108 Pro (issue #81): matches AULA's own driver; a level above 100 shows as 100.
- The device lists now say "not confirmed yet" for the ASTRO A30, JBL Quantum 360X, HECATE G5 Max dock edition and G5 MAX v2, NuPhy dongles, GameSir Nova, Redragon M901P-KS and HATOR HELLYBERRY HK75WL. A second check against the makers' own software and other projects couldn't confirm how these are read on a real device. The 8BitDo Ultimate 2C is no longer listed: it doesn't report its battery.
- ATK NearLink mice and dongles (X1 NearLink, A9 Ultimate NearLink, F1 NearLink and the 8K NearLink dongles; issue #129): each is now asked with the report number ATK's own hub uses for it (read from its code): 4 for the mice and the 1179 dongle, 5 for the 108c dongle, on the collection the hub opens. Before, all were asked with 5. If Windows refuses one, the other is tried. Not confirmed on hardware yet.
- ATK and VXE mice, checked again against ATK's own hub: a mouse on a BitMouse receiver that answers "busy" is no longer read as a level; a Compx mouse counts as charging only when it says so (as V HUB reads it); an ATK Holtek receiver whose mouse isn't linked shows it as off; a Hechi mouse reporting above 100 % shows 100 %.
- AJAZZ AK820 MAX and other keyboards on the SONiX receiver 0c45:fefc (issue #287): now asked exactly as AJAZZ's own driver asks (its online driver at ajazz.driveall.cn), which also gives the charging state. Before, one byte of the request came from another project and differed from AJAZZ's. Not confirmed on hardware yet.
- A device charging on its cable now shows as charging on its own card. On the cable many devices show up under a second identity with another name, while their receiver says they are off or keeps repeating an old level (the VXE R1 PRO read 55 % charging on its cable while its dongle kept saying 40 %; the MCHOSE V9 Turbo+ headset shows up as "MCHOSE V9 Turbo+ HEADSET" and its dongle says it is off). The card now reads the cable first, or shows its last level as charging when the cable can't be read, and Add device no longer lists that second identity. Tested on a VXE R1 PRO (reads the cable, charging, within seconds). For the MCHOSE V9 Turbo+ headset the cable is seen, but the card has not been watched on hardware yet. **Not confirmed yet** for the others it is set up for: the table's cable entries (Corsair, SteelSeries, ASUS, HECATE, Darmoshark), Razer, Glorious, CHERRY MX 3.0S, ATK N9 and the IO Nova SE; and for ATK, VGN, Rapoo and the other one-maker drivers, where a second id of the same maker that says it is charging is taken for the card. Only when it is the one card of its kind, so two devices are never mixed up. Windows now tells the app the moment a device is plugged in or pulled out, so this shows within a couple of seconds instead of at the next USB scan (up to 5 minutes).
- Devices that don't report charging (like the MCHOSE V9 Turbo+ headset) showed "Charging" when they weren't: after being turned back on (a battery reads a bit higher after resting), and for as long as the level didn't change, even across restarts. Charging is now only shown after the level climbs at least two points with no drop, and the guess is cleared when the device turns off or on or the app starts.
- "Last charged" no longer counts a small rise (a battery reading a bit higher after resting) as a charge on devices that don't report charging.
- Sony PULSE 3D, Gold and Platinum could stay on "Charging" after the charger came off if the dongle's report was missed while its connection reopened, which also held back low-battery alerts.

## [2.0.10] - 2026-11-30

### Added
- A Logitech device plugged in by cable and also paired to its receiver now shows as one card instead of two (issue #243; thanks @rurute, PR #283).
- CHERRY XTRFY K63W Pro and other CHERRY EVision wireless keyboards (046a:0144; thanks @Tsuki-07, PR #255). They were found before but never read.
- Per-device tray icons show the device's picture (the icon chosen for it in the app) with its battery level under it, so several icons can be told apart (issues #213, #236). Changing a device's icon switches its tray icon at once. Settings → System tray → Show device type turns it off.
- HATOR Quasar 3 PRO Wireless (379a:3328, issue #261) and Pulsar 3 PRO Wireless (379a:3904, issue #312).
- Compx 2.4G receiver 25a7:fa70 (issue #151), asked the Redragon way by a plain write.
- HATOR HELLYBERRY HK75WL keyboard dongle (379a:a006, issue #274).
- Razer Barracuda X (2022) on its 2.4 GHz dongle, both versions (1532:0550 and 0552; issues #120, #221). The dongle only passes the headset's voltage, so the level is worked out from it, and charging from how the voltage moves.
- JBL Quantum 350 Wireless (0ecb:206b, issue #280) and, to be confirmed, Quantum 360X Wireless (0ecb:20a5, issue #281).
- Logitech G735 (046d:0ad8, issue #290) and, to be confirmed, ASTRO A30 (9886:0062, issue #279), whose dongle sends the same frames.
- Sony PULSE 3D (054c:0d5e, issue #295) and the Sony Gold and Platinum wireless headsets: their dongle only reports when something changes, so Battery Hub keeps listening and remembers the last level.
- ATK N9 PRO and N9 Ultra headsets (373b:11cb, issue #289), read through the serial port their dongle also creates. Close ATK HUB while Battery Hub reads it.
- AJAZZ AK820 MAX and AULA F87 Pro V2C on the SONiX receiver 0c45:fefc (issue #287).
- NuPhy WH80 (cable and dongle) and the U1 dongle of the Node series (issues #300, #291), asked the way NuPhy's own app does; the dongles are not confirmed yet.
- AJAZZ AJ200 / AJ200P mice on their 363c receivers (issue #293).
- GameSir Nova Lite, Nova 2 and Nova 2 Lite (3537:1098, issue #284).
- Keychron Nape Pro trackball on its Link-KM receiver, also tried on the 3434:d027 receiver (issue #292).
- Attack Shark X1, X3 Max, X6, R1, V6, IO Nova SE, ARDOR GAMING Fury V2, Delux M900 Pro and Inphic IN10 on Xenta receivers.
- The R1 mouse's own receiver 1d57:fa61 (issue #304).
- MCHOSE K87 V3 and G87 V3 keyboards on their 2.4G receiver (3837:1015, issue #305).
- AJAZZ AK820 Pro on its 2.4G dongle (0c45:fdfd, issue #307).
- 8BitDo Ultimate 2C Wireless and Ultimate 2 on their 2.4G dongle (2dc8:310a, 310b; issue #309).
- HECATE G5 Max headset on its receiver, dock base and cable (35bb:a00b, a228, a211; issue #310); the dock base is not confirmed yet.

### Fixed
- SteelSeries Arctis Nova Pro Wireless (issue #313): "Cannot write to hid device". The request is now sent at the size Windows expects, on the base station's command collection.
- "Device reader didn't start" in the check report right after a scan (issue #304): calls still waiting on the reader when it was restarted after the scan hung until they timed out. They are now asked again at once.
- Attack Shark R5 Ultra (issue #265): also asked on its other vendor collection when both 0xFFFF ones refuse.
- Astro A50 Gen 4 (issue #266): no more random drops to 2 %.
- Attack Shark and other mice on the 1d57:fa60 receiver (issues #284, #260): only two mouse models were recognised, and "could not read data from device" while the vendor's app was open. Every model is read now, and the receiver is opened read-only when the vendor's app holds it. A lone 100 % sent as the mouse reconnects is no longer taken.
- Rapoo VT3 MAX (issue #285): "mouse is not answering", because it reports only every 6-10 seconds when idle; it is listened to long enough now.
- NACODEX receivers (a8a4/a8a5:2167, issues #296, #298, #299): "Cannot write" when asking the mouse; the request is now sent in the shorter form these receivers take.
- VSG Aquila Fly (issue #224): on its cable it read 0-10 again (6% instead of 60%), which raised a false low-battery alert and kept it "Charging" at full. The wired read now uses the receiver's scale.

## [2.0.9] - 2026-11-27

### Added

- From the makers' own web apps (read from their code, not yet confirmed on hardware): VGN's YJX, "ldMs", "king" and
  Keychron-platform mice and its keyboard dongles; more MCHOSE mice, including the newer "0x4D" ones; ATK A9 PRO MAX and
  Duckbill ELITE, more ATK NearLink devices; Rongyuan receivers under MonsGeek, MSI, Trust and VGN ids. Pulsar's
  Fusion2 mice (Xlite V4, X3, Feinmann) are from pulsar-mouse-linux, tested on the mice.
- Mice, each from a source that checked it on hardware: Pulsar 8K Dongle Gen.2 and CrazyLight, G-Wolves 8K receiver,
  Endgame Gear XM2we, iRocks M31R and Zebronics on the VXE frame; WLmouse and Attack Shark R5 Ultra; SteelSeries Aerox 3
  Wireless Gen 2, Rival 650 and Rival Pro; ASUS ROG/TUF mice from G-Helper's list; HyperX Pulsefire Haste 2 and Dart;
  MSI VERSA PRO; NZXT Lift Elite; Cooler Master MM712/MM731; VAXEE; Ninjutso Sora V3; CROCIRIS X7; DARKRIM SHADOW;
  Delux M800 Pro; Redragon M690 PRO; Darmoshark N5; Rapoo VT9 Pro V2 and the VT7 cable.
- Keyboards: ASUS ROG Azoth, Azoth X/Extreme, Falchion, Falchion RX LP, Strix Scope II 96 and Scope RX TKL Wireless
  (G-Helper); MCHOSE K87 and G98 Pro; Lofree Flow Lite84; GANSS GS3075T; Alienware Pro Wireless; Red Square Alumix
  TKL; CHERRY MX 3.0S Wireless; SteelSeries Apex Pro TKL Wireless and Apex Pro Mini Wireless; Razer BlackWidow V4
  Low Profile TKL HyperSpeed. Most were checked on hardware by HaloBattery or G-Helper; the Apex Pro's level scale is
  not yet confirmed.
- Razer Basilisk V4 Pro, Basilisk V4 HyperSpeed, Naga V3 Pro and Orochi V2 (2026), from OpenRazer (open PRs, each
  tested by its author).
- Headsets, from HeadsetControl, HaloBattery, HyperHeadset and OpenLinkHub, each checked on hardware by its source: Sony
  INZONE H5 and H9 II; Razer BlackShark V2 HyperSpeed, Kraken V4 and V4 Pro (cable), BlackShark V3 X HyperSpeed,
  BlackShark V2 Pro (2020) and Nari; SteelSeries Arctis Nova Pro Omni, Nova Elite and GameBuds; HyperX Cloud Alpha 2
  Wireless, Cloud Core Wireless and more Cloud ids; Corsair HS80 RGB and Virtuoso XT on their cable, SABRE v3 PRO
  (issue #249); Logitech G325 and G PRO X 2; Jabra Link 380/390, Evolve3 75 and Evolve2 65 Flex; Poly BT600; JBL
  Quantum 810/910; Lenovo Wireless VoIP; ASUS ROG Strix Go 2.4 and TUF Gaming H3; Audeze Maxwell Xbox and ANC dongles;
  Skullcandy PLYR and Crusher PLYR 720; FIFINE HT6.
- Corsair: more Slipstream dongles (Dark Core RGB Pro and Pro SE, Ironclaw, Harpoon, Katar Pro), the K65 PLUS dongle, and
  wireless mice and keyboards on their cable, in OpenLinkHub's framing (HaloBattery checked it on hardware).
- AULA F108 Pro on its dongle, which uses Apple's vendor id (issue #81).
- Controllers, as SDL and Linux read them: Flydigi Vader 4/5 Pro and Apex 4/5/6 (issues #25, #125), 8BitDo Ultimate 2
  and Ultimate 3, both Steam Controllers, the NVIDIA SHIELD controller, Amazon Luna over Bluetooth and SInput pads.
- Reports without a GitHub account: a device report, an "it works" or a support request can be sent from the app, and
  the replies show up in Settings → Help → Your reports, where they can be answered, with a notification for each
  new one. It goes through a small relay (relay/), and stays hidden until the relay is set up.

### Fixed

- Mice on the 3554:fa09 Compx receiver that never answer the keyboard session are now read as mice (issues #244,
  #190, #82, #116), and once a receiver is known to carry a mouse it is read as one straight away, without the slow
  keyboard session first.
- Second review of the new devices against their sources: the ATK Duckbill ELITE (Waizowl) is asked with a feature
  report, as ATK's hub does; the Corsair NIGHTSWORD v2 on its cable speaks the SABRE v3 PRO's newer protocol, and the
  VANGUARD 96 and 99 AIR wait for a capture; a Corsair answer must come from the device that was asked, on 0xFF42/0x0001
  only; short feature reports are read with a full-size buffer; impossible millivolt values are skipped instead of
  showing a false low level; the Arctis GameBuds count only buds out of the case; a Pulsar Fusion2 dongle with no mouse
  shows as off; WLmouse's other "ready" answer is accepted; the Rival 650 on its cable and an INZONE headset that
  refuses the request are no longer shown as off.
- Faster and lighter: the app keeps its saved data in memory instead of re-reading and re-writing the whole file
  many times a check; devices that answered last time are read first, so a silent one no longer holds the others up;
  Refresh reads devices while the Windows and Bluetooth scan runs; reads of one device never overlap; a device handle
  is never closed while a read on it may still be running; the tray in list mode is redrawn only when something
  changed; and the Bluetooth LE reader never runs twice at once and, on its timer, asks only the devices you added.
- Razer BlackWidow V3 Pro on its cable: asked with the transaction id OpenRazer uses for it (0x3f, not 0xff).
- MCHOSE V9 PRO: read while charging or full, and "asleep"; only a headset on battery was read (issues #43, #250).
- Corsair Slipstream receiver (issue #46): asked in OpenLinkHub's framing, which its replies fit, with the old framing
  kept as a fallback.
- VSG Aquila Fly and Redragon M913 receivers (25a7:fa3f, fa07) showed a tenth of the level (6% for 60%), and a full
  mouse on its cable stayed "Charging", so the fully charged alert never came (issue #224).

## [2.0.8] - 2026-11-26

### Added

- Bluetooth LE mice and keyboards whose battery Windows doesn't show are read from their standard Battery Service,
  every 5 minutes (issues #237, #240, #218). Read-only, and only for paired devices.
- Darmoshark M3 and other Darmoshark mice (issue #162), AULA and EWEADN keyboards on their SONiX 2.4G receiver
  (issues #109, #160), and Telink mice and Wobkey keyboards on the Akko platform (issues #11, #65, #134, #193).
- ASUS ROG Gladius III AimPoint and the ROG OMNI receiver (issues #118, #86), MSI VERSA 300 Elite (issue #154), Bloody
  R73 Pro and other Bloody wireless mice (issue #172), Waizowl OGM 8K (issue #169), and the Corsair Void Wireless v2
  on its cable (issue #106).
- Rapoo VT7 and VT9 Pro / VT3 MAX mice (issues #51, #197), mice and keyboards on YICHIP receivers such as the AJAZZ AJ159
  APEX (issues #110, #147, #156, #205, #231), and BY Tech mice such as the PIAO 8K (issues #201, #140), from open-source
  drivers for each.
- ASUS ROG Claymore II keyboard, as G-Helper reads it (issue #212), and 2.4G mice on the 1EA7 receiver (issue #48).
- Akko 8K receivers (38ee:0024, 000f) and other mice on the same platform, from Akko's own web driver (issues #226, #9).
- VGN Dragonfly 3 MasterGT and its siblings, and VGN's YJX mice, from VGN's web driver (issue #235).
- More LAMZU mice: TACHI, INCA, Maya, PARO, THORN, Atlantis OG and Mini, under LAMZU's second vendor id 0x37B0.
- MCHOSE V9 Pro 2 headset (3837:6011), with the protocol from MCHOSE's own M HUB (issue #229), and the A7 V2 Pro
  mouse's receiver 3837:100a (issue #234).
- Nintendo Switch Pro Controllers, their clones and Joy-Cons over Bluetooth, in five steps (issue #232).
- ELECOM BlueLED Mouse over Bluetooth (056e:00e5). It doesn't give Windows its battery and never sends it on its own,
  so a scan found nothing; it now gets its HID Battery Strength report by asking for it (pull request #239 by @rurute).
- Several devices on one Logitech Lightspeed receiver (046d:c547) each get their own card; before, only the first one
  that answered was read (pull request #230 by @rurute, issue #210).

### Fixed

- MCHOSE X9: a reading while it charges or is full, and "asleep" when it sleeps; only a headset on battery was read.
- Redragon M901P-KS, M913 and VSG Aquila Fly receivers (25a7:fa07, fa3f) that still failed in 2.0.7: they take the
  request on one collection and answer on another (0xFF01, report 9), sometimes as a 0-10 level (issues #92, #224).
- The check said "Couldn't reach GitHub to compare" when GitHub's hourly limit for anonymous requests was used up
  on the network. It now reads the latest version from the releases page instead.

## [2.0.7] - 2026-11-25

A hotfix for 2.0.6.

### Added

- A supported device can also be set up with a scan, from its card's menu. Its Add device row only offers Add,
  so when its reading failed there was no way to send the scan that fixes it (issue #92).
- An "old reading" alert, off by default: when a device hasn't had a real reading for a number of days, Battery Hub
  says so, for devices that can only be read now and then (pull request #219 by @maxeinstein-dev).

### Fixed

- Russian: about 30 texts that were still in English (the check, device reports, some settings), and
  correct plural forms (pull request #215 by @Dfavorit55).
- Compx receivers that still failed in 2.0.6 (Redragon M901P-KS, issue #92): the other vendor channels are
  tried too, a feature-report answer is waited for a little longer, and the error says what each channel answered.
- HyperX Cloud Stinger 2 Wireless wasn't recognised (issue #206): it was looked for on the Cloud II's interface,
  and is now its own entry, under its own name, with its 20-byte requests.
- Translations: a new text without a Russian translation shows in English, as in the other languages, instead of
  failing the checks (issue #217, pull request #220 by @maxeinstein-dev).

## [2.0.6] - 2026-11-25

### Added

- Mice on the Keychron / SKN Ultra-Link 8K receiver (issue #164), using the request that
  keychron-battery-dkms and HaloBattery checked on a Keychron M6 8K.
- HyperX Cloud Flight S (issue #180): the headset is asked for its level the way NGENUITY does, so it no longer shows 0%.
- The Logitech PRO X3 SUPERSTRIKE and other mice on the newest Lightspeed receiver, 046d:c54f (issue #113): its HID++ channel has a new name, so it was skipped.
- Razer BlackShark V3 and V3 Pro, on the cable and the dongle (issue #21), from openrazer, secbird
  and Joule, which checked it on both headsets.
- The ATK 8K Nano Dongle and ATK 1K/8K dongles on the Holtek platform (issue #168), read the way
  ATK's own web driver reads them.
- MCHOSE G3 A mouse over 2.4 GHz (pull request #198 by @whyolo1, tested on the mouse).
- SONY INZONE Buds on their USB dongle, with Left, Right and Case levels in the detail view
  (pull request #199 by @rurute, tested on the buds).
- Russian (pull request #153 by @Dfavorit55). It follows a Russian Windows, or can be picked in Settings.
- Brazilian Portuguese (pull request #183 by @maxeinstein-dev), also used on a Portuguese Windows.
- A Cancel button while a device scan runs (pull request #187 by @maxeinstein-dev).
- A switched-off device in the tray popup shows its last reading and how long ago it was
  (pull request #185 by @maxeinstein-dev).

### Fixed

- The check no longer counts the app being closed from outside (Task Manager, Windows shutting down)
  as an error (pull request #184 by @maxeinstein-dev).
- Redragon M901P-KS and AJAZZ AJ199 mice on Compx receivers 25a7:fa07 and 25a7:fa7c: the receiver
  answers only through feature reports, so the read failed with "could not read data from device" (#92, #196).
- Attack Shark X11 and other Beken receivers that send `03 55 40` instead of `03 e5 40`
  (issue #175, pull request #176 by @maxeinstein-dev), and the X11 receiver 1d57:fa55 (issue #88).
- Classic Bluetooth headsets whose battery Windows keeps on the Hands-Free service now show up
  (pull request #177 by @maxeinstein-dev).
- The Rescan button in Add device now spins while it looks for devices.
- "Open at startup" when the app runs from source (pull request #178 by @maxeinstein-dev).

## [2.0.5] - 2026-11-24

### Added

- Corsair Void Wireless v2, HS80 MAX, Virtuoso MAX, Virtuoso SE and Virtuoso XT headsets
  (issues #97, #99, #100), using the protocol HeadsetControl documents.
- MCHOSE V9 PRO (issue #43), Astro A50 Gen 4 (issue #35) and Astro A50 Gen 5 (issue #53) headsets,
  also from HeadsetControl.
- MCHOSE mice: A7 V2 Ultra, A5 Ultra, K7 Ultra and A7 Ultra (issues #54, #68, #77, #80, #130, #142,
  #161), and MCHOSE G75 V2, G87 V2, K87S and K99 V3 keyboards on their 2.4G receiver (issue #50).
  Both protocols are read from MCHOSE's own web driver.
- Glorious Model O, O-, D and D- Wireless (issue #45), LAMZU Maya X and other LAMZU mice (issue #146),
  and the MCHOSE A5 2.4G (issue #115), which share one receiver chip. The protocol comes from mxw
  and LAMZU's own web driver.
- The Beken/Xenta 2.4G receiver 1d57:fa60 used by Attack Shark and other mice (issues #20, #73), from
  Attack Shark Battery KDE.
- ATK mice on BitMouse receivers, NearLink and 2.4G (issues #60, #79, #93, #122), and the ATK X1
  NearLink (issue #129), read from ATK's own web driver.
- HyperX Cloud III Wireless, Cloud III S Wireless, Cloud II Core Wireless and Cloud Stinger 2 Wireless
  (issues #33, #117, #145), from auto94's HyperX-Cloud-2-Battery-Monitor.
- Mice on YJX-chip receivers (issues #85, #112, #157), read the way MCHOSE's web driver reads its
  G-series mice on the same platform.
- Corsair Slipstream receiver (issue #46), for the mouse or keyboard paired with it.
- Mice on the same Compx receiver chip as VXE: ATK, MADLIONS and other Compx receivers (issues #6,
  #61, #82, #92, #98, #111, #114, #121, #126, #135, #136). Linux reads one of them (373b:1085) the
  same way.
- "It works! Let the developer know": a device you set up with the scan that reads fine asks
  whether the level is right. A yes opens a filled-in GitHub form, which puts the device on the
  Works with list and helps build it in for everyone.

### Fixed

- Logitech G535 (issue #143): "Cannot write to hid device". It is now asked on its HID++ collection
  first, which Windows lets the app write to.

### Changed

- The scan now also listens on standard collections that carry no movement or keys. Some receivers
  broadcast their battery there, and the scan used to miss it.
- Device reports now include the bytes the scan caught, which is what a battery gets decoded from.
  Before, most only said how many messages came in. A keyboard's typing stays out, and anything
  that looks like an address or serial is masked.

## [2.0.4] - 2026-11-22

### Added

- Razer Viper V4 Pro (issue #56).
- Send device report now checks first: it asks you to update if you are on an old version, sends
  you to the existing report if someone already reported the same device, and does not send the
  same device twice from one PC. It also asks for the real battery level, and gives tips when the
  scan caught nothing.

### Fixed
- HyperX Cloud Alpha Wireless showed 0% most of the time, with the odd jump to its real level. Its
  dongle answers 0 when the headset is off (and while it charges); that now shows as off instead
  of a dead battery.
- The device scan could end with "capture timed out" on devices that are slow to refuse requests,
  and with "enumerate timed out" on PCs where listing USB devices takes a while. The scan now
  stops its checks on time, and listing devices gets more time.

## [2.0.3] - 2026-11-19

### Added
- When an update has downloaded, the Devices page shows it at the top with a Restart and install
  button, so it isn't only in Settings.

### Fixed
- Since 2.0.2, Settings > Help > device report said "This install is missing its file list" and
  blamed the PC. The file list was left out of 2.0.2 by mistake; it is back.
- If the device scan in Add device > Set up stops partway with "hid worker exited", it now shows
  what it found before stopping instead of nothing. Starting a second scan right after the first
  also no longer catches the first one still shutting down.
- A battery hovering around the alert level (20%, 21%, 20%…) no longer sends a Low battery alert
  each time it dips. It alerts again once it has charged or climbed 5 points above the level.
- The tray tooltip could show an old percentage until the level crossed the next 5% step.
- With tray icons turned off, Start minimized started the app with no window and nothing to open
  it from. It now opens the window.
- A routine update check after an update had downloaded could hide its Restart and install button
  when the PC was offline.
- Switching the tray style in Settings brought tray icons back even when they were turned off.

### Changed
- The release file that auto-update and winget use is now called Battery-Hub-Update-x.y.z.exe
  instead of Battery-Hub-Setup-x.y.z.exe, so it's clear that Battery-Hub-Installer-x.y.z.exe is
  the one to download.
- The project moved to github.com/battery-hub/battery-hub. Updates and device reports now use the
  new address directly (the old one still forwards).

## [2.0.2] - 2026-11-15

### Added
- Battery Hub in Spanish, Chinese and Hebrew (right to left), as well as English. It follows the
  Windows display language, or choose one in Settings > Appearance > Language. The tray and
  notifications follow it too.
- Keyboards on Compx's shared 2.4G receiver (3554:fa09): AULA F87 Pro and F99 Pro, Lingbao K98
  and MCHOSE G75. A card added before this release starts reading by itself. Built from two projects
  that read these keyboards on real hardware; not tested here.

### Fixed
- While a device was charging and the window was open, even behind other windows, Battery Hub
  used about half of one CPU core redrawing the pulsing ring. The ring now pulses three times and
  then stays a steady green, and CPU use drops to almost nothing.
- Battery Hub only looked for updates when its window opened, so a copy that starts hidden and
  lives in the tray could stay on an old version. It now checks a minute after starting and every
  six hours.
- With Close to tray turned off, closing the window left Battery Hub running with no window.
  Closing now quits.
- Pressing Refresh while a check was already running did nothing. It now waits and then refreshes.
- The log file is kept under 1 MB instead of growing for ever.
- A controller showed a drain rate like "238% a day". Devices that would lose more than a full
  charge in a day now show it per hour ("9.9% an hour"), and a level that wobbles between two steps,
  as a DualSense does, no longer makes the drain look faster than it is.

### Changed
- The installer is 107 MB instead of 122 MB, and the installed app about 75 MB smaller: unused
  languages, a 3D graphics library the app never uses, and copies of the USB library for other
  systems are left out.
- Removed the setting for reading PlayStation controllers over Bluetooth: they are always read now.
- Battery Hub uses about 40% less memory while it sits in the tray (about 290 MB instead of
  500 MB): the window is let go 30 seconds after you close it, and the tray popup a minute after it
  closes. Opening either again still takes about a quarter of a second.
- The helper that reads Bluetooth and Xbox controller batteries from Windows is now a small program
  of its own instead of PowerShell: about 17 MB instead of 125 MB while a Bluetooth device is added.

## [2.0.1] - 2026-11-10

### Fixed
- A wireless device switched off while its receiver stayed plugged in, such as a Logitech G502 X,
  kept showing its last level as if it were still on. It now shows Asleep or off (Turned off for
  headsets), keeps the last level dimmed, and comes back by itself. This works the same for
  VXE and ATK mice (Battery Hub now asks their receiver whether it has the mouse, as Linux does),
  Logitech, Razer, SteelSeries, HyperX, Corsair, MCHOSE and Audeze devices and PlayStation
  controllers. Mice and keyboards nap a few seconds after the last touch, and their receiver then
  says the same as when they are off, so they keep their normal look until they haven't answered
  for 2 minutes. A napping one is checked every 15 seconds, so any use in between is seen.
- A switched-off SteelSeries Aerox or Prime mouse showed 0%, and a DualShock 4 adapter with no
  controller on it showed 5%. Both now read as off.
- A Razer device, or one set up with a scan, kept its last level for minutes after its receiver
  was unplugged, and did not read again after it was plugged back in until Battery Hub restarted.
- Device reports showed a channel with no usage as NaN.
- A Compx receiver that refuses requests on its usual channel is now tried on its other vendor
  channels.
- With Logitech G HUB running, its traffic could be mistaken for a Logitech mouse's or headset's
  answer.

## [2.0.0] - 2026-11-02

A fresh start for Battery Hub. Earlier copies update to it by themselves.

### Added
- Each device can have its own low battery alert level, set in its panel. Devices without one
  keep using the level in Settings.
- While the installer runs, the third light on the character blinks.

### Changed
- Updated Electron from 33 to 45, along with the build tools and updater. The installer is about
  40 MB larger because of this.

## [1.3.2] - 2026-11-02

### Added
- Far wider device support, with no setup needed: any Bluetooth device that reports its
  battery to Windows, Xbox wireless controllers, PlayStation controllers, Logitech HID++ mice
  and keyboards, 81 Razer devices, and headsets and mice from SteelSeries, HyperX, Corsair,
  Logitech, Audeze and MCHOSE.
- Supported devices now appear first in Add device.
- One card per device: a device reachable several ways, such as a controller on its cable and
  over Bluetooth, is matched by its Bluetooth address and reads the best working connection.
  Existing duplicate cards merge by themselves and keep their name and history.
- Setting for reading PlayStation controllers over Bluetooth.
- If a device fails two scans, or three reads in a row, you can send a report on it. The report
  includes the same check as Settings > Help, and if the problem is on your PC you see the fix
  first.
- Settings > Help has a check that tests your install file by file, your version, this PC and
  your devices, says where a problem most likely is, and can open a filled-in support request.

### Fixed
- Running a scan again could save a setup from the older scan.

### Security
- The app window can no longer go to a website or open new windows.
- Updated two libraries with known security issues.

## [1.3.1] - 2026-11-01

### Changed
- All device icons now use one line style, including the icon picker. Icons you already chose
  carry over.
- Clearer, shorter wording in device setup, the tray and update messages.

## [1.3.0] - 2026-11-01

### Added
- New logo and a redesigned window with square device cards and a large level ring.
- New installer window with the character and a progress bar: no setup pages, and the app
  opens when it finishes.
- Charging notification when a device starts charging, on by default.
- Devices can sort most urgent first (the default) or stay in your own order.
- Tray flyout: click the tray icon to see every battery. The single tray icon now has a
  face that follows the battery that most needs attention.
- Device detail panel: click a card for a 24-hour or 7-day battery chart, drain rate, time
  left, last charge and voltage.

### Removed
- Accent colour setting. The app now always uses its teal.

### Fixed
- Time-left estimates were far too short. Flat stretches of history were left out of the
  drain-rate calculation, so each 1% drop was divided by only the last few minutes before
  it. A device that lost 15% in 17 hours showed about 1 hour left instead of about 51.
- Card hover lift never applied, and offline cards were never dimmed: the entry animation
  kept overriding both after it finished.
- Removing or hiding a device during a battery read could bring it back as an empty entry
  or restore its tray icon.
- Restarting monitoring could leave a headset reader process running untracked, after
  which another one was started alongside it.
- Time-left estimates no longer appear for a reading more than a week old.
- Calibrated devices could be read from the wrong collection when several share a usage
  page. New calibrations record the exact collection; existing ones behave as before.
- A calibrated device reporting an all-zero or too-short frame could show 0% or an invalid
  level. Those frames are now ignored.
- A device that rejected its first battery request left a timer writing to a closed handle
  twice a second, for every poll, until the worker restarted.
- Polls no longer run during a calibration scan, where they could swallow the frames being
  scanned for.
- A headset dongle reconnecting, or the app restarting, no longer leaves the card showing
  "not connected" until the battery next changes.
- A device moved to another USB port is found on the next poll instead of up to five
  minutes later.
- Python launchers that exit without running the reader, such as the Windows store alias,
  now fall through to the next launcher instead of failing silently.

### Changed
- Wider device cards with the ring beside the device details.
- HID devices now stay open between polls and reads run strictly one at a time. Closing a
  handle with a read in flight frees memory Windows may still be using, which fits the
  heap-corruption crashes in the background HID process.
- Calibrated devices that broadcast their battery level are picked up from the frames
  received since the last poll, instead of only during an 8-second listening window.
- Calibration scans poll only the reports a device actually supports.
- Tab switches are much smoother: frame gaps fall from about 60 ms to under 17 ms, with
  the worst stall dropping from 129 ms to about 25 ms. Blur filters were removed from
  surfaces that had nothing behind them to blur; they were being rendered in software and
  drew faint wavy lines on the cards.
- Removed the unused background layer and its colour tokens.

## [1.2.0] — 2026-07-25

First stable release, consolidating the 1.0.x and 1.1.x series.

### Added
- Hide devices from the ⋯ menu — polling and tray icons stop, calibration is kept, and
  hidden devices can be restored from a strip below the dashboard.
- `SHA256SUMS.txt` published with every release, and a "Verifying a download" section in
  the README, so unsigned installers can still be checked for integrity.
- Unit tests (`npm test`) covering the drain-rate estimate, history retention and HID
  driver parsing, run in CI on every push and pull request.
- Issue template for unsupported-device requests.
- Windows Package Manager listing: `winget install DORON177.BatteryHub`.
- Contributing, security and changelog documentation.

### Fixed
- Memory leak in the dashboard: a document-level click handler was registered for every
  device card on every refresh and never removed, so listeners accumulated for the life
  of the session and kept discarded cards in memory. Replaced with a single delegated
  handler.

### Changed
- Cursor tracking for the glass highlight now exits earlier, and does no work at all when
  **Reduce animations** is on.
- Removed dead code left over from an earlier gauge implementation.

## [1.1.5] — 2026-07-07

### Fixed
- Laggy scrolling in Settings.

## [1.1.4] — 2026-07-06

### Added
- Liquid-glass interface with a translucent Windows 11 acrylic backdrop, in light and dark.
- Animated view transitions, hover and press feedback, and a **Reduce animations** setting
  that disables all motion.

### Changed
- Opening the card menu now closes the icon picker.

## [1.1.3] — 2026-07-05

### Added
- Change a device's icon by clicking the icon itself.

### Changed
- Time-left estimates now use the whole stored history, so they survive restarts.
- Icon picker limited to computer peripherals.

## [1.1.2] — 2026-07-04

### Added
- Device icon picker.
- App logo as the tray icon in single-list mode.
- Automated release pipeline via GitHub Actions.

### Changed
- Smoother scrolling in Settings.

## [1.1.1] — 2026-07-04

### Fixed
- "Restart & install" button no longer stayed visible when already up to date.

## [1.1.0] — 2026-07-04

### Added
- In-app automatic updates via electron-updater.
- Tray layout setting: one icon per device, or a single icon listing them all.

## [1.0.4] — 2026-07-04

### Fixed
- Calibrated devices that reject HID writes but broadcast their battery frame are now
  read correctly instead of aborting.

## [1.0.3] — 2026-07-04

### Added
- Update checking against GitHub releases.

## [1.0.2] — 2026-07-04

Initial public release: live battery monitoring for wireless HID devices, per-device tray
icons, low-battery notifications, history sparklines and the guided calibration wizard.

[Unreleased]: https://github.com/battery-hub/battery-hub/compare/v2.1.1...HEAD
[2.1.1]: https://github.com/battery-hub/battery-hub/compare/v2.1.0...v2.1.1
[2.1.0]: https://github.com/battery-hub/battery-hub/compare/v2.0.13...v2.1.0
[2.0.13]: https://github.com/battery-hub/battery-hub/compare/v2.0.12...v2.0.13
[2.0.12]: https://github.com/battery-hub/battery-hub/compare/v2.0.11...v2.0.12
[2.0.11]: https://github.com/battery-hub/battery-hub/compare/v2.0.10...v2.0.11
[2.0.10]: https://github.com/battery-hub/battery-hub/compare/v2.0.9...v2.0.10
[2.0.9]: https://github.com/battery-hub/battery-hub/compare/v2.0.8...v2.0.9
[2.0.8]: https://github.com/battery-hub/battery-hub/compare/v2.0.7...v2.0.8
[2.0.7]: https://github.com/battery-hub/battery-hub/compare/v2.0.6...v2.0.7
[2.0.6]: https://github.com/battery-hub/battery-hub/compare/v2.0.5...v2.0.6
[2.0.5]: https://github.com/battery-hub/battery-hub/compare/v2.0.4...v2.0.5
[2.0.4]: https://github.com/battery-hub/battery-hub/compare/v2.0.3...v2.0.4
[2.0.3]: https://github.com/battery-hub/battery-hub/compare/v2.0.2...v2.0.3
[1.3.1]: https://github.com/battery-hub/battery-hub/releases/tag/v1.3.1
[1.3.0]: https://github.com/battery-hub/battery-hub/releases/tag/v1.3.0
[1.2.0]: https://github.com/battery-hub/battery-hub/releases/tag/v1.2.0
[1.1.5]: https://github.com/battery-hub/battery-hub/releases/tag/v1.1.5
[1.1.4]: https://github.com/battery-hub/battery-hub/releases/tag/v1.1.4
[1.1.3]: https://github.com/battery-hub/battery-hub/releases/tag/v1.1.3
[1.1.2]: https://github.com/battery-hub/battery-hub/releases/tag/v1.1.2
[1.1.1]: https://github.com/battery-hub/battery-hub/releases/tag/v1.1.1
[1.1.0]: https://github.com/battery-hub/battery-hub/releases/tag/v1.1.0
[1.0.4]: https://github.com/battery-hub/battery-hub/releases/tag/v1.0.4
[1.0.3]: https://github.com/battery-hub/battery-hub/releases/tag/v1.0.3
[1.0.2]: https://github.com/battery-hub/battery-hub/releases/tag/v1.0.2

<div align="center">

<img src=".github/readme/banner-en.jpg" width="100%" alt="Battery Hub: Battery levels for all your wireless mice, keyboards, headsets and controllers, in one place on Windows." />

<p>
  <a href="README.md"><img src=".github/readme/lang-en-active.svg" height="34" alt="English" /></a>
  <a href="README.es.md"><img src=".github/readme/lang-es.svg" height="34" alt="Español" /></a>
  <a href="README.zh.md"><img src=".github/readme/lang-zh.svg" height="34" alt="简体中文" /></a>
  <a href="README.he.md"><img src=".github/readme/lang-he.svg" height="34" alt="עברית" /></a>
  <a href="README.pt.md"><img src=".github/readme/lang-pt.svg" height="34" alt="Português" /></a>
  <a href="README.ru.md"><img src=".github/readme/lang-ru.svg" height="34" alt="Русский" /></a>
</p>

<p>
  <a href="https://github.com/battery-hub/battery-hub/releases/latest"><img src=".github/readme/download-en.svg" height="44" alt="Download for Windows" /></a>
  <a href="https://apps.microsoft.com/detail/9NNT29WSSV7S?cid=readme"><img src=".github/readme/store.svg" height="44" alt="Microsoft Store" /></a>
  <a href="https://battery-hub.github.io/battery-hub/coffee.html?from=readme"><img src=".github/readme/coffee-en.svg" height="44" alt="Buy me a coffee" /></a>
</p>

<p>
  <a href="https://github.com/battery-hub/battery-hub/releases/latest"><img src="https://img.shields.io/github/v/release/battery-hub/battery-hub?sort=semver" alt="Latest release" /></a>
  <a href="https://github.com/battery-hub/battery-hub/releases"><img src="https://img.shields.io/github/downloads/battery-hub/battery-hub/total" alt="Downloads" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/battery-hub/battery-hub" alt="License" /></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%2F%2011-0078D6" alt="Platform: Windows 10/11" />
</p>

</div>

Battery Hub reads the battery level of your wireless devices straight from their receivers, cables and Bluetooth, shows them on one live dashboard and in the system tray, and warns you before anything runs flat. It's free, open source and runs entirely on your PC.

<p align="center">
  <a href="#features">Features</a> •
  <a href="#installation">Installation</a> •
  <a href="#getting-started">Getting started</a> •
  <a href="#supported-devices">Supported devices</a> •
  <a href="#troubleshooting">Troubleshooting</a> •
  <a href="#privacy">Privacy</a>
</p>

<img src=".github/readme/tour-en.png" width="100%" alt="The tray panel with every device and its level, and a week of battery history with the time left, drain rate and last charge" />

## Features

- **Every device in one place**: mice, keyboards, headsets and controllers, each with a colour-coded charge ring.
- **Tray icons**: a live battery indicator for each device, next to the clock.
- Levels on the taskbar (this fork): each device's icon and percentage next to the tray. Turn it on in Settings > System tray.
- **History and estimates**: 24-hour and 7-day charts, drain rate, time left and when it was last charged.
- **Low-battery alerts**: a Windows notification at the level you choose, for all devices or one at a time.
- **Knows when a device is off**: shows *Asleep or off* instead of an old reading.
- **Setup for unknown devices**: a 30-second scan finds the battery level of devices that aren't recognised automatically.
- **Seven languages**: English, Español, 简体中文, 繁體中文, עברית, Português and Русский.
- **Made for Windows 11**: light and dark themes, a tray flyout, a reduce-motion option and automatic updates.

## Installation

**Microsoft Store**

Get it from the [Microsoft Store](https://apps.microsoft.com/detail/9NNT29WSSV7S?cid=readme). The Store installs it with no SmartScreen warning and keeps it up to date.

**Installer**

Download `Battery-Hub-Installer-x.y.z.exe` from the [latest release](https://github.com/battery-hub/battery-hub/releases/latest) and run it. Battery Hub installs for the current user and needs no administrator rights.

**Windows Package Manager**

```powershell
winget install DORON177.BatteryHub
```

> [!NOTE]
> The installer isn't code-signed, so Windows SmartScreen may show **"Windows protected your PC"**. Select **More info → Run anyway**. Signing certificates cost a yearly fee that this free project can't cover.

> [!WARNING]
> Battery Hub is only published at [github.com/battery-hub/battery-hub](https://github.com/battery-hub/battery-hub), [battery-hub.github.io/battery-hub](https://battery-hub.github.io/battery-hub/), the [Microsoft Store](https://apps.microsoft.com/detail/9NNT29WSSV7S?cid=readme) and winget (`DORON177.BatteryHub`). Other sites using the name, such as battery-hub.net, are not this project. Don't download from them.

<details>
<summary><strong>Verifying a download</strong></summary>
<br>

Each release includes a `SHA256SUMS.txt`. The 2.x releases are built and published by [GitHub Actions](.github/workflows/release.yml) from a tagged commit; 3.0.0 was built on the developer's PC from the source at the `v3.0.0` tag and uploaded from there. In the folder you downloaded the installer to, run:

```powershell
Get-FileHash .\Battery-Hub-Installer-*.exe -Algorithm SHA256
```

and compare the hash with the one in that release's `SHA256SUMS.txt`. You can also search for the same hash on [VirusTotal](https://www.virustotal.com/gui/home/search) to see scan results for that exact file.

</details>

## Getting started

### Add a device

Open **Add device**. Devices Battery Hub recognises are marked **Supported**: just click **Add**. For any other device, click **Set up**:

1. Start the 30-second scan.
2. Turn the device off and on while it scans. Many wireless devices only report their battery when they power up.
3. Pick the value that matches your current battery level.
4. If the device uses a different scale, enter your real level and Battery Hub converts it from then on.

### The dashboard

Each card shows the level with a green, yellow or red ring, whether it's charging, the time left and how old the reading is. Click a card for its full history. From the ⋯ menu you can rename a device, change its icon or hide it, and you can drag cards to reorder them. Hidden devices keep their setup, are no longer polled and can be restored at any time.

### Settings

Language, theme, card density, reduce motion, low-battery level, tray icons, launch at login and refresh interval.

## Supported devices

Battery Hub reads the devices below directly, plus any Bluetooth device that reports its battery to Windows. Most other wireless devices can be added with **Set up**.

<details>
<summary><strong>Show the full list</strong></summary>
<br>

| Family | Devices |
| --- | --- |
| Bluetooth | Any paired device that reports its battery to Windows; AirPods Max while connected, in steps of 10 %; not confirmed yet: Beats headphones (Studio3, Solo3, BeatsX, Powerbeats3) the same way |
| Xbox | Wireless controllers |
| PlayStation | DualSense, DualSense Edge, DualShock 4 (USB and Bluetooth) |
| Sony | INZONE Buds (USB dongle), INZONE H5, INZONE H9 II, INZONE H9 (first version, over its dongle's serial port, while INZONE Hub is closed; not confirmed yet: the H7); PULSE 3D, Gold and Platinum wireless headsets; also not confirmed yet: INZONE Mouse-A, PULSE Explore earbuds |
| Nintendo | Switch Pro Controller and clones, Joy-Con (Bluetooth); not confirmed yet: Switch pads of HORI and PDP, the Super Nintendo, Nintendo 64 and Mega Drive controllers |
| Flydigi | Vader 4 Pro, Vader 5 Pro, Apex 4, 5 and 6; not confirmed yet: Controller Charging Dock 2 Pro (37d7:6001, the docked controller's level in steps of 20 %); also not confirmed yet: Direwolf 4 |
| 8BitDo | Ultimate 2 Wireless and Bluetooth, Ultimate 3 (D-input mode). Not the Ultimate 2C: it doesn't report its battery (8BitDo's own software doesn't show it either); not confirmed yet: Ultimate 3C+, Pro 3, Ultimate 3-mode, Retro 87 keyboard |
| Valve | Steam Controller (2015, on its receiver) and Steam Controller (2026) |
| Other controllers | NVIDIA SHIELD controller, Amazon Luna (Bluetooth), SInput pads such as the ProGCC |
| Logitech | Mice and keyboards using HID++ 2.0 (Bolt, Unifying, Lightspeed, including the newest receiver of the PRO X3 SUPERSTRIKE); G PRO, G PRO X 2, G325, G533, G535, G633, G733, G735, G933, G935, G522 LIGHTSPEED (046d:0b18) headsets; not confirmed yet: G321 LIGHTSPEED (046d:0b39) headset, G PRO 2 LIGHTSPEED receiver (046d:c543), older Unifying mice and keyboards that use HID++ 1.0; also not confirmed yet: G PRO X 3 and ASTRO A20 X headsets, the newer G435 dongle (046d:0adf) |
| Razer | 90 wireless mice and keyboards (including the Basilisk V4 Pro and HyperSpeed, Naga V3 Pro, Orochi V2 and BlackWidow V4 Low Profile TKL); BlackShark V3, V3 Pro, V3 X HyperSpeed, V2 HyperSpeed, V2 Pro (2020), Kraken V3 Pro, Kraken V4, Kraken V4 Pro (cable), Nari, Barracuda X (2022, 2.4 GHz) and Barracuda X Chroma headsets, Nari Essential, mice on the Mouse Dock Pro; not confirmed yet: Barracuda X (2021, 2.4 GHz), BlackShark V2 Pro (2023, 2.4 GHz dongle 1532:0555), BlackShark V3 for PlayStation (1532:101E); also not confirmed yet: Wolverine V3 Pro, V3 Pro PC, V3 Pro PlayStation, V4 Pro and Raiju V3 Pro Signature controllers; BlackShark V3, V3 Pro and V3 X HyperSpeed for Xbox and PlayStation, BlackShark V2 Pro for Xbox, Barracuda and Barracuda Pro (2.4 GHz), Barracuda V2 X and V2 Pro, Nari Ultimate, Kraken V4 Pro (hub), Kraken Kitty V3 Pro, Hammerhead V3 HyperSpeed; BlackWidow V4 Pro 75% and V4 Low Profile HyperSpeed, Pro Type Ergo and Ultra, Reclusa Mini; Viper V4 and DeathAdder V4 HyperSpeed, DeathAdder V4 Pro Carbon Fiber, Basilisk V3 Pro 35K Xbox edition |
| SteelSeries | Arctis 1, 7, 7+, 9, Nova 3P, Nova 5, Nova 7, Nova Pro Wireless, Nova Pro Omni, Nova Elite headsets, Arctis GameBuds; Aerox, Aerox 3 Wireless Gen 2, Prime, Rival 3 Wireless, Rival 650 Wireless and Rival Pro mice; Apex Pro TKL Wireless and Apex Pro Mini Wireless keyboards; not confirmed yet: Apex Pro TKL Wireless (2023) (1038:1630, cable 1632); also not confirmed yet: Arctis Nova 4, Arctis Pro Wireless, newer Nova Pro Omni, Nova Elite, Nova 7 and GameBuds dongles, Sensei Pro |
| HyperX | Cloud Alpha Wireless, Cloud Alpha 2 Wireless, Cloud Core Wireless, Cloud Flight (also for PlayStation), Cloud Flight S, Cloud II Wireless, Cloud II Core Wireless, Cloud III Wireless, Cloud III S Wireless, Cloud Stinger 2 Wireless headsets (not confirmed yet: the HP-era Cloud II Wireless dongle 03f0:018b, Cloud Flight 2 Wireless, Cloud Stinger Core Wireless on its PC, PlayStation and DTS dongles 0951:170b, 03f0:0a93, 03f0:0a8e); Pulsefire Haste 2 Wireless, Haste 2 Core and Dart mice; also not confirmed yet: Cloud Stinger 3 Wireless, Cloud MIX 2, the HP-era Cloud Stinger Core Wireless, Pulsefire Haste Wireless, Haste 2 Mini, Haste 2 S, Saga Pro and the HP-era Dart, mice on the Instant Pair receiver |
| Corsair | Void, Void Wireless v2 (also on its cable), HS80 MAX, HS80 RGB, Virtuoso, Virtuoso SE, XT and MAX headsets; SABRE v3 PRO; Slipstream receivers and the Dark Core RGB Pro, Ironclaw, Harpoon and Katar Pro dongles; M65, M75, Dark Core, Scimitar, Nightsabre, NIGHTSWORD v2, Sabre and other wireless mice on their cable; K65 PLUS (and its dongle), K70 CORE TKL, K100 AIR, K70 PRO MINI and MAKR 75 keyboards on their cable; not confirmed yet: K63 Wireless (on its receiver, in 4 steps); also not confirmed yet: HS80 v2 MAX (receiver), K57 RGB Wireless, SABRE v2 PRO, the Slipstream v2 receiver, more Virtuoso dongles |
| Audeze | Maxwell, Maxwell 2 (including the Xbox and ANC dongles); not confirmed yet: Maxwell on its cable |
| Skullcandy | PLYR, Crusher PLYR 720; not confirmed yet: Crusher PLYR 720X (34f0:5320), SLYR Pro Wireless for Xbox and PlayStation (3221, 3223), PLYR dongle 3311 |
| ELECOM | BlueLED Mouse over Bluetooth (056e:00e5, listed as "Broadcom Bluetooth Wireless Mouse") |
| Astro | A50 Gen 4, A50 Gen 5; not confirmed yet: A30; also not confirmed yet: A50 Gen 3, A50 X |
| Jabra | Link 380 and Link 390 dongles, Evolve3 75, Evolve2 65 Flex; not confirmed yet: Link 370 dongle, Evolve 65 and 75 (USB), Engage 45 SE, 65 and 75 (base) |
| Poly (Plantronics) | Voyager headsets on the BT600 dongle; not confirmed yet: Voyager headsets on the BT700 dongle |
| JBL | Quantum 350, Quantum 810, Quantum 910; not confirmed yet: Quantum 360X; also not confirmed yet: Quantum 360, 520, 520X, 610, 650, 650X, 800, 850, 910P, 950 and 950X |
| EPOS | headsets on the BTD 800 Bluetooth dongle; not confirmed yet: H3PRO Hybrid |
| Lenovo | Wireless VoIP Headset; not confirmed yet: Legion M410 mouse, Legion Go controllers |
| FIFINE | HT6 |
| MCHOSE | V9 Turbo+, V9 PRO, V9 Pro 2, X9 headsets; A7 V2 Ultra, A7 V2 Pro, A5 Ultra, K7 Ultra, A7 Ultra, G3 A mice; G75 V2, G87 V2, K87S, K99 V3, K87, K87 V3, G87 V3, G98 Pro keyboards; A5 V3, A7 V3, A7X Ultra, K7 V2, R7 Ultra, V7 Pro, G3 V3, G3 Ultra and A5 V2 Ultra mice, G7 Max mouse on its receiver (41e4:1001); not confirmed yet: G87 V2 on its 1K receiver (3837:201b), R9, V9 Turbo and S9 PRO headsets, G3 V2 and G3 V2 Pro mice (3837:4245, cable 418c); also not confirmed yet: G3 (first version); A7 V2 Pro+, A7 V2 Ultra+, L7 Pro+, L7 Ultra+, AX5 V2, A7e, K7 V2 Ultra, K5 V2 and other mice on their cable |
| Misiom | not confirmed yet: Alpha Pro (39a5:3ff1) and Scorpio (3206:7015) headsets on their 2.4G dongles, read through Misiom's own audio driver (installed with O HUB), and the Aries Pro (39a5:3d21) on its dongle; also not confirmed yet: Aries Ultra, Aries Ultra Base and Scorpio Base dongles |
| VXE, ATK, MADLIONS | Dragonfly R1 Pro, NordicMouse and other mice on Compx receivers; ATK NearLink and BitMouse receivers, X1 NearLink; ATK 8K Nano and 1K/8K dongles; Pulsar 8K Dongle Gen.2 and CrazyLight mice, Pulsar Xlite V4, X3 and Feinmann (Fusion2), G-Wolves 8K receiver, Endgame Gear XM2we, ATK A9 PRO MAX and Duckbill ELITE, ATK NearLink 8K dongle, A9 Ultimate and F1 NearLink, iRocks M31R, Zebronics receiver, HATOR Quasar 3 PRO Wireless, Pulsar 3 PRO Wireless and Pulsar 3 Wireless, Claw's Nexus Air (receiver 3554:F512); not confirmed yet: ATK X1, U2 Pro and A9 Pro (Holtek) on their cable; more Pulsar mice and their cables, Pulsar eS Xlite and eS X2, ZywOo The Chosen X; HATOR mice on Rongyuan receivers |
| Glorious, LAMZU | Model O, O-, D, D- Wireless; Model O 2 PRO and D 2 PRO, 1K and 4K/8K, Series One PRO Wireless, Model O PRO and Model D PRO Wireless (not confirmed yet), Model O 2 Wireless on its receiver (093a:822d); not confirmed yet: Model O 2 Wireless on its cable, Model D 2 Wireless, Model O 2 Mini Wireless (receivers 093a:824d / 826d); Maya X, Atlantis OG and Mini, TACHI, INCA, PARO, THORN and other LAMZU mice; WLmouse mice (Beast X Max and others), Attack Shark R5 Ultra |
| Beken/Xenta 2.4G receiver | Attack Shark (X1, X3 Max, X6, X11, R1, V3 Pro, V6, G3 Pro), IO Nova SE, ARDOR GAMING Fury V2 and other mice on 1d57:fa60, fa61 and fa55; Delux M900 Pro and Inphic IN10 on fa65; not confirmed yet: Attack Shark mice on their cable; X3 Air and R1 PRO (1a86:fa60, another chip); R6, R8 and M5 Ultra (373e) |
| ASUS | ROG Delta II (2.4 GHz), Strix Go 2.4 and TUF Gaming H3 Wireless headsets (not confirmed yet: ROG Pelta, Cetra SpeedNova and Cetra Open Wireless); ROG Claymore II, Azoth, Azoth X, Azoth Extreme, Falchion, Falchion RX LP, Strix Scope II 96 and Scope RX TKL Wireless keyboards; ROG Gladius III, Gladius III AimPoint (and EVA-02), Chakram X, Harpe Ace, Harpe II Ace, Keris AimPoint, Keris II, Spatha X, TUF Gaming M4 and Mini, ProArt MD301, MD200 and mice on the ROG OMNI receiver (not confirmed yet: ROG Chakram, ROG Strix Impact II Wireless; keyboards on the ROG OMNI receiver and on the SPEEDNOVA receiver, 0b05:1ad0); not confirmed yet: ROG Raikiri II Xbox Wireless controller on its dongle (0b05:1c92); also not confirmed yet: ROG Delta II X, Pelta v2; Keris Wireless, Pugio II, Gladius II Wireless, Gladius IV Ace and Ace Max, Harpe II Ace Mini and PBZ, Spatha X 65K, Chakram II, Strix Carry; Falchion Ace HE and TKL HE, Azoth II, TX75 Analog, ProArt KD300; Raikiri II on its cable |
| MSI | VERSA 300 Elite Wireless, VERSA PRO Wireless; not confirmed yet: GM41 Lightweight Wireless (receiver 0db0:0d4c and cable); also not confirmed yet: Clutch GM31 Lightweight Wireless, FORGE GK600 TKL Wireless, STRIKE PRO Wireless |
| HUAWEI | not confirmed yet: CD28-S mouse on its NearLink receiver (12d1:10db) |
| ENDORFY | not confirmed yet: Viro Wireless headset on its 2.4G receiver (3738:00ee, 0072, 00f0) |
| XP-Pen | Pen tablets over Bluetooth, such as the Deco mini7W V2 (read the way XP-Pen's own driver reads them) |
| Bloody | R73 Pro and other Bloody wireless mice |
| Waizowl | OGM 8K; not confirmed yet: TRIAINA 8K |
| NZXT | Lift Elite Wireless |
| Cooler Master | MM712, MM731 |
| Cosmic Byte | not confirmed yet: Aether (248a:5b4a, cable 5b49) |
| VAXEE | Wireless mice on their dongles; not confirmed yet: 8K receivers, the mice on their cable |
| G-Wolves | VUK on its 8K Receiver-N; not confirmed yet: VUK on its cable, Fenrir Pro (33e4:3617, cable 3608), HSK Pro 2.0 (6817, cable 6808), HTXU (5617, cable 5608), HTM Plus (cable 3808) and the shared 8K receiver (3817), HTX Mini (2717, cable 2708); also not confirmed yet: HT-S, HT-S2, HTS Ultra, HTS Plus, HTR, HTX, HSK Lite, HSK Pro, HSK Plus and their ACE and Pro versions, Fenrir and Fenrir Max |
| Turtle Beach | Stealth 500P (dongle 10f5:2280); not confirmed yet: Burst II Air (receiver and cable), Pure Air (transmitter 10f5:5012, cable 5010), Stealth 600X Gen 3 (transmitter 10f5:223c) and the other Stealth 600 Gen 3 transmitters (10f5:2232, 2275, 224c, 225a, 2238, 2242); also not confirmed yet: Stealth 700 Gen 3, Stealth Pro II, Atlas Air, Kone XP Air |
| BenQ ZOWIE | not confirmed yet: DW mice (EC-DW, FK-DW, S-DW, U2-DW, ZA-DW) on the 4K receiver, EC-DW on its cable; also not confirmed yet: EC-CW, U2 on its standard receiver |
| Ninjutso | Sora V3; not confirmed yet: Sora V3 on its 2.4G receiver (093a:eb02), TEN / TEN AIR receiver (093a:eb01); also not confirmed yet: Sora V2, TEN and Sora V3 on their cable |
| CROCIRIS | X7 |
| DARKRIM | SHADOW |
| Delux | M800 Pro |
| NuPhy | WH80 on its cable; not confirmed yet: the WH80 dongle, Node 75 and Node 100 on their cables, and Node series keyboards on the U1 dongle. The Air75 V3 gives no battery level over the U1 dongle (19f5:2620) |
| AJAZZ | AJ200 and AJ200P (NL AI) mice, AJ179 V2 (2.4G receiver); not confirmed yet: AJ179 V2 on its cable (248a:5c2e, 5d2e, 5e2e), AJ159 NL, AJ159 NL P and AJ179 NL P (NearLink dongle and cable); also not confirmed yet: mice on SONiX receivers (0c45:fef8, cables fb00 and fb01) |
| HECATE | G5 Max headset (receiver and cable); not confirmed yet: the dock edition (base and cable), the G5 MAX v2, the G3 Max (dock base, receiver and cable), and the G3M PRO mouse on its receiver (35bb:d3fb); also not confirmed yet: G2 MAX, G4 MAX headsets, GX03 Ultra and GX05 Master earbuds, G5M PRO Dual 8K mouse |
| ATK headsets | N9 PRO, N9 Ultra (first generation); not confirmed yet: Neptune N9 V2 |
| ATK keyboards | not confirmed yet: YOGO 75 PRO on its 2.4G dongle (373b:11ff), A87 Ultra, A98 Ultra and RS8 Neo on their 8K receivers (373b:1242, 1244, 1255); also not confirmed yet: YOGO 75, V75X Ultra, A87 PRO, A98 and A98 Pro (dongle and cable) |
| BEITONG | not confirmed yet: BTP-KP70A on its XInput dongle (20bc:5130); also not confirmed yet: Zeus 2, T9, KP20A, KP40, Pangu and other KP and C pads |
| GamePower | not confirmed yet: ULTIMA headset on its 2.4G dongle (0600:036c) |
| GameSir | not confirmed yet: Nova 2 Lite and Nova 2 (receiver 3537:1098), Super Nova (receiver 3537:103e), Cyclone 2, G7 Pro 8K, G7 Pro on its 2.4G dongle (3537:6701). The Nova Lite on its receiver 3537:1040 can't be read yet; also not confirmed yet: Nova Vision, T3XS, Cyclone 3, Nova 3 S, K2 8K, Tarantula Pro |
| Redragon | M690 PRO (receiver), M901P-KS, M602-KS (receiver); M913 and other mice on Compx receivers; not confirmed yet: King Pro 4K (M916-PRO-4K, 3554:f54c / f54f), with the level worked out from the voltage as Redragon's software does |
| Scyrox | not confirmed yet: Turbo 8K and other mice on S-center receivers (3554:f517 / f5f4 / f5f7), with the level worked out from the voltage as Scyrox's S-center does; also not confirmed yet: V6s, V8s, V10, V12L, V12M and LX (receiver and cable) |
| Darmoshark | M3, N5 and other Darmoshark mice and receivers; not confirmed yet: M5 Pro on its MOJI 8K receiver (1915:0725); also not confirmed yet: the 8K receivers and the mice on their cable |
| AULA, EWEADN, AJAZZ | Keyboards on their SONiX 2.4G receivers, AULA F108 Pro dongle, AJAZZ AF82 and AULA S75 Pro (2.4G dongle), AJAZZ AK820 Pro running the Jackrabbit QMK firmware (2.4G dongle 0c45:fdfd); not confirmed yet: AJAZZ AK820 MAX, AULA F87 Pro V2C, AULA MINI60 HE (cable), the AULA A700 headset (38a6:0001), AULA keyboards on BY Tech's 8K Wireless Receiver (372e:106c, such as the HERO 68 XS), Weikav NUT75, NUT65 V2 and MOX65 (2.4G receiver 0c45:fef9) and EWEADN DK87, DK68, DK75 and T75 (2.4G receiver 056d:c077); also not confirmed yet: AJAZZ AK820, AK820 Pro, AK820 MAX, AK980, AK680 MAX, SK98 and AULA keyboards on their cable; AULA Era75, AULA F68 on its cable, AULA mice on the AULA Receiver, V3 Ultra B, SC580SE and SC900 Pro mice, A9 headset; Epomaker and GANSS keyboards on the SONiX receiver 0c45:fefa |
| Shinetek 2.4G receiver | not confirmed yet: AJAZZ AK820 Max Plus, Attack Shark X98, LANGTU T75 and T98 and other keyboards on 1a2c:8fff; AJAZZ AK820, AK820 MAX and AK108 V2 and the Attack Shark X98 on their cable |
| Lofree | Flow Lite84; not confirmed yet: Hyzen |
| GANSS | GS3075T (2.4G); not confirmed yet: GS3104T-PRO (2.4G dongle) |
| Alienware | Pro Wireless Gaming Keyboard; not confirmed yet: AW610M, AW620M and AW720M mice, AW920H and Pro Wireless headsets |
| Red Square | Alumix TKL |
| PMO | not confirmed yet: Aurora 80, PMO P75, WAVE 75 and PMO 80 on PMO's 2.4G receiver (36b0:3002); also not confirmed yet: the same keyboards on their cable; WOB Rainy75 V2 (36b0:3071, cable 3075) |
| Dark Project | not confirmed yet: ONIONITE 87 on its 2.4G receiver (342d:e411); also not confirmed yet: HS5 V2 headset |
| FGG MADLIONS | MAD G on its MAG 1K dongle (373b:100f); not confirmed yet: the 373b:1010 dongle; also not confirmed yet: MAD G and MAD G Pro on their cable |
| SMX (Silver Monkey X) | not confirmed yet: Bonobo V2 RGB mouse on its 2.4G receiver (248a:8373) and on its cable (248a:fb01) |
| Pwnage | not confirmed yet: StormBreaker V2, StormBreaker V3, StormBreaker Max CF, Trinity CF, Vanta and Symm 3 mice, on their dongle and cable (3662:2001 to 200b, 2011, 2012) |
| Incott | not confirmed yet: mice on Incott's 8K receiver (093a:522c), such as the G23 V2 Pro and 029 Pro |
| RAWM | not confirmed yet: RAWM mice (SA-MH01, SA-SH01, ES21 and others) on the RAWM Receiver (1915:232a); also not confirmed yet: more RAWM receivers and cables |
| Genesis | not confirmed yet: Zircon 660 Pro on its 2.4G dongle (331a:502e) |
| LunaFury | not confirmed yet: TYPE33 on its 8K receiver (373e:0084) |
| Lunacy | not confirmed yet: Another One mouse on its 2.4G dongle (093a:522c) |
| MelGeek | keyboards on the MG-Dongle (0416:e324) |
| Maono | not confirmed yet: PD100W mic through its Wireless Mic RX receiver (352f:0414); also not confirmed yet: PD200W, DGM20W |
| Yealink | not confirmed yet: a headset on the BT51 Bluetooth dongle (6993:b204) |
| Other 2.4G receivers | not confirmed yet: mice on the USB Receiver 1919:1919 |
| CHERRY | MX 3.0S Wireless, XTRFY K63W Pro and other EVision wireless keyboards; not confirmed yet: XTRFY mice on the 1K receiver (046a:0330), M64 Wireless on its cable (046a:0332) |
| Fantech, YXT | not confirmed yet: KANATA WIRELESS WG9RD (b6a4:40a1, cable 40a0) and other mice YXT's web driver supports (b6a4:4000-4003, 4080, 4081, 4090, 4091, 40a2, 40a3, 40b0, 40b1, 40c0, 40c1), such as the LANGTU M8 LED PRO |
| HS6209 2.4G receivers | Generic 2.4G mice on 1ea7:0066; not confirmed yet: 1ea7:0064, 0067 and 0169, 32c2:0012 (Havit MS65WB), 0018, 0064 and 0066, UGREEN 2b89:0043 and the Trust GXT 929 HELOX (145f:0326), as two open projects read them. There's no charging flag |
| Rapoo | VT7 and VT9 Pro / VT3 MAX mice (24ae:1413, 1417), VT9 Pro V2, VT7 on its cable (not confirmed yet: VT9 on its receiver 24ae:1414 and its cable, VT0 Air MAX, the first VT9 PRO 4K on its receiver 24ae:1205, MT760PRO on its NearLink receiver 24ae:186a, V700DIY-98 keyboard 24ae:1905, V700-DIY 87 keyboard 24ae:1906, MT-series mouse on receiver 24ae:187b); also not confirmed yet: about 70 more VT mice (receiver and cable), VT1 SE, VT7 SE, VT2 ULTRA V2, M510 Silent |
| DAREU | not confirmed yet: A950 Air mouse (260d:1174, its receiver 1175), keyboards on the 2.4G receivers 260d:0042 and 0037 (EK75, A80, EK87 PRO, A98 and others), mice on the receiver 260d:1131 (A980 PRO, A950 AIR on TG firmware); also not confirmed yet: FLEX 87 and other TG keyboards on their cable |
| KRUX | not confirmed yet: Drox keyboard on its 2.4G dongle (3299:2736) |
| I-CHIP | not confirmed yet: Icefall PRO G375 (379a:0921) |
| YICHIP 2.4G receiver | AJAZZ AJ159 APEX, AJ179 PRO, Lingbao M5 Pro, Attack Shark R2 and other mice and keyboards on YICHIP and Rongyuan receivers (also MonsGeek, Epomaker, MSI, Trust and VGN ones) |
| BY Tech | PIAO 8K, EWEADN S9 and other BY Tech mice |
| Akko, Telink, Wobkey | Mice on the Akko 8K receiver, and Telink mice and Wobkey keyboards on the same platform, and Akko and ROYALAXE keyboards on Akko's 2.4G receiver (25a7:2420, not confirmed yet); not confirmed yet: Verge S9 Ultra headset, Havit MS966WB mouse (320f:2261) |
| Ardor Gaming | not confirmed yet: Renegade mouse (2.4G receiver 25a7:fa4a) |
| VGN | Dragonfly 3 MasterGT, Dragonfly Y2 / F1 V2, F1 V2 Extreme, Falcon3 Extreme and other VGN mice; N75 V2, V108, V87 V2, V98pro V3 keyboard dongles; not confirmed yet: V98Pro V4 (2.4G dongle); also not confirmed yet: V87Pro V2 and V108Pro, Dragonfly F1 V2 SE+, F1 V2 Pro+, 3 Plus and M3 SE+, more Dragonfly mice on their cable, Siren V2 headset |
| Keychron, SKN | Mice on the Ultra-Link 8K receiver; Nape Pro trackball; Keychron M3 on the Keychron Link (added with Set up); not confirmed yet: Keychron mice on the Keychron Link (3434:d030) and the Wireless Link-KM (362d:d107, d108) without Set up; also not confirmed yet: the 4K and 8K mice (receiver and cable), the 1K mice on their cable, G3 Air, LM7 Air, Lemokey G1 and LM7 Air; more Keychron 8K mice (G3, G5, G3 HE to G13 HE, M3 V2, M5 SE, M6 SE, M7, M8, LM7), Lemokey G2, G4 and LM7 Ultra, SKN YingLongL and ZHUQUE, JamesDonkey RSR7 Ultra+ |
| YJX-chip 2.4G receiver | AJAZZ, XCTECH and other mice on YJX receivers (the same platform as MCHOSE G-series mice) |
| Compx 2.4G receiver | AULA F87 Pro and F99 Pro, Lingbao K98, MCHOSE G75 keyboards; not confirmed yet: HATOR HELLYBERRY HK75WL, BASIKE BA-KEY391 and Royal Kludge keyboards on the receiver 258a:0150, the Zebronics mouse receiver (3554:fc0a); also not confirmed yet: Royal Kludge keyboards on the receivers 258a:0233 and 258a:01bb |
| EVGA | not confirmed yet: X20 mouse on its 2.4G receiver (3842:2402) and on its cable (3842:2420) |
| Fevell | Z1 (04f3:026f, added with Set up) |
| Finalmouse | not confirmed yet: UltralightX on its dongle (361d:0100); also not confirmed yet: Starlight X (dongle and cable) |
| Fractal Design | not confirmed yet: Scape headset on its dongle (36bc:0001) |
| FURYCUBE | not confirmed yet: G11 mouse, and others on the same 2.4G receiver (b832:0011) |
| Gigabyte | not confirmed yet: AORUS M10 mouse |
| ROCCAT | not confirmed yet: Kone Pro Air, Kone XP Air mice, Syn Max Air headset |
| HATOR | not confirmed yet: Hypergang 3 EVO, Hyperpunk 3 EVO and Phoenix 3 headsets |
| iKF | not confirmed yet: V11 Pro, V11 Turbo, Yingci Pro headsets |
| IQUNIX | not confirmed yet: Q101 mouse, ITX Pro headset |
| Edifier | not confirmed yet: Halo Space headset |
| Royal Kludge | not confirmed yet: K99, R87 Pro V2, R98 Pro GT, R99, T87 and T98 keyboards on their 19f5 dongles, MG6 Pro mouse |
| RODE, Hollyland | not confirmed yet: Wireless GO II, Wireless Micro; Lark A1, Lark M2 microphones |
| BIGBIG WON, MOJHON, LeadJoy | not confirmed yet: Rainbow 2 Pro; Gale 2; Saber Plus controllers |
| Sprime, Hitscan, Xiaomi, Inphic | not confirmed yet: PM1; Hyperlight; Mi Mouse 4 Pro; Inphic mice on 32c2:0027 |

</details>

If a device misbehaves, please [report it](https://github.com/battery-hub/battery-hub/issues/new?template=device-support.yml).

## Troubleshooting

- **Something isn't working.** Open **Settings → Help** and press **Run check**. It tests your install, your PC and your devices, tells you where the problem is, and can open a filled-in support request.
- **The icon isn't on the taskbar.** Windows hides new tray icons behind the **^** arrow. Drag Battery Hub's icon from there onto the taskbar, or turn it on in Windows **Settings → Personalization → Taskbar → Other system tray icons**.
- **A device isn't recognised.** After two scans that find nothing, or three failed reads in a row, a **Send device report** button appears. It opens a filled-in device request on GitHub for you to check and submit.
- **Nothing is captured during a scan.** Run it again and turn the device off and on while it runs.
- **"Can't read this device's battery."** Some devices block battery requests in their driver and can't be read.
- **MCHOSE V9 Turbo+ says "needs Python + hid module".** Only version 2 reads this headset through Python. Update to version 3, which doesn't need it.
- **Logs** are written to `%APPDATA%\battery-hub-rust\battery-hub.log`.

## Privacy

Battery Hub runs entirely on your PC and collects nothing. It goes online only to reach GitHub: to check for and download updates, and for the version check in **Settings → Help**. Device reports and support requests open a filled-in GitHub form in your browser, and nothing is sent until you submit it yourself. Battery history and settings stay in `%APPDATA%\battery-hub-rust`.

## Contributing

Device requests, translations and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) to get started, [CHANGELOG.md](CHANGELOG.md) for the release history and [SECURITY.md](SECURITY.md) to report a security issue.

## Acknowledgements

The device protocols build on the work of these open-source projects, and each driver names its sources: [HeadsetControl](https://github.com/Sapd/HeadsetControl), [OpenRazer](https://github.com/openrazer/openrazer), [rivalcfg](https://github.com/flozz/rivalcfg), [openinzone](https://github.com/penguinwokrs/openinzone), [SDL](https://github.com/libsdl-org/SDL), [OpenLinkHub](https://github.com/jurkovic-nikola/OpenLinkHub), [HaloBattery](https://github.com/HeyOkay/HaloBattery), the Linux kernel's HID drivers.

## Support the project

Battery Hub is free and will stay free. If it saved you from a dead mouse mid-game, you can [buy it a coffee](https://battery-hub.github.io/battery-hub/coffee.html?from=readme). It helps keep the project going and add support for more devices.

## License

[MIT](LICENSE) © 2026 Battery Hub contributors

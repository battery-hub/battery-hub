# Microsoft Store listing text (English)

Copy each block into the field of the same name in Partner Center → Store listings → English.
Screenshots: `npx electron scripts/screenshot.js --store` writes five into `dist/store/screenshots`
(1366×768, demo devices): devices (dark), battery history, devices (light), Add device, Settings.

## Description

Battery Hub shows the battery level of your wireless mice, keyboards, headsets and game controllers in one place. It reads them straight from their receivers, cables and Bluetooth, and warns you before anything runs flat.

• Every device in one window, each with a colour-coded charge ring
• A live battery icon for each device in the system tray, next to the clock
• Low-battery notifications at the level you choose, for all devices or one at a time
• 24-hour and 7-day history, drain rate, time left and when it was last charged
• Knows when a device is asleep or off, instead of showing an old reading
• A 30-second scan to find the battery level of devices it doesn't know yet
• Works with many brands, including Logitech, Razer, SteelSeries, HyperX, Corsair, PlayStation, Xbox and Bluetooth devices
• Light and dark themes, in English, Español, 简体中文, עברית, Português and Русский

Battery Hub is free and open source. It has no account, no ads and no tracking, and your battery history stays on your PC.

## Short description

See the battery level of every wireless mouse, keyboard, headset and controller on your PC, in one place and in the tray.

## What's new in this version

First version in the Microsoft Store.

## Product features (one per line)

Battery level of wireless mice, keyboards, headsets and controllers
Live battery icons in the system tray
Low-battery notifications
Battery history, drain rate and time left
Finds the battery of devices it doesn't know yet
Seven languages, light and dark themes

## Search terms (up to 7)

battery
mouse battery
headset battery
keyboard battery
controller battery
wireless
tray

## Copyright and trademark info

© Battery Hub contributors. MIT License.

## Restricted capabilities (Submission options → "Why do you need runFullTrust?", max 500 characters)

Battery Hub is a desktop (Win32) Electron app packaged as MSIX. It reads the battery level of USB and Bluetooth mice, keyboards, headsets and controllers: it opens their HID interfaces, runs small helper programs that read Windows' Bluetooth battery data and watch for USB devices, and starts a Python reader for some headsets. These run as desktop processes, which needs runFullTrust. It collects no personal data; readings stay on the PC.

## What the first submission used (2026-12-10)

- Pricing: free, all markets, public. Publishing hold: "Don't publish until I select Publish now".
  From the next update on (the user's choice, 2026-12-13): Submission options → "Publish this submission
  as soon as it passes certification". Partner Center sends no email when a held submission passes,
  only after publishing, so the hold just meant checking Partner Center by hand.
- Every update: re-enter the runFullTrust reason (Submission options) and check the Keywords box
  (Partner Center did not keep keywords typed in it).
- Properties: Utilities + tools / Backup + manage. Partner Center requires a privacy policy because of
  the package's capabilities; it was given as **privacy policy text** (the same content as
  `docs/privacy.html`), so no web page is needed.
- Store listing: English (United States) only; the other five package languages were removed from
  the listing (the app still runs in all six). One screenshot in 2.0.13; five from 2.1.0 on.
- Age rating: IARC questionnaire, all "No" → Everyone / 3+.

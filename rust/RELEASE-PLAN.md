# Releasing the Rust app (plan, agreed 2026-12-05)

Decisions (the user, 2026-12-05):

- The 34 changes waiting under `[Unreleased]` in the Electron app go out first, as a normal Electron
  release (2.x), whenever the user says it's release time.
- The Rust app goes out as a **beta first**, then **one switch-over release** moves everyone.
- The Rust release is **3.0.0**.
- **Logo and badge:** the bronze logo and the "Rust" tag stay only while the Rust app is a preview or
  beta (so it can't be mixed up with the Electron app next to it). The 3.0.0 release goes back to the
  original logo, with no "Rust" badge.

Nothing is pushed, tagged or published at any stage without the user's explicit OK.

## Facts this plan rests on

- **Electron updates:** electron-updater reads `latest.yml` from the GitHub release at
  `/releases/latest` (drafts and pre-releases are not seen). It checks 60 s after start, then every
  6 h, downloads silently, and runs whatever installer `latest.yml` names after checking its
  sha512. On quit it runs it with `--updated /S`; from the "Install" button with
  `--updated --force-run` (installer UI shown).
- **Data:** Electron keeps everything (devices, names, alerts, history, settings) in
  `%APPDATA%\battery-hub\battery-hub.json`. On its first start the Rust app copies that file once to
  `%APPDATA%\battery-hub-rust\battery-hub.json`; the Electron file is left as it was (rollback).
- **Today the two apps don't know about each other:** different identity
  (`com.doron.batteryhub` / "Battery Hub" vs `io.github.battery-hub.rust-preview` /
  "Battery Hub (Rust)"), different install folders, separate single-instance locks, separate
  start-with-Windows values ("Battery Hub" vs "Battery Hub (Rust preview)"). Installing the Rust app
  today gives two apps polling the same devices (main.js warns that can crash both).
- **Release assets others depend on:** `Battery-Hub-Update-<v>.exe` (+ `latest.yml`, blockmap),
  `Battery-Hub-Installer-<v>.exe` (the branded C# wrapper), `SHA256SUMS.txt`. The website script,
  winget (DORON177.BatteryHub), README and Settings > Help rely on these names.
- **Not signed:** neither app is code-signed; SmartScreen warns; SHA-256 sums are published instead.

## Stage 1: the Electron 2.x release (the usual process)

Release commit (CHANGELOG, package.json), tag `v2.x.y`, CI builds and uploads a draft, the user
publishes it, website download link commit, issue replies after it's out, winget PR only with OK.

## Stage 2: make the Rust app release-ready (local only)

1. **Final identity** (kept behind a preview switch until the switch-over, so the beta can still
   install side by side): product name "Battery Hub", the Run value "Battery Hub" (replacing the
   Electron one), toast app id, exe name `Battery Hub.exe`, no bronze logo, no "Rust" tag.
   Data folder stays `battery-hub-rust` (copy, not move, so the Electron data stays for rollback).
2. **Installer that replaces Electron** (Tauri NSIS + installer hooks): stop a running Electron
   Battery Hub, remove its Run value, run its uninstaller silently while keeping
   `%APPDATA%\battery-hub`, and accept `--updated /S` and `--updated --force-run` from
   electron-updater (relaunch after the button path). Write `package-manifest.json` so an installed
   copy knows it is installed. Decide WebView2 install mode (bootstrapper).
3. **Rust updater:** tauri-plugin-updater with a signing key pair the user keeps (private key only in
   GitHub secrets). Its `latest.json` lives in the same releases as Electron's `latest.yml`; the two
   file names don't clash.
4. **Same asset names** as today (`Battery-Hub-Update-<v>.exe`, `Battery-Hub-Installer-<v>.exe`,
   `SHA256SUMS.txt`), plus a hand-made `latest.yml` for the Electron updater.
5. **CI:** a release job that builds the Rust app on windows-latest and uploads those assets.
6. **Test on this PC:** install over a copy of the Electron app: data carried over, one app, one
   tray icon, one start-up entry, update from the Electron button and on quit, Rust-to-Rust update.
7. README / rust README / website text for 3.0.0.

## Stage 3: beta (GitHub pre-release)

A pre-release with its own file name (e.g. `Battery-Hub-3.0.0-beta.1.exe`), installed side by side
(preview identity), so nobody is moved by accident. The beta keeps the bronze logo and the "Rust" tag. Volunteers from the issues try it on their
devices for 1-2 weeks; fixes go into further betas.

## Stage 4: switch-over release 3.0.0

Release with the final identity (the original logo again, no "Rust" badge): `latest.yml` points the Electron updater at the Rust installer,
`latest.json` serves Rust-to-Rust updates. Website, winget PR (with OK), README, issue replies after
it's out, optional TikTok video (with OK). Rollback: the last Electron installer stays downloadable,
and the Electron data folder is untouched.

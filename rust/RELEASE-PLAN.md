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

### Where stage 2 stands (2026-12-05, all local, nothing pushed)

- **One switch for the identity:** `rust/app/tauri.conf.json` is the preview/beta ("Battery Hub (Rust)",
  `Battery Hub (Rust).exe`, bronze logo, "Rust" tag, Run value "Battery Hub (Rust preview)");
  `--config tauri.final.conf.json` gives the final app ("Battery Hub", `Battery Hub.exe`,
  identifier `io.github.battery-hub`, original logo, Run value "Battery Hub"). The code reads the
  identifier compiled in (`src/identity.rs`), so nothing else has to be switched.
- **Installer:** Tauri NSIS, per user, with `installer/hooks.nsh`. The app does the work itself
  (`src/install.rs`): `--migrate` (final only) closes the Electron app and the side-by-side
  preview, copies the Electron settings when the Rust app has none or older ones (keeping the
  replaced file as `battery-hub.json.before-<version>`), then silently uninstalls both. The
  uninstaller runs from a copy outside the app's folder with `_?=` (as electron-builder does it:
  run inside, its "is the app running" check stops the uninstaller itself); the Electron settings
  folder stays; a failed uninstall leaves the app and its uninstaller as they were. Then start with
  Windows moves over (keeping `--hidden`) and electron-updater's download folder goes.
  `--write-manifest` after install; `--uninstall` once an uninstall has removed the files (so a
  cancelled one changes nothing), putting back an Electron start-with-Windows value of the same
  name. A first install is never treated as an update (the beta's updater passes `/UPDATE` to the
  3.0.0 installer; Tauri would skip the shortcuts).
  electron-updater's `--updated --force-run` restarts the installer as `/P /R` (progress bar, then
  the app); `--updated /S` is NSIS's own silent switch. WebView2: Tauri's default (bootstrapper).
- **Updater:** `src/updater.rs` on tauri-plugin-updater, the same "update-event" messages as
  electron-updater, so Settings and the update banner work unchanged. Installed copies only. The
  final app reads `/releases/latest/download/latest.json`; the beta looks for the newest 3.x release
  with a latest.json, pre-releases included (beta to beta, then to 3.0.0). Signatures include the
  version (`requireSignedVersion`). The key pair: `E:\battery-hub-secrets` (see its README.txt).
- **Beside the Electron app:** the beta asks once per start whether to close the Electron app when
  it finds it running (`src/electron.rs`).
- **Release files:** `rust/scripts/release.ps1 -Channel beta|final` builds and writes `rust/dist`
  (beta: `Battery-Hub-<v>.exe`, `latest.json`, `SHA256SUMS.txt`, `notes.md`; final: also
  `Battery-Hub-Update-<v>.exe`, `Battery-Hub-Installer-<v>.exe`, `latest.yml`).
- **CI:** `.github/workflows/rust-release.yml` on `v3*` tags, ending in a draft (beta: pre-release).
  `release.yml` (Electron) now runs on `v1.*` / `v2.*` only, so a v3 tag gets no Electron build.
- **Tested on this PC (2026-12-05), after an adversarial review whose findings are fixed:** beta to beta update through the Rust updater, both ways
  ("Restart and install": the new version starts with its window; on quit: installed, not
  started; the new version doesn't offer itself again); silent uninstall (folder, entry, start
  entry and toast registration gone, settings kept). The final installer started as
  electron-updater starts it (`--updated /S`: silent, app not started; `--updated --force-run`:
  progress bar, then the app). `--migrate` against a fake Electron install plus a fake preview,
  with test registry keys: both closed and uninstalled with the right switches, settings copied,
  the Electron settings kept, start with Windows moved with `--hidden`, electron-updater's cache
  removed, a second run harmless; the fake uninstaller refuses to work when started inside its
  own folder, as the real one does. On the real Electron install only as a dry run, which found
  both copies here (1.3.2 listed in Windows, 2.0.12 running) and changed nothing. The tests ran in
  Claude's shell, whose AppData and HKCU are the Claude app's private (virtualized) copies, so the
  real install and registry were never touched; the beta itself was then installed for real
  (through Explorer) and runs beside the Electron app. Still to do before 3.0.0: one switch-over
  from a real Electron 2.x install, in Windows Sandbox or on a spare Windows account.
- **Rules from here on:** after 3.0.0, never mark an Electron 2.x release as the latest one
  (both updaters read the latest release: the Rust app's latest.json and the Electron app's
  latest.yml would be gone). Betas after 3.0.0 can't use the preview identity as it is (it would
  install beside the final app, two apps reading the same devices): decide before the first one.
- **Still needed the user (as of 2026-12-05):** the `TAURI_SIGNING_PRIVATE_KEY` secret on GitHub; pushing the branch and
  a `v3.0.0-beta.1` tag; publishing the draft. Beta 1 was then built and signed on this PC and published
  from those files (the repository still has no signing secret; its CI run was cancelled). The full switch-over (replacing a real Electron
  install) is tested only against a fake Electron install here, so the user's own Electron app stays.

## Stage 3: beta (GitHub pre-release)

A pre-release with its own file name (e.g. `Battery-Hub-3.0.0-beta.1.exe`), installed side by side
(preview identity), so nobody is moved by accident. The beta keeps the bronze logo and the "Rust" tag. Volunteers from the issues try it on their
devices for 1-2 weeks; fixes go into further betas.

### Beta 2 (decided 2026-12-10)

- Ships together with the Electron 2.1.0 release and carries its device changes.
- Keeps the updater key of 2026-12-05 (the user's choice), so beta 1 updates itself to it.
- Version `3.0.0-beta.2` in `rust/app/Cargo.toml`. Its release text is
  `rust/release-notes/3.0.0-beta.2.md`: `release.ps1` copies it to `rust/dist/notes.md` without its
  `<!-- -->` comments, and warns while a TODO is left.
- Built and signed on this PC as beta 1 was (the repository has no signing secret):
  `.\rust\scripts\release.ps1 -Channel beta -KeyFile E:\battery-hub-secrets\battery-hub-updater.key`.
- Signing checked 2026-12-10 with a stand-in installer: signed with that key and its version, it
  passes the check beta 1 itself makes before installing (minisign-verify 0.3.0, beta 1's public
  key, `requireSignedVersion`: the signed version must equal latest.json's), and a changed file
  fails it.
- Update test on this PC before publishing: the published beta 1 (a copy of its installer is kept
  here, SHA-256 436dc5a8...) accepts update addresses over https only, so a local server can't stand
  in for GitHub. Install that beta 1, check the real beta 2 files against its key, and run the beta 2
  installer the way its updater does: `/P /UPDATE --show` on quit, `/P /UPDATE /R /ARGS <the app's
  own start arguments> --show` after "Restart and install". The path over the network (GitHub's
  release list, latest.json, the download) runs for real only once beta 2 is public; the 2026-12-05
  test covered that code with throwaway builds. Beta 1 reads the release list without signing in
  (60 requests an hour per address); its log here shows "GitHub answered 403" at times, and a failed
  look waits 6 hours, so for the real test use Settings > About > Check for updates.
- Publishing, only on the user's "publish": push the branch and the tag `v3.0.0-beta.2`, then a
  pre-release "Battery Hub 3.0.0-beta.2 (beta)" (not the latest release) in one `gh release create`
  with `Battery-Hub-3.0.0-beta.2.exe`, `latest.json` and `SHA256SUMS.txt` from `rust/dist` and
  `--notes-file rust/dist/notes.md` (notes.md is the text, not a file of the release, as with beta 1). The tag starts `rust-release.yml`, which stops for lack of the signing secret (cancel
  it, as with beta 1; never re-run it: its upload step would replace the published files).

### Beta 3 (built and tested 2026-12-24, waits for the user's "publish")

- Branch `claude/rust-beta-3`: 1e2d76e (level with Electron 2.1.3 plus the #601 state check) and the #466 fix. The new
  devices for 3.0 are not in it (the user). Built and signed on this PC from f4e5d97, as beta 2 was, with the first key.
- Has to be public by Sat 2026-12-26 06:00, four days before 3.0.0.
- Tested in Windows Sandbox (Windows 11, build 26100), no devices: clean install, first start, quit and uninstall; the PUBLISHED
  beta 2 (SHA-256 0c942664...) updating itself to the signed beta 3 through its own updater, both on quit and by "Restart
  and install", with every setting, card and history entry the same before and after, start with Windows and the
  shortcuts kept; "Check for updates" in beta 3; uninstall with "Delete the application data" (the Electron app's
  settings stay). GitHub was a local https server there, under GitHub's names, with a certificate only the Sandbox trusts.
  Scripts: `.claude/rust-targets/sandbox/beta3.wsb`, `b3in`, results in `b3out`.
- Not covered: GitHub's real download (its redirect to another server), real devices, the installer's own pages (it was run
  silently), beta 1 to beta 3, Windows 10, a PC without WebView2, SmartScreen's warning.
- Publishing, only on the user's "publish": as beta 2 below its own heading, with `v3.0.0-beta.3`, title "Battery Hub
  3.0.0-beta.3 (beta)", pre-release and not the latest, files from this branch's `rust/dist`; cancel the CI run the tag starts.

### Before 3.0.0 (the user, 2026-12-22: yes to all three; review R6, R7, R36)

- **A new updater key.** The second key
  (`E:\battery-hub-secrets\battery-hub-updater-2.key`) was made 2026-12-22.
  3.0.0 carries its public half (`tauri.final.conf.json`) and is itself signed with the FIRST key, the
  one the betas check. Everything after 3.0.0 is signed with the second. `release.ps1` stops on the
  wrong one. A beta that skipped 3.0.0 can't take a later update by itself: it has to be downloaded once.
- **The Microsoft Store gets 3.0.0 together with the release and the new website** (the user, later on
  2026-12-22, in the website session; it replaces "Store users stay on the Electron app for now"). The
  GitHub installer still never closes or removes the Store's copy: the Store updates that one itself.
  The package is sent and held; see "The Store package" below.
- **The switch from a real Electron install** is tested in Windows Sandbox, through the Electron app's
  own updater, before 3.0.0 is published. A first round passed on 2026-12-23 (8e48b8a built with the final
  identity as 3.0.0-beta.2, unsigned; Electron 2.1.3 built here, its update address pointed at a local server):
  installed when 2.1.3 is quit, and by "Restart and install"; back to 2.1.3 and forward again; Electron and the
  beta side by side (the installer started by hand as the beta's updater starts it). Each time the old app, its
  shortcuts and its start-with-Windows entry were replaced and every setting, device and history entry kept.
  Run again on 2026-12-28 on the signed 3.0.0 files (built from c3057b0, and again after two fixes, from bc18ee8) and the published Electron 2.1.4 and
  beta 3, unchanged; GitHub was a local https server there. All passed: outside the first 10 % 2.1.4 is not offered it; inside,
  it installs on quit and by "Restart and install"; back to 2.1.4 and forward again; beta 3 beside 2.1.4 updates
  itself to 3.0.0 (signed with the first key, 3.0.0 carries the second) and takes both places. 4 cards, 395 history
  entries and every setting the same each time. The cards stay hidden behind the welcome until it is closed, then show.
  Not covered: GitHub's own download, a PC without WebView2 (the Sandbox has it), real devices, the installer's own
  pages, the intro (skipped there, animations are off), Windows 10, SmartScreen.
  Scripts: `.claude/rust-targets/sandbox` in the main checkout (`test2.wsb` to `test4.wsb`; 3.0.0: `s30.wsb`, `s30in`, results in `s30out`).
- **Slowly.** 3.0.0 is offered to about 10 % of the Electron app's users first (`release.ps1 -Rollout 10`
  writes `stagingPercentage: 10` in `latest.yml`), then to more, by uploading `latest.yml` again with a
  higher number (without the line: everyone). It holds back only the Electron app's updater: the betas'
  updater and a download by hand get 3.0.0 at once.

### The Store package (built and tried in Windows Sandbox, 2026-12-28; sent, held, 2026-12-29)

`rust/scripts/store.ps1`, after `release.ps1 -Channel final`, packs the program that built into
`rust/dist-store/Battery-Hub-Store-<version>.msix`: the manifest is `rust/store/AppxManifest.xml`, the identity
and pictures are upgrade-electron's (`packaging/store`), so the Store updates the copies people have. The
manifest is 2.1.4's but for the version and zh-TW. `app/src/msix.rs` holds what differs in a package; Windows says
whether the app runs from one, so it is the same program as the installer's.

Seen working in the real package (a 2.1.4 package built from its tag, both signed with a test certificate):

- The update from 2.1.4, while that ran: 4 cards, 395 history entries and every setting kept, taken from the
  package's private folder. Start with Windows stayed on; the switch in Settings turns the startup task off and on.
- No update button. Check for problems: "Everything looks fine", all files match. Notifications reach Windows
  with their picture. A new install, and removing the package.
- With Start minimized on, every start is a hidden one (the task can't pass `--hidden`), as in the Electron copy.
- Beside a beta: the Store's copy keeps its own settings, the beta's stay untouched.
- Without WebView2 a message says so, with Microsoft's address (Tauri's own one, not `page_missing`).

Microsoft's App Certification Kit gives it the same overall result as the 2.1.4 package (WARNING, from its DPI test, in both).
The one difference is optional: `LargeTile.scale-400.png`, the same picture as in 2.1.4, is over 200 KB.

Two faults were found this way and fixed (11791ea): the Start with Windows switch crashed the Store's copy
(the MTA ended with the first call's thread), and beside a beta it opened the beta's settings, not its own.

Not covered: the Store's own signature and update, real devices, sign-in with Windows, the startup task when
switched off in Task Manager, Windows 10. Scripts: `.claude/rust-targets/sandbox/store.wsb`, `store-in`, `store-out`.

**Sent for certification 2026-12-29**, with the user's OK, held: `TargetPublishMode` came back `Manual`, so it
goes live only when Publish now is pressed in Partner Center, after the GitHub release. Run 52571516401 of `store.yml`
from branch `claude/store-3.0` (2913392, not on main) took the package from a draft release (deleted since) and
checked its SHA-256 (b6a17d6f...). It ended at `CommitStarted`; whether Microsoft passes it shows only in Partner Center.

Until it is live, no other Store run: a new submission replaces the held one (2.1.2's upload deleted the held 2.1.1).
So the 3.0.0 tag has to be on a commit WITHOUT main's `store.yml`, which runs on every full release and
would send an Electron package built from the tag. This branch has none. The same goes for a 2.1.x release.
After 3.0.0 `store.yml` needs a Rust version.

## Stage 4: switch-over release 3.0.0

Release with the final identity (the original logo again, no "Rust" badge): `latest.yml` points the Electron updater at the Rust installer,
`latest.json` serves Rust-to-Rust updates. Website, winget PR (with OK), README, issue replies after
it's out, optional TikTok video (with OK). Rollback: the last Electron installer stays downloadable,
and the Electron data folder is untouched.

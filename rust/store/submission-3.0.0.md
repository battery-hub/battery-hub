# Store submission of 3.0.0 (the Store workflow, from a draft release)

`store.yml` on branch `claude/store-3.0` (from main) takes the package from a draft release instead of building
the Electron one, and holds it: `gh workflow run store.yml --ref claude/store-3.0 -f tag=<draft> -f draft=true -f sha256=<sum>`.

Package: `rust/dist-store/Battery-Hub-Store-3.0.0.msix`, sha256 b6a17d6fef7dcb22465faf5af665664cc3d8bd0b3a2ce86293f0b4cd9db590a0.
Publishing: "Don't publish until I select Publish now" (the user, 2026-12-29: live only after the GitHub
release). After the release and Microsoft's check, press Publish now; no email says that it passed.

## What's new in this version

Battery Hub, rebuilt. The same app and the same look, now much smaller: about 9 MB to download instead of about 150 MB.

- Your devices, names, alerts, history and settings come along, and so does Launch at login.
- The biggest batch of new devices so far: about 1,200 new USB ids of mice, keyboards, headsets, controllers and wireless microphones. Almost none has been tried on real hardware yet, and the app says so on each one. If yours is there, please tell us whether the level is right.
- New language: Traditional Chinese (繁體中文).
- After a restart, a device that hasn't answered yet no longer shows as charging from last time.
- A Logitech mouse on its receiver and on its cable is one card, not two.
- An Akko keyboard that has gone to sleep now shows as off.
- More fixes for ROYALAXE, Fantech, Keychron and NuPhy devices.

The full list of devices is on our GitHub page.

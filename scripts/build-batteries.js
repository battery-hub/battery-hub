// Builds src/main/system-batteries.exe from src/main/batteries/SystemBatteries.cs with the C# compiler
// that ships with Windows, so there is nothing to install. Runs before `npm start` and `npm run dist`.
// Not on Windows, or without the compiler, it skips: the app then uses the PowerShell script.
const { execFileSync } = require('child_process');
const fs = require('fs');
const path = require('path');

const ROOT = path.join(__dirname, '..');
const SOURCE = path.join(ROOT, 'src', 'main', 'batteries', 'SystemBatteries.cs');
const OUT = path.join(ROOT, 'src', 'main', 'system-batteries.exe');
const WINMD = path.join(process.env.WINDIR || 'C:\\Windows', 'System32', 'WinMetadata');
const CSC = path.join(process.env.WINDIR || 'C:\\Windows', 'Microsoft.NET', 'Framework64', 'v4.0.30319', 'csc.exe');

if (process.platform !== 'win32' || !fs.existsSync(CSC)) {
  console.log('build-batteries: no Windows C# compiler here, skipping (the PowerShell script is used instead)');
  process.exit(0);
}

if (!(fs.existsSync(OUT) && fs.statSync(OUT).mtimeMs >= fs.statSync(SOURCE).mtimeMs)) {
  execFileSync(CSC, ['/nologo', '/optimize+', '/target:exe', '/platform:anycpu', `/out:${OUT}`,
    // Windows.Gaming.Input, for the pads XInput has no battery for
    ...['Windows.Devices', 'Windows.Foundation', 'Windows.Gaming', 'Windows.System'].map((m) => `/r:${path.join(WINMD, m + '.winmd')}`),
    `/r:${path.join(path.dirname(CSC), 'System.Runtime.dll')}`, SOURCE], { stdio: 'inherit' });
  console.log(`Wrote ${path.relative(ROOT, OUT)} (${Math.round(fs.statSync(OUT).size / 1024)} KB)`);
}

// The USB watcher tells the app when a HID device comes or goes (a device switching to its charging
// cable). Without it the app still sees the change at its next USB scan.
const WATCH_SOURCE = path.join(ROOT, 'src', 'main', 'batteries', 'UsbWatch.cs');
const WATCH_OUT = path.join(ROOT, 'src', 'main', 'usb-watch.exe');
if (!(fs.existsSync(WATCH_OUT) && fs.statSync(WATCH_OUT).mtimeMs >= fs.statSync(WATCH_SOURCE).mtimeMs)) {
  try {
    execFileSync(CSC, ['/nologo', '/optimize+', '/target:exe', '/platform:anycpu', `/out:${WATCH_OUT}`, WATCH_SOURCE], { stdio: 'inherit' });
    console.log(`Wrote ${path.relative(ROOT, WATCH_OUT)} (${Math.round(fs.statSync(WATCH_OUT).size / 1024)} KB)`);
  } catch (e) {
    console.log('build-batteries: could not build the USB watcher, skipping it');
  }
}

// The Bluetooth LE reader uses Windows' own Bluetooth API, described in the WinMetadata files every
// Windows 10 and 11 has. If it can't be built, the app just doesn't read those devices directly.
const BLE_SOURCE = path.join(ROOT, 'src', 'main', 'batteries', 'BleBatteries.cs');
const BLE_OUT = path.join(ROOT, 'src', 'main', 'ble-batteries.exe');
if (!(fs.existsSync(BLE_OUT) && fs.statSync(BLE_OUT).mtimeMs >= fs.statSync(BLE_SOURCE).mtimeMs)) {
  try {
    execFileSync(CSC, ['/nologo', '/optimize+', '/target:exe', '/platform:anycpu', `/out:${BLE_OUT}`,
      ...['Windows.Devices', 'Windows.Foundation', 'Windows.Storage'].map((m) => `/r:${path.join(WINMD, m + '.winmd')}`),
      `/r:${path.join(path.dirname(CSC), 'System.Runtime.dll')}`,
      // for the advertisement watcher's event (WinRT events need it)
      `/r:${path.join(path.dirname(CSC), 'System.Runtime.InteropServices.WindowsRuntime.dll')}`, BLE_SOURCE], { stdio: 'inherit' });
    console.log(`Wrote ${path.relative(ROOT, BLE_OUT)} (${Math.round(fs.statSync(BLE_OUT).size / 1024)} KB)`);
  } catch (e) {
    console.log('build-batteries: could not build the Bluetooth LE reader, skipping it');
  }
}

// "Start with Windows" for the Microsoft Store copy (src/main/msix.js). Only the Store copy runs it;
// without it that copy's startup switch does nothing.
const STARTUP_SOURCE = path.join(ROOT, 'src', 'main', 'batteries', 'StartupTask.cs');
const STARTUP_OUT = path.join(ROOT, 'src', 'main', 'startup-task.exe');
if (!(fs.existsSync(STARTUP_OUT) && fs.statSync(STARTUP_OUT).mtimeMs >= fs.statSync(STARTUP_SOURCE).mtimeMs)) {
  try {
    execFileSync(CSC, ['/nologo', '/optimize+', '/target:exe', '/platform:anycpu', `/out:${STARTUP_OUT}`,
      ...['Windows.ApplicationModel', 'Windows.Foundation'].map((m) => `/r:${path.join(WINMD, m + '.winmd')}`),
      `/r:${path.join(path.dirname(CSC), 'System.Runtime.dll')}`, STARTUP_SOURCE], { stdio: 'inherit' });
    console.log(`Wrote ${path.relative(ROOT, STARTUP_OUT)} (${Math.round(fs.statSync(STARTUP_OUT).size / 1024)} KB)`);
  } catch (e) {
    console.log('build-batteries: could not build the startup task helper, skipping it');
  }
}

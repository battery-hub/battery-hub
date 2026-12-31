const HID = require('node-hid');
const RAZER_DEVICES = require('./drivers/razer-devices');
const ultimate24g = require('./drivers/ultimate-24g');

// Some devices give Windows no product name (Razer's Mouse Dock Pro and DeathAdder V3 Pro dongle, #336
// #259). For Razer ids the name comes from the list the Razer driver reads them by.
function fallbackName(info) {
  const razer = info.vendorId === 0x1532 && RAZER_DEVICES.find(([pid]) => pid === info.productId);
  if (!razer) return 'Unknown device';
  return `Razer ${razer[2].replace(/\b\w/g, (c) => c.toUpperCase())}`;
}

// Windows gives every physical device a container id, shared by all its HID collections. Many
// dongles report no serial number, so two of the same model (two identical mice, each on its own
// dongle) would otherwise be grouped into one device and only one of them would ever be read. The
// container id tells them apart. It is in the registry under the collection's instance id:
//   path      \\?\hid#vid_1234&pid_5678&mi_02&col01#8&2a3b4c5d&0&0000#{4d1e55b2-...}
//   instance  HID\VID_1234&PID_5678&MI_02&COL01\8&2A3B4C5D&0&0000
const ENUM_HID = 'HKLM\\SYSTEM\\CurrentControlSet\\Enum\\HID';
const containers = new Map(); // device path -> container id, or null when Windows has none

function instanceOfPath(path) {
  const parts = String(path || '').split('#');
  if (parts.length < 3 || !/hid$/i.test(parts[0])) return null;
  return `HID\\${parts[1]}\\${parts[2]}`.toUpperCase();
}

// reg query ... /s /v ContainerID: a key line, then "    ContainerID    REG_SZ    {guid}"
function parseContainers(text) {
  const byInstance = new Map();
  let instance = null;
  for (const line of String(text || '').split(/\r?\n/)) {
    const key = /\\Enum\\(HID\\.+)$/i.exec(line.trim());
    if (key) { instance = key[1].toUpperCase(); continue; }
    const value = /^\s+ContainerID\s+REG_SZ\s+\{?([0-9a-f-]+)\}?\s*$/i.exec(line);
    if (value && instance) byInstance.set(instance, value[1].toLowerCase());
  }
  return byInstance;
}

function queryContainers() {
  return new Promise((resolve) => {
    if (process.platform !== 'win32') return resolve(new Map());
    require('child_process').execFile('reg', ['query', ENUM_HID, '/s', '/v', 'ContainerID'],
      { windowsHide: true, timeout: 5000, maxBuffer: 8 * 1024 * 1024 },
      (err, stdout) => resolve(parseContainers(stdout))); // reg exits 1 on "none found": parse what came
  });
}

// Looks up only paths not seen before, so a scan with nothing new plugged in starts no process.
async function containersOf(paths) {
  if (paths.some((p) => !containers.has(p))) {
    const byInstance = await queryContainers();
    for (const p of paths) {
      if (!containers.has(p)) containers.set(p, byInstance.get(instanceOfPath(p)) || null);
    }
  }
  return containers;
}

// A device with a serial is "vendor:product:serial". One without is "vendor:product:~<container>",
// so each physical device keeps its own id; without a container id it stays "vendor:product:".
// A serialless collection of a model that also has collections with a serial is the case of #536
// (Windows lost the serial on one collection): it keeps "vendor:product:", which shareSerialless
// and the cards made from it rely on.
function keyOf(info, containerOf, withSerial = new Set()) {
  const base = `${info.vendorId}:${info.productId}:`;
  if (info.serialNumber) return base + info.serialNumber;
  if (withSerial.has(base)) return base;
  const container = containerOf(info.path);
  return container ? `${base}~${container.replace(/-/g, '').slice(0, 12)}` : base;
}

// A single physical product shows up as several HID "collections" (interfaces).
// Group them by vendor+product+serial (or container, see keyOf) so the rest of the app deals with
// one logical device that has several usage-page "channels" underneath it.
async function listLogicalDevices() {
  const raw = await HID.devicesAsync();
  const known = await containersOf(raw.filter((info) => !info.serialNumber).map((info) => info.path));
  return ultimate24g.describe(groupDevices(raw, (path) => known.get(path) || null));
}

function groupDevices(raw, containerOf) {
  const groups = new Map();
  const withSerial = new Set(raw.filter((info) => info.serialNumber).map((info) => `${info.vendorId}:${info.productId}:`));

  for (const info of raw) {
    const key = keyOf(info, containerOf, withSerial);
    if (!groups.has(key)) {
      groups.set(key, {
        id: key,
        vendorId: info.vendorId,
        productId: info.productId,
        product: ((info.product || '').trim() || fallbackName(info)).replace(/_/g, ' '),
        manufacturer: info.manufacturer || '',
        serialNumber: info.serialNumber || '',
        channels: [],
      });
    }
    groups.get(key).channels.push({
      path: info.path,
      usagePage: info.usagePage,
      usage: info.usage,
      interface: info.interface,
    });
  }

  shareSerialless(groups);
  return Array.from(groups.values());
}

// Windows sometimes fails to read the serial number on one collection of a device and not on the
// others, so that collection lands in a group of its own, with no serial. Issue #536: a Razer
// DeathAdder V2 X HyperSpeed's group had every collection but the mouse one, the only one Razer's
// request goes to. When exactly one group of the same device has a serial, it gets the serialless
// group's collections too. The serialless group stays, so a card made from it keeps working.
function shareSerialless(groups) {
  const all = Array.from(groups.values());
  for (const bare of all.filter((g) => !g.serialNumber)) {
    const named = all.filter((g) => g !== bare && g.serialNumber && g.vendorId === bare.vendorId && g.productId === bare.productId);
    if (named.length !== 1) continue;
    const [into] = named;
    const has = (c) => into.channels.some((o) => o.path === c.path
      || (o.usagePage === c.usagePage && o.usage === c.usage && o.interface === c.interface));
    for (const c of bare.channels) if (!has(c)) into.channels.push({ ...c });
  }
}

// Several collections can share a usage page (a mouse has keyboard, mouse and system-control
// collections on page 0x01), so match on usage as well when it's known. Profiles saved before
// usage was recorded fall back to the first collection on the page.
function findChannel(logicalDevice, usagePage, usage) {
  const onPage = logicalDevice.channels.filter((c) => c.usagePage === usagePage);
  return onPage.find((c) => c.usage === usage) || onPage[0];
}

module.exports = { fallbackName, listLogicalDevices, groupDevices, parseContainers, instanceOfPath, findChannel, shareSerialless };

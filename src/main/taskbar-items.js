// What the taskbar readout shows, worked out from the tray's device list. Free of Electron, so it
// can be tested.
const { deviceIconName } = require('../renderer/icons');

// A sleeping mouse or a headset that misses one poll drops out for a moment. It keeps its place for
// this long, so the readout doesn't jump.
const HOLD_MS = 90 * 1000;
const DRAWN = new Set(['mouse', 'keyboard', 'headset', 'controller']); // the icons the strip has

function kindOf(d) {
  let kind = deviceIconName(d);
  // The name the user gave it can tell what the product name ("USB Receiver") doesn't.
  if (kind === 'plug') kind = deviceIconName({ product: d.name });
  if (kind === 'plug' && /pro x 2 lightspeed/i.test(d.product || '')) kind = 'headset';
  return DRAWN.has(kind) ? kind : 'battery';
}

const connected = (d) => !d.offline && d.capacity != null;

// devices: tray.list() (the cards' order, each with its id).
function toItems(devices, { threshold, tr }) {
  return devices.filter(connected).map((d) => {
    const status = d.charging ? tr(`Charging, ${d.capacity}%`) : `${d.capacity}%`;
    return {
      id: d.id,
      kind: kindOf(d),
      percent: d.capacity,
      charging: !!d.charging,
      low: !d.charging && d.capacity <= threshold,
      title: `${d.name}: ${status}`,
    };
  });
}

// The items to show now, keeping ones that have just gone offline where they were. A device that is
// no longer listed at all (removed or hidden) goes at once.
function hold(shown, devices, opts, now = Date.now()) {
  const result = toItems(devices, opts).map((i) => ({ ...i, seen: now }));
  const listed = new Set(devices.map((d) => d.id));
  shown.forEach((old, at) => {
    if (listed.has(old.id) && !result.some((i) => i.id === old.id) && now - old.seen <= HOLD_MS) {
      result.splice(Math.min(at, result.length), 0, old);
    }
  });
  return result;
}

module.exports = { toItems, hold, HOLD_MS };

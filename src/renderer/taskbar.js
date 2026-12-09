// Fills the taskbar strip: one chip per device — icon and battery percent, toned like the flyout's
// rows — shrunk to a single line. The strip reports the size it needs after every render so the
// window can be sized to it; a click anywhere on the strip opens the app.
const strip = document.getElementById('strip');
const MAX_CHIPS = 8; // beyond this the strip ends in a "+N" chip that opens the app

function chip(d) {
  const off = d.offline || d.capacity == null;
  const known = d.capacity != null;
  const el = document.createElement('button');
  el.className = off ? 'chip off' : 'chip';
  if (!off && !d.charging) el.dataset.tone = d.capacity <= 10 ? 'bad' : d.capacity <= 20 ? 'warn' : 'ok';
  const icon = document.createElement('span');
  icon.className = 'icon';
  icon.innerHTML = iconSvg(deviceIconName(d), 15);
  const pct = document.createElement('span');
  pct.className = 'pct';
  pct.textContent = known ? `${d.capacity}%` : 'Off';
  el.append(icon, pct);
  if (d.charging && !off) {
    const bolt = document.createElement('span');
    bolt.className = 'bolt';
    bolt.innerHTML = iconSvg('flash', 11);
    el.append(bolt);
  }
  // Why it's greyed out. Only the reason, an existing translated text: the number is beside it.
  if (off && known) el.title = d.offLabel || 'Not connected';
  el.addEventListener('click', () => window.batteryHub.taskbarOpenApp());
  return el;
}

function reportSize() {
  const r = strip.getBoundingClientRect();
  window.batteryHub.taskbarSize({ w: Math.ceil(r.width), h: Math.ceil(r.height) });
}

function render(items) {
  const chips = items.slice(0, MAX_CHIPS).map(chip);
  if (items.length > MAX_CHIPS) {
    const more = document.createElement('button');
    more.className = 'chip more';
    more.textContent = `+${items.length - MAX_CHIPS}`;
    more.addEventListener('click', () => window.batteryHub.taskbarOpenApp());
    chips.push(more);
  }
  strip.replaceChildren(...chips);
  reportSize();
}

// A taskbar at the left or right edge makes the window tall and narrow; the chips stack then.
function orient() {
  document.body.classList.toggle('vertical', window.innerHeight > window.innerWidth);
  reportSize();
}
window.addEventListener('resize', orient);

window.batteryHub.onTaskbarData(render);
window.batteryHub.getTaskbarData().then(render);
orient();
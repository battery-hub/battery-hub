// The new design's additions to the shared pages (src/renderer stays the Electron app's own; this
// runs before them, like theme.js, and hooks in once they have loaded). Styles in rust/app/ui.
//
// 1. The Bluetooth mark (Figma "Device card" property "Bluetooth"; the details panel head): a
//    Lucide "bluetooth" rune after the name, only when the device's reading really came over
//    Bluetooth. The app says so in the device's `bluetooth` field (hub-core; never a guess).
// 2. The history chart colored by level, like the ring: up to 20% state-bad, up to 45% state-warn,
//    above that state-ok, and the charging green while charging. The line is split exactly where
//    it crosses 45% and 20%; each piece has its own path and an area down to 0% in the same color
//    at 16%. The "now" dot (and the hover dot) take the color of their point.
// 3. The card's name is one line ending in "…" when long (styles.css); its full name is the tooltip.
// 4. The card's ring is painted by styles.css (smooth on the GPU, unlike the page's dashed SVG
//    stroke): this gives it the level (--ring-p) and color (--ring-color) of each reading, the same
//    colors the page gives its SVG ring.
// 5. The sidebar (Figma 12:79) starts closed; it opens after the pointer rests on it 120 ms or
//    when keyboard focus moves into it, and closes 250 ms after the pointer leaves (or when
//    keyboard focus leaves). Its look and slide are in styles.css (.sidebar.open).
(() => {
  const SVG = 'http://www.w3.org/2000/svg';
  const LOW = 20;
  const MID = 45;

  // ---------- Bluetooth mark ----------

  const rune = (size) => {
    const svg = document.createElementNS(SVG, 'svg');
    svg.setAttribute('class', 'bt-rune');
    svg.setAttribute('width', String(size));
    svg.setAttribute('height', String(size));
    svg.setAttribute('viewBox', '0 0 24 24');
    svg.setAttribute('aria-hidden', 'true');
    const path = document.createElementNS(SVG, 'path');
    path.setAttribute('d', 'm7 7 10 10-5 5V2l5 5L7 17');
    svg.appendChild(path);
    return svg;
  };

  const overBluetooth = (dev) => !!(dev && dev.bluetooth === true);

  // The card's Name row: icon, name, then the rune (14 px, 8 px gap).
  function markCard(card, dev) {
    const row = card && card.el && card.el.querySelector('.card-title');
    if (!row) return;
    let mark = row.querySelector('.bt-mark');
    if (overBluetooth(dev)) {
      if (!mark) {
        mark = document.createElement('span');
        mark.className = 'bt-mark';
        mark.title = 'Bluetooth';
        mark.appendChild(rune(14));
        row.appendChild(mark);
      }
    } else if (mark) {
      mark.remove();
    }
  }

  // The details panel head: "Sony · [12 px rune] Bluetooth", all muted, 6 px gaps.
  function markDetail(dev) {
    const line = document.getElementById('detail-maker');
    if (!line) return;
    const bt = overBluetooth(dev);
    line.classList.toggle('bt-line', bt);
    if (!bt) return;
    const maker = (dev.manufacturer || '').trim();
    const parts = [];
    if (maker) {
      const name = document.createElement('span');
      name.textContent = maker;
      parts.push(name);
      const dot = document.createElement('span');
      dot.className = 'bt-sep';
      dot.textContent = '·';
      parts.push(dot);
    }
    const word = document.createElement('span');
    word.className = 'bt-word';
    word.setAttribute('data-no-translate', '');
    word.textContent = 'Bluetooth';
    parts.push(rune(12), word);
    line.replaceChildren(...parts);
  }

  // The full name as the name's tooltip (the card shows one line).
  function nameTooltip(card) {
    const name = card && card.el && card.el.querySelector('.device-name');
    if (name && name.title !== name.textContent) name.title = name.textContent;
  }

  // The ring's level and color, as the page draws its own: offline grey, charging green+, else by
  // level (the page's own color for it); nothing drawn without a level.
  function paintRing(card, dev) {
    const wrap = card && card.gaugeWrap;
    if (!wrap) return;
    const reading = dev && dev.lastReading;
    const pct = reading && typeof reading.capacity === 'number' ? Math.max(0, Math.min(100, reading.capacity)) : 0;
    const offline = !!dev && dev.online === false;
    const charging = !!(reading && reading.charging) && !offline;
    let color = 'var(--color-line-2)';
    if (pct > 0) {
      if (offline) color = 'var(--color-placeholder)';
      else if (charging) color = 'var(--color-state-ok-plus)';
      else color = (card.gaugeFill && card.gaugeFill.style.stroke) || (pct <= LOW ? 'var(--color-state-bad)' : pct <= MID ? 'var(--color-state-warn)' : 'var(--color-state-ok)');
    }
    wrap.style.setProperty('--ring-p', String(pct));
    wrap.style.setProperty('--ring-color', color);
  }

  // ---------- chart colored by level ----------

  const bandOf = (c, charging) => (charging ? 'charge' : c <= LOW ? 'bad' : c <= MID ? 'warn' : 'ok');

  // The line from a to b cut where it crosses 45% and 20%, as [from, to, band] pieces. A stretch
  // is charging only when both its readings were charging and the level didn't fall; any other
  // stretch (a drain, or the jump across a time with no readings) follows its level.
  function cuts(a, b) {
    if (a.ch && b.ch && b.c >= a.c) return [[a, b, 'charge']];
    const stops = [a];
    const lo = Math.min(a.c, b.c);
    const hi = Math.max(a.c, b.c);
    const levels = a.c > b.c ? [MID, LOW] : [LOW, MID];
    for (const level of levels) {
      if (level > lo && level < hi) {
        const t = (level - a.c) / (b.c - a.c);
        stops.push({ x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t, c: level });
      }
    }
    stops.push(b);
    const out = [];
    for (let i = 0; i + 1 < stops.length; i++) {
      const p = stops[i];
      const q = stops[i + 1];
      out.push([p, q, bandOf((p.c + q.c) / 2, false)]);
    }
    return out;
  }

  // Consecutive cuts of one band joined into one piece: { band, pts: [{x, y}] }.
  function pieces(points) {
    const list = [];
    for (let i = 0; i + 1 < points.length; i++) {
      for (const [p, q, band] of cuts(points[i], points[i + 1])) {
        const last = list[list.length - 1];
        if (last && last.band === band) last.pts.push(q);
        else list.push({ band, pts: [p, q] });
      }
    }
    return list;
  }

  const fixed = (n) => Number(n).toFixed(1);

  function colorChart() {
    if (typeof detail === 'undefined' || typeof CHART_PAD === 'undefined') return;
    const box = document.getElementById('detail-chart');
    const svg = box && box.querySelector('svg');
    const points = detail.points || [];
    if (!svg || points.length < 2) return;
    const now = svg.querySelector('.chart-now');
    const baseY = CHART_HEIGHT - CHART_PAD.bottom; // the 0% line
    for (const piece of pieces(points)) {
      const d = piece.pts.map((p, i) => `${i ? 'L' : 'M'}${fixed(p.x)} ${fixed(p.y)}`).join(' ');
      const first = piece.pts[0];
      const last = piece.pts[piece.pts.length - 1];
      const area = document.createElementNS(SVG, 'path');
      area.setAttribute('class', `chart-band-area ${piece.band}`);
      area.setAttribute('d', `${d} L${fixed(last.x)} ${fixed(baseY)} L${fixed(first.x)} ${fixed(baseY)} Z`);
      const line = document.createElementNS(SVG, 'path');
      line.setAttribute('class', `chart-band-line ${piece.band}`);
      line.setAttribute('d', d);
      svg.insertBefore(area, now);
      svg.insertBefore(line, now);
    }
    // The single neutral line and area are replaced by the pieces.
    for (const el of svg.querySelectorAll('.chart-area, .chart-line')) el.remove();
    const end = points[points.length - 1];
    if (now) now.setAttribute('class', `chart-now ${bandOf(end.c, end.ch)}`);
  }

  function colorHoverDot(index) {
    if (typeof detail === 'undefined') return;
    const p = detail.points[index];
    const dot = document.getElementById('chart-dot');
    if (p && dot) dot.setAttribute('class', `chart-dot ${bandOf(p.c, p.ch)}`);
  }

  // ---------- sidebar: closed, open while hovered or holding keyboard focus ----------

  const OPEN_AFTER_MS = 120;
  const CLOSE_AFTER_MS = 250;

  function sidebarHover() {
    const bar = document.querySelector('.sidebar');
    if (!bar || bar.dataset.design) return;
    bar.dataset.design = '1';
    let hovered = false;
    let keyboard = false;
    let timer = 0;
    const later = (open, ms) => {
      clearTimeout(timer);
      timer = setTimeout(() => bar.classList.toggle('open', open), ms);
    };
    bar.addEventListener('pointerenter', () => {
      hovered = true;
      if (bar.classList.contains('open')) clearTimeout(timer);
      else later(true, OPEN_AFTER_MS); // a quick pass never opens it
    });
    bar.addEventListener('pointerleave', () => {
      hovered = false;
      if (keyboard) return;
      if (bar.classList.contains('open')) later(false, CLOSE_AFTER_MS);
      else clearTimeout(timer);
    });
    // Keyboard focus only: a mouse click focuses the button too, and must not keep it open.
    bar.addEventListener('focusin', (e) => {
      if (!e.target.matches(':focus-visible')) return;
      keyboard = true;
      clearTimeout(timer);
      bar.classList.add('open');
    });
    bar.addEventListener('focusout', (e) => {
      if (bar.contains(e.relatedTarget)) return;
      keyboard = false;
      if (!hovered) {
        clearTimeout(timer);
        bar.classList.remove('open');
      }
    });
  }

  // ---------- hooks ----------

  // Wraps a page function (a global function declaration, called by name, so the page's own
  // calls reach the wrapper). Leaves the page alone if the function is not there.
  const wrap = (name, after) => {
    const original = window[name];
    if (typeof original !== 'function' || original.__design) return false;
    const wrapped = function (...args) {
      const result = original.apply(this, args);
      try { after(args, result); } catch (e) { console.error(`design.js ${name}:`, e); }
      return result;
    };
    wrapped.__design = true;
    window[name] = wrapped;
    return true;
  };

  const install = () => {
    sidebarHover();
    wrap('applyReading', ([card, dev]) => {
      markCard(card, dev);
      nameTooltip(card);
      paintRing(card, dev);
    });
    wrap('renderDetail', () => {
      if (typeof detail !== 'undefined' && typeof state !== 'undefined') markDetail(state.saved[detail.id]);
    });
    wrap('renderChart', () => colorChart());
    wrap('showPoint', ([index]) => colorHoverDot(index));
    // Anything drawn before the hooks were in place.
    if (typeof state !== 'undefined' && state.cardEls) {
      for (const [id, card] of state.cardEls) {
        markCard(card, state.saved[id]);
        nameTooltip(card);
        paintRing(card, state.saved[id]);
      }
    }
  };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', install);
  else install();
})();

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
// 5. No sidebar (the user's choice, 2026-12-05): Devices is the app's one page, so the page's
//    sidebar is hidden (styles.css) and its two other pages are reached from the Devices header.
// 6. Add device (with its Set up page) and Settings are used now and then, so they open as a
//    pop-up over the Devices page instead of replacing it (the user's choice). The three pages
//    move into one dialog panel; the page's own switchView still picks which one shows, so every
//    way in (the Devices header buttons, the card menu's Set up, the reply notification) and every way out (adding a
//    device goes back to Devices) works as before. Styles in styles.css ("pop-up").
// 7. The Devices page's header holds [+ Add device] [Refresh] [gear]: the gear (Settings) is an
//    icon with a tooltip; both open the same pop-ups.
// 8. The window's width settles on whole cards (the user's choice, 2026-12-06; window_snap.rs): the
//    app is told the cards' size and gap (styles.css --card-size / --card-gap, smaller when
//    compact) and how much of the window's width isn't the cards' row, once the settings are in
//    (so a compact window isn't sent the detailed numbers first) and whenever the density or the
//    window's scale changes them.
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

  // ---------- Add device, Set up and Settings in a pop-up over Devices ----------

  // The pages that open in the pop-up (Set up is part of Add device); Devices stays the page underneath.
  const POPUP_PAGES = { discover: 'discover', calibrate: 'discover', settings: 'settings' };
  const CLOSE_MS = 160; // the panel's way out in styles.css is 150 ms
  const TABBABLE = 'button, [href], input, select, textarea, [tabindex]';
  const popup = {
    layer: null, scrim: null, panel: null, scroller: null, close: null, open: false, page: null, opener: null, inert: [], timer: 0,
    gen: 0, // counts each opening and each page change, so a late answer knows the page it came from has gone
    lastHeight: 0, heightAnim: null,
  };
  let lateAdd = false; // the device just added came from a pop-up page the user has since left

  const reducedMotion = () => document.body.classList.contains('reduce-motion')
    || (window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches);


  // The dialog's title is the visible heading of the page it shows.
  const titleOf = (page) => {
    const heading = document.querySelector(`#view-${page} .view-header h1`);
    if (!heading) return null;
    if (!heading.id) heading.id = `popup-title-${page}`;
    return heading.id;
  };

  // The X: the details panel's own close button (same picture). Its name is "Close" and the page's
  // title ("Close Settings"), so a screen reader tells it apart from the window's own Close.
  function closeButton() {
    const btn = document.createElement('button');
    btn.className = 'wc-btn popup-close';
    btn.id = 'popup-close';
    btn.title = 'Close';
    btn.setAttribute('aria-label', 'Close');
    const svg = document.createElementNS(SVG, 'svg');
    svg.setAttribute('width', '10');
    svg.setAttribute('height', '10');
    svg.setAttribute('viewBox', '0 0 10 10');
    svg.setAttribute('aria-hidden', 'true');
    const path = document.createElementNS(SVG, 'path');
    path.setAttribute('d', 'M1.5 1.5 L8.5 8.5 M8.5 1.5 L1.5 8.5');
    path.setAttribute('stroke-width', '1.1');
    path.setAttribute('stroke-linecap', 'round');
    svg.appendChild(path);
    btn.appendChild(svg);
    btn.addEventListener('click', () => closePopup());
    return btn;
  }

  // The layer (scrim + panel) goes inside the body under the title bar, so the title bar is never
  // covered; the three pages move from the content area into the panel's scrolling body.
  function buildPopup() {
    const host = document.querySelector('.body');
    const pages = ['discover', 'calibrate', 'settings'].map((page) => document.getElementById(`view-${page}`));
    if (!host || pages.some((page) => !page) || document.getElementById('popup')) return false;
    const layer = document.createElement('div');
    layer.className = 'popup-layer';
    layer.id = 'popup';
    layer.hidden = true;
    const scrim = document.createElement('div');
    scrim.className = 'popup-scrim';
    const panel = document.createElement('div');
    panel.className = 'popup-panel';
    panel.setAttribute('role', 'dialog');
    panel.setAttribute('aria-modal', 'true');
    panel.tabIndex = -1;
    const scroller = document.createElement('div');
    scroller.className = 'popup-body';
    scroller.append(...pages);
    // The X first: drawn at the top end, it is also the first tab stop.
    const close = closeButton();
    panel.append(close, scroller);
    layer.append(scrim, panel);
    host.appendChild(layer);
    Object.assign(popup, { layer, scrim, panel, scroller, close });

    // A click on the scrim closes; one that only ends there (a drag out of the panel) does not.
    // Pressing the scrim leaves focus where it is (in the panel), even if the press ends inside.
    let pressedScrim = false;
    layer.addEventListener('pointerdown', (e) => { pressedScrim = e.target === scrim; });
    scrim.addEventListener('mousedown', (e) => e.preventDefault());
    scrim.addEventListener('click', () => {
      if (pressedScrim) closePopup();
      pressedScrim = false;
    });
    // A line under the header while the page is scrolled under it.
    scroller.addEventListener('scroll', () => panel.classList.toggle('scrolled', scroller.scrollTop > 0), { passive: true });
    easeHeight();
    return true;
  }

  // The panel is as tall as its page, so a page change (Add device -> Set up and back), the device
  // list arriving or scan results growing would make it jump; it eases to the new height instead
  // (180 ms, the panel's own entrance timing). Not on opening, not while the window itself is
  // resized, none with reduced motion.
  function easeHeight() {
    if (typeof ResizeObserver !== 'function' || typeof popup.panel.animate !== 'function') return;
    const { panel, scroller } = popup;
    let windowSize = '';
    // While a page that fits eases taller, the panel is briefly shorter than it: no scroll bar
    // then, or it would come and go and narrow the page for a moment.
    const settle = () => { scroller.style.overflowY = ''; };
    const observer = new ResizeObserver(() => {
      const running = popup.heightAnim;
      const from = running ? panel.offsetHeight : popup.lastHeight; // mid-ease: the height drawn now
      if (running) running.cancel();
      popup.heightAnim = null;
      settle();
      const to = panel.offsetHeight;
      popup.lastHeight = to;
      const size = `${window.innerWidth}x${window.innerHeight}`;
      const resized = size !== windowSize;
      windowSize = size;
      if (!popup.open || resized || !from || !to || Math.abs(to - from) < 2 || reducedMotion()) return;
      if (scroller.scrollHeight <= scroller.clientHeight) scroller.style.overflowY = 'hidden';
      const anim = panel.animate([{ height: `${from}px` }, { height: `${to}px` }], { duration: 180, easing: 'cubic-bezier(0.2, 0, 0, 1)' });
      popup.heightAnim = anim;
      anim.onfinish = () => {
        if (popup.heightAnim !== anim) return;
        popup.heightAnim = null;
        settle();
      };
    });
    for (const view of popup.scroller.children) observer.observe(view);
  }

  // The panel's tab stops in order: only what is shown (the hidden pages' controls don't count).
  const tabStops = () => [...popup.panel.querySelectorAll(TABBABLE)]
    .filter((el) => el.tabIndex >= 0 && !el.disabled && el.getClientRects().length > 0);

  // Esc closes; Tab and Shift+Tab go round inside the panel. Ahead of the page's own keys (the
  // details panel's Esc must not close it too when the pop-up is over it).
  function popupKeys(e) {
    if (!popup.open || e.isComposing) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopImmediatePropagation();
      closePopup();
      return;
    }
    if (e.key !== 'Tab') return;
    const stops = tabStops();
    const at = document.activeElement;
    const inside = popup.panel.contains(at) && at !== popup.panel;
    if (!stops.length) {
      e.preventDefault();
      popup.panel.focus({ preventScroll: true });
    } else if (e.shiftKey && (!inside || at === stops[0])) {
      e.preventDefault();
      stops[stops.length - 1].focus();
    } else if (!e.shiftKey && (!inside || at === stops[stops.length - 1])) {
      e.preventDefault();
      stops[0].focus();
    }
  }

  // Where focus goes back to: the opener, or the nearest shown control holding it (a card menu's
  // Set up is hidden with its menu, so its card).
  function returnTarget(el) {
    for (let node = el; node && node !== document.body; node = node.parentElement) {
      if (node.isConnected && node.tabIndex >= 0 && !node.disabled && node.getClientRects().length > 0) return node;
    }
    return null;
  }

  function openPopup() {
    clearTimeout(popup.timer);
    const at = document.activeElement;
    popup.opener = at && at !== document.body && !popup.layer.contains(at) ? at : null;
    popup.open = true;
    // Everything else in the body (Devices, a details panel) is out of reach meanwhile.
    popup.inert = [...popup.layer.parentElement.children].filter((el) => el !== popup.layer && !el.inert);
    for (const el of popup.inert) el.inert = true;
    popup.gen += 1;
    if (popup.layer.hidden) popup.lastHeight = 0; // its first height is not a change to ease
    popup.layer.inert = false;
    popup.layer.classList.remove('closing');
    popup.layer.hidden = false;
    popup.scroller.scrollTop = 0;
    popup.panel.classList.remove('scrolled');
    popup.panel.focus({ preventScroll: true });
  }

  // A scan still running on the Set up page is stopped with its own Cancel button (its real cancel
  // path: the back end stops reading and nothing from it is shown or reported), so no scan keeps
  // the device busy behind a closed pop-up or lands later in another device's Set up page. Done
  // when the pop-up closes and whenever Set up gives way to another page in it (its back arrow,
  // or a reply notification opening Settings): the scan's results have nowhere to show then.
  // The Cancel button is there and enabled only while a scan runs.
  function stopScan() {
    const cancel = document.getElementById('cancel-capture-btn');
    if (cancel && !cancel.disabled && popup.panel.contains(cancel)) cancel.click();
  }

  // After a page change inside the pop-up, focus goes to the new page's title, so a screen reader
  // reads where the user is and Tab goes on from the top of the page. Back from Set up, it then
  // moves to that device's Set up button once the list is drawn again (refreshDiscover is async).
  function focusPage(view, product) {
    const heading = document.querySelector(`#view-${view} .view-header h1`);
    if (!heading) { popup.panel.focus({ preventScroll: true }); return; }
    heading.tabIndex = -1;
    heading.focus({ preventScroll: true });
    const list = document.getElementById('discover-list');
    if (!product || !list) return;
    const observer = new MutationObserver(() => {
      const row = [...list.querySelectorAll('.list-item')]
        .find((item) => (item.querySelector('[data-no-translate]') || {}).textContent === product);
      const btn = row && row.querySelector('button');
      if (!btn) return;
      stop();
      if (document.activeElement === heading && popup.open) btn.focus();
    });
    const timer = setTimeout(() => stop(), 3000);
    const stop = () => { observer.disconnect(); clearTimeout(timer); };
    observer.observe(list, { childList: true });
  }

  function closePopup() {
    if (!popup.open) return;
    stopScan();
    popup.open = false;
    for (const el of popup.inert) el.inert = false;
    popup.inert = [];
    if (typeof state !== 'undefined') state.view = 'dashboard';
    const back = returnTarget(popup.opener);
    popup.opener = null;
    popup.layer.inert = true; // nothing in it takes focus or clicks on the way out
    const done = () => {
      popup.layer.hidden = true;
      popup.layer.classList.remove('closing');
    };
    if (reducedMotion()) done();
    else {
      popup.layer.classList.add('closing');
      popup.timer = setTimeout(done, CLOSE_MS);
    }
    if (back) back.focus({ preventScroll: true });
  }

  // Adding a device waits on the back end, then app.js switches to Devices, which closes the
  // pop-up. Notes whether the page the add came from is still the one showing (same opening, same
  // page); the flag lasts only until app.js's next step has run.
  function lateAdds() {
    const hub = window.batteryHub;
    if (!hub || typeof hub.addDevice !== 'function' || hub.addDevice.__popup) return;
    const add = hub.addDevice;
    const wrapped = async function (...args) {
      const gen = popup.open ? popup.gen : -1;
      try {
        return await add.apply(this, args);
      } finally {
        lateAdd = popup.open && popup.gen !== gen;
        setTimeout(() => { lateAdd = false; }, 0);
      }
    };
    wrapped.__popup = true;
    hub.addDevice = wrapped;
  }

  // switchView (app.js) still shows the pages; this keeps Devices under the pop-up. Pop-up pages
  // open the pop-up (or change the page in it); any other page (Devices, as after adding a
  // device) closes it first, and the page's own switch then refreshes Devices.
  function popupNavigation() {
    const original = window.switchView;
    if (typeof original !== 'function' || original.__popup || !buildPopup()) return;
    window.addEventListener('keydown', popupKeys, true);
    lateAdds();
    const devices = document.getElementById('view-dashboard');
    const wrapped = function (view, ...rest) {
      if (!(view in POPUP_PAGES)) {
        // A slow add answering after the user left its page (closed the pop-up and opened it again,
        // or went on to Settings): app.js's switch to Devices would close the pop-up they are in
        // now. Devices (and the Add device list, if that is what shows) take the new device
        // under it instead.
        if (view === 'dashboard' && lateAdd && popup.open) {
          lateAdd = false;
          if (typeof refreshDashboard === 'function') refreshDashboard();
          if (popup.page === 'discover' && typeof refreshDiscover === 'function') refreshDiscover();
          return undefined;
        }
        const fading = popup.open ? popup.page : null;
        closePopup();
        const result = original.call(this, view, ...rest);
        // The page stays drawn in the panel while it fades out.
        if (fading && !popup.layer.hidden) document.getElementById(`view-${fading}`).classList.add('active');
        return result;
      }
      const wasOpen = popup.open;
      const from = popup.page;
      const changed = from !== view;
      if (wasOpen && from === 'calibrate' && changed) stopScan();
      // The panel's own entrance is the page's: no second slide inside it. A page changed inside
      // the open panel (Add device -> Set up and back) keeps the page's slide.
      popup.layer.classList.toggle('fresh', !wasOpen);
      // Which device's Set up is left: app.js forgets it with the page.
      const product = from === 'calibrate' && view === 'discover' && typeof state !== 'undefined'
        && state.calibration && state.calibration.product;
      const result = original.call(this, view, ...rest);
      if (devices) devices.classList.add('active');
      popup.page = view;
      const title = titleOf(view);
      if (title) {
        popup.panel.setAttribute('aria-labelledby', title);
        popup.close.setAttribute('aria-labelledby', `${popup.close.id} ${title}`);
      }
      if (!wasOpen) openPopup();
      else if (changed) {
        popup.gen += 1;
        popup.scroller.scrollTop = 0;
        // The control that changed the page is hidden with its page: focus goes to the new one.
        if (!document.getElementById(`view-${view}`).contains(document.activeElement)) focusPage(view, product);
      }
      return result;
    };
    wrapped.__popup = true;
    window.switchView = wrapped;
  }

  // ---------- Add device and Settings buttons on the Devices page ----------

  // [+ Add device] [Refresh] [gear] at the header's end, in the Refresh button's own style (the
  // order of the mockup the user picked). The gear has no label: its tooltip and accessible name
  // say Settings (i18n.js translates title and aria-label).
  function devicesButtons() {
    const refresh = document.getElementById('refresh-btn');
    const header = refresh && refresh.parentElement;
    if (!header || header.querySelector('.header-actions') || typeof iconSvg !== 'function') return;
    const button = (icon, label, view, iconOnly) => {
      const btn = document.createElement('button');
      btn.className = iconOnly ? 'btn btn-ghost btn-icon' : 'btn btn-ghost';
      btn.dataset.opens = view;
      btn.innerHTML = iconSvg(icon, 16);
      if (iconOnly) {
        btn.title = label;
        btn.setAttribute('aria-label', label);
      } else {
        const text = document.createElement('span');
        text.textContent = label;
        btn.appendChild(text);
      }
      btn.addEventListener('click', () => window.switchView(view));
      return btn;
    };
    const group = document.createElement('div');
    group.className = 'header-actions';
    refresh.replaceWith(group);
    group.append(button('add', 'Add device', 'discover'), refresh, button('settings', 'Settings', 'settings', true));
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

  // ---------- the window snaps to whole cards ----------

  let lastGrid = '';
  // app.js applies the settings (the density among them) once they have loaded.
  let settingsIn = false;
  const reportGrid = () => {
    const tauri = window.__TAURI__;
    const content = document.querySelector('.content');
    if (!settingsIn || !tauri || !tauri.core || !content) return;
    const page = getComputedStyle(document.body);
    const card = parseFloat(page.getPropertyValue('--card-size'));
    const gap = parseFloat(page.getPropertyValue('--card-gap'));
    // The row is as wide as the content area's inside (its scrollbar's space is always kept:
    // styles.css), measured on an empty, invisible line there: in fractions of a pixel, as the
    // window is at 125% and the like, and whichever page is showing.
    let probe = content.querySelector(':scope > .grid-probe');
    if (!probe) {
      probe = document.createElement('div');
      probe.className = 'grid-probe';
      probe.setAttribute('aria-hidden', 'true');
      probe.style.cssText = 'display:block;height:0;margin:0;padding:0;border:0;visibility:hidden;pointer-events:none';
      content.appendChild(probe);
    }
    const inside = probe.getBoundingClientRect().width;
    const chrome = document.documentElement.getBoundingClientRect().width - inside;
    if (![card, gap, chrome].every(Number.isFinite) || card <= 0 || inside <= 0) return;
    // As the app keeps them (window_snap.rs Grid::checked): to a quarter pixel, the margins up.
    const key = [Math.round(card * 4), Math.round(gap * 4), Math.ceil(chrome * 4 - 1e-6)].join(' ');
    if (key === lastGrid) return;
    lastGrid = key;
    tauri.core.invoke('window_grid', { card, gap, chrome }).catch(() => {});
  };
  const snapGrid = () => {
    if (!wrap('applyClientSettings', () => { settingsIn = true; reportGrid(); })) settingsIn = true;
    // Already applied before these hooks were in place.
    if (typeof currentSettings !== 'undefined' && 'density' in currentSettings) settingsIn = true;
    reportGrid();
    // app.js sets body.density-compact from the settings.
    new MutationObserver(reportGrid).observe(document.body, { attributes: true, attributeFilter: ['class'] });
    window.addEventListener('load', reportGrid);
    // At another scale (the window moved to another screen, or the screen's scale changed) the
    // border and the scrollbar can come out a fraction wider or narrower (whole screen pixels).
    window.addEventListener('resize', reportGrid);
    const watchScale = () => {
      matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`).addEventListener('change', () => { reportGrid(); watchScale(); }, { once: true });
    };
    watchScale();
  };

  const install = () => {
    snapGrid();
    popupNavigation();
    devicesButtons();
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

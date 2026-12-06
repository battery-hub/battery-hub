// The Rust app's title bar, as the new design draws it (Figma "Title bar" 3:93): the "Rust" tag
// next to the name in the preview and beta (so it can't be mixed up with the Electron app beside it;
// theme.rs flags_script sets window.__BATTERY_HUB_PREVIEW__), and the three window buttons
// as 16 px stroked icons. The page's own minimize and close keep their buttons (and handlers);
// only their pictures change. Maximize is added between them (the window already maximizes on a
// title-bar double-click). Styles are in rust/app/ui/styles.css.
(() => {
  // The acrylic ("frosted glass") window, Windows 11 only (main.rs frosted()): the page then
  // paints its surfaces partly see-through (html.frosted in styles.css). Set as early as the
  // page's root element exists, so it never shows the opaque colors first.
  // Windows paints a solid color in place of the acrylic while the window isn't active, and all
  // the time while Settings > Personalization > Colors > Transparency effects is off. The page
  // then goes back to its solid colors (html.solid). WebView2 reports that switch as
  // prefers-reduced-transparency (Chromium reads the same EnableTransparency setting and follows
  // it while the app runs). Whether the window is active comes from the app (frost.rs, from the
  // window's own activation; WebView2's focus doesn't always follow it); until the app first says,
  // the page's own focus.
  if (window.__BATTERY_HUB_FROSTED__) {
    const reduced = window.matchMedia('(prefers-reduced-transparency: reduce)');
    let active = document.hasFocus();
    let fromApp = false;
    const mark = () => {
      const root = document.documentElement;
      if (!root) return false;
      root.classList.add('frosted');
      root.classList.toggle('solid', reduced.matches || !active);
      return true;
    };
    window.__batteryHubWindowActive = (isActive) => {
      fromApp = true;
      active = !!isActive;
      mark();
    };
    const ownFocus = () => {
      if (fromApp) return;
      active = document.hasFocus();
      mark();
    };
    if (!mark()) new MutationObserver((_, obs) => { if (mark()) obs.disconnect(); }).observe(document, { childList: true });
    window.addEventListener('focus', ownFocus);
    window.addEventListener('blur', ownFocus);
    reduced.addEventListener('change', mark);
  }
  const SVG = 'http://www.w3.org/2000/svg';
  // One 16x16 box per icon, stroked in the button's color, no fill.
  const icon = (shape, attrs) => {
    const svg = document.createElementNS(SVG, 'svg');
    svg.setAttribute('width', '16');
    svg.setAttribute('height', '16');
    svg.setAttribute('viewBox', '0 0 16 16');
    svg.setAttribute('aria-hidden', 'true');
    const el = document.createElementNS(SVG, shape);
    for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, v);
    el.setAttribute('fill', 'none');
    svg.appendChild(el);
    return svg;
  };
  const MINIMIZE = () => icon('line', { x1: '4', y1: '8', x2: '12', y2: '8', 'stroke-width': '1.2', 'stroke-linecap': 'round' });
  // 8x8 outside with a 1 px stroke inside: edges 4..12.
  const MAXIMIZE = () => icon('rect', { x: '4.5', y: '4.5', width: '7', height: '7', 'stroke-width': '1' });
  const CLOSE = () => icon('path', { d: 'M4.5 4.5 L11.5 11.5 M11.5 4.5 L4.5 11.5', 'stroke-width': '1.2', 'stroke-linecap': 'round' });

  const maximizeButton = () => {
    const btn = document.createElement('button');
    btn.className = 'wc-btn wc-max';
    btn.id = 'win-max';
    btn.title = 'Maximize';
    btn.tabIndex = -1;
    btn.appendChild(MAXIMIZE());
    btn.addEventListener('click', () => window.__TAURI__.core.invoke('window_toggle_maximize'));
    return btn;
  };
  const apply = () => {
    const title = document.querySelector('.titlebar-title');
    if (window.__BATTERY_HUB_PREVIEW__ && title && !title.querySelector('.rust-tag')) {
      const tag = document.createElement('span');
      tag.className = 'rust-tag';
      tag.textContent = 'Rust';
      title.appendChild(tag);
    }
    const min = document.getElementById('win-min');
    if (min && !min.dataset.design) {
      min.replaceChildren(MINIMIZE());
      min.dataset.design = '1';
    }
    const close = document.getElementById('win-close');
    if (close && !close.dataset.design) {
      close.replaceChildren(CLOSE());
      close.dataset.design = '1';
    }
    if (close && !document.getElementById('win-max')) close.before(maximizeButton());
  };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', apply);
  else apply();
})();

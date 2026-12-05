// The Rust app's title bar, as the new design draws it: the "Rust" tag next to the name (so it
// can't be mixed up with the Electron app), and a maximize button between minimize and close
// (the window already maximizes on a title-bar double-click). Styles are in rust/app/ui/styles.css.
(() => {
  const SVG = 'http://www.w3.org/2000/svg';
  const maximizeButton = () => {
    const btn = document.createElement('button');
    btn.className = 'wc-btn wc-max';
    btn.id = 'win-max';
    btn.title = 'Maximize';
    btn.tabIndex = -1;
    const svg = document.createElementNS(SVG, 'svg');
    svg.setAttribute('width', '16');
    svg.setAttribute('height', '16');
    svg.setAttribute('viewBox', '0 0 16 16');
    const rect = document.createElementNS(SVG, 'rect');
    rect.setAttribute('x', '4.5');
    rect.setAttribute('y', '4.5');
    rect.setAttribute('width', '7');
    rect.setAttribute('height', '7');
    rect.setAttribute('fill', 'none');
    rect.setAttribute('stroke-width', '1.2');
    svg.appendChild(rect);
    btn.appendChild(svg);
    btn.addEventListener('click', () => window.__TAURI__.core.invoke('window_toggle_maximize'));
    return btn;
  };
  const apply = () => {
    const title = document.querySelector('.titlebar-title');
    if (title && !title.querySelector('.rust-tag')) {
      const tag = document.createElement('span');
      tag.className = 'rust-tag';
      tag.textContent = 'Rust';
      title.appendChild(tag);
    }
    const close = document.getElementById('win-close');
    if (close && !document.getElementById('win-max')) close.before(maximizeButton());
  };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', apply);
  else apply();
})();

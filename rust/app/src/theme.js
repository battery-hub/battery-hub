// The Rust preview's "Rust" tag in the title bar (its styles are in theme.css).
(() => {
  const apply = () => {
    const title = document.querySelector('.titlebar-title');
    if (title && !title.querySelector('.rust-tag')) {
      const tag = document.createElement('span');
      tag.className = 'rust-tag';
      tag.textContent = 'Rust';
      title.appendChild(tag);
    }
  };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', apply);
  else apply();
})();

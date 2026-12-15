// The final app's welcome (the user's choice, 2026-12-15): the first time someone opens the final
// Battery Hub 3.0 (the build that replaces the Electron app; not the preview or the betas), a small
// pop-up says hello and offers the Buy Me a Coffee link, gently, the way WinRAR asks: one look, two
// buttons, centered. It never comes back once it is closed (the "Maybe later" button, the coffee
// button, Esc or a click beside it): the setting `welcomeSeen` remembers it. Until then it shows
// whenever the window opens, so a Battery Hub that starts in the tray still shows it the first time
// the window is opened. It uses the pop-up's styles (styles.css "welcome").
(() => {
  const COFFEE = 'https://buymeacoffee.com/batteryhub';
  const SEEN = 'welcomeSeen';

  const STRINGS = {
    en: {
      title: 'Welcome to Battery Hub 3.0',
      body: 'Battery Hub is free, with no ads and no account. If it has saved you from a dead mouse or headset, and if you’d like to say thanks, you can buy me a coffee.',
      note: 'Totally optional. Everything stays free either way.',
      coffee: 'Buy me a coffee',
      later: 'Maybe later',
    },
    he: {
      title: 'ברוכים הבאים ל־Battery Hub 3.0',
      body: 'Battery Hub חינמי, בלי פרסומות ובלי חשבון. אם הוא חסך לכם עכבר או אוזניות שנגמרה להם הסוללה, ואם אתם רוצים להגיד תודה, אפשר לקנות לי קפה.',
      note: 'לגמרי לא חובה. הכול נשאר חינמי בכל מקרה.',
      coffee: 'קנו לי קפה',
      later: 'אולי אחר כך',
    },
    ru: {
      title: 'Добро пожаловать в Battery Hub 3.0',
      body: 'Battery Hub бесплатный, без рекламы и без учётной записи. Если он выручил вас, когда у мыши или гарнитуры садилась батарея, и вы хотите сказать спасибо, можно угостить меня кофе.',
      note: 'Совсем не обязательно. Всё и так останется бесплатным.',
      coffee: 'Угостить кофе',
      later: 'Может, позже',
    },
    es: {
      title: 'Te damos la bienvenida a Battery Hub 3.0',
      body: 'Battery Hub es gratis, sin anuncios y sin cuenta. Si te ha salvado de quedarte sin batería en el ratón o los auriculares y quieres dar las gracias, puedes invitarme a un café.',
      note: 'Totalmente opcional. Todo sigue siendo gratis de todos modos.',
      coffee: 'Invítame a un café',
      later: 'Quizá más tarde',
    },
    zh: {
      title: '欢迎使用 Battery Hub 3.0',
      body: 'Battery Hub 免费，没有广告，也不需要账号。如果它帮你避免了鼠标或耳机突然没电，而你想说声谢谢，可以请我喝杯咖啡。',
      note: '完全自愿。无论如何，一切都保持免费。',
      coffee: '请我喝杯咖啡',
      later: '以后再说',
    },
    pt: {
      title: 'Boas-vindas ao Battery Hub 3.0',
      body: 'O Battery Hub é grátis, sem anúncios e sem conta. Se ele já te salvou de um mouse ou headset sem bateria e você quiser agradecer, pode me pagar um café.',
      note: 'Totalmente opcional. Tudo continua grátis de qualquer jeito.',
      coffee: 'Me pague um café',
      later: 'Talvez depois',
    },
  };

  const strings = () => {
    const lang = typeof window.bhLanguage === 'function' ? window.bhLanguage() : 'en';
    return STRINGS[lang] || STRINGS.en;
  };

  const ICON_COFFEE = '<svg viewBox="0 0 24 24" aria-hidden="true" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">'
    + '<path d="M10 2v2"/><path d="M14 2v2"/><path d="M6 2v2"/>'
    + '<path d="M16 8a1 1 0 0 1 1 1v8a4 4 0 0 1-4 4H7a4 4 0 0 1-4-4V9a1 1 0 0 1 1-1h14a4 4 0 1 1 0 8h-1"/></svg>';

  function show(host) {
    if (document.querySelector('.welcome-layer')) return;
    const s = strings();
    const layer = document.createElement('div');
    layer.className = 'popup-layer welcome-layer';
    layer.innerHTML = `
      <div class="popup-scrim"></div>
      <div class="popup-panel welcome-panel" role="dialog" aria-modal="true" aria-labelledby="welcome-title" tabindex="-1">
        <img class="welcome-logo" src="app-icon.png" alt="" />
        <h2 id="welcome-title"></h2>
        <p class="welcome-body"></p>
        <p class="welcome-note"></p>
        <div class="welcome-actions">
          <button class="btn btn-ghost" data-act="later"></button>
          <button class="btn btn-primary welcome-coffee" data-act="coffee">${ICON_COFFEE}<span></span></button>
        </div>
      </div>`;
    layer.querySelector('#welcome-title').textContent = s.title;
    layer.querySelector('.welcome-body').textContent = s.body;
    layer.querySelector('.welcome-note').textContent = s.note;
    layer.querySelector('[data-act="later"]').textContent = s.later;
    layer.querySelector('.welcome-coffee span').textContent = s.coffee;

    let closed = false;
    const close = () => {
      if (closed) return;
      closed = true;
      document.removeEventListener('keydown', onKey, true);
      window.batteryHub.setSettings({ [SEEN]: true }).catch(() => {});
      layer.classList.add('closing');
      setTimeout(() => layer.remove(), 160);
    };
    const onKey = (e) => { if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); close(); } };
    layer.querySelector('[data-act="later"]').addEventListener('click', close);
    layer.querySelector('.popup-scrim').addEventListener('click', close);
    layer.querySelector('[data-act="coffee"]').addEventListener('click', () => {
      window.batteryHub.openExternal(COFFEE).catch(() => {});
      close();
    });
    document.addEventListener('keydown', onKey, true);
    host.appendChild(layer);
    // The panel takes the focus, not a button: no ring at rest, and Enter can't open the link by accident.
    layer.querySelector('.welcome-panel').focus({ preventScroll: true });
  }

  const start = async () => {
    // Only the final app, and only its main window (inside the body under the title bar, as
    // design.js's pop-up, so the title bar is never covered).
    if (window.__BATTERY_HUB_PREVIEW__ !== false) return;
    const host = document.querySelector('.body');
    if (!host || !document.getElementById('view-dashboard') || !window.batteryHub) return;
    let settings = {};
    try { settings = (await window.batteryHub.getSettings()) || {}; } catch (_) { return; }
    if (settings[SEEN]) return;
    // A moment after the page, so the cards and the language are in place first.
    setTimeout(() => show(host), 600);
  };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start);
  else start();
})();

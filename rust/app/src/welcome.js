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
      body: 'Battery Hub is free, with no ads and no account. If it has saved you from a dead mouse or headset and you’d like to say thanks, you can buy me a coffee.',
      note: 'Totally optional. Everything stays free either way.',
      coffee: 'Buy me a coffee',
      later: 'Maybe later',
    },
    he: {
      title: 'ברוכים הבאים ל־Battery Hub 3.0',
      body: 'Battery Hub חינמי, בלי פרסומות ובלי חשבון. אם הוא חסך לכם עכבר או אוזניות שנגמרה להם הסוללה ואתם רוצים להגיד תודה, אפשר לקנות לי קפה.',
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
    'zh-TW': {
      title: '歡迎使用 Battery Hub 3.0',
      body: 'Battery Hub 免費，沒有廣告，也不需要帳號。如果它幫您避免了滑鼠或耳機突然沒電，而您想說聲謝謝，可以請我喝杯咖啡。',
      note: '完全自願。無論如何，一切都保持免費。',
      coffee: '請我喝杯咖啡',
      later: '以後再說',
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

  // `from`: where the intro left the Watcher. It flies from there into the logo's place (a copy
  // flies over everything, so the panel's edge can't cut it; the logo shows when it lands).
  function flyLogo(layer, from) {
    const logo = layer.querySelector('.welcome-logo');
    layer.classList.add('measure');
    const to = logo.getBoundingClientRect();
    layer.classList.remove('measure');
    const fly = document.createElement('img');
    fly.src = logo.src;
    fly.className = 'welcome-fly';
    Object.assign(fly.style, { left: `${from.left}px`, top: `${from.top}px`, width: `${from.width}px`, height: `${from.height}px` });
    document.body.appendChild(fly);
    logo.style.opacity = '0';
    const s = to.width / from.width;
    fly.animate([{ transform: 'none' }, { transform: `translate(${to.left - from.left}px, ${to.top - from.top}px) scale(${s})` }],
      { duration: 620, easing: 'cubic-bezier(0.34, 1.45, 0.64, 1)', fill: 'forwards' }).finished.then(() => {
      logo.style.opacity = '';
      fly.remove();
    });
  }

  function show(host, from) {
    if (document.querySelector('.welcome-layer')) return;
    const s = strings();
    const layer = document.createElement('div');
    layer.className = 'popup-layer welcome-layer';
    layer.innerHTML = `
      <div class="popup-scrim"></div>
      <div class="popup-panel welcome-panel" role="dialog" aria-modal="true" aria-labelledby="welcome-title" tabindex="-1">
        <img class="welcome-logo" src="design/watcher-full.png" alt="" />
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
      setTimeout(() => {
        layer.remove();
        // Now the cards come in, with the page's own entrance (cardIn).
        document.body.classList.remove('first-run');
      }, 160);
    };
    const onKey = (e) => { if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); close(); } };
    layer.querySelector('[data-act="later"]').addEventListener('click', close);
    layer.querySelector('.popup-scrim').addEventListener('click', close);
    layer.querySelector('[data-act="coffee"]').addEventListener('click', () => {
      window.batteryHub.openExternal(COFFEE).catch(() => {});
      close();
    });
    document.addEventListener('keydown', onKey, true);
    // Coming from the intro, the words wait for the Watcher to land.
    if (from) layer.classList.add('welcome-arrive');
    host.appendChild(layer);
    if (from) flyLogo(layer, from);
    // The panel takes the focus, not a button: no ring at rest, and Enter can't open the link by accident.
    layer.querySelector('.welcome-panel').focus({ preventScroll: true });
  }

  const reducedMotion = () =>
    window.matchMedia('(prefers-reduced-motion: reduce)').matches || document.body.classList.contains('reduce-motion');

  // The first start of 3.0 goes: the festive intro, then this pop-up, then the cards come in as
  // they always do. Until then the cards wait hidden (body.first-run, styles.css).
  const host = () => document.querySelector('.body');
  let playing = false;

  // The intro (intro.js), then the pop-up. The cards are hidden already (first-run).
  async function play(at) {
    playing = true;
    const intro = window.__bhIntro;
    let from = null;
    if (intro && !reducedMotion()) {
      try { from = (await intro(at)) || null; } catch (_) {}
    } else {
      await new Promise((r) => setTimeout(r, 400));
    }
    document.body.classList.remove('first-run-cover');
    show(at, from);
    playing = false;
  }

  const start = async () => {
    // Only the final app, and only its main window (inside the body under the title bar, as
    // design.js's pop-up, so the title bar is never covered).
    if (window.__BATTERY_HUB_PREVIEW__ !== false) return;
    const at = host();
    if (!at || !document.getElementById('view-dashboard') || !window.batteryHub) return;
    document.body.classList.add('first-run', 'first-run-cover');
    let settings = {};
    try { settings = (await window.batteryHub.getSettings()) || {}; } catch (_) { settings = { [SEEN]: true }; }
    if (settings[SEEN]) {
      document.body.classList.remove('first-run', 'first-run-cover');
      return;
    }
    play(at);
  };

  // LOCAL BUILDS ONLY (the user's ask, 2026-12-16): a Settings > About row that plays the first
  // start again, intro, pop-up and the cards' entrance, in the preview too. theme.rs sets
  // __BATTERY_HUB_LOCAL__ only when the build had BATTERY_HUB_LOCAL=1, so released builds never
  // have it.
  const replay = () => {
    const at = host();
    if (playing || !at || document.querySelector('.welcome-layer')) return;
    document.querySelector('.nav-item[data-view="dashboard"]')?.click();
    document.body.classList.add('first-run', 'first-run-cover');
    play(at);
  };
  const addReplay = () => {
    if (!window.__BATTERY_HUB_LOCAL__) return;
    const about = document.getElementById('update-status-row');
    if (!about || document.getElementById('replay-intro-row')) return;
    const row = document.createElement('div');
    row.className = 'settings-row';
    row.id = 'replay-intro-row';
    row.innerHTML = `<div class="settings-label"><span class="settings-title"></span><span class="settings-hint"></span></div>
      <button class="btn btn-ghost" id="replay-intro-btn"></button>`;
    // In the app's language, again whenever it changes (i18n.js sets <html lang>).
    const label = () => {
      const he = (typeof window.bhLanguage === 'function' ? window.bhLanguage() : 'en') === 'he';
      row.querySelector('.settings-title').textContent = he ? 'הפתיח של 3.0' : 'The 3.0 intro';
      row.querySelector('.settings-hint').textContent = he ? 'רק בגרסה המקומית: מנגן שוב את הפתיח ואת חלון הפתיחה.' : 'Local build only: plays the first start again.';
      row.querySelector('button').textContent = he ? 'הצג שוב' : 'Play again';
    };
    label();
    new MutationObserver(label).observe(document.documentElement, { attributes: true, attributeFilter: ['lang'] });
    row.querySelector('button').addEventListener('click', replay);
    about.after(row);
  };

  const boot = () => { addReplay(); start(); };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', boot);
  else boot();
})();

// The final app's first-start intro (the user's pick, 2026-12-16: "Watcher"). The Watcher wakes
// (visor on, eyes pop open), leans over to look at "2.0", follows the 2 rolling over to a 3 (which
// flashes mint as it lands), looks back, blinks and smiles, its three lights pop on and it hops
// with joy. Then it flies into the welcome pop-up as its logo: window.__bhIntro(host) resolves with
// where it is, and welcome.js takes it from there. A click skips to the end.
// One timeline, at(t), so every frame is exact; drawn from the brand art (styles.css "intro").
(() => {
  const clamp = (x) => Math.min(1, Math.max(0, x));
  const seg = (t, a, b) => clamp((t - a) / (b - a));
  const lerp = (a, b, k) => a + (b - a) * k;
  // Easy ease (After Effects' default), and "back" curves that go a little past and settle.
  const ease = (x) => (x < 0.5 ? 4 * x ** 3 : 1 - Math.pow(-2 * x + 2, 3) / 2);
  const backOut = (x, s = 1.7) => 1 + (s + 1) * Math.pow(x - 1, 3) + s * Math.pow(x - 1, 2);
  const backInOut = (x, s = 1.2) => {
    const c = s * 1.525;
    return x < 0.5 ? (Math.pow(2 * x, 2) * ((c + 1) * 2 * x - c)) / 2 : (Math.pow(2 * x - 2, 2) * ((c + 1) * (x * 2 - 2) + c) + 2) / 2;
  };
  const END = 3.85;

  window.__bhIntro = (host) => new Promise((resolve) => {
    const l = document.createElement('div');
    l.className = 'ix';
    l.innerHTML = `<div class="ix-stage ix-w-row">
      <div class="ix-wwrap">
        <div class="ix-w-shadow"></div>
        <div class="ix-w">
          <img class="ix-w-body" src="design/watcher-blank.png" alt="">
          <svg viewBox="0 0 1024 1024" aria-hidden="true">
            <defs>
              <radialGradient id="ixw-glass" cx="50%" cy="35%" r="75%"><stop offset="0" stop-color="#101614"/><stop offset="1" stop-color="#040606"/></radialGradient>
              <radialGradient id="ixw-on" cx="50%" cy="50%" r="60%"><stop offset="0" stop-color="#1d6b55" stop-opacity=".55"/><stop offset="1" stop-color="#0c2a22" stop-opacity="0"/></radialGradient>
              <linearGradient id="ixw-sheen" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".16"/><stop offset="1" stop-color="#fff" stop-opacity="0"/></linearGradient>
              <filter id="ixw-glow" x="-60%" y="-60%" width="220%" height="220%"><feGaussianBlur stdDeviation="10" result="b"/><feMerge><feMergeNode in="b"/><feMergeNode in="SourceGraphic"/></feMerge></filter>
            </defs>
            <rect x="262" y="350" width="392" height="276" rx="92" fill="url(#ixw-glass)"/>
            <rect class="ixw-on" x="262" y="350" width="392" height="276" rx="92" fill="url(#ixw-on)"/>
            <path d="M330 372 Q458 352 586 372 Q560 392 458 390 Q356 392 330 372Z" fill="url(#ixw-sheen)"/>
            <g class="ixw-eyes" filter="url(#ixw-glow)" fill="#62f2c6">
              <rect class="ixw-eye" data-cx="352" data-cy="463" x="320" y="400" width="64" height="126" rx="32"/>
              <rect class="ixw-eye" data-cx="529" data-cy="463" x="496" y="400" width="66" height="126" rx="33"/>
            </g>
          </svg>
          <img class="ix-w-orig" src="design/watcher-off.png" alt="">
          ${[389, 443, 497].map((x) => `<img class="ix-w-dot" src="design/watcher-full.png" alt="" style="clip-path: circle(3.4% at ${x / 10.24}% 75%); transform-origin: ${x / 10.24}% 75%">`).join('')}
        </div>
      </div>
      <div class="ix-num"><span class="ix-roll"><span><span>2</span><span class="ix-three">3</span></span></span><span>.0</span></div>
    </div>`;
    host.appendChild(l);
    const $ = (s) => l.querySelector(s);
    const w = $('.ix-w'), shadow = $('.ix-w-shadow'), on = $('.ixw-on'), eyes = $('.ixw-eyes'), eye = [...l.querySelectorAll('.ixw-eye')];
    const orig = $('.ix-w-orig'), num = $('.ix-num'), strip = $('.ix-roll > span'), three = $('.ix-three'), dots = [...l.querySelectorAll('.ix-w-dot')];
    const at = (t) => {
      // In: rises and grows a touch past its size, settles.
      const k = seg(t, 0, 0.65);
      const fade = ease(seg(t, 0, 0.3));
      w.style.opacity = fade;
      let y = lerp(18, 0, backOut(k, 1.6));
      let sy = lerp(0.9, 1, backOut(k, 1.6)), sx = sy;
      // Leans toward the number while it looks at it (from its feet).
      const look = backInOut(seg(t, 0.8, 1.08)) - backInOut(seg(t, 1.95, 2.2));
      const tilt = 4 * look;
      // Excited: a little crouch, a hop with a stretch, a squash on landing, wobble to rest.
      const crouch = ease(seg(t, 2.9, 3.0)) - ease(seg(t, 3.0, 3.06));
      const up = seg(t, 3.0, 3.22), down = seg(t, 3.22, 3.38);
      const air = t >= 3.0 && t < 3.38 ? (t < 3.22 ? 1 - Math.pow(1 - up, 2) : 1 - down * down) : 0;
      const land = seg(t, 3.38, 3.72);
      const settle = land > 0 && land < 1 ? Math.sin(land * Math.PI * 2.2) * Math.pow(1 - land, 2) : 0;
      const stretch = t >= 3.0 && t < 3.14 ? 1 - seg(t, 3.0, 3.14) : 0;
      y -= 34 * air;
      sy *= 1 - 0.07 * crouch + 0.05 * stretch - 0.08 * settle;
      sx *= 1 + 0.05 * crouch - 0.03 * stretch + 0.06 * settle;
      w.style.transform = `translateY(${y}px) rotate(${tilt}deg) scale(${sx}, ${sy})`;
      // The shadow stays on the floor: smaller and lighter while it is in the air.
      shadow.style.opacity = fade * (0.9 - 0.55 * air);
      shadow.style.transform = `translateX(-50%) scale(${(1 - 0.35 * air) * (1 + 0.06 * crouch + 0.08 * settle)}, ${1 - 0.3 * air})`;
      on.style.opacity = ease(seg(t, 0.45, 0.72));
      // The eyes pop open (a little past full height), blink once before the smile.
      const open = backOut(seg(t, 0.5, 0.74), 2.2);
      const shut = ease(seg(t, 2.2, 2.3)) - ease(seg(t, 2.3, 2.44));
      const eyeY = Math.max(0.05, (0.1 + 0.9 * open) * (1 - 0.9 * shut));
      eyes.style.opacity = seg(t, 0.5, 0.6);
      eye.forEach((e) => { const cx = e.dataset.cx, cy = e.dataset.cy; e.setAttribute('transform', `translate(${cx} ${cy}) scale(1 ${eyeY}) translate(${-cx} ${-cy})`); });
      // It watches the 3 come up from below and settle.
      const r = backInOut(seg(t, 1.2, 1.9), 1.1);
      const follow = Math.sin(Math.PI * clamp(seg(t, 1.2, 1.9))) * 12;
      eyes.setAttribute('transform', `translate(${30 * look} ${6 * look + follow})`);
      // "2.0" slides in from the right, a touch past, back.
      const n = seg(t, 0.7, 1.2);
      num.style.opacity = ease(seg(t, 0.7, 0.92));
      num.style.transform = `translateX(${lerp(28, 0, backOut(n, 1.5))}px)`;
      // The roll overshoots and settles, like a counter wheel clicking in.
      strip.style.transform = `translateY(${-50 * r}%)`;
      strip.style.filter = `blur(${2.5 * Math.sin(Math.PI * clamp(r))}px)`;
      // The 3 lands with a mint flash.
      const flash = ease(seg(t, 1.8, 1.92)) * (1 - ease(seg(t, 2.05, 2.6)));
      three.style.color = `color-mix(in srgb, #62f2c6 ${Math.round(flash * 100)}%, currentColor)`;
      three.style.textShadow = `0 0 ${28 * flash}px rgba(98, 242, 198, ${0.6 * flash})`;
      // The smile (the logo's own face), then the three lights pop on one by one and stay on.
      orig.style.opacity = ease(seg(t, 2.3, 2.5));
      dots.forEach((d, i) => {
        const p = seg(t, 2.5 + i * 0.12, 2.74 + i * 0.12);
        d.style.opacity = ease(seg(t, 2.5 + i * 0.12, 2.58 + i * 0.12));
        d.style.transform = `scale(${lerp(0.4, 1, backOut(p, 2.6))})`;
      });
    };
    at(0);
    let t0 = null, done = false;
    const finish = () => {
      if (done) return;
      done = true;
      at(END);
      const rect = orig.getBoundingClientRect();
      // Under the pop-up from here; the Watcher itself is now the pop-up's (welcome.js).
      l.style.zIndex = 5;
      w.style.visibility = 'hidden';
      shadow.animate([{ opacity: shadow.style.opacity }, { opacity: 0 }], { duration: 200, fill: 'forwards' });
      num.animate([{ opacity: 1, transform: 'none' }, { opacity: 0, transform: 'translateX(-6px) scale(.8)' }],
        { duration: 260, easing: 'cubic-bezier(0.36, 0, 0.66, -0.56)', fill: 'forwards' });
      l.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 320, delay: 80, fill: 'forwards' }).finished.then(() => l.remove());
      resolve(rect);
    };
    l.addEventListener('click', finish);
    const step = (now) => {
      if (done) return;
      if (t0 === null) t0 = now;
      const t = (now - t0) / 1000;
      at(Math.min(t, END));
      if (t >= END) finish(); else requestAnimationFrame(step);
    };
    // Starts once the pictures are ready (decoded), so the first frames don't stutter.
    Promise.all([...l.querySelectorAll('img')].map((i) => i.decode().catch(() => {}))).then(() => requestAnimationFrame(step));
  });
})();

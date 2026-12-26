(() => {
  const C = window.DEEPDIVE, sea = window.sea, $ = s => document.querySelector(s), $$ = s => [...document.querySelectorAll(s)];
  const root = document.documentElement, calm = sea.calm;
  const clamp = (v, a = 0, b = 1) => Math.min(b, Math.max(a, v)), mix = (a, b, t) => a + (b - a) * t;
  const seg = (p, a, b) => clamp((p - a) / (b - a)), ease = t => t < .5 ? 4 * t * t * t : 1 - (-2 * t + 2) ** 3 / 2;
  const keep = { get(k) { try { return localStorage.getItem(k); } catch { return null; } }, set(k, v) { try { localStorage.setItem(k, v); } catch {} } };

  /* Links. Without a repo they only say that the download is on its way. */
  let toastT;
  const toast = s => { const t = $('#toast'); t.textContent = s; t.classList.add('on'); clearTimeout(toastT); toastT = setTimeout(() => t.classList.remove('on'), 3200); };
  for (const [sel, url] of [['[data-repo]', C.repo], ['[data-dl]', C.download || (C.repo && C.repo + '/releases/latest')]])
    $$(sel).forEach(a => url ? a.href = url : a.addEventListener('click', e => { e.preventDefault(); toast(L.wait); }));

  /* Language */
  const words = $$('[data-t]'), english = Object.fromEntries(words.map(e => [e.dataset.t, e.innerHTML]));
  let lang = keep.get('lang') || (/^de/i.test(navigator.language) ? 'de' : 'en'), L = C[lang], status = null;
  function speak(l) {
    lang = l; L = C[l]; root.lang = l === 'de' ? 'de-CH' : 'en';
    words.forEach(e => e.innerHTML = (l === 'de' && C.de.page[e.dataset.t]) || english[e.dataset.t]);
    $$('[data-lang]').forEach(b => b.setAttribute('aria-pressed', b.dataset.lang === l));
    $('#heard').innerHTML = L.say.split(' ').map(w => `<span>${w}</span>`).join(' ');
    if ($('#play-t')) $('#play-t').textContent = C.video ? L.play : L.soon;   // gone once the video plays
    status = null; wet(); frame();
  }
  const wet = () => sea.titles.forEach(t => t.draw());
  $$('[data-lang]').forEach(b => b.onclick = () => { keep.set('lang', b.dataset.lang); speak(b.dataset.lang); });

  /* Video */
  if (C.video) {
    $('#frame').classList.add('ready'); if (C.poster) $('#frame').style.background = `center/cover url(${C.poster})`;
    $('#play').onclick = () => { const v = document.createElement('video'); Object.assign(v, { src: C.video, controls: true, autoplay: true, playsInline: true }); $('#frame').replaceChildren(v); v.focus(); };
  } else $('#play').disabled = true;

  /* The shop in the demo */
  const GOODS = [['Gannet', 149, 4.6, '#0b5486'], ['Tern 2', 79, 4.7, '#1275b0'], ['Auk', 129, 4.4, '#486575'], ['Puffin', 59, 4.2, '#c98a00'], ['Murre', 189, 4.8, '#04131c'], ['Petrel', 95, 4.5, '#2a8f86']];
  const goods = GOODS.map(([n, price, stars, c]) => { const d = document.createElement('div'); d.className = 'good'; d.innerHTML = `<svg viewBox="0 0 80 70" style="color:${c}"><use href="#phones"/></svg><b>${n}</b><small><span>${price}.–</span><span>★ ${stars}</span></small>`; $('#goods').append(d); return d; });
  function shelf(shown, cheap, pick) {
    let k = 0; $('#start').style.opacity = shown ? 0 : 1;
    goods.forEach((g, i) => {
      const on = !cheap || GOODS[i][1] < 100, slot = cheap && on ? k++ : i, col = slot % 3;
      g.style.translate = `calc(${col * 100}% + ${col * 14}px) ${slot > 2 ? `calc(100% + ${shown ? 14 : 38}px)` : (shown ? 0 : 24) + 'px'}`;
      g.style.height = cheap && on ? '100%' : ''; g.style.opacity = shown && on ? 1 : 0; g.classList.toggle('pick', pick && i === 1);
    });
  }

  /* Scroll sets the depth and the waterline */
  const H1 = $('#h1'), H2 = $('#h2'), hero = $('#top'), demo = $('#demo'), end = $('#end'), cur = $('#cursor'), shop = $('#shop');
  function dive() {
    const vh = innerHeight, mid = scrollY + vh / 2;
    const pts = [[vh * .5, 0], [demo.offsetTop + demo.offsetHeight * .6, .15], [$('#video').offsetTop + vh * .5, .42], [$('#points').offsetTop + $('#points').offsetHeight * .6, .66], [end.offsetTop + vh * .1, .04]];
    let d = pts.at(-1)[1];
    for (let i = 1; i < pts.length; i++) if (mid < pts[i][0]) { d = mix(pts[i - 1][1], pts[i][1], clamp((mid - pts[i - 1][0]) / (pts[i][0] - pts[i - 1][0]))); break; }
    sea.depth = d; 
    const e = end.getBoundingClientRect().top, up = ease(clamp(1 - e / (vh * .5))), r = H1.getBoundingClientRect(), r2 = H2.getBoundingClientRect();
    sea.line = r.bottom > -200 ? r.top + r.height * .36 : up > 0 ? mix(-80, r2.top + r2.height * .73, up) : -1e4;
  }

  /* The demo runs by itself in a loop while you can see it */
  const LOOP = 13500, born = performance.now();
  let started = 0, splashed = calm;
  const middle = (el, fx, fy) => { const r = el.getBoundingClientRect(); return [r.left + r.width * fx, r.top + r.height * fy]; };
  function job(now) {
    const vh = innerHeight, w = innerWidth, narrow = w < 800, box = shop.getBoundingClientRect();
    cur.style.visibility = box.bottom < -80 ? 'hidden' : ''; if (box.bottom < -80) { started = 0; return; }
    const come = clamp((vh * 1.02 - box.top) / (vh * .62)), go = ease(come);
    if (come < .85) started = 0; else if (!started) started = now;
    const p = started ? ((now - started) % LOOP) / LOOP : 0;
    const st = p < .03 || p > .74 ? 'st0' : p < .2 ? 'st1' : 'st2';
    if (status !== st) { status = st; $('#status').textContent = L[st]; $('#badge').classList.toggle('on', st !== 'st0'); }
    const heard = $('#heard'), ws = heard.children, k = seg(p, .04, .18) * ws.length;
    heard.style.opacity = seg(p, .03, .05) * (1 - seg(p, .72, .74)); for (let i = 0; i < ws.length; i++) ws[i].className = i < k ? 'on' : '';
    $('#answer').style.opacity = seg(p, .74, .77) * (1 - seg(p, .97, .99));
    const done = p > .985;
    $('#typed').textContent = done ? '' : L.type.slice(0, Math.round(seg(p, .29, .39) * L.type.length));
    $('#search').classList.toggle('on', p > .28 && p < .42); $('.filters').style.opacity = p > .41 && !done ? 1 : 0;
    $('#filter').classList.toggle('on', p > .54 && !done); shelf(p > .41 && !done, p > .54 && !done, p > .69);

    const home = middle(shop, .86, .8), search = middle($('#search'), .3, .6), filter = middle($('#filter'), .6, .7), pick = middle($('#goods'), .24, .42);
    const way = [[0, home], [.2, home], [.28, search], [.44, search], [.53, filter], [.59, filter], [.68, pick], [.93, pick], [.995, home], [1, home]];
    let q = home; for (let i = 1; i < way.length; i++) if (p <= way[i][0]) { const [a, A] = way[i - 1], [b, B] = way[i], e = ease((p - a) / (b - a)); q = [mix(A[0], B[0], e), mix(A[1], B[1], e) + Math.sin(e * Math.PI) * 26]; break; }
    const tap = Math.max(...[.285, .537, .688].map(c => 1 - Math.min(1, Math.abs(p - c) / .012)));
    const top = hero.getBoundingClientRect().top, rest = narrow ? [w * .72, top + vh * .53, 1.35, -100] : [w * .69, top + vh * .54, 2.7, -96];
    let x = mix(rest[0], q[0], go), y = mix(rest[1], q[1], go) + Math.sin(now / 900) * 9 * (1 - go), s = mix(rest[2], narrow ? .55 : .72, go) * (1 - tap * .18), rot = mix(rest[3], 0, go);
    const f = calm ? 1 : clamp((now - born - 250) / 1250);   // it jumps in when the page opens
    if (f < 1 && go === 0) { const e = 1 - (1 - f) ** 2.2; x = mix(w * 1.02, x, e); y = mix(-vh * .25, y, Math.min(1, f * f * .55 + f * .45)); rot += (1 - e) * 40; }
    if (!splashed && y > sea.line - 20) { splashed = true; if (go === 0 && sea.line > 0) sea.splash = [x, 0, 26]; }
    cur.style.transform = `translate(${x - 4}px,${y - 4}px) rotate(${rot}deg) scale(${s})`; cur.classList.toggle('work', go > .5);
  }

  function frame(now = performance.now()) { dive(); job(now); if (sea.ok) sea.draw(now); }
  if (sea.ok) { sea.addTitle(H1); sea.addTitle(H2); }
  speak(lang);
  document.fonts.load('900 40px Display').then(() => { wet(); frame(); });
  let lastW = innerWidth, lastH = innerHeight;
  addEventListener('resize', () => { if (innerWidth !== lastW || Math.abs(innerHeight - lastH) > 120) { lastW = innerWidth; lastH = innerHeight; wet(); } frame(); });
  requestAnimationFrame(function loop(t) { frame(t); requestAnimationFrame(loop); });
})();

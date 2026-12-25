// Sample apps, shared by the first screen and the app window: block one and it's blocked in both.
{
const $ = (id) => document.getElementById(id);
const APPS = [
  { id: 'helper', name: 'setup_helper', doing: 'Unsigned, worth a look', amount: '0 KB/s', place: 'Not known', land: '', power: 0.1, odd: true, say: 'It has no signature, so nobody has put their name to it. It keeps trying the same address. Purpose unknown.' },
  { id: 'steam', name: 'Steam', doing: 'Downloading', amount: '24 MB/s', place: 'Valve', land: 'Germany', power: 1, down: true, say: 'A large, steady stream coming in from Valve. That fits a game download.' },
  { id: 'league', name: 'League of Legends', doing: 'Probably in a match', amount: '48 KB/s', place: 'Riot Games', land: 'Australia', power: 0.32, skips: true, say: 'Small, regular packets both ways to one server. That fits a match in progress.' },
  { id: 'chrome', name: 'Chrome', doing: 'Probably video', amount: '3.1 MB/s', place: 'YouTube', land: 'and 6 more', power: 0.62, down: true, say: 'Short bursts coming in from YouTube, with gaps between them. That fits a video. Six other sites are open but quiet.' },
  { id: 'discord', name: 'Discord', doing: 'Probably voice chat', amount: '12 KB/s', place: 'Discord', land: 'Netherlands', power: 0.24, say: 'A small, steady stream both ways. That fits a call. This is a guess from how it behaves: Alefwall can’t hear what is said.' },
  { id: 'vpn', name: 'VPN', doing: 'Connected', amount: '2 KB/s', place: 'VPN server', land: 'Sweden', power: 0.12, say: 'Your VPN keeping its tunnel open. Alefwall will warn you before blocking this, because it turns your VPN off.' },
  { id: 'update', name: 'Windows Update', doing: 'Checking for updates', amount: '1 KB/s', place: 'Microsoft', land: 'Ireland', power: 0.08, say: 'Windows asking Microsoft whether anything is new. Best left on, since this is how security fixes arrive.' },
];
const TIPS = [
  'A blocked app can still get data out by opening a web page in your browser.',
  'An app can ask Windows to download for it. Then the traffic looks like Windows, not the app.',
  'Just looking up a site can leak data, if it’s hidden inside the name being looked up.',
  'The padlock hides what you do on a site, but often not which site you’re on.',
  'Even through a VPN, the size and timing of your traffic can hint at the sites you visit.',
  'Click a link in an app that skips your VPN, and the browser it opens may skip it too.',
];
const HERO = ['steam', 'chrome', 'discord', 'helper'];
const app = (id) => APPS.find((a) => a.id === id);
const blocked = new Set(['helper']), at = {};
const calm = matchMedia('(prefers-reduced-motion: reduce)');
let vpn = true, tip = 0, scene = null;

/* First screen */
$('feeds').innerHTML = HERO.map((id) => { const a = app(id); return `<button type="button" class="feed" role="switch" data-flip="${id}" aria-label="${a.name} may go online"><span><b>${a.name}</b><small></small></span><span class="sw" aria-hidden="true"></span></button>`; }).join('');
$('ends').innerHTML = HERO.map(() => '<span></span>').join('');
const feeds = [...$('feeds').children], ends = [...$('ends').children];
const measure = (box, wide) => {
  const r = feeds.map((f) => f.getBoundingClientRect());
  const shown = getComputedStyle($('ends')).display !== 'none';
  return { x: r[0].right - box.left, ys: r.map((q) => q.top - box.top + q.height / 2), end: wide && shown ? Math.min(...ends.map((e) => e.getBoundingClientRect().left)) - box.left - 10 : null };
};
measure.place = (ys) => ends.forEach((e, i) => { e.style.top = ys[i] + 'px'; });

/* App window */
$('rows').innerHTML = APPS.map((a) => `<div class="row" data-id="${a.id}"><span class="pane ico" aria-hidden="true">${a.name[0].toUpperCase()}</span>
<button type="button" class="who" aria-expanded="false" aria-controls="say-${a.id}"><b>${a.name}</b><small${a.odd ? ' class="am"' : ''}>${a.doing}</small>${a.skips ? '<small class="am skips">Not using VPN</small>' : ''}</button>
<canvas aria-hidden="true"></canvas><span class="where"><b>${a.place}</b><small>${a.land}</small></span><span class="amt"></span>
<button type="button" class="flip" role="switch" data-flip="${a.id}" aria-label="${a.name} may go online"><span class="sw" aria-hidden="true"></span></button>
<p class="say" id="say-${a.id}" hidden>${a.say}</p></div>`).join('');
const rows = APPS.map((a) => { const el = document.querySelector(`.row[data-id=${a.id}]`); return { a, el, cv: el.querySelector('canvas') }; });

function paint(quick) {
  document.querySelectorAll('[data-flip]').forEach((b) => b.setAttribute('aria-checked', !blocked.has(b.dataset.flip)));
  HERO.forEach((id, i) => {
    const a = app(id), off = blocked.has(id);
    feeds[i].querySelector('small').textContent = off ? 'Blocked at the wall' : a.doing;
    ends[i].className = off ? 'off' : '';
    ends[i].replaceChildren(off ? 'Blocked' : a.place, Object.assign(document.createElement('small'), { textContent: off ? '' : a.land }));
    scene?.set(i, off, quick);
  });
  rows.forEach(({ a, el }) => {
    const off = blocked.has(a.id);
    el.classList.toggle('off', off);
    el.querySelector('.amt').textContent = off ? 'Blocked' : a.amount;
    const s = el.querySelector('.skips'); if (s) s.hidden = !vpn || off || blocked.has('vpn');
  });
  const no = blocked.size, on = APPS.length - no, up = vpn && !blocked.has('vpn');
  $('count').textContent = `${on} ${on === 1 ? 'app' : 'apps'} online, ${no} blocked`;
  const top = APPS.filter((a) => !blocked.has(a.id)).sort((p, q) => q.power - p.power)[0];
  $('most').textContent = top ? `Most of it is ${top.name} right now` : 'Nothing is getting through';
  document.querySelector('.row[data-id=vpn] .who small').textContent = up ? 'Connected' : 'Disconnected';
  $('vpn').setAttribute('aria-pressed', up);
  $('vpnA').textContent = up ? 'VPN on' : 'VPN off';
  $('vpnB').textContent = up ? (blocked.has('league') ? 'No app skips it' : '1 app skips it') : 'Your apps connect directly';
  $('vpnB').style.color = up && blocked.has('league') ? 'var(--dim)' : '';
  $('reset').hidden = no === 1 && blocked.has('helper') && vpn;
  if (calm.matches) tubes(0);
}
document.addEventListener('click', (e) => {
  const b = e.target.closest('[data-flip]'), w = e.target.closest('.who');
  if (b) { const id = b.dataset.flip; blocked.has(id) ? blocked.delete(id) : blocked.add(id); at[id] = performance.now(); paint(); }
  if (w) { const open = w.getAttribute('aria-expanded') !== 'true'; w.setAttribute('aria-expanded', open); $(w.getAttribute('aria-controls')).hidden = !open; }
});
$('vpn').onclick = () => { if (blocked.delete('vpn')) { at.vpn = performance.now(); vpn = true; } else vpn = !vpn; paint(); };
$('reset').onclick = () => { APPS.forEach((a) => { if (blocked.has(a.id) !== (a.id === 'helper')) at[a.id] = performance.now(); }); blocked.clear(); blocked.add('helper'); vpn = true; paint(); };
const showTip = () => { $('tip').textContent = TIPS[tip % TIPS.length]; };
$('next').onclick = () => { tip++; showTip(); };

/* The glass tubes */
const mix = (a, b, p) => a + (b - a) * p;
const spring = (p) => p <= 0 ? 0 : p >= 1 ? 1 : 1 - Math.exp(-6 * p) * Math.cos(9 * p);
const noise = (n) => { const x = Math.sin(n * 127.1 + 11.7) * 43758.5453; return x - Math.floor(x); };
const white = (o) => `rgba(255,255,255,${o})`, red = (o) => `rgba(255,122,112,${o})`;
const grad = (g, x0, y0, x1, y1, ...s) => { const m = g.createLinearGradient(x0, y0, x1, y1); s.forEach((c, i) => m.addColorStop(c[0], c[1])); return m; };
function pipe(g, x, y, w, h) {
  if (w < 4) return;
  g.beginPath(); g.roundRect(x, y, w, h, h / 2); g.fillStyle = grad(g, 0, y, 0, y + h, [0, white(.13)], [.5, white(.035)], [1, white(.09)]); g.fill();
  g.beginPath(); g.roundRect(x + .5, y + .5, w - 1, h - 1, h / 2); g.strokeStyle = grad(g, 0, y, 0, y + h, [0, white(.5)], [.45, white(.08)], [1, white(.26)]); g.lineWidth = 1; g.stroke();
}
function tube({ a, cv, w: W, h: H }, k, ms) {
  if (!W) return;
  const d = Math.min(devicePixelRatio || 1, 2), g = cv.getContext('2d'), t = 500 + ms / 1000;
  if (cv.width !== Math.round(W * d)) { cv.width = Math.round(W * d); cv.height = Math.round(H * d); }
  g.setTransform(d, 0, 0, d, 0, 0); g.clearRect(0, 0, W, H);
  const off = blocked.has(a.id), s = calm.matches ? 9 : (performance.now() - (at[a.id] ?? -1e6)) / 700, shut = off ? spring(s) : 1 - spring(s), some = Math.min(1, Math.max(0, shut));
  const h = 24, y = H / 2 - 12, mid = H / 2, cut = Math.round(W * .66), gap = Math.max(0, 22 * shut), l = cut - gap / 2, r = cut + gap / 2, p = a.power, dir = a.down ? -1 : 1;
  (shut < .02 ? [[0, W]] : [[0, l], [r, W]]).forEach(([x0, x1], n) => {
    pipe(g, x0, y, x1 - x0, h);
    g.save(); g.beginPath(); g.roundRect(x0 + 3, y + 3, Math.max(0, x1 - x0 - 6), h - 6, 9); g.clip();
    const lit = 1 - some;
    if (lit > 0) {
      const span = mix(150, 230, p), len = mix(16, 210, p), run = t * mix(26, 150, p), top = mix(3, h - 6, p ** .6);
      g.fillStyle = white(.26 * p * lit); g.fillRect(0, y, W, h);
      for (let i = -2; i < W / span + 2; i++) {
        const id = i - Math.floor(run / span) * dir, x = i * span + (run % span) * dir + noise(id + k * 40) * span * .3, z = len * mix(.7, 1.1, noise(id * 3 + k));
        g.fillStyle = grad(g, x, 0, x + z, 0, [0, white(0)], [dir > 0 ? .88 : .12, white(mix(.55, .95, p) * lit)], [1, white(0)]);
        g.beginPath(); g.roundRect(x, mid - top / 2, z, top, top / 2); g.fill();
      }
    }
    if (off && n === 0) {
      const q = t % 3.2, go = .85, hit = q < go ? 0 : Math.exp(-(q - go) * 2.6);
      if (q < go) { const e = q / go, x = e * e * (3 - 2 * e) * (l - 14); g.fillStyle = grad(g, x - 40, 0, x + 6, 0, [0, white(0)], [1, white(.95)]); g.beginPath(); g.roundRect(x - 40, mid - 2, 46, 4, 2); g.fill(); }
      const m = g.createRadialGradient(l - 4, mid, 0, l - 4, mid, 74), o = (.34 + .6 * hit) * some; m.addColorStop(0, red(o)); m.addColorStop(.35, red(o * .32)); m.addColorStop(1, red(0)); g.fillStyle = m; g.fillRect(0, y, l, h);
    }
    g.restore();
  });
  if (off && some > .02) { g.strokeStyle = red(.9 * some); g.lineWidth = 2; g.lineCap = 'round'; g.beginPath(); g.arc(l - h / 2, mid, h / 2 - 1, -1.15, 1.15); g.stroke(); }
}
const tubes = (ms) => rows.forEach((r, k) => tube(r, k, ms));
let near = false, frame = 0;
const run = (ms) => { frame = 0; if (!near || document.hidden || calm.matches) return; tubes(ms); frame = requestAnimationFrame(run); };
const go = () => { if (!frame) frame = requestAnimationFrame(run); };
const sizes = new ResizeObserver((es) => { es.forEach((e) => { const r = rows.find((q) => q.cv === e.target); r.w = e.contentRect.width; r.h = e.contentRect.height; }); if (calm.matches) tubes(0); });
rows.forEach((r) => sizes.observe(r.cv));
const view = new IntersectionObserver((e) => { near = e[0].isIntersecting; if (near) go(); }); view.observe($('rows'));
document.addEventListener('visibilitychange', go); calm.addEventListener('change', () => { tubes(0); go(); });

showTip(); paint();
scene = Glass.start($('glass'), $('stage'), measure);
if (!scene) document.documentElement.classList.add('nogl');
paint(true);
}

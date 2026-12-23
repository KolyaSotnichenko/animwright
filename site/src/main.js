const { VITE_REPO: REPO } = import.meta.env;
const $ = (s) => document.querySelector(s), $$ = (s) => document.querySelectorAll(s);

/** The system of this computer, or nothing on a phone and on systems without a build. */
function system() {
  const hint = navigator.userAgentData?.platform ?? '', agent = navigator.userAgent;
  const phone = navigator.userAgentData?.mobile || /Android|iPhone|iPad|iPod/i.test(agent) || (/Mac/.test(agent) && navigator.maxTouchPoints > 1);
  if (phone) return 'phone';
  if (/mac/i.test(hint) || /Macintosh/.test(agent)) return 'mac';
  if (/windows/i.test(hint) || /Windows NT/.test(agent)) return 'windows';
  if (/CrOS|chrome ?os/i.test(hint + agent)) return null;
  if (/linux/i.test(hint) || /Linux/.test(agent)) return 'linux';
  return null;
}

const here = system();
const mine = here && $(`[data-system="${here}"]`);
if (mine) {
  mine.classList.add('yours');
  const { href, textContent } = mine.querySelector('.button');
  for (const a of $$('[data-download]')) {
    a.href = href;
    if (!a.classList.contains('small')) a.textContent = textContent;
    // The file downloads and the page goes to the notes about the first start.
    a.addEventListener('click', () => { mine.querySelector('details').open = true; setTimeout(() => $('#download').scrollIntoView(), 300); });
  }
  mine.querySelector('.button').addEventListener('click', () => { mine.querySelector('details').open = true; });
  $('[data-others]').textContent = 'Other systems';
} else {
  $('[data-others]').hidden = true;
}
if (here === 'phone') {
  $('.phone').hidden = false;
  $('#share').addEventListener('click', async (e) => {
    const url = location.origin + location.pathname;
    try {
      if (navigator.share) await navigator.share({ title: document.title, url });
      else { await navigator.clipboard.writeText(url); e.target.textContent = 'Link copied'; }
    } catch { /* the person closed the sheet */ }
  });
}

// The links lead to the newest release by the names in .env. GitHub knows its number, and its files if their names have changed.
fetch(`https://api.github.com/repos/${REPO}/releases/latest`).then((r) => (r.ok ? r.json() : null)).then((release) => {
  if (!release?.tag_name) return;
  const version = release.tag_name.replace(/^v/, '');
  $('[data-version]').textContent = `Version ${version}, early.`;
  $('[data-release]').textContent = `Version ${version} for Mac, Windows and Linux. Free, GPL-3.0.`;
  for (const [name, end] of [['mac', '-Mac.dmg'], ['windows', '-Windows.exe'], ['linux', '-Linux.deb']]) {
    const file = release.assets?.find((a) => a.name.endsWith(end))?.browser_download_url;
    if (!file?.startsWith('https://github.com/')) continue;
    $(`[data-system="${name}"] .button`).href = file;
    if (name === here) $$('[data-download]').forEach((a) => { a.href = file; });
  }
}).catch(() => {});

$('#copy').addEventListener('click', async (e) => {
  try {
    await navigator.clipboard.writeText($('#prompt').textContent);
    e.target.textContent = 'Copied';
  } catch {
    getSelection().selectAllChildren($('#prompt'));
    e.target.textContent = 'Selected, now copy it';
  }
  setTimeout(() => { e.target.textContent = 'Copy this prompt'; }, 2000);
});

const header = $('header');
const film = $('.film');
const solid = () => header.classList.toggle('solid', film.getBoundingClientRect().bottom < innerHeight);
addEventListener('scroll', solid, { passive: true });
solid();

// Sprites: 8 rows with a direction in each, 12 frames of 96 pixels. Only the middle of a frame is shown.
const calm = matchMedia('(prefers-reduced-motion: reduce)');
const sheet = new Image();
sheet.onload = () => {
  const pens = Array.from({ length: 8 }, () => {
    const c = document.createElement('canvas');
    c.width = 60; c.height = 78;
    $('.sprites .row').append(c);
    return c.getContext('2d');
  });
  let shown = false, last = -1;
  const draw = (now) => {
    if (shown && !calm.matches) requestAnimationFrame(draw);
    const tick = calm.matches ? 6 : Math.floor(now / 83.3);
    if (tick === last) return;
    last = tick;
    pens.forEach((pen, row) => {
      const frame = Math.min(11, Math.max(0, (tick - row) % 17));
      pen.clearRect(0, 0, 60, 78);
      pen.drawImage(sheet, frame * 96 + 18, row * 96 + 12, 60, 78, 0, 0, 60, 78);
    });
  };
  new IntersectionObserver(([e]) => {
    if (e.isIntersecting && !shown) { shown = true; requestAnimationFrame(draw); }
    shown = e.isIntersecting;
  }).observe($('.sprites .row'));
};
sheet.src = '/sprites.webp';

// Without WebGL the page keeps a still picture.
const still = (error) => { console.warn(error); $('.still').hidden = false; $('#stage').classList.add('busy'); $('.timeline').hidden = true; };
import('./film.js').then(({ film }) => film()).catch(still);
new IntersectionObserver((seen, watch) => {
  if (!seen.some((e) => e.isIntersecting)) return;
  watch.disconnect();
  import('./cast.js').then(({ cast }) => cast()).catch((error) => console.warn(error));
}, { rootMargin: '100% 0px' }).observe($('.cast'));

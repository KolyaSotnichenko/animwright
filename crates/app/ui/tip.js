// One tooltip for the whole window. An element with `data-tip` shows its name (`aria-label`) and, under it, what it does.
import { h } from './dom.js';

const WAIT = 350;
/** Moving on from one tooltip to the next within this time needs no wait. */
const NEAR = 400;
const GAP = 6;

const box = h('div', { id: 'tip', role: 'tooltip', hidden: true });
let target = null;
let timer;
let watch;
let left = 0; // when the last tooltip went away
let quiet = null; // what was just pressed stays quiet until the pointer leaves it

const name = (element) => element.getAttribute('aria-label');
const same = (element) => `${name(element)}${element.dataset.tip}`;

function show(element) {
  if (!element.isConnected) return;
  const text = element.dataset.tip;
  box.replaceChildren(...[name(element) && h('b', {}, name(element)), text && h('span', {}, text)].filter(Boolean));
  if (!box.childElementCount) return;
  box.hidden = false;
  const at = element.getBoundingClientRect();
  const { offsetWidth: w, offsetHeight: tall } = box;
  const below = at.bottom + GAP + tall <= innerHeight - GAP;
  box.style.left = `${Math.max(GAP, Math.min(at.left, innerWidth - w - GAP))}px`;
  box.style.top = `${below ? at.bottom + GAP : Math.max(GAP, at.top - GAP - tall)}px`;
  // The window is drawn again often, and then the element is gone without the pointer leaving it.
  clearInterval(watch);
  watch = setInterval(() => { if (!element.isConnected) hide(); }, 200);
}

function hide() {
  clearTimeout(timer);
  clearInterval(watch);
  if (!box.hidden) left = performance.now();
  box.hidden = true;
  target = null;
}

function over(element, now) {
  if (element === target) return;
  hide();
  if (!element) { quiet = null; return; }
  if (quiet === same(element)) return;
  quiet = null;
  target = element;
  if (now || performance.now() - left < NEAR) show(element);
  else timer = setTimeout(show, WAIT, element);
}

export function tips() {
  document.body.append(box);
  const find = (event) => event.target.closest?.('[data-tip]') ?? null;
  document.addEventListener('pointerover', (e) => over(find(e), false));
  document.documentElement.addEventListener('pointerleave', () => over(null));
  document.addEventListener('pointerdown', (e) => { const on = find(e); hide(); quiet = on && same(on); }, true);
  document.addEventListener('focusin', (e) => { if (e.target.matches('[data-tip]:focus-visible')) over(e.target, true); });
  document.addEventListener('focusout', hide);
  document.addEventListener('keydown', (e) => { if (e.key === 'Escape') hide(); }, true);
  document.addEventListener('scroll', hide, true);
}

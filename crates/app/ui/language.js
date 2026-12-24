// The language of the window: English, or Ukrainian if the person chose it.
import { name, uk } from './uk.js';

const KEY = 'language';
export const lang = localStorage.getItem(KEY) === 'uk' ? 'uk' : 'en';
/** What the switch says: the language it changes to. */
export const other = lang === 'uk' ? 'English' : name;

/** The text in the chosen language. `{name}` is replaced by `values.name`. */
export function t(text, values = {}) {
  const said = lang === 'uk' ? uk[text] ?? text : text;
  return said.replace(/\{(\w+)\}/g, (all, key) => values[key] ?? all);
}

/** A number with its word: `forms` is "clip|clips". */
export function count(n, forms) {
  const words = t(forms).split('|');
  if (words.length < 3) return `${n} ${words[n === 1 ? 0 : 1]}`;
  const [tens, ones] = [n % 100, n % 10];
  return `${n} ${words[tens > 10 && tens < 20 ? 2 : ones === 1 ? 0 : ones > 1 && ones < 5 ? 1 : 2]}`;
}

/** Texts that are written in the page itself. */
export function page() {
  document.documentElement.lang = lang;
  for (const attribute of ['aria-label', 'data-tip', 'placeholder']) {
    document.querySelectorAll(`[${attribute}]`).forEach((e) => e.setAttribute(attribute, t(e.getAttribute(attribute))));
  }
  document.querySelectorAll('[data-text]').forEach((e) => { e.textContent = t(e.dataset.text); });
}

/** Everything is said again, so the page starts over. `place` is what stays on the screen, if a character is open. */
export function change(place) {
  localStorage.setItem(KEY, lang === 'uk' ? 'en' : 'uk');
  if (place) sessionStorage.setItem('again', JSON.stringify(place));
  location.reload();
}

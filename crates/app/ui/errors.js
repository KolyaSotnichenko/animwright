// Nothing that goes wrong stays silent: it is logged, and the person is told. This file is also loaded by the
// page itself, so that it listens even when the rest of the window cannot start.
import { t } from './language.js';

/** The same words are not said again sooner than this: some things are tried every few seconds. */
const AGAIN = 30_000;
/** Mistakes of the window itself, for a test that expects none. */
window.__errors ??= [];

let timer;
export function toast(text, bad = false) {
  const place = document.getElementById('toast');
  place.textContent = text;
  place.classList.toggle('bad', bad);
  place.hidden = false;
  clearTimeout(timer);
  timer = setTimeout(() => { place.hidden = true; }, bad ? 9000 : 4000);
}

const told = new Map();
/** A bad message, unless it was just said. */
function warn(text) {
  if (Date.now() - (told.get(text) ?? -AGAIN) < AGAIN) return;
  told.set(text, Date.now());
  toast(text, true);
}

/** An error that the person has read already. */
export const alreadyTold = (text) => Object.assign(new Error(text), { shown: true });

/** An error that nothing expected: a mistake of the window. One that repeats with every frame is logged once. */
const seen = new Set();
function mistake(error) {
  const text = String(error?.message ?? error);
  if (window.__errors.length < 100) window.__errors.push(error?.stack ? `${text}\n${error.stack}` : text);
  if (!seen.has(text)) console.error(error);
  seen.add(text);
  warn(t('Something went wrong in the window: {text}', { text }));
}

/**
 * For a `catch`. The program refuses with words, and those are logged and told after `what` they stopped.
 * Without `what` the caller shows them in its own place. An `Error` is a mistake of the window.
 */
export function failed(error, what) {
  if (error?.shown) return;
  if (error instanceof Error) return mistake(error);
  console.error(what ?? '', error);
  if (what) warn(`${what}: ${error?.text ?? error}`);
}

addEventListener('error', (event) => {
  // Chromium says this when a panel changes size while it is measured. Nothing is lost.
  if (!event.message?.startsWith('ResizeObserver loop')) mistake(event.error ?? event.message);
});
addEventListener('unhandledrejection', (event) => {
  event.preventDefault();
  if (!event.reason?.shown) mistake(event.reason);
});

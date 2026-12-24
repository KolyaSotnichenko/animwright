// The smallest window that the app allows, in both languages: nothing overflows, and no words of a button wrap.
import assert from 'node:assert/strict';
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { mcp, scenario } from './lib.mjs';

/** The smallest size in tauri.conf.json. */
const SIZE = { width: 1100, height: 680 };

/** What does not fit among the controls of the screen. */
function misfits(areas) {
  const bad = [];
  for (const selector of areas) {
    const area = document.querySelector(selector);
    if (!area?.getClientRects().length) {
      bad.push(`${selector} is not on the screen`);
      continue;
    }
    if (area.scrollWidth > area.clientWidth + 1) bad.push(`${selector} is wider than its place: ${area.scrollWidth} > ${area.clientWidth}`);
    const around = area.getBoundingClientRect();
    const buttons = [...area.querySelectorAll('button')].filter((b) => b.getClientRects().length);
    const name = (b) => `${selector} "${b.getAttribute('aria-label') || b.innerText.trim()}"`;
    for (const [i, button] of buttons.entries()) {
      const box = button.getBoundingClientRect();
      if (box.left < around.left - 1 || box.right > around.right + 1 || box.right > innerWidth + 1) bad.push(`${name(button)} sticks out`);
      if (button.scrollWidth > button.clientWidth + 1) bad.push(`${name(button)} is cut: ${button.scrollWidth} > ${button.clientWidth}`);
      // An engine is a card with a description, which may take two lines.
      const words = document.createTreeWalker(button.closest('.engines') ? document.createElement('i') : button, NodeFilter.SHOW_TEXT);
      for (let node = words.nextNode(); node; node = words.nextNode()) {
        const range = document.createRange();
        range.selectNodeContents(node);
        const lines = new Set([...range.getClientRects()].map((r) => Math.round(r.top)));
        // A button may have several lines, as a card of a test does, but no piece of its text is broken.
        if (lines.size > 1) bad.push(`${name(button)}: "${node.textContent}" wraps`);
      }
      for (const other of buttons.slice(i + 1)) {
        if (button.contains(other) || other.contains(button)) continue;
        const next = other.getBoundingClientRect();
        if (Math.min(box.right, next.right) - Math.max(box.left, next.left) > 1 && Math.min(box.bottom, next.bottom) - Math.max(box.top, next.top) > 1) bad.push(`${name(button)} overlaps ${name(other)}`);
      }
    }
  }
  return bad;
}

const press = (selector) => (window) => window.until(selector, (s) => {
  const button = [...document.querySelectorAll(s)].find((b) => b.getClientRects().length);
  button?.click();
  return !!button;
}, selector);

scenario('nothing overflows in the smallest window, in English and Ukrainian', async (box) => {
  const folder = box.example('knight');
  const character = join(folder, 'character.toml');
  const clip = join(folder, 'attack.toml');
  // Two versions and variants, so that the toolbar has every button that it can have.
  await mcp(box, 'look', { character, clip });
  writeFileSync(clip, readFileSync(clip, 'utf8').replace('head = [-6.0, 22.0, 0.0]', 'head = [-4.0, 22.0, 0.0]'));
  await mcp(box, 'look', { character, clip, note: 'The head is up a little' });
  await mcp(box, 'vary', { character, clip, out: join(box.root, 'variants'), count: 30, keep: 3 });
  return { args: [folder, 'attack.toml'] };
}, async (window) => {
  await window.call('POST', `${window.session}/window/rect`, SIZE);
  await window.until('the small window', (w) => innerWidth <= w, SIZE.width);
  await window.character();
  await window.until('the clip attack', () => document.querySelector('#clips button[aria-pressed="true"]')?.innerText.trim() === 'attack');

  for (const lang of ['en', 'uk']) {
    assert.equal(await window.run(() => document.documentElement.lang), lang);
    const fit = async (screen, areas) => {
      assert.deepEqual(await window.run(misfits, areas), [], `${screen}, ${lang}`);
    };
    const tab = (n) => press(`#tabs button:nth-child(${n})`)(window);
    await tab(1);
    await window.until('the whole toolbar', () => document.querySelectorAll('#toolbar > button').length >= 9 && /v1/.test(document.querySelector('#side').innerText));
    await fit('clips', ['header', '#toolbar', '#side', '#controls .keys']);

    await press('#toolbar button:has(.num)')(window);
    await window.until('the variants', () => !document.querySelector('#grid').hidden);
    await press('#grid button')(window);
    await window.until('a selected variant', () => !!document.querySelector('#side .check'));
    await press('#side .buttons button:nth-child(2)')(window);
    await window.until('the reasons', () => !!document.querySelector('#why'));
    await fit('variants', ['header', '#toolbar', '#side', '#grid']);
    await press('#toolbar button:has(.num)')(window);
    await window.until('the clip again', () => document.querySelector('#grid').hidden);

    await press('#toolbar .modes button:nth-child(2)')(window);
    await window.until('the sprites', () => !!document.querySelector('#side img.atlas') && !document.querySelector('#side .working'));
    await fit('sprites', ['header', '#toolbar', '#side']);
    await press('#toolbar .modes button:nth-child(1)')(window);

    await tab(2);
    await window.until('the tests', () => !document.querySelector('#tests').hidden && !!document.querySelector('#tests table'));
    await fit('tests', ['header', '#tests']);
    await tab(4);
    await window.until('the export', () => !!document.querySelector('#export h1')?.getClientRects().length);
    await fit('export', ['header', '#export']);
    await tab(3);
    await window.until('the character', () => !!document.querySelector('#model main img') && !document.querySelector('#model .working'));
    await fit('character', ['header', '#model aside']);
    await press('#model .buttons.end button')(window);

    await press('#home')(window);
    await window.until('the launch screen', () => !document.querySelector('#first').hidden && !!document.querySelector('#first h1'));
    await fit('launch screen', ['#first']);
    await window.clean();
    if (lang === 'en') {
      await window.switchLanguage();
      await press('#first .recent button')(window);
      await window.character();
      await press('#clips button:has(.thumb)')(window); // attack is the first
    }
  }
});

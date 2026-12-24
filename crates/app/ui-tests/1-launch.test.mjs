// The launch screen, and opening a character.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { readFileSync, renameSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { REPO, scenario, sleep } from './lib.mjs';

/** The launch screen stays, although nothing more is done. */
async function stays(window, words, lang) {
  for (let i = 0; i < 8; i++) {
    const now = await window.run(() => ({
      lang: document.documentElement.lang,
      first: !document.querySelector('#first').hidden,
      work: !document.querySelector('#work').hidden,
      heading: document.querySelector('#first h1')?.innerText,
    }));
    assert.deepEqual(now, { lang, first: true, work: false, heading: words });
    await sleep(500);
  }
}

const { uk } = await import(pathToFileURL(join(REPO, 'crates/app/ui/uk.js')));
const HEADINGS = { en: 'What shall we bring to life?', uk: uk['What shall we bring to life?'] };

scenario('the launch screen changes its language and stays', () => {}, async (window) => {
  await window.launchScreen();
  assert.equal(await window.text('#first h1'), HEADINGS.en);
  assert.match(await window.text('#first'), /Drop a model here/);
  await window.switchLanguage();
  await window.launchScreen();
  await stays(window, HEADINGS.uk, 'uk');
  assert.ok((await window.text('#first')).includes(uk['Your agent']));
  assert.doesNotMatch(await window.text('#first'), /Drop a model here/);
  await window.switchLanguage();
  await window.launchScreen();
  await stays(window, HEADINGS.en, 'en');
  await window.clean();
});

const CLIPS = ['attack', 'death', 'hit', 'idle', 'jump', 'run'];
const frames = (folder, clip) => Number(readFileSync(join(folder, `${clip}.toml`), 'utf8').match(/^frames\s*=\s*(\d+)/m)[1]);

scenario('a character opens, every clip and tab works, and home leads back', (box) => {
  const folder = box.example('knight');
  // The model comes through a pipe, so that the window is still reading it for as long as the test wants.
  const model = join(folder, 'Knight.glb');
  const real = join(box.root, 'Knight.glb');
  renameSync(model, real);
  execFileSync('mkfifo', [model]);
  return { args: [folder], folder, model, real };
}, async (window, box, { folder, model, real }) => {
  let writer;
  try {
    await window.until('the sign that the knight is being opened', () => !document.querySelector('#first').hidden
      && document.querySelector('#first .working')?.innerText === 'Opening “knight”…');
    // A program of its own fills the pipe, and can be stopped when nobody reads. Once the window reads, the
    // file takes the place of the pipe, as the model is read once more.
    writer = spawn('sh', ['-c', 'exec 3>"$1"; cp "$2" "$1.new"; mv "$1.new" "$1"; cat "$2" >&3', 'sh', model, real], { stdio: 'ignore' });
    await window.until('the knight to be read', () => document.querySelector('#first').hidden);
  } finally {
    writer?.kill();
  }
  await window.character();
  assert.equal(await window.text('#title'), 'knight');
  const listed = await window.run(() => [...document.querySelectorAll('#clips button:has(.thumb)')].map((b) => b.innerText.trim()));
  assert.deepEqual(listed, CLIPS);

  for (const clip of CLIPS) {
    await window.click(clip, '#clips');
    await window.until(`the clip ${clip} on the screen`, (name, last) => document.querySelector('#clips button[aria-pressed="true"]')?.innerText.trim() === name
      && new RegExp(`^Frame \\d+ / ${last}$`).test(document.querySelector('#counter').innerText)
      && /Marks/.test(document.querySelector('#side').innerText), clip, frames(folder, clip));
  }

  await window.click('Tests', '#tabs');
  await window.until('the table of tests', () => document.querySelectorAll('#tests tbody tr').length === 6);
  assert.deepEqual(await window.run(() => [...document.querySelectorAll('#tests tbody b')].map((b) => b.innerText)), CLIPS);
  await window.click('Character', '#tabs');
  await window.until('the screen of the character', () => /All bones found/.test(document.querySelector('#model').innerText)
    && /Height/.test(document.querySelector('#model').innerText) && !!document.querySelector('#model main img'));
  await window.click('Cancel', '#model');
  await window.click('Export', '#tabs');
  await window.until('the screen of export', () => document.querySelector('#export h1')?.getClientRects().length > 0
    && /0 clips/.test(document.querySelector('#export').innerText) && document.querySelectorAll('#export .sheet > .r .grow:not(.path)').length >= 6);
  await window.click('Clips', '#tabs');
  await window.until('the clips again', () => !document.querySelector('#work').hidden);

  await window.click('Animwright', 'header');
  await window.launchScreen();
  assert.match(await window.text('#first .recent'), /knight\s+6 clips/);
  // With a character open behind it, a change of language once brought that character back.
  await window.switchLanguage();
  await window.launchScreen();
  await stays(window, HEADINGS.uk, 'uk');
  assert.match(await window.text('#first .recent'), /knight/);
  await window.switchLanguage();
  await window.launchScreen();
  await stays(window, HEADINGS.en, 'en');
  await window.run(() => document.querySelector('#first .recent button').click());
  await window.character();
  assert.equal(await window.text('#title'), 'knight');
  await window.clean();
});


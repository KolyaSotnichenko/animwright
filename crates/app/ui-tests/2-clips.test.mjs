// What is done with a clip: variants and taste, sprites, accepting and export, marks.
import assert from 'node:assert/strict';
import { cpSync, existsSync, readFileSync, readdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { HERE, mcp, press, scenario, sleep } from './lib.mjs';

/** A copy of the knight, open in the window. */
const knight = (box) => {
  const folder = box.example('knight');
  return { args: [folder], folder };
};

const json = (folder, file) => JSON.parse(readFileSync(join(folder, '.animwright', file), 'utf8'));

async function choose(window, clip) {
  await window.click(clip, '#clips');
  await window.until(`the clip ${clip}`, (name) => document.querySelector('#clips button[aria-pressed="true"]')?.innerText.trim() === name
    && /Versions/.test(document.querySelector('#side').innerText), clip);
}

const side = (window) => window.text('#side');

scenario('variants are compared, and the side panel shows their values beside the taste', knight, async (window, box, { folder }) => {
  await window.character();
  await choose(window, 'attack');
  await mcp(box, 'vary', { character: join(folder, 'character.toml'), clip: join(folder, 'attack.toml'), out: join(box.root, 'variants'), count: 40, keep: 3 });
  // The window follows the agent and opens the grid by itself.
  await window.until('the grid of variants', () => !document.querySelector('#grid').hidden && document.querySelectorAll('#grid button:enabled').length === 3);
  assert.match(await side(window), /3 variants[\s\S]*Your taste/);

  // A wish of the person, typed where the window asks for it.
  await window.until('the field for taste', () => !!document.querySelector('#like'));
  await window.run(() => { const like = document.querySelector('#like'); like.value = 'A heavy wind-up'; like.form.requestSubmit(); });
  await window.until('the wish in the list', () => /A heavy wind-up/.test(document.querySelector('#side').innerText));

  // With anything in the taste, this panel was once not drawn at all.
  await window.run(() => document.querySelectorAll('#grid button')[0].click());
  const names = [...readFileSync(join(folder, 'attack.toml'), 'utf8').matchAll(/\[\[vary\]\]\s*name = "([^"]+)"/g)].map((m) => m[1]);
  assert.ok(names.length > 0);
  await window.until('the values of variant 1', () => document.querySelector('#grid button').getAttribute('aria-pressed') === 'true'
    && /Variant 1\b/.test(document.querySelector('#side').innerText) && !!document.querySelector('#side .check'));
  const values = await window.run(() => [...document.querySelectorAll('#side .check')].map((row) => [...row.children].map((c) => c.innerText.trim())));
  assert.deepEqual(values.map(([name]) => name), names);
  for (const [name, value] of values) assert.match(value, /^[-−]?\d/, `value of ${name}`);
  assert.match(await side(window), /Variant 1[\s\S]*Your taste[\s\S]*A heavy wind-up/);
  assert.ok(await window.shown('#side button[aria-label="Take this one"]'));
  assert.ok(await window.shown('#side #like'), 'the taste stays on the screen');
  await window.clean('with a variant selected');

  // Turned down, with a reason that becomes part of the taste.
  await window.click('Turn down', '#side');
  await window.click('Too sudden', '#side');
  await window.until('the reason on the variant and in the taste', () => /Too sudden/.test(document.querySelector('#grid button').innerText)
    && [...document.querySelectorAll('#side .r')].some((r) => r.innerText.includes('Too sudden')));
  assert.deepEqual(json(folder, 'taste.json').map((t) => [t.liked, t.text]), [[true, 'A heavy wind-up'], [false, 'Too sudden']]);

  // Another one is taken, and becomes the new version of the clip.
  await window.run(() => document.querySelectorAll('#grid button')[1].click());
  await window.until('variant 2', () => [...document.querySelectorAll('#side h2')].some((h) => h.innerText === 'Variant 2') && !!document.querySelector('#side .check'));
  await window.click('Take this one', '#side');
  await window.until('the variant as a version', () => document.querySelector('#grid').hidden
    && /The variant is now v\d+\./.test(document.querySelector('#toast').innerText) && /Variant 2/.test(document.querySelector('#side .version.lit')?.innerText ?? ''));
  await window.clean();
});

scenario('sprites are baked, do not overlap, and reads answer meanwhile', knight, async (window, box, { folder }) => {
  await window.character();
  await choose(window, 'run');
  await window.click('Sprites', '#toolbar');
  const ready = () => {
    const save = [...document.querySelectorAll('#side button')].find((b) => b.innerText === 'Save PNG and JSON');
    return !!save && !save.disabled && !document.querySelector('#flat').hidden && !!document.querySelector('#side img.atlas')?.naturalWidth;
  };
  await window.until('the sprites', ready);
  assert.equal(await window.shown('#stage'), false);

  // Notes which atlas could be saved under which choices, from here on.
  await window.run(() => {
    const side = document.querySelector('#side');
    window.__offers = [];
    const note = () => {
      const save = [...side.querySelectorAll('button')].find((b) => b.innerText === 'Save PNG and JSON');
      const atlas = side.querySelector('img.atlas')?.src;
      if (!save || save.disabled || !atlas) return;
      window.__offers.push([[...side.querySelectorAll('button[aria-pressed="true"]')].map((b) => b.innerText).join(', '), atlas]);
    };
    note();
    new MutationObserver(note).observe(side, { childList: true });
  });

  // The largest atlas that can be asked for takes the longest to bake.
  for (const [row, value] of [['Directions', '8'], ['Frame, pixels', '128'], ['Frames per clip', '12']]) {
    await window.until(`the choice ${value} of ${row}`, (label, text) => {
      const line = [...document.querySelectorAll('#side .r')].find((r) => r.firstChild.textContent === label);
      const button = [...(line?.querySelectorAll('button') ?? [])].find((b) => b.innerText === text);
      button?.click();
      return !!button;
    }, row, value);
  }
  const read = await window.runAsync(async () => {
    const save = () => [...document.querySelectorAll('#side button')].find((b) => b.innerText === 'Save PNG and JSON');
    const baking = save().disabled;
    const from = performance.now();
    await window.__TAURI__.core.invoke('overview');
    return { baking, ms: performance.now() - from, still: save().disabled };
  });
  // On a fast machine the atlas can be ready by the time the read is answered, so that the read did
  // not wait for it shows only in how soon it came, and in the bake still going when it lasted longer.
  assert.ok(read.baking, `the sprites were being baked when the read was asked (${JSON.stringify(read)})`);
  assert.ok(read.ms < 2000, `overview took ${Math.round(read.ms)} ms while sprites were baked`);
  assert.ok(read.still || read.ms < 500, `the read was answered while the sprites were baked (${JSON.stringify(read)})`);
  await window.until('the large atlas', ready);
  const stale = await window.run(() => window.__offers.filter(([choices, atlas]) => window.__offers.some((o) => o[1] === atlas && o[0] !== choices)).map(([choices]) => choices));
  assert.deepEqual(stale, [], 'an atlas could be saved under choices that it was not made with');
  assert.match(readFileSync(join(folder, 'sprites.toml'), 'utf8'), /size = 128/);

  // Every direction has its own cell of three by three: nothing is painted on the lines between them.
  for (let i = 0; i < 4; i++) {
    const painted = await window.run(() => {
      const canvas = document.querySelector('#flat');
      const ratio = canvas.width / canvas.clientWidth;
      const { width, height } = canvas;
      const pixels = canvas.getContext('2d').getImageData(0, 0, width, height).data;
      const solid = (x, y) => pixels[(y * width + x) * 4 + 3] > 0;
      const above = 28 * ratio;
      const [cw, ch] = [width / 3, (height - above) / 3];
      const onLines = [];
      for (const k of [1, 2]) {
        for (let y = 0; y < height; y++) if (solid(Math.round(k * cw), y)) onLines.push(['column', k, y]);
        for (let x = 0; x < width; x++) if (solid(x, Math.round(above + k * ch))) onLines.push(['row', k, x]);
      }
      const cells = [];
      for (let row = 0; row < 3; row++) {
        for (let column = 0; column < 3; column++) {
          let some = 0;
          for (let y = Math.ceil(above + row * ch); y < above + (row + 1) * ch && y < height; y += 3) {
            for (let x = Math.ceil(column * cw); x < (column + 1) * cw && x < width; x += 3) some += solid(x, y);
          }
          cells.push(some > 20);
        }
      }
      return { onLines: onLines.slice(0, 5), cells };
    });
    assert.deepEqual(painted.onLines, [], 'a direction reaches into its neighbour');
    assert.deepEqual(painted.cells, [true, true, true, true, false, true, true, true, true]);
    await sleep(130);
  }

  await window.click('Save PNG and JSON', '#side');
  const path = (await window.until('where the sprites were saved', () => document.querySelector('#toast').innerText.match(/^Saved: (.+)$/)?.[1]));
  assert.ok(path.startsWith(folder) && path.endsWith('.png'), path);
  assert.equal(readFileSync(path).subarray(1, 4).toString(), 'PNG');
  const beside = readdirSync(dirname(path));
  assert.ok(beside.some((f) => f.endsWith('.json')), `the JSON beside ${path}: ${beside}`);

  await window.click('3D', '#toolbar');
  await window.until('the model again', () => !document.querySelector('#stage').hidden && document.querySelector('#flat').hidden
    && /Versions/.test(document.querySelector('#side').innerText));
  await window.clean();
});

scenario('a clip is accepted and exported', knight, async (window, box, { folder }) => {
  await window.character();
  await choose(window, 'idle');
  await window.click('Accept', '#toolbar');
  await window.until('the clip as accepted', () => !!document.querySelector('#toolbar button[aria-label="Accepted"]')
    && !!document.querySelector('#clips button[aria-pressed="true"] [aria-label="Accepted"]'));
  await window.click('Export', '#tabs');
  const rows = () => [...document.querySelectorAll('#export .sheet > .r')].filter((r) => r.querySelector('[role="img"]') && !r.querySelector('input, .path'))
    .map((r) => [r.querySelector('.grow').innerText, r.querySelector('.num')?.innerText ?? '', r.querySelector('[role="img"]').getAttribute('aria-label')]);
  await window.until('one clip to export', () => /1 clip\b/.test(document.querySelector('#export h2')?.innerText ?? ''));
  const listed = await window.run(rows);
  assert.deepEqual(listed.find(([name]) => name === 'idle'), ['idle', 'v1', 'Accepted']);
  assert.ok(listed.filter(([name]) => name !== 'idle').every(([, , state]) => state === 'Not accepted yet'), JSON.stringify(listed));

  // "Another engine" writes beside the character, so no dialog of the system comes up.
  await window.run(() => [...document.querySelectorAll('#export .engines button')].find((b) => /Another engine/.test(b.innerText)).click());
  await window.click('Export', '#export .end');
  await window.until('the result of the export', () => /Exported: 1 clip/.test(document.querySelector('#export .card')?.innerText ?? ''));
  const out = join(folder, 'export');
  assert.ok(existsSync(out), `${out} is missing`);
  const files = readdirSync(out, { recursive: true }).map(String);
  const glb = files.find((f) => f.endsWith('.glb'));
  assert.ok(glb, `a GLB in ${out}: ${files}`);
  assert.equal(readFileSync(join(out, glb)).subarray(0, 4).toString(), 'glTF');
  await window.clean();
});

/** Names of body parts as the window says them. */
const PARTS = /^(Hips|Lower back|Chest|Head|Weapon|Body|Whole figure|(Right|Left) (leg|thigh|shin|shoulder|elbow|hand|knee|foot|toes|arm|fingers)|Face|Cloth|Cape)$/;

scenario('a press on the body in Mark mode marks the part by its name', knight, async (window, box, { folder }) => {
  await window.character();
  await choose(window, 'idle');
  await window.click('Pause', '#controls');
  await window.run(() => { const scrub = document.querySelector('#scrub'); scrub.value = 0; scrub.dispatchEvent(new Event('input')); });
  await window.click('Mark', '#toolbar');
  await window.until('the hint over the view', () => document.querySelector('#corner').innerText === 'Click a part of the body or the weapon');
  const [left, top, width, height] = await window.run(() => {
    const box = document.querySelector('#stage').getBoundingClientRect();
    return [box.left, box.top, box.width, box.height];
  });
  let said = '';
  // Down the middle of the view, where the body stands.
  for (const y of [0.5, 0.55, 0.45, 0.6, 0.4, 0.65]) {
    await press(window, left + width * 0.5, top + height * y);
    said = await window.until('the note', () => !document.querySelector('#note').hidden && document.querySelector('#note-where').innerText);
    if (!said.startsWith('Whole pose')) break;
    await window.click('Cancel', '#note');
  }
  const part = said.split(',')[0];
  assert.match(part, PARTS, `the part is named in words: "${said}"`);
  await window.run(() => { document.querySelector('#note-text').value = 'Too stiff here'; document.querySelector('#note').requestSubmit(); });
  await window.until('the mark in the list', (name) => document.querySelector('#note').hidden
    && [...document.querySelectorAll('#side .card')].some((c) => c.innerText.includes(name) && c.innerText.includes('Too stiff here')), part);
  assert.equal(json(folder, 'marks.json').length, 1);
  await window.click('Remove the mark', '#side .card');
  await window.until('no marks', () => !document.querySelector('#side .card'));
  assert.equal(json(folder, 'marks.json').length, 0);
  await window.clean();
});

/** A character whose belt is bound to its leg, so that its one clip passes with warnings about clothes. */
const dressed = (box) => {
  const folder = join(box.root, 'dressed');
  cpSync(join(HERE, 'fixtures', 'dressed'), folder, { recursive: true });
  return { args: [folder], folder };
};

scenario('a warning about clothes is said in centimetres, beside what passed, and leads to its worst frame', dressed, async (window) => {
  await window.character();
  await window.click('Tests', '#tabs');
  const summary = await window.until('the summary', () => {
    const text = document.querySelector('#tests [role="status"]')?.innerText;
    return text && /warning/.test(text) && text;
  });
  assert.match(summary, /^All \d+ passed, 1 warning$/);
  const cell = await window.run(() => {
    const button = document.querySelector('#tests td button.tell');
    return { text: button.innerText, tip: button.dataset.tip };
  });
  assert.match(cell.text, /^[\d.,]+ cm$/);
  assert.match(cell.tip, /places?, [\d.,]+ cm at worst\. A warning, the clip is not failed by it\. Worst place: frame [1-9]\d*\.$/);
  // Only the tile of the warning has the dashed frame of a button, not the words that count it.
  const framed = await window.run(() => [...document.querySelectorAll('#tests .tell')].map((e) => `${e.tagName} ${getComputedStyle(e).borderTopStyle}`));
  assert.deepEqual([...new Set(framed)].sort(), ['BUTTON dashed', 'P none', 'SPAN none']);
  const worst = cell.tip.match(/frame (\d+)\.$/)[1];
  await window.run(() => document.querySelector('#tests td button.tell').click());
  await window.until(`frame ${worst}`, (frame) => document.querySelector('#counter').innerText === `Frame ${frame} / 16`, worst);
  // What the pointer would be told is also written under the tiles, since a click hides the tooltip.
  const said = await window.until('the warning in words', () => document.querySelector('#side .warnings')?.innerText);
  assert.ok(said.includes(cell.tip), `${said} / ${cell.tip}`);
  assert.match(said, /.+ at .+: .+, [\d.,]+ cm at worst\./);
  assert.equal(await window.run(() => getComputedStyle(document.querySelector('#side .tiles .tell')).borderTopStyle), 'dashed');
  await window.clean();
});

scenario('a folder that is no project of the engine is told when it is shown, not on Export', knight, async (window, box) => {
  await window.character();
  await window.click('Export', '#tabs');
  await window.run(() => [...document.querySelectorAll('#export .engines button')].find((b) => /Godot/.test(b.innerText)).click());
  // The folder was chosen once, and is a project no longer. The system's dialog cannot be driven.
  await window.run((folder) => {
    const key = Object.keys(localStorage).find((k) => k.startsWith('export:'));
    localStorage.setItem(key, JSON.stringify({ ...JSON.parse(localStorage.getItem(key)), engine: 'godot', folders: { godot: folder } }));
    location.reload();
  }, box.root);
  await window.character();
  await window.click('Export', '#tabs');
  await window.until('the refusal', () => /not in a Godot project/.test(document.querySelector('#export [role="alert"]')?.innerText ?? ''));
  assert.equal(await window.run(() => /Exported/.test(document.querySelector('#export').innerText)), false);
});

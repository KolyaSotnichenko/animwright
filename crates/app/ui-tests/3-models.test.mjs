// Models that are dropped on the window.
import assert from 'node:assert/strict';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { scenario } from './lib.mjs';

/** Drops the file on the launch screen and waits until the window has made up its mind about it. */
async function dropped(window, path) {
  await window.drop(path);
  await window.until('the screen of the new model', () => !document.querySelector('#model').hidden
    && !document.querySelector('#model .working') && !!document.querySelector('#model aside .buttons.end'));
  return window.text('#model aside');
}

const create = () => {
  const button = [...document.querySelectorAll('#model button')].find((b) => b.innerText === 'Create');
  return !button.disabled;
};

async function cancel(window) {
  await window.click('Cancel', '#model');
  await window.launchScreen();
}

scenario('a dropped biped, creature, object and broken file each get their panel', (box) => {
  const broken = join(box.root, 'broken.glb');
  writeFileSync(broken, 'This is a text file, and not a model.\n');
  return {
    broken,
    human: join(box.example('human'), 'human.glb'),
    wolf: join(box.example('wolf'), 'Wolf.glb'),
    fridge: join(box.example('fridge'), 'Fridge.glb'),
  };
}, async (window, box, { human, wolf, fridge, broken }) => {
  await window.launchScreen();

  let panel = await dropped(window, human);
  assert.match(panel, /Person or other biped[\s\S]*All bones found[\s\S]*What to show[\s\S]*Height/);
  assert.equal(await window.run(() => !!document.querySelector('#model #unusual')), false, 'a person of usual height needs no hint');
  assert.ok(await window.run(create));
  assert.ok(await window.shown('#model main img'), 'the picture of the model');
  await cancel(window);

  panel = await dropped(window, wolf);
  assert.match(panel, /Creature[\s\S]*What it is made of[\s\S]*Height[\s\S]*5\.\d+ m/);
  // No other unit gives this wolf a common height, so there is a word and no button.
  assert.match(panel, /Very tall\. If it should not be, type a smaller scale\./);
  assert.equal(await window.run(() => !!document.querySelector('#unusual button')), false);
  assert.ok(await window.run(create), 'the hint forbids nothing');
  await cancel(window);

  // Its file has no skeleton, so the person says what it is.
  assert.match(await dropped(window, fridge), /What is it\?[\s\S]*Person or other biped[\s\S]*Object/);
  await window.until('the answer "Object"', () => {
    const answer = [...document.querySelectorAll('#model aside button.version')].find((b) => b.innerText.startsWith('Object'));
    answer?.click();
    return !!answer;
  });
  await window.until('the parts of the fridge', () => !document.querySelector('#model .working') && /Moving parts/.test(document.querySelector('#model aside').innerText));
  panel = await window.text('#model aside');
  assert.match(panel, /Object[\s\S]*Moving parts[\s\S]*What to show[\s\S]*Height/);
  assert.match(panel, /door/i);
  assert.ok(await window.run(create));
  await cancel(window);

  await window.drop(broken);
  await window.until('the reason why the file cannot be used', () => document.querySelector('#model [role="alert"]')?.innerText
    === 'The file is damaged, or it is not a GLB.');
  assert.equal(await window.run(create), false, 'a broken file cannot become a character');
  await cancel(window);
  await window.clean();
});

scenario('a height that hardly anyone means is offered a usual scale', (box) => ({ human: join(box.example('human'), 'human.glb') }), async (window, box, { human }) => {
  await window.launchScreen();
  await dropped(window, human);
  const height = () => window.run(() => Number(document.querySelector('#model-scale').parentElement.firstChild.innerText.match(/[\d.]+/)[0]));
  const usual = await height();
  await window.run(() => { const scale = document.querySelector('#model-scale'); scale.value = '100'; scale.dispatchEvent(new Event('change')); });
  await window.until('the hint about a huge person', () => !document.querySelector('#model .working') && !!document.querySelector('#unusual button'));
  // Both are shown rounded to two places.
  assert.ok(Math.abs(await height() - usual * 100) < 1, `${await height()} m is a hundred times ${usual} m`);
  assert.match(await window.text('#unusual'), /Very tall\. Is the file in another unit\?\s+Use metres, as in the file: [\d.]+ m/);
  await window.click(`Use metres, as in the file: ${usual} m`, '#unusual');
  await window.until('the usual height again', () => !document.querySelector('#model .working') && !document.querySelector('#unusual')
    && document.querySelector('#model-scale').value === '1');
  assert.equal(await height(), usual);
  assert.ok(await window.run(create));
  await cancel(window);
  await window.clean();
});

scenario('a character is made from a dropped model and opens', (box) => ({ human: join(box.example('human'), 'human.glb') }), async (window, box, { human }) => {
  await window.launchScreen();
  await dropped(window, human);
  await window.click('Create', '#model');
  await window.until('the new character', () => !document.querySelector('#work').hidden
    && document.querySelector('#title').innerText === 'human' && /The first clip/.test(document.querySelector('#side').innerText));
  assert.match(await window.text('#toast'), /The character is ready\./);
  assert.match(await window.text('#clips'), /No clips yet\./);
  assert.ok(await window.shown('#stage'));
  const folder = join(box.env.HOME, 'Animwright', 'human');
  assert.ok(existsSync(join(folder, 'human.glb')), folder);
  assert.match(readFileSync(join(folder, 'character.toml'), 'utf8'), /model = "human\.glb"/);
  await window.clean();
});

scenario('a creature that is made an object still faces the same way', (box) => ({ wolf: join(box.example('wolf'), 'Wolf.glb') }), async (window, box, { wolf }) => {
  await window.launchScreen();
  assert.match(await dropped(window, wolf), /Creature[\s\S]*What it is made of/);
  await window.run(() => document.querySelector('#model aside button[aria-label="Object"]').click());
  await window.until('the object', () => !document.querySelector('#model .working') && /Moving parts/.test(document.querySelector('#model aside').innerText));
  await window.click('Create', '#model');
  await window.until('the new character', () => !document.querySelector('#work').hidden && document.querySelector('#title').innerText === 'Wolf');
  // The front of this wolf is not where a file has it unless told, and as a creature it was seen.
  assert.match(readFileSync(join(box.env.HOME, 'Animwright', 'Wolf', 'character.toml'), 'utf8'), /kind = "object"[\s\S]*forward = "\+x"/);
  await window.clean();
});

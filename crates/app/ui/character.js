// Adding a model and choosing what is what in it: bones, weapon, hidden pieces.
import { $, fill, h, icon, sign, tool } from './dom.js';
import { Rig } from './rig.js';
import { LIMBS, PARTS, part } from './words.js';

const { invoke } = window.__TAURI__.core;

const EMPTY = { model: '', bones: {}, hide: [], loose: [] };
const WAYS = ['+z', '+x', '-z', '-x'];
const PROBLEMS = [
  ['has no mesh', 'У цьому файлі лише рух, без самої моделі. Обери файл із персонажем.'],
  ['cannot read the model', 'Файл пошкоджений або це не GLB.'],
  ['already has a character', 'У цій папці вже є персонаж. Обери іншу.'],
  ['single .glb file', 'Модель має бути одним файлом GLB.'],
];
const explain = (error) => PROBLEMS.find(([part]) => String(error).includes(part))?.[1] ?? String(error);

let M = null; // the model on the screen
let done = () => {};

/**
 * Lets the person pick a model file. `show` is called unless they changed their mind.
 * `given` is a file that was dropped on the window.
 * `moves` is the open character and how many clips it has, and `carry` whether they go along at first.
 */
export async function pick(whenDone, show, moves, carry = false, given = null) {
  const path = given ?? await invoke('choose_model');
  if (!path) return;
  const file = path.split(/[\\/]/).at(-1);
  const name = file.replace(/\.[^.]+$/, '').replace(/[\\/:*?"<>|.]+/g, ' ').trim() || 'Персонаж';
  done = whenDone;
  M = { fresh: true, path, name, folder: '', character: structuredClone(EMPTY), moves, carry, busy: 'Читаю модель…' };
  show();
  try {
    if (/\.fbx$/i.test(file)) M.path = await convert(path);
    M.folder = await invoke('new_place', { name });
  } catch (error) {
    Object.assign(M, { error: explain(error), busy: '' });
    return draw();
  }
  await examine(true);
}

async function convert(path) {
  M.busy = 'Перетворюю FBX…';
  draw();
  const [{ fbxToGlb }, bytes] = await Promise.all([import('./vendor/convert.js'), invoke('read_model', { path })]);
  return invoke('keep_model', new Uint8Array(await fbxToGlb(bytes)));
}

/** Shows the character of the open project. */
export async function edit(whenDone, swap) {
  done = whenDone;
  const [path, character] = await invoke('character');
  M = { fresh: false, path, name: '', folder: '', character: { ...structuredClone(EMPTY), ...character }, swap, busy: 'Читаю модель…' };
  draw();
  await examine(false);
}

let latest = 0;
async function examine(guess) {
  const turn = ++latest;
  const model = M;
  try {
    const found = await invoke('examine', { model: model.path, character: model.character });
    if (turn !== latest || model !== M) return;
    if (guess && found.kind === 'creature') {
      model.character.kind = 'creature';
      if (found.scale) model.character.scale = found.scale;
      return examine(false);
    }
    if (guess) {
      const held = found.parts.filter((p) => p.held);
      const weapon = held.find((p) => p.held === 'r');
      if (found.scale) model.character.scale = found.scale;
      if (weapon) model.character.weapon = weapon.name;
      model.character.hide = held.filter((p) => p !== weapon).map((p) => p.name);
      if (found.scale || held.length) return examine(false);
    }
    Object.assign(model, { found, error: '', busy: '' });
  } catch (error) {
    if (turn !== latest || model !== M) return;
    if (model.fresh && !model.rigged && String(error).includes('has no skeleton')) return rig(model);
    Object.assign(model, { error: explain(error), busy: '' });
  }
  draw();
}

/** Joints are placed and tried first. Then the model goes on like one that came with bones. */
function rig(model) {
  model.busy = '';
  model.rig = new Rig(() => { if (model === M) draw(); }, async (path) => {
    if (model !== M) return;
    Object.assign(model, { path, rigged: true, rig: null });
    await examine(true);
  });
  return model.rig.open(model.path);
}

function change(edit) {
  edit(M.character);
  M.changed = true;
  M.busy = 'Перевіряю…';
  draw();
  examine(false);
}

async function save() {
  const { fresh } = M;
  const carry = M.carry && M.moves?.kind === (M.character.kind ?? 'biped');
  let left = [];
  try {
    if (fresh) left = await invoke('adopt_model', { folder: M.folder, model: M.path, name: M.name, character: M.character, carry, rigged: !!M.rigged });
    else await invoke('change_character', { character: M.character });
  } catch (error) {
    M.error = explain(error);
    return draw();
  }
  M = null;
  await done(fresh, carry, left);
}

function boneRow(role, joints) {
  const label = PARTS[role.name] ?? role.name;
  const lost = !role.node && !role.optional;
  const pickBone = (e) => {
    const node = e.target.value;
    change((c) => { if (node) c.bones[role.name] = node; else if (role.optional) c.bones[role.name] = ''; else delete c.bones[role.name]; });
  };
  const select = h('select', { id: `bone-${role.name}`, cls: 'f', onchange: pickBone },
    h('option', { value: '' }, role.optional ? 'немає' : 'обери кістку'),
    joints.map(([name, depth]) => h('option', { value: name, selected: name === role.node }, `${'\u2007'.repeat(depth)}${name}`)));
  return h('div', { cls: 'r' }, h('label', { for: `bone-${role.name}`, cls: `grow ${lost ? 'warn' : ''}` }, label), select);
}

/** Two legs or any other build. The engine guesses it, and the person can say otherwise. */
function kinds(found) {
  const now = M.character.kind ?? 'biped';
  const one = (kind, sign, label, does) => h('button', { type: 'button', cls: `i ${now === kind ? 'lit' : ''}`, 'aria-label': label, 'data-tip': does, 'aria-pressed': now === kind, onclick: () => now !== kind && change((c) => {
    // Bones and parts belong to the kind they were chosen for.
    Object.assign(c, { kind, bones: {}, part: [], root: null, forward: null });
  }) }, icon(sign));
  return h('div', { cls: 'r' }, h('span', { cls: 'grow' }, now === 'creature' ? 'Істота' : 'Людина чи двоногий'),
    now === 'creature' && tool('rerun', 'Повернути модель', 'На лівій картинці істота має дивитися на тебе', () => change((c) => { c.forward = WAYS[(WAYS.indexOf(c.forward ?? '+z') + 1) % WAYS.length]; })),
    one('biped', 'char', 'Людина чи двоногий', 'Дві ноги, дві руки, голова'), one('creature', 'creature', 'Істота', 'Чотири лапи, вісім, крила або зовсім без ніг'));
}

function build(found) {
  return [
    h('h2', { cls: found.limbs.length ? 'good' : 'warn', role: 'status' }, found.limbs.length ? 'З чого складається' : 'Частини тіла не знайдено'),
    found.limbs.map((limb) => h('div', { cls: 'r', 'data-tip': limb.joints.join(', ') }, h('span', { cls: 'grow' }, limb.name === 'spine' ? 'Спина' : part(limb.name)), h('span', { cls: 'm' }, LIMBS[limb.kind]))),
  ];
}

function pieces(found) {
  const c = M.character;
  const toggle = (name) => change((to) => {
    to.hide = to.hide.includes(name) ? to.hide.filter((n) => n !== name) : [...to.hide, name];
    if (to.weapon === name && to.hide.includes(name)) to.weapon = null;
  });
  const arm = (name) => change((to) => { to.weapon = to.weapon === name ? null : name; to.hide = to.hide.filter((n) => n !== name); });
  return found.parts.map((p, i) => h('div', { cls: 'r' },
    h('input', { type: 'checkbox', id: `piece-${i}`, checked: !c.hide.includes(p.name), onchange: () => toggle(p.name) }),
    h('label', { for: `piece-${i}`, cls: 'grow' }, p.name),
    p.held === 'r' && h('button', { type: 'button', cls: `o ${c.weapon === p.name ? 'lit' : ''}`, 'aria-pressed': c.weapon === p.name, 'data-tip': 'Цим персонаж б’є', onclick: () => arm(p.name) }, 'Зброя')));
}

/** Draws the screen. Nothing is shown when no model is chosen. */
export function draw() {
  const place = $('model');
  if (!M) return fill(place);
  const leave = () => { M = null; done(null); };
  if (M.rig) {
    return fill(place, h('main', { cls: M.rig.busy ? 'busy' : '' }, M.rig.main()), h('aside', { 'aria-label': 'Скелет' }, M.rig.side(leave)));
  }
  const { found, character } = M;
  const lost = found?.roles.filter((r) => !r.node && !r.optional) ?? [];
  const known = found?.roles.filter((r) => r.node || r.optional) ?? [];
  const tall = found && found.height * (character.scale ?? 1);
  const metres = tall?.toLocaleString('uk', { maximumFractionDigits: 2 });
  const wasOpen = $('all-bones')?.open;
  // A chair or a sword may have joints too. Asking for every bone of a person would make no sense there.
  const strange = lost.length > known.length;
  const picture = found?.picture
    ? h('img', { src: found.picture, alt: 'Модель спереду і збоку' })
    : h('p', { cls: 'm' }, M.busy || (lost.length && !strange ? 'Модель з’явиться, щойно знайдуться всі кістки.' : ''));
  fill(place,
    h('main', { cls: M.busy ? 'busy' : '' }, picture),
    h('aside', { 'aria-label': 'Модель' },
      M.fresh && [
        h('label', { for: 'model-name', cls: 'm' }, 'Ім’я'),
        h('input', { id: 'model-name', cls: 'f', value: M.name, onchange: async (e) => {
          M.name = e.target.value.replace(/[\\/:*?"<>|.]+/g, ' ').trim() || M.name;
          M.folder = await invoke('new_place', { name: M.name, inside: M.inside });
          draw();
        } }),
        h('div', { cls: 'r' }, h('span', { cls: 'grow m path', 'data-tip': M.folder }, M.folder),
          h('button', { type: 'button', cls: 'i', 'aria-label': 'Змінити папку', 'data-tip': 'Де лежатиме персонаж', onclick: async () => {
            const inside = await invoke('choose_place');
            if (!inside) return;
            M.inside = inside;
            M.folder = await invoke('new_place', { name: M.name, inside });
            draw();
          } }, icon('folder'))),
      ],
      M.moves?.count > 0 && M.moves.kind === (character.kind ?? 'biped') && h('div', { cls: 'r' },
        h('input', { type: 'checkbox', id: 'carry', checked: M.carry, onchange: (e) => { M.carry = e.target.checked; } }),
        h('label', { for: 'carry', cls: 'grow' }, `Перенести рухи з «${M.moves.name}»: ${M.moves.count}`),
        sign('info', 'Перенести рухи', 'm', 'Кроки підженуться під довжину ніг, і всі тести пройдуть знову. Старий персонаж лишиться як був.')),
      M.carry && found && M.moves?.count > 0 && M.moves.kind !== (character.kind ?? 'biped') && h('p', { cls: 'warn' }, `Рухи з «${M.moves.name}» сюди не перейдуть: у цього персонажа інша будова тіла.`),
      M.swap && h('div', { cls: 'r' }, h('span', { cls: 'grow' }, 'Інший персонаж із цими рухами'), tool('swap', 'Замінити персонажа', 'Обери модель, і всі рухи перейдуть на неї', M.swap)),
      M.error && h('p', { cls: 'warn', role: 'alert' }, M.error),
      found && kinds(found),
      found && character.kind === 'creature' && build(found),
      found && character.kind !== 'creature' && [
        h('h2', { cls: lost.length ? 'warn' : 'good', role: 'status' }, strange ? 'Не схоже на двоногого персонажа' : lost.length ? `Не знайдено кісток: ${lost.length}` : 'Усі кістки знайдено'),
        !strange && lost.map((r) => boneRow(r, found.joints)),
        h('details', { id: 'all-bones', open: wasOpen }, h('summary', {}, strange ? 'Вказати кістки самому' : 'Кістки'), (strange ? found.roles : known).map((r) => boneRow(r, found.joints))),
      ],
      found && [
        h('h2', {}, 'Що показувати'), pieces(found),
        h('h2', {}, 'Зріст'),
        h('div', { cls: 'r' }, h('span', { cls: `grow ${tall > 10 || tall < 0.1 ? 'warn' : ''}` }, `${metres} м`),
          h('label', { for: 'model-scale', cls: 'm' }, 'масштаб'),
          h('input', { id: 'model-scale', cls: 'f', style: { width: '90px' }, value: String(character.scale ?? 1), onchange: (e) => {
            const scale = Number(e.target.value.replace(',', '.'));
            if (scale > 0) change((c) => { c.scale = scale === 1 ? null : scale; });
          } })),
      ],
      h('div', { cls: 'buttons end' },
        h('button', { type: 'button', cls: 'b', onclick: leave }, 'Скасувати'),
        h('button', { type: 'button', cls: 'b p', disabled: !found?.complete || !!M.busy || !!M.error || (!M.fresh && !M.changed), onclick: save }, M.fresh ? 'Створити' : 'Зберегти'))));
}

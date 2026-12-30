// Adding a model and choosing what is what in it: bones, weapon, hidden pieces.
import { $, fill, h, icon, sign, tool, working } from './dom.js';
import { failed } from './errors.js';
import { lang, t } from './language.js';
import { movement, partAt } from './object.js';
import { Rig } from './rig.js';
import { LIMBS, PARTS, part } from './words.js';

const { invoke } = window.__TAURI__.core;

const EMPTY = { model: '', bones: {}, hide: [], loose: [] };
const WAYS = ['+z', '+x', '-z', '-x'];
/** A character taller or lower than this, in metres, is more likely read in a wrong unit. */
const TALLEST = 4;
const LOWEST = 0.1;
/** A scale is only offered when it gives a height that is common, well within those. */
const COMMON = [0.3, 3];
/** Scales that a file in another unit needs, the likeliest first. The last is for a file that was made much too small. */
const UNITS = [[1, t('metres, as in the file')], [0.01, t('centimetres')], [0.001, t('millimetres')], [0.0254, t('inches')], [100, t('a hundred times larger')]];
const PROBLEMS = [
  ['has no mesh', t('The file has no model in it. Choose the file with the character.')],
  ['cannot read the model', t('The file is damaged, or it is not a GLB.')],
  ['already has a character', t('This folder already has a character. Choose another one.')],
  ['pivot of what it aims at', t('Both parts have the same pivot. Choose another part to point at, or move the pivot.')],
  ['carried by the part itself', t('A part cannot point at what it carries. Choose another one.')],
  ['carry each other in a circle', t('These parts carry each other in a circle. Choose what carries them again.')],
  ['single .glb file', t('The model has to be a single GLB file.')],
];
/** A refusal that is known has its own words here, and is said once. */
const explain = (error) => {
  const known = PROBLEMS.find(([words]) => String(error).includes(words))?.[1];
  if (!known) failed(error);
  return known ?? String(error);
};

let M = null; // the model on the screen
let done;

/**
 * Lets the person pick a model file. `show` is called unless they changed their mind.
 * `given` is a file that was dropped on the window.
 * `moves` is the open character and how many clips it has, and `carry` whether they go along at first.
 * A file with motion and no model is nothing to make a character of. With a character open it is
 * returned, as `{ motion, file }`, to be added to that one.
 */
export async function pick(whenDone, show, moves, carry = false, given = null) {
  const path = given ?? await invoke('choose_model');
  if (!path) return;
  const file = path.split(/[\\/]/).at(-1);
  const name = file.replace(/\.[^.]+$/, '').replace(/[\\/:*?"<>|.]+/g, ' ').trim() || t('Character');
  done = whenDone;
  M = { fresh: true, path, name, folder: '', character: structuredClone(EMPTY), moves, carry, busy: t('Reading the model…') };
  show();
  try {
    const asked = M;
    let motion;
    if (/\.fbx$/i.test(file)) {
      const made = await convert(path);
      Object.assign(asked, { path: made.path, missing: made.missing });
      motion = made.motion;
    } else motion = await invoke('motion_only', { path });
    // The person may have left the screen meanwhile.
    if (M !== asked) return;
    if (motion && moves) {
      M = null;
      await done(null);
      return { motion: asked.path, file };
    }
    if (motion) {
      Object.assign(M, { error: t('This file holds only motion, without a model. Choose the file with the character. To add the motion to a character, open the character and drop the file on it.'), busy: '' });
      return draw();
    }
    M.folder = await invoke('new_place', { name });
  } catch (error) {
    Object.assign(M, { error: explain(error), busy: '' });
    return draw();
  }
  await examine(true);
}

async function convert(path) {
  M.busy = t('Converting the FBX…');
  draw();
  const [{ fbxToGlb }, bytes] = await Promise.all([import('./vendor/convert.js'), invoke('read_model', { path })]);
  const beside = async (names) => {
    const { path: found, looked } = await invoke('find_texture', { model: path, names });
    return { looked, bytes: found && await invoke('read_model', { path: found }) };
  };
  let made;
  try {
    made = await fbxToGlb(bytes, M.name, beside);
  } catch (error) {
    // The file is refused. This is not a mistake of the window.
    throw String(error?.message ?? error);
  }
  return { path: await invoke('keep_model', new Uint8Array(made.glb)), missing: made.missing, motion: made.motion };
}

/** The pictures that the model names and that could not be had, so that nobody takes grey for its colour. */
function without(missing) {
  return missing.length > 0 && h('div', { id: 'missing-textures', role: 'alert' },
    h('p', { cls: 'warn' }, t('Textures not found: {n}. The model is shown without them.', { n: missing.length })),
    missing.map((m) => h('p', { cls: 'm path' }, m.unreadable
      ? t('{name}: this picture cannot be read. Save it as PNG or JPEG beside the model.', { name: m.name })
      : t('{name}: looked for in {places}', { name: m.name, places: m.looked.join(', ') || '-' }))));
}

/** Whether leaving now would lose what the person chose. */
export const unsaved = () => !!M && (M.fresh || !!M.changed);

/** Shows the character of the open project. It says so at once, before the first answer of the program. */
export async function edit(whenDone, swap) {
  done = whenDone;
  const asked = M = { loading: true };
  draw();
  const [path, character] = await invoke('character');
  // The person may have left the screen, or started to add another model.
  if (M !== asked) return;
  M = { fresh: false, path, name: '', folder: '', character: { ...structuredClone(EMPTY), ...character }, swap, busy: t('Reading the model…') };
  draw();
  await examine(false);
}

/** The kind that the person has chosen, which the last answer may not be about yet. */
const kindOf = (character) => character.kind ?? 'biped';

/** The part of an object that is shown moving. */
const chosen = (model) => (model.at && partAt(model.character, model.at)?.name) || null;

let latest = 0;
async function examine(guess) {
  const turn = ++latest;
  const model = M;
  const asked = { asked: kindOf(model.character), part: chosen(model) };
  try {
    // The answer first. The picture of a part that moves takes longer, and is asked for after it.
    const found = await invoke('examine', { model: model.path, character: model.character, part: null });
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
    Object.assign(model, { found: { ...found, ...asked, part: null }, error: '', busy: '' });
    if (asked.part) {
      draw();
      const shown = await invoke('examine', { model: model.path, character: model.character, part: asked.part });
      if (turn !== latest || model !== M) return;
      model.found = { ...shown, ...asked };
    }
  } catch (error) {
    if (turn !== latest || model !== M) return;
    if (model.fresh && !model.rigged && String(error).includes('has no skeleton')) {
      // Nothing in the shape says whether it is a body, so the person does. An object needs no skeleton to be shown.
      model.ask = true;
      become(model.character, 'object');
      return examine(false);
    }
    Object.assign(model, { error: explain(error), busy: '' });
  }
  draw();
}

/** Shown for a model without a skeleton: a body gets one, and a thing does not need it. */
function question(leave) {
  const answer = (kind, go) => h('button', { type: 'button', cls: 'version', disabled: !!M.busy, onclick: () => { M.ask = false; go(); } },
    icon(KINDS[kind][0]), h('span', { cls: 'grow' }, h('b', {}, KINDS[kind][1]), h('br'), h('span', { cls: 'm' }, kind === 'biped' ? t('It gets a skeleton here') : KINDS[kind][2])));
  return [
    h('h2', {}, t('What is it?')),
    answer('biped', () => { become(M.character, 'biped'); rig(M); }),
    answer('object', draw),
    without(M.missing ?? []),
    h('div', { cls: 'buttons end' }, h('button', { type: 'button', cls: 'b', onclick: leave }, t('Cancel'))),
  ];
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

function change(apply) {
  apply(M.character);
  M.changed = true;
  M.busy = t('Checking…');
  draw();
  examine(false);
}

async function save() {
  const { fresh } = M;
  const carry = M.carry && M.moves?.kind === kindOf(M.character);
  // The bones of a biped say where its front is.
  const character = kindOf(M.character) === 'biped' ? { ...M.character, forward: null } : M.character;
  let left = [];
  try {
    if (fresh) left = await invoke('adopt_model', { folder: M.folder, model: M.path, name: M.name, character, carry, rigged: !!M.rigged });
    else await invoke('change_character', { character });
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
    h('option', { value: '' }, role.optional ? t('none') : t('choose a bone')),
    joints.map(([name, depth]) => h('option', { value: name, selected: name === role.node }, `${'\u2007'.repeat(depth)}${name}`)));
  return h('div', { cls: 'r' }, h('label', { for: `bone-${role.name}`, cls: `grow ${lost ? 'warn' : ''}` }, label), select);
}

/**
 * Bones, parts and a weapon belong to the kind they were chosen for, and come back with it. The rest
 * of what the person chose, such as the front and the height, goes for every kind.
 */
function become(character, kind) {
  const { bones = {}, part: parts = [], root = null, weapon = null } = character;
  M.chosenAs = { ...M.chosenAs, [kindOf(character)]: { bones, part: parts, root, weapon } };
  Object.assign(character, { kind, bones: {}, part: [], root: null, weapon: null }, M.chosenAs[kind]);
}

/** Selecting a piece changes nothing, so only the picture of its motion may still have to be drawn. */
function choose(node) {
  M.at = node;
  const moved = chosen(M);
  draw();
  if (moved && M.found.part !== moved) examine(false);
}

const KINDS = {
  biped: ['char', t('Person or other biped'), t('Two legs, two arms and a head')],
  creature: ['creature', t('Creature'), t('Four legs, eight, wings, or no legs at all')],
  object: ['cube', t('Object'), t('A door, weapon, vehicle or machine: stiff parts that turn and slide')],
};

/** What the model is. The engine guesses it, and the person can say otherwise. */
function kinds() {
  const now = kindOf(M.character);
  return h('div', { cls: 'r' }, h('span', { cls: 'grow' }, KINDS[now][1]),
    now !== 'biped' && tool('rerun', t('Turn the model'), t('It should face you in the left picture'), () => change((c) => {
      const from = WAYS.indexOf(c.forward ?? '+z');
      c.forward = WAYS[(from + 1) % WAYS.length];
    })),
    Object.entries(KINDS).map(([kind, [picture, label, does]]) => h('button', { type: 'button', cls: `i ${now === kind ? 'lit' : ''}`, 'aria-label': label, 'data-tip': does, 'aria-pressed': now === kind, onclick: () => {
      if (now === kind) return;
      M.at = null;
      // Which way the model was seen to face goes along, or it would stand sideways as another kind.
      const faced = M.found?.asked === now && M.found.forward !== '+z' ? M.found.forward : null;
      change((c) => {
        if (faced) c.forward ??= faced;
        become(c, kind);
      });
    } }, icon(picture))));
}

function build(found) {
  return [
    h('h2', { cls: found.limbs.length ? 'good' : 'warn', role: 'status' }, found.limbs.length ? t('What it is made of') : t('No body parts found')),
    found.limbs.map((limb) => h('div', { cls: 'r', 'data-tip': limb.joints.join(', ') }, h('span', { cls: 'grow' }, limb.name === 'spine' ? t('Spine') : part(limb.name)), h('span', { cls: 'm' }, LIMBS[limb.kind]))),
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
    p.held === 'r' && h('button', { type: 'button', cls: `o ${c.weapon === p.name ? 'lit' : ''}`, 'aria-pressed': c.weapon === p.name, 'data-tip': t('The character strikes with it'), onclick: () => arm(p.name) }, t('Weapon'))));
}

/**
 * A word about a height that hardly anyone means, with the scale that would make it a usual one.
 * Nothing is forbidden: a dragon may well be that tall.
 */
function unusual(height, scale) {
  const tall = height * scale;
  if (!(tall > TALLEST || tall < LOWEST)) return null;
  const fits = ([to]) => to !== scale && height * to >= COMMON[0] && height * to <= COMMON[1];
  const [to, unit] = UNITS.find(fits) ?? [];
  const words = tall > TALLEST ? t('Very tall. Is the file in another unit?') : t('Very small. Is the file in another unit?');
  return h('div', { id: 'unusual' }, h('p', { cls: 'warn' }, to ? words : tall > TALLEST ? t('Very tall. If it should not be, type a smaller scale.') : t('Very small. If it should not be, type a larger scale.')),
    to && h('button', { type: 'button', cls: 'o', 'data-tip': t('Sets the scale to {scale}', { scale: to }), onclick: () => change((c) => { c.scale = to === 1 ? null : to; }) },
      t('Use {unit}: {n} m', { unit, n: (height * to).toLocaleString(lang, { maximumFractionDigits: 2 }) })));
}

/** Draws the screen. Nothing is shown when no model is chosen. */
export function draw() {
  const place = $('model');
  if (!M) return fill(place);
  const leave = () => { M = null; done(null); };
  if (M.loading) {
    return fill(place, h('main', {}, working(t('Reading the model…'))), h('aside', { 'aria-label': t('Model') },
      h('div', { cls: 'buttons end' }, h('button', { type: 'button', cls: 'b', onclick: leave }, t('Cancel')))));
  }
  if (M.rig) {
    return fill(place, h('main', { cls: M.rig.busy ? 'busy' : '' }, M.rig.main()), h('aside', { 'aria-label': t('Skeleton') }, M.rig.side(leave)));
  }
  const { found, character } = M;
  const lost = found?.roles.filter((r) => !r.node && !r.optional) ?? [];
  const known = found?.roles.filter((r) => r.node || r.optional) ?? [];
  const tall = found && found.height * (character.scale ?? 1);
  const metres = tall?.toLocaleString(lang, { maximumFractionDigits: 2 });
  const wasOpen = $('all-bones')?.open;
  // A chair or a sword may have joints too. Asking for every bone of a person would make no sense there.
  const strange = lost.length > known.length;
  // Nothing is concluded about a kind before the program has answered about it.
  const answered = found?.asked === kindOf(character);
  const moved = chosen(M);
  const moving = moved && found?.part === moved && found.moving;
  const drawing = moved && found && found.part !== moved && !M.error;
  const picture = found?.picture
    ? h('img', { src: moving || found.picture, alt: t('The model from the front and the side') })
    : !M.busy && h('p', { cls: 'm' }, lost.length && !strange ? t('The model appears as soon as every bone is found.') : '');
  const busy = (M.busy || drawing) && working(M.busy || t('Checking…'));
  if (M.ask && !M.error) return fill(place, h('main', { cls: M.busy ? 'busy' : '' }, picture, busy), h('aside', { 'aria-label': t('Model') }, question(leave)));
  fill(place,
    h('main', { cls: M.busy || drawing ? 'busy' : '' }, picture, busy),
    h('aside', { 'aria-label': t('Model') },
      M.fresh && [
        h('label', { for: 'model-name', cls: 'm' }, t('Name')),
        h('input', { id: 'model-name', cls: 'f', value: M.name, onchange: async (e) => {
          M.name = e.target.value.replace(/[\\/:*?"<>|.]+/g, ' ').trim() || M.name;
          M.folder = await invoke('new_place', { name: M.name, inside: M.inside });
          draw();
        } }),
        h('div', { cls: 'r' }, h('span', { cls: 'grow m path', 'data-tip': M.folder }, M.folder),
          h('button', { type: 'button', cls: 'i', 'aria-label': t('Change the folder'), 'data-tip': t('Where the character will be kept'), onclick: async () => {
            const inside = await invoke('choose_place');
            if (!inside) return;
            M.inside = inside;
            M.folder = await invoke('new_place', { name: M.name, inside });
            draw();
          } }, icon('folder'))),
      ],
      M.moves?.count > 0 && M.moves.kind === kindOf(character) && h('div', { cls: 'r' },
        h('input', { type: 'checkbox', id: 'carry', checked: M.carry, onchange: (e) => { M.carry = e.target.checked; } }),
        h('label', { for: 'carry', cls: 'grow' }, t('Bring over the clips of “{name}”: {n}', { name: M.moves.name, n: M.moves.count })),
        sign('info', t('Bring over the clips'), 'm', t('Steps are fitted to the length of the legs, and all tests run again. The old character stays as it was.'))),
      M.carry && found && M.moves?.count > 0 && M.moves.kind !== kindOf(character) && h('p', { cls: 'warn' }, t('The clips of “{name}” cannot come along: this character has another build.', { name: M.moves.name })),
      M.swap && h('div', { cls: 'r' }, h('span', { cls: 'grow' }, t('Another character with these clips')), tool('swap', t('Swap the character'), t('Choose a model, and all clips move to it'), M.swap)),
      M.error && h('p', { cls: 'warn', role: 'alert' }, M.error),
      without([...(M.missing ?? []), ...(found?.missing ?? [])]),
      found && kinds(),
      found && !answered && !M.error && working(t('Checking…')),
      answered && character.kind === 'creature' && build(found),
      answered && character.kind === 'object' && movement({ found, character, at: M.at, choose, change: (apply) => change(apply) }),
      answered && kindOf(character) === 'biped' && [
        h('h2', { cls: lost.length ? 'warn' : 'good', role: 'status' }, strange ? t('This does not look like a biped') : lost.length ? t('Bones not found: {n}', { n: lost.length }) : t('All bones found')),
        !strange && lost.map((r) => boneRow(r, found.joints)),
        h('details', { id: 'all-bones', open: wasOpen }, h('summary', {}, strange ? t('Name the bones yourself') : t('Bones')), (strange ? found.roles : known).map((r) => boneRow(r, found.joints))),
      ],
      found && [
        found.parts.length > 12
          ? h('details', { id: 'all-pieces', open: $('all-pieces')?.open }, h('summary', {}, t('What to show')), pieces(found))
          : [h('h2', {}, t('What to show')), pieces(found)],
        h('h2', {}, t('Height')),
        h('div', { cls: 'r' }, h('span', { cls: `grow ${tall > TALLEST || tall < LOWEST ? 'warn' : ''}` }, t('{n} m', { n: metres })),
          h('label', { for: 'model-scale', cls: 'm' }, t('scale')),
          h('input', { id: 'model-scale', cls: 'f', style: { width: '90px' }, value: String(character.scale ?? 1), onchange: (e) => {
            const scale = Number(e.target.value.replace(',', '.'));
            if (scale > 0) change((c) => { c.scale = scale === 1 ? null : scale; });
          } })),
        unusual(found.height, character.scale ?? 1),
      ],
      h('div', { cls: 'buttons end' },
        h('button', { type: 'button', cls: 'b', onclick: leave }, t('Cancel')),
        h('button', { type: 'button', cls: 'b p', disabled: !found?.complete || !!M.busy || !!M.error || (!M.fresh && !M.changed), onclick: save }, M.fresh ? t('Create') : t('Save')))));
}

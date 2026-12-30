import { $, fill, h, icon, sign, tool, working } from './dom.js';
import { alreadyTold, failed, toast } from './errors.js';
import * as agents from './agents.js';
import * as character from './character.js';
import * as exporting from './export.js';
import { Flat } from './flat.js';
import * as sprites from './sprites.js';
import { Stage } from './stage.js';
import { tips } from './tip.js';
import { change, count, lang, other, page, t } from './language.js';
import { watch } from './updates.js';
import { drawLines, drawPoses, tall } from './timeline.js';
import { CHECKS, about, ago, harmed, measured, named, part, wanted, worstFrame } from './words.js';

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

/** An agent that did something this recently counts as working. */
const WORKING = 120_000;
const COLUMNS = 3;
const calm = matchMedia('(prefers-reduced-motion: reduce)');

const S = {
  tab: 'clip', data: null, id: null, agents: [], // names of the connected agents
  version: null, // null shows the file as it is now
  clip: null, before: null, beforeVersion: null, error: '', pictures: '',
  time: 0, playing: false, speed: 1, tool: 'look', side: 'over', follow: true, compare: false,
  grid: false, cells: [], picked: null, rejecting: false, query: '', pending: null, cell: null,
  mode: 'main', made: null, spriteError: '',
  baking: false, drawing: false, reading: false, // slow work that the screen says it is doing
  picturesOf: '', cellsOf: '',
  home: false, recent: [], recentText: '', // the launch screen, also while a character is open
  starting: null, startingClip: null, // the character that the window was started with, while it is read
};
/** A bone, a part or a row in words. Bones of cloth, fingers and the face are told by what they belong to. */
function partName(name) {
  const [kind, of] = stage?.model?.names?.[name] ?? [];
  return kind === 'cloth' ? named(of) : part(of ?? name, S.data?.flat);
}
const kept = new Map(); // motion and pictures that were read already
let stage; // the view that suits the open character: `solid` or `flat`
let solid;
let flat;
let dirty = true;
let skew = 0; // difference between this clock and the one that wrote the times
let latest = 0;

/** An animation that came with the model looks like a clip, but nobody can change it. */
const came = (o) => ({ ...o, own: true, current: null, accepted: null, versions: [], checks: [], variants: null });
const item = () => { const c = S.data?.clips.find((one) => one.id === S.id) ?? S.data?.own.find((one) => one.id === S.id); return c && !c.versions ? came(c) : c; };
const title = (id) => [...S.data.clips, ...S.data.own].find((c) => c.id === id)?.name ?? id;
const openMarks = (id) => S.data.marks.filter((m) => m.clip === id && !m.answer);
const frame = () => Math.round(S.time);
const shownVersion = () => S.version ?? item()?.current ?? null;
const busy = () => !!S.data && Date.now() - skew - S.data.activity.at < WORKING;

// ---- Loading ----

async function ask(command, input) {
  try {
    return await invoke(command, input);
  } catch (error) {
    console.error(command, error);
    toast(String(error), true);
    throw alreadyTold(String(error));
  }
}

async function remember(command, input) {
  // The file itself does change, and then has another stamp.
  const stamp = input.version === null ? S.data.clips.find((c) => c.id === input.id)?.stamp : null;
  const key = JSON.stringify([command, input, stamp]);
  if (!kept.has(key)) kept.set(key, invoke(command, input).catch((e) => { kept.delete(key); throw e; }));
  return kept.get(key);
}

/** Shows the character: a model in 3D, or a drawing made of parts. */
async function loadModel() {
  const block = await ask('model');
  const size = new DataView(block).getUint32(0, true);
  const model = JSON.parse(new TextDecoder().decode(new Uint8Array(block, 4, size)));
  stage = model.flat ? flat : solid;
  await stage.load(model, block, 4 + size);
}

/**
 * Reads the project again. Called at the start and whenever any file in it changes.
 * One that is overtaken by a later one ends together with it, so after it the window is always up to date.
 */
function refresh() {
  refreshing = readAll();
  return refreshing;
}
let refreshing;
let unsettled;

async function readAll() {
  const turn = ++latest;
  const data = await ask('overview');
  if (turn !== latest) return refreshing;
  const before = S.data;
  const moved = before?.root !== data.root;
  skew = Date.now() - data.now;
  S.data = data;
  // A clip that cannot be read and was written a moment ago may still be on its way.
  clearTimeout(unsettled);
  if (data.clips.some((c) => c.unsettled)) unsettled = setTimeout(() => refresh().catch(failed), 700);
  if (moved || before.read !== data.read || !stage.model) {
    kept.clear();
    // The old clip does not fit the new body.
    if (moved) Object.assign(S, { clip: null, shownId: null });
    try {
      await loadModel();
    } catch (error) {
      stage.model = null; // so that the next look tries again
      throw error;
    }
    opening(null);
    if (turn !== latest) return refreshing;
  }
  if ((moved && before) || !item()) {
    Object.assign(S, { id: (data.clips[0] ?? data.own[0])?.id ?? null, version: null, clip: null, before: null, grid: false, time: 0, made: null });
  }
  const news = data.activity;
  if (before && !moved && news.at !== before.activity.at && news.clip && S.follow && data.clips.some((c) => c.id === news.clip)) {
    if (news.clip !== S.id) Object.assign(S, { id: news.clip, time: 0, grid: false, picked: null });
    Object.assign(S, { tab: 'clip', mode: 'main', side: 'agent', version: null });
    if (news.tool === 'varied') await openGrid();
  }
  await show();
}

/** Loads what the current choice needs, then draws everything. */
async function show() {
  const { id, version } = S;
  if (id) {
    try {
      const clip = await remember('clip', { id, version });
      if (S.id !== id || S.version !== version) return;
      const same = S.clip && S.shownId === id;
      S.clip = clip;
      S.shownId = id;
      S.error = '';
      S.time = Math.min(S.time, clip.frames);
      if (!same) stage.framed = false;
    } catch (error) {
      if (S.id !== id) return;
      failed(error);
      S.error = String(error);
      // While the agent is in the middle of an edit the last good motion stays on the screen.
      if (S.shownId !== id) S.clip = null;
    }
    await compareWith();
    // The variants that are on the screen may have been made again, or be gone.
    if (S.grid && cellsOf() !== S.cellsOf) await openGrid();
  } else {
    S.grid = false;
    // A new character has no clips yet, and stands as it was made.
    const still = await invoke('rest').catch((error) => { failed(error, t('The model cannot be shown')); return null; });
    Object.assign(S, { clip: still, shownId: null, error: '', before: null, beforeVersion: null });
    stage.framed = false;
  }
  render();
  pictures();
  makeSprites();
}

/** Bakes the atlas again when the clip or the settings changed. Only the latest bake ends the waiting. */
async function makeSprites() {
  const { id, clip, version } = S;
  if (S.mode !== 'sprites' || !clip || !id) return waiting({ baking: false });
  const settings = S.data.sprites;
  const turn = ++bakes;
  if (settings.error) { Object.assign(S, { made: null, spriteError: settings.error, baking: false }); return side(); }
  S.spriteError = '';
  waiting({ baking: true });
  try {
    const made = await sprites.open(await remember('sprites', { id, version, settings }));
    if (S.id === id && S.version === version && S.data.sprites === settings) S.made = { ...made, crisp: settings.pixel };
  } catch (error) {
    failed(error);
    if (turn === bakes && S.id === id) Object.assign(S, { made: null, spriteError: String(error) });
  }
  if (turn === bakes && !choices) waiting({ baking: false });
}
let bakes = 0;
/** Changed settings that are being saved. A bake that ends meanwhile was made with older ones. */
let choices = 0;

/** Draws again what tells of slow work. */
function waiting(state) {
  Object.assign(S, state);
  if (S.data && S.mode === 'sprites' && S.tab === 'clip') side();
  busyNote();
  dirty = true;
}

/** The word over the view while there is nothing to see yet. */
function busyNote() {
  const text = S.mode === 'sprites' ? S.baking && t('Making the sprites…') : S.reading && t('Reading the variants…');
  const place = $('working');
  place.hidden = !text;
  // The same words stay as they are, so that the turning mark does not start over.
  if (text && place.textContent !== text) fill(place, working(text));
  if (!text) fill(place);
}

async function changeSprites(settings) {
  S.data.sprites = settings;
  // Saving the settings waits for a bake that is under way.
  waiting({ baking: true });
  choices++;
  try {
    await ask('set_sprites', { settings });
  } catch (error) {
    if (choices === 1) waiting({ baking: false });
    throw error;
  } finally {
    choices--;
  }
  await makeSprites();
}

async function saveSprites() {
  toast(t('Saved: {path}', { path: await ask('save_sprites', { id: S.id, version: S.version }) }));
}

async function compareWith() {
  const versions = item()?.versions ?? [];
  const shown = shownVersion();
  const earlier = versions.filter((v) => shown === null || v.number < shown).at(-1);
  S.beforeVersion = earlier?.number ?? null;
  S.before = null;
  if (!S.compare || !earlier) return;
  try {
    S.before = await remember('clip', { id: S.id, version: earlier.number });
  } catch (error) {
    S.compare = false;
    failed(error, t('v{n} cannot be read', { n: earlier.number }));
  }
}

/** The pictures on the pose cards. Those of another clip or version do not stay while the new ones are drawn. */
async function pictures() {
  const { id, clip } = S;
  const turn = ++strips;
  if (!clip || !id) { S.drawing = false; return; }
  const version = shownVersion();
  // By what was chosen: a file that was just edited has no version number yet, and is still the same clip.
  const key = `${id} ${S.version}`;
  if (S.picturesOf !== key) Object.assign(S, { pictures: '', picturesOf: key });
  const frames = clip.keys.map((k) => Math.round(k.frame));
  S.drawing = !S.pictures;
  controls();
  poses();
  try {
    const strip = await remember('strip', { id, version, frames, size: 112 });
    if (S.id === id && S.clip === clip) S.pictures = strip;
  } catch (error) {
    // A file that cannot be read keeps the pictures of its last good state, and the bar says why.
    failed(error, S.error ? undefined : t('The pose pictures could not be drawn'));
  }
  if (turn !== strips) return;
  S.drawing = false;
  controls();
  poses();
}
let strips = 0;

/** Puts a small picture on an element when it is ready. */
function painted(element, id, version, frames, size) {
  remember('strip', { id, version, frames, size }).then((url) => { element.style.backgroundImage = `url(${url})`; },
    (error) => failed(error, t('A picture could not be drawn')));
  return element;
}

const middle = (c) => c.checks?.find((k) => k.kind === 'hit')?.value ?? 0;
const thumb = (c) => c.error ? h('span', { cls: 'thumb' }) : painted(h('span', { cls: 'thumb' }), c.id, c.current, [middle(c)], 80);

// ---- Actions ----

function select(id) {
  Object.assign(S, { tab: 'clip', id, tool: 'look', made: null, version: null, time: 0, grid: false, picked: null, rejecting: false, pictures: '' });
  closeNote();
  return show();
}

function seek(to) {
  S.playing = false;
  S.time = Math.min(Math.max(to, 0), S.clip?.frames ?? 0);
  controls();
  poses();
  dirty = true;
}

function play(on = !S.playing) {
  if (on && S.clip && S.time >= S.clip.frames) S.time = 0;
  S.playing = on;
  closeNote();
  controls();
  poses();
}

/** Which files the variants on the screen came from. */
const cellsOf = () => JSON.stringify([S.id, item()?.variants?.items.map((one) => one.file)]);

async function openGrid() {
  const { id } = S;
  const all = item()?.variants?.items ?? [];
  const of = cellsOf();
  S.reading = true;
  busyNote();
  const read = await Promise.allSettled(all.map((_, index) => invoke('variant', { id, index })));
  S.reading = false;
  busyNote();
  if (S.id !== id) return;
  S.cells = read.map((one) => one.value ?? null);
  Object.assign(S, { grid: S.cells.some(Boolean), cellsOf: of, picked: null });
  const bad = read.flatMap((one, i) => (one.status === 'rejected' ? [{ number: i + 1, why: one.reason }] : []));
  if (bad.length) {
    console.error('variant', bad);
    toast(S.grid
      ? t('Variants that could not be read: {numbers}. {text}', { numbers: bad.map((one) => one.number).join(', '), text: String(bad[0].why) })
      : t('The variants cannot be shown: {text}', { text: String(bad[0].why) }), true);
  }
  if (S.grid && !calm.matches) S.playing = true;
}

async function accept() {
  const c = item();
  const version = c.current ?? await ask('keep', { id: c.id });
  const on = c.accepted !== version;
  await ask('accept', { id: c.id, version: on ? version : null });
  toast(on ? t('“{name}”, v{n}: accepted.', { name: c.name, n: version }) : t('“{name}”: no longer accepted.', { name: c.name }));
}

async function copy(text) {
  try {
    await navigator.clipboard.writeText(text);
  } catch (error) {
    console.error(error);
    return toast(t('It could not be copied. Copy it by hand: {text}', { text }), true);
  }
  toast(t('Copied: {text}', { text }));
}

function phaseAt(at) {
  const key = S.clip?.keys.find((k) => k.frame === at);
  return key ? key.phase ?? key.pose : null;
}

function openNote(hit, x, y) {
  S.playing = false;
  S.pending = { part: hit, frame: frame(), phase: phaseAt(frame()) };
  const view = $('view');
  const note = $('note');
  const { part: name, phase } = S.pending;
  $('note-where').textContent = [name ? partName(name) : t('Whole pose'), phase ? t('pose “{pose}”', { pose: phase }) : t('frame {from}', { from: frame() })].join(', ');
  note.style.left = `${Math.min(x + 24, view.clientWidth - 262)}px`;
  note.style.top = `${Math.min(Math.max(10, y - 40), view.clientHeight - 160)}px`;
  note.hidden = false;
  $('note-text').value = '';
  $('note-text').focus();
  controls();
  dirty = true;
}

function closeNote() {
  S.pending = null;
  $('note').hidden = true;
  dirty = true;
}

async function addMark(event) {
  event.preventDefault();
  const text = $('note-text').value.trim();
  if (!text || !S.pending) return;
  await ask('add_mark', { mark: { clip: S.id, ...S.pending, text } });
  closeNote();
  S.tool = 'look';
  S.side = 'over';
}

let picking = false;
/** Opens the screen for a new model, once one is picked. */
async function addModel(carry = false, file = null) {
  if (picking) return;
  picking = true;
  let motion;
  try {
    motion = await character.pick(leaveModel, () => { S.tab = 'model'; render(); }, S.data && !S.home && !S.data.flat && { name: S.data.name, count: S.data.clips.length, kind: S.data.kind }, carry, file);
  } catch (error) {
    failed(error, t('The model could not be opened'));
  } finally {
    picking = false;
  }
  if (motion) await offerMotion(motion).catch((error) => failed(error, t('The motion could not be added')));
}

/** A file with motion and no model, dropped or chosen while a character is open. */
async function offerMotion({ motion, file }) {
  const stem = file.replace(/\.[^.]+$/, '');
  const fit = await invoke('motion_fit', { path: motion, name: stem });
  const close = () => { $('dialog').hidden = true; };
  const names = (list) => list.length > 12 ? `${list.slice(0, 12).join(', ')}, … (${list.length})` : list.join(', ');
  const add = async () => {
    close();
    try {
      const added = await invoke('add_motion', { name: stem });
      await refresh();
      S.tab = 'clip';
      select(`own:${added[0]}`);
      render();
      toast(t('Added to “From the model”: {names}.', { names: names(added) }));
    } catch (error) {
      failed(error, t('The motion could not be added'));
    }
  };
  fill($('dialog'), h('section', { role: 'dialog', 'aria-label': t('Add motion'), 'aria-modal': true },
    h('h2', {}, t('Add to “{name}”?', { name: S.data.name })),
    h('p', {}, t('“{file}” holds only motion, without a model.', { file })),
    h('p', {}, t('Animations: {names}', { names: names(fit.animations) })),
    h('p', { cls: fit.refused ? 'warn' : '' }, t('Bones that it moves and the character has: {matched} of {moved}.', { matched: fit.matched, moved: fit.moved })),
    fit.unknown.length > 0 && h('p', { cls: 'm' }, t('Not in the character, and left out: {names}', { names: names(fit.unknown) })),
    fit.absent.length > 0 && h('p', { cls: 'm' }, t('Not in the file, and will stay still: {names}', { names: names(fit.absent) })),
    fit.retargeted && !fit.refused && h('p', { cls: 'm' }, t('The bones of the file are set along other axes than the character’s, so the motion is turned to fit. Watch it before you use it.')),
    fit.refused && h('p', { cls: 'warn', role: 'alert' }, t('The skeletons do not fit, so this motion cannot be added.')),
    h('div', { cls: 'buttons', style: { justifyContent: 'flex-end', marginTop: '16px' } },
      h('button', { type: 'button', cls: 'b', id: 'dialog-close', onclick: close }, fit.refused ? t('Done') : t('Cancel')),
      !fit.refused && h('button', { type: 'button', cls: 'b p', id: 'dialog-add', onclick: add }, t('Add motion')))));
  $('dialog').hidden = false;
  $(fit.refused ? 'dialog-close' : 'dialog-add').focus();
}

/** The file of an added motion is deleted only after the person agreed. All animations in it go. */
function askRemove({ name, file }) {
  const names = S.data.own.filter((o) => o.file === file).map((o) => o.name);
  const close = () => { $('dialog').hidden = true; };
  const remove = async () => {
    close();
    try {
      await invoke('remove_motion', { name });
      await refresh();
      toast(t('Removed: {names}.', { names: names.join(', ') }));
    } catch (error) {
      failed(error, t('The motion could not be removed'));
    }
  };
  fill($('dialog'), h('section', { role: 'dialog', 'aria-label': t('Remove the added motion'), 'aria-modal': true },
    h('h2', {}, t('Remove the added motion')),
    h('p', {}, t('The file “{file}” is deleted, with: {names}', { file, names: names.join(', ') })),
    h('div', { cls: 'buttons', style: { justifyContent: 'flex-end', marginTop: '16px' } },
      h('button', { type: 'button', cls: 'b', id: 'dialog-close', onclick: close }, t('Cancel')),
      h('button', { type: 'button', cls: 'b p', id: 'dialog-add', onclick: remove }, t('Delete')))));
  $('dialog').hidden = false;
  $('dialog-close').focus();
}

/** `fresh` says whether a new character was made. It is null when nothing was saved. */
async function leaveModel(fresh, carried, left = []) {
  S.tab = carried ? 'tests' : 'clip';
  if (fresh === null) return render();
  S.home = false;
  try {
    await refresh();
  } catch (error) {
    render();
    throw error;
  }
  if (carried) {
    const good = S.data.clips.filter((c) => c.passed).length;
    toast([t('Clips brought over: {all}, passed the tests: {good}.', { all: S.data.clips.length, good }), left.length > 0 && t('These do not suit this body: {names}.', { names: left.join(', ') })].filter(Boolean).join(' '), left.length > 0);
    return;
  }
  toast(fresh ? t('The character is ready.') : t('The character is changed, and all clips are checked again.'));
}

// ---- Drawing ----

const update = $('update');

/** One panel that cannot be drawn does not keep the others from the screen. */
function attempt(draw) {
  try {
    draw();
  } catch (error) {
    failed(error);
  }
}

function render() {
  const open = !!S.data && !S.home;
  $('first').hidden = open || S.tab === 'model';
  $('work').hidden = !open || S.tab !== 'clip';
  $('tests').hidden = !open || S.tab !== 'tests';
  $('export').hidden = !open || S.tab !== 'export';
  $('model').hidden = S.tab !== 'model';
  document.querySelector('header').hidden = document.querySelector('footer').hidden = !open && S.tab !== 'model';
  attempt(header);
  // The launch screen has no header, so the offer of a new version moves there and back.
  if (open || S.tab === 'model') $('add').before(update);
  if (S.tab === 'model') return attempt(character.draw);
  if (!open) return attempt(first);
  if (S.tab === 'tests') attempt(tests);
  else if (S.tab === 'export') attempt(() => exporting.screen(S.data));
  else [toolbar, clips, grid, bar, controls, poses, side, busyNote].forEach(attempt);
  attempt(footer);
  dirty = true;
}

/** The screen of the open character: its model, bones, weapon and height. */
async function editCharacter() {
  S.tab = 'model';
  const edit = character.edit(leaveModel, S.data.clips.length > 0 && (() => addModel(true)));
  render();
  try {
    await edit;
  } catch (error) {
    failed(error, t('The character could not be read'));
    S.tab = 'clip';
    render();
  }
}

function header() {
  const tab = (id, name, label, tip, go, more) => h('button', { type: 'button', 'aria-label': label, 'data-tip': tip, 'aria-current': S.tab === id, onclick: go }, icon(name), S.tab === id && label, more);
  const open = (id) => () => { S.tab = id; render(); };
  const all = S.data?.clips.flatMap((c) => c.checks ?? []) ?? [];
  const good = all.filter((k) => k.passed).length;
  const sound = good === all.length && !S.data?.clips.some((c) => c.error);
  fill($('tabs'), S.data ? [
    tab('clip', 'clips', t('Clips'), t('Every motion of the character'), open('clip')),
    tab('tests', 'tests', t('Tests'), sound ? t('The whole set of clips passed') : t('Some clips need fixing'), open('tests'), all.length > 0 && h('span', { cls: `num ${sound ? '' : 'warn'}` }, `${good}/${all.length}`)),
    !S.data.flat && tab('model', 'char', t('Character'), t('Model, bones, weapon and height'), editCharacter),
    S.data.clips.length > 0 && tab('export', 'export', t('Export'), t('Take the clips to a game engine'), open('export')),
  ] : []);
  $('title').textContent = S.data?.name ?? '';
  $('keep').hidden = !S.data?.temporary;
  // An agent speaks only while it works, so a quiet one is still connected. It is also the same in every folder.
  const { agent, at } = S.data?.activity ?? {};
  const known = agent || S.agents.join(', ');
  const state = at ? busy() ? known || t('Agent') : `${known || t('Agent')}, ${ago(Date.now() - skew - at)}` : known || t('Connect an agent');
  $('agent').dataset.tip = busy() ? t('The agent is working') : at ? t('The agent waits for your request. The time shows its last step.') : known ? t('The agent has not worked with this character yet') : t('Shows how to connect one');
  fill($('agent'), h('span', { cls: `dot${busy() ? ' live' : known ? ' idle' : ''}` }), state);
}

function toolbar() {
  const c = item();
  const layer = (key, name, label, tip) => tool(name, label, tip, () => { stage.layers[key] = !stage.layers[key]; toolbar(); dirty = true; }, { on: stage.layers[key] });
  const mode = (key, label, tip, cls) => tool(key, label, tip, () => { S.tool = key; if (key === 'mark') { play(false); S.grid = false; } closeNote(); render(); }, { on: S.tool === key, cls });
  const flatly = S.data.flat;
  const main = S.mode === 'main';
  const face = (key, name, label, tip) => tool(name, label, tip, () => { S.mode = key; S.grid = false; S.tool = 'look'; closeNote(); render(); makeSprites(); }, { on: S.mode === key });
  const many = c?.variants?.items.length;
  const accepted = c && c.current !== null && c.accepted === c.current;
  const own = c?.own;
  const viewing = S.version !== null && S.version !== c?.current;
  const bring = async () => {
    const number = S.version;
    await ask('restore', { id: S.id, version: number });
    S.version = null;
    toast(t('v{n} is back. The state before it is kept too.', { n: number }));
    await show();
  };
  fill($('toolbar'),
    main && [!own && mode('look', t('View'), flatly ? t('Drag and zoom') : t('Turn the model and watch the motion')), !own && mode('mark', t('Mark'), t('Click the body and write what to change'), 'i mark'), !own && h('span', { cls: 'rule' }),
    layer('skeleton', 'skel', t('Skeleton'), flatly ? t('Points that the parts turn around') : t('Bones over the model')), layer('near', 'near', t('Nearby frames'), t('See-through poses before and after this frame')), layer('path', 'arc', t('Path'), t('Where the weapon or the body part goes during the clip')),
    tool('align', t('Reset the view'), t('The character is in the middle again'), () => { stage.framed = false; dirty = true; })],
    h('span', { cls: 'grow' }),
    h('div', { cls: 'modes', role: 'group', 'aria-label': t('Ways to look') },
      flatly ? face('main', 'parts', t('Made of parts'), t('A flat character with every part moving')) : face('main', 'cube', '3D', t('The model with its skeleton')),
      face('sprites', 'sprites', t('Sprites'), t('Frames for a 2D game, as they will look in it'))),
    h('span', { cls: 'grow' }),
    main && many > 0 && tool('variants', count(many, 'variant|variants'), t('Compare them and choose another one'), async () => { if (S.reading) return; if (S.grid) S.grid = false; else await openGrid(); render(); }, { on: S.grid, more: h('span', { cls: 'num' }, many) }),
    main && S.beforeVersion && !S.grid && tool('compare', t('Compare with v{n}', { n: S.beforeVersion }), t('The old version in blue over the new one'), async () => { S.compare = !S.compare; await compareWith(); render(); }, { on: S.compare }),
    own ? null : viewing
      ? tool('undo', t('Bring back v{n}', { n: S.version }), t('The present state is kept too'), bring, { cls: 'b p wide' })
      : tool('ok', accepted ? t('Accepted') : c?.current ? t('Accept v{n}', { n: c.current }) : t('Accept'), !c ? t('There has to be a clip first') : c.error ? t('The clip cannot be read') : accepted ? t('Click to undo') : t('Mark the clip as ready for the game'), accept, { cls: `b wide ${accepted ? 'good' : 'p'}`, off: !c || !!c.error }),
  );
  $('view').classList.toggle('marking', S.tool === 'mark');
}

/** Icon, words, colour and explanation of a clip's state. */
function status(c) {
  if (c.error) return ['bad', t('The file cannot be read'), 'warn', c.error];
  if (busy() && S.data.activity.clip === c.id) return ['agent', S.data.hold ? t('The agent is stopping') : t('The agent is working'), ''];
  const bad = c.checks.filter((k) => !k.passed);
  if (bad.length) return ['bad', t('Failed: {n}', { n: bad.length }), 'warn', bad.map((k) => CHECKS[k.kind][0]).join(', ')];
  if (c.accepted !== null && c.accepted === c.current) return ['ok', t('Accepted'), 'good'];
  const marks = openMarks(c.id).length;
  return marks ? ['mark', count(marks, 'mark|marks'), 'warn', t('The agent has not fixed it yet')] : ['wait', t('Waits for you'), 'm', t('Look at it, then accept it or mark what to change')];
}

function clips() {
  const sought = S.query.trim().toLowerCase();
  const found = (c) => c.name.toLowerCase().includes(sought);
  const list = S.data.clips.filter(found);
  const own = S.data.own.filter(found);
  fill($('clips'),
    h('input', { id: 'query', cls: 'f', value: S.query, placeholder: t('Find a clip'), 'aria-label': t('Find a clip'), oninput: (e) => { S.query = e.target.value; clips(); } }),
    list.map((c) => {
      const [name, text, tone, tip] = status(c);
      return h('button', { type: 'button', cls: c.id === S.id ? 'lit' : '', 'aria-pressed': c.id === S.id, onclick: () => select(c.id) }, thumb(c), h('span', { cls: 'grow' }, c.name), sign(name, text, tone, tip));
    }),
    !S.data.clips.length && h('p', { cls: 'm' }, t('No clips yet.')),
    own.length > 0 && h('div', { cls: 'head' }, h('h2', {}, t('From the model')), sign('info', t('Animations in the model file'), 'm', t('You can watch them and make sprites of them. The agent sees them too and can use them as a reference.'))),
    own.map((o) => {
      const row = h('button', { type: 'button', cls: o.id === S.id ? 'lit' : '', 'aria-pressed': o.id === S.id, onclick: () => select(o.id) }, sign('own', t('An animation of the model'), 'm'), h('span', { cls: 'grow' }, o.name));
      return o.file ? h('div', { cls: 'added' }, row, tool('close', t('Remove the added motion'), '', () => askRemove(o))) : row;
    }),
  );
}

function grid() {
  $('grid').hidden = !S.grid;
  $('counter').hidden = S.grid;
  if (!S.grid) return;
  const v = item().variants;
  const rows = Math.ceil(v.items.length / COLUMNS);
  Object.assign($('grid').style, { gridTemplateColumns: `repeat(${COLUMNS}, 1fr)`, gridTemplateRows: `repeat(${rows}, 1fr)` });
  fill($('grid'), v.items.map((one, i) => h('button', { type: 'button', 'aria-pressed': S.picked === i, disabled: !S.cells[i], onclick: () => { S.picked = i; S.rejecting = false; render(); } },
    h('b', {}, t('Variant {n}', { n: i + 1 })),
    !S.cells[i] ? h('span', { cls: 'tag warn' }, t('Cannot be read')) : one.rejected ? h('span', { cls: 'tag warn' }, one.rejected) : null)));
}

function bar() {
  const rows = [];
  const { activity, hold } = S.data;
  if (S.compare && S.before && !S.grid && S.mode === 'main') rows.push(h('div', { style: { color: 'var(--ghost)', paddingRight: '12px' } }, t('v{n} in blue', { n: S.beforeVersion })));
  if (S.error) rows.push(h('div', { cls: 'live warn' }, h('span', { cls: 'grow' }, S.error)));
  if ((busy() || hold) && activity.clip && !S.grid) {
    const doing = { look: t('is looking'), vary: t('is trying variants'), varied: t('is showing variants'), close_mark: t('fixed a mark') }[activity.tool] ?? t('is working');
    const text = `${activity.agent || t('Agent')} ${doing}: ${t('“{name}”', { name: title(activity.clip) })}, ${ago(Date.now() - skew - activity.at)}${activity.note ? `. ${activity.note}` : ''}`;
    rows.push(h('div', { cls: 'live' },
      h('span', { cls: `dot${busy() && !hold ? ' live' : ''}` }), h('span', { cls: 'grow' }, hold ? t('The agent will stop after this step. {text}', { text }) : text),
      tool('follow', t('Follow'), t('Show every step of the agent'), () => { S.follow = !S.follow; bar(); }, { on: S.follow }),
      hold ? tool('resume', t('Continue'), t('The agent goes on from here'), () => ask('hold', { on: false })) : tool('stop', t('Stop'), t('After the present step'), () => ask('hold', { on: true }))));
  }
  fill($('bar'), rows);
}

/** Which frame of how many. Said as soon as it is known: a window that is covered draws no frames. */
function counted() {
  if (!S.clip) return;
  $('counter').textContent = t('Frame {n} / {all}', { n: frame(), all: S.clip.frames });
  $('scrub').value = frame();
}

function controls() {
  const phase = phaseAt(frame());
  const speeds = [1, 0.5, 0.25];
  fill($('controls'),
    h('div', { cls: 'keys' },
      tool('back', t('Previous frame'), t('Left arrow'), () => seek(frame() - 1)),
      tool(S.playing ? 'pause' : 'play', S.playing ? t('Pause') : t('Play'), t('Space'), () => play(), { cls: 'i on' }),
      tool('next', t('Next frame'), t('Right arrow'), () => seek(frame() + 1)),
      h('span', { cls: 'grow' }),
      h('button', { type: 'button', cls: 'i', 'aria-label': t('Speed'), 'data-tip': t('Normal, half or a quarter'), onclick: () => { S.speed = speeds[(speeds.indexOf(S.speed) + 1) % 3]; controls(); } }, `${S.speed.toLocaleString(lang)}×`)),
    h('div', { cls: 'pose' }, S.drawing ? working(t('Drawing poses…')) : !S.playing && phase
      ? [h('span', { cls: 'grow' }, `${phase}, ${frame()}`), tool('mark', t('Mark this pose'), t('Write what to change in it'), () => openNote(null, 24, $('view').clientHeight))]
      : t('Poses')),
    (S.clip?.rows ?? []).map((r) => h('div', { cls: 'name' }, partName(r.name))));
  $('scrub').max = S.clip?.frames ?? 0;
  counted();
  $('track').style.height = `${tall(S.clip?.rows.length ?? 0)}px`;
}

function poses() {
  if (!S.clip) return fill($('poses'));
  drawPoses({ clip: S.clip, pictures: S.pictures, drawing: S.drawing, marked: new Set(openMarks(S.id).map((m) => m.frame)), now: S.playing ? null : frame(), go: seek });
}

function side() {
  const c = item();
  if (!c) {
    const file = `${S.data.root}/character.toml`;
    const phrase = S.data.kind === 'object'
      ? t('Work with the object {file}. Make its first animation: every moving part shows what it can do.', { file })
      : t('Work with the character {file}. Make its first animation: a calm idle.', { file });
    return fill($('side'), h('h2', {}, t('The first clip')), h('p', {}, t('Tell your agent: “{phrase}”', { phrase })), h('button', { type: 'button', cls: 'b', onclick: () => copy(phrase) }, t('Copy')));
  }
  if (S.mode === 'sprites') {
    return fill($('side'), sprites.side({ settings: S.data.sprites.error ? {} : S.data.sprites, made: S.made, busy: S.baking, error: S.spriteError, flat: S.data.flat, change: changeSprites, save: saveSprites }));
  }
  if (c.own) {
    const phrase = t(`Look at the model's own animation “{name}” (clip = "{id}") and make a clip of your own after it.`, { name: c.name, id: c.id });
    return fill($('side'), h('div', { cls: 'head' }, h('h2', {}, c.name), sign('own', t('An animation of the model'), 'm', t('It is inside the model file, so it cannot be changed here'))),
      S.clip && h('p', { cls: 'm' }, t('{n} s', { n: (S.clip.frames / S.clip.fps).toLocaleString(lang, { maximumFractionDigits: 1 }) })),
      h('p', {}, t('Tell your agent: “{phrase}”', { phrase })), h('button', { type: 'button', cls: 'b', onclick: () => copy(phrase) }, t('Copy')));
  }
  if (S.grid) return fill($('side'), variantSide(c));
  const tab = (key, name, label, tip) => tool(name, label, tip, () => { S.side = key; side(); }, { cls: '', on: S.side === key });
  fill($('side'), h('div', { cls: 'segments', role: 'group', 'aria-label': t('Panel') }, tab('over', 'tests', t('Overview'), t('Tests, marks and versions')), tab('agent', 'agent', t('Work of the agent'), t('What it changed, saw and measured')), S.data.flat && tab('parts', 'parts', t('Parts'), t('What the character is made of'))), S.side === 'agent' ? agentSide(c) : S.side === 'parts' && S.data.flat ? partsSide() : overviewSide(c));
}

const lower = (text) => text[0].toLowerCase() + text.slice(1);
const frames = (k) => t(k.to > k.from ? 'frames {from}–{to}' : 'frame {from}', k);
/** What a warning says when it is pointed at. */
const warned = (k) => [k.damage && harmed(k), t('A warning, the clip is not failed by it. Worst place: {frames}.', { frames: t('frame {from}', { from: worstFrame(k) }) })].filter(Boolean).join(' ');

function tile(check) {
  const [name, , picture] = CHECKS[check.kind];
  return h('button', { type: 'button', cls: check.warning ? 'tell' : check.passed ? '' : 'warn', 'aria-label': `${name}: ${measured(check)}`, 'data-tip': check.warning ? warned(check) : t('Should be {wanted}. Worst place: {frames}.', { wanted: wanted(check), frames: frames(check) }), onclick: () => seek(worstFrame(check)) },
    icon(picture), h('span', { cls: 'num' }, measured(check, true)));
}

const phrase = (name, bad) => t('Fix in “{name}”: {what}', { name, what: bad.map((k) => t('{check} should be {wanted}, now {measured} ({frames})', { check: lower(CHECKS[k.kind][0]), wanted: wanted(k), measured: measured(k), frames: frames(k) })).join('; ') });

function overviewSide(c) {
  const checks = S.clip?.checks ?? [];
  const bad = checks.filter((k) => !k.passed);
  const told = checks.filter((k) => k.warning);
  const marks = S.data.marks.filter((m) => m.clip === c.id);
  const where = (m) => [m.part ? partName(m.part) : t('Whole pose'), m.phase ? t('pose “{pose}”', { pose: m.phase }) : t('frame {from}', { from: m.frame })].join(', ');
  const current = shownVersion();
  const waits = marks.some((m) => !m.answer);
  const again = t('Work through my marks');
  const by = (v) => c.accepted === v.number ? sign('ok', t('Accepted'), 'good') : v.by === 'person' ? sign('char', t('Your version'), 'm') : sign('agent', t('Version of the agent'), 'm');
  return [
    h('div', { cls: 'tiles' }, checks.map(tile)),
    // In words as well as on the tile, since a click hides what the pointer is told.
    told.length > 0 && h('div', { cls: 'warnings' }, told.map((k) => h('button', { type: 'button', onclick: () => seek(worstFrame(k)) }, h('b', { cls: 'tell' }, `${CHECKS[k.kind][0]}: `), warned(k)))),
    bad.length > 0 && h('div', { cls: 'fix warn' },
      h('div', { cls: 'grow' }, bad.map((k) => h('div', {}, t('{check}: {measured}, should be {wanted}', { check: CHECKS[k.kind][0], measured: measured(k), wanted: wanted(k) })))),
      tool('copy', t('Copy a request for the agent'), phrase(c.name, bad), () => copy(phrase(c.name, bad)))),
    h('div', { cls: 'head' }, h('h2', {}, t('Marks')),
      waits ? tool('copy', t('Copy a request for the agent'), t('Paste to the agent: “{phrase}”', { phrase: again }), () => copy(again))
        : tool('plus', t('Mark'), t('Click the body and write what to change'), () => { Object.assign(S, { tool: 'mark', mode: 'main' }); play(false); render(); })),
    marks.map((m) => h('div', { cls: 'card' },
      h('button', { type: 'button', onclick: () => seek(m.frame) }, h('span', { cls: m.answer ? 'good' : 'warn' }, where(m)), h('br'), m.text, m.answer && [h('br'), h('span', { cls: 'm' }, m.answer)]),
      m.answer && sign('ok', t('Fixed'), 'good'),
      tool('close', t('Remove the mark'), '', () => ask('remove_mark', { id: m.id })))),
    h('div', { cls: 'head' }, h('h2', {}, t('Versions')), !c.versions.length && sign('info', t('No versions yet'), 'm', t('They appear once the agent looks at the clip'))),
    c.current === null && c.versions.length > 0 && h('button', { type: 'button', cls: `version ${S.version === null ? 'lit' : ''}`, onclick: () => { S.version = null; show(); } }, h('b', {}, t('now')), h('span', { cls: 'grow' }), sign('wait', t('The file has changed'), 'm', t('The agent has not looked at it yet'))),
    [...c.versions].reverse().map((v) => h('button', { type: 'button', cls: `version ${current === v.number ? 'lit' : ''}`, 'aria-pressed': current === v.number, onclick: () => { S.version = v.number === c.current ? null : v.number; show(); } },
      h('b', {}, `v${v.number}`), h('span', { cls: 'grow' }, about(v)), by(v))),
  ];
}

function agentSide(c) {
  if (!c.versions.length) return h('p', { cls: 'm' }, t('The agent has not looked at this clip yet.'));
  const recent = [...c.versions].reverse().slice(0, 12);
  return recent.map((v) => {
    const state = h('span', {});
    const strip = h('button', { type: 'button', cls: 'strip', 'aria-label': t('Show v{n}', { n: v.number }), onclick: () => { S.version = v.number === c.current ? null : v.number; show(); } });
    const got = h('p', {});
    remember('clip', { id: c.id, version: v.number }).then((clip) => {
      const bad = clip.checks.filter((k) => !k.passed);
      fill(state, bad.length ? sign('bad', t('Failed'), 'warn') : sign('ok', t('Passed'), 'good', t('All tests')));
      got.className = 'warn';
      if (bad.length) fill(got, sign('tests', t('Measured')), h('span', {}, bad.map((k) => t('{check}: {measured}, should be {wanted}', { check: CHECKS[k.kind][0], measured: measured(k), wanted: wanted(k) })).join('; ')));
      const hit = clip.keys.some((k) => k.phase) && clip.fastest ? clip.fastest : Math.round(clip.frames / 2);
      painted(strip, c.id, v.number, [Math.round(hit / 2), hit, clip.frames], 90);
    }, (error) => { fill(state, sign('bad', t('Cannot be read'), 'warn')); got.className = 'warn'; got.textContent = String(error); });
    return h('section', { cls: 'try' },
      h('div', { style: { display: 'flex', marginBottom: '6px' } }, h('b', { cls: 'grow' }, `v${v.number}`, h('span', { cls: 'm', style: { fontWeight: 400 } }, `, ${ago(Date.now() - skew - v.at)}`)), state),
      h('p', {}, v.by === 'person' ? sign('char', t('Your version')) : sign('mark', t('What the agent changed')), h('span', {}, about(v))), strip, got);
  });
}

/** Parts from the front to the back, as layers in a drawing program. */
function partsSide() {
  const toggle = (name) => { if (!flat.hidden.delete(name)) flat.hidden.add(name); dirty = true; };
  const choose = (name) => { flat.chosen = flat.chosen === name ? null : name; side(); dirty = true; };
  return flat.model.parts.map(({ name }, i) => h('div', { cls: `r ${flat.chosen === name ? 'lit' : ''}` },
    h('input', { type: 'checkbox', id: `part-${i}`, 'aria-label': t('Show: {name}', { name: partName(name) }), checked: !flat.hidden.has(name), onchange: () => toggle(name) }),
    h('button', { type: 'button', cls: 'grow', style: { textAlign: 'left', padding: '6px 0' }, 'aria-pressed': flat.chosen === name, onclick: () => choose(name) }, partName(name))));
}

function variantSide(c) {
  const v = c.variants;
  const parts = [h('div', { cls: 'head' }, h('h2', {}, count(v.items.length, 'variant|variants')), sign('info', t('{all} tried, {good} passed', { all: v.tried, good: v.passed }), 'm', t('These are the most different ones. Numbers only throw out what is broken. Choose the liveliest by eye.')))];
  const one = v.items[S.picked];
  if (one) {
    const why = (text) => async () => {
      if (!text.trim()) return;
      await ask('reject_variant', { id: c.id, index: S.picked, why: text.trim() });
      await ask('add_taste', { taste: { liked: false, text: text.trim() } });
      S.rejecting = false;
    };
    parts.push(h('h2', {}, t('Variant {n}', { n: S.picked + 1 })),
      one.values.map(([name, value]) => h('div', { cls: 'check' }, h('span', { cls: 'm grow' }, name), h('span', { cls: 'num' }, value.toLocaleString(lang, { maximumFractionDigits: 2 })))),
      h('div', { cls: 'buttons' },
        tool('ok', t('Take this one'), t('It becomes the new version of the clip'), async () => { const n = await ask('use_variant', { id: c.id, index: S.picked }); Object.assign(S, { grid: false, version: null, side: 'over' }); toast(t('The variant is now v{n}.', { n })); await show(); }, { cls: 'b p wide grow' }),
        tool('close', t('Turn down'), t('Say why, and the agent will remember'), () => {
          S.rejecting = !S.rejecting;
          side();
          // In a low window the reasons would open under the edge of the panel.
          $('why')?.form.scrollIntoView({ block: 'nearest' });
        }, { cls: 'b wide', on: S.rejecting })),
      S.rejecting && [h('label', { for: 'why', style: { display: 'block', margin: '10px 0 6px' } }, t('What is wrong?')),
        h('div', { cls: 'buttons' }, [t('Too sudden'), t('Lifeless'), t('Unnatural pose')].map((reason) => h('button', { type: 'button', cls: 'o', onclick: why(reason) }, reason))),
        h('form', { cls: 'buttons', onsubmit: (e) => { e.preventDefault(); why($('why').value)(); } }, h('input', { id: 'why', cls: 'f', placeholder: t('Or in your own words') }), h('button', { cls: 'b w wide', 'aria-label': t('Turn down'), 'data-tip': '' }, icon('ok')))]);
  }
  parts.push(h('div', { cls: 'head' }, h('h2', {}, t('Your taste')), sign('info', t('Your taste'), 'm', t('The agent reads this before new work'))),
    S.data.taste.map((taste) => h('div', { cls: 'r' }, taste.liked ? sign('ok', t('You like it'), 'good') : sign('close', t('You do not like it'), 'warn'), h('span', { cls: 'grow' }, taste.text), tool('close', t('Forget'), '', () => ask('remove_taste', { taste })))),
    h('form', { cls: 'buttons', onsubmit: async (e) => { e.preventDefault(); const text = $('like').value.trim(); $('like').value = ''; if (text) await ask('add_taste', { taste: { liked: true, text } }); } },
      h('input', { id: 'like', cls: 'f', placeholder: t('What do you like in motion?') })));
  return parts;
}

function tests() {
  const list = S.data.clips;
  const kinds = Object.keys(CHECKS).filter((kind) => list.some((c) => c.checks?.some((k) => k.kind === kind)));
  const all = list.flatMap((c) => c.checks ?? []);
  const bad = list.filter((c) => c.error || c.checks.some((k) => !k.passed));
  const passed = all.filter((k) => k.passed).length;
  // A warning fails nothing, and is said beside what has passed.
  const warnings = (checks) => checks.filter((k) => k.warning).length;
  const beside = (text, n) => n ? `${text}, ${count(n, 'warning|warnings')}` : text;
  const cell = (c, kind) => {
    const check = c.checks?.find((k) => k.kind === kind);
    if (!check) return h('td', { cls: 'm' }, '');
    return h('td', {}, h('button', { type: 'button', cls: `num ${check.warning ? 'tell' : check.passed ? 'yes' : 'no'}`, 'aria-label': `${CHECKS[kind][0]}: ${measured(check)}`, 'data-tip': check.warning ? warned(check) : t('Should be {wanted}', { wanted: wanted(check) }), onclick: async () => { S.side = 'over'; await select(c.id); seek(worstFrame(check)); } }, measured(check, true)));
  };
  fill($('tests'),
    h('p', { cls: bad.length ? 'warn' : warnings(all) ? 'tell' : 'good', role: 'status' }, bad.length ? beside(t('{n} of {all} passed. To fix: {names}.', { n: passed, all: all.length, names: bad.map((c) => c.name).join(', ') }), warnings(all)) : warnings(all) ? beside(t('All {n} passed', { n: all.length }), warnings(all)) : t('All {n} passed.', { n: all.length })),
    h('table', {}, h('thead', {}, h('tr', {}, h('th', {}, t('Clip')), kinds.map((k) => h('th', {}, sign(CHECKS[k][2], CHECKS[k][0], '', CHECKS[k][1]))))),
      h('tbody', {}, list.map((c) => {
        const [text, tone] = c.error ? [c.error, 'warn'] : [beside(t('{n} of {all}', { n: c.checks.filter((k) => k.passed).length, all: c.checks.length }), warnings(c.checks)), !c.passed ? 'warn' : warnings(c.checks) ? 'tell' : 'good'];
        return h('tr', {}, h('td', {}, h('button', { type: 'button', onclick: () => select(c.id) }, thumb(c), h('span', {}, h('b', {}, c.name), h('br'), h('span', { cls: tone }, text)))), kinds.map((k) => cell(c, k)));
      }))));
}

/** The list of characters, with pictures of those that this window has not opened yet. */
async function readRecent() {
  const list = await invoke('recent_characters').catch((error) => { failed(error, t('The list of characters could not be read')); return S.recent; });
  const same = JSON.stringify(list) === S.recentText;
  Object.assign(S, { recent: list, recentText: JSON.stringify(list) });
  return !same;
}

/** Draws what is missing on the launch screen, one after another: a model takes a while to read. */
async function paintRecent() {
  if (painting) return;
  painting = true;
  try {
    for (;;) {
      const news = S.recent[0]?.news && S.recent[0];
      const next = [
        ...(news ? [{ root: news.root, clip: news.news.clip, size: 480, at: news.news.at }] : []),
        ...S.recent.filter((r) => !r.picture).slice(0, 5).map((r) => ({ root: r.root, clip: null, size: 80, at: 0 })),
      ].find((one) => !portraits.has(paintKey(one)));
      if (!next || !S.home) return;
      // One that cannot be drawn is not tried again. Its place stays empty.
      portraits.set(paintKey(next), await invoke('portrait', { root: next.root, clip: next.clip, size: next.size }).catch((error) => { failed(error); return ''; }));
      if (S.home) first();
    }
  } finally {
    painting = false;
  }
}
const portraits = new Map();
const paintKey = ({ root, size, at }) => `${root} ${size} ${at}`;
let painting = false;

async function goHome() {
  S.starting = null;
  play(false);
  await readRecent();
  S.home = true;
  S.tab = 'clip';
  render();
  paintRecent();
}

/**
 * Runs a command that opens a character, on `clip` if one is given. It answers false when that failed; the
 * person has been told why by then.
 */
async function openWith(command, input, clip = null) {
  if (S.starting) S.startingClip = clip;
  let switched = false;
  try {
    const got = await invoke(command, input);
    if (got === false) return true; // the person changed their mind
    if (typeof got === 'number') {
      await goHome();
      toast(t('There are several characters in this folder: {n}. Choose one on the left.', { n: got }));
      return true;
    }
    switched = true;
    Object.assign(S, { home: false, tab: 'clip', mode: 'main' });
    await refresh();
    S.starting = null;
    opening(null);
    if (clip && S.data.clips.some((c) => c.id === clip)) {
      select(clip);
      play(!calm.matches);
    }
    invoke('showing').catch(failed);
    return true;
  } catch (error) {
    failed(error);
    const [, empty] = String(error).match(/^no character in (.*)$/s) ?? [];
    // Half of a character is worse than the launch screen.
    if (switched) await goHome();
    if (!error?.shown && !(error instanceof Error)) toast(empty ? t('There is no character in {folder}. Choose the folder with the file character.toml, or one above it. To start from a model, drop it here.', { folder: empty }) : String(error), true);
    return false;
  } finally {
    opening(null);
  }
}

/** An agent, or a folder dropped on the app's icon, wants something on the screen. False when nothing is there. */
async function takeAsked() {
  const asked = await invoke('asked');
  if (!asked) return false;
  $('dialog').hidden = true;
  if (S.tab === 'model') {
    // A character that is not saved yet would be lost.
    toast(t('“{name}” is ready to be seen. Finish here, then choose it on the launch screen.', { name: asked.root.split(/[\\/]/).at(-1) }));
    return true;
  }
  return openWith('open_folder', { root: asked.root }, asked.clip);
}

let wait;
/** Says that a character is being read. A light one opens before the words would appear. */
function opening(name) {
  clearTimeout(wait);
  $('opening').hidden = true;
  // The screen that the window starts with says it already.
  if (!name || S.starting) return;
  $('opening').textContent = t('Opening “{name}”…', { name });
  wait = setTimeout(() => { $('opening').hidden = false; }, 400);
}

/** What is on the screen while the character that the window was started with is read. */
function startingScreen() {
  fill($('first'),
    h('div', { cls: 'start starting' }, h('div', {}, h('div', { cls: 'logo' }, 'Animwright'), working(t('Opening “{name}”…', { name: S.starting })))),
    h('div', { cls: 'corner' }, update, h('button', { type: 'button', cls: 'i language', 'aria-label': other, onclick: switchLanguage }, other)));
}

function first() {
  if (S.starting) return startingScreen();
  const place = h('div', { cls: 'agents' });
  agentPanel(place).catch((error) => failed(error, t('The agents could not be listed')));
  const logo = h('div', { cls: 'logo' }, 'Animwright');
  const some = S.recent.length > 0;
  // What an agent made since the person last saw that character comes before everything else.
  const news = S.recent[0]?.news ? S.recent[0] : null;
  const clip = news?.news.clip?.replace(/^clips\/|\.toml$/g, '');
  const large = news && portraits.get(paintKey({ root: news.root, size: 480, at: news.news.at }));
  const see = (r) => openWith('open_folder', { root: r.root }, r.news?.clip);
  fill($('first'),
    some && h('aside', { cls: 'recent', 'aria-label': t('Your characters') }, logo, h('h2', {}, t('Your characters')), S.recent.map((r) => {
      const picture = r.picture || portraits.get(paintKey({ root: r.root, size: 80, at: 0 }));
      return h('button', { type: 'button', 'data-tip': r.root, onclick: () => see(r) },
        h('span', { cls: 'thumb', style: { backgroundImage: picture ? `url(${picture})` : '' } }), h('b', { cls: 'grow' }, r.name),
        r.news ? h('span', { cls: 'warn' }, t('new')) : h('span', { cls: 'm' }, r.clips ? count(r.clips, 'clip|clips') : t('no clips yet')));
    })),
    h('div', { cls: 'start' }, !some && logo, h('div', {},
      news ? h('div', { cls: 'hero made', 'aria-hidden': true, style: { backgroundImage: large ? `url(${large})` : 'none' } }) : h('div', { cls: 'hero', 'aria-hidden': true }),
      h('h1', {}, news ? t('“{name}” is ready to watch', { name: clip ?? news.name }) : t('What shall we bring to life?')),
      news && h('p', { cls: 'm' }, [clip && news.name, news.news.agent || t('Agent'), ago(Date.now() - news.news.at)].filter(Boolean).join(', ')),
      h('div', { cls: 'ways' },
        news && h('button', { type: 'button', cls: 'drop', 'data-tip': news.root, onclick: () => see(news) }, icon('play'), t('Watch')),
        h('button', { type: 'button', cls: news ? '' : 'drop', onclick: () => addModel() }, !news && icon('cube'), h('span', {}, news ? t('Add a model') : t('Drop a model here'), !news && h('small', {}, t('GLB, VRM or FBX')))),
        !news && h('button', { type: 'button', 'data-tip': t('A ready example with six clips'), onclick: () => openWith('take_knight') }, t('Take the knight')),
        h('button', { type: 'button', 'data-tip': t('A folder with a character, or a project with several'), onclick: () => openWith('choose_folder') }, t('Open a folder'))),
      h('h2', {}, t('Your agent')), place)),
    h('div', { cls: 'corner' }, update, h('button', { type: 'button', cls: 'i language', 'aria-label': other, onclick: switchLanguage }, other)));
}

/** A model or a folder of a character, dropped anywhere on the window. */
async function dropped(path) {
  if (S.tab === 'model') return;
  if (/\.(glb|vrm|fbx)$/i.test(path)) await addModel(false, path);
  else await openWith('open_folder', { root: path.replace(/[\\/]character\.toml$/, '') });
}

const agentPanel = (place) => agents.panel(place, {
  open: Boolean(S.data) && !S.home, copy, changed: (names) => { S.agents = names; header(); },
});

async function dialog() {
  const { agent, at } = S.data?.activity ?? {};
  const place = h('div', { cls: 'agents' }, working(t('Looking for agents…')));
  fill($('dialog'), h('section', { role: 'dialog', 'aria-label': t('Agents'), 'aria-modal': true },
    h('h1', { style: { fontSize: '18px' } }, t('Agents')),
    at > 0 && h('p', { cls: 'm' }, t('{agent}: last step {ago}', { agent: agent || t('Agent'), ago: ago(Date.now() - skew - at) })),
    place,
    h('div', { cls: 'buttons', style: { justifyContent: 'flex-end', marginTop: '16px' } }, h('button', { type: 'button', cls: 'b', id: 'dialog-close', onclick: () => { $('dialog').hidden = true; } }, t('Done')))));
  $('dialog').hidden = false;
  $('dialog-close').focus();
  // The window of agents is there at once, and the list comes when the computer has been looked at.
  await agentPanel(place).catch((error) => {
    fill(place);
    failed(error, t('The agents could not be listed'));
  });
}

function footer() {
  $('foot').textContent = S.data ? S.data.root : '';
  $('speed').textContent = S.data ? [count(S.data.clips.length, 'clip|clips'), S.clip && t('{n} fps', { n: S.clip.fps })].filter(Boolean).join(', ') : '';
}

// ---- Running ----

let past = performance.now();
let rest = 0;
function tick(now) {
  const passed = Math.min(0.1, (now - past) / 1000);
  past = now;
  requestAnimationFrame(tick);
  if (S.tab !== 'clip' || !S.clip || $('work').hidden) return;
  if (S.playing) {
    const last = S.clip.frames;
    S.time += passed * S.clip.fps * S.speed;
    if (S.time >= last) {
      // A clip that ends stays on its last pose for a moment.
      rest += passed;
      S.time = S.clip.loop || rest > 0.5 ? 0 : last;
      if (S.time === 0) rest = 0;
    }
    dirty = true;
  }
  if (!dirty) return;
  dirty = false;
  const baked = S.mode === 'sprites';
  $('stage').hidden = baked || stage !== solid;
  $('over').hidden = baked || stage !== solid;
  $('flat').hidden = !baked && stage !== flat;
  if (baked) sprites.draw($('flat'), S.made, S.time, S.clip.fps);
  else if (S.grid) stage.drawCells(S.cells, S.time / S.clip.frames, COLUMNS);
  else {
    const marks = openMarks(S.id).filter((m) => m.part && m.frame === frame()).map((m) => m.part);
    if (S.pending?.part) marks.push(S.pending.part);
    stage.draw({ clip: S.clip, time: S.time, before: S.before, beforeTime: S.time, marks });
  }
  counted();
  $('corner').textContent = S.version !== null && S.version !== item()?.current ? t('Old version v{n}', { n: S.version }) : S.tool === 'mark' ? t('Click a part of the body or the weapon') : '';
  $('scrub').value = frame();
  drawLines({ clip: S.clip, time: S.time, marks: openMarks(S.id).map((m) => m.frame) });
}

function keys(event) {
  if (event.key === 'Escape') { $('dialog').hidden = true; closeNote(); return; }
  if (S.tab !== 'clip' || !S.data || S.home || event.metaKey || event.ctrlKey || event.altKey) return;
  if (/^(TEXTAREA|SELECT)$/.test(event.target.tagName) || (event.target.tagName === 'INPUT' && event.target.id !== 'scrub')) return;
  if (event.key === ' ') { if (event.target.tagName === 'BUTTON') return; play(); }
  else if (event.key === 'ArrowLeft') seek(frame() - 1);
  else if (event.key === 'ArrowRight') seek(frame() + 1);
  else return;
  event.preventDefault();
}

/** Where the person is, to come back to after the page is loaded again. */
function here() {
  if (S.starting) return { starting: S.starting, clip: S.startingClip };
  // The list goes along, so that the launch screen is there at once, before the program answers.
  if (S.home || !S.data) return { home: true, recent: S.recent };
  const places = ['id', 'version', 'side', 'tab', 'mode', 'compare', 'grid', 'picked', 'time', 'speed', 'follow', 'query', 'playing'];
  return { ...Object.fromEntries(places.map((key) => [key, S[key]])), layers: stage.layers };
}

/** The page was loaded again while the character it was started with was on its way. */
async function arrive(clip) {
  if (await takeAsked()) return;
  while (await invoke('opening')) await new Promise((done) => setTimeout(done, 200));
  if (!await invoke('started')) return goHome();
  await refresh();
  if (clip && S.data.clips.some((c) => c.id === clip)) {
    select(clip);
    play(!calm.matches);
  }
  invoke('showing').catch(failed);
}

async function back(place) {
  const { layers, ...state } = place;
  const model = state.tab === 'model';
  // The variants are read again, so they are not on the screen yet.
  Object.assign(S, state, { grid: false, tab: model ? 'clip' : state.tab });
  Object.assign(solid.layers, layers);
  Object.assign(flat.layers, layers);
  await refresh();
  if (place.grid && item()?.variants) {
    await openGrid();
    S.picked = place.picked;
    render();
  }
  if (model) await editCharacter();
}

function switchLanguage() {
  // What was chosen for a model that is not saved yet would be lost.
  if (S.tab === 'model' && character.unsaved()) return toast(t('Save or cancel the character first, then change the language.'), true);
  change(here());
}

async function begin() {
  const changed = () => { dirty = true; };
  solid = new Stage($('stage'), $('over'), changed);
  flat = new Flat($('flat'), changed);
  stage = solid;
  let pressed = null;
  for (const canvas of [$('stage'), $('flat')]) {
    canvas.addEventListener('pointerdown', (e) => { pressed = [e.clientX, e.clientY]; });
    canvas.addEventListener('click', (e) => {
      const moved = pressed && Math.hypot(e.clientX - pressed[0], e.clientY - pressed[1]) > 4;
      if (S.tool !== 'mark' || S.mode !== 'main' || moved || !S.clip) return;
      openNote(stage.pick(e.offsetX, e.offsetY), e.offsetX, e.offsetY);
    });
  }
  $('note').addEventListener('submit', addMark);
  $('note-text').addEventListener('keydown', (e) => { if (e.key === 'Enter' && !e.shiftKey) addMark(e); });
  $('note-cancel').addEventListener('click', closeNote);
  $('scrub').addEventListener('input', (e) => seek(+e.target.value));
  $('open').addEventListener('click', () => openWith('choose_folder'));
  $('home').addEventListener('click', goHome);
  $('add').addEventListener('click', () => addModel());
  $('agent').addEventListener('click', dialog);
  fill($('keep'), t('Save to Documents'));
  $('keep').dataset.tip = t('This character is in a temporary folder and will be deleted with it. This makes a copy that stays.');
  $('keep').addEventListener('click', async () => {
    const { id } = S;
    const root = await ask('keep_character');
    await refresh();
    if (S.data.clips.some((c) => c.id === id)) select(id);
    toast(t('Saved: {path}', { path: root }));
  });
  fill($('open'), icon('folder'));
  fill($('add'), icon('add'));
  tips();
  page();
  $('language').textContent = lang === 'uk' ? 'EN' : 'UA';
  $('language').dataset.tip = other;
  $('language').addEventListener('click', switchLanguage);
  // After a change of language the person is where they were.
  const place = JSON.parse(sessionStorage.getItem('again'));
  sessionStorage.removeItem('again');
  // The event that tells of an opening may be over before the page listens, so it asks.
  S.starting = await invoke('opening') ?? place?.starting ?? null;
  if (S.starting) render();
  agents.connected().then((names) => { S.agents = names; header(); }, (error) => failed(error, t('The agents could not be listed')));
  watch(update, (text) => toast(text, true));
  document.addEventListener('keydown', keys);
  new ResizeObserver(() => { poses(); dirty = true; }).observe($('view'));
  setInterval(() => { if (S.data && !S.home) { header(); bar(); } }, 15_000);
  setInterval(() => { if (S.tab === 'export' && !S.home) exporting.look(); }, 3_000);
  const over = (on) => () => document.body.classList.toggle('dropping', on && S.tab !== 'model');
  await listen('tauri://drag-enter', over(true));
  await listen('tauri://drag-leave', over(false));
  await listen('tauri://drag-drop', ({ payload }) => { over(false)(); if (payload.paths[0]) dropped(payload.paths[0]); });
  await listen('opening', ({ payload }) => opening(payload));
  await listen('asked', () => takeAsked().catch((error) => failed(error, t('The asked character could not be shown'))));
  await listen('changed', () => refresh().catch(failed));
  requestAnimationFrame(tick);
  const open = await invoke('started');
  S.playing = !calm.matches;
  if (place?.starting) await arrive(place.clip);
  else if (place?.home) {
    Object.assign(S, { home: true, recent: place.recent });
    render();
    // The character that was open stays open behind the launch screen.
    if (open) await refresh();
    await goHome();
  } else if (open) {
    if (place) await back(place);
    else await refresh();
  } else if (!await takeAsked()) await goHome();
  S.starting = null;
  setInterval(async () => {
    // An agent may finish something while the person looks at the launch screen.
    if (!S.home || document.hidden || !await readRecent() || !S.home) return;
    first();
    paintRecent();
  }, 3_000);
}

begin().catch((error) => failed(error, t('The window could not start')));

import { $, fill, h, icon, sign, tool } from './dom.js';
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
import { CHECKS, PARTS, about, ago, measured, part, wanted } from './words.js';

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
  home: false, recent: [], recentText: '', // the launch screen, also while a character is open
};
const partName = (name) => part(name, S.data?.flat);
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
const working = () => !!S.data && Date.now() - skew - S.data.activity.at < WORKING;

// ---- Loading ----

async function ask(command, input) {
  try {
    return await invoke(command, input);
  } catch (error) {
    toast(String(error), true);
    throw error;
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

async function readAll() {
  const turn = ++latest;
  const data = await ask('overview');
  if (turn !== latest) return refreshing;
  const before = S.data;
  const other = before?.root !== data.root;
  skew = Date.now() - data.now;
  S.data = data;
  if (other || data.reloaded || !stage.model) {
    kept.clear();
    await loadModel();
    opening(null);
    if (turn !== latest) return refreshing;
  }
  if ((other && before) || !item()) {
    Object.assign(S, { id: (data.clips[0] ?? data.own[0])?.id ?? null, version: null, clip: null, before: null, grid: false, time: 0, made: null });
  }
  const news = data.activity;
  if (before && !other && news.at !== before.activity.at && news.clip && S.follow && data.clips.some((c) => c.id === news.clip)) {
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
      S.error = String(error);
      // While the agent is in the middle of an edit the last good motion stays on the screen.
      if (S.shownId !== id) S.clip = null;
    }
    await compareWith();
  } else {
    // A new character has no clips yet, and stands as it was made.
    Object.assign(S, { clip: await invoke('rest').catch(() => null), shownId: null, error: '', before: null, beforeVersion: null });
    stage.framed = false;
  }
  render();
  pictures();
  makeSprites();
}

/** Bakes the atlas again when the clip or the settings changed. */
async function makeSprites() {
  const { id, clip, version } = S;
  if (S.mode !== 'sprites' || !clip || !id) return;
  const settings = S.data.sprites;
  if (settings.error) { Object.assign(S, { made: null, spriteError: settings.error }); return side(); }
  try {
    const made = await sprites.open(await remember('sprites', { id, version, settings }));
    if (S.id !== id || S.version !== version || S.data.sprites !== settings) return;
    Object.assign(S, { made: { ...made, crisp: settings.pixel }, spriteError: '' });
  } catch (error) {
    if (S.id !== id) return;
    S.spriteError = String(error);
  }
  side();
  dirty = true;
}

async function changeSprites(settings) {
  S.data.sprites = settings;
  side();
  await ask('set_sprites', { settings });
  makeSprites();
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
  if (S.compare && earlier) S.before = await remember('clip', { id: S.id, version: earlier.number }).catch(() => null);
}

async function pictures() {
  const { id, clip } = S;
  if (!clip || !id) return;
  const version = shownVersion();
  const frames = clip.keys.map((k) => Math.round(k.frame));
  const strip = await remember('strip', { id, version, frames, size: 112 }).catch(() => null);
  // A file that cannot be read keeps the pictures of its last good state.
  if (strip && S.id === id && S.clip === clip) {
    S.pictures = strip;
    poses();
  }
}

/** Puts a small picture on an element when it is ready. */
function painted(element, id, version, frames, size) {
  remember('strip', { id, version, frames, size }).then((url) => { element.style.backgroundImage = `url(${url})`; }, () => {});
  return element;
}

const middle = (c) => c.checks?.find((k) => k.kind === 'hit')?.value ?? 0;
const thumb = (c) => c.error ? h('span', { cls: 'thumb' }) : painted(h('span', { cls: 'thumb' }), c.id, c.current, [middle(c)], 80);

// ---- Actions ----

function select(id) {
  Object.assign(S, { tab: 'clip', id, tool: 'look', made: null, version: null, time: 0, grid: false, picked: null, rejecting: false, pictures: '' });
  closeNote();
  show();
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

async function openGrid() {
  const all = item()?.variants?.items ?? [];
  S.cells = (await Promise.all(all.map((_, index) => invoke('variant', { id: S.id, index }).catch(() => null))));
  S.grid = S.cells.some(Boolean);
  S.picked = null;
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
  await navigator.clipboard.writeText(text);
  toast(t('Copied: {text}', { text }));
}

let toastTimer;
function toast(text, bad = false) {
  const place = $('toast');
  place.textContent = text;
  place.classList.toggle('bad', bad);
  place.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { place.hidden = true; }, bad ? 9000 : 4000);
}

function phaseAt(at) {
  const key = S.clip?.keys.find((k) => k.frame === at);
  return key ? key.phase ?? key.pose : null;
}

function openNote(part, x, y) {
  S.playing = false;
  S.pending = { part, frame: frame(), phase: phaseAt(frame()) };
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
  try {
    await character.pick(leaveModel, () => { S.tab = 'model'; render(); }, S.data && !S.home && !S.data.flat && { name: S.data.name, count: S.data.clips.length, kind: S.data.kind }, carry, file);
  } catch (error) {
    toast(String(error), true);
  } finally {
    picking = false;
  }
}

/** `fresh` says whether a new character was made. It is null when nothing was saved. */
async function leaveModel(fresh, carried, left = []) {
  S.tab = carried ? 'tests' : 'clip';
  if (fresh === null) return render();
  S.home = false;
  await refresh();
  if (carried) {
    const good = S.data.clips.filter((c) => c.passed).length;
    toast([t('Clips brought over: {all}, passed the tests: {good}.', { all: S.data.clips.length, good }), left.length > 0 && t('These do not suit this body: {names}.', { names: left.join(', ') })].filter(Boolean).join(' '), left.length > 0);
    return;
  }
  toast(fresh ? t('The character is ready.') : t('The character is changed, and all clips are checked again.'));
}

// ---- Drawing ----

const update = $('update');

function render() {
  const open = !!S.data && !S.home;
  $('first').hidden = open || S.tab === 'model';
  $('work').hidden = !open || S.tab !== 'clip';
  $('tests').hidden = !open || S.tab !== 'tests';
  $('export').hidden = !open || S.tab !== 'export';
  $('model').hidden = S.tab !== 'model';
  document.querySelector('header').hidden = document.querySelector('footer').hidden = !open && S.tab !== 'model';
  header();
  // The launch screen has no header, so the offer of a new version moves there and back.
  if (open || S.tab === 'model') $('add').before(update);
  if (S.tab === 'model') return character.draw();
  if (!open) return first();
  if (S.tab === 'tests') tests();
  else if (S.tab === 'export') exporting.screen(S.data);
  else {
    toolbar();
    clips();
    grid();
    bar();
    controls();
    poses();
    side();
  }
  footer();
  dirty = true;
}

function header() {
  const tab = (id, name, label, tip, go, more) => h('button', { type: 'button', 'aria-label': label, 'data-tip': tip, 'aria-current': S.tab === id, onclick: go }, icon(name), S.tab === id && label, more);
  const open = (id) => () => { S.tab = id; render(); };
  const own = () => { open('model')(); character.edit(leaveModel, S.data.clips.length > 0 && (() => addModel(true))).catch((e) => toast(String(e), true)); };
  const all = S.data?.clips.flatMap((c) => c.checks ?? []) ?? [];
  const good = all.filter((k) => k.passed).length;
  const sound = good === all.length && !S.data?.clips.some((c) => c.error);
  fill($('tabs'), S.data ? [
    tab('clip', 'clips', t('Clips'), t('Every motion of the character'), open('clip')),
    tab('tests', 'tests', t('Tests'), sound ? t('The whole set of clips passed') : t('Some clips need fixing'), open('tests'), all.length > 0 && h('span', { cls: `num ${sound ? '' : 'warn'}` }, `${good}/${all.length}`)),
    !S.data.flat && tab('model', 'char', t('Character'), t('Model, bones, weapon and height'), own),
    S.data.clips.length > 0 && tab('export', 'export', t('Export'), t('Take the clips to a game engine'), open('export')),
  ] : []);
  $('title').textContent = S.data?.name ?? '';
  $('keep').hidden = !S.data?.temporary;
  // An agent speaks only while it works, so a quiet one is still connected. It is also the same in every folder.
  const { agent, at } = S.data?.activity ?? {};
  const known = agent || S.agents.join(', ');
  const state = at ? working() ? known || t('Agent') : `${known || t('Agent')}, ${ago(Date.now() - skew - at)}` : known || t('Connect an agent');
  $('agent').dataset.tip = working() ? t('The agent is working') : at ? t('The agent waits for your request. The time shows its last step.') : known ? t('The agent has not worked with this character yet') : t('Shows how to connect one');
  fill($('agent'), h('span', { cls: `dot${working() ? ' live' : known ? ' idle' : ''}` }), state);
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
    const back = S.version;
    await ask('restore', { id: S.id, version: back });
    S.version = null;
    toast(t('v{n} is back. The state before it is kept too.', { n: back }));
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
    main && many > 0 && tool('variants', count(many, 'variant|variants'), t('Compare them and choose another one'), async () => { if (S.grid) S.grid = false; else await openGrid(); render(); }, { on: S.grid, more: h('span', { cls: 'num' }, many) }),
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
  if (working() && S.data.activity.clip === c.id) return ['agent', S.data.hold ? t('The agent is stopping') : t('The agent is working'), ''];
  const failed = c.checks.filter((k) => !k.passed);
  if (failed.length) return ['bad', t('Failed: {n}', { n: failed.length }), 'warn', failed.map((k) => CHECKS[k.kind][0]).join(', ')];
  if (c.accepted !== null && c.accepted === c.current) return ['ok', t('Accepted'), 'good'];
  const marks = openMarks(c.id).length;
  return marks ? ['mark', count(marks, 'mark|marks'), 'warn', t('The agent has not fixed it yet')] : ['wait', t('Waits for you'), 'm', t('Look at it, then accept it or mark what to change')];
}

function clips() {
  const wanted_ = S.query.trim().toLowerCase();
  const found = (c) => c.name.toLowerCase().includes(wanted_);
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
    own.map((o) => h('button', { type: 'button', cls: o.id === S.id ? 'lit' : '', 'aria-pressed': o.id === S.id, onclick: () => select(o.id) }, sign('own', t('An animation of the model'), 'm'), h('span', { cls: 'grow' }, o.name))),
  );
}

function grid() {
  $('grid').hidden = !S.grid;
  $('counter').hidden = S.grid;
  if (!S.grid) return;
  const v = item().variants;
  const rows = Math.ceil(v.items.length / COLUMNS);
  Object.assign($('grid').style, { gridTemplateColumns: `repeat(${COLUMNS}, 1fr)`, gridTemplateRows: `repeat(${rows}, 1fr)` });
  fill($('grid'), v.items.map((one, i) => h('button', { type: 'button', 'aria-pressed': S.picked === i, onclick: () => { S.picked = i; S.rejecting = false; render(); } },
    h('b', {}, t('Variant {n}', { n: i + 1 })),
    one.rejected ? h('span', { cls: 'tag warn' }, one.rejected) : null)));
}

function bar() {
  const rows = [];
  const { activity, hold } = S.data;
  if (S.compare && S.before && !S.grid) rows.push(h('div', { style: { color: 'var(--ghost)', paddingRight: '12px' } }, t('v{n} in blue', { n: S.beforeVersion })));
  if (S.error) rows.push(h('div', { cls: 'live warn' }, h('span', { cls: 'grow' }, S.error)));
  if ((working() || hold) && activity.clip && !S.grid) {
    const doing = { look: t('is looking'), vary: t('is trying variants'), varied: t('is showing variants'), close_mark: t('fixed a mark') }[activity.tool] ?? t('is working');
    const text = `${activity.agent || t('Agent')} ${doing}: ${t('“{name}”', { name: title(activity.clip) })}, ${ago(Date.now() - skew - activity.at)}${activity.note ? `. ${activity.note}` : ''}`;
    rows.push(h('div', { cls: 'live' },
      h('span', { cls: `dot${working() && !hold ? ' live' : ''}` }), h('span', { cls: 'grow' }, hold ? t('The agent will stop after this step. {text}', { text }) : text),
      tool('follow', t('Follow'), t('Show every step of the agent'), () => { S.follow = !S.follow; bar(); }, { on: S.follow }),
      hold ? tool('resume', t('Continue'), t('The agent goes on from here'), () => ask('hold', { on: false })) : tool('stop', t('Stop'), t('After the present step'), () => ask('hold', { on: true }))));
  }
  fill($('bar'), rows);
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
    h('div', { cls: 'pose' }, !S.playing && phase
      ? [h('span', { cls: 'grow' }, `${phase}, ${frame()}`), tool('mark', t('Mark this pose'), t('Write what to change in it'), () => openNote(null, 24, $('view').clientHeight))]
      : t('Poses')),
    (S.clip?.rows ?? []).map((r) => h('div', { cls: 'name' }, partName(r.name))));
  $('scrub').max = S.clip?.frames ?? 0;
  $('track').style.height = `${tall(S.clip?.rows.length ?? 0)}px`;
}

function poses() {
  if (!S.clip) return fill($('poses'));
  drawPoses({ clip: S.clip, pictures: S.pictures, marked: new Set(openMarks(S.id).map((m) => m.frame)), now: S.playing ? null : frame(), go: seek });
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
    return fill($('side'), sprites.side({ settings: S.data.sprites.error ? {} : S.data.sprites, made: S.made, error: S.spriteError, flat: S.data.flat, change: changeSprites, save: saveSprites }));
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

function tile(check) {
  const [name, , picture] = CHECKS[check.kind];
  return h('button', { type: 'button', cls: check.passed ? '' : 'warn', 'aria-label': `${name}: ${measured(check)}`, 'data-tip': t('Should be {wanted}. Worst place: {frames}.', { wanted: wanted(check), frames: frames(check) }), onclick: () => seek(check.from) },
    icon(picture), h('span', { cls: 'num' }, measured(check, true)));
}

const phrase = (name, bad) => t('Fix in “{name}”: {what}', { name, what: bad.map((k) => t('{check} should be {wanted}, now {measured} ({frames})', { check: lower(CHECKS[k.kind][0]), wanted: wanted(k), measured: measured(k), frames: frames(k) })).join('; ') });

function overviewSide(c) {
  const checks = S.clip?.checks ?? [];
  const bad = checks.filter((k) => !k.passed);
  const marks = S.data.marks.filter((m) => m.clip === c.id);
  const where = (m) => [m.part ? partName(m.part) : t('Whole pose'), m.phase ? t('pose “{pose}”', { pose: m.phase }) : t('frame {from}', { from: m.frame })].join(', ');
  const current = shownVersion();
  const waits = marks.some((m) => !m.answer);
  const again = t('Work through my marks');
  const by = (v) => c.accepted === v.number ? sign('ok', t('Accepted'), 'good') : v.by === 'person' ? sign('char', t('Your version'), 'm') : sign('agent', t('Version of the agent'), 'm');
  return [
    h('div', { cls: 'tiles' }, checks.map(tile)),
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
  const show = (name) => { if (!flat.hidden.delete(name)) flat.hidden.add(name); dirty = true; };
  const choose = (name) => { flat.chosen = flat.chosen === name ? null : name; side(); dirty = true; };
  return flat.model.parts.map(({ name }, i) => h('div', { cls: `r ${flat.chosen === name ? 'lit' : ''}` },
    h('input', { type: 'checkbox', id: `part-${i}`, 'aria-label': t('Show: {name}', { name: partName(name) }), checked: !flat.hidden.has(name), onchange: () => show(name) }),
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
        tool('close', t('Turn down'), t('Say why, and the agent will remember'), () => { S.rejecting = !S.rejecting; side(); }, { cls: 'b wide', on: S.rejecting })),
      S.rejecting && [h('label', { for: 'why', style: { display: 'block', margin: '10px 0 6px' } }, t('What is wrong?')),
        h('div', { cls: 'buttons' }, [t('Too sudden'), t('Lifeless'), t('Unnatural pose')].map((t) => h('button', { type: 'button', cls: 'o', onclick: why(t) }, t))),
        h('form', { cls: 'buttons', onsubmit: (e) => { e.preventDefault(); why($('why').value)(); } }, h('input', { id: 'why', cls: 'f', placeholder: t('Or in your own words') }), h('button', { cls: 'b w wide', 'aria-label': t('Turn down'), 'data-tip': '' }, icon('ok')))]);
  }
  parts.push(h('div', { cls: 'head' }, h('h2', {}, t('Your taste')), sign('info', t('Your taste'), 'm', t('The agent reads this before new work'))),
    S.data.taste.map((t) => h('div', { cls: 'r' }, t.liked ? sign('ok', t('You like it'), 'good') : sign('close', t('You do not like it'), 'warn'), h('span', { cls: 'grow' }, t.text), tool('close', t('Forget'), '', () => ask('remove_taste', { taste: t })))),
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
  const cell = (c, kind) => {
    const check = c.checks?.find((k) => k.kind === kind);
    if (!check) return h('td', { cls: 'm' }, '');
    return h('td', {}, h('button', { type: 'button', cls: `num ${check.passed ? 'yes' : 'no'}`, 'aria-label': `${CHECKS[kind][0]}: ${measured(check)}`, 'data-tip': t('Should be {wanted}', { wanted: wanted(check) }), onclick: async () => { select(c.id); S.side = 'over'; seek(check.from); } }, measured(check, true)));
  };
  fill($('tests'),
    h('p', { cls: bad.length ? 'warn' : 'good', role: 'status' }, bad.length ? t('{n} of {all} passed. To fix: {names}.', { n: passed, all: all.length, names: bad.map((c) => c.name).join(', ') }) : t('All {n} passed.', { n: all.length })),
    h('table', {}, h('thead', {}, h('tr', {}, h('th', {}, t('Clip')), kinds.map((k) => h('th', {}, sign(CHECKS[k][2], CHECKS[k][0], '', CHECKS[k][1]))))),
      h('tbody', {}, list.map((c) => {
        const [text, tone] = c.error ? [c.error, 'warn'] : [t('{n} of {all}', { n: c.checks.filter((k) => k.passed).length, all: c.checks.length }), c.passed ? 'good' : 'warn'];
        return h('tr', {}, h('td', {}, h('button', { type: 'button', onclick: () => select(c.id) }, thumb(c), h('span', {}, h('b', {}, c.name), h('br'), h('span', { cls: tone }, text)))), kinds.map((k) => cell(c, k)));
      }))));
}

/** The list of characters, with pictures of those that this window has not opened yet. */
async function readRecent() {
  const list = await invoke('recent_characters').catch(() => []);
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
      const wanted = [
        ...(news ? [{ root: news.root, clip: news.news.clip, size: 480, at: news.news.at }] : []),
        ...S.recent.filter((r) => !r.picture).slice(0, 5).map((r) => ({ root: r.root, clip: null, size: 80, at: 0 })),
      ].find((one) => !portraits.has(paintKey(one)));
      if (!wanted || !S.home) return;
      // One that cannot be drawn is not tried again.
      portraits.set(paintKey(wanted), await invoke('portrait', { root: wanted.root, clip: wanted.clip, size: wanted.size }).catch(() => ''));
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
  play(false);
  await readRecent();
  S.home = true;
  S.tab = 'clip';
  render();
  paintRecent();
}

/**
 * Runs a command that opens a character, on `clip` if one is given. It answers false when the person changed
 * their mind, and a number when the folder holds that many characters.
 */
async function openWith(command, input, clip = null) {
  try {
    const got = await invoke(command, input);
    if (got === false) return;
    if (typeof got === 'number') {
      await goHome();
      toast(t('There are several characters in this folder: {n}. Choose one on the left.', { n: got }));
      return;
    }
    Object.assign(S, { home: false, tab: 'clip', mode: 'main' });
    await refresh();
    opening(null);
    if (clip && S.data.clips.some((c) => c.id === clip)) {
      select(clip);
      play(!calm.matches);
    }
    invoke('showing').catch(console.error);
  } catch (error) {
    const [, empty] = String(error).match(/^no character in (.*)$/s) ?? [];
    toast(empty ? t('There is no character in {folder}. Choose the folder with the file character.toml, or one above it. To start from a model, drop it here.', { folder: empty }) : String(error), true);
    throw error;
  } finally {
    opening(null);
  }
}

/** An agent, or a folder dropped on the app's icon, wants something on the screen. */
async function takeAsked() {
  const asked = await invoke('asked');
  if (!asked) return false;
  $('dialog').hidden = true;
  if (S.tab === 'model') {
    // A character that is not saved yet would be lost.
    toast(t('“{name}” is ready to be seen. Finish here, then choose it on the launch screen.', { name: asked.root.split(/[\\/]/).at(-1) }));
    return true;
  }
  await openWith('open_folder', { root: asked.root }, asked.clip);
  return true;
}

let wait;
/** Says that a character is being read. A light one opens before the words would appear. */
function opening(name) {
  clearTimeout(wait);
  $('opening').hidden = true;
  if (!name) return;
  $('opening').textContent = t('Opening “{name}”…', { name });
  wait = setTimeout(() => { $('opening').hidden = false; }, 400);
}

function first() {
  const place = h('div', { cls: 'agents' });
  agentPanel(place).catch((error) => toast(String(error.text ?? error), true));
  const logo = h('div', { cls: 'logo' }, 'Animwright');
  const some = S.recent.length > 0;
  // What an agent made since the person last saw that character comes before everything else.
  const news = S.recent[0]?.news ? S.recent[0] : null;
  const clip = news?.news.clip?.replace(/^clips\/|\.toml$/g, '');
  const large = news && portraits.get(paintKey({ root: news.root, size: 480, at: news.news.at }));
  const see = (r) => openWith('open_folder', { root: r.root }, r.news?.clip).catch(() => {});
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
        !news && h('button', { type: 'button', 'data-tip': t('A ready example with six clips'), onclick: () => openWith('take_knight').catch(() => {}) }, t('Take the knight')),
        h('button', { type: 'button', 'data-tip': t('A folder with a character, or a project with several'), onclick: () => openWith('choose_folder').catch(() => {}) }, t('Open a folder'))),
      h('h2', {}, t('Your agent')), place)),
    h('div', { cls: 'corner' }, update, h('button', { type: 'button', cls: 'i language', 'aria-label': other, onclick: () => change(null) }, other)));
}

/** A model or a folder of a character, dropped anywhere on the window. */
async function dropped(path) {
  if (S.tab === 'model') return;
  if (/\.(glb|vrm|fbx)$/i.test(path)) await addModel(false, path);
  else await openWith('open_folder', { root: path.replace(/[\\/]character\.toml$/, '') }).catch(() => {});
}

const agentPanel = (place) => agents.panel(place, {
  open: Boolean(S.data) && !S.home, copy, changed: (names) => { S.agents = names; header(); },
});

async function dialog() {
  const { agent, at } = S.data?.activity ?? {};
  const place = h('div', { cls: 'agents' });
  await agentPanel(place);
  fill($('dialog'), h('section', { role: 'dialog', 'aria-label': t('Agents'), 'aria-modal': true },
    h('h1', { style: { fontSize: '18px' } }, t('Agents')),
    at > 0 && h('p', { cls: 'm' }, t('{agent}: last step {ago}', { agent: agent || t('Agent'), ago: ago(Date.now() - skew - at) })),
    place,
    h('div', { cls: 'buttons', style: { justifyContent: 'flex-end', marginTop: '16px' } }, h('button', { type: 'button', cls: 'b', id: 'dialog-close', onclick: () => { $('dialog').hidden = true; } }, t('Done')))));
  $('dialog').hidden = false;
  $('dialog-close').focus();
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
  $('counter').textContent = t('Frame {n} / {all}', { n: frame(), all: S.clip.frames });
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
  $('open').addEventListener('click', () => openWith('choose_folder').catch(() => {}));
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
  $('language').addEventListener('click', () => {
    const { id, version, side } = S;
    change(S.data && !S.home && { id, version, side, tab: S.tab === 'model' ? 'clip' : S.tab });
  });
  agents.connected().then((names) => { S.agents = names; header(); }).catch(console.error);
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
  await listen('asked', () => takeAsked().catch(console.error));
  await listen('changed', () => refresh().catch(() => {}));
  requestAnimationFrame(tick);
  // After a change of language the same character stays open, on the same clip.
  const place = JSON.parse(sessionStorage.getItem('again'));
  sessionStorage.removeItem('again');
  const again = place && await invoke('overview').then(() => true, () => false);
  if (again) Object.assign(S, place);
  if (again || await invoke('started')) {
    S.playing = !calm.matches;
    await refresh();
  } else {
    S.playing = !calm.matches;
    if (!await takeAsked().catch(() => false)) await goHome();
  }
  setInterval(async () => {
    // An agent may finish something while the person looks at the launch screen.
    if (!S.home || document.hidden || !await readRecent() || !S.home) return;
    first();
    paintRecent();
  }, 3_000);
}

begin().catch((error) => { console.error(error); toast(String(error), true); });

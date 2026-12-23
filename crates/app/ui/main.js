import { $, fill, h, icon, sign, tool } from './dom.js';
import * as agents from './agents.js';
import * as character from './character.js';
import { Flat } from './flat.js';
import * as sprites from './sprites.js';
import { Stage } from './stage.js';
import { tips } from './tip.js';
import { watch } from './updates.js';
import { drawLines, drawPoses, tall } from './timeline.js';
import { CHECKS, PARTS, about, ago, count, measured, part as partName, wanted } from './words.js';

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
  home: false, recent: [], // the launch screen, also while a character is open
};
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

/** Reads the project again. Called at the start and whenever any file in it changes. */
async function refresh() {
  const turn = ++latest;
  const data = await ask('overview');
  if (turn !== latest) return;
  const before = S.data;
  const other = before?.root !== data.root;
  skew = Date.now() - data.now;
  S.data = data;
  if (other || data.reloaded || !stage.model) {
    kept.clear();
    await loadModel();
    if (turn !== latest) return;
  }
  if (other || !item()) {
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
  toast(`Збережено: ${await ask('save_sprites', { id: S.id, version: S.version })}`);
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
  toast(on ? `«${c.name}», v${version}: прийнято.` : `«${c.name}»: більше не прийнято.`);
}

async function copy(text) {
  await navigator.clipboard.writeText(text);
  toast(`Скопійовано: ${text}`);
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
  $('note-where').textContent = [name ? partName(name) : 'Уся поза', phase ? `поза «${phase}»` : `кадр ${frame()}`].join(', ');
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
    toast(`Перенесено рухів: ${S.data.clips.length}, пройшли тести: ${good}.${left.length ? ` Цьому тілу не підходять: ${left.join(', ')}.` : ''}`, left.length > 0);
    return;
  }
  toast(fresh ? 'Персонаж готовий.' : 'Персонажа змінено, усі кліпи перевірено.');
}

// ---- Drawing ----

function render() {
  const open = !!S.data && !S.home;
  $('first').hidden = open || S.tab === 'model';
  $('work').hidden = !open || S.tab !== 'clip';
  $('tests').hidden = !open || S.tab !== 'tests';
  $('model').hidden = S.tab !== 'model';
  document.querySelector('header').hidden = document.querySelector('footer').hidden = !open && S.tab !== 'model';
  header();
  if (S.tab === 'model') return character.draw();
  if (!open) return first();
  if (S.tab === 'tests') tests();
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
    tab('clip', 'clips', 'Кліпи', 'Усі рухи персонажа', open('clip')),
    tab('tests', 'tests', 'Тести', sound ? 'Уся збірка рухів пройшла' : 'Є рухи, які треба поправити', open('tests'), all.length > 0 && h('span', { cls: `num ${sound ? '' : 'warn'}` }, `${good}/${all.length}`)),
    !S.data.flat && tab('model', 'char', 'Персонаж', 'Модель, кістки, зброя й зріст', own),
  ] : []);
  $('title').textContent = S.data?.name ?? '';
  // An agent speaks only while it works, so a quiet one is still connected. It is also the same in every folder.
  const { agent, at } = S.data?.activity ?? {};
  const known = agent || S.agents.join(', ');
  const state = at ? working() ? known || 'Агент' : `${known || 'Агент'}, ${ago(Date.now() - skew - at)}` : known || 'Підключити агента';
  $('agent').dataset.tip = working() ? 'Агент працює' : at ? 'Агент чекає на твоє прохання. Час показує його останній крок.' : known ? 'З цим персонажем агент ще не працював' : 'Показати, як підключити';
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
    toast(`Повернуто v${back}. Попередній стан теж збережено.`);
    await show();
  };
  fill($('toolbar'),
    main && [!own && mode('look', 'Перегляд', flatly ? 'Тягни й наближай' : 'Крути й розглядай рух'), !own && mode('mark', 'Позначити', 'Клацни по тілу й напиши, що змінити', 'i mark'), !own && h('span', { cls: 'rule' }),
    layer('skeleton', 'skel', 'Скелет', flatly ? 'Точки обертання частин' : 'Кістки поверх моделі'), layer('near', 'near', 'Сусідні кадри', 'Напівпрозорі пози до і після цього кадру'), layer('path', 'arc', 'Траєкторія', 'Шлях зброї чи частини тіла за весь рух'),
    tool('align', 'Вирівняти вигляд', 'Персонаж знову по центру', () => { stage.framed = false; dirty = true; })],
    h('span', { cls: 'grow' }),
    h('div', { cls: 'modes', role: 'group', 'aria-label': 'Вигляд' },
      flatly ? face('main', 'parts', 'З частин', 'Плаский персонаж, у якого рухається кожна частина') : face('main', 'cube', '3D', 'Модель зі скелетом'),
      face('sprites', 'sprites', 'Спрайти', 'Кадри для 2D-гри, як вони виглядатимуть у ній')),
    h('span', { cls: 'grow' }),
    main && many > 0 && tool('variants', count(many, 'варіант', 'варіанти', 'варіантів'), 'Порівняти й обрати інший', async () => { if (S.grid) S.grid = false; else await openGrid(); render(); }, { on: S.grid, more: h('span', { cls: 'num' }, many) }),
    main && S.beforeVersion && !S.grid && tool('compare', `Порівняти з v${S.beforeVersion}`, 'Стара версія синім поверх нової', async () => { S.compare = !S.compare; await compareWith(); render(); }, { on: S.compare }),
    own ? null : viewing
      ? tool('undo', `Повернути v${S.version}`, 'Теперішній стан теж збережеться', bring, { cls: 'b p wide' })
      : tool('ok', accepted ? 'Прийнято' : `Прийняти${c?.current ? ` v${c.current}` : ''}`, !c ? 'Спершу потрібен кліп' : c.error ? 'Файл кліпу не читається' : accepted ? 'Клацни, щоб скасувати' : 'Позначити рух готовим для гри', accept, { cls: `b wide ${accepted ? 'good' : 'p'}`, off: !c || !!c.error }),
  );
  $('view').classList.toggle('marking', S.tool === 'mark');
}

/** Icon, words, colour and explanation of a clip's state. */
function status(c) {
  if (c.error) return ['bad', 'Файл не читається', 'warn', c.error];
  if (working() && S.data.activity.clip === c.id) return ['agent', S.data.hold ? 'Агент зупиняється' : 'Агент працює', ''];
  const failed = c.checks.filter((k) => !k.passed);
  if (failed.length) return ['bad', `Не пройшло: ${failed.length}`, 'warn', failed.map((k) => CHECKS[k.kind][0]).join(', ')];
  if (c.accepted !== null && c.accepted === c.current) return ['ok', 'Прийнято', 'good'];
  const marks = openMarks(c.id).length;
  return marks ? ['mark', count(marks, 'позначка', 'позначки', 'позначок'), 'warn', 'Агент ще не виправив'] : ['wait', 'Чекає на тебе', 'm', 'Подивись і прийми або познач, що змінити'];
}

function clips() {
  const wanted_ = S.query.trim().toLowerCase();
  const found = (c) => c.name.toLowerCase().includes(wanted_);
  const list = S.data.clips.filter(found);
  const own = S.data.own.filter(found);
  fill($('clips'),
    h('input', { id: 'query', cls: 'f', value: S.query, placeholder: 'Знайти кліп', 'aria-label': 'Знайти кліп', oninput: (e) => { S.query = e.target.value; clips(); } }),
    list.map((c) => {
      const [name, text, tone, tip] = status(c);
      return h('button', { type: 'button', cls: c.id === S.id ? 'lit' : '', 'aria-pressed': c.id === S.id, onclick: () => select(c.id) }, thumb(c), h('span', { cls: 'grow' }, c.name), sign(name, text, tone, tip));
    }),
    !S.data.clips.length && h('p', { cls: 'm' }, 'Кліпів ще немає.'),
    own.length > 0 && h('div', { cls: 'head' }, h('h2', {}, 'З моделі'), sign('info', 'Рухи з файлу моделі', 'm', 'Їх можна дивитися й робити з них спрайти. Агент теж їх бачить і може взяти за зразок.')),
    own.map((o) => h('button', { type: 'button', cls: o.id === S.id ? 'lit' : '', 'aria-pressed': o.id === S.id, onclick: () => select(o.id) }, sign('own', 'Рух із моделі', 'm'), h('span', { cls: 'grow' }, o.name))),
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
    h('b', {}, `Варіант ${i + 1}`),
    one.rejected ? h('span', { cls: 'tag warn' }, one.rejected) : null)));
}

function bar() {
  const rows = [];
  const { activity, hold } = S.data;
  if (S.compare && S.before && !S.grid) rows.push(h('div', { style: { color: 'var(--ghost)', paddingRight: '12px' } }, `Синім v${S.beforeVersion}`));
  if (S.error) rows.push(h('div', { cls: 'live warn' }, h('span', { cls: 'grow' }, S.error)));
  if ((working() || hold) && activity.clip && !S.grid) {
    const doing = { look: 'дивиться', vary: 'перебирає варіанти', varied: 'показує варіанти', close_mark: 'виправив позначку' }[activity.tool] ?? 'працює';
    const text = `${activity.agent || 'Агент'} ${doing}: «${title(activity.clip)}», ${ago(Date.now() - skew - activity.at)}${activity.note ? `. ${activity.note}` : ''}`;
    rows.push(h('div', { cls: 'live' },
      h('span', { cls: `dot${working() && !hold ? ' live' : ''}` }), h('span', { cls: 'grow' }, hold ? `Агент зупиниться після цього кроку. ${text}` : text),
      tool('follow', 'Стежити', 'Показувати кожен крок агента', () => { S.follow = !S.follow; bar(); }, { on: S.follow }),
      hold ? tool('resume', 'Продовжити', 'Агент піде далі з цього місця', () => ask('hold', { on: false })) : tool('stop', 'Зупинити', 'Після поточного кроку', () => ask('hold', { on: true }))));
  }
  fill($('bar'), rows);
}

function controls() {
  const phase = phaseAt(frame());
  const speeds = [1, 0.5, 0.25];
  fill($('controls'),
    h('div', { cls: 'keys' },
      tool('back', 'Кадр назад', 'Стрілка вліво', () => seek(frame() - 1)),
      tool(S.playing ? 'pause' : 'play', S.playing ? 'Пауза' : 'Грати', 'Пробіл', () => play(), { cls: 'i on' }),
      tool('next', 'Кадр вперед', 'Стрілка вправо', () => seek(frame() + 1)),
      h('span', { cls: 'grow' }),
      h('button', { type: 'button', cls: 'i', 'aria-label': 'Швидкість', 'data-tip': 'Звичайна, половина або чверть', onclick: () => { S.speed = speeds[(speeds.indexOf(S.speed) + 1) % 3]; controls(); } }, `${S.speed.toLocaleString('uk')}×`)),
    h('div', { cls: 'pose' }, !S.playing && phase
      ? [h('span', { cls: 'grow' }, `${phase}, ${frame()}`), tool('mark', 'Позначити позу', 'Напиши, що змінити саме в ній', () => openNote(null, 24, $('view').clientHeight))]
      : 'Пози'),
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
    const phrase = `Працюй з персонажем ${S.data.root}/character.toml. Зроби першу анімацію: спокійну стійку.`;
    return fill($('side'), h('h2', {}, 'Перший рух'), h('p', {}, `Скажи агенту: «${phrase}»`), h('button', { type: 'button', cls: 'b', onclick: () => copy(phrase) }, 'Скопіювати'));
  }
  if (S.mode === 'sprites') {
    return fill($('side'), sprites.side({ settings: S.data.sprites.error ? {} : S.data.sprites, made: S.made, error: S.spriteError, flat: S.data.flat, change: changeSprites, save: saveSprites }));
  }
  if (c.own) {
    const phrase = `Подивись на рух моделі «${c.name}» (clip = "${c.id}") і зроби за цим зразком свій кліп.`;
    return fill($('side'), h('div', { cls: 'head' }, h('h2', {}, c.name), sign('own', 'Рух із моделі', 'm', 'Він лежить у самому файлі, тому тут його не змінити')),
      S.clip && h('p', { cls: 'm' }, `${(S.clip.frames / S.clip.fps).toLocaleString('uk', { maximumFractionDigits: 1 })} с`),
      h('p', {}, `Скажи агенту: «${phrase}»`), h('button', { type: 'button', cls: 'b', onclick: () => copy(phrase) }, 'Скопіювати'));
  }
  if (S.grid) return fill($('side'), variantSide(c));
  const tab = (key, name, label, tip) => tool(name, label, tip, () => { S.side = key; side(); }, { cls: '', on: S.side === key });
  fill($('side'), h('div', { cls: 'segments', role: 'group', 'aria-label': 'Панель' }, tab('over', 'tests', 'Огляд', 'Тести, позначки й версії'), tab('agent', 'agent', 'Робота агента', 'Що змінив, що побачив, що виміряв'), S.data.flat && tab('parts', 'parts', 'Частини', 'З чого складений персонаж')), S.side === 'agent' ? agentSide(c) : S.side === 'parts' && S.data.flat ? partsSide() : overviewSide(c));
}

const lower = (text) => text[0].toLowerCase() + text.slice(1);
const frames = (k) => `кадр ${k.from}${k.to > k.from ? `–${k.to}` : ''}`;

function tile(check) {
  const [name, , picture] = CHECKS[check.kind];
  return h('button', { type: 'button', cls: check.passed ? '' : 'warn', 'aria-label': `${name}: ${measured(check)}`, 'data-tip': `Треба ${wanted(check)}. Найгірше місце: ${frames(check)}.`, onclick: () => seek(check.from) },
    icon(picture), h('span', { cls: 'num' }, measured(check).replace('кадр ', '')));
}

const phrase = (name, bad) => `Виправ у «${name}»: ${bad.map((k) => `${lower(CHECKS[k.kind][0])} треба ${wanted(k)}, зараз ${measured(k)} (${frames(k)})`).join('; ')}`;

function overviewSide(c) {
  const checks = S.clip?.checks ?? [];
  const bad = checks.filter((k) => !k.passed);
  const marks = S.data.marks.filter((m) => m.clip === c.id);
  const where = (m) => [m.part ? partName(m.part) : 'Уся поза', m.phase ? `поза «${m.phase}»` : `кадр ${m.frame}`].join(', ');
  const current = shownVersion();
  const waits = marks.some((m) => !m.answer);
  const again = 'Доопрацюй за моїми позначками';
  const by = (v) => c.accepted === v.number ? sign('ok', 'Прийнято', 'good') : v.by === 'person' ? sign('char', 'Твоя версія', 'm') : sign('agent', 'Версія агента', 'm');
  return [
    h('div', { cls: 'tiles' }, checks.map(tile)),
    bad.length > 0 && h('div', { cls: 'fix warn' },
      h('div', { cls: 'grow' }, bad.map((k) => h('div', {}, `${CHECKS[k.kind][0]}: ${measured(k)}, треба ${wanted(k)}`))),
      tool('copy', 'Скопіювати фразу для агента', phrase(c.name, bad), () => copy(phrase(c.name, bad)))),
    h('div', { cls: 'head' }, h('h2', {}, 'Позначки'),
      waits ? tool('copy', 'Скопіювати фразу для агента', `Встав агенту: «${again}»`, () => copy(again))
        : tool('plus', 'Позначити', 'Клацни по тілу й напиши, що змінити', () => { Object.assign(S, { tool: 'mark', mode: 'main' }); play(false); render(); })),
    marks.map((m) => h('div', { cls: 'card' },
      h('button', { type: 'button', onclick: () => seek(m.frame) }, h('span', { cls: m.answer ? 'good' : 'warn' }, where(m)), h('br'), m.text, m.answer && [h('br'), h('span', { cls: 'm' }, m.answer)]),
      m.answer && sign('ok', 'Виправлено', 'good'),
      tool('close', 'Прибрати позначку', '', () => ask('remove_mark', { id: m.id })))),
    h('div', { cls: 'head' }, h('h2', {}, 'Версії'), !c.versions.length && sign('info', 'Версій ще немає', 'm', 'З’являться, коли агент подивиться на кліп')),
    c.current === null && c.versions.length > 0 && h('button', { type: 'button', cls: `version ${S.version === null ? 'lit' : ''}`, onclick: () => { S.version = null; show(); } }, h('b', {}, 'зараз'), h('span', { cls: 'grow' }), sign('wait', 'Файл змінено', 'm', 'Агент ще не дивився')),
    [...c.versions].reverse().map((v) => h('button', { type: 'button', cls: `version ${current === v.number ? 'lit' : ''}`, 'aria-pressed': current === v.number, onclick: () => { S.version = v.number === c.current ? null : v.number; show(); } },
      h('b', {}, `v${v.number}`), h('span', { cls: 'grow' }, about(v)), by(v))),
  ];
}

function agentSide(c) {
  if (!c.versions.length) return h('p', { cls: 'm' }, 'Агент ще не дивився на цей кліп.');
  const recent = [...c.versions].reverse().slice(0, 12);
  return recent.map((v) => {
    const state = h('span', {});
    const strip = h('button', { type: 'button', cls: 'strip', 'aria-label': `Показати v${v.number}`, onclick: () => { S.version = v.number === c.current ? null : v.number; show(); } });
    const got = h('p', {});
    remember('clip', { id: c.id, version: v.number }).then((clip) => {
      const bad = clip.checks.filter((k) => !k.passed);
      fill(state, bad.length ? sign('bad', 'Не пройшла', 'warn') : sign('ok', 'Пройшла', 'good', 'Усі тести'));
      got.className = 'warn';
      if (bad.length) fill(got, sign('tests', 'Виміряно'), h('span', {}, bad.map((k) => `${CHECKS[k.kind][0]}: ${measured(k)}, треба ${wanted(k)}`).join('; ')));
      const hit = clip.keys.some((k) => k.phase) && clip.fastest ? clip.fastest : Math.round(clip.frames / 2);
      painted(strip, c.id, v.number, [Math.round(hit / 2), hit, clip.frames], 90);
    }, (error) => { fill(state, sign('bad', 'Не читається', 'warn')); got.className = 'warn'; got.textContent = String(error); });
    return h('section', { cls: 'try' },
      h('div', { style: { display: 'flex', marginBottom: '6px' } }, h('b', { cls: 'grow' }, `v${v.number}`, h('span', { cls: 'm', style: { fontWeight: 400 } }, `, ${ago(Date.now() - skew - v.at)}`)), state),
      h('p', {}, v.by === 'person' ? sign('char', 'Твоя версія') : sign('mark', 'Що змінив агент'), h('span', {}, about(v))), strip, got);
  });
}

/** Parts from the front to the back, as layers in a drawing program. */
function partsSide() {
  const show = (name) => { if (!flat.hidden.delete(name)) flat.hidden.add(name); dirty = true; };
  const choose = (name) => { flat.chosen = flat.chosen === name ? null : name; side(); dirty = true; };
  return flat.model.parts.map(({ name }, i) => h('div', { cls: `r ${flat.chosen === name ? 'lit' : ''}` },
    h('input', { type: 'checkbox', id: `part-${i}`, 'aria-label': `Показувати: ${partName(name)}`, checked: !flat.hidden.has(name), onchange: () => show(name) }),
    h('button', { type: 'button', cls: 'grow', style: { textAlign: 'left', padding: '6px 0' }, 'aria-pressed': flat.chosen === name, onclick: () => choose(name) }, partName(name))));
}

function variantSide(c) {
  const v = c.variants;
  const parts = [h('div', { cls: 'head' }, h('h2', {}, count(v.items.length, 'варіант', 'варіанти', 'варіантів')), sign('info', `Перебрано ${v.tried}, пройшли ${v.passed}`, 'm', 'Тут найрізніші з них. Числа лише відкидають зламане, найживіший обирай на око.'))];
  const one = v.items[S.picked];
  if (one) {
    const why = (text) => async () => {
      if (!text.trim()) return;
      await ask('reject_variant', { id: c.id, index: S.picked, why: text.trim() });
      await ask('add_taste', { taste: { liked: false, text: text.trim() } });
      S.rejecting = false;
    };
    parts.push(h('h2', {}, `Варіант ${S.picked + 1}`),
      one.values.map(([name, value]) => h('div', { cls: 'check' }, h('span', { cls: 'm grow' }, name), h('span', { cls: 'num' }, value.toLocaleString('uk', { maximumFractionDigits: 2 })))),
      h('div', { cls: 'buttons' },
        tool('ok', 'Взяти цей', 'Стане новою версією кліпу', async () => { const n = await ask('use_variant', { id: c.id, index: S.picked }); Object.assign(S, { grid: false, version: null, side: 'over' }); toast(`Варіант тепер є версією v${n}.`); await show(); }, { cls: 'b p wide grow' }),
        tool('close', 'Відхилити', 'Скажи чому, агент запам’ятає', () => { S.rejecting = !S.rejecting; side(); }, { cls: 'b wide', on: S.rejecting })),
      S.rejecting && [h('label', { for: 'why', style: { display: 'block', margin: '10px 0 6px' } }, 'Що не так?'),
        h('div', { cls: 'buttons' }, ['Занадто різко', 'Мляво', 'Неприродна поза'].map((t) => h('button', { type: 'button', cls: 'o', onclick: why(t) }, t))),
        h('form', { cls: 'buttons', onsubmit: (e) => { e.preventDefault(); why($('why').value)(); } }, h('input', { id: 'why', cls: 'f', placeholder: 'Або своїми словами' }), h('button', { cls: 'b w wide', 'aria-label': 'Відхилити', 'data-tip': '' }, icon('ok')))]);
  }
  parts.push(h('div', { cls: 'head' }, h('h2', {}, 'Твій смак'), sign('info', 'Твій смак', 'm', 'Агент читає це перед новою роботою')),
    S.data.taste.map((t) => h('div', { cls: 'r' }, t.liked ? sign('ok', 'Подобається', 'good') : sign('close', 'Не подобається', 'warn'), h('span', { cls: 'grow' }, t.text), tool('close', 'Забути', '', () => ask('remove_taste', { taste: t })))),
    h('form', { cls: 'buttons', onsubmit: async (e) => { e.preventDefault(); const text = $('like').value.trim(); $('like').value = ''; if (text) await ask('add_taste', { taste: { liked: true, text } }); } },
      h('input', { id: 'like', cls: 'f', placeholder: 'Що тобі подобається в рухах?' })));
  return parts;
}

function tests() {
  const list = S.data.clips;
  const kinds = Object.keys(CHECKS);
  const all = list.flatMap((c) => c.checks ?? []);
  const bad = list.filter((c) => c.error || c.checks.some((k) => !k.passed));
  const passed = all.filter((k) => k.passed).length;
  const cell = (c, kind) => {
    const check = c.checks?.find((k) => k.kind === kind);
    if (!check) return h('td', { cls: 'm' }, '');
    return h('td', {}, h('button', { type: 'button', cls: `num ${check.passed ? 'yes' : 'no'}`, 'aria-label': `${CHECKS[kind][0]}: ${measured(check)}`, 'data-tip': `Треба ${wanted(check)}`, onclick: async () => { select(c.id); S.side = 'over'; seek(check.from); } }, measured(check).replace('кадр ', '')));
  };
  fill($('tests'),
    h('p', { cls: bad.length ? 'warn' : 'good', role: 'status' }, bad.length ? `Пройдено ${passed} з ${all.length}. Треба поправити: ${bad.map((c) => c.name).join(', ')}.` : `Усі ${all.length} пройдено.`),
    h('table', {}, h('thead', {}, h('tr', {}, h('th', {}, 'Кліп'), kinds.map((k) => h('th', {}, sign(CHECKS[k][2], CHECKS[k][0], '', CHECKS[k][1]))))),
      h('tbody', {}, list.map((c) => {
        const [text, tone] = c.error ? [c.error, 'warn'] : [`${c.checks.filter((k) => k.passed).length} з ${c.checks.length}`, c.passed ? 'good' : 'warn'];
        return h('tr', {}, h('td', {}, h('button', { type: 'button', onclick: () => select(c.id) }, thumb(c), h('span', {}, h('b', {}, c.name), h('br'), h('span', { cls: tone }, text)))), kinds.map((k) => cell(c, k)));
      }))));
}

async function goHome() {
  play(false);
  S.recent = await invoke('recent_characters').catch(() => []);
  S.home = true;
  S.tab = 'clip';
  render();
}

/** Runs a command that opens a character. It answers false when the person changed their mind. */
async function openWith(command, input) {
  if (await ask(command, input) === false) return;
  Object.assign(S, { home: false, tab: 'clip', mode: 'main' });
  await refresh();
}

function first() {
  const place = h('div', { cls: 'agents' });
  agentPanel(place).catch((error) => toast(String(error.text ?? error), true));
  const logo = h('div', { cls: 'logo' }, 'Aviato');
  const some = S.recent.length > 0;
  fill($('first'),
    some && h('aside', { cls: 'recent', 'aria-label': 'Останні' }, logo, h('h2', {}, 'Останні'), S.recent.map((r) =>
      h('button', { type: 'button', 'data-tip': r.root, onclick: () => openWith('open_folder', { root: r.root }) },
        h('span', { cls: 'thumb', style: { backgroundImage: r.picture ? `url(${r.picture})` : '' } }), h('b', { cls: 'grow' }, r.name), h('span', { cls: 'm' }, r.clips ? count(r.clips, 'рух', 'рухи', 'рухів') : 'ще без рухів')))),
    h('div', { cls: 'start' }, !some && logo, h('div', {},
      h('div', { cls: 'hero', 'aria-hidden': true }),
      h('h1', {}, 'Що сьогодні оживимо?'),
      h('div', { cls: 'ways' },
        h('button', { type: 'button', cls: 'drop', onclick: () => addModel() }, icon('cube'), h('span', {}, 'Кинь сюди модель', h('small', {}, 'GLB, VRM або FBX'))),
        h('button', { type: 'button', 'data-tip': 'Готовий приклад із шістьма рухами', onclick: () => openWith('take_knight') }, 'Взяти лицаря'),
        h('button', { type: 'button', 'aria-label': 'Відкрити папку', 'data-tip': 'Персонаж, з яким уже працювали', onclick: () => openWith('choose_folder') }, icon('folder'))),
      h('h2', {}, 'Твій агент'), place)));
}

/** A model or a folder of a character, dropped anywhere on the window. */
async function dropped(path) {
  if (S.tab === 'model') return;
  if (/\.(glb|vrm|fbx)$/i.test(path)) await addModel(false, path);
  else await openWith('open_folder', { root: path.replace(/[\\/]character\.toml$/, '') }).catch(() => toast('Сюди можна кинути модель GLB, VRM чи FBX або папку персонажа.', true));
}

const agentPanel = (place) => agents.panel(place, {
  open: Boolean(S.data) && !S.home, copy, changed: (names) => { S.agents = names; header(); },
});

async function dialog() {
  const { agent, at } = S.data?.activity ?? {};
  const place = h('div', { cls: 'agents' });
  await agentPanel(place);
  fill($('dialog'), h('section', { role: 'dialog', 'aria-label': 'Агенти', 'aria-modal': true },
    h('h1', { style: { fontSize: '18px' } }, 'Агенти'),
    at > 0 && h('p', { cls: 'm' }, `${agent || 'Агент'}: останній крок ${ago(Date.now() - skew - at)}`),
    place,
    h('div', { cls: 'buttons', style: { justifyContent: 'flex-end', marginTop: '16px' } }, h('button', { type: 'button', cls: 'b', id: 'dialog-close', onclick: () => { $('dialog').hidden = true; } }, 'Готово'))));
  $('dialog').hidden = false;
  $('dialog-close').focus();
}

function footer() {
  $('foot').textContent = S.data ? S.data.root : '';
  $('speed').textContent = S.data ? `${count(S.data.clips.length, 'кліп', 'кліпи', 'кліпів')}${S.clip ? `, ${S.clip.fps} кадрів/с` : ''}` : '';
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
  $('counter').textContent = `Кадр ${frame()} / ${S.clip.frames}`;
  $('corner').textContent = S.version !== null && S.version !== item()?.current ? `Стара версія v${S.version}` : S.tool === 'mark' ? 'Клацни по частині тіла чи зброї' : '';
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
  $('open').addEventListener('click', () => openWith('choose_folder'));
  $('home').addEventListener('click', goHome);
  $('add').addEventListener('click', () => addModel());
  $('agent').addEventListener('click', dialog);
  fill($('open'), icon('folder'));
  fill($('add'), icon('add'));
  tips();
  agents.connected().then((names) => { S.agents = names; header(); }).catch(console.error);
  watch($('update'), (text) => toast(text, true));
  document.addEventListener('keydown', keys);
  new ResizeObserver(() => { poses(); dirty = true; }).observe($('view'));
  setInterval(() => { if (S.data && !S.home) { header(); bar(); } }, 15_000);
  const over = (on) => () => document.body.classList.toggle('dropping', on && S.tab !== 'model');
  await listen('tauri://drag-enter', over(true));
  await listen('tauri://drag-leave', over(false));
  await listen('tauri://drag-drop', ({ payload }) => { over(false)(); if (payload.paths[0]) dropped(payload.paths[0]); });
  await listen('changed', () => refresh().catch(() => {}));
  requestAnimationFrame(tick);
  if (await ask('start').catch(() => false)) {
    S.playing = !calm.matches;
    await refresh();
  } else await goHome();
}

begin().catch((error) => { console.error(error); toast(String(error), true); });

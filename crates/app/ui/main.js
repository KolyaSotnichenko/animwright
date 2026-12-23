import { $, fill, h, icon } from './dom.js';
import * as character from './character.js';
import { Stage } from './stage.js';
import { drawLines, drawPoses } from './timeline.js';
import { CHECKS, PARTS, ROWS, about, ago, count, measured, wanted } from './words.js';

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

/** An agent that did something this recently counts as working. */
const WORKING = 120_000;
const COLUMNS = 3;
const calm = matchMedia('(prefers-reduced-motion: reduce)');

const S = {
  tab: 'clip', data: null, id: null,
  version: null, // null shows the file as it is now
  clip: null, before: null, beforeVersion: null, error: '', pictures: '',
  time: 0, playing: false, speed: 1, tool: 'look', side: 'over', follow: true, compare: false,
  grid: false, cells: [], picked: null, rejecting: false, query: '', pending: null, cell: null, client: 'Claude Code',
};
const kept = new Map(); // motion and pictures that were read already
let stage;
let dirty = true;
let skew = 0; // difference between this clock and the one that wrote the times
let latest = 0;

const item = () => S.data?.clips.find((c) => c.id === S.id);
const title = (id) => S.data.clips.find((c) => c.id === id)?.name ?? id;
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
    await stage.load(await ask('model'));
    if (turn !== latest) return;
  }
  if (other || !item()) {
    Object.assign(S, { id: data.clips[0]?.id ?? null, version: null, clip: null, before: null, grid: false, time: 0 });
  }
  const news = data.activity;
  if (before && !other && news.at !== before.activity.at && news.clip && S.follow && data.clips.some((c) => c.id === news.clip)) {
    if (news.clip !== S.id) Object.assign(S, { id: news.clip, time: 0, grid: false, picked: null });
    Object.assign(S, { tab: 'clip', side: 'agent', version: null });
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
  Object.assign(S, { tab: 'clip', id, version: null, time: 0, grid: false, picked: null, rejecting: false, pictures: '' });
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
  $('note-where').textContent = [name ? PARTS[name] : 'Уся поза', phase ? `поза «${phase}»` : `кадр ${frame()}`].join(', ');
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
async function addModel() {
  if (picking) return;
  picking = true;
  try {
    await character.pick(leaveModel, () => { S.tab = 'model'; render(); });
  } catch (error) {
    toast(String(error), true);
  } finally {
    picking = false;
  }
}

/** `fresh` says whether a new character was made. It is null when nothing was saved. */
async function leaveModel(fresh) {
  S.tab = 'clip';
  if (fresh === null) return render();
  await refresh();
  toast(fresh ? 'Персонаж готовий.' : 'Персонажа змінено, усі кліпи перевірено.');
}

// ---- Drawing ----

function render() {
  const open = !!S.data;
  $('first').hidden = open || S.tab === 'model';
  $('work').hidden = !open || S.tab !== 'clip';
  $('tests').hidden = !open || S.tab !== 'tests';
  $('model').hidden = S.tab !== 'model';
  $('open').hidden = !open;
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
  const tab = (id, label) => h('button', { type: 'button', 'aria-current': S.tab === id, onclick: () => { S.tab = id; render(); } }, label);
  const own = h('button', { type: 'button', 'aria-current': S.tab === 'model', onclick: () => { S.tab = 'model'; render(); character.edit(leaveModel).catch((e) => toast(String(e), true)); } }, 'Персонаж');
  fill($('tabs'), S.data ? [tab('clip', 'Кліпи'), tab('tests', 'Тести'), own] : []);
  $('title').textContent = S.data?.name ?? '';
  // An agent speaks only while it works, so a quiet one is still connected. It is also the same in every folder.
  const { agent, at } = S.data?.activity ?? {};
  if (agent) localStorage.setItem('agent', agent);
  const known = agent || localStorage.getItem('agent');
  const state = at ? working() ? known || 'Агент' : `${known || 'Агент'}, ${ago(Date.now() - skew - at)}` : known || 'Підключити агента';
  $('agent').title = working() ? 'Агент працює' : at ? 'Агент чекає на твоє прохання. Час показує його останній крок.' : known ? 'З цим персонажем агент ще не працював' : 'Показати, як підключити';
  fill($('agent'), h('span', { cls: `dot${working() ? ' live' : known ? ' idle' : ''}` }), state);
}

function toolbar() {
  const c = item();
  const toggle = (on, label, go, extra = '') => h('button', { type: 'button', cls: `i ${extra} ${on ? 'on' : ''}`, 'aria-pressed': on, onclick: go }, label);
  const layer = (key, label) => toggle(stage.layers[key], label, () => { stage.layers[key] = !stage.layers[key]; toolbar(); dirty = true; });
  const tool = (key, label, name, extra) => toggle(S.tool === key, [icon(name), label], () => { S.tool = key; if (key === 'mark') { play(false); S.grid = false; } closeNote(); render(); }, extra);
  const count_ = c?.variants?.items.length;
  const accepted = c && c.current !== null && c.accepted === c.current;
  const viewing = S.version !== null && S.version !== c?.current;
  fill($('toolbar'),
    tool('look', 'Перегляд', 'look'), tool('mark', 'Позначити', 'mark', 'mark'), h('span', { cls: 'rule' }),
    layer('skeleton', 'Скелет'), layer('near', 'Сусідні кадри'), layer('path', 'Траєкторія'),
    toggle(false, 'Вирівняти вигляд', () => { stage.framed = false; dirty = true; }),
    h('span', { cls: 'grow' }),
    count_ > 0 && h('button', { type: 'button', cls: `b ${S.grid ? 'lit' : ''}`, 'aria-pressed': S.grid, onclick: async () => { if (S.grid) S.grid = false; else await openGrid(); render(); } }, count(count_, 'варіант', 'варіанти', 'варіантів')),
    S.beforeVersion && !S.grid && h('button', { type: 'button', cls: `b ${S.compare ? 'lit' : ''}`, 'aria-pressed': S.compare, onclick: async () => { S.compare = !S.compare; await compareWith(); render(); } }, `Порівняти з v${S.beforeVersion}`),
    viewing
      ? h('button', { type: 'button', cls: 'b p', onclick: async () => { const back = S.version; await ask('restore', { id: S.id, version: back }); S.version = null; toast(`Повернуто v${back}. Попередній стан теж збережено.`); await show(); } }, `Повернути v${S.version}`)
      : h('button', { type: 'button', cls: `b ${accepted ? '' : 'p'}`, disabled: !c || !!c.error, onclick: accept }, accepted ? 'Прийнято' : `Прийняти${c?.current ? ` v${c.current}` : ''}`),
  );
  $('view').classList.toggle('marking', S.tool === 'mark');
}

function status(c) {
  if (c.error) return ['файл не читається', 'warn'];
  if (working() && S.data.activity.clip === c.id) return [S.data.hold ? 'агент зупиняється' : 'агент працює', ''];
  const failed = c.checks.filter((k) => !k.passed).length;
  if (failed) return [`не пройшло: ${failed}`, 'warn'];
  if (c.accepted !== null && c.accepted === c.current) return ['прийнято', 'good'];
  const marks = openMarks(c.id).length;
  return marks ? [count(marks, 'позначка', 'позначки', 'позначок'), 'warn'] : ['чекає на тебе', 'm'];
}

function clips() {
  const wanted_ = S.query.trim().toLowerCase();
  const list = S.data.clips.filter((c) => c.name.toLowerCase().includes(wanted_));
  fill($('clips'),
    h('input', { id: 'query', cls: 'f', value: S.query, placeholder: 'Знайти кліп', 'aria-label': 'Знайти кліп', oninput: (e) => { S.query = e.target.value; clips(); } }),
    list.map((c) => {
      const [text, tone] = status(c);
      return h('button', { type: 'button', cls: c.id === S.id ? 'lit' : '', 'aria-pressed': c.id === S.id, onclick: () => select(c.id) }, thumb(c), h('span', { cls: 'grow' }, c.name, h('br'), h('span', { cls: tone }, text)));
    }),
    !S.data.clips.length && h('p', { cls: 'm' }, 'Кліпів ще немає.'),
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
  if (S.compare && S.before && !S.grid) rows.push(h('div', { style: { color: '#8fc1ff', paddingRight: '12px' } }, `Синім v${S.beforeVersion}`));
  if (S.error) rows.push(h('div', { cls: 'live warn' }, h('span', { cls: 'grow' }, S.error)));
  if ((working() || hold) && activity.clip && !S.grid) {
    const doing = { look: 'дивиться', vary: 'перебирає варіанти', varied: 'показує варіанти', close_mark: 'виправив позначку' }[activity.tool] ?? 'працює';
    const text = `${activity.agent || 'Агент'} ${doing}: «${title(activity.clip)}», ${ago(Date.now() - skew - activity.at)}${activity.note ? `. ${activity.note}` : ''}`;
    rows.push(h('div', { cls: 'live' },
      h('span', { cls: `dot${working() && !hold ? ' live' : ''}` }), h('span', { cls: 'grow' }, hold ? `Агент зупиниться після цього кроку. ${text}` : text),
      h('button', { type: 'button', cls: `b ${S.follow ? 'lit' : ''}`, 'aria-pressed': S.follow, onclick: () => { S.follow = !S.follow; bar(); } }, 'Стежити'),
      h('button', { type: 'button', cls: 'b', onclick: () => ask('hold', { on: !hold }) }, hold ? 'Нехай працює далі' : 'Зупинити')));
  }
  fill($('bar'), rows);
}

function controls() {
  const button = (name, label, go, cls = '') => h('button', { type: 'button', cls: `i ${cls}`, 'aria-label': label, title: label, onclick: go }, icon(name));
  const phase = phaseAt(frame());
  const speeds = [1, 0.5, 0.25];
  fill($('controls'),
    h('div', { cls: 'keys' },
      button('back', 'Кадр назад', () => seek(frame() - 1)),
      button(S.playing ? 'pause' : 'play', S.playing ? 'Пауза' : 'Грати', () => play(), 'on'),
      button('next', 'Кадр вперед', () => seek(frame() + 1)),
      h('span', { cls: 'grow' }),
      h('button', { type: 'button', cls: 'i', title: 'Швидкість', onclick: () => { S.speed = speeds[(speeds.indexOf(S.speed) + 1) % 3]; controls(); } }, `${S.speed.toLocaleString('uk')}×`)),
    h('div', { cls: 'pose' }, !S.playing && phase
      ? [`Поза «${phase}», кадр ${frame()}`, h('button', { type: 'button', cls: 'b', onclick: () => openNote(null, 24, $('view').clientHeight) }, 'Позначити позу')]
      : 'Пози'),
    (S.clip?.rows ?? []).map((r) => h('div', { cls: 'name' }, ROWS[r.name])));
  $('scrub').max = S.clip?.frames ?? 0;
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
  if (S.grid) return fill($('side'), variantSide(c));
  const tab = (key, label) => h('button', { type: 'button', cls: S.side === key ? 'on' : '', 'aria-pressed': S.side === key, onclick: () => { S.side = key; side(); } }, label);
  fill($('side'), h('div', { cls: 'segments', role: 'group', 'aria-label': 'Панель' }, tab('over', 'Огляд'), tab('agent', 'Робота агента')), S.side === 'over' ? overviewSide(c) : agentSide(c));
}

function checkRow(check) {
  return h('button', { type: 'button', cls: `check ${check.passed ? '' : 'warn'}`, title: `${CHECKS[check.kind][1]} Найгірше місце: кадр ${check.from}${check.to > check.from ? `–${check.to}` : ''}.`, onclick: () => seek(check.from) },
    icon(check.passed ? 'ok' : 'bad'), h('span', { cls: 'grow' }, CHECKS[check.kind][0]), h('span', { cls: 'm' }, wanted(check)), h('span', { cls: 'num' }, measured(check)));
}

const phrase = (name, bad) => `Виправ у «${name}»: ${bad.map((k) => `${CHECKS[k.kind][0].toLowerCase()} треба ${wanted(k)}, зараз ${measured(k)} (кадр ${k.from}${k.to > k.from ? `–${k.to}` : ''})`).join('; ')}`;

function overviewSide(c) {
  const checks = S.clip?.checks ?? [];
  const bad = checks.filter((k) => !k.passed);
  const marks = S.data.marks.filter((m) => m.clip === c.id);
  const where = (m) => [m.part ? PARTS[m.part] ?? m.part : 'Уся поза', m.phase ? `поза «${m.phase}»` : `кадр ${m.frame}`].join(', ');
  const current = shownVersion();
  return [
    h('h2', {}, 'Тести кліпу'), checks.map(checkRow),
    bad.length > 0 && h('button', { type: 'button', cls: 'b w', style: { width: '100%', marginTop: '8px' }, onclick: () => copy(phrase(c.name, bad)) }, 'Скопіювати фразу для агента'),
    h('h2', {}, 'Позначки'),
    marks.map((m) => h('div', { cls: 'card' },
      h('button', { type: 'button', onclick: () => seek(m.frame) }, h('span', { cls: m.answer ? 'good' : 'warn' }, m.answer ? `${where(m)}: виправлено` : where(m)), h('br'), m.text, m.answer && [h('br'), h('span', { cls: 'm' }, m.answer)]),
      h('button', { type: 'button', cls: 'i', 'aria-label': 'Прибрати позначку', onclick: () => ask('remove_mark', { id: m.id }) }, icon('close')))),
    marks.some((m) => !m.answer)
      ? [h('p', { cls: 'm' }, 'Напиши агенту: «Доопрацюй за моїми позначками».'), h('button', { type: 'button', cls: 'b', onclick: () => copy('Доопрацюй за моїми позначками') }, 'Скопіювати')]
      : !marks.length && h('p', { cls: 'm' }, 'Обери «Позначити» і клацни по персонажу або вибери позу на лінійці часу.'),
    h('h2', {}, 'Версії'),
    c.current === null && c.versions.length > 0 && h('button', { type: 'button', cls: `version ${S.version === null ? 'lit' : ''}`, onclick: () => { S.version = null; show(); } }, h('b', {}, 'зараз'), h('span', { cls: 'grow' }, 'Файл змінено, агент ще не дивився')),
    [...c.versions].reverse().map((v) => h('button', { type: 'button', cls: `version ${current === v.number ? 'lit' : ''}`, 'aria-pressed': current === v.number, onclick: () => { S.version = v.number === c.current ? null : v.number; show(); } },
      h('b', {}, `v${v.number}`), h('span', { cls: 'grow' }, about(v)), h('span', { cls: c.accepted === v.number ? 'good' : 'm' }, c.accepted === v.number ? 'прийнято' : v.by === 'person' ? 'ти' : 'агент'))),
    !c.versions.length && h('p', { cls: 'm' }, 'Версії з’являться, коли агент подивиться на кліп.'),
  ];
}

function agentSide(c) {
  if (!c.versions.length) return h('p', { cls: 'm' }, 'Агент ще не дивився на цей кліп. Щойно він подивиться, тут буде кожна його спроба: що змінив, що побачив і що виміряв.');
  const recent = [...c.versions].reverse().slice(0, 12);
  return recent.map((v) => {
    const state = h('span', {});
    const strip = h('button', { type: 'button', cls: 'strip', 'aria-label': `Показати v${v.number}`, onclick: () => { S.version = v.number === c.current ? null : v.number; show(); } });
    const got = h('p', {});
    remember('clip', { id: c.id, version: v.number }).then((clip) => {
      const bad = clip.checks.filter((k) => !k.passed);
      state.textContent = bad.length ? 'не пройшла' : 'пройшла';
      state.className = bad.length ? 'warn' : 'good';
      got.className = bad.length ? 'warn' : '';
      fill(got, h('span', { cls: 'm' }, 'Виміряно: '), bad.length ? bad.map((k) => `${CHECKS[k.kind][0].toLowerCase()} ${measured(k)}, треба ${wanted(k)}`).join('; ') : 'усі тести пройдено');
      const hit = clip.keys.some((k) => k.phase) && clip.fastest ? clip.fastest : Math.round(clip.frames / 2);
      painted(strip, c.id, v.number, [Math.round(hit / 2), hit, clip.frames], 90);
    }, (error) => { state.textContent = 'не читається'; state.className = 'warn'; got.textContent = String(error); });
    return h('section', { cls: 'try' },
      h('div', { style: { display: 'flex', marginBottom: '6px' } }, h('b', { cls: 'grow' }, `v${v.number}, ${v.by === 'person' ? 'твоя' : 'агент'}`, h('span', { cls: 'm', style: { fontWeight: 400 } }, `, ${ago(Date.now() - skew - v.at)}`)), state),
      h('p', {}, about(v)), strip, got);
  });
}

function variantSide(c) {
  const v = c.variants;
  const parts = [h('h2', {}, `${v.items.length} найрізніших варіантів`), h('p', { cls: 'm' }, `Перебрано ${v.tried}, усі тести пройшли ${v.passed}. Числа лише відкидають зламане, найживіший обирай на око.`)];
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
        h('button', { type: 'button', cls: 'b p grow', onclick: async () => { const n = await ask('use_variant', { id: c.id, index: S.picked }); Object.assign(S, { grid: false, version: null, side: 'over' }); toast(`Варіант тепер є версією v${n}.`); await show(); } }, 'Взяти цей'),
        h('button', { type: 'button', cls: 'b', onclick: () => { S.rejecting = !S.rejecting; side(); } }, 'Відхилити')),
      S.rejecting && [h('label', { for: 'why', style: { display: 'block', margin: '10px 0 6px' } }, 'Що не так?'),
        h('div', { cls: 'buttons' }, ['Занадто різко', 'Мляво', 'Неприродна поза'].map((t) => h('button', { type: 'button', cls: 'o', onclick: why(t) }, t))),
        h('form', { cls: 'buttons', onsubmit: (e) => { e.preventDefault(); why($('why').value)(); } }, h('input', { id: 'why', cls: 'f', placeholder: 'Або своїми словами' }), h('button', { cls: 'b w' }, 'Відхилити'))]);
  } else parts.push(h('p', {}, 'Клацни по варіанту, щоб узяти його чи відхилити.'));
  parts.push(h('h2', {}, 'Твій смак'), h('p', { cls: 'm' }, 'Агент читає це перед новою роботою.'),
    S.data.taste.map((t) => h('div', { cls: 'r' }, h('span', { cls: t.liked ? 'good' : 'warn' }, t.liked ? 'так' : 'ні'), h('span', { cls: 'grow' }, t.text), h('button', { type: 'button', cls: 'i', 'aria-label': 'Забути', onclick: () => ask('remove_taste', { taste: t }) }, icon('close')))),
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
    return h('td', {}, h('button', { type: 'button', cls: `num ${check.passed ? 'yes' : 'no'}`, title: `${CHECKS[kind][1]} Треба ${wanted(check)}.`, onclick: async () => { select(c.id); S.side = 'over'; seek(check.from); } }, measured(check)));
  };
  fill($('tests'),
    h('h1', {}, 'Тести всього набору'),
    h('p', { cls: bad.length ? 'warn' : 'good', role: 'status' }, bad.length ? `Пройдено ${passed} з ${all.length}. Треба поправити: ${bad.map((c) => c.name).join(', ')}.` : `Усі ${all.length} пройдено.`),
    h('table', {}, h('thead', {}, h('tr', {}, h('th', {}, 'Кліп'), kinds.map((k) => h('th', { title: CHECKS[k][1] }, CHECKS[k][0])))),
      h('tbody', {}, list.map((c) => {
        const [text, tone] = c.error ? [c.error, 'warn'] : [`${c.checks.filter((k) => k.passed).length} з ${c.checks.length}`, c.passed ? 'good' : 'warn'];
        return h('tr', {}, h('td', {}, h('button', { type: 'button', onclick: () => select(c.id) }, thumb(c), h('span', {}, h('b', {}, c.name), h('br'), h('span', { cls: tone }, text)))), kinds.map((k) => cell(c, k)));
      }))),
    h('p', { cls: 'm' }, 'Набір перевіряється сам після кожної правки. Вимоги лежать у самих кліпах, у розділі [require], тому агент бачить їх до того, як щось змінити.'));
}

function first() {
  const go = (command) => async () => { if (await ask(command)) await refresh(); };
  fill($('first'), h('section', {},
    h('h1', {}, 'Перший рух за три кроки'),
    h('h2', {}, 'Підключи агента'), h('p', {}, 'Aviato працює через твого кодингового агента.'), h('button', { type: 'button', cls: 'b', onclick: dialog }, 'Підключити'),
    h('h2', {}, 'Обери персонажа'), h('p', {}, 'Візьми свою модель GLB, VRM чи FBX зі скелетом або готового лицаря.'),
    h('div', { cls: 'buttons' }, h('button', { type: 'button', cls: 'b p', onclick: addModel }, 'Моя модель'), h('button', { type: 'button', cls: 'b', onclick: go('take_knight') }, 'Взяти лицаря'), h('button', { type: 'button', cls: 'b', onclick: go('choose_folder') }, 'Відкрити папку')),
    h('h2', {}, 'Попроси рух'), h('p', {}, 'Запусти агента в тій самій папці й напиши: «Зроби лицарю удар ногою, влучання на кадрі 8». Тут одразу видно, як він ставить пози.')));
  footer();
}

async function dialog() {
  const program = await ask('program');
  const clients = {
    'Claude Code': ['Виконай у терміналі один раз:', `claude mcp add -s user aviato -- "${program}" mcp`],
    Codex: ['Виконай у терміналі:', `codex mcp add aviato -- "${program}" mcp`],
    Інший: ['Додай у налаштування MCP свого агента:', JSON.stringify({ mcpServers: { aviato: { command: program, args: ['mcp'] } } }, null, 2)],
  };
  const [text, code] = clients[S.client];
  const { agent, at } = S.data?.activity ?? {};
  const close = () => { $('dialog').hidden = true; };
  fill($('dialog'), h('section', { role: 'dialog', 'aria-label': 'Агент', 'aria-modal': true },
    h('h1', { style: { fontSize: '18px' } }, 'Агент'),
    at ? h('div', { cls: 'r' }, h('span', { cls: `dot${working() ? ' live' : ''}` }), h('span', { cls: 'grow' }, agent || 'Агент'), h('span', { cls: 'm' }, `останній крок ${ago(Date.now() - skew - at)}`)) : h('p', { cls: 'm' }, 'Жоден агент тут ще не працював.'),
    h('h2', {}, 'Підключити'),
    h('div', { cls: 'buttons', style: { marginBottom: '10px' } }, Object.keys(clients).map((name) => h('button', { type: 'button', cls: `b ${S.client === name ? 'lit' : ''}`, 'aria-pressed': S.client === name, onclick: () => { S.client = name; dialog(); } }, name))),
    h('p', {}, text), h('pre', {}, code),
    h('div', { cls: 'buttons', style: { justifyContent: 'flex-end', marginTop: '16px' } }, h('button', { type: 'button', cls: 'b', onclick: () => copy(code) }, 'Скопіювати'), h('button', { type: 'button', cls: 'b p', id: 'dialog-close', onclick: close }, 'Готово'))));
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
  if (S.grid) stage.drawCells(S.cells, S.time / S.clip.frames, COLUMNS);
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
  if (S.tab !== 'clip' || !S.data || event.metaKey || event.ctrlKey || event.altKey) return;
  if (/^(TEXTAREA|SELECT)$/.test(event.target.tagName) || (event.target.tagName === 'INPUT' && event.target.id !== 'scrub')) return;
  if (event.key === ' ') { if (event.target.tagName === 'BUTTON') return; play(); }
  else if (event.key === 'ArrowLeft') seek(frame() - 1);
  else if (event.key === 'ArrowRight') seek(frame() + 1);
  else return;
  event.preventDefault();
}

async function begin() {
  stage = new Stage($('stage'), $('over'), () => { dirty = true; });
  let pressed = null;
  $('stage').addEventListener('pointerdown', (e) => { pressed = [e.clientX, e.clientY]; });
  $('stage').addEventListener('click', (e) => {
    const moved = pressed && Math.hypot(e.clientX - pressed[0], e.clientY - pressed[1]) > 4;
    if (S.tool !== 'mark' || moved || !S.clip) return;
    const part = stage.pick(e.offsetX, e.offsetY);
    openNote(part, e.offsetX, e.offsetY);
  });
  $('note').addEventListener('submit', addMark);
  $('note-text').addEventListener('keydown', (e) => { if (e.key === 'Enter' && !e.shiftKey) addMark(e); });
  $('note-cancel').addEventListener('click', closeNote);
  $('scrub').addEventListener('input', (e) => seek(+e.target.value));
  $('open').addEventListener('click', async () => { if (await ask('choose_folder')) await refresh(); });
  $('add').addEventListener('click', addModel);
  $('agent').addEventListener('click', dialog);
  document.addEventListener('keydown', keys);
  new ResizeObserver(() => { poses(); dirty = true; }).observe($('view'));
  setInterval(() => { if (S.data) { header(); bar(); } }, 15_000);
  await listen('changed', () => refresh().catch(() => {}));
  requestAnimationFrame(tick);
  if (await ask('start').catch(() => false)) {
    S.playing = !calm.matches;
    await refresh();
  } else render();
}

begin().catch((error) => { console.error(error); toast(String(error), true); });

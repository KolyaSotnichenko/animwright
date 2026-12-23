// Taking the clips to a game engine: which engine, which clips, which folder.
import { $, fill, h, icon, sign, tool } from './dom.js';
import { count, t } from './language.js';

const { invoke } = window.__TAURI__.core;

/** A new engine needs only its line here and its name in the program. `inside` engines read only their own project. */
const ENGINES = {
  unreal: { name: 'Unreal', about: '5.8', next: ({ file, to }) => t('In Unreal, choose Tools, then Execute Python Script, and open {file}. The clips appear in {to}.', { file, to }) },
  godot: { name: 'Godot', about: '4', inside: true, next: () => t('Open the project in Godot. It imports the character and the clips by itself.') },
  unity: { name: 'Unity', about: t('not tried in the editor yet'), inside: true, next: () => t('Open the project in Unity. It imports the character and the clips by itself.') },
  glb: { name: t('Another engine'), about: 'GLB', next: ({ file }) => t('Everything is in {file}. Import it as any other GLB.', { file }) },
};
const REFUSALS = [
  ['not inside a Godot project', t('This folder is not in a Godot project. Choose the folder with project.godot.')],
  ['not inside a Unity project', t('This folder is not in a Unity project. Choose the project, or a folder in its Assets.')],
  ['nothing to export', t('There is nothing to export. Accept a clip first, or take the others too.')],
];
const explain = (error) => REFUSALS.find(([part]) => String(error).includes(part))?.[1] ?? String(error);

let E = null; // what the person chose for the open character
let data = null;

function choices(root) {
  const start = { engine: 'unreal', folders: {}, travel: true, drafts: false };
  try { return { ...start, ...JSON.parse(localStorage.getItem(`export:${root}`)) }; } catch { return start; }
}

function change(what) {
  const { engine, folders, travel, drafts } = Object.assign(E, { done: null, found: null, error: '' }, what);
  localStorage.setItem(`export:${data.root}`, JSON.stringify({ engine, folders, travel, drafts }));
  screen(data);
}

/** The clips that go along: all accepted ones, and the others if they are wanted. */
const goes = (c) => !c.error && (c.accepted !== null || E.drafts);

async function pick() {
  const folder = await invoke('export_place', { engine: E.engine });
  if (folder) change({ folders: { ...E.folders, [E.engine]: folder } });
}

async function send() {
  const mine = E;
  Object.assign(mine, { busy: true, done: null, found: null, error: '' });
  screen(data);
  try {
    mine.done = await invoke('export_clips', { engine: mine.engine, folder: mine.folders[mine.engine] ?? null, travel: mine.travel, drafts: mine.drafts });
  } catch (error) {
    mine.error = explain(error);
  }
  mine.busy = false;
  if (mine === E) screen(data);
}

/** What the engine made of the last export. Asked again while the screen is open. */
export async function look() {
  const mine = E;
  const folder = mine?.done?.folder;
  if (!folder || mine.found?.[0] || mine.engine === 'glb') return;
  const found = await invoke('export_result', { folder }).catch(() => null);
  if (mine !== E || mine.done?.folder !== folder || !found || String(found) === String(mine.found)) return;
  mine.found = found;
  screen(data);
}

function outcome() {
  const { done, found } = E;
  const flawed = done.clips.filter((c) => c.problems.length);
  return h('div', { cls: 'card', role: 'status' }, h('div', { cls: 'grow' },
    h('p', { cls: 'good' }, t('Exported: {clips}', { clips: count(done.clips.length, 'clip|clips') })),
    flawed.length > 0 && h('p', { cls: 'warn' }, t('These do not pass their tests: {names}.', { names: flawed.map((c) => c.name).join(', ') })),
    h('p', {}, ENGINES[E.engine].next(done)),
    E.engine !== 'glb' && (found
      ? h('details', {}, h('summary', { cls: found[0] ? 'good' : 'warn' }, found[0] ? t('The engine has imported everything') : t('The engine has found problems')), h('pre', {}, found[1]))
      : h('p', { cls: 'm' }, t('Once the engine has imported it, the result appears here.')))));
}

/** Draws the screen for the open character. */
export function screen(now) {
  const other = data?.root !== now.root;
  data = now;
  if (other || !E) E = choices(now.root);
  const engine = ENGINES[E.engine];
  const folder = E.folders[E.engine];
  const all = now.clips.filter(goes);
  const check = (id, on, label, tip, set) => h('div', { cls: 'r' },
    h('input', { type: 'checkbox', id, checked: on, onchange: (e) => set(e.target.checked) }), h('label', { for: id, cls: 'grow' }, label), sign('info', label, 'm', tip));
  fill($('export'), h('div', { cls: 'sheet' },
    h('h1', {}, t('Export')),
    h('div', { cls: 'engines', role: 'group', 'aria-label': t('Engine') }, Object.entries(ENGINES).map(([id, one]) =>
      h('button', { type: 'button', cls: E.engine === id ? 'lit' : '', 'aria-pressed': E.engine === id, disabled: E.busy, onclick: () => change({ engine: id }) }, h('b', {}, one.name), h('small', {}, one.about)))),
    h('div', { cls: 'r' }, h('span', { cls: `grow path ${engine.inside && !folder ? 'warn' : 'm'}`, 'data-tip': folder ?? '' }, folder ?? (engine.inside ? t('Choose the project of your game') : t('Beside the character, in the folder export'))),
      tool('folder', t('Change the folder'), t('Where the files for the engine go'), pick)),
    check('travel', E.travel, t('The character travels by itself'), t('Clips that move forward carry the character in the game. Without this it runs in place, and the game moves it.'), (travel) => change({ travel })),
    check('drafts', E.drafts, t('Also clips that are not accepted'), t('They go as they are now'), (drafts) => change({ drafts })),
    h('h2', {}, count(all.length, 'clip|clips')),
    now.clips.map((c) => h('div', { cls: 'r' }, h('span', { cls: `grow ${goes(c) ? '' : 'm'}` }, c.name),
      c.error ? sign('bad', t('The file cannot be read'), 'warn', c.error) : c.accepted !== null ? [h('span', { cls: 'm num' }, `v${c.accepted}`), sign('ok', t('Accepted'), 'good')] : sign('wait', t('Not accepted yet'), 'm', E.drafts ? t('They go as they are now') : t('It stays here')))),
    E.error && h('p', { cls: 'warn', role: 'alert' }, E.error),
    E.done && outcome(),
    h('div', { cls: 'buttons end' }, h('button', { type: 'button', cls: 'b p', disabled: E.busy || !all.length || (engine.inside && !folder), onclick: send }, icon('export'), E.busy ? t('Exporting…') : t('Export')))));
}

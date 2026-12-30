// Taking the clips to a game engine: which engine, which clips, which folder.
import { $, fill, h, icon, sign, tool } from './dom.js';
import { count, t } from './language.js';
import { failed } from './errors.js';

const { invoke } = window.__TAURI__.core;

/** A new engine needs only its line here and its name in the program. `inside` engines read only their own project,
 * `silent` ones report nothing about sprites. */
const ENGINES = {
  unreal: { name: 'Unreal', about: '5.8', next: ({ file, to }) => t('In Unreal, choose Tools, then Execute Python Script, and open {file}. The clips appear in {to}.', { file, to }) },
  godot: { name: 'Godot', about: '4', inside: true, next: () => t('Open the project in Godot. It imports the character and the clips by itself.'), sprites: ({ file }) => t('Open the project in Godot. All the sprites are in {file}.', { file }), silent: true },
  unity: { name: 'Unity', about: t('not tried in the editor yet'), inside: true, next: () => t('Open the project in Unity. It imports the character and the clips by itself.'), sprites: ({ file }) => t('Open the project in Unity. It makes {file} with all the sprites.', { file }) },
  glb: { name: t('Another engine'), about: 'GLB', plain: 'PNG + JSON', next: ({ file }) => t('Everything is in {file}. Import it as any other GLB.', { file }), sprites: ({ file }) => t('The pictures are in {file}. The JSON beside each one is in the format of TexturePacker.', { file }) },
};
const REFUSALS = [
  ['not inside a Godot project', t('This folder is not in a Godot project. Choose the folder with project.godot.')],
  ['not inside a Unity project', t('This folder is not in a Unity project. Choose the project, or a folder in its Assets.')],
  ['nothing to export', t('There is nothing to export. Accept a clip first, or take the others too.')],
];
const explain = (error) => {
  failed(error);
  return REFUSALS.find(([part]) => String(error).includes(part))?.[1] ?? String(error);
};

let E = null; // what the person chose for the open character
let data = null;

function choices({ root, flat }) {
  const start = { engine: 'unreal', folders: {}, travel: true, drafts: false, sprites: false };
  try {
    Object.assign(start, JSON.parse(localStorage.getItem(`export:${root}`)));
  } catch (error) {
    // What was kept is damaged, so the choices are the usual ones again.
    console.error(error);
  }
  // A character of parts has no model to give.
  return { ...start, sprites: start.sprites || flat };
}

/** Models and sprites go to folders of their own. */
const place = () => (E.sprites ? `${E.engine}-sprites` : E.engine);

function change(what) {
  const { engine, folders, travel, drafts, sprites } = Object.assign(E, { done: null, found: null, error: '', checked: '' }, what);
  localStorage.setItem(`export:${data.root}`, JSON.stringify({ engine, folders, travel, drafts, sprites }));
  screen(data);
}

/** The clips that go along: all accepted ones, and the others if they are wanted. */
const goes = (c) => !c.error && (c.accepted !== null || E.drafts);

async function pick() {
  try {
    const folder = await invoke('export_place', { engine: E.engine, sprites: E.sprites });
    if (folder) change({ folders: { ...E.folders, [place()]: folder } });
  } catch (error) {
    E.error = explain(error);
    screen(data);
  }
}

async function send() {
  const mine = E;
  Object.assign(mine, { busy: true, done: null, found: null, unread: false, error: '' });
  screen(data);
  try {
    mine.done = await invoke('export_clips', { engine: mine.engine, sprites: mine.sprites, folder: mine.folders[place()] ?? null, travel: mine.travel, drafts: mine.drafts });
  } catch (error) {
    mine.error = explain(error);
  }
  mine.busy = false;
  if (mine === E) screen(data);
}

/** Whether the engine will say how the import went. */
const reports = () => E.engine !== 'glb' && !(E.sprites && ENGINES[E.engine].silent);

/** What the engine made of the last export. Asked again while the screen is open. */
export async function look() {
  const mine = E;
  const folder = mine?.done?.folder;
  if (!folder || mine.found?.[0] || mine.unread || !reports()) return;
  const found = await invoke('export_result', { folder }).catch((error) => {
    // Asked every few seconds, so it is told once and not asked again.
    mine.unread = true;
    failed(error, t('The answer of the engine could not be read'));
    return null;
  });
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
    h('p', {}, (E.sprites && ENGINES[E.engine].sprites || ENGINES[E.engine].next)(done)),
    reports() && (found
      ? h('details', {}, h('summary', { cls: found[0] ? 'good' : 'warn' }, found[0] ? t('The engine has imported everything') : t('The engine has found problems')), h('pre', {}, found[1]))
      : h('p', { cls: 'm' }, t('Once the engine has imported it, the result appears here.')))));
}

/** Says at once that a folder chosen before cannot be used, and not only on Export. */
async function verify() {
  const mine = E;
  const [engine, folder] = [mine.engine, mine.folders[place()]];
  if (!folder || mine.checked === `${engine} ${folder}`) return;
  mine.checked = `${engine} ${folder}`;
  const error = await invoke('export_check', { engine, folder }).then(() => '', explain);
  if (mine !== E || mine.checked !== `${engine} ${folder}` || !error) return;
  mine.error = error;
  screen(data);
}

/** Draws the screen for the open character. */
export function screen(now) {
  const other = data?.root !== now.root;
  data = now;
  if (other || !E) E = choices(now);
  const engine = ENGINES[E.engine];
  const folder = E.folders[place()];
  const all = now.clips.filter(goes);
  const check = (id, on, label, tip, set) => h('div', { cls: 'r' },
    h('input', { type: 'checkbox', id, checked: on, onchange: (e) => set(e.target.checked) }), h('label', { for: id, cls: 'grow' }, label), sign('info', label, 'm', tip));
  verify();
  const form = (sprites, picture, label, tip) => tool(picture, label, tip, () => change({ sprites }), { on: E.sprites === sprites, off: E.busy });
  fill($('export'), h('div', { cls: 'sheet' },
    h('div', { cls: 'head' }, h('h1', { cls: 'grow' }, t('Export')), !now.flat && h('div', { cls: 'segments', role: 'group', 'aria-label': t('What to export') },
      form(false, 'cube', t('Model with animations'), t('For a 3D game')),
      form(true, 'sprites', t('Sprites'), t('For a 2D game. Size, directions and look are chosen in Clips, in the view of sprites')))),
    h('div', { cls: 'engines', role: 'group', 'aria-label': t('Engine') }, Object.entries(ENGINES).map(([id, one]) =>
      h('button', { type: 'button', cls: E.engine === id ? 'lit' : '', 'aria-pressed': E.engine === id, disabled: E.busy, onclick: () => change({ engine: id }) }, h('b', {}, one.name), h('small', {}, (E.sprites && one.plain) || one.about)))),
    h('div', { cls: 'r' }, h('span', { cls: `grow path ${engine.inside && !folder ? 'warn' : 'm'}`, 'data-tip': folder ?? '' }, folder ?? (engine.inside ? t('Choose the project of your game') : t('Beside the character, in the folder export'))),
      tool('folder', t('Change the folder'), t('Where the files for the engine go'), pick)),
    !E.sprites && check('travel', E.travel, t('The character travels by itself'), t('Clips that move forward carry the character in the game. Without this it runs in place, and the game moves it.'), (travel) => change({ travel })),
    check('drafts', E.drafts, t('Also clips that are not accepted'), t('They go as they are now'), (drafts) => change({ drafts })),
    h('h2', {}, count(all.length, 'clip|clips')),
    now.clips.map((c) => h('div', { cls: 'r' }, h('span', { cls: `grow ${goes(c) ? '' : 'm'}` }, c.name),
      c.error ? sign('bad', t('The file cannot be read'), 'warn', c.error) : c.accepted !== null ? [h('span', { cls: 'm num' }, `v${c.accepted}`), sign('ok', t('Accepted'), 'good')] : sign('wait', t('Not accepted yet'), 'm', E.drafts ? t('They go as they are now') : t('It stays here')))),
    E.error && h('p', { cls: 'warn', role: 'alert' }, E.error),
    E.done && outcome(),
    h('div', { cls: 'buttons end' }, h('button', { type: 'button', cls: 'b p', disabled: E.busy || !all.length || (engine.inside && !folder), onclick: send }, icon('export'), E.busy ? t('Exporting…') : t('Export')))));
}

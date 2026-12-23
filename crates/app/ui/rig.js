// Giving a skeleton to a model that has none: joints over the model, and how the body bends with them.
import { h, icon, tool } from './dom.js';
import { part } from './words.js';

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const POSES = { squat: 'Присідання', 'arms up': 'Руки вгору', turn: 'Поворот' };
const BONES = { pelvis: 'таз', spine: 'спина', neck: 'шия', head: 'голова', clavicle: 'ключиця', upperarm: 'плече', lowerarm: 'лікоть', hand: 'кисть', thigh: 'стегно', calf: 'коліно', foot: 'стопа', ball: 'носок' };
const STEP = 0.5; // percent of the height that an arrow key moves a joint by
/** The two pictures, and which numbers of a place they show across and up. */
const VIEWS = [['front', 0, 'спереду'], ['side', 1, 'збоку']];

const SVG = 'http://www.w3.org/2000/svg';
function draw(tag, props) {
  const element = document.createElementNS(SVG, tag);
  for (const [name, value] of Object.entries(props)) element.setAttribute(name, value);
  return element;
}

/** `changed` draws the screen again, and `finish` takes the path of the model with bones. */
export class Rig {
  constructor(changed, finish) {
    Object.assign(this, { changed, finish, view: null, poses: null, pose: 0, busy: '', error: '', done: 0, chosen: null });
  }

  async work(words, job) {
    Object.assign(this, { busy: words, error: '' });
    this.changed();
    try {
      await job();
    } catch (error) {
      this.error = String(error);
    }
    this.busy = '';
    this.changed();
  }

  open(model) {
    return this.work('Шукаю суглоби…', async () => { this.view = await invoke('rig_open', { model }); });
  }

  turn() {
    return this.work('Повертаю модель…', async () => { this.view = await invoke('rig_turn'); });
  }

  async bind() {
    this.done = 0;
    const stop = await listen('rigging', ({ payload }) => {
      this.done = payload;
      const bar = document.getElementById('binding');
      if (bar) bar.value = payload;
    });
    await this.work('Прив’язую тіло…', async () => { Object.assign(this, { poses: await invoke('rig_bind'), pose: 0 }); });
    stop();
  }

  save() {
    return this.work('Записую модель…', async () => { await this.finish(await invoke('rig_save')); });
  }

  /** Left, forward and up. Numbers that are null stay as they are. */
  async move(name, left, forward, up) {
    try {
      this.view.joints = await invoke('rig_move', { name, left, forward, up });
      this.error = '';
    } catch (error) {
      this.error = String(error);
    }
    this.changed();
  }

  // ---- The pictures ----

  main() {
    if (this.poses) {
      const pose = this.poses[this.pose];
      return h('div', { cls: 'figures' }, pose.pictures.map((src) => h('img', { src, alt: POSES[pose.name] ?? pose.name })));
    }
    if (!this.view) return h('p', { cls: 'm' }, this.busy);
    this.dots = [];
    return h('div', { cls: 'figures' }, VIEWS.map(([side, across, label]) => this.figure(side, across, label)));
  }

  figure(side, across, label) {
    const { center, size, joints } = this.view;
    const x = (at) => 50 + ((at[across] - center[across]) / size) * 100;
    const y = (at) => 50 - ((at[2] - center[2]) / size) * 100;
    const svg = draw('svg', { viewBox: '0 0 100 100' });
    const places = Object.fromEntries(joints.list.map((j) => [j.name, j]));
    const lines = joints.list.filter((j) => places[j.parent]).map((j) => {
      const line = draw('line', { class: 'bone' });
      svg.append(line);
      return [line, j];
    });
    const place = () => {
      for (const [line, j] of lines) {
        const from = places[j.parent].at;
        for (const [name, value] of [['x1', x(from)], ['y1', y(from)], ['x2', x(j.at)], ['y2', y(j.at)]]) line.setAttribute(name, value);
      }
      for (const [dot, j] of dots) { dot.setAttribute('cx', x(j.at)); dot.setAttribute('cy', y(j.at)); }
    };
    const dots = joints.list.map((j) => {
      const dot = draw('circle', {
        r: 1.1, tabindex: 0, role: 'button', 'aria-label': part(j.name), 'data-tip': j.doubts.length ? 'Перевір це місце. Тягни або рухай стрілками' : 'Тягни або рухай стрілками',
        class: `${j.doubts.length ? 'doubt' : ''} ${this.chosen === j.name ? 'chosen' : ''}`,
      });
      const send = () => this.move(j.name, across === 0 ? j.at[0] : null, across === 1 ? j.at[1] : null, j.at[2]);
      dot.addEventListener('pointerdown', (e) => {
        e.preventDefault();
        dot.setPointerCapture(e.pointerId);
        this.chosen = j.name;
        const box = svg.getBoundingClientRect();
        const start = [e.clientX, e.clientY, j.at[across], j.at[2]];
        let moved = false;
        dot.onpointermove = (now) => {
          moved = true;
          j.at[across] = start[2] + ((now.clientX - start[0]) / box.width) * size;
          j.at[2] = start[3] - ((now.clientY - start[1]) / box.height) * size;
          this.dots.forEach((again) => again());
        };
        dot.onpointerup = () => {
          dot.onpointermove = dot.onpointerup = null;
          if (moved) send(); else this.changed();
        };
      });
      dot.addEventListener('keydown', (e) => {
        const way = { ArrowLeft: [-STEP, 0], ArrowRight: [STEP, 0], ArrowUp: [0, STEP], ArrowDown: [0, -STEP] }[e.key];
        if (!way) return;
        e.preventDefault();
        e.stopPropagation();
        j.at[across] += way[0];
        j.at[2] += way[1];
        this.dots.forEach((again) => again());
        clearTimeout(this.later);
        this.later = setTimeout(send, 500);
      });
      svg.append(dot);
      return [dot, j];
    });
    place();
    this.dots.push(place);
    return h('div', { cls: 'figure' }, h('img', { src: this.view[side], alt: `Модель ${label}`, draggable: false }), svg);
  }

  // ---- The panel ----

  side(cancel) {
    const button = (label, go, main) => h('button', { type: 'button', cls: `b ${main ? 'p' : ''}`, disabled: !!this.busy, onclick: go }, label);
    const wait = this.busy && [h('p', { role: 'status' }, this.busy), this.done > 0 || this.busy.startsWith('Прив') ? h('progress', { id: 'binding', max: 1, value: this.done }) : null];
    const error = this.error && h('p', { cls: 'warn', role: 'alert' }, this.error);
    if (this.poses) {
      return [
        h('h2', {}, 'Так тіло гнеться'),
        this.poses.map((pose, i) => h('button', { type: 'button', cls: `version ${this.pose === i ? 'lit' : ''}`, 'aria-pressed': this.pose === i, onclick: () => { this.pose = i; this.changed(); } },
          h('span', { cls: 'grow' }, POSES[pose.name] ?? pose.name, pose.torn.length > 0 && [h('br'), h('span', { cls: 'warn' }, `Розтягується: ${bones(pose.torn)}`)]),
          h('span', { cls: pose.torn.length ? 'warn' : 'good' }, icon(pose.torn.length ? 'bad' : 'ok')))),
        error, wait,
        h('div', { cls: 'buttons end' }, button('До суглобів', () => { this.poses = null; this.changed(); }), button('Далі', () => this.save(), true)),
      ];
    }
    const doubts = this.view?.joints.list.filter((j) => j.doubts.length) ?? [];
    return [
      this.view && [
        h('div', { cls: 'head' }, h('h2', {}, 'У моделі немає скелета'), tool('rerun', 'Повернути модель', 'Обличчя має бути на лівій картинці. Суглоби знайдуться заново', () => this.turn())),
        h('p', {}, 'Суглоби вже розставлено. Якщо якийсь не на місці, перетягни його.'),
        this.view.joints.backwards && h('p', { cls: 'warn' }, 'Схоже, модель стоїть спиною. Поверни її.'),
        doubts.length > 0 && h('h2', { cls: 'warn' }, 'Перевір ці місця'),
        doubts.map((j) => h('button', { type: 'button', cls: `version ${this.chosen === j.name ? 'lit' : ''}`, onclick: () => { this.chosen = j.name; this.changed(); } }, part(j.name))),
      ],
      error, wait,
      h('div', { cls: 'buttons end' }, button('Скасувати', cancel), this.view && button('Прив’язати тіло', () => this.bind(), true)),
    ];
  }
}

/** Names of the bones in a finished model, for people. */
function bones(names) {
  const said = names.map((name) => {
    const [root] = name.split('_');
    const side = name.endsWith('_l') ? ' ліворуч' : name.endsWith('_r') ? ' праворуч' : '';
    return `${BONES[root] ?? name}${side}`;
  });
  return [...new Set(said)].join(', ');
}

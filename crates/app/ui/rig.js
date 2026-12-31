// Giving a skeleton to a model that has none: joints over the model, and how the body bends with them.
import { h, icon, tool, working } from './dom.js';
import { failed } from './errors.js';
import { JOINTS, named, part } from './words.js';
import { t } from './language.js';

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const POSES = { squat: t('Squat'), 'arms up': t('Arms up'), turn: t('Turn'), fists: t('Fists') };
const BONES = { pelvis: t('pelvis'), spine: t('spine'), neck: t('neck'), head: t('head'), clavicle: t('collarbone'), upperarm: t('shoulder'), lowerarm: t('elbow'), hand: t('hand'), thigh: t('thigh'), calf: t('knee'), foot: t('foot'), ball: t('toes'), thumb: t('thumb'), index: t('index finger'), middle: t('middle finger'), ring: t('ring finger'), pinky: t('little finger'), fingers: t('fingers') };
const STEP = 0.5; // percent of the height that an arrow key moves a joint by
/** The two pictures, and which numbers of a place they show across and up. */
const VIEWS = [['front', 0, t('from the front')], ['side', 1, t('from the side')]];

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
      failed(error);
      this.error = String(error);
    }
    this.busy = '';
    this.changed();
  }

  open(model) {
    return this.work(t('Looking for joints…'), async () => { this.view = await invoke('rig_open', { model }); });
  }

  turn() {
    return this.work(t('Turning the model…'), async () => { this.view = await invoke('rig_turn'); });
  }

  async bind() {
    this.done = 0;
    this.binding = true;
    const stop = await listen('rigging', ({ payload }) => {
      this.done = payload;
      const bar = document.getElementById('binding');
      if (bar) bar.value = payload;
    });
    await this.work(t('Attaching the body…'), async () => {
      const { poses, whole } = await invoke('rig_bind');
      Object.assign(this, { poses, whole, pose: 0 });
    });
    this.binding = false;
    stop();
  }

  save() {
    return this.work(t('Saving the model…'), async () => { await this.finish(await invoke('rig_save')); });
  }

  /** Left, forward and up. Numbers that are null stay as they are. */
  async move(name, left, forward, up) {
    try {
      this.view.joints = await invoke('rig_move', { name, left, forward, up });
      this.error = '';
    } catch (error) {
      failed(error);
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
    if (!this.view) return this.busy ? working(this.busy) : null;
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
        r: 1.1, tabindex: 0, role: 'button', 'aria-label': JOINTS[j.name] ?? part(j.name), 'data-tip': j.doubts.length ? t('Check this place. Drag it or use the arrow keys') : t('Drag it or use the arrow keys'),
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
    return h('div', { cls: 'figure' }, h('img', { src: this.view[side], alt: t('Model {side}', { side: label }), draggable: false }), svg);
  }

  // ---- The panel ----

  side(cancel) {
    const button = (label, go, main) => h('button', { type: 'button', cls: `b ${main ? 'p' : ''}`, disabled: !!this.busy, onclick: go }, label);
    const wait = this.busy && [h('p', { role: 'status' }, this.busy), this.done > 0 || this.binding ? h('progress', { id: 'binding', max: 1, value: this.done }) : null];
    const error = this.error && h('p', { cls: 'warn', role: 'alert' }, this.error);
    if (this.poses) {
      return [
        h('h2', {}, t('How the body bends')),
        this.poses.map((pose, i) => {
          const still = pose.open.map((hand) => t('{hand} hardly closes, its knuckles may be too far out', { hand: hand === 'hand_l' ? t('Left hand') : t('Right hand') }));
          const found = [pose.torn.length > 0 && t('Stretches: {bones}', { bones: bones(pose.torn) }), ...still, ...pose.fingers.map(faulty), ...pose.damage.map(harmed)].filter(Boolean);
          return h('button', { type: 'button', cls: `version ${this.pose === i ? 'lit' : ''}`, 'aria-pressed': this.pose === i, onclick: () => { this.pose = i; this.changed(); } },
            h('span', { cls: 'grow' }, POSES[pose.name] ?? pose.name, found.map((line) => [h('br'), h('span', { cls: 'warn' }, line)])),
            h('span', { cls: found.length ? 'warn' : 'good' }, icon(found.length ? 'bad' : 'ok')));
        }),
        this.whole.map((hand) => h('p', { cls: 'm' }, asWhole(hand))),
        error, wait,
        h('div', { cls: 'buttons end' }, button(t('Back to joints'), () => { this.poses = null; this.changed(); }), button(t('Next'), () => this.save(), true)),
      ];
    }
    const doubts = this.view?.joints.list.filter((j) => j.doubts.length) ?? [];
    return [
      this.view && [
        h('div', { cls: 'head' }, h('h2', {}, t('The model has no skeleton')), tool('rerun', t('Turn the model'), t('The face should be in the left picture. The joints are found again'), () => this.turn())),
        h('p', {}, t('The joints are in place already. If one is off, drag it.')),
        this.view.joints.backwards && h('p', { cls: 'warn' }, t('The model seems to stand with its back to you. Turn it.')),
        doubts.length > 0 && h('h2', { cls: 'warn' }, t('Check these places')),
        doubts.map((j) => h('button', { type: 'button', cls: `version ${this.chosen === j.name ? 'lit' : ''}`, onclick: () => { this.chosen = j.name; this.changed(); } }, JOINTS[j.name] ?? part(j.name))),
      ],
      error, wait,
      h('div', { cls: 'buttons end' }, button(t('Cancel'), cancel), this.view && button(t('Attach the body'), () => this.bind(), true)),
    ];
  }
}

/** What goes wrong with a separate piece of the model, such as a shirt or a belt. */
function harmed({ harm, piece, at, other }) {
  const said = (name, bone) => `${name || t('A piece')} (${bones([bone])})`;
  const values = { piece: said(piece, at), other: other && said(other.piece, other.at) };
  if (harm === 'through') return t('The body comes through: {piece}', values);
  if (harm === 'lifted') return t('Stands off the body: {piece}', values);
  if (harm === 'apart' && other.piece === piece && other.at === at) return t('Came apart in itself: {piece}', values);
  if (harm === 'apart') return t('Came apart: {piece} and {other}', values);
  return t('Crushed: {piece}', values);
}

/** What is wrong with one finger in a fist, from `thumb_l hardly moves` or `thumb_l goes into the palm`. */
function faulty(line) {
  const [name, ...what] = line.split(' ');
  const values = { finger: bones([name]) };
  return what.join(' ') === 'hardly moves' ? t('Hardly moves: {finger}', values) : t('Goes into the palm: {finger}', values);
}

/** Why a hand got no fingers. */
function asWhole({ side, why }) {
  const hand = { hand: side === 'l' ? t('Left hand') : t('Right hand') };
  if (why === 'no hand') return t('{hand}: no surface of a hand found at its wrist, it moves as a whole; check the wrist joint', hand);
  if (why === 'as said') return t('{hand}: it moves as a whole, as [fingers] says', hand);
  if (why === 'torn') return t('{hand}: the fingers found on it tore the skin, it moves as a whole; write them in [fingers] if it has some', hand);
  return t('{hand}: no separate fingers found, it moves as a whole; mark them in [fingers] if it has some', hand);
}

/** Names of the bones in a finished model, for people. */
function bones(names) {
  const said = names.map((name) => {
    // Hair and cloth have chains of bones, such as sleeve_l_2_1.
    const stem = name.replace(/(_\d+)+$/, '');
    const [root] = stem.split('_');
    if (!BONES[root]) return named(stem);
    const side = name.endsWith('_l') ? 'left {bone}' : name.endsWith('_r') ? 'right {bone}' : '{bone}';
    return t(side, { bone: BONES[root] });
  });
  return [...new Set(said)].join(', ');
}

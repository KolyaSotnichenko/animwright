// The moving parts of an object: which pieces of the model move, how, and with what.
import { h, icon, sign, tool } from './dom.js';
import { t } from './language.js';

/** `[left, forward, up]`, and the icon of each way. */
const AXES = [
  [[1, 0, 0], 'sideways', t('From side to side')],
  [[0, 1, 0], 'forward', t('Back and forward')],
  [[0, 0, 1], 'upright', t('Up and down')],
];
const PIVOTS = [
  ['own', t('its own origin'), null],
  ['middle', t('the middle'), [0.5, 0.5, 0.5]],
  ['left', t('the left edge'), [1, 0.5, 0.5]],
  ['right', t('the right edge'), [0, 0.5, 0.5]],
  ['front', t('the front edge'), [0.5, 1, 0.5]],
  ['back', t('the back edge'), [0.5, 0, 0.5]],
  ['top', t('the top edge'), [0.5, 0.5, 1]],
  ['bottom', t('the bottom edge'), [0.5, 0.5, 0]],
];
const DRIVE = 'body.forward';

const nodesOf = (part) => (part.bones?.length ? part.bones : [part.name]);
const holds = (part, node) => nodesOf(part).some((b) => b === node || (b.endsWith('*') && node.startsWith(b.slice(0, -1))));
/** Links of a track are called Link_1, Link_2 and so on. */
const links = (pieces, piece) => {
  const start = piece.node.replace(/(#?\d+)$/, '');
  return start && start !== piece.node && !piece.node.includes('#') && pieces.filter((p) => p.node.startsWith(start)).length > 2 ? `${start}*` : null;
};
/** The part that a node of the model belongs to. */
export const partAt = (character, node) => (character.part ?? []).find((p) => holds(p, node));
const owner = (character, piece) => partAt(character, piece.node);
const round = (n) => Number(n.toFixed(3));

function how(part) {
  if (!part) return 'still';
  if (part.kind === 'track') return 'track';
  if (part.aim) return 'aim';
  if (part.turn?.axis) return part.turn.follows === DRIVE ? 'wheel' : 'hinge';
  if (part.slide?.axis) return 'slider';
  return part.turn || part.slide || part.size ? 'own' : 'free';
}

const WAYS = {
  still: ['stop', t('Does not move by itself'), t('It goes with what carries it')],
  hinge: ['hinge', t('Turns'), t('A door, lid, lever or turret')],
  slider: ['slider', t('Slides'), t('A piston, drawer or gun barrel')],
  wheel: ['wheel', t('Rolls'), t('A wheel that turns by itself when the object drives')],
  aim: ['hit', t('Points at another part'), t('A rod, spring or rope between two parts')],
  track: ['track', t('Track'), t('Links that run around in a ring, as on a tank')],
  free: ['free', t('Moves freely'), t('Slides and turns in every direction')],
  own: ['mark', t('Set up in the file'), ''],
};

/** Takes everything away that speaks of a part that is no more, or gives it the new name. */
function rename(character, old, name) {
  const channel = (path) => {
    const [first, ...rest] = path.split('.');
    const end = ['', '_turn', '_slide', '_size'].find((e) => first === old + e);
    return end === undefined ? path : name && [name + end, ...rest].join('.');
  };
  for (const part of character.part) {
    if (part.parent === old) part.parent = name;
    if (part.aim === old) part.aim = name;
    if (part.through) part.through = part.through.map((n) => (n === old ? name : n)).filter(Boolean);
    for (const drive of [part.slide, part.turn, part.size]) {
      if (!drive?.follows) continue;
      drive.follows = channel(drive.follows);
      if (!drive.follows) { drive.follows = null; drive.ratio = null; }
    }
  }
}

/** Sets how a piece moves. What was known about it before and still makes sense is kept. */
function set(character, pieces, piece, way) {
  character.part ??= [];
  let part = owner(character, piece);
  if (way === 'still') {
    character.part = character.part.filter((p) => p !== part);
    if (part) rename(character, part.name, null);
    return;
  }
  if (!part) {
    const taken = (name) => name === 'body' || name === 'weapon' || character.part.some((p) => p.name === name);
    let name = piece.name;
    for (let i = 2; taken(name); i += 1) name = `${piece.name}_${i}`;
    part = { name, bones: [piece.node] };
    character.part.push(part);
  }
  const size = piece.high.map((n, i) => Math.abs(n - piece.low[i]));
  if (part.kind === 'track' && way !== 'track') part.bones = [piece.node];
  Object.assign(part, { kind: 'rigid', slide: null, turn: null, size: null, aim: null, path: null, closed: null });
  if (way === 'hinge') part.turn = { axis: [0, 0, 1], limits: [0, 90] };
  if (way === 'slider') part.slide = { axis: [0, 1, 0], limits: [0, round(size[1] / 2) || 0.1] };
  if (way === 'wheel') {
    // One radius of way is one radian, about 57.3 degrees.
    part.turn = { axis: [1, 0, 0], follows: DRIVE, ratio: round(57.29578 / (Math.max(size[1], size[2]) / 2 || 1)) };
  }
  if (way === 'aim') part.aim = character.part.find((p) => p !== part && p.kind !== 'track')?.name ?? 'body';
  if (way === 'track') {
    const all = links(pieces, piece);
    character.part = character.part.filter((p) => p === part || !nodesOf(p).some((n) => n.startsWith(all.slice(0, -1))));
    Object.assign(part, { kind: 'track', bones: [all], pivot: null, slide: { follows: DRIVE, ratio: -1 } });
  }
}

/** The list of pieces and, under the chosen one, how it moves. `at` is the node of the chosen piece. */
export function movement({ found, character, at, choose, change }) {
  // Only an answer about an object lists its pieces.
  const { pieces } = found;
  if (!pieces) return [];
  const depth = (p) => (p.parent === null ? 0 : 1 + depth(pieces[p.parent]));
  const parts = character.part ?? [];
  if (!pieces.length) return [h('h2', {}, t('Moving parts')), h('p', { cls: 'm' }, t('The model is one solid piece, so it can move only as a whole.'))];
  // Each piece stands under what carries it.
  const under = (parent) => pieces.flatMap((p, i) => (p.parent === parent ? [p, ...under(i)] : []));
  // The other links of a track are the track itself.
  const seen = new Set();
  const rows = under(null).filter((p) => {
    const part = owner(character, p);
    if (part?.kind !== 'track') return true;
    return !seen.has(part) && seen.add(part);
  });
  return [
    h('h2', {}, t('Moving parts')),
    !parts.length && h('p', { cls: 'm' }, t('Choose a piece and say how it moves. Until then the agent may move every piece freely.')),
    rows.map((piece) => {
      const part = owner(character, piece);
      const way = how(part);
      const lit = at === piece.node;
      const joined = part && way !== 'track' && nodesOf(part)[0] !== piece.node;
      const [picture, label] = WAYS[way];
      return [
        h('button', { type: 'button', cls: `version piece ${lit ? 'lit' : ''}`, 'aria-expanded': lit, 'aria-label': `${part?.name ?? piece.node}, ${joined ? t('Moves together with {name}', { name: part.name }) : label}`, style: { paddingLeft: `${10 + 12 * Math.min(6, depth(piece))}px` }, onclick: () => choose(lit ? null : piece.node) },
          h('span', { cls: `grow ${part ? '' : 'm'}` }, joined ? piece.node : part?.name ?? (piece.node.startsWith('#') ? t('Piece {n}', { n: piece.node.slice(1) }) : piece.node)),
          joined ? h('span', { cls: 'm' }, part.name) : part ? icon(picture) : null),
        lit && h('div', { cls: 'motion' }, editor({ found, character, piece, part, way, joined, change })),
      ];
    }),
  ];
}

function editor({ found, character, piece, part, way, joined, change }) {
  const { pieces } = found;
  const parts = character.part ?? [];
  // Changes work on the character that is being edited, where this part is found again.
  const mine = (edit) => change((c) => edit(owner(c, piece), c));
  const row = (id, label, field, tip) => h('div', { cls: 'r' }, h('label', { for: id, cls: 'grow' }, label), field, tip && sign('info', label, 'm', tip));
  const pick = (id, value, options, go) => h('select', { id, cls: 'f', onchange: (e) => go(e.target.value) }, options.map(([v, label]) => h('option', { value: v, selected: v === value }, label)));
  const number = (id, value, go, label) => h('input', { id, cls: 'f num', 'aria-label': label, inputmode: 'decimal', value: String(value), onchange: (e) => {
    const n = Number(e.target.value.replace(',', '.').replace('\u2212', '-'));
    if (e.target.value.trim() !== '' && Number.isFinite(n)) go(n); else e.target.value = String(value);
  } });
  const others = parts.filter((p) => p !== part);
  const names = others.map((p) => [p.name, p.name]);

  if (joined) return [row('motion-with', t('Together with'), pick('motion-with', part.name, [['', t('nothing')], ...parts.map((p) => [p.name, p.name])], (name) => change((c) => join(c, piece, name))))];

  const ways = Object.entries(WAYS).filter(([id]) => (id === 'track' ? way === id || links(pieces, piece) : id === 'own' ? way === id : true));
  const drive = part?.turn?.axis ? part.turn : part?.slide?.axis || part?.kind === 'track' ? part.slide : null;
  const key = drive && (drive === part.turn ? 'turn' : 'slide');
  const axis = drive?.axis?.map(Math.abs);
  const strongest = axis && axis.indexOf(Math.max(...axis));
  const tilted = axis && axis.filter((n) => n > 1e-6).length > 1;
  const [low, high] = drive?.limits ?? [null, null];
  const limit = (i, n) => mine((p) => {
    const both = [...(p[key].limits ?? [0, 0])];
    both[i] = n;
    p[key].limits = both.sort((a, b) => a - b);
  });
  const own = part && [`${part.name}_turn`, `${part.name}_slide`, `${part.name}_size`, part.name];
  const channels = (found.channels ?? []).filter((c) => !own?.includes(c.split('.')[0]));
  const place = (share) => piece.low.map((n, i) => round(n + (piece.high[i] - n) * share[i]));
  const same = (a, b) => a.every((n, i) => Math.abs(n - b[i]) < 0.002);
  const pivot = !part?.pivot ? 'own' : PIVOTS.find(([, , share]) => share && same(place(share), part.pivot))?.[0] ?? 'file';

  return [
    h('div', { cls: 'ways', role: 'group', 'aria-label': t('How it moves') }, ways.map(([id, [picture, label, does]]) =>
      h('button', { type: 'button', cls: `i ${way === id ? 'lit' : ''}`, 'aria-label': label, 'data-tip': does, 'aria-pressed': way === id, disabled: id === 'own', onclick: () => way !== id && change((c) => set(c, pieces, piece, id)) }, icon(picture)))),
    h('p', { cls: 'm' }, WAYS[way][1]),
    way === 'still' && parts.length > 0 && row('motion-with', t('Together with'), pick('motion-with', '', [['', t('what carries it')], ...names], (name) => change((c) => join(c, piece, name)))),
    part && row('motion-name', t('Name'), h('input', { id: 'motion-name', cls: 'f', value: part.name, onchange: (e) => {
      const name = e.target.value.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, '_').replace(/^_+|_+$/g, '');
      if (!name || name === 'body' || name === 'weapon' || others.some((p) => p.name === name)) { e.target.value = part.name; return; }
      if (name !== part.name) mine((p, c) => { const old = p.name; p.bones = nodesOf(p); p.name = name; rename(c, old, name); });
      else e.target.value = name;
    } }), t('Clips and the agent call the part so')),
    drive?.axis && h('div', { cls: 'r', role: 'group', 'aria-label': t('Direction') }, h('span', { cls: 'grow' }, key === 'turn' ? t('Turns about') : t('Slides')),
      AXES.map(([to, picture, label], i) => h('button', { type: 'button', cls: `i ${strongest === i && !tilted ? 'lit' : ''}`, 'aria-label': label, 'data-tip': key === 'turn' ? t('The axle of the turn') : '', 'aria-pressed': strongest === i && !tilted, onclick: () => mine((p) => { p[key].axis = to; }) }, icon(picture)))),
    drive && !drive.follows && drive.axis && h('div', { cls: 'r' }, h('span', { cls: 'grow' }, key === 'turn' ? t('Limits, degrees') : t('Limits, metres')),
      drive.limits && tool('swap', t('The other way'), t('Turns or slides to the opposite side'), () => mine((p) => { p[key].limits = [-p[key].limits[1] || 0, -p[key].limits[0] || 0]; })),
      number('motion-low', low ?? '', (n) => limit(0, n), t('From')), number('motion-high', high ?? '', (n) => limit(1, n), t('To'))),
    way !== 'aim' && drive && row('motion-follows', t('Moved by'), pick('motion-follows', drive.follows ?? '', [['', t('the agent')], ...channels.map((c) => [c, c])], (to) => mine((p) => {
      Object.assign(p[key], to ? { follows: to, ratio: p[key].ratio ?? 1, limits: null } : { follows: null, ratio: null });
    })), t('A part can follow another one, as gears do')),
    drive?.follows && row('motion-ratio', t('Times'), number('motion-ratio', drive.ratio ?? 1, (n) => mine((p) => { p[key].ratio = n; })), t('How much it moves when the other one moves by 1')),
    part?.aim && row('motion-aim', t('Points at'), pick('motion-aim', part.aim, [['body', t('the body')], ...names], (to) => mine((p) => { p.aim = to; }))),
    part && (part.turn || part.aim || way === 'free') && row('motion-pivot', t('Pivot'), pick('motion-pivot', pivot, [...(pivot === 'file' ? [['file', part.pivot.join(', ')]] : []), ...PIVOTS.map(([id, label]) => [id, label])], (id) => mine((p) => {
      const share = PIVOTS.find(([one]) => one === id)?.[2];
      if (id !== 'file') p.pivot = share ? place(share) : null;
    })), t('The place that it turns about')),
    part && row('motion-parent', t('Carried by'), pick('motion-parent', part.parent ?? '', [['', t('as in the model')], ['body', t('the body')], ...names], (to) => mine((p) => { p.parent = to || null; }))),
    part && names.length > 0 && h('details', { id: 'motion-through', open: document.getElementById('motion-through')?.open }, h('summary', {}, t('May pass through')), names.map(([name], i) => h('div', { cls: 'r' },
      h('input', { type: 'checkbox', id: `through-${i}`, checked: part.through?.includes(name), onchange: (e) => mine((p) => {
        const all = (p.through ?? []).filter((n) => n !== name);
        if (e.target.checked) all.push(name);
        p.through = all.length ? all : null;
      }) }), h('label', { for: `through-${i}`, cls: 'grow' }, name)))),
  ];
}

/** Puts a piece into a part that moves already, or takes it out. */
function join(character, piece, name) {
  const from = owner(character, piece);
  if (from) from.bones = nodesOf(from).filter((n) => n !== piece.node);
  const to = character.part.find((p) => p.name === name);
  if (to) to.bones = [...nodesOf(to), piece.node];
}

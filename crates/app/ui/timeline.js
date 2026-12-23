// The lower panel: poses, keys of each limb, ground contacts and the current frame.
import { $, fill, h } from './dom.js';
import { t } from './language.js';

const LEFT = 24;
const RIGHT = 36;
const ROW = 27;
const TOP = 100;
/** Side of a pose's picture. The name stands under it, so that it has the whole width of the card. */
const PICTURE = 38;
/** Rows of parts that have no row of their own. */
const LIMB = { hand_r: 'arm_r', lower_arm_r: 'arm_r', hand_l: 'arm_l', lower_arm_l: 'arm_l', toes_r: 'foot_r', lower_leg_r: 'foot_r', toes_l: 'foot_l', lower_leg_l: 'foot_l' };

/** How tall the panel is inside. */
export const tall = (rows) => TOP + rows * ROW;

export function place(frame, last, width) {
  return LEFT + (frame / Math.max(1, last)) * (width - LEFT - RIGHT);
}

/** Cards of the named poses. Each one starts at its key and is as wide as the next key allows. */
export function drawPoses({ clip, pictures, marked, now, go }) {
  const width = $('track').clientWidth;
  const last = clip.frames;
  fill($('poses'), clip.keys.map((key, i) => {
    const start = place(key.frame, last, width);
    const next = clip.keys[i + 1];
    // The card of the last frame has no room to its right, so it ends there.
    const left = (k) => (k.frame > last * 0.95 ? place(k.frame, last, width) - 120 : place(k.frame, last, width));
    const end = left(key) < start;
    const room = (next ? Math.max(left(next), start + 17) : width) - start - 3;
    const wide = end ? 120 : Math.max(14, Math.min(150, room));
    const own = key.phase ?? key.pose;
    const name = own ?? t('in-between');
    const state = marked.has(key.frame) ? ' marked' : now === key.frame ? ' now' : '';
    return h('button', {
      type: 'button', cls: state.trim(), 'aria-label': name, 'data-tip': t('Frame {n}', { n: key.frame }), onclick: () => go(key.frame),
      style: {
        left: `${end ? start - wide : start}px`, width: `${wide}px`,
      },
    }, h('span', {
      cls: 'picture',
      style: { backgroundImage: pictures ? `url(${pictures})` : '', backgroundSize: `${clip.keys.length * PICTURE}px ${PICTURE}px`, backgroundPosition: `${-i * PICTURE}px 0` },
    }), wide >= (own ? 40 : 76) && h('b', {}, name));
  }));
}

export function drawLines({ clip, time, marks }) {
  const canvas = $('lines');
  const ratio = Math.min(window.devicePixelRatio || 1, 2);
  const { clientWidth: w, clientHeight: tall } = canvas;
  if (canvas.width !== Math.round(w * ratio) || canvas.height !== Math.round(tall * ratio)) {
    canvas.width = Math.round(w * ratio);
    canvas.height = Math.round(tall * ratio);
  }
  const g = canvas.getContext('2d');
  g.setTransform(ratio, 0, 0, ratio, 0, 0);
  g.clearRect(0, 0, w, tall);
  const last = clip.frames;
  const x = (frame) => place(frame, last, w);
  g.font = '12px Inter, sans-serif';
  g.textAlign = 'center';
  g.fillStyle = '#96969c';
  const step = [1, 2, 5, 10, 20, 50, 100].find((s) => x(s) - x(0) >= 26) ?? 200;
  for (let i = 0; i <= last; i += step) g.fillText(i, x(i), 23);
  g.fillStyle = '#242427';
  g.fillRect(0, 37, w, 1);
  g.fillStyle = '#0c0c0d';
  g.fillRect(0, 38, w, 61);
  clip.rows.forEach((row, i) => {
    const y = TOP + i * ROW;
    g.fillStyle = i % 2 ? '#111113' : '#0e0e10';
    g.fillRect(0, y, w, ROW - 1);
    const middle = y + 13;
    const contact = clip.contacts[row.name];
    if (contact) {
      g.fillStyle = '#5c5c62';
      for (let a = 0; a <= last; a++) {
        if (!contact[a]) continue;
        let b = a;
        while (contact[b + 1]) b++;
        g.fillRect(x(a) - 2, middle - 5, x(b) - x(a) + 4, 10);
        a = b;
      }
    } else {
      g.fillStyle = '#3a3a3f';
      g.fillRect(x(0), middle - 1, x(last) - x(0), 2);
    }
    for (const frame of row.keys) {
      const hot = Math.abs(clip.fastest - frame) <= 1 && row.name === (LIMB[clip.striker] ?? clip.striker.replace(/_\d+$/, ''));
      g.save();
      g.translate(x(frame), middle);
      g.rotate(Math.PI / 4);
      g.fillStyle = hot ? '#ff6a3d' : '#f2f2f3';
      g.fillRect(-4.5, -4.5, 9, 9);
      g.restore();
    }
  });
  for (const frame of marks) {
    g.fillStyle = '#ff7a50';
    g.beginPath();
    g.moveTo(x(frame) - 6, 28);
    g.lineTo(x(frame) + 6, 28);
    g.lineTo(x(frame), 37);
    g.fill();
  }
  const now = x(time);
  g.fillStyle = '#ff6a3d';
  g.fillRect(now - 0.5, 24, 1, tall);
  g.fillStyle = '#ff6a3d';
  g.beginPath();
  g.roundRect(now - 14, 7, 28, 20, 4);
  g.fill();
  g.fillStyle = '#1c0a03';
  g.font = '600 12px Inter, sans-serif';
  g.fillText(Math.round(time), now, 21);
}

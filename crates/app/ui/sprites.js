// The clip as sprites: every direction plays at once, as in a game, and the settings of the atlas.
import { h, load, sign, working } from './dom.js';
import { t } from './language.js';

const { invoke } = window.__TAURI__.core;

/** Where each direction stands: as on a compass, with the camera in the south. */
const PLACES = { up_left: [0, 0], up: [1, 0], up_right: [2, 0], left: [0, 1], right: [2, 1], down_left: [0, 2], down: [1, 2], down_right: [2, 2] };
const SETS = {
  2: ['right', 'left'],
  4: ['right', 'down', 'left', 'up'],
  8: ['right', 'down_right', 'down', 'down_left', 'left', 'up_left', 'up', 'up_right'],
};
/** How much of its cell a direction takes: the rest keeps neighbours apart. */
const SHARE = 0.92;
/** Height of the frame counter over the view, which no direction goes under. */
const COUNTER = 28;
const ASIDE = 0;
const ABOVE = 30;

/** Makes the atlas ready to draw. */
export async function open(made) {
  const sheet = await load(made.image);
  return { ...made, sheet, box: covered(sheet, made.data) };
}

/** The part of a frame that any direction ever paints, so that the empty rest takes no room on the screen. */
function covered(sheet, data) {
  const canvas = document.createElement('canvas');
  canvas.width = sheet.width;
  canvas.height = sheet.height;
  const pen = canvas.getContext('2d', { willReadFrequently: true });
  pen.drawImage(sheet, 0, 0);
  const pixels = pen.getImageData(0, 0, sheet.width, sheet.height).data;
  const frames = Object.values(data.frames);
  let [left, top, right, bottom] = [Infinity, Infinity, -1, -1];
  for (const { frame: { x, y, w, h: tall } } of frames) {
    for (let v = 0; v < tall; v++) {
      for (let u = 0; u < w; u++) {
        if (!pixels[((y + v) * sheet.width + x + u) * 4 + 3]) continue;
        left = Math.min(left, u);
        right = Math.max(right, u);
        top = Math.min(top, v);
        bottom = Math.max(bottom, v);
      }
    }
  }
  const { w, h: tall } = frames[0].frame;
  return right < 0 ? { x: 0, y: 0, w, h: tall } : { x: left, y: top, w: right - left + 1, h: bottom - top + 1 };
}

/** `time` is a frame of the clip, and `fps` its speed. */
export function draw(canvas, made, time, fps) {
  const { clientWidth: w, clientHeight: tall } = canvas;
  const ratio = Math.min(window.devicePixelRatio || 1, 2);
  if (canvas.width !== Math.round(w * ratio) || canvas.height !== Math.round(tall * ratio)) {
    canvas.width = Math.round(w * ratio);
    canvas.height = Math.round(tall * ratio);
  }
  const pen = canvas.getContext('2d');
  pen.setTransform(1, 0, 0, 1, 0, 0);
  pen.clearRect(0, 0, canvas.width, canvas.height);
  if (!made) return;
  const strips = made.data.animations;
  const compass = strips.length > 2;
  const [columns, rows] = compass ? [3, 3] : [strips.length, 1];
  const above = COUNTER * ratio;
  const [cw, ch] = [canvas.width / columns, (canvas.height - above) / rows];
  let left = (time / fps) * 1000;
  let index = made.durations.findIndex((d) => { left -= d; return left < 0; });
  if (index < 0) index = made.durations.length - 1;
  const { crisp, box } = made;
  // One size for all directions, so that they keep their places over the ground.
  const room = Math.min(cw / box.w, ch / box.h) * SHARE;
  // Whole steps keep every pixel the same size.
  const scale = crisp && room >= 1 ? Math.floor(room) : room;
  const [dw, dh] = [box.w * scale, box.h * scale];
  pen.imageSmoothingEnabled = !crisp;
  strips.forEach((strip, i) => {
    const { x, y } = made.data.frames[strip.frames[index]].frame;
    const [column, row] = compass ? PLACES[strip.direction] : [i, 0];
    pen.drawImage(made.sheet, x + box.x, y + box.y, box.w, box.h, Math.round((column + 0.5) * cw - dw / 2), Math.round(above + (row + 0.5) * ch - dh / 2), dw, dh);
  });
}

/** `settings` are as in sprites.toml. `flat` characters are drawn from one side only. */
export function side({ settings, made, busy, error, flat, change, save }) {
  const row = (label, options, now, set, tip) => h('div', { cls: 'r' }, h('span', { cls: 'grow' }, label), tip && sign('info', label, 'm', tip),
    options.map(([value, text]) => h('button', { type: 'button', cls: `i ${value === now ? 'on' : ''}`, 'aria-pressed': value === now, onclick: () => change({ ...settings, ...set(value) }) }, text)));
  const numbers = (list) => list.map((n) => [n, n]);
  const many = settings.directions.length;
  return [
    h('h2', {}, t('Sprites')),
    row(t('Frame, pixels'), numbers([64, 96, 128]), settings.size, (size) => ({ size }), t('When the motion is wider than the frame, the frame grows and the character keeps its size')),
    row(t('Frames per clip'), numbers([6, 8, 12]), settings.frames, (frames) => ({ frames })),
    !flat && row(t('Directions'), numbers([2, 4, 8]), many, (n) => ({ directions: SETS[n] })),
    !flat && row(t('Camera'), [[ASIDE, t('from the side')], [ABOVE, t('from above')]], settings.tilt, (tilt) => ({ tilt })),
    h('label', { cls: 'r', for: 'crisp' }, h('input', { type: 'checkbox', id: 'crisp', checked: settings.pixel, onchange: (e) => change({ ...settings, pixel: e.target.checked }) }), t('Crisp pixels')),
    error && h('p', { cls: 'warn', role: 'alert' }, error),
    busy && working(t('Making the sprites…')),
    made && [
      h('img', { cls: `atlas ${settings.pixel ? 'crisp' : ''}`, src: made.image, alt: t('The finished atlas') }),
      h('p', { cls: 'm num' }, t('Atlas {w} × {h}', { w: made.size[0], h: made.size[1] })),
    ],
    h('button', { type: 'button', cls: 'b', style: { width: '100%' }, disabled: !made || busy, onclick: save }, t('Save PNG and JSON')),
  ];
}

export const make = (id, version, settings) => invoke('sprites', { id, version, settings });

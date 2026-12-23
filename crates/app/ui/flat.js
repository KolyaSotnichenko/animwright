// The view of a character made of flat parts. It answers to the same calls as the 3D one.
import { load } from './dom.js';

const GHOST = '#5b9dff';
const MARGIN = 1.25;

export class Flat {
  constructor(canvas, changed) {
    this.canvas = canvas;
    this.pen = canvas.getContext('2d');
    this.changed = changed;
    this.layers = { skeleton: false, near: false, path: true };
    this.hidden = new Set(); // parts that the person does not want to see now
    this.chosen = null; // the part that is outlined
    this.spare = document.createElement('canvas');
    this.view = { x: 0, y: 0, zoom: 1 };
    canvas.addEventListener('wheel', (e) => { e.preventDefault(); this.zoom(Math.exp(-e.deltaY * 0.0015), e.offsetX, e.offsetY); }, { passive: false });
    canvas.addEventListener('pointerdown', (e) => canvas.setPointerCapture(e.pointerId));
    canvas.addEventListener('pointermove', (e) => {
      if (!e.buttons) return;
      this.view.x += e.movementX;
      this.view.y += e.movementY;
      changed();
    });
  }

  async load(model) {
    this.hidden.clear();
    this.chosen = null;
    const parts = await Promise.all(model.parts.map(async (part) => {
      const images = await Promise.all(Object.entries(part.images).map(async ([name, url]) => [name, await load(url)]));
      return { ...part, images: Object.fromEntries(images) };
    }));
    this.model = { ...model, parts };
    this.framed = false;
  }

  zoom(by, x, y) {
    const view = this.view;
    const zoom = Math.min(20, Math.max(0.05, view.zoom * by));
    view.x = x - (x - view.x) * (zoom / view.zoom);
    view.y = y - (y - view.y) * (zoom / view.zoom);
    view.zoom = zoom;
    this.changed();
  }

  /** What the whole motion of some clips covers, in pixels of the drawing. */
  extent(clips) {
    let [left, top] = [Infinity, Infinity];
    let [right, bottom] = [-Infinity, this.model.ground[1]];
    for (const frame of clips.flatMap((clip) => clip.motion)) {
      for (const [index, [a, b, c, d, e, f], name] of frame) {
        const part = this.model.parts[index];
        const { width, height } = part.images[name];
        for (const [x, y] of [[0, 0], [width, 0], [0, height], [width, height]]) {
          const [px, py] = [part.at[0] + x, part.at[1] + y];
          left = Math.min(left, a * px + c * py + e);
          right = Math.max(right, a * px + c * py + e);
          top = Math.min(top, b * px + d * py + f);
          bottom = Math.max(bottom, b * px + d * py + f);
        }
      }
    }
    return [left, top, right, bottom];
  }

  fit(clips, w, h) {
    const [left, top, right, bottom] = this.extent(clips);
    const zoom = Math.min(w / (right - left), h / (bottom - top)) / MARGIN;
    return { zoom, x: w / 2 - ((left + right) / 2) * zoom, y: h / 2 - ((top + bottom) / 2) * zoom };
  }

  begin() {
    const { clientWidth: w, clientHeight: h } = this.canvas;
    const ratio = Math.min(window.devicePixelRatio || 1, 2);
    for (const canvas of [this.canvas, this.spare]) {
      if (canvas.width !== Math.round(w * ratio) || canvas.height !== Math.round(h * ratio)) {
        canvas.width = Math.round(w * ratio);
        canvas.height = Math.round(h * ratio);
      }
    }
    Object.assign(this, { width: w, tall: h, ratio });
    this.pen.setTransform(ratio, 0, 0, ratio, 0, 0);
    this.pen.clearRect(0, 0, w, h);
    return this.model && w > 0 && h > 0;
  }

  at(clip, time) {
    return clip.motion[Math.min(clip.motion.length - 1, Math.max(0, Math.round(time)))];
  }

  paint(pen, frame, view) {
    const r = this.ratio;
    for (const [index, [a, b, c, d, e, f], name] of frame) {
      const part = this.model.parts[index];
      if (this.hidden.has(part.name)) continue;
      const z = view.zoom * r;
      pen.setTransform(a * z, b * z, c * z, d * z, e * z + view.x * r, f * z + view.y * r);
      pen.imageSmoothingEnabled = view.zoom < 3;
      pen.drawImage(part.images[name], part.at[0], part.at[1]);
    }
    pen.setTransform(r, 0, 0, r, 0, 0);
  }

  /** The figure in one colour, see-through. */
  ghost(frame, view, alpha, color) {
    const pen = this.spare.getContext('2d');
    pen.setTransform(1, 0, 0, 1, 0, 0);
    pen.globalCompositeOperation = 'source-over';
    pen.clearRect(0, 0, this.spare.width, this.spare.height);
    this.paint(pen, frame, view);
    if (color) {
      pen.globalCompositeOperation = 'source-atop';
      pen.fillStyle = color;
      pen.globalAlpha = 0.7;
      pen.fillRect(0, 0, this.width, this.tall);
      pen.globalAlpha = 1;
    }
    this.pen.globalAlpha = alpha;
    this.pen.drawImage(this.spare, 0, 0, this.width, this.tall);
    this.pen.globalAlpha = 1;
  }

  ground(view, x, w) {
    const y = view.y + this.model.ground[1] * view.zoom;
    this.pen.fillStyle = '#ffffff30';
    this.pen.fillRect(x, Math.round(y), w, 1);
  }

  /** `shown`: { clip, time, before, beforeTime, marks }. */
  draw(shown) {
    if (!this.begin()) return;
    if (!this.framed) {
      this.view = this.fit([shown.clip], this.width, this.tall);
      this.framed = true;
    }
    const { pen, view } = this;
    const frame = this.at(shown.clip, shown.time);
    this.now = frame;
    this.ground(view, 0, this.width);
    if (this.layers.near) {
      for (const step of [-4, 4, -2, 2]) {
        const near = Math.round(shown.time) + step;
        if (near >= 0 && near < shown.clip.motion.length) this.ghost(shown.clip.motion[near], view, Math.abs(step) > 2 ? 0.12 : 0.24);
      }
    }
    if (shown.before) this.ghost(this.at(shown.before, shown.beforeTime), view, 0.5, GHOST);
    this.paint(pen, frame, view);
    if (this.layers.path) {
      if (shown.before) this.path(shown.before.tip, view, GHOST);
      this.path(shown.clip.tip, view, '#ff6a3d', shown.time);
    }
    if (this.layers.skeleton) this.skeleton(frame, view);
    if (this.chosen) this.outline(frame, view, this.chosen);
    for (const part of shown.marks) {
      const place = this.part(part);
      if (place) this.ring(this.screen(place, view));
    }
  }

  drawCells(clips, turn, columns) {
    if (!this.begin() || !clips.some(Boolean)) return;
    const w = this.width / columns;
    const h = this.tall / Math.ceil(clips.length / columns);
    // One size and place for all, so that only the motion differs.
    const key = `${w} ${h}`;
    if (this.fitted?.clips !== clips || this.fitted.key !== key) this.fitted = { clips, key, view: this.fit(clips.filter(Boolean), w, h) };
    const inner = this.fitted.view;
    clips.forEach((clip, i) => {
      if (!clip) return;
      const [x, y] = [(i % columns) * w, Math.floor(i / columns) * h];
      const view = { zoom: inner.zoom, x: inner.x + x, y: inner.y + y };
      const time = turn * (clip.motion.length - 1);
      this.pen.save();
      this.pen.beginPath();
      this.pen.rect(x, y, w, h);
      this.pen.clip();
      this.ground(view, x, w);
      this.paint(this.pen, this.at(clip, time), view);
      this.path(clip.tip, view, '#ff6a3d', time);
      this.pen.restore();
    });
  }

  screen([x, y], view) {
    return [view.x + x * view.zoom, view.y + y * view.zoom];
  }

  path(tip, view, color, now) {
    if (!tip.length) return;
    const pen = this.pen;
    const points = tip.map((p) => this.screen(p, view));
    pen.strokeStyle = pen.fillStyle = color;
    pen.lineWidth = 2;
    pen.lineJoin = 'round';
    pen.globalAlpha = 0.75;
    pen.beginPath();
    points.forEach(([x, y], i) => (i ? pen.lineTo(x, y) : pen.moveTo(x, y)));
    pen.stroke();
    pen.globalAlpha = 1;
    if (now === undefined) return;
    points.forEach(([x, y], i) => {
      pen.beginPath();
      pen.arc(x, y, i === Math.round(now) ? 5 : 2, 0, 7);
      pen.fill();
    });
  }

  pivots(frame) {
    const places = [];
    for (const [index, [a, b, c, d, e, f]] of frame) {
      const [x, y] = this.model.parts[index].pivot;
      places[index] = [a * x + c * y + e, b * x + d * y + f];
    }
    return places;
  }

  skeleton(frame, view) {
    const pen = this.pen;
    const places = this.pivots(frame).map((p) => this.screen(p, view));
    pen.strokeStyle = '#f2f2f3';
    pen.lineWidth = 2.5;
    this.model.parts.forEach(({ parent }, i) => {
      if (parent === null || parent === undefined) return;
      pen.beginPath();
      pen.moveTo(...places[parent]);
      pen.lineTo(...places[i]);
      pen.stroke();
    });
    pen.lineWidth = 1.5;
    pen.strokeStyle = '#0c0c0d';
    pen.fillStyle = '#fff';
    for (const [x, y] of places) {
      pen.beginPath();
      pen.arc(x, y, 4, 0, 7);
      pen.fill();
      pen.stroke();
    }
  }

  outline(frame, view, chosen) {
    const own = frame.find(([index]) => this.model.parts[index].name === chosen);
    if (!own) return;
    const [index, [a, b, c, d, e, f], name] = own;
    const part = this.model.parts[index];
    const { width, height } = part.images[name];
    const pen = this.pen;
    pen.strokeStyle = '#f2f2f3';
    pen.lineWidth = 1.5;
    pen.beginPath();
    for (const [x, y] of [[0, 0], [width, 0], [width, height], [0, height]]) {
      const [px, py] = [part.at[0] + x, part.at[1] + y];
      pen.lineTo(...this.screen([a * px + c * py + e, b * px + d * py + f], view));
    }
    pen.closePath();
    pen.stroke();
  }

  ring([x, y]) {
    const pen = this.pen;
    pen.strokeStyle = '#ff7a50';
    pen.lineWidth = 3;
    pen.beginPath();
    pen.arc(x, y, 17, 0, 7);
    pen.stroke();
  }

  /** The middle of a part where it is now, in the drawing. */
  part(name) {
    const own = this.now?.find(([index]) => this.model.parts[index].name === name);
    if (!own) return null;
    const [index, [a, b, c, d, e, f], picture] = own;
    const part = this.model.parts[index];
    const image = part.images[picture];
    const [x, y] = [part.at[0] + image.width / 2, part.at[1] + image.height / 2];
    return [a * x + c * y + e, b * x + d * y + f];
  }

  /** The part under a point of the view: the front one that is not see-through there. */
  pick(x, y) {
    const pen = this.spare.getContext('2d', { willReadFrequently: true });
    for (const one of [...(this.now ?? [])].reverse()) {
      pen.setTransform(1, 0, 0, 1, 0, 0);
      pen.globalCompositeOperation = 'source-over';
      pen.clearRect(0, 0, this.spare.width, this.spare.height);
      this.paint(pen, [one], this.view);
      if (pen.getImageData(Math.round(x * this.ratio), Math.round(y * this.ratio), 1, 1).data[3] > 40) return this.model.parts[one[0]].name;
    }
    return null;
  }
}

// The 3D view. Engine space is Z-up: +X is the character's left, -Y is forward.
import * as T from './vendor/three.js';
import { t } from './language.js';

const FLOAT = 16; // numbers per triangle corner, see Session::model
const GHOST = '#5b9dff';

/** One copy of the model that can take any pose. */
class Body {
  constructor(model, ghost) {
    this.bones = model.joints.map(() => new T.Bone());
    this.root = new T.Group();
    this.bones.forEach((bone) => this.root.add(bone));
    const inverses = model.joints.map(([x, y, z]) => new T.Matrix4().makeTranslation(-x, -y, -z));
    const materials = ghost
      ? new T.MeshBasicMaterial({
        color: GHOST, transparent: true, opacity: ghost, side: T.FrontSide,
        // Where both versions coincide the solid one wins.
        polygonOffset: true, polygonOffsetFactor: 2, polygonOffsetUnits: 8,
      })
      : model.materials;
    this.mesh = new T.SkinnedMesh(model.geometry, ghost ? materials : materials.length === 1 ? materials[0] : materials);
    this.mesh.frustumCulled = false;
    this.mesh.castShadow = !ghost;
    this.mesh.renderOrder = ghost ? 1 : 0;
    this.root.add(this.mesh);
    this.mesh.bind(new T.Skeleton(this.bones, inverses), new T.Matrix4());
    this.turn = new T.Quaternion();
  }

  /** `time` may lie between two frames. */
  pose(clip, time) {
    const last = clip.motion.length - 1;
    const at = Math.min(Math.max(time, 0), last);
    const a = clip.motion[Math.floor(at)];
    const b = clip.motion[Math.min(Math.floor(at) + 1, last)];
    const part = at - Math.floor(at);
    this.bones.forEach((bone, i) => {
      const k = i * 8;
      bone.position.set(a[k] + (b[k] - a[k]) * part, a[k + 1] + (b[k + 1] - a[k + 1]) * part, a[k + 2] + (b[k + 2] - a[k + 2]) * part);
      bone.quaternion.fromArray(a, k + 3).slerp(this.turn.fromArray(b, k + 3), part);
      bone.scale.setScalar(a[k + 7] + (b[k + 7] - a[k + 7]) * part);
    });
    const [now, then] = [clip.shapes[Math.floor(at)], clip.shapes[Math.min(Math.floor(at) + 1, last)]];
    this.mesh.morphTargetInfluences?.forEach((_, i, all) => { all[i] = now ? now[i] + (then[i] - now[i]) * part : 0; });
  }
}

export class Stage {
  constructor(canvas, over, changed) {
    this.canvas = canvas;
    this.over = over;
    this.pen = over.getContext('2d');
    this.renderer = new T.WebGLRenderer({ canvas, antialias: true, alpha: true });
    this.renderer.shadowMap.enabled = true;
    this.scene = new T.Scene();
    this.camera = new T.PerspectiveCamera(30, 1, 0.01, 1000);
    this.camera.up.set(0, 0, 1);
    this.controls = new T.OrbitControls(this.camera, canvas);
    this.controls.addEventListener('change', changed);
    this.scene.add(new T.HemisphereLight('#ffffff', '#7a7f88', 1.9));
    this.scene.children[0].position.set(0, 0, 1);
    this.sun = new T.DirectionalLight('#fff6e8', 2.4);
    this.sun.castShadow = true;
    this.sun.shadow.mapSize.set(2048, 2048);
    // How many texels the edge is spread over. Only the ground receives shadows, so no bias is needed.
    this.sun.shadow.radius = 4;
    this.scene.add(this.sun, this.sun.target);
    this.layers = { skeleton: false, near: false, path: true };
    this.ghosts = [];
    this.cells = [];
  }

  /** `model` is the header of the block. Its numbers start at `from` in `buffer`. */
  async load(model, buffer, from) {
    const numbers = new Float32Array(buffer, from, model.corners * FLOAT);
    const pack = new T.InterleavedBuffer(numbers, FLOAT);
    model.geometry = new T.BufferGeometry();
    for (const [name, length, start] of [['position', 3, 0], ['uv', 2, 3], ['color', 3, 5], ['skinIndex', 4, 8], ['skinWeight', 4, 12]]) {
      model.geometry.setAttribute(name, new T.InterleavedBufferAttribute(pack, length, start));
    }
    if (model.shapes.length) {
      const moves = new Float32Array(buffer, from + numbers.byteLength);
      let at = 0;
      model.geometry.morphTargetsRelative = true;
      model.geometry.morphAttributes.position = model.shapes.map((count) => {
        const by = new Float32Array(model.corners * 3);
        for (const end = at + count * 4; at < end; at += 4) by.set(moves.subarray(at + 1, at + 4), moves[at] * 3);
        return new T.BufferAttribute(by, 3);
      });
    }
    const textures = await Promise.all(model.textures.map(picture));
    let start = 0;
    model.materials = model.groups.map(([texture, count], i) => {
      model.geometry.addGroup(start, count, i);
      start += count;
      return new T.MeshLambertMaterial({ vertexColors: true, map: texture === null ? null : textures[texture], flatShading: true, side: T.DoubleSide });
    });
    // With one material the groups are not used, and three.js would draw nothing for an unlisted group.
    if (model.groups.length === 1) model.geometry.clearGroups();
    this.clear();
    this.model = model;
    model.geometry.computeBoundingBox();
    this.height = model.geometry.boundingBox.max.z;
    this.body = this.add(0);
    this.floor();
    this.framed = false;
  }

  clear() {
    for (const body of [this.body, this.ghost, ...this.ghosts, ...this.cells]) if (body) this.scene.remove(body.root);
    if (this.ground) this.scene.remove(this.ground);
    if (this.model) {
      this.model.geometry.dispose();
      this.model.materials.forEach((m) => { m.map?.dispose(); m.dispose(); });
    }
    this.body = this.ghost = this.ground = null;
    this.ghosts = [];
    this.cells = [];
  }

  add(ghost) {
    const body = new Body(this.model, ghost);
    this.scene.add(body.root);
    return body;
  }

  floor() {
    const box = this.model.geometry.boundingBox;
    // A wide object may be low, and its floor still has to hold all of it.
    this.reach = Math.max(this.height, box.max.x - box.min.x, box.max.y - box.min.y);
    const step = this.reach / 4;
    const count = 12;
    const lines = [];
    // In pieces of one square: a long line that passes the eye on one side is then thrown away whole
    // instead of being cut there, far off the screen.
    for (let i = -count; i <= count; i++) {
      for (let j = -count; j < count; j++) {
        lines.push(i * step, j * step, 0, i * step, (j + 1) * step, 0, j * step, i * step, 0, (j + 1) * step, i * step, 0);
      }
    }
    const geometry = new T.BufferGeometry();
    geometry.setAttribute('position', new T.BufferAttribute(new Float32Array(lines), 3));
    const grid = new T.LineSegments(geometry, new T.LineBasicMaterial({ color: '#ffffff', transparent: true, opacity: 0.09 }));
    this.shade = new T.Mesh(new T.PlaneGeometry(1, 1), new T.ShadowMaterial({ opacity: 0.32 }));
    this.shade.receiveShadow = true;
    this.ground = new T.Group();
    this.ground.add(grid, this.shade);
    this.scene.add(this.ground);
    this.light(new T.Vector3(), this.reach);
  }

  /** Puts the sun, its shadow and the ground that shows it around a motion of this size. */
  light(center, size) {
    this.sun.target.position.set(center.x, center.y, 0);
    this.sun.position.set(-size, -size * 1.2, size * 2.4).add(this.sun.target.position);
    const half = size * 1.5;
    Object.assign(this.sun.shadow.camera, { left: -half, right: half, top: half, bottom: -half, near: size * 0.1, far: size * 7 });
    this.sun.shadow.camera.updateProjectionMatrix();
    this.shade.scale.setScalar(half * 2);
    this.shade.position.set(center.x, center.y, -size * 0.0005);
  }

  /** Points the camera so that the whole motion fits. */
  frame(clip) {
    const low = new T.Vector3(Infinity, Infinity, 0);
    const high = new T.Vector3(-Infinity, -Infinity, this.height);
    const point = new T.Vector3();
    for (const frame of clip.motion) {
      for (let k = 0; k < frame.length; k += 8) {
        point.set(frame[k], frame[k + 1], frame[k + 2]);
        low.min(point);
        high.max(point);
      }
    }
    for (const tip of clip.tip) {
      low.min(point.fromArray(tip));
      high.max(point);
    }
    low.z = Math.min(low.z, 0);
    const center = low.clone().add(high).multiplyScalar(0.5);
    const size = Math.max(high.distanceTo(low) * 0.8, this.height * 1.2);
    this.light(center, size);
    this.controls.target.copy(center);
    this.camera.position.copy(center).add(new T.Vector3(-0.62, -1, 0.36).normalize().multiplyScalar(size * 2.05));
    this.far = size * 60;
    this.controls.update();
    this.framed = true;
  }

  resize() {
    const { clientWidth: w, clientHeight: h } = this.canvas;
    const ratio = Math.min(window.devicePixelRatio || 1, 2);
    if (this.width === w && this.tall === h && this.ratio === ratio) return;
    Object.assign(this, { width: w, tall: h, ratio });
    this.renderer.setPixelRatio(ratio);
    this.renderer.setSize(w, h, false);
    this.over.width = w * ratio;
    this.over.height = h * ratio;
  }

  /** `shown`: { clip, time, before, beforeTime, marks }. */
  draw(shown) {
    this.resize();
    if (!this.model || !this.width || !this.tall) return;
    if (!this.framed) this.frame(shown.clip);
    this.cells.forEach((c) => { if (c) c.root.visible = false; });
    this.body.root.visible = true;
    this.body.pose(shown.clip, shown.time);
    if (shown.before && !this.ghost) this.ghost = this.add(0.38);
    if (this.ghost) this.ghost.root.visible = !!shown.before;
    if (shown.before) this.ghost.pose(shown.before, shown.beforeTime);
    const near = this.layers.near ? [-4, -2, 2, 4] : [];
    near.forEach((step, i) => { this.ghosts[i] ??= this.add(Math.abs(step) > 2 ? 0.1 : 0.2); });
    this.ghosts.forEach((ghost, i) => {
      const frame = Math.round(shown.time) + near[i];
      ghost.root.visible = i < near.length && frame >= 0 && frame < shown.clip.motion.length;
      if (ghost.root.visible) ghost.pose(shown.clip, frame);
    });
    this.look(0, 0, this.width, this.tall);
    this.pen.setTransform(this.ratio, 0, 0, this.ratio, 0, 0);
    this.pen.clearRect(0, 0, this.width, this.tall);
    const at = this.projector(0, 0, this.width, this.tall);
    if (this.layers.path) {
      if (shown.before) this.path(shown.before, shown.before.motion.length - 1, at, GHOST);
      this.path(shown.clip, shown.clip.motion.length - 1, at, '#ff6a3d', shown.time);
    }
    if (this.layers.skeleton) this.skeleton(at);
    for (const part of shown.marks) {
      const place = this.part(part);
      if (!place) continue;
      const [x, y] = at(place);
      this.pen.strokeStyle = '#ff7a50';
      this.pen.lineWidth = 3;
      this.pen.beginPath();
      this.pen.arc(x, y, 17, 0, 7);
      this.pen.stroke();
    }
  }

  /** Several motions side by side. `turn` is how far each one has played, from 0 to 1. */
  drawCells(clips, turn, columns) {
    this.resize();
    if (!this.model || !this.width || !this.tall || !clips.some(Boolean)) return;
    if (!this.framed) this.frame(clips.find(Boolean));
    for (const body of [this.body, this.ghost, ...this.ghosts]) if (body) body.root.visible = false;
    const rows = Math.ceil(clips.length / columns);
    const w = this.width / columns;
    const h = this.tall / rows;
    this.pen.setTransform(this.ratio, 0, 0, this.ratio, 0, 0);
    this.pen.clearRect(0, 0, this.width, this.tall);
    this.renderer.setScissorTest(true);
    clips.forEach((clip, i) => {
      if (!clip) return;
      this.cells[i] ??= this.add(0);
      this.cells.forEach((c, k) => { if (c) c.root.visible = k === i; });
      const time = turn * (clip.motion.length - 1);
      this.cells[i].pose(clip, time);
      const x = (i % columns) * w;
      const y = Math.floor(i / columns) * h;
      this.look(x, y, w, h);
      this.pen.save();
      this.pen.beginPath();
      this.pen.rect(x, y, w, h);
      this.pen.clip();
      this.path(clip, clip.motion.length - 1, this.projector(x, y, w, h), '#ff6a3d', time);
      this.pen.restore();
    });
    this.renderer.setScissorTest(false);
  }

  look(x, y, w, h) {
    // The near side goes with the distance and never comes close to the eye: whatever is cut there runs far
    // off the screen, and depth is coarser for it.
    const away = this.camera.position.distanceTo(this.controls.target);
    this.camera.near = Math.min(away / 2, Math.max(away / 20, this.reach * 0.03));
    this.camera.far = away + this.far;
    this.camera.aspect = w / h;
    this.camera.updateProjectionMatrix();
    this.renderer.setViewport(x, this.tall - y - h, w, h);
    this.renderer.setScissor(x, this.tall - y - h, w, h);
    this.renderer.render(this.scene, this.camera);
  }

  projector(x, y, w, h) {
    const point = new T.Vector3();
    return ([a, b, c]) => {
      point.set(a, b, c).project(this.camera);
      return [x + ((point.x + 1) / 2) * w, y + ((1 - point.y) / 2) * h];
    };
  }

  path(clip, end, at, color, now) {
    if (!clip.tip.length) return;
    const pen = this.pen;
    pen.strokeStyle = color;
    pen.lineWidth = 2;
    pen.lineJoin = 'round';
    pen.globalAlpha = 0.75;
    pen.beginPath();
    for (let i = 0; i <= end; i++) {
      const [x, y] = at(clip.tip[i]);
      if (i) pen.lineTo(x, y); else pen.moveTo(x, y);
    }
    pen.stroke();
    pen.globalAlpha = 1;
    if (now === undefined) return;
    pen.fillStyle = color;
    for (let i = 0; i <= end; i++) {
      const [x, y] = at(clip.tip[i]);
      pen.beginPath();
      pen.arc(x, y, i === Math.round(now) ? 5 : 2, 0, 7);
      pen.fill();
    }
  }

  skeleton(at) {
    const pen = this.pen;
    const places = this.body.bones.map((b) => at(b.position.toArray()));
    pen.strokeStyle = '#f2f2f3';
    pen.lineWidth = 2.5;
    this.model.parents.forEach((parent, i) => {
      if (parent === null) return;
      pen.beginPath();
      pen.moveTo(...places[parent]);
      pen.lineTo(...places[i]);
      pen.stroke();
    });
    pen.lineWidth = 1.5;
    for (const [x, y] of places) {
      pen.fillStyle = '#fff';
      pen.strokeStyle = '#0c0c0d';
      pen.beginPath();
      pen.arc(x, y, 4, 0, 7);
      pen.fill();
      pen.stroke();
    }
  }

  /** Where a body part, or the middle of the weapon, is now. */
  part(name) {
    if (name === 'weapon') return this.weapon(0.6);
    const i = this.model.bones.indexOf(name);
    return i < 0 ? null : this.body.bones[i].position.toArray();
  }

  weapon(along) {
    if (!this.model.weapon) return null;
    const hand = this.model.bones.indexOf('hand_r');
    const [grip, tip] = this.model.weapon.map((p) => new T.Vector3(...p));
    const rest = new T.Vector3(...this.model.joints[hand]);
    const bone = this.body.bones[hand];
    return grip.lerp(tip, along).sub(rest).applyQuaternion(bone.quaternion).add(bone.position).toArray();
  }

  /** The body part closest to a point of the view. */
  pick(x, y) {
    const at = this.projector(0, 0, this.width, this.tall);
    const places = this.body.bones.map((b, i) => [this.model.bones[i], b.position.toArray()]);
    // The head joint is in the neck, while people click the face.
    const head = this.body.bones[this.model.bones.indexOf('head')];
    if (head) places.push(['head', new T.Vector3(0, 0, this.height * 0.2).applyQuaternion(head.quaternion).add(head.position).toArray()]);
    for (const along of [0.35, 0.6, 0.9]) {
      const place = this.weapon(along);
      if (place) places.push(['weapon', place]);
    }
    let best = [Infinity, null];
    for (const [name, place] of places) {
      const [a, b] = at(place);
      const away = Math.hypot(a - x, b - y);
      if (away < best[0]) best = [away, name];
    }
    return best[1];
  }
}

function picture(url) {
  return new Promise((done, fail) => {
    const image = new Image();
    image.onload = () => {
      const texture = new T.Texture(image);
      texture.flipY = false;
      texture.colorSpace = T.SRGBColorSpace;
      texture.wrapS = texture.wrapT = T.RepeatWrapping;
      texture.needsUpdate = true;
      done(texture);
    };
    image.onerror = () => fail(new Error(t('The texture of the model could not be read')));
    image.src = url;
  });
}

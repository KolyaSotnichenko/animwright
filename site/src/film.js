import * as T from 'three';
import { Actor, calm, clamp, ease, load, mix, room, studio, sweep } from './scene.js';
import draft from '../models/first-version.toml?raw';

const FPS = 24, LAST = 26;
// The keys that the pictures show, first in the draft, then in the finished clip.
const KEYS = [
  { from: 0, to: 0, name: 'ready' },
  { from: 7, to: 7, name: 'wind-up' },
  { from: 10, to: 9, name: 'hold' },
  { from: 15, to: 12, name: 'hit', hot: true },
  { from: 17, to: 14, name: 'follow-through' },
  { from: 26, to: 26, name: 'ready' },
];
const MAIN = 3, GAP = 1.75;

const $ = (s) => document.querySelector(s);
const stage = $('#stage'), scrub = $('#scrub'), line = $('.timeline');

/** Fills the code panel with the real file and says at which line each frame begins. */
function writeCode() {
  const lines = draft.slice(draft.indexOf('[[key]]')).trimEnd().split('\n').filter(Boolean);
  const pre = $('.code pre'), marks = [];
  let block = 0;
  lines.forEach((text, i) => {
    const row = document.createElement('span'), at = text.indexOf('=');
    if (text === '[[key]]') block = i;
    if (at < 0) { const e = document.createElement('em'); e.textContent = text; row.append(e); }
    else { const e = document.createElement('em'); e.textContent = text.slice(0, at); row.append(e, text.slice(at)); }
    if (text === 'phase = "hit"') row.className = 'hit';
    pre.append(row);
    const frame = /^frame = (\d+)/.exec(text);
    if (frame) marks.push({ line: block, frame: +frame[1] });
  });
  return { pre, rows: [...pre.children], marks };
}

export async function film() {
  const code = writeCode();
  const keys = KEYS.map((k) => {
    const i = document.createElement('i');
    if (k.hot) i.className = 'hot';
    $('.keys').append(i);
    return i;
  });
  const labels = KEYS.map((k) => {
    const s = document.createElement('span'), b = document.createElement('b');
    b.textContent = k.from;
    s.append(b, k.name);
    if (k.hot) s.className = 'hot';
    $('.frames').append(s);
    return s;
  });

  const parts = [...document.querySelectorAll('[data-part]')];
  // How far each part has been scrolled: 0 when it reaches the top, 1 when the next one does.
  const read = () => Object.fromEntries(parts.map((p) => {
    const r = p.getBoundingClientRect();
    return [p.dataset.part, { u: clamp(-r.top / Math.max(1, r.height - innerHeight)), top: r.top / innerHeight, end: (r.bottom) / innerHeight }];
  }));

  const show = studio(stage.querySelector('canvas'));
  const gltf = await load('knight');
  const main = new Actor(gltf);
  const { min, max } = room(main, 'idle');
  const scale = 1.8 / (max.y - min.y);
  main.group.scale.setScalar(scale);
  const copies = KEYS.map((k, i) => (i === MAIN ? main : new Actor(gltf, { copy: true, height: scale })));
  const ghost = new Actor(gltf, { copy: true, ghost: true, height: scale });
  copies.concat(ghost).forEach((a) => show.scene.add(a.group));

  const now = sweep(main, 'attack', '#ff5a28'), old = sweep(main, 'draft', '#ff5a28'), blue = sweep(main, 'draft', '#3f7dff');
  show.scene.add(now.mesh, old.mesh, blue.mesh);
  const top = Math.max(...now.speed), curve = $('.speed path');
  let drawn = -1;
  const drawSpeed = (fixed) => {
    if (Math.abs(fixed - drawn) < .002) return;
    drawn = fixed;
    const p = now.speed.map((v, i) => [i * 10, 100 - mix(old.speed[i], v, fixed) / top * 100]);
    curve.setAttribute('d', p.map(([x, y], i) => (i ? `C${x - 5} ${p[i - 1][1].toFixed(1)} ${x - 5} ${y.toFixed(1)} ${x} ${y.toFixed(1)}` : `M${x} ${y.toFixed(1)}`)).join(''));
  };

  // The attack plays, slows down in the strike and waits a moment before it starts again.
  let clock = 0, wait = 0, held = false, frame = 0;
  const run = (past) => {
    if (held) return;
    if (wait > 0) { wait -= past; return; }
    const near = clamp(1 - Math.abs(clock - 12.2) / 2.6);
    clock += past * FPS * mix(.85, .09, ease(near));
    if (clock >= LAST) { clock = 0; wait = .7; }
  };
  scrub.addEventListener('input', () => { held = true; clock = +scrub.value; });
  const release = () => { held = false; wait = .4; };
  scrub.addEventListener('change', release);
  scrub.addEventListener('pointerup', release);

  let px = 0, py = 0, sx = 0, sy = 0;
  addEventListener('pointermove', (e) => {
    if (e.pointerType !== 'mouse') return;
    px = e.clientX / innerWidth - .5; py = e.clientY / innerHeight - .5;
  }, { passive: true });

  const soft = { write: 0, see: 0, fix: 0, a: 0, b: 0, c: 0 };
  const point = new T.Vector3();
  const pin = (el, x, y, alpha) => {
    el.style.opacity = alpha;
    if (alpha > 0) el.style.transform = `translate(${x.toFixed(1)}px,${y.toFixed(1)}px)`;
  };
  const project = (x, y, z) => {
    point.set(x, y, z).project(show.camera);
    return [(point.x + 1) / 2 * show.size.w, (1 - point.y) / 2 * show.size.h];
  };

  const draw = (past, first) => {
    const r = read(), { w, h } = show.size, tall = w < 861, width = line.clientWidth;
    const wide = w / h;
    // Steps between the parts: a is hero to write, b is write to see, c is see to fix.
    const goal = {
      write: r.write.u, see: r.see.u, fix: r.fix.u,
      a: clamp(1 - r.write.top), b: clamp(1 - r.see.top), c: clamp(1 - r.fix.top),
    };
    const k = first === true ? 1 : 1 - Math.exp(-past * 9);
    for (const n in goal) soft[n] = mix(soft[n], goal[n], k);
    const a = ease(soft.a * 1.3), b = ease(soft.b), c = ease(soft.c);
    const fan = ease((soft.b - .35) / .65) * (1 - ease(soft.c * 1.25));
    const fixed = ease(soft.fix / .3 * 1.02), hero = 1 - a, last = c;

    if (hero > .02 || last > .3) run(calm.matches && !held ? 0 : past);
    if (calm.matches && !held && first === true) clock = 13;

    // Which frame the writing has reached.
    const written = clamp(soft.write * 1.06 + (soft.a > .5 ? .02 : 0)) * code.rows.length;
    let i = code.marks.findLastIndex((m) => m.line <= written);
    i = Math.max(0, i);
    const m = code.marks[i], n = code.marks[i + 1] ?? m;
    const typed = i ? mix(code.marks[i - 1].frame, m.frame, ease((written - m.line) / Math.max(3, (n.line - m.line) * .55 || 4))) : 0;

    const story = mix(typed, KEYS[MAIN].from, fan);
    frame = last > .3 ? mix(story, clock, ease((last - .3) / .5)) : mix(clock, story, a);

    copies.forEach((actor, j) => {
      const x = (j - MAIN) * GAP * fan;
      actor.group.visible = j === MAIN || fan > .01;
      if (!actor.group.visible) return;
      actor.group.position.x = x;
      const t = (j === MAIN ? frame : mix(frame, KEYS[j].from, fan)) / FPS;
      // The finished clip in the first part and in the last one, the draft between them.
      const good = j === MAIN ? Math.max(hero, fixed) : 0;
      if (good >= 1) actor.pose(['attack', t]);
      else if (good <= 0) actor.pose(['draft', t]);
      else actor.pose(['attack', t, good], ['draft', t, 1 - good]);
    });

    const shade = ease((soft.fix - .12) / .2) * last;
    ghost.group.visible = shade > .01;
    if (ghost.group.visible) {
      ghost.pose(['draft', frame / FPS]);
      ghost.root.traverse((o) => { if (o.isMesh) o.material.uniforms.strength.value = shade; });
    }

    now.uniforms.now.value = blue.uniforms.now.value = frame;
    now.uniforms.strength.value = Math.max(hero, fixed * last);
    now.uniforms.length.value = held ? 9 : 6;
    old.uniforms.now.value = mix(frame, 17.5, fan);
    old.uniforms.length.value = mix(6, 9, fan);
    old.uniforms.strength.value = (1 - now.uniforms.strength.value) * a;
    blue.uniforms.strength.value = shade * .7;
    for (const s of [now, old, blue]) s.mesh.visible = s.uniforms.strength.value > .01;

    // The camera. On a phone the row of poses passes by, because it doesn't fit.
    sx = mix(sx, px, k * .4); sy = mix(sy, py, k * .4);
    const turn = clock / LAST * .16;
    const heroShot = tall ? { yaw: -.42, pitch: .06, far: 10, x: -.03, y: .235, at: [0, .95, 0] } : { yaw: -.44 + turn, pitch: .05, far: mix(5.9, 5.2, clamp((wide - 1.2) / .8)), x: mix(.27, .2, clamp((wide - 1.25) / .35)), y: .035, at: [.1, .98, 0] };
    const writeShot = tall ? { yaw: -.6, pitch: .1, far: 10.6, x: 0, y: .25, at: [0, .95, 0] } : { yaw: mix(-.75, -.2, soft.write), pitch: .09, far: 6.2, x: .19, y: .03, at: [0, .95, 0] };
    const span = GAP * (KEYS.length - 1) + 2.1, middle = (KEYS.length - 1) / 2 - MAIN;
    const seeShot = tall
      ? { yaw: -.12, pitch: .07, far: 10, x: 0, y: .235, at: [mix(-MAIN, KEYS.length - 1 - MAIN, ease(soft.see)) * GAP, .95, 0] }
      : { yaw: mix(-.16, .06, soft.see), pitch: .1, far: span / 2 / (Math.tan(T.MathUtils.degToRad(13)) * wide), x: 0, y: -.1, at: [middle * GAP, .95, 0] };
    const fixShot = tall ? { yaw: -.4, pitch: .07, far: 11.6, x: 0, y: .27, at: [0, .95, 0] } : { yaw: mix(-.62, -.3, soft.fix), pitch: .07, far: 6, x: .2, y: .03, at: [0, .98, 0] };
    const blend = (p, q, t) => ({
      yaw: mix(p.yaw, q.yaw, t), pitch: mix(p.pitch, q.pitch, t), far: mix(p.far, q.far, t), x: mix(p.x, q.x, t), y: mix(p.y, q.y, t),
      at: p.at.map((v, d) => mix(v, q.at[d], t)),
    });
    const shot = blend(blend(blend(heroShot, writeShot, a), seeShot, b), fixShot, c);
    shot.yaw += sx * .14;
    shot.pitch = Math.max(.015, shot.pitch + sy * .05);
    show.aim(shot);
    show.floor.scale.x = mix(13, 24, fan);
    show.reach(mix(3.4, 7.5, fan));
    if (!tall) stage.style.setProperty('--glow', `${(50 + shot.x * 100).toFixed(1)}%`);

    // The text over the picture.
    const count = Math.round(written);
    if (count !== code.count) {
      code.count = count;
      code.rows.forEach((s, j) => s.classList.toggle('on', j < count));
    }
    const step = code.rows[0].offsetHeight;
    code.pre.style.transform = `translateY(${Math.min(0, code.pre.parentNode.clientHeight - (written + 1) * step).toFixed(1)}px)`;

    labels.forEach((s, j) => {
      const [x, y] = project((j - MAIN) * GAP * fan, 0, .55);
      pin(s, x - s.offsetWidth / 2, y + 10, clamp((fan - .8) / .2));
    });
    const noteOn = last * (1 - ease((soft.fix - .02) / .12)) * clamp((last - .7) / .3);
    if (noteOn > 0) { const [x, y] = project(-.2, 1.75, .1); pin($('.note'), x, y - 40, noteOn); } else $('.note').style.opacity = 0;

    // The timeline.
    const place = (f) => f / LAST * width;
    $('.head').style.transform = `translateX(${place(frame).toFixed(1)}px)`;
    $('.head').style.opacity = 1 - fan;
    $('.head b').textContent = Math.round(frame);
    keys.forEach((el, j) => {
      const good = Math.max(hero, fixed);
      el.style.translate = `${place(mix(KEYS[j].from, KEYS[j].to, good)).toFixed(1)}px`;
      el.classList.toggle('on', hero > .5 || b > .05 || typed >= KEYS[j].from - .5);
    });
    const seen = clamp((fan - .5) * 2), report = Math.max(seen, last);
    $('.goal').style.opacity = report * (1 - ease((fixed - .8) / .2));
    $('.goal').style.translate = `${place(12).toFixed(1)}px`;
    $('.speed').style.opacity = report;
    $('.speed-label').style.opacity = report;
    if (report > 0) drawSpeed(fixed);
    stage.classList.toggle('busy', hero < .5);
    if (!held) scrub.value = frame;
  };

  draw(0, true);
  show.play(draw);
  stage.classList.add('ready');
}

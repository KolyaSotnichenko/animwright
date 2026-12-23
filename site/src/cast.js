import { Actor, calm, clamp, ease, load, mix, room, studio } from './scene.js';
import clips from './clips.json';

const REPO = import.meta.env.VITE_REPO;
const CAST = [
  ['Wolf', 'wolf', 'gallop', { yaw: 1.05 }],
  ['Dragon', 'dragon', 'roar', { yaw: .6 }],
  ['Person', 'human', 'run', { yaw: .7 }],
  ['Spider', 'spider', 'walk', { yaw: .6, pitch: .4 }],
  ['Eagle', 'eagle', 'fly', { yaw: .7, pitch: .24 }],
  ['Digger', 'digger', 'dig', { yaw: .8, pitch: .2 }],
  ['Snake', 'snake', 'strike', { yaw: .9, pitch: .24 }],
  ['Turret', 'turret', 'fire', { yaw: .7, pitch: .22 }],
  ['Piranha', 'piranha', 'swim', { yaw: 1.1 }],
  ['Fridge', 'fridge', 'open', { yaw: .5 }],
];
const STAY = 6.5;

export function cast() {
  const section = document.querySelector('.cast'), canvas = section.querySelector('canvas');
  const file = section.querySelector('.file'), names = section.querySelector('.names');
  const show = studio(canvas);
  const ready = new Map();
  let chosen = 0, actor = null, time = 0, stayed = 0, auto = !calm.matches, enter = 1;
  let yaw = 0, pull = 0;

  const get = (i) => {
    const [, name, clip] = CAST[i];
    if (!ready.has(name)) {
      ready.set(name, load(name).then((gltf) => {
        const made = new Actor(gltf);
        const box = room(made, clip), sides = box.max.clone().sub(box.min);
        // Tall things would touch the text above and below.
        const size = Math.max(sides.length(), sides.y * 1.9);
        const scale = 3.1 / size;
        made.group.scale.setScalar(scale);
        made.middle = box.min.clone().add(box.max).multiplyScalar(.5 * scale);
        made.lift = Math.min(0, box.min.y * scale);
        made.group.visible = false;
        show.scene.add(made.group);
        return made;
      }));
    }
    return ready.get(name);
  };

  const buttons = CAST.map(([label], i) => {
    const b = document.createElement('button');
    b.type = 'button';
    b.textContent = label;
    b.addEventListener('click', () => { auto = false; choose(i); });
    b.addEventListener('pointerenter', () => get(i));
    names.append(b);
    return b;
  });

  async function choose(i) {
    chosen = i;
    const [, name, clip] = CAST[i], about = clips[name][clip];
    buttons.forEach((b, j) => b.setAttribute('aria-pressed', j === i));
    if (names.scrollWidth > names.clientWidth) names.scrollTo({ left: buttons[i].offsetLeft - 24, behavior: calm.matches ? 'auto' : 'smooth' });
    file.textContent = `${name}/${clip}.toml, ${about.lines} lines`;
    file.href = `https://github.com/${REPO}/blob/main/examples/${name}/${clip}.toml`;
    const next = await get(i);
    if (chosen !== i) return;
    if (actor) actor.group.visible = false;
    actor = next;
    actor.group.visible = true;
    time = calm.matches ? about.frames / about.fps * .4 : 0;
    stayed = 0; enter = calm.matches ? 1 : 0; pull = 0;
    get((i + 1) % CAST.length);
  }

  let from = null;
  canvas.addEventListener('pointerdown', (e) => { from = e.clientX; auto = false; canvas.setPointerCapture(e.pointerId); });
  canvas.addEventListener('pointermove', (e) => { if (from !== null) { pull -= (e.clientX - from) * .008; from = e.clientX; } });
  for (const end of ['pointerup', 'pointercancel']) canvas.addEventListener(end, () => { from = null; });

  show.play((past) => {
    if (!actor) return;
    const [, name, clip, view] = CAST[chosen], about = clips[name][clip], end = about.frames / about.fps;
    if (!calm.matches) { time += past; stayed += past; }
    enter = clamp(enter + past * 1.6);
    // A clip that isn't a loop rests a moment on its last frame.
    const t = about.loop ? time % end : Math.min(time % (end + .7), end);
    actor.pose([clip, t]);
    if (auto && stayed > Math.max(STAY, end + .6) && t >= (about.loop ? 0 : end)) choose((chosen + 1) % CAST.length);

    const { w, h } = show.size, tall = w < 861;
    yaw = view.yaw + pull + (calm.matches ? 0 : Math.sin(stayed * .22) * .3) - (1 - ease(enter)) * .5;
    const base = tall ? 3.9 / Math.min(1, w / h * 1.15) : 6.7 / Math.min(1.25, Math.max(.8, w / h / 1.5));
    const far = Math.max(tall ? 8 : 5.6, base) * mix(1.1, 1, ease(enter));
    show.floor.position.y = actor.lift;
    show.aim({ yaw, pitch: view.pitch ?? .12, far, at: actor.middle.toArray(), x: tall ? 0 : .12, y: tall ? 0 : -.08 });
  });
  choose(0);
}

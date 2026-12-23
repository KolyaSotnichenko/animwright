import * as T from 'three';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';
import { MeshoptDecoder } from 'three/addons/libs/meshopt_decoder.module.js';
import { RoomEnvironment } from 'three/addons/environments/RoomEnvironment.js';
import { clone } from 'three/addons/utils/SkeletonUtils.js';

const loader = new GLTFLoader().setMeshoptDecoder(MeshoptDecoder);
export const load = (name) => loader.loadAsync(`/models/${name}.glb`);
export const calm = matchMedia('(prefers-reduced-motion: reduce)');
export const mix = (a, b, t) => a + (b - a) * t;
export const clamp = (x, a = 0, b = 1) => Math.min(b, Math.max(a, x));
export const ease = (x) => { x = clamp(x); return x * x * (3 - 2 * x); };

/** A dark studio: a pool of light on the floor, a warm key light and a hard light from behind. */
export function studio(canvas) {
  const renderer = new T.WebGLRenderer({ canvas, antialias: true, alpha: true, powerPreference: 'high-performance' });
  renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = T.PCFSoftShadowMap;
  renderer.toneMapping = T.ACESFilmicToneMapping;
  renderer.toneMappingExposure = 1.12;
  const scene = new T.Scene();
  const environment = new T.PMREMGenerator(renderer);
  scene.environment = environment.fromScene(new RoomEnvironment(), .04).texture;
  scene.environmentIntensity = .42;
  environment.dispose();

  const key = new T.DirectionalLight('#fff1e2', 2.7);
  key.position.set(-3.4, 6, 4.2);
  key.castShadow = true;
  key.shadow.mapSize.set(2048, 2048);
  key.shadow.bias = -.0004;
  key.shadow.normalBias = .02;
  key.shadow.radius = 5;
  const rim = new T.DirectionalLight('#dfe8ff', 5.2);
  rim.position.set(4.2, 3.4, -5);
  const edge = new T.DirectionalLight('#ffffff', 2.2);
  edge.position.set(-5, 2.2, -4);
  scene.add(key, key.target, rim, edge);
  const reach = (half) => {
    Object.assign(key.shadow.camera, { left: -half, right: half, top: 4, bottom: -4, near: .5, far: 20 });
    key.shadow.camera.updateProjectionMatrix();
  };
  reach(3.4);

  const fade = document.createElement('canvas');
  fade.width = fade.height = 256;
  const pen = fade.getContext('2d');
  const pool = pen.createRadialGradient(128, 128, 0, 128, 128, 128);
  pool.addColorStop(0, '#fff'); pool.addColorStop(.35, '#999'); pool.addColorStop(1, '#000');
  pen.fillStyle = pool;
  pen.fillRect(0, 0, 256, 256);
  // The light from behind must not reach the floor, so the pool is painted and only the shadow is real.
  const floor = new T.Mesh(
    new T.PlaneGeometry(1, 1).rotateX(-Math.PI / 2),
    new T.MeshBasicMaterial({ color: '#2b2b30', transparent: true, alphaMap: new T.CanvasTexture(fade), depthWrite: false, toneMapped: false, dithering: true }),
  );
  floor.scale.set(13, 1, 13);
  const shade = new T.Mesh(floor.geometry, new T.ShadowMaterial({ opacity: .62, depthWrite: false }));
  shade.position.y = .002;
  shade.renderOrder = 1;
  shade.receiveShadow = true;
  floor.add(shade);
  scene.add(floor);

  const camera = new T.PerspectiveCamera(26, 1, .1, 80);
  let ratio = Math.min(devicePixelRatio, 2), slow = 0;
  const size = { w: 1, h: 1 };
  const fit = () => {
    size.w = canvas.clientWidth || 1;
    size.h = canvas.clientHeight || 1;
    renderer.setPixelRatio(ratio);
    renderer.setSize(size.w, size.h, false);
    camera.aspect = size.w / size.h;
    camera.updateProjectionMatrix();
  };
  fit();
  new ResizeObserver(fit).observe(canvas);

  /** Looks at a point from an angle. `x` and `y` move the picture, in parts of the screen. */
  const aim = ({ yaw, pitch, far, at, x = 0, y = 0 }) => {
    camera.position.set(
      at[0] + Math.sin(yaw) * Math.cos(pitch) * far,
      at[1] + Math.sin(pitch) * far,
      at[2] + Math.cos(yaw) * Math.cos(pitch) * far,
    );
    camera.lookAt(at[0], at[1], at[2]);
    camera.setViewOffset(size.w, size.h, -x * size.w, y * size.h, size.w, size.h);
    camera.updateMatrixWorld();
  };

  /** Calls `draw` for every frame while the canvas is on the screen, and lowers the detail on a slow computer. */
  const play = (draw) => {
    let shown = false, last = 0, id = 0;
    const step = (now) => {
      id = requestAnimationFrame(step);
      const past = last ? (now - last) / 1000 : 1 / 60;
      last = now;
      if (past < .4) slow = mix(slow, past > .024 ? 1 : 0, .03);
      if (slow > .7 && ratio > .75) { ratio = Math.max(.75, ratio - .35); slow = 0; fit(); }
      draw(Math.min(past, .05), now / 1000);
      renderer.render(scene, camera);
    };
    new IntersectionObserver(([entry]) => {
      if (entry.isIntersecting === shown) return;
      shown = entry.isIntersecting;
      last = 0;
      if (shown) id = requestAnimationFrame(step); else cancelAnimationFrame(id);
    }).observe(canvas);
  };
  return { renderer, scene, camera, floor, size, aim, play, reach };
}

/** A model that can be put at any time of any of its clips, or between two clips. */
export class Actor {
  constructor(gltf, { copy = false, ghost = false, height = 0 } = {}) {
    this.root = copy ? clone(gltf.scene) : gltf.scene;
    this.group = new T.Group().add(this.root);
    this.clips = gltf.animations;
    this.root.traverse((o) => {
      if (!o.isMesh) return;
      o.frustumCulled = false;
      o.castShadow = !ghost;
      if (ghost) {
        o.material = new T.ShaderMaterial(GHOST);
      } else if (!copy) {
        for (const m of [o.material].flat()) {
          m.flatShading = !o.morphTargetInfluences;
          m.roughness = .44;
          m.metalness = .3;
          m.side = T.DoubleSide;
          m.needsUpdate = true;
        }
      }
    });
    this.mixer = new T.AnimationMixer(this.root);
    this.actions = {};
    for (const clip of gltf.animations) {
      const action = this.actions[clip.name] = this.mixer.clipAction(clip);
      action.play();
      action.setEffectiveWeight(0);
    }
    if (height) this.group.scale.setScalar(height);
  }

  /** `parts` holds [clip, seconds, weight] of each clip that takes part. */
  pose(...parts) {
    for (const action of Object.values(this.actions)) action.setEffectiveWeight(0);
    for (const [name, time, weight = 1] of parts) {
      const action = this.actions[name];
      action.setEffectiveWeight(weight);
      action.time = clamp(time, 0, action.getClip().duration - 1e-4);
    }
    this.mixer.update(0);
  }
}

const GHOST = {
  transparent: true, depthWrite: false, uniforms: { strength: { value: 0 } },
  vertexShader: `
    #include <common>
    #include <skinning_pars_vertex>
    varying vec3 n; varying vec3 v;
    void main() {
      #include <beginnormal_vertex>
      #include <skinbase_vertex>
      #include <skinnormal_vertex>
      #include <defaultnormal_vertex>
      #include <begin_vertex>
      #include <skinning_vertex>
      #include <project_vertex>
      n = normalize(transformedNormal); v = normalize(-mvPosition.xyz);
    }`,
  fragmentShader: `
    varying vec3 n; varying vec3 v; uniform float strength;
    void main() {
      float edge = pow(1. - abs(dot(normalize(n), normalize(v))), 1.6);
      gl_FragColor = vec4(vec3(.32, .56, 1.), (.1 + edge * .75) * strength);
    }`,
};

/** The box of everything a model touches during a clip. */
export function room(actor, clip) {
  const box = new T.Box3(), v = new T.Vector3(), end = actor.actions[clip].getClip().duration;
  for (let i = 0; i <= 8; i++) {
    actor.pose([clip, end * i / 8]);
    actor.group.updateMatrixWorld(true);
    actor.root.traverse((o) => {
      if (!o.isMesh) return;
      const count = o.geometry.attributes.position.count, step = Math.max(1, count / 250 | 0);
      for (let k = 0; k < count; k += step) box.expandByPoint(o.getVertexPosition(k, v).applyMatrix4(o.matrixWorld));
    });
  }
  return box;
}

/** The surface that the blade sweeps, lit only just behind it. */
export function sweep(actor, clip, color, steps = 8) {
  const hand = actor.root.getObjectByName('hand_r') ?? actor.root.getObjectByName('handr');
  let blade;
  actor.root.traverse((o) => { if (o.isMesh && /1H_Sword/.test(o.name)) blade = o; });
  const v = new T.Vector3(), h = new T.Vector3();
  actor.pose([clip, 0]);
  actor.group.updateMatrixWorld(true);
  hand.getWorldPosition(h);
  let tip = 0, far = 0;
  for (let i = 0; i < blade.geometry.attributes.position.count; i++) {
    const d = blade.getVertexPosition(i, v).applyMatrix4(blade.matrixWorld).distanceTo(h);
    if (d > far) { far = d; tip = i; }
  }
  const end = actor.actions[clip].getClip().duration, count = Math.round(end * 24) * steps;
  const tips = [], place = [], time = [], side = [], index = [];
  for (let i = 0; i <= count; i++) {
    actor.pose([clip, end * i / count]);
    actor.group.updateMatrixWorld(true);
    hand.getWorldPosition(h);
    blade.getVertexPosition(tip, v).applyMatrix4(blade.matrixWorld);
    tips.push(v.clone());
    h.lerp(v, .42);
    place.push(...h.toArray(), ...v.toArray());
    time.push(i / steps, i / steps);
    side.push(0, 1);
    if (i) { const a = i * 2; index.push(a - 2, a - 1, a, a, a - 1, a + 1); }
  }
  const geometry = new T.BufferGeometry();
  geometry.setAttribute('position', new T.Float32BufferAttribute(place, 3));
  geometry.setAttribute('at', new T.Float32BufferAttribute(time, 1));
  geometry.setAttribute('side', new T.Float32BufferAttribute(side, 1));
  geometry.setIndex(index);
  const uniforms = { now: { value: 0 }, length: { value: 5 }, strength: { value: 1 }, color: { value: new T.Color(color) } };
  const mesh = new T.Mesh(geometry, new T.ShaderMaterial({
    uniforms, transparent: true, depthWrite: false, side: T.DoubleSide, blending: T.AdditiveBlending,
    vertexShader: 'attribute float at; attribute float side; varying float t; varying float s; void main(){ t=at; s=side; gl_Position=projectionMatrix*modelViewMatrix*vec4(position,1.); }',
    fragmentShader: `
      uniform float now; uniform float length; uniform float strength; uniform vec3 color; varying float t; varying float s;
      void main() {
        float old = (now - t) / length;
        if (old < 0. || old > 1.) discard;
        float a = pow(1. - old, 1.5);
        float line = smoothstep(.955, .985, s);
        gl_FragColor = vec4(mix(color, vec3(1., .86, .74), line * a * .7), (a * pow(s, 2.4) * .62 + line * (.25 + a)) * strength);
        #include <colorspace_fragment>
      }`,
  }));
  mesh.frustumCulled = false;
  // How far the tip moves from frame to frame, as the program measures it.
  const speed = [];
  for (let f = 0; f <= count / steps; f++) speed.push(f ? tips[f * steps].distanceTo(tips[(f - 1) * steps]) : 0);
  speed[0] = speed[1];
  return { mesh, uniforms, tips, speed };
}

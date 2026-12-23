// Turns model files of other formats into one GLB. Bundled apart, because it is needed only when a model is added.
import { LoadingManager, PropertyBinding } from 'three';
import { GLTFExporter } from 'three/addons/exporters/GLTFExporter.js';
import { FBXLoader } from 'three/addons/loaders/FBXLoader.js';

/**
 * The animations of the file that move something in it, under names that a person can tell apart.
 * Blender writes the skeleton's name before each one, and Mixamo calls every one the same.
 */
function moving(model, file) {
  const clips = model.animations.filter((clip) => clip.duration > 0
    && clip.tracks.some((track) => PropertyBinding.findNode(model, PropertyBinding.parseTrackName(track.name).nodeName)));
  const taken = new Set();
  for (const clip of clips) {
    const own = clip.name.split('|').at(-1).trim();
    const name = !own || /^(mixamo\.com|Take 001)$/i.test(own) ? file : own;
    let free = name;
    for (let n = 2; taken.has(free); n += 1) free = `${name} ${n}`;
    taken.add(free);
    clip.name = free;
  }
  return clips;
}

/** `data` is an ArrayBuffer with an FBX file, and `file` its name without the ending. */
export async function fbxToGlb(data, file) {
  const manager = new LoadingManager();
  // Pictures inside the file are read later than the model itself.
  const pictures = new Promise((resolve) => { manager.onLoad = resolve; });
  let waiting = false;
  manager.onStart = () => { waiting = true; };
  const model = new FBXLoader(manager).parse(data, '');
  let solid = false;
  model.traverse((node) => { solid ||= node.isMesh; });
  if (!solid) throw new Error('the file has no mesh');
  if (waiting) await Promise.race([pictures, new Promise((resolve) => setTimeout(resolve, 15000))]);
  model.traverse((node) => {
    // A picture that is not in the file cannot be written, and would stop the whole model.
    for (const material of [node.material].flat()) {
      if (!material) continue;
      for (const [name, value] of Object.entries(material)) {
        if (value?.isTexture && !(value.image?.width > 0)) material[name] = null;
      }
    }
  });
  const animations = moving(model, file);
  return new GLTFExporter().parseAsync(model, { binary: true, onlyVisible: false, animations });
}

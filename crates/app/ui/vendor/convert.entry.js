// Turns model files of other formats into one GLB. Bundled apart, because it is needed only when a model is added.
import { LoadingManager } from 'three';
import { GLTFExporter } from 'three/addons/exporters/GLTFExporter.js';
import { FBXLoader } from 'three/addons/loaders/FBXLoader.js';

/** `data` is an ArrayBuffer with an FBX file. */
export async function fbxToGlb(data) {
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
  model.animations = [];
  return new GLTFExporter().parseAsync(model, { binary: true, onlyVisible: false, animations: [] });
}

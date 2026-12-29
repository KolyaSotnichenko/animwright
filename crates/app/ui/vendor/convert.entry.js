// Turns model files of other formats into one GLB. Bundled apart, because it is needed only when a model is added.
import { LoadingManager, PropertyBinding, Texture } from 'three';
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

/** The kind of a picture by its first bytes, as the end of a file name. */
function kindOf(content) {
  // Text in a file that is written in words, bytes in one that is not.
  const start = typeof content === 'string' ? Uint8Array.from(atob(content.slice(0, 16)), (c) => c.charCodeAt(0)) : new Uint8Array(content, 0, Math.min(16, content.byteLength));
  const begins = (...bytes) => bytes.every((b, i) => b === null || start[i] === b);
  if (begins(0x89, 0x50, 0x4e, 0x47)) return 'png';
  if (begins(0xff, 0xd8, 0xff)) return 'jpg';
  if (begins(0x42, 0x4d)) return 'bmp';
  if (begins(0x52, 0x49, 0x46, 0x46, null, null, null, null, 0x57, 0x45, 0x42, 0x50)) return 'webp';
  if (begins(0x49, 0x49, 0x2a, 0) || begins(0x4d, 0x4d, 0, 0x2a)) return 'tif';
  return null;
}

/** For a texture whose picture is not in the file: an empty one that says where to look. */
function outside(node, video, image) {
  if (typeof image === 'string' && /^(blob|data):/.test(image)) return null;
  // The way from the FBX first, and then where its maker had it.
  const names = [video?.RelativeFilename, node.RelativeFilename, video?.Filename, node.FileName].filter(Boolean);
  const texture = new Texture();
  texture.userData.names = [...new Set(names)];
  return texture;
}

const PICTURES = { png: 'image/png', jpg: 'image/jpeg', bmp: 'image/bmp', webp: 'image/webp', tif: 'image/tiff' };

async function decoded(bytes) {
  const image = new Image();
  const url = URL.createObjectURL(new Blob([bytes], { type: PICTURES[kindOf(bytes)] ?? '' }));
  try {
    image.src = url;
    await image.decode();
    return image;
  } catch {
    return null;
  } finally {
    URL.revokeObjectURL(url);
  }
}

const baseName = (name) => name.split(/[\\/]/).at(-1);

/**
 * Puts the pictures into the textures that the model uses. `fetch` takes the names by which the FBX
 * knows a file, and answers `{ bytes, looked }`, without bytes when there is no such file. Returns
 * those that could not be had, and takes them off the model: what has no picture cannot be written.
 */
async function textured(model, fetch) {
  const uses = [];
  model.traverse((node) => {
    for (const material of [node.material].flat()) {
      for (const [slot, texture] of Object.entries(material ?? {})) if (texture?.isTexture) uses.push({ material, slot, texture });
    }
  });
  const missing = [];
  for (const texture of new Set(uses.map((use) => use.texture))) {
    const { names } = texture.userData;
    delete texture.userData.names;
    if (names) {
      const { bytes, looked } = names.length ? await fetch(names) : { looked: [] };
      const image = bytes && await decoded(bytes);
      if (image) {
        texture.image = image;
        texture.needsUpdate = true;
      } else missing.push({ name: baseName(names[0] ?? texture.name), looked, unreadable: !!bytes });
    } else if (!(texture.image?.width > 0)) missing.push({ name: texture.name, looked: [], unreadable: true });
  }
  for (const { material, slot, texture } of uses) if (!(texture.image?.width > 0)) material[slot] = null;
  return missing.filter((one, i) => missing.findIndex((other) => other.name === one.name) === i);
}

/**
 * `data` is an ArrayBuffer with an FBX file, and `file` its name without the ending. `fetch` reads the
 * pictures beside it. Returns the GLB, the pictures that are missing, and whether the file holds only
 * motion, without a model.
 */
export async function fbxToGlb(data, file, fetch) {
  const manager = new LoadingManager();
  Object.assign(manager, { kindOf, outside });
  // Pictures inside the file are read later than the model itself.
  const pictures = new Promise((resolve) => { manager.onLoad = resolve; });
  let waiting = false;
  manager.onStart = () => { waiting = true; };
  const model = new FBXLoader(manager).parse(data, '');
  let solid = false;
  model.traverse((node) => { solid ||= node.isMesh; });
  const animations = moving(model, file);
  if (!solid && !animations.length) throw new Error('the file has no mesh');
  if (waiting) await Promise.race([pictures, new Promise((resolve) => setTimeout(resolve, 15000))]);
  const missing = await textured(model, fetch);
  const glb = await new GLTFExporter().parseAsync(model, { binary: true, onlyVisible: false, animations });
  return { glb, missing, motion: !solid };
}

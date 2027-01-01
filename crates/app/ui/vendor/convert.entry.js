// Turns model files of other formats into one GLB. Bundled apart, because it is needed only when a model is added.
import { Color, LinearSRGBColorSpace, LoadingManager, PropertyBinding, SRGBColorSpace, Texture } from 'three';
import { GLTFExporter } from 'three/addons/exporters/GLTFExporter.js';
import { FBXLoader } from 'three/addons/loaders/FBXLoader.js';
import { TGALoader } from 'three/addons/loaders/TGALoader.js';

/** Names that programs give an animation which nobody has named. The program has the same list. */
const UNNAMED = /^(|scene|default( take)?|take ?\d+|mixamo\.com|unreal take|layer ?\d*|animstack.*)$/i;

/**
 * The animations of the file that move something in it, under names that a person can tell apart.
 * Blender writes the skeleton's name before each one. One that nobody has named is called after the
 * file. The names of a file with motion and no model are left as they are: the program names those.
 */
function moving(model, file, solid) {
  const clips = model.animations.filter((clip) => clip.duration > 0
    && clip.tracks.some((track) => PropertyBinding.findNode(model, PropertyBinding.parseTrackName(track.name).nodeName)));
  const taken = new Set();
  for (const [i, clip] of clips.entries()) {
    const own = clip.name.split('|').at(-1).trim();
    let name = own;
    if (solid && UNNAMED.test(own)) name = clips.length > 1 ? `${file}: ${own || i + 1}` : file;
    let free = name;
    for (let n = 2; taken.has(free); n += 1) free = `${name} ${n}`;
    taken.add(free);
    clip.name = free;
  }
  return clips;
}

/**
 * The loader takes these signs out of names, which three.js needs for itself to name tracks, and
 * puts "_" for a space: "upperarm.l" would become "upperarml". Each such sign is kept as a sign
 * that names do not have, until the tracks know their nodes by other means.
 */
const RESERVED = '[]./:';
const kept = (name) => name.replace(/[[\]./:]/g, (sign) => String.fromCharCode(0xe000 + RESERVED.indexOf(sign)));
const given = (name) => name.replace(/[\ue000-\ue004]/g, (sign) => RESERVED[sign.charCodeAt(0) - 0xe000]);

function parsed(manager, data) {
  const sanitize = PropertyBinding.sanitizeNodeName;
  PropertyBinding.sanitizeNodeName = kept;
  try {
    return new FBXLoader(manager).parse(data, '');
  } finally {
    PropertyBinding.sanitizeNodeName = sanitize;
  }
}

/**
 * The loader makes a bone anew for each mesh whose skin has it, one inside the other: a model of six
 * meshes would have six skeletons. Every skin gets the outermost one, which holds the others.
 */
function oneSkeleton(model) {
  const first = new Map();
  const again = [];
  // A parent comes before its children.
  model.traverse((node) => {
    if (!node.isBone || node.ID === undefined) return;
    if (!first.has(node.ID)) first.set(node.ID, node);
    else again.push(node);
  });
  model.traverse((node) => {
    if (node.isSkinnedMesh) node.skeleton.bones = node.skeleton.bones.map((bone) => first.get(bone.ID) ?? bone);
  });
  for (const copy of again) {
    // A copy stands where the bone does, so what hangs from it can hang from the bone.
    for (const child of [...copy.children]) first.get(copy.ID).add(child);
    copy.removeFromParent();
  }
}

/**
 * Gives every node the name that it has in the file. Tracks find their node by its number instead,
 * which the writer of the GLB takes as well.
 */
function named(model) {
  for (const clip of model.animations) {
    for (const track of clip.tracks) {
      const { nodeName } = PropertyBinding.parseTrackName(track.name);
      const node = PropertyBinding.findNode(model, nodeName);
      if (node) track.name = node.uuid + track.name.slice(nodeName.length);
    }
  }
  model.traverse((node) => {
    node.name = given(node.name);
    // Only for the loader's own use, and it would be written into the GLB.
    delete node.userData.originalName;
  });
}

/**
 * The colours of a material. An FBX gives them as they are seen, but Blender writes the numbers that
 * light is counted with. "Diffuse" is the colour times "DiffuseFactor", a number that programs leave
 * at 0.8 and others pass by, so the colour itself is taken where it is given.
 */
function colours(node, parameters, tree) {
  const linear = /Blender/i.test(JSON.stringify([tree.Creator, tree.FBXHeaderExtension?.Creator]));
  const space = linear ? LinearSRGBColorSpace : SRGBColorSpace;
  const read = (own, old) => {
    const given = own?.type?.startsWith('Color') ? own : old ?? own;
    return given?.value && new Color().setRGB(...given.value.map(Number), space);
  };
  const color = read(node.DiffuseColor, node.Diffuse);
  if (color) parameters.color = color;
  const emissive = read(node.EmissiveColor, node.Emissive);
  if (emissive) parameters.emissive = emissive;
}

/** Bytes of a picture inside the file, which is text in a file that is written in words. */
const bytesOf = (content) => (typeof content === 'string' ? Uint8Array.from(atob(content), (c) => c.charCodeAt(0)) : new Uint8Array(content));

/** TGA has no first bytes to tell it by. Newer files end with these words. */
const FOOTER = 'TRUEVISION-XFILE.';
const signed = (bytes) => String.fromCharCode(...bytes.subarray(-FOOTER.length - 1, -1)) === FOOTER;

/** Whether the header is one of a TGA picture that can be decoded whole. */
function sane(bytes) {
  if (bytes.length < 19) return false;
  const [id, map, type] = bytes;
  const two = (at) => bytes[at] + 256 * bytes[at + 1];
  const [colors, width, height, depth] = [two(5), two(12), two(14), bytes[16]];
  const indexed = type === 1 || type === 9;
  if (![1, 2, 3, 9, 10, 11].includes(type) || map !== (indexed ? 1 : 0) || (indexed && (colors > 256 || bytes[7] !== 24 || depth !== 8))) return false;
  if (![8, 16, 24, 32].includes(depth) || !width || !height || width > 16384 || height > 16384) return false;
  const start = 18 + id + (indexed ? colors * 3 : 0);
  // A run of one colour takes less room than its pixels, but never less than one in 128 of them.
  const least = type < 9 ? width * height * depth / 8 : width * height / 128;
  return bytes.length >= start + least;
}

/** The kind of a picture by its first bytes, as the end of a file name. TGA is told by its last ones. */
function kindOf(content) {
  // Text in a file that is written in words, bytes in one that is not.
  const start = typeof content === 'string' ? Uint8Array.from(atob(content.slice(0, 16)), (c) => c.charCodeAt(0)) : new Uint8Array(content, 0, Math.min(16, content.byteLength));
  const begins = (...bytes) => bytes.every((b, i) => b === null || start[i] === b);
  if (begins(0x89, 0x50, 0x4e, 0x47)) return 'png';
  if (begins(0xff, 0xd8, 0xff)) return 'jpg';
  if (begins(0x42, 0x4d)) return 'bmp';
  if (begins(0x52, 0x49, 0x46, 0x46, null, null, null, null, 0x57, 0x45, 0x42, 0x50)) return 'webp';
  if (begins(0x49, 0x49, 0x2a, 0) || begins(0x4d, 0x4d, 0, 0x2a)) return 'tif';
  const end = typeof content === 'string' ? bytesOf(content.slice(-28)) : new Uint8Array(content);
  return signed(end) ? 'tga' : null;
}

/**
 * For a texture whose picture the loader of three.js does not read: an empty one that keeps a TGA
 * picture from inside the file, or says where to look.
 */
function outside(node, video, image, pictures) {
  if (typeof image === 'string' && /^(blob|data):/.test(image)) return null;
  // The way from the FBX first, and then where its maker had it.
  const names = [video?.RelativeFilename, node.RelativeFilename, video?.Filename, node.FileName].filter(Boolean);
  const texture = new Texture();
  if (pictures.has(image)) texture.userData.tga = pictures.get(image);
  texture.userData.names = [...new Set(names)];
  // Something is in the file, and it is of a kind that nothing here reads.
  texture.userData.inside = video?.Content?.length > 0 || video?.Content?.byteLength > 0;
  return texture;
}

const PICTURES = { png: 'image/png', jpg: 'image/jpeg', bmp: 'image/bmp', webp: 'image/webp', tif: 'image/tiff' };

/** A TGA picture drawn, or null. Without `alpha` it is opaque: a canvas would lose colour under what is clear. */
function targa(bytes, alpha) {
  if (!sane(bytes)) return null;
  try {
    const { data, width, height } = new TGALoader().parse(bytes.slice().buffer);
    if (!alpha) for (let i = 3; i < data.length; i += 4) data[i] = 255;
    const canvas = document.createElement('canvas');
    Object.assign(canvas, { width, height });
    canvas.getContext('2d').putImageData(new ImageData(new Uint8ClampedArray(data.buffer), width, height), 0, 0);
    return canvas;
  } catch {
    return null;
  }
}

async function decoded(bytes, name, alpha) {
  const kind = kindOf(bytes);
  // By the ending or by the words at the end, and then only with a sound header.
  if (kind === 'tga' || (!kind && /\.tga$/i.test(name))) return targa(new Uint8Array(bytes), alpha);
  const image = new Image();
  const url = URL.createObjectURL(new Blob([bytes], { type: PICTURES[kind] ?? '' }));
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
    const { names, tga, inside } = texture.userData;
    delete texture.userData.names;
    delete texture.userData.tga;
    delete texture.userData.inside;
    if (names) {
      // Whether anything is seen through it.
      const alpha = uses.some((use) => use.texture === texture && (use.material.transparent || use.material.alphaTest > 0 || use.slot === 'alphaMap'));
      let image = tga && targa(bytesOf(tga), alpha);
      let found = {};
      if (!image) {
        found = names.length ? await fetch(names) : { looked: [] };
        image = found.bytes && await decoded(found.bytes, baseName(names[0] ?? ''), alpha);
      }
      if (image) {
        texture.image = image;
        texture.needsUpdate = true;
      } else missing.push({ name: baseName(names[0] ?? texture.name), looked: found.looked ?? [], unreadable: !!found.bytes || inside });
    } else if (!(texture.image?.width > 0)) missing.push({ name: texture.name, looked: [], unreadable: true });
  }
  for (const { material, slot, texture } of uses) {
    if (!(texture.image?.width > 0)) material[slot] = null;
    // A picture takes the place of the colour. What the file still says there does not tint it.
    else if (slot === 'map') material.color?.setRGB(1, 1, 1);
  }
  return missing.filter((one, i) => missing.findIndex((other) => other.name === one.name) === i);
}

/**
 * `data` is an ArrayBuffer with an FBX file, and `file` its name without the ending. `fetch` reads the
 * pictures beside it. Returns the GLB, the pictures that are missing, and whether the file holds only
 * motion, without a model.
 */
export async function fbxToGlb(data, file, fetch) {
  const manager = new LoadingManager();
  // TGA pictures inside the file, under the names that the loader carries instead of them.
  const targas = new Map();
  Object.assign(manager, {
    kindOf,
    colours,
    outside: (node, video, image) => outside(node, video, image, targas),
    targa: (content) => {
      const key = `tga:${targas.size}`;
      targas.set(key, content);
      return key;
    },
  });
  // Pictures inside the file are read later than the model itself.
  const pictures = new Promise((resolve) => { manager.onLoad = resolve; });
  let waiting = false;
  manager.onStart = () => { waiting = true; };
  const model = parsed(manager, data);
  oneSkeleton(model);
  let solid = false;
  model.traverse((node) => { solid ||= node.isMesh; });
  const animations = moving(model, file, solid);
  named(model);
  if (!solid && !animations.length) throw new Error('the file has no mesh');
  if (waiting) await Promise.race([pictures, new Promise((resolve) => setTimeout(resolve, 15000))]);
  const missing = await textured(model, fetch);
  const glb = await new GLTFExporter().parseAsync(model, { binary: true, onlyVisible: false, animations });
  return { glb, missing, motion: !solid };
}

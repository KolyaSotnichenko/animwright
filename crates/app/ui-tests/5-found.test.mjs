// What was found wrong by hand: face names on objects, pictures and motion of FBX files, and what the
// window says while it has not yet looked.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { deflateSync, inflateSync } from 'node:zlib';
import { CLI, HERE, REPO, scenario } from './lib.mjs';

// ---- Files ----

const json = (glb) => JSON.parse(glb.subarray(20, 20 + glb.readUInt32LE(12)).toString());

const CRC = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let i = 0; i < 8; i++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
const crc = (bytes) => (bytes.reduce((c, b) => CRC[(c ^ b) & 255] ^ (c >>> 8), 0xffffffff) ^ 0xffffffff) >>> 0;

const RED = [255, 0, 0];

/** A picture of rows of `[r, g, b]`, the top row first. A red one of 2 by 2 when none is given. */
function png(rows = [[RED, RED], [RED, RED]]) {
  const chunk = (name, data) => {
    const body = Buffer.concat([Buffer.from(name), data]);
    const out = Buffer.alloc(body.length + 8);
    out.writeUInt32BE(data.length, 0);
    body.copy(out, 4);
    out.writeUInt32BE(crc(body), body.length + 4);
    return out;
  };
  const header = Buffer.from([0, 0, 0, rows[0].length, 0, 0, 0, rows.length, 8, 2, 0, 0, 0]);
  const lines = rows.flatMap((row) => [0, ...row.flat()]);
  return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 13, 10, 26, 10]), chunk('IHDR', header),
    chunk('IDAT', deflateSync(Buffer.from(lines))), chunk('IEND', Buffer.alloc(0))]);
}

/**
 * The same picture as a TGA file. It starts with the bottom row unless `top`. `rle` writes runs of one
 * colour as one, `alpha` adds a fourth byte, and `footer` the words that newer files end with.
 */
function tga(rows, { rle = false, top = false, alpha = null, footer = false } = {}) {
  const depth = alpha === null ? 24 : 32;
  const header = Buffer.alloc(18);
  header[2] = rle ? 10 : 2;
  header.writeUInt16LE(rows[0].length, 12);
  header.writeUInt16LE(rows.length, 14);
  header[16] = depth;
  header[17] = (top ? 0x20 : 0) | (alpha === null ? 0 : 8);
  const pixel = ([r, g, b]) => (alpha === null ? [b, g, r] : [b, g, r, alpha]);
  const body = (top ? rows : [...rows].reverse()).flatMap((row) => {
    if (!rle) return row.flatMap(pixel);
    const out = [];
    for (let i = 0, n = 1; i < row.length; i += n) {
      for (n = 1; i + n < row.length && String(row[i + n]) === String(row[i]); n++);
      out.push((n > 1 ? 0x80 : 0) | (n - 1), ...pixel(row[i]));
    }
    return out;
  });
  const end = footer ? Buffer.concat([Buffer.alloc(8), Buffer.from('TRUEVISION-XFILE.\0')]) : Buffer.alloc(0);
  return Buffer.concat([header, Buffer.from(body), end]);
}

/** The rows of `[r, g, b]` of a PNG of 8 bits, with or without alpha. */
function rows(bytes) {
  const data = [];
  let width = 0;
  let channels = 0;
  for (let at = 8; at < bytes.length; at += bytes.readUInt32BE(at) + 12) {
    const body = bytes.subarray(at + 8, at + 8 + bytes.readUInt32BE(at));
    const name = bytes.toString('latin1', at + 4, at + 8);
    if (name === 'IHDR') [width, channels] = [body.readUInt32BE(0), body[9] === 6 ? 4 : 3];
    if (name === 'IDAT') data.push(body);
  }
  const lines = inflateSync(Buffer.concat(data));
  const long = width * channels;
  const out = [];
  let above = new Array(long).fill(0);
  for (let at = 0; at < lines.length; at += long + 1) {
    const line = [];
    for (let i = 0; i < long; i++) {
      const [a, b, c] = [line[i - channels] ?? 0, above[i], above[i - channels] ?? 0];
      const paeth = [a, b, c].reduce((best, v) => (Math.abs(a + b - c - v) < Math.abs(a + b - c - best) ? v : best));
      line.push((lines[at + 1 + i] + [0, a, b, (a + b) >> 1, paeth][lines[at]]) & 255);
    }
    above = line;
    out.push(Array.from({ length: width }, (_, x) => line.slice(x * channels, x * channels + 3)));
  }
  return out;
}

const list = (name, values) => `${name}: *${values.length} {\n\t\t\ta: ${values.join(',')}\n\t\t}`;
// The loader tells a file written in words from others by some of its first letters, so those are all alike.
const fbx = (objects, connections) => `; FBX 7.4.0 project file
; ${'-'.repeat(300)}
FBXHeaderExtension:  {
\tFBXVersion: 7400
}
Objects:  {
${objects.join('\n')}
}
Connections:  {
${connections.map((c) => `\tC: ${c}`).join('\n')}
}
`;

/**
 * A box of one metre with one picture. `inside` is put into the file, and `named` is what the file
 * says its way from the FBX is.
 */
function box({ named = null, inside = null, material = {}, creator = null }) {
  const corners = [-50, 0, -50, 50, 0, -50, 50, 100, -50, -50, 100, -50, -50, 0, 50, 50, 0, 50, 50, 100, 50, -50, 100, 50];
  const faces = [[0, 3, 2, 1], [4, 5, 6, 7], [0, 1, 5, 4], [3, 7, 6, 2], [1, 2, 6, 5], [0, 4, 7, 3]];
  const indices = faces.flatMap(([a, b, c, d]) => [a, b, c, -d - 1]);
  const uv = faces.flatMap(() => [0, 0, 1, 0, 1, 1, 0, 1]);
  const objects = [
    `\tGeometry: 100, "Geometry::", "Mesh" {
\t\t${list('Vertices', corners)}
\t\t${list('PolygonVertexIndex', indices)}
\t\tLayerElementUV: 0 {
\t\t\tMappingInformationType: "ByPolygonVertex"
\t\t\tReferenceInformationType: "Direct"
\t\t\t${list('UV', uv)}
\t\t}
\t\tLayerElementMaterial: 0 {
\t\t\tMappingInformationType: "AllSame"
\t\t\tReferenceInformationType: "IndexToDirect"
\t\t\tMaterials: *1 {
\t\t\t\ta: 0
\t\t\t}
\t\t}
\t}`,
    '\tModel: 200, "Model::Box", "Mesh" {\n\t}',
    `\tMaterial: 300, "Material::Skin", "" {
\t\tShadingModel: "phong"
\t\tProperties70:  {
${Object.entries(material).map(([name, value]) => (Array.isArray(value)
    ? `\t\t\tP: "${name}", "${name === 'Diffuse' ? 'Vector3D' : 'Color'}", "", "A",${value.join(',')}`
    : `\t\t\tP: "${name}", "Number", "", "A",${value}`)).join('\n')}
\t\t}
\t}`,
  ];
  if (named) objects.push(
    `\tTexture: 400, "Texture::Colour", "" {
\t\tFileName: "C:\\art\\${named.split('\\').at(-1)}"
\t\tRelativeFilename: "${named}"
\t}`,
    `\tVideo: 500, "Video::Colour", "Clip" {
\t\tFilename: "C:\\art\\${named.split('\\').at(-1)}"
\t\tRelativeFilename: "${named}"
${inside ? `\t\tContent: ,\n\t\t"${inside.toString('base64')}"\n` : ''}\t}`,
  );
  const picture = named ? ['"OP",400,300, "DiffuseColor"', '"OO",500,400'] : [];
  const text = fbx(objects, ['"OO",200,0', '"OO",100,200', '"OO",300,200', ...picture]);
  return creator ? text.replace('FBXVersion: 7400', `FBXVersion: 7400\n\tCreator: "${creator}"`) : text;
}

/** The bones of a four-legged walker, Z up: name, the bone above, and the place beside it in centimetres. */
const WALKER = [
  ['body', 'Armature', [0, 0, 80]], ['neck', 'body', [0, -60, 20]], ['head', 'neck', [0, -20, 20]],
  ...[['front_l', 30, -50], ['front_r', -30, -50], ['back_l', 30, 50], ['back_r', -30, 50]].flatMap(([leg, x, y]) => [
    [`leg_${leg}`, 'body', [x, y, -5]], [`shin_${leg}`, `leg_${leg}`, [0, 5, -35]], [`foot_${leg}`, `shin_${leg}`, [0, -5, -35]],
  ]),
];

/**
 * A file whose up is Z, with an armature turned half way round, as Blender writes it: with the body
 * as one skinned mesh beside the armature, or with the armature and its animation only.
 */
function walker({ mesh }) {
  const id = new Map(WALKER.map(([name], i) => [name, 1001 + i]).concat([['Armature', 1000]]));
  // Where each bone stands: the armature turns x and y round.
  const at = new Map([['Armature', [0, 0, 0]]]);
  for (const [name, above, [x, y, z]] of WALKER) at.set(name, at.get(above).map((v, k) => v + [-x, -y, z][k]));
  const model = (name, type, key, value) => `\tModel: ${id.get(name)}, "Model::${name}", "${type}" {
\t\tProperties70:  {
\t\t\tP: "${key}", "${key}", "", "A",${value.join(',')}
\t\t}
\t}`;
  const objects = [model('Armature', 'Null', 'Lcl Rotation', [0, 0, 180]), ...WALKER.map(([name, , place]) => model(name, 'LimbNode', 'Lcl Translation', place))];
  const connections = ['"OO",1000,0', ...WALKER.map(([name, above]) => `"OO",${id.get(name)},${id.get(above)}`)];
  if (mesh) {
    const sides = [[0, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
    const corners = WALKER.flatMap(([name]) => Array.from({ length: 8 }, (_, c) => at.get(name).map((v, k) => v + ((c >> k) & 1 ? 8 : -8))));
    const indices = WALKER.flatMap((_, b) => sides.flatMap(([a, c, d, e]) => [b * 8 + a, b * 8 + c, b * 8 + d, -(b * 8 + e) - 1]));
    objects.push(`\tGeometry: 100, "Geometry::", "Mesh" {
\t\t${list('Vertices', corners.flat())}
\t\t${list('PolygonVertexIndex', indices)}
\t}`, '\tModel: 200, "Model::Hide", "Mesh" {\n\t}', '\tDeformer: 300, "Deformer::", "Skin" {\n\t}');
    connections.push('"OO",200,0', '"OO",100,200', '"OO",300,100');
    WALKER.forEach(([name], b) => {
      const [x, y, z] = at.get(name);
      // Under the armature every bone is turned as it is.
      objects.push(`\tDeformer: ${400 + b}, "SubDeformer::", "Cluster" {
\t\t${list('Indexes', Array.from({ length: 8 }, (_, c) => b * 8 + c))}
\t\t${list('Weights', Array(8).fill(1))}
\t\t${list('Transform', [-1, 0, 0, 0, 0, -1, 0, 0, 0, 0, 1, 0, x, y, -z, 1])}
\t\t${list('TransformLink', [-1, 0, 0, 0, 0, -1, 0, 0, 0, 0, 1, 0, x, y, z, 1])}
\t}`);
      connections.push(`"OO",${400 + b},300`, `"OO",${id.get(name)},${400 + b}`);
    });
  }
  const second = 46186158000;
  objects.push('\tAnimationStack: 10, "AnimStack::Scene", "" {\n\t}', '\tAnimationLayer: 11, "AnimLayer::Base", "" {\n\t}');
  connections.push('"OO",11,10');
  // The armature is keyed where it stands, the neck bows and the body bobs.
  const tracks = [['Armature', 'Lcl Rotation', [0, 0, 180], [0, 0, 180]], ['neck', 'Lcl Rotation', [0, 0, 0], [40, 0, 0]], ['body', 'Lcl Translation', [0, 0, 80], [0, 0, 70]]];
  tracks.forEach(([name, key, from, to], t) => {
    const node = 20 + t * 10;
    objects.push(`\tAnimationCurveNode: ${node}, "AnimCurveNode::${key.includes('Rotation') ? 'R' : 'T'}", "" {\n\t}`);
    connections.push(`"OO",${node},11`, `"OP",${node},${id.get(name)}, "${key}"`);
    ['X', 'Y', 'Z'].forEach((axis, i) => {
      objects.push(`\tAnimationCurve: ${node + 1 + i}, "AnimCurve::", "" {
\t\t${list('KeyTime', [0, second])}
\t\t${list('KeyValueFloat', [from[i], to[i]])}
\t}`);
      connections.push(`"OP",${node + 1 + i},${node}, "d|${axis}"`);
    });
  });
  return fbx(objects, connections).replace('Objects:', `GlobalSettings:  {
\tProperties70:  {
\t\tP: "UpAxis", "int", "Integer", "",2
\t\tP: "UnitScaleFactor", "double", "Number", "",1
\t}
}
Objects:`);
}

/** The skeleton of the knight, with every name changed by `name`, and one turn of an arm. No model. */
function motion(name = (n) => n) {
  const { nodes } = json(readFileSync(join(REPO, 'examples/knight/Knight.glb')));
  const bones = nodes.map((node, i) => ({ node, i })).filter(({ node }) => node.mesh === undefined);
  const objects = bones.map(({ node, i }) => `\tModel: ${1000 + i}, "Model::${name(node.name)}", "LimbNode" {
\t\tProperties70:  {
\t\t\tP: "Lcl Translation", "Lcl Translation", "", "A",${(node.translation ?? [0, 0, 0]).map((v) => v * 100).join(',')}
\t\t}
\t}`);
  const of = new Set(bones.map((b) => b.i));
  const connections = bones.map(({ i }) => {
    const parent = nodes.findIndex((n) => n.children?.includes(i));
    return `"OO",${1000 + i},${of.has(parent) ? 1000 + parent : 0}`;
  });
  const arm = bones.find(({ node }) => node.name === 'upperarm.l').i;
  const second = 46186158000;
  objects.push('\tAnimationStack: 10, "AnimStack::Wave", "" {\n\t}', '\tAnimationLayer: 11, "AnimLayer::Base", "" {\n\t}',
    '\tAnimationCurveNode: 12, "AnimCurveNode::R", "" {\n\t}');
  ['X', 'Y', 'Z'].forEach((axis, i) => objects.push(`\tAnimationCurve: ${20 + i}, "AnimCurve::", "" {
\t\t${list('KeyTime', [0, second])}
\t\t${list('KeyValueFloat', axis === 'Z' ? [0, 90] : [0, 0])}
\t}`));
  connections.push('"OO",11,10', '"OO",12,11', `"OP",12,${1000 + arm}, "Lcl Rotation"`, ...['X', 'Y', 'Z'].map((axis, i) => `"OP",${20 + i},12, "d|${axis}"`));
  return fbx(objects, connections);
}

/** A skeleton with one box of skin at every joint, each joint under the one before it. */
function skinned(names) {
  const at = names.map((_, i) => [0, i * 0.4, i * 0.1]);
  const views = [];
  const accessors = [];
  const chunks = [];
  let size = 0;
  const add = (array, componentType, type, count, bounds) => {
    const bytes = Buffer.from(array.buffer);
    views.push({ buffer: 0, byteOffset: size, byteLength: bytes.length });
    chunks.push(bytes, Buffer.alloc((4 - (bytes.length % 4)) % 4));
    size += bytes.length + chunks.at(-1).length;
    return accessors.push({ bufferView: views.length - 1, componentType, type, count, ...bounds }) - 1;
  };
  const corners = at.flatMap(([x, y, z]) => Array.from({ length: 8 }, (_, c) => [x + (c & 1 ? 0.1 : -0.1), y + (c & 2 ? 0.1 : -0.1), z + (c & 4 ? 0.1 : -0.1)]));
  const faces = [[0, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
  const triangles = at.flatMap((_, j) => faces.flatMap((f) => [0, 1, 2, 0, 2, 3].map((i) => j * 8 + f[i])));
  const count = corners.length;
  const range = (pick) => [0, 1, 2].map((k) => pick(...corners.map((p) => Math.fround(p[k]))));
  const attributes = {
    POSITION: add(new Float32Array(corners.flat()), 5126, 'VEC3', count, { min: range(Math.min), max: range(Math.max) }),
    JOINTS_0: add(new Uint8Array(corners.flatMap((_, v) => [Math.floor(v / 8), 0, 0, 0])), 5121, 'VEC4', count),
    WEIGHTS_0: add(new Float32Array(corners.flatMap(() => [1, 0, 0, 0])), 5126, 'VEC4', count),
  };
  const indices = add(new Uint16Array(triangles), 5123, 'SCALAR', triangles.length);
  const inverse = add(new Float32Array(at.flatMap(([x, y, z]) => [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, -x, -y, -z, 1])), 5126, 'MAT4', at.length);
  const nodes = names.map((name, i) => ({
    name,
    translation: at[i].map((v, k) => v - (at[i - 1]?.[k] ?? 0)),
    ...(i + 1 < names.length && { children: [i + 1] }),
  }));
  nodes.push({ name: 'Skin', mesh: 0, skin: 0 });
  const bin = Buffer.concat(chunks);
  let text = Buffer.from(JSON.stringify({
    asset: { version: '2.0' }, scene: 0, scenes: [{ nodes: [0, names.length] }], nodes,
    skins: [{ joints: names.map((_, i) => i), inverseBindMatrices: inverse }],
    meshes: [{ primitives: [{ attributes, indices }] }], accessors, bufferViews: views, buffers: [{ byteLength: bin.length }],
  }));
  text = Buffer.concat([text, Buffer.alloc((4 - (text.length % 4)) % 4, ' ')]);
  const word = (n) => { const b = Buffer.alloc(4); b.writeUInt32LE(n); return b; };
  return Buffer.concat([Buffer.from('glTF'), word(2), word(28 + text.length + bin.length), word(text.length), Buffer.from('JSON'), text,
    word(bin.length), Buffer.from('BIN\0'), bin]);
}

// ---- The window ----

const settled = () => !document.querySelector('#model').hidden && !document.querySelector('#model .working')
  && !!document.querySelector('#model aside .buttons.end');

async function dropped(window, path) {
  await window.drop(path);
  await window.until('the screen of the new model', settled);
  return window.text('#model aside');
}

async function cancel(window) {
  await window.click('Cancel', '#model');
  await window.launchScreen();
}

/** Answers the question "What is it?". */
async function is(window, kind) {
  await window.until(`the answer "${kind}"`, (label) => {
    const answer = [...document.querySelectorAll('#model aside button.version')].find((b) => b.innerText.startsWith(label));
    answer?.click();
    return !!answer;
  }, kind);
  await window.until('what the program says about it', settled);
}

const create = () => [...document.querySelectorAll('#model button')].some((b) => b.innerText === 'Create' && !b.disabled);

async function created(window, name) {
  await window.click('Create', '#model');
  await window.until('the new character', (title) => !document.querySelector('#work').hidden
    && document.querySelector('#title').innerText === title, name);
}

/** Notes every text of the model screen from now on, however short it was there. */
const record = (window) => window.run(() => {
  window.__seen = [];
  new MutationObserver(() => window.__seen.push(document.querySelector('#model').innerText))
    .observe(document.querySelector('#model'), { subtree: true, childList: true, characterData: true });
});
const seen = (window, words) => window.run((w) => window.__seen.some((text) => text.includes(w)), words);

const piece = (window, name) => window.until(`the piece "${name}"`, (n) => {
  const button = [...document.querySelectorAll('#model button.piece')].find((b) => b.getAttribute('aria-label').startsWith(`${n},`));
  button?.click();
  return !!button;
}, name);

scenario('an object with a bone called Jaw gets a moving part and opens', (sandbox) => {
  const press = join(sandbox.root, 'press.glb');
  writeFileSync(press, skinned(['Machine', 'Carriage', 'Jaw']));
  return { press };
}, async (window, box, { press }) => {
  await window.launchScreen();
  await dropped(window, press);
  await window.click('Object', '#model');
  await window.until('the parts of the press', () => !document.querySelector('#model .working') && !!document.querySelector('#model button.piece'));
  // Another piece than the jaw gets the motion, so that the jaw stays a node that no part has taken.
  await piece(window, 'Carriage');
  await window.click('Slides', '#model');
  await window.until('an answer about the motion', () => !document.querySelector('#model .working') && !document.querySelector('#model .busy'));
  assert.ok(await window.run(create), await window.text('#model aside'));
  await window.clean();
  await created(window, 'press');
  await window.clean();
});

scenario('choosing a piece checks nothing again, and nothing is said before it is known', (sandbox) => (
  { fridge: join(sandbox.example('fridge'), 'Fridge.glb') }
), async (window, box, { fridge }) => {
  await window.launchScreen();
  await dropped(window, fridge);
  await record(window);
  await is(window, 'Object');
  assert.equal(await seen(window, 'one solid piece'), false, 'said before the answer');
  await record(window);
  await piece(window, 'doorFridge');
  await window.until('its motion', () => !!document.querySelector('#model .motion'));
  await piece(window, 'doorFridge');
  await window.until('no piece chosen', () => !document.querySelector('#model .motion'));
  assert.equal(await seen(window, 'Checking'), false);
  await window.clean();
});

scenario('the front that was chosen stays when the kind changes', (sandbox) => (
  { wolf: join(sandbox.example('wolf'), 'Wolf.glb') }
), async (window, box, { wolf }) => {
  await window.launchScreen();
  await dropped(window, wolf);
  await window.click('Turn the model', '#model');
  await window.until('the turned wolf', settled);
  await window.click('Object', '#model');
  await window.until('the wolf as an object', settled);
  await created(window, 'Wolf');
  assert.match(readFileSync(join(box.env.HOME, 'Animwright/Wolf/character.toml'), 'utf8'), /forward = "\+x"/);
  await window.clean();
});

/** The pictures that the GLB of a made character holds. */
const pictures = (box, name) => json(readFileSync(join(box.env.HOME, 'Animwright', name, `${name}.glb`))).images ?? [];

scenario('the pictures of an FBX come along from inside it and from beside it', (sandbox) => {
  const at = (name, text) => {
    const path = join(sandbox.root, name);
    writeFileSync(path, text);
    return path;
  };
  mkdirSync(join(sandbox.root, 'textures'));
  writeFileSync(join(sandbox.root, 'textures/T_Deep.png'), png());
  writeFileSync(join(sandbox.root, 'T_Near.png'), png());
  return {
    files: {
      // Its picture has no ending in its name, as some exporters write it.
      inside: at('inside.fbx', box({ named: 'T_Inside_BaseColor', inside: png() })),
      deep: at('deep.fbx', box({ named: 'textures\\T_Deep.png' })),
      near: at('near.fbx', box({ named: 'gone\\T_Near.png' })),
    },
  };
}, async (window, kept, { files }) => {
  await window.launchScreen();
  for (const [name, path] of Object.entries(files)) {
    await dropped(window, path);
    await is(window, 'Object');
    assert.equal(await window.text('#missing-textures'), '', name);
    await created(window, name);
    assert.equal(pictures(kept, name).length, 1, `${name}: the picture is in the character`);
    await window.click('Animwright', 'header');
    await window.until('the launch screen', () => !document.querySelector('#first').hidden);
  }
  await window.clean();
});

/** The first picture of a made character, as rows of `[r, g, b]`. */
function picture(box, name) {
  const glb = readFileSync(join(box.env.HOME, 'Animwright', name, `${name}.glb`));
  const { images, bufferViews } = json(glb);
  const view = bufferViews[images[0].bufferView];
  const from = 20 + glb.readUInt32LE(12) + 8 + (view.byteOffset ?? 0);
  return rows(glb.subarray(from, from + view.byteLength));
}

const [G, B, W] = [[0, 255, 0], [0, 0, 255], [255, 255, 255]];
/** No two corners alike, and runs of one colour. */
const PAINTED = [[RED, RED, RED, G], [B, B, W, W]];

scenario('TGA pictures of an FBX are decoded, from inside it and from beside it', (sandbox) => {
  const at = (name, text) => {
    const path = join(sandbox.root, name);
    writeFileSync(path, text);
    return path;
  };
  mkdirSync(join(sandbox.root, 'textures'));
  writeFileSync(join(sandbox.root, 'textures/T_Out.tga'), tga(PAINTED, { rle: true, footer: true }));
  // Nothing is seen through this material, so a mask in the alpha must not eat the colour.
  writeFileSync(join(sandbox.root, 'T_Mask.TGA'), tga(PAINTED, { alpha: 0 }));
  return {
    files: {
      reference: at('reference.fbx', box({ named: 'T_Reference.png', inside: png(PAINTED) })),
      plain: at('plain.fbx', box({ named: 'T_Plain.tga', inside: tga(PAINTED, { top: true }) })),
      packed: at('packed.fbx', box({ named: 'T_Packed.tga', inside: tga(PAINTED, { rle: true }) })),
      unnamed: at('unnamed.fbx', box({ named: 'T_Unnamed', inside: tga(PAINTED, { footer: true }) })),
      outer: at('outer.fbx', box({ named: 'textures\\T_Out.tga' })),
      mask: at('mask.fbx', box({ named: 'T_Mask.TGA' })),
    },
  };
}, async (window, kept, { files }) => {
  await window.launchScreen();
  let reference;
  for (const [name, path] of Object.entries(files)) {
    await dropped(window, path);
    await is(window, 'Object');
    assert.equal(await window.text('#missing-textures'), '', name);
    await created(window, name);
    assert.equal(pictures(kept, name)[0]?.mimeType, 'image/png', name);
    reference ??= picture(kept, name);
    assert.deepEqual(picture(kept, name), reference, name);
    await window.click('Animwright', 'header');
    await window.until('the launch screen', () => !document.querySelector('#first').hidden);
  }
  // Four colours, so that the comparison says something about their places.
  assert.equal(new Set(reference.flat().map(String)).size, 4);
  await window.clean();
});

scenario('a picture that is not there is named, with the places looked in', (sandbox) => {
  const lost = join(sandbox.root, 'lost.fbx');
  writeFileSync(lost, box({ named: 'textures\\T_Lost.png' }));
  const old = join(sandbox.root, 'old.fbx');
  writeFileSync(old, box({ named: 'T_Old.tga' }));
  writeFileSync(join(sandbox.root, 'T_Old.tga'), Buffer.alloc(32, 1));
  const packed = join(sandbox.root, 'packed.fbx');
  writeFileSync(packed, box({ named: 'T_Packed.dds', inside: Buffer.from('DDS |not read') }));
  return { lost, old, packed };
}, async (window, kept, { lost, old, packed }) => {
  await window.launchScreen();
  await dropped(window, lost);
  assert.match(await window.text('#missing-textures'), /Textures not found: 1\.[\s\S]*T_Lost\.png: looked for in [\s\S]*textures\/T_Lost\.png/);
  await is(window, 'Object');
  assert.match(await window.text('#missing-textures'), /T_Lost\.png/);
  assert.ok(await window.run(create), 'it forbids nothing');
  await cancel(window);
  await dropped(window, old);
  assert.match(await window.text('#missing-textures'), /T_Old\.tga: this picture cannot be read/);
  await cancel(window);
  await dropped(window, packed);
  assert.match(await window.text('#missing-textures'), /T_Packed\.dds: this picture cannot be read/);
  await window.clean();
});

scenario('motion without a model is said once, and is added to the open character', (sandbox) => {
  const hero = sandbox.example('knight', 'hero');
  const file = (name, text) => {
    const path = join(sandbox.root, name);
    writeFileSync(path, text);
    return path;
  };
  return { args: [hero], hero, wave: file('wave.fbx', motion()), alien: file('alien.fbx', motion((n) => `x_${n}`)) };
}, async (window, box, { hero, wave, alien }) => {
  await window.character();
  await window.drop(alien);
  await window.until('the refusal', () => /do not fit/.test(document.querySelector('#dialog').innerText));
  assert.equal(await window.run(() => !!document.querySelector('#dialog-add')), false);
  await window.click('Done', '#dialog');

  await window.drop(wave);
  await window.until('the offer', () => !document.querySelector('#dialog').hidden && !!document.querySelector('#dialog-add'));
  assert.match(await window.text('#dialog'), /holds only motion[\s\S]*Animations: wave[\s\S]*1 of 1/);
  await window.click('Add motion', '#dialog');
  await window.until('the animation under "From the model"', () => [...document.querySelectorAll('#clips button.lit')].some((b) => b.innerText.trim() === 'wave'));
  assert.ok(existsSync(join(hero, 'motions/wave.glb')));

  // Only an added motion has the control, and its file goes only after a yes.
  assert.equal(await window.run(() => document.querySelectorAll('#clips .added').length), 1);
  await window.run(() => document.querySelector('#clips .added [aria-label="Remove the added motion"]').click());
  assert.match(await window.text('#dialog'), /wave\.glb[\s\S]*wave/);
  await window.click('Cancel', '#dialog');
  assert.ok(existsSync(join(hero, 'motions/wave.glb')));
  await window.run(() => document.querySelector('#clips .added [aria-label="Remove the added motion"]').click());
  await window.click('Delete', '#dialog');
  await window.until('the row to go', () => !document.querySelector('#clips .added') && ![...document.querySelectorAll('#clips button')].some((b) => b.innerText.trim() === 'wave'));
  assert.ok(!existsSync(join(hero, 'motions/wave.glb')));
  await window.clean();
});

scenario('motion without a model cannot make a character, and says so in one place', (sandbox) => {
  const wave = join(sandbox.root, 'wave.fbx');
  writeFileSync(wave, motion());
  return { wave };
}, async (window, box, { wave }) => {
  await window.launchScreen();
  const panel = await dropped(window, wave);
  assert.match(panel, /This file holds only motion/);
  assert.equal(await window.text('#toast'), '');
  assert.equal(await window.run(create), false);
  await window.clean();
});

scenario('a clip that cannot be read is in the list at once', (sandbox) => {
  const hero = sandbox.example('knight', 'hero');
  return { args: [hero], hero };
}, async (window, box, { hero }) => {
  await window.character();
  writeFileSync(join(hero, 'broken.toml'), 'name = "half"\nframes = ');
  await window.until('the broken clip', () => [...document.querySelectorAll('#clips button')].some((b) => b.innerText.includes('broken')));
  await window.clean();
});

scenario('the wrists are called wrists', (sandbox) => ({ fridge: join(sandbox.example('fridge'), 'Fridge.glb') }), async (window, box, { fridge }) => {
  await window.launchScreen();
  await dropped(window, fridge);
  await window.until('the answer', () => {
    const answer = [...document.querySelectorAll('#model aside button.version')].find((b) => b.innerText.startsWith('Person'));
    answer?.click();
    return !!answer;
  });
  await window.until('the joints', () => !!document.querySelector('#model [aria-label="Left wrist"]') && !!document.querySelector('#model [aria-label="Right wrist"]'));
  assert.equal(await window.run(() => !!document.querySelector('#model [aria-label$="fingers"]')), false);
});

/** Where every bone is in every frame of an animation that came with the model. */
const played = (window, name) => window.runAsync(async (id) => {
  const answer = await window.__TAURI__.core.invoke('clip', { id, version: null });
  return JSON.stringify([answer.frames, answer.motion]);
}, `own:${name}`);

for (const kind of ['Object', 'Creature']) {
  scenario(`motion from the armature alone plays on the Z-up mesh as its own does, as ${kind}`, (sandbox) => {
    const file = (name, text) => {
      const path = join(sandbox.root, name);
      writeFileSync(path, text);
      return path;
    };
    return { walk: file('walker.fbx', walker({ mesh: true })), step: file('step.fbx', walker({ mesh: false })) };
  }, async (window, box, { walk, step }) => {
    await window.launchScreen();
    await dropped(window, walk);
    await window.run((label) => [...document.querySelectorAll('#model button.version, #model button.i')]
      .find((b) => (b.getAttribute('aria-label') ?? b.innerText).startsWith(label))?.click(), kind);
    await window.until('the model of this kind', (label) => !document.querySelector('#model .working')
      && document.querySelector(`#model button.i[aria-label="${label}"]`)?.getAttribute('aria-pressed') === 'true', kind);
    await created(window, 'walker');

    await window.drop(step);
    await window.until('the offer', () => !document.querySelector('#dialog').hidden && !!document.querySelector('#dialog-add'));
    const offer = await window.text('#dialog');
    assert.match(offer, /Animations: step\n/);
    assert.doesNotMatch(offer, /turned to fit/);
    await window.click('Add motion', '#dialog');
    // What the model's file left unnamed is called after it, and so is the added one.
    await window.until('both animations', () => ['walker', 'step'].every((name) => [...document.querySelectorAll('#clips button')].some((b) => b.innerText.trim() === name)));
    const [own, added] = [await played(window, 'walker'), await played(window, 'step')];
    assert.ok(own.length > 1000, own.slice(0, 200));
    const numbers = (text) => text.match(/-?\d+(\.\d+)?(e-?\d+)?/g).map(Number);
    const [a, b] = [numbers(own), numbers(added)];
    assert.equal(a.length, b.length);
    const far = Math.max(...a.map((v, i) => Math.abs(v - b[i])));
    assert.ok(far < 1e-3, `the two are ${far} apart`);
    await window.clean();
  });
}

/** What a linear number of light is for a colour as it is seen. */
const linear = (v) => ((v + 0.055) / 1.055) ** 2.4;

scenario('an FBX keeps the colours that it is seen in', (sandbox) => {
  const file = (name, options) => {
    const path = join(sandbox.root, `${name}.fbx`);
    writeFileSync(path, box(options));
    return path;
  };
  const colour = [0.35, 0.5, 0.8];
  const dimmed = colour.map((v) => v * 0.8);
  return {
    files: {
      textured: file('textured', { named: 'T_Skin', inside: png(), material: { DiffuseColor: [0.8, 0.8, 0.8], DiffuseFactor: 0.8, Diffuse: [0.64, 0.64, 0.64] } }),
      plain: file('plain', { material: { DiffuseColor: colour } }),
      factor: file('factor', { material: { DiffuseColor: colour, DiffuseFactor: 0.8, Diffuse: dimmed } }),
      blender: file('blender', { material: { DiffuseColor: colour }, creator: 'Blender (stable FBX IO) - 4.2.0' }),
    },
    colour,
  };
}, async (window, kept, { files, colour }) => {
  await window.launchScreen();
  const expected = { textured: [1, 1, 1], plain: colour.map(linear), factor: colour.map(linear), blender: colour };
  for (const [name, path] of Object.entries(files)) {
    await dropped(window, path);
    await is(window, 'Object');
    await created(window, name);
    const glb = json(readFileSync(join(kept.env.HOME, 'Animwright', name, `${name}.glb`)));
    const factor = glb.materials[0].pbrMetallicRoughness.baseColorFactor ?? [1, 1, 1, 1];
    expected[name].forEach((v, i) => assert.ok(Math.abs(factor[i] - v) < 1e-3, `${name}: ${factor} for ${expected[name]}`));
    await window.click('Animwright', 'header');
    await window.until('the launch screen', () => !document.querySelector('#first').hidden);
  }
  await window.clean();
});

/**
 * What a program that applies every node would see otherwise than one that follows the format: sizes
 * on nodes, and transforms on or above a skinned mesh.
 */
function leftOver(glb) {
  const { nodes, skins } = json(glb);
  const joints = new Set(skins.flatMap((skin) => skin.joints));
  const above = new Map(nodes.flatMap((node, i) => (node.children ?? []).map((child) => [child, i])));
  const near = (values, wanted) => !values || values.every((v, k) => Math.abs(v - wanted[k]) < 1e-4);
  return nodes.flatMap((node, i) => {
    let under = i;
    while (under !== undefined && !joints.has(under)) under = above.get(under);
    const out = [];
    if (node.matrix || !near(node.scale, [1, 1, 1])) out.push(`${node.name}: size`);
    if (node.skin !== undefined && (above.has(i) || !near(node.translation, [0, 0, 0]) || !near(node.rotation, [0, 0, 0, 1]))) out.push(`${node.name}: skinned mesh with a transform`);
    if (under === undefined && !near(node.rotation, [0, 0, 0, 1])) out.push(`${node.name}: turned above the skeleton`);
    return out;
  });
}

// fixtures/blender/make.py made them, as Blender writes an FBX with its default settings.
scenario('an FBX from Blender comes in with one clean skeleton, its bones under their own names', (sandbox) => {
  const files = join(HERE, 'fixtures/blender');
  return { rig: join(files, 'rig.fbx'), wave: join(files, 'wave.fbx') };
}, async (window, box, { rig, wave }) => {
  await window.launchScreen();
  await dropped(window, rig);
  assert.equal(await window.run(() => document.querySelector('#model button.i[aria-label^="Person"]')?.getAttribute('aria-pressed')), 'true');
  await created(window, 'rig');
  const [file, character] = await window.runAsync(() => window.__TAURI__.core.invoke('character'));
  assert.equal(character.scale, 0.01);

  const kept = readFileSync(file);
  assert.deepEqual(leftOver(kept), []);
  const { nodes, skins } = json(kept);
  const names = nodes.map((node) => node.name).filter(Boolean);
  for (const name of ['root', 'hips', 'upperarm.l', 'lowerleg.r', 'Body', 'Legs']) assert.equal(names.filter((n) => n === name).length, 1, `${name} in ${names}`);
  assert.equal(skins.length, 2);
  assert.deepEqual(new Set(skins[0].joints), new Set(skins[1].joints));
  // The head still nods in the file's own animation, on the bone of that name.
  assert.ok(json(kept).animations[0].channels.some((c) => nodes[c.target.node].name === 'head'));
  await window.until('its animation', () => [...document.querySelectorAll('#clips button')].some((b) => b.innerText.trim() === 'Nod'));

  await window.drop(wave);
  await window.until('the offer', () => !document.querySelector('#dialog').hidden && !!document.querySelector('#dialog-add'));
  assert.match(await window.text('#dialog'), /Animations: wave/);
  assert.doesNotMatch(await window.text('#dialog'), /turned to fit|does not have/);
  await window.click('Add motion', '#dialog');
  await window.until('the added motion', () => [...document.querySelectorAll('#clips button')].some((b) => b.innerText.trim() === 'wave'));
  // The arm goes up as far as Blender turned it, and stays as long as it was.
  const [, motion] = await window.runAsync(async () => {
    const answer = await window.__TAURI__.core.invoke('clip', { id: 'own:wave', version: null });
    return [answer.frames, answer.motion];
  });
  const furthest = Math.max(...JSON.stringify(motion).match(/-?\d+(\.\d+)?(e-?\d+)?/g).map((n) => Math.abs(Number(n))));
  assert.ok(furthest < 3, `something is ${furthest} m away`);

  // As an engine gets it.
  const folder = join(file, '..');
  writeFileSync(join(folder, 'stand.toml'), 'name = "stand"\nframes = 10\nfps = 30\n[[key]]\nframe = 0\n');
  const out = join(box.root, 'unreal');
  execFileSync(CLI, ['unreal', join(folder, 'character.toml'), out, join(folder, 'stand.toml'), '--drafts'], { env: box.env });
  const { corners, model } = JSON.parse(readFileSync(join(out, 'animwright.json'), 'utf8'));
  assert.deepEqual(leftOver(readFileSync(join(out, model))), []);
  const tall = Math.abs(corners[1][2] - corners[0][2]);
  assert.ok(tall > 190 && tall < 200, `the character is ${tall} cm tall in Unreal`);
  await window.clean();
});

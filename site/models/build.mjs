// Makes the models and sprites of the page from the examples of the repository, with the program itself.
// Run it after an example has changed: cargo build --release -p animwright-cli, then npm i && npm run build here.
import { execFileSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { NodeIO } from '@gltf-transform/core';
import { ALL_EXTENSIONS } from '@gltf-transform/extensions';
import { dedup, meshopt, prune, resample, textureCompress } from '@gltf-transform/functions';
import { MeshoptDecoder, MeshoptEncoder } from 'meshoptimizer';
import sharp from 'sharp';

const here = fileURLToPath(new URL('.', import.meta.url));
const examples = join(here, '../../examples');
const program = join(here, '../../target/release/animwright');
const out = join(here, '../public');
const temp = mkdtempSync(join(tmpdir(), 'models-'));

// The knight's first draft lies beside his real clips under another name.
const CAST = {
  knight: ['attack', 'idle', 'jump'],
  human: ['run', 'talk'],
  wolf: ['gallop'],
  dragon: ['roar'],
  eagle: ['fly'],
  spider: ['walk'],
  snake: ['strike'],
  piranha: ['swim'],
  digger: ['dig'],
  turret: ['fire'],
  fridge: ['open'],
};

await MeshoptEncoder.ready;
const io = new NodeIO().registerExtensions(ALL_EXTENSIONS).registerDependencies({
  'meshopt.encoder': MeshoptEncoder,
  'meshopt.decoder': MeshoptDecoder,
});

// The strike is shown much slower than it is, so it is solved at four times as many frames.
const DENSE = 4;
const dense = (text) => text
  .replace(/^(frames|fps|frame|hit_frame) = (\d+)/gm, (_, name, n) => `${name} = ${n * DENSE}`)
  .replace(/^\[lag\]\n(.+\n)+/m, (part) => part.replace(/= ([\d.]+)/g, (_, n) => `= ${n * DENSE}`))
  .replace(/^\[\[vary\]\][^]*/m, '');

const run = (...args) => execFileSync(program, args, { stdio: ['ignore', 'ignore', 'inherit'] });
const about = {};
mkdirSync(join(out, 'models'), { recursive: true });

for (const [name, clips] of Object.entries(CAST)) {
  const folder = join(temp, name);
  const character = join(examples, name, 'character.toml');
  const files = clips.map((clip) => join(examples, name, `${clip}.toml`));
  if (name === 'knight') {
    // They have to lie beside the character, so they are there only while the program reads them.
    const made = [];
    const put = (clip, text) => {
      const path = join(examples, name, `page-${clip}.toml`);
      writeFileSync(path, dense(text).replace(/^name = .*/m, `name = "${clip}"`));
      made.push(path);
      return path;
    };
    try {
      files[0] = put('attack', readFileSync(files[0], 'utf8'));
      files.push(put('draft', readFileSync(join(here, 'first-version.toml'), 'utf8')));
      run('unreal', character, folder, ...files, '--drafts');
    } finally {
      made.forEach((path) => rmSync(path));
    }
    clips.push('draft');
  } else {
    run('unreal', character, folder, ...files, '--drafts');
  }

  const mesh = readdirSync(folder).find((f) => /^SK_.*glb$/.test(f));
  const document = await io.read(join(folder, mesh));
  const buffer = document.getRoot().listBuffers()[0];
  const nodes = new Map(document.getRoot().listNodes().map((node) => [node.getName(), node]));

  for (const clip of clips) {
    const made = readdirSync(folder).find((f) => f === `A_${clip}.glb` || f === `A_page_${clip}.glb`);
    const source = (await io.read(join(folder, made))).getRoot().listAnimations()[0];
    const animation = document.createAnimation(clip);
    const copy = (accessor) => document.createAccessor().setArray(accessor.getArray().slice()).setType(accessor.getType()).setBuffer(buffer);
    for (const channel of source.listChannels()) {
      const target = nodes.get(channel.getTargetNode().getName());
      if (!target) throw new Error(`${name}: no node ${channel.getTargetNode().getName()}`);
      const sampler = document.createAnimationSampler()
        .setInput(copy(channel.getSampler().getInput()))
        .setOutput(copy(channel.getSampler().getOutput()))
        .setInterpolation(channel.getSampler().getInterpolation());
      animation.addSampler(sampler).addChannel(document.createAnimationChannel()
        .setTargetNode(target).setTargetPath(channel.getTargetPath()).setSampler(sampler));
    }
  }
  await document.transform(
    resample(), dedup(), prune(),
    textureCompress({ encoder: sharp, targetFormat: 'webp', resize: [1024, 1024] }),
    meshopt({ encoder: MeshoptEncoder, level: 'high' }),
  );
  await io.write(join(out, 'models', `${name}.glb`), document);

  about[name] = {};
  clips.forEach((clip) => {
    const file = clip === 'draft' ? join(here, 'first-version.toml') : join(examples, name, `${clip}.toml`);
    const text = readFileSync(file, 'utf8');
    about[name][clip] = {
      frames: +/^frames = (\d+)/m.exec(text)[1],
      fps: +(/^fps = (\d+)/m.exec(text)?.[1] ?? 24),
      loop: /^loop = true/m.test(text),
      lines: text.trimEnd().split('\n').length,
    };
  });
  console.log(name, Math.round(statSync(join(out, 'models', `${name}.glb`)).size / 1024), 'KB');
}

writeFileSync(join(here, '../src/clips.json'), JSON.stringify(about, null, 1) + '\n');
run('sprites', join(examples, 'knight/character.toml'), join(examples, 'knight/attack.toml'), temp);
await sharp(join(temp, 'attack.png')).webp({ lossless: true }).toFile(join(out, 'sprites.webp'));

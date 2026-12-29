Third-party files, kept here so that building the app needs only Rust.

- `three.js`: the parts of three.js 0.188 named in `three.entry.js` (MIT). To rebuild:
  `npm i three@0.188 esbuild && npx esbuild three.entry.js --bundle --minify --format=esm --outfile=three.js`
- `inter-*.woff2`: the Inter typeface (OFL), from `@fontsource-variable/inter`.

`convert.js` is made from `convert.entry.js` with `convert.build.mjs`, which says how and changes three places of the
FBX loader. It reads FBX files and is loaded only when one is added.

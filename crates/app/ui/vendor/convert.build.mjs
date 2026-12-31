// Makes convert.js. In a folder of its own: npm i three@0.188 esbuild, copy this file and
// convert.entry.js there, run `node convert.build.mjs`, and copy convert.js back.
import { readFile } from 'node:fs/promises';
import { build } from 'esbuild';

/** What the loader of FBX files cannot be asked to do. A new three.js must still have these lines. */
const PATCHES = [
  // A picture inside the file is told by its bytes, whatever it is called.
  ['const extension = fileName.slice( fileName.lastIndexOf( \'.\' ) + 1 ).toLowerCase();',
    'const extension = this.manager.kindOf?.( content ) ?? fileName.slice( fileName.lastIndexOf( \'.\' ) + 1 ).toLowerCase();'],
  // A TGA picture inside the file is kept as it is, and decoded by the program.
  ['if ( this.manager.getHandler( \'.tga\' ) === null ) {',
    'if ( this.manager.targa ) return this.manager.targa( content );\n\n\t\t\t\tif ( this.manager.getHandler( \'.tga\' ) === null ) {'],
  // A lone group is not made the whole scene: the turn of a file whose up is Z would be written over
  // the group's own, and a file with a mesh and its file with motion would come out unlike each other.
  ['if ( sceneGraph.children.length === 1 && sceneGraph.children[ 0 ].isGroup ) {', 'if ( false ) {'],
  // Colours are the program's to read: see colours() in convert.entry.js.
  ['parameters.opacity = 1 - ( materialNode.TransparencyFactor',
    'this.manager.colours?.( materialNode, parameters, fbxTree );\n\n\t\tparameters.opacity = 1 - ( materialNode.TransparencyFactor'],
  // A picture outside the file is fetched by the program, which can read the disk.
  ['loadTexture( textureNode, images ) {',
    `loadTexture( textureNode, images ) {

		const linked = connections.get( textureNode.id )?.children?.[ 0 ]?.ID;
		const outside = this.manager.outside?.( textureNode, fbxTree.Objects.Video?.[ linked ], images[ linked ] );
		if ( outside ) return outside;`],
];

const patched = {
  name: 'patched',
  setup(esbuild) {
    esbuild.onLoad({ filter: /FBXLoader\.js$/ }, async ({ path }) => {
      let contents = await readFile(path, 'utf8');
      for (const [old, now] of PATCHES) {
        if (contents.split(old).length !== 2) throw new Error(`FBXLoader has not exactly one "${old}"`);
        contents = contents.replace(old, () => now);
      }
      return { contents, loader: 'js' };
    });
  },
};

await build({ entryPoints: ['convert.entry.js'], bundle: true, minify: true, format: 'esm', outfile: 'convert.js', plugins: [patched] });

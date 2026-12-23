# Any other engine

`export` with `engine = "glb"` writes one GLB with the character and every clip that the person accepted, and `animwright.json`. Any engine or library that reads glTF 2.0 with skins can play it. Clips that are not accepted are skipped; pass `drafts` only if the person asked for them.

Each animation in the GLB has its name, and in `extras.animwright` what glTF has no place for:

- `loop`; `hold_end` when the clip ends in another pose and must stay in it; `fps` and `frames`;
- `root_motion` when the root bone carries the character. `asset.extras.animwright.root` names that bone;
- `events`: `name` (`Hit`, `Step_L`, `Step_R`), `frame`, and `time` in seconds.

`animwright.json` repeats this for each clip and adds `joints`, the places of the joints in some frames, in metres and glTF's axes (Y up, the character looks along +Z). After you wrote the code that loads the clips, compare a few joints with it: importers that thin out keys or resample at another rate move fast limbs by centimetres.

Sprite sheets need no export. Their JSON is in TexturePacker's "hash" format, and `animations` lists the order, loop, `hit` and `steps` of each strip.

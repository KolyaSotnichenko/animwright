# Using Animwright

The commands below are written for a copy of this repository. With `animwright` installed (`cargo install --path crates/cli`), replace `cargo run --release --` with `animwright`. An agent connected over MCP has the same abilities as tools.

`animwright guide` prints the full guide, the one that agents read.

Wherever a command or a tool asks for `character.toml`, the folder that holds it does as well.

## Check, look, vary

```
cargo run --release -- check examples/knight/character.toml examples/knight/attack.toml
```

See the motion as the agent does, and compare it with an earlier version:

```
cargo run --release -- look examples/knight/character.toml examples/knight/attack.toml attack.png --before old.toml
```

Try variants. The clip's `[[vary]]` sections say what may change and how much. Broken variants are discarded, and the most different of the rest are drawn side by side:

```
cargo run --release -- vary examples/knight/character.toml examples/knight/attack.toml variants
```

It takes the character, the clip and a folder for the variants. `--count` says how many to try (300, at most 5000), `--keep` how many to show (6, at most 9) and `--seed` gives other ones. Every try is solved and checked in full, cloth included: with the knight, whose cape is simulated, 100 tries take about 5 seconds on 4 cores. When it takes longer than a couple of seconds, the count of tries goes to standard error, and `bind` tells its percent there. Other slow commands say every five seconds that they are still working. Over MCP, `vary` and `bind` send progress notifications to a client that gave a progress token.

A command that is given too few or too many arguments says which, with its usage line, and exits with 2.

## A model without a skeleton

```
cargo run --release -- joints hero.glb joints.png
cargo run --release -- bind hero.rig.toml poses.png
```

Small loose things that are stacked or hang together, such as badges, snaps or a net, move as one with what is under them. `joints` guesses the joints, writes them to `hero.rig.toml` and draws them over the model with rulers. The agent or a person corrects the text. `bind` finds the fingers and writes `hero-rigged.glb`, with bones named as in Unreal's mannequin, and a `character.toml`, and draws the model in test poses. With `--kind creature` it finds the middle of every limb, tail, wing and neck of any other body, and the agent names and corrects them. It runs on the processor and needs no neural network.

A model that has a skeleton is used as it is. If its skeleton is bad, `joints` writes the rig file all the same and then refuses: remove the `# ` before `replace_skeleton = true` at the top of the file and call `joints` again. The clips and animations of the old bones do not fit the new ones.

A sculpted or generated model is often one piece: the hair, sleeves and skirt have grown together with the body. The agent draws strokes over the parts on the pictures. `joints` grows regions from them, `bind` gives each its own chains of bones and cuts what was only stuck together, and the engine then swings them in every clip. `animwright guide autorig` explains the file.

## Creatures

Animals, insects, birds, fish and monsters use `kind = "creature"` in `character.toml`:

```
cargo run --release -- look examples/wolf/character.toml examples/wolf/gallop.toml gallop.png
```

The engine finds the legs, spine, neck, tail and wings from the skeleton and the skin, whatever the joints are called. `animwright rig` prints what it found. If that is wrong, `[[part]]` sections say it by hand. The guide explains the channels.

## Objects

`kind = "object"` animates what is not a body: doors, turrets, vehicles, weapons, pickups. Nothing in the engine is about any one of them. `character.toml` names the stiff parts, their axes and limits, and what follows what, so wheels and treads roll by themselves and pistons keep pointing at each other. `examples/digger`, `examples/fridge` and `examples/turret` show how.

## Sprites and 2D characters

Turn a clip into sprites from 8 directions. It writes `attack.png` and `attack.json`, which has the places, durations and pivots of the frames in TexturePacker's format, with the hit and the steps beside them:

```
cargo run --release -- sprites examples/knight/character.toml examples/knight/attack.toml sprites
```

A 2D character made of PNG parts is animated in the same way as a 3D one. `cut` makes such a character from a 3D model:

```
cargo run --release -- look examples/knight-2d/character.toml examples/knight-2d/attack.toml attack.png
```

Sprites that were drawn or generated one by one tremble when played. `align` puts them in line:

```
cargo run --release -- align walk.align.toml
```

`animwright guide` explains the settings of all three.

## Accepted clips

Only the person accepts a clip: in the window, with the clip chosen, the Accept button. An agent cannot do it; it opens the window with `show` and asks. `unreal`, `export` and their MCP tools take the accepted version of each clip and skip the others, and fail when no clip is accepted. To send clips as they are now without that, when the person asked for it, use `--drafts` on the command line, `drafts = true` over MCP, or "Also clips that are not accepted" on the Export screen of the window.

## Unreal Engine 5.8

```
animwright unreal character.toml for-unreal --to /Game/Characters/Knight
```

It takes the accepted version of every clip and writes a folder with the character, the clips and `animwright_import.py`. In the editor, run that script with Tools > Execute Python Script (the Python Editor Script Plugin must be on). It makes:

- the skeletal mesh, or only animations if `--skeleton` names a skeleton that this script made before;
- a sequence for each clip, with the notifies `Hit`, `Step_L` and `Step_R`, and sync markers for the steps of a loop. Each notify is a small Blueprint, `AnimNotify_Hit` and so on: put what must happen, such as a sound, in its `Received Notify`;
- a montage for each clip that does not loop. `Play Montage` hears its `Hit`. The character's Animation Blueprint needs a `DefaultSlot` node to show it. After a clip that ends in another pose, such as a death, the montage stays in that pose.

In Git Bash on Windows, write `/Game/...` paths as they are: the shell turns them into Windows paths, and the app undoes that and says so.

One model unit is one metre, so a model that is 1.8 units tall is 180 cm in Unreal. `scale` in `character.toml` changes the size. Running the script again updates the same assets and leaves your own notify tracks alone. The script also compares the joints in Unreal with Animwright's; `animwright imported for-unreal` shows the result.

For Paper2D, `animwright unreal-sprites folder` adds a similar script to a folder of sprite sheets. It makes the texture, the sprites and a flipbook for each direction. Flipbooks have no notifies, so the times of the strike and the steps, in seconds, are in the flipbook's metadata, as `Animwright.Hit` and `Animwright.Step_L`. Sprites seen from above reach a little below the point on the ground, so a floor in front of them would cut them off.

## Godot, Unity and other engines

```
animwright export godot character.toml my-game/characters/knight
animwright export unity character.toml MyGame/Assets/Characters/Knight
animwright export glb character.toml for-any-engine
```

Each takes the accepted version of every clip and writes one GLB with all of them. For Godot and Unity the folder must be inside the game's project, and the engine imports it by itself when its window is next in front.

- **Godot 4**: the scene of the GLB has an `AnimationPlayer` with the clips, repeating those that loop, and a node `AnimwrightEvents` whose signal `event(name, clip)` tells of `Hit`, `Step_L` and `Step_R`. For root motion, set `root_motion_track` to the bone that the command names. Tested in Godot 4.7 with every example.
- **Unity 6**: a script builds a clip with events for each animation, an Animator Controller and a prefab whose `AnimwrightEvents` component has the event `onEvent`. It needs Unity's package `com.unity.cloud.gltfast` and offers to add it. The script compiles against Unity 6.6 but has not been run in the editor yet.
- **Any other engine**: `animwright.json` beside the GLB lists loops, events in frames and seconds, and where the joints must be. The same, without the joints, is in the `extras` of each animation in the GLB.

The import in Godot and Unity compares the joints with Animwright's; `animwright imported <folder>` shows the result.

Sprites work the same way: put the sheets into a folder of the project and run `animwright export-sprites godot <folder>`, or `unity`. Godot gets a ready `AnimatedSprite2D` scene with all clips and directions, and Unity a prefab. Other engines read the sheets as they are, in TexturePacker's format.

## The window

```
cargo run --release -p animwright-app
```

It opens a folder with a `character.toml`, starts one with the example knight, or adds a model of your own. A model can be a GLB, a VRM or an FBX. The window finds the bones of a person or the build of a creature, asks about what it could not recognise, and gives a skeleton to a two-legged model that has none. While the agent works in the same folder, the window shows every version it makes, plays it in 3D and measures it. The person can compare versions, choose among variants, and leave marks on an exact frame and body part, which the agent reads with `feedback`. The same clip can be seen as sprites from up to eight directions and saved as an atlas, and a character made of flat parts opens like any other. The interface is in English, with a switch to Ukrainian.

The window and the agent's server meet in the `.animwright` folder beside the character. The program of the window also serves MCP, as `animwright-app mcp`, so nothing else has to be installed.

On Linux it needs WebKitGTK: `apt install libwebkit2gtk-4.1-dev`.

## Updates

When a new version is released, a button appears in the header. One click downloads it, checks its signature, installs it and starts the app again. Connected agents get the new guide by themselves. An app built from source is not updated.

## Uninstalling

On Windows the uninstaller disconnects the agents that start the app and removes the app's cache, which also holds the chosen language and export folders. The list of recent characters stays unless you tick "Delete the application data" (silently: `uninstall.exe /S /DELETEAPPDATA`). Your characters are never touched. Updates and installing over an older version keep everything.

On macOS and Linux nothing runs on removal, so before you delete the app or the package, disconnect the agents in the window, or run the app's program with `disconnect --all`.

## Connecting an agent

The button writes only what belongs to Animwright and leaves the rest of the agent's settings as they are:

- Claude Code gets a plugin in `~/.claude/skills/animwright`, with the MCP server and the skill together.
- Codex gets the server in `~/.codex/config.toml` and the skill in `~/.agents/skills/animwright`.
- Cursor, Gemini CLI and VS Code get the server in their own settings.

Without the window, install the command with `cargo install --path crates/cli` and run `animwright connect`, or `animwright connect codex` for only one. `animwright disconnect codex` undoes it, and `animwright disconnect --all` does so for every agent that starts this program or one that is gone. For any other agent, the server is started with `animwright mcp`; give it the full path of the program.

The agent gets these tools: `guide`, `rig`, `joints`, `bind`, `look`, `show`, `check`, `vary`, `sprites`, `align`, `cut`, `feedback`, `close_mark`, `unreal`, `unreal_sprites`, `export`, `export_sprites` and `imported`. `joints`, `bind`, `look`, `vary`, `sprites` and `align` return pictures in the answer, and `show` opens the window on a character for the person. `skills/animwright` holds the same guide as a skill, with details in `references`; `animwright guide` and `animwright guide <topic>` print them.

## Clip format

The body, the fingers and the face are posed. Capes, skirts and hair are not: `[[cloth]]` in `character.toml` names them, the engine simulates them against the body, and the export bakes the result into bones. The face is exported as animated blend shapes.

A clip is a TOML file: named poses, and keys that place them in time, at most 7200 `frames` and 240 `fps`. A key can change some channels of its pose under `[key.set]`. Directions are `[left, forward, up]`, turns are `[pitch forward, yaw left, roll left]` in degrees. `animwright guide` explains every channel. `[require]` holds what must stay true after every edit, such as `hit_frame`.

# Aviato

A desktop tool with which a coding agent makes game animations: it writes poses as text, sees and measures the result, and fixes it.

This is an early stage: the Rust engine, a command line, an MCP server, the first version of the window and export to Unreal Engine.

```
cargo run -- check examples/knight/character.toml examples/knight/attack.toml
```

See the motion as the agent does, and compare it with an earlier version:

```
cargo run --release -- look examples/knight/character.toml examples/knight/attack.toml attack.png --before old.toml
```

Try variants. The clip's `[[vary]]` sections say what may change and how much. Broken variants are discarded, and the most different of the rest are drawn side by side:

```
cargo run --release -- vary examples/knight/character.toml examples/knight/attack.toml variants
```

## A model without a skeleton

```
cargo run --release -- joints hero.glb joints.png
cargo run --release -- bind hero.rig.toml poses.png
```

`joints` guesses the joints of a two-legged model, writes them to `hero.rig.toml` and draws them over the model with rulers. The agent or a person corrects the text. `bind` writes `hero-rigged.glb`, with bones named as in Unreal's mannequin, and a `character.toml`, and draws the model in test poses. With `--kind creature` the agent marks the joints of any other body itself. It runs on the processor and needs no neural network.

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

`aviato guide` explains the settings of all three.

## Install

Download the app from [the latest release](https://github.com/KolyaSotnichenko/aviato/releases/latest). It opens with the coding agents found on the computer and a button to connect each: Claude Code, Codex, Cursor, Gemini CLI and VS Code. When a character is open, agents that live in a terminal can be started from the same list.

When a new version is released, a button appears in the header. One click downloads it, checks its signature, installs it and starts the app again. Connected agents get the new guide by themselves. An app built from source is not updated.

## Connect an agent

The button writes only what belongs to Aviato and leaves the rest of the agent's settings as they are:

- Claude Code gets a plugin in `~/.claude/skills/aviato`, with the MCP server and the skill together.
- Codex gets the server in `~/.codex/config.toml` and the skill in `~/.agents/skills/aviato`.
- Cursor, Gemini CLI and VS Code get the server in their own settings.

Without the window, install the command with `cargo install --path crates/cli` and run `aviato connect`, or `aviato connect codex` for only one. `aviato disconnect codex` undoes it. For any other agent, the server is started with `aviato mcp`; give it the full path of the program.

The agent gets seventeen tools: `guide`, `rig`, `joints`, `bind`, `look`, `check`, `vary`, `sprites`, `align`, `cut`, `feedback`, `close_mark`, `unreal`, `unreal_sprites`, `export`, `export_sprites` and `imported`. `joints`, `bind`, `look`, `vary`, `sprites` and `align` return pictures in the answer. `skills/aviato` holds the same guide as a skill, with details in `references`; `aviato guide` and `aviato guide <topic>` print them.

## The window

```
cargo run --release -p aviato-app
```

It opens a folder with a `character.toml`, starts one with the example knight, or adds a model of your own. A model can be a GLB, a VRM or an FBX. The window finds the bones of a person or the build of a creature, asks about what it could not recognise, and gives a skeleton to a two-legged model that has none. While the agent works in the same folder, the window shows every version it makes, plays it in 3D and measures it. The person can compare versions, choose among variants, and leave marks on an exact frame and body part, which the agent reads with `feedback`. The same clip can be seen as sprites from up to eight directions and saved as an atlas, and a character made of flat parts opens like any other. The interface is in English, with a switch to Ukrainian.

The window and the agent's server meet in the `.aviato` folder beside the character. The program of the window also serves MCP, as `aviato-app mcp`, so nothing else has to be installed.

On Linux it needs WebKitGTK: `apt install libwebkit2gtk-4.1-dev`.

## Unreal Engine 5.8

```
aviato unreal character.toml for-unreal --to /Game/Characters/Knight
```

It takes the accepted version of every clip and writes a folder with the character, the clips and `aviato_import.py`. In the editor, run that script with Tools > Execute Python Script (the Python Editor Script Plugin must be on). It makes:

- the skeletal mesh, or only animations if `--skeleton` names a skeleton that this script made before;
- a sequence for each clip, with the notifies `Hit`, `Step_L` and `Step_R`, and sync markers for the steps of a loop. Each notify is a small Blueprint, `AnimNotify_Hit` and so on: put what must happen, such as a sound, in its `Received Notify`;
- a montage for each clip that does not loop. `Play Montage` hears its `Hit`. The character's Animation Blueprint needs a `DefaultSlot` node to show it. After a clip that ends in another pose, such as a death, the montage stays in that pose.

One model unit is one metre, so a model that is 1.8 units tall is 180 cm in Unreal. `scale` in `character.toml` changes the size. Running the script again updates the same assets and leaves your own notify tracks alone. The script also compares the joints in Unreal with Aviato's; `aviato imported for-unreal` shows the result.

For Paper2D, `aviato unreal-sprites folder` adds a similar script to a folder of sprite sheets. It makes the texture, the sprites and a flipbook for each direction. Flipbooks have no notifies, so the times of the strike and the steps, in seconds, are in the flipbook's metadata, as `Aviato.Hit` and `Aviato.Step_L`. Sprites seen from above reach a little below the point on the ground, so a floor in front of them would cut them off.

## Godot, Unity and other engines

```
aviato export godot character.toml my-game/characters/knight
aviato export unity character.toml MyGame/Assets/Characters/Knight
aviato export glb character.toml for-any-engine
```

Each takes the accepted version of every clip and writes one GLB with all of them. For Godot and Unity the folder must be inside the game's project, and the engine imports it by itself when its window is next in front.

- **Godot 4**: the scene of the GLB has an `AnimationPlayer` with the clips, repeating those that loop, and a node `AviatoEvents` whose signal `event(name, clip)` tells of `Hit`, `Step_L` and `Step_R`. For root motion, set `root_motion_track` to the bone that the command names. Tested in Godot 4.7 with every example.
- **Unity 6**: a script builds a clip with events for each animation, an Animator Controller and a prefab whose `AviatoEvents` component has the event `onEvent`. It needs Unity's package `com.unity.cloud.gltfast` and offers to add it. The script compiles against Unity 6.6 but has not been run in the editor yet.
- **Any other engine**: `aviato.json` beside the GLB lists loops, events in frames and seconds, and where the joints must be. The same, without the joints, is in the `extras` of each animation in the GLB.

The import in Godot and Unity compares the joints with Aviato's; `aviato imported <folder>` shows the result.

Sprites work the same way: put the sheets into a folder of the project and run `aviato export-sprites godot <folder>`, or `unity`. Godot gets a ready `AnimatedSprite2D` scene with all clips and directions, and Unity a prefab. Other engines read the sheets as they are, in TexturePacker's format.

## Layout

- `crates/core`: reads a GLB, solves a clip into bone placements, checks it against its requirements.
- `crates/view`: draws the frame sheets on the processor, without a graphics card.
- `crates/autorig`: finds the joints of a model without a skeleton and binds its skin.
- `crates/sprites`: sprites of 3D clips, characters made of parts, and ready-made sprites put in line.
- `crates/project`: versions, marks and everything else that the window and the agent share.
- `crates/engines`: export to Godot, Unity and plain GLB, and what all engines share.
- `crates/unreal`: the files and the import script for Unreal Engine.
- `crates/agents`: tells the agents on this computer how to start Aviato.
- `crates/app`: the window, in Tauri. Its page is plain JavaScript in `crates/app/ui`.
- `crates/cli`: the `aviato` command. Run it without arguments for help.
- `examples/knight`: the KayKit Knight (CC0) and its clips: the five from the first trial and a jump.
- `examples/human`: a person with fingers, a face of 52 shapes and a tunic (CC0), and two clips that use them.
- `examples/wolf`, `eagle`, `spider`, `piranha`, `dragon`, `snake`: creatures (CC0) and their clips.
- `examples/turret`, `fridge`, `digger`: objects (CC0) and their clips.
- `examples/knight-2d`: the same knight cut into parts, with two clips.

## Creatures

Animals, insects, birds, fish and monsters use `kind = "creature"` in `character.toml`:

```
cargo run --release -- look examples/wolf/character.toml examples/wolf/gallop.toml gallop.png
```

The engine finds the legs, spine, neck, tail and wings from the skeleton and the skin, whatever the joints are called. `aviato rig` prints what it found. If that is wrong, `[[part]]` sections say it by hand. The guide explains the channels.

## Objects

`kind = "object"` animates what is not a body: doors, turrets, vehicles, weapons, pickups. Nothing in the engine is about any one of them. `character.toml` names the stiff parts, their axes and limits, and what follows what, so wheels and treads roll by themselves and pistons keep pointing at each other. `examples/digger`, `examples/fridge` and `examples/turret` show how.

## Clip format

The body, the fingers and the face are posed. Capes, skirts and hair are not: `[[cloth]]` in `character.toml` names them, the engine simulates them against the body, and the export bakes the result into bones. The face is exported as animated blend shapes.

A clip is a TOML file: named poses, and keys that place them in time. A key can change some channels of its pose under `[key.set]`. Directions are `[left, forward, up]`, turns are `[pitch forward, yaw left, roll left]` in degrees. `aviato guide` explains every channel. `[require]` holds what must stay true after every edit, such as `hit_frame`.

`cargo test` compares the engine with the joints of the trial clips.

## Releasing

Set the version in `Cargo.toml`, merge it, and run the Release workflow on `main`. It signs the updates with the key in the repository secret `TAURI_SIGNING_PRIVATE_KEY`. Its public half is in `crates/app/tauri.conf.json`; an installed app refuses updates signed with any other key, so the key must not be lost.

## License

GPL-3.0-only, see `LICENSE`. All example models are CC0. The Knight's licence, which the 2D knight cut from it shares, is in `examples/knight/KNIGHT-LICENSE.txt`; the source of every other model is in the first line of its `character.toml`.

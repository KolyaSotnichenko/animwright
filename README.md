# Aviato

A desktop tool with which a coding agent makes game animations: it writes poses as text, sees and measures the result, and fixes it.

This is an early stage: the Rust engine, a command line, an MCP server and the first version of the window. There is no export to a game engine yet.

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

## Connect an agent

Build it once with `cargo install --path crates/cli`. Then, in the folder of your game:

```
claude mcp add aviato -- "$HOME/.cargo/bin/aviato" mcp
codex mcp add aviato -- "$HOME/.cargo/bin/aviato" mcp
```

On Windows the program is `%USERPROFILE%\.cargo\bin\aviato.exe`. The full path matters: some installations of Rust, such as Homebrew's, do not add that folder to `PATH`, and then the agent cannot start `aviato` by name.

The agent gets twelve tools: `guide`, `rig`, `look`, `pose`, `check`, `vary`, `from_video`, `sprites`, `align`, `cut`, `feedback` and `close_mark`. `look`, `vary`, `sprites` and `align` return pictures in the answer. `skills/aviato` holds the same guide as a skill, for agents that work through the command line; `aviato guide` prints it.

## Motion from a video

This part is optional, and the only one that needs a graphics card. It takes the motion of a person from a video and lays it under the clip. The agent then changes it with keys, like any other clip.

1. Install [GEM-X Studio](https://github.com/WoefulWolf/GEM-X-Studio) with Body Motion, as its page says. It needs Windows, an NVIDIA card with about 7 GB of free memory, and about 12 GB on the disk. An installed [GEM-X](https://github.com/NVlabs/GEM-X) with its Python in `.venv` should work too, but was not tried.
2. Tell Aviato where it is, once: `aviato video check --gemx C:\path\to\GEM-X-Studio`
3. `aviato video character.toml kick.mp4 kick.toml --start 1.5 --duration 3`, or ask the agent, which has the tool `from_video`.

One person should be in the picture, best from head to toe, with a camera that stands still. For a camera that moves, add `--moving-camera`. The motion fits characters with two legs and two arms, of any proportions.

GEM-X runs as a separate program and neither it nor its weights are part of Aviato. Its weights are licensed by NVIDIA Corporation under the [NVIDIA Open Model License](https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license). You need the right to use the video too.

On a computer without such a card, make `.aviato/video/<clip>.raw.json` on another one and pass it with `--motion`. Any other motion model can be used the same way: `crates/core/src/base.rs` describes the file. Or put the video into a clip as `[reference]`: then `look` shows it above the result, and the agent poses after it. That needs only FFmpeg.

## The window

```
cargo run --release -p aviato-app
```

It opens a folder with a `character.toml`, starts one with the example knight, or adds a model of your own. A model can be a GLB, a VRM or an FBX with a two-legged skeleton: the window finds the bones, asks about those it could not recognise, and writes the `character.toml`. While the agent works in the same folder, the window shows every version it makes, plays it in 3D and measures it. The person can compare versions, choose among variants, and leave marks on an exact frame and body part, which the agent reads with `feedback`. The interface is in Ukrainian.

The window and the agent's server meet in the `.aviato` folder beside the character. The program of the window also serves MCP, as `aviato-app mcp`, so nothing else has to be installed.

On Linux it needs WebKitGTK: `apt install libwebkit2gtk-4.1-dev`.

## Layout

- `crates/core`: reads a GLB, solves a clip into bone placements, checks it against its requirements.
- `crates/view`: draws the frame sheets on the processor, without a graphics card.
- `crates/video`: runs the motion model, cleans what it returns, and takes pictures out of videos.
- `crates/sprites`: sprites of 3D clips, characters made of parts, and ready-made sprites put in line.
- `crates/project`: versions, marks and everything else that the window and the agent share.
- `crates/app`: the window, in Tauri. Its page is plain JavaScript in `crates/app/ui`.
- `crates/cli`: the `aviato` command. Run it without arguments for help.
- `examples/knight`: the KayKit Knight (CC0) and its clips: the five from the first trial and a jump.
- `examples/knight-2d`: the same knight cut into parts, with two clips.

## Clip format

A clip is a TOML file: named poses, and keys that place them in time. A key can change some channels of its pose under `[key.set]`. Directions are `[left, forward, up]`, turns are `[pitch forward, yaw left, roll left]` in degrees. `aviato guide` explains every channel. `[require]` holds what must stay true after every edit, such as `hit_frame`.

`cargo test` compares the engine with the joints of the trial clips.

## License

GPL-3.0-only, see `LICENSE`. The Knight model, and the 2D knight cut from it, are CC0, see `examples/knight/KNIGHT-LICENSE.txt`.

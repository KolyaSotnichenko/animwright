# Aviato

A desktop tool with which a coding agent makes game animations: it writes poses as text, sees and measures the result, and fixes it.

This is an early stage: the Rust engine, a command line and an MCP server. There is no window or export to a game engine yet.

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

## Connect an agent

Build it once with `cargo install --path crates/cli`. Then, in the folder of your game:

```
claude mcp add aviato -- aviato mcp
codex mcp add aviato -- aviato mcp
```

The agent gets five tools: `guide`, `rig`, `look`, `check` and `vary`. `look` and `vary` return pictures in the answer. `skills/aviato` holds the same guide as a skill, for agents that work through the command line; `aviato guide` prints it.

## Layout

- `crates/core`: reads a GLB, solves a clip into bone placements, checks it against its requirements.
- `crates/view`: draws the frame sheets on the processor, without a graphics card.
- `crates/cli`: the `aviato` command. Run it without arguments for help.
- `examples/knight`: the KayKit Knight (CC0) and its clips: the five from the first trial and a jump.

## Clip format

A clip is a TOML file: named poses, and keys that place them in time. A key can change some channels of its pose under `[key.set]`. Directions are `[left, forward, up]`, turns are `[pitch forward, yaw left, roll left]` in degrees. `aviato guide` explains every channel. `[require]` holds what must stay true after every edit, such as `hit_frame`.

`cargo test` compares the engine with the joints of the trial clips.

## License

GPL-3.0-only, see `LICENSE`. The Knight model is CC0, see `examples/knight/KNIGHT-LICENSE.txt`.

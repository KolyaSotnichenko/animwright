# Contributing to Animwright

## Without writing code

- **A model that does not work.** Open an issue with what you expected and what happened. Attach the model only if you may share it publicly. The output of `animwright rig character.toml` helps a lot.
- **A clip.** New clips for the example characters are welcome. The model must be CC0, with its source named in the first line of `character.toml`.

## With code

You need [Rust](https://rustup.rs). On Linux, the window also needs `libwebkit2gtk-4.1-dev`.

```
cargo test --release                        # everything except the window
cargo test --release --workspace            # with the window
cargo run --release -- check examples/knight/character.toml examples/knight/attack.toml
```

For a change larger than a fix, open an issue first, so that nobody works in vain. Pull requests are tested on macOS, Windows and Linux. If a change affects how a motion looks, add a picture from `animwright look`, with `--before` for the old version.

Code, comments, documentation and issues are in English. The one exception is text that exists for another language, such as the translation of the window.

If you used an AI tool, that is fine. You answer for the change: run it, look at the result, and be ready to explain it.

## Where things are

- `crates/core`: reads a GLB, solves a clip into bone placements, checks it against its requirements.
- `crates/view`: draws the frame sheets on the processor, without a graphics card.
- `crates/autorig`: finds the joints of a model without a skeleton and binds its skin.
- `crates/sprites`: sprites of 3D clips, characters made of parts, and ready-made sprites put in line.
- `crates/project`: versions, marks and everything else that the window and the agent share.
- `crates/engines`: export to Godot, Unity and plain GLB, and what all engines share.
- `crates/unreal`: the files and the import script for Unreal Engine.
- `crates/agents`: tells the agents on this computer how to start Animwright.
- `crates/app`: the window, in Tauri. Its page is plain JavaScript in `crates/app/ui`.
- `crates/cli`: the `animwright` command. Run it without arguments for help.
- `examples/knight`: the KayKit Knight (CC0) and its clips: the five from the first trial and a jump.
- `examples/human`: a person with fingers, a face of 52 shapes and a tunic (CC0), and two clips that use them.
- `examples/wolf`, `eagle`, `spider`, `piranha`, `dragon`, `snake`: creatures (CC0) and their clips.
- `examples/turret`, `fridge`, `digger`: objects (CC0) and their clips.
- `examples/knight-2d`: the same knight cut into parts, with two clips.
- `skills/animwright`: the guide that agents read, with one file per topic in `references`.

`cargo test` compares the engine with the joints of the clips in `crates/core/tests/trial`.

## Releasing

Set the version in `Cargo.toml`, merge it, and run the Release workflow on `main`. It signs the updates with the key in the repository secret `TAURI_SIGNING_PRIVATE_KEY`. Its public half is in `crates/app/tauri.conf.json`; an installed app refuses updates signed with any other key, so the key must not be lost.

## License

By contributing you agree that your work is published under GPL-3.0.

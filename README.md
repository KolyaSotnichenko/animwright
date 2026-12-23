<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg">
    <img src="assets/logo-light.svg" alt="Animwright" width="488">
  </picture>
</p>

<p align="center"><b>Game animations that your coding agent can write, see and fix.</b></p>

<p align="center">
  <a href="https://github.com/KolyaSotnichenko/animwright/actions/workflows/ci.yml"><img src="https://github.com/KolyaSotnichenko/animwright/actions/workflows/ci.yml/badge.svg?branch=main" alt="Tests"></a>
  <a href="https://github.com/KolyaSotnichenko/animwright/releases"><img src="https://img.shields.io/github/v/release/KolyaSotnichenko/animwright?include_prereleases&label=version&color=ff6a3d" alt="Latest version"></a>
  <a href="#install"><img src="https://img.shields.io/badge/platform-Mac%20%7C%20Windows%20%7C%20Linux-96969c" alt="Platforms: Mac, Windows, Linux"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-ff6a3d" alt="License: GPL-3.0"></a>
  <img src="https://img.shields.io/badge/status-early-96969c" alt="Status: early">
</p>

<p align="center">
  <a href="https://animwright.vercel.app">Website</a> ·
  <a href="#install">Install</a> ·
  <a href="#make-your-first-animation">First animation</a> ·
  <a href="docs/usage.md">Docs</a> ·
  <a href="#where-it-stands">Where it stands</a>
</p>

<p align="center">
  <img src="assets/write-and-play.webp" alt="A clip file is written pose by pose while a knight takes each pose. Then the sword attack plays at full speed." width="100%">
</p>

Animwright makes animations for games, whatever engine they are built in. It is a desktop app and an MCP server for Claude Code, Codex, Cursor, Gemini CLI and VS Code. The agent writes an animation as a small text file of poses. Animwright solves the joints, draws the result for the agent, and measures what is wrong with it. You watch in a 3D window, compare versions, and leave marks where something looks off.

- **It is text.** You can read a clip, diff it, and change one pose without touching the rest.
- **The agent sees its work.** It gets pictures of the motion and measurements such as sliding feet or a late hit.
- **There is no motion model inside.** Animwright generates nothing by itself and needs no graphics card. The poses come from your agent, or from you.

## Not only knights

<img src="assets/examples.webp" alt="Twelve clips playing: a knight, a person, a wolf, an eagle, a dragon, a spider, a snake, a piranha, a digger, a turret, a fridge and a jumping knight." width="100%">

Every clip above is a text file in [`examples`](examples). People get fingers, a face and simulated cloth. Animals, insects and monsters are posed by the parts that Animwright finds in their skeleton. Machines are described by their hinges, sliders and wheels.

## What the agent sees

<img src="assets/what-the-agent-sees.webp" alt="A sheet with the attack from the front and from the side, the path of the sword, a graph of its speed, and the line: all checks passed." width="100%">

After each edit the agent gets a sheet like this one. The orange line is the path of the sword, the marks under the feet show which foot stands on the ground, and the graph shows where the strike is fastest. `[require]` in a clip holds what must stay true, such as the frame of the hit, and is checked again after every edit.

## What you see

<img src="assets/window.webp" alt="The window: the knight in the frame of the hit, the path of the sword, the measurements, a mark on the sword that says to hold this frame a little longer, three versions, and the poses on a timeline." width="100%">

The same clip, in a window made for people. Here a mark on the sword asks to hold the hit a little longer, and the agent reads it together with the frame and the part of the body. Every version stays on the right, so you can go back.

When one version is not enough, ask for variants and choose among them side by side.

<img src="assets/variants.webp" alt="Six variants of the same attack side by side, each with its own path of the sword." width="100%">

## Install

Get the installer for your system from [Releases](https://github.com/KolyaSotnichenko/animwright/releases). The builds are not signed yet, so macOS and Windows ask you to confirm the first start; the release notes say how.

Open Animwright and press the button beside your agent to connect it. To see what that changes on your computer, read [Connecting an agent](docs/usage.md#connecting-an-agent).

When a new version is released, a button appears in the header, and one click installs it.

<details>
<summary>Build from source, or use only the command line</summary>

You need [Rust](https://rustup.rs). On Linux the window also needs `libwebkit2gtk-4.1-dev`.

```
git clone https://github.com/KolyaSotnichenko/animwright
cd animwright
cargo run --release -p animwright-app      # the window

cargo install --path crates/cli        # only the command
animwright connect                         # connect the agents found on this computer
```

</details>

## Make your first animation

Take the example knight on the start screen, or drop in your own GLB, VRM or FBX model. Then ask your agent:

> Use Animwright to make a heavy overhead strike for this character. The hit should land on frame 18.

Each version appears in the window as the agent works. Click a body part on any frame to leave a mark, and ask the agent to fix it.

## Into the game

Animwright is not tied to one engine. Export is being added engine by engine, and each is named here once it has been tested.

- **Unreal Engine 5.8, tested.** Animwright writes the character, the clips and an import script. Hits and steps become notifies, and a clip that does not loop also gets a montage. [How to import](docs/usage.md#unreal-engine-58)
- **Sprites.** Any 3D clip becomes a sprite sheet from up to 8 directions, with a JSON in TexturePacker's format, for any engine that reads such sheets.
- **Godot 4, tested in 4.7.** One GLB with every clip, and a signal for hits and steps. [How to export](docs/usage.md#godot-unity-and-other-engines)
- **Unity 6, not yet tried in the editor.** The same GLB, and a script that makes an Animator Controller and a prefab.
- **Any engine that reads GLB.** The clips, with a JSON that lists loops, hits and steps.

<img src="assets/sprites.webp" alt="The same attack as pixel sprites from eight directions." width="100%">

## Also inside

- Many variants of a clip at once: the broken ones are dropped and the most different of the rest are shown side by side.
- A skeleton for a model that has none.
- All clips of one character carried over to another, and checked there.
- 2D characters made of parts, and alignment for sprites that tremble.

[How to use each of them](docs/usage.md)

## Where it stands

Animwright is young, and files made with it may need changes in later versions.

- Passing checks means that nothing is broken, not that the motion looks alive. Expect to give notes, as you would to a person.
- The Unreal import was tested in 5.8 with the knight, the human, animals and machines. A packaged game was not tested. The Godot export was tested in 4.7. The Unity script compiles but has not been run in the editor.
- Cloth does not collide with itself or with the weapon.
- Fluids, smoke and explosions are out of scope.

## Contributing

Bug reports, models that Animwright gets wrong, and new example clips are all welcome. [CONTRIBUTING.md](CONTRIBUTING.md) shows how to start. If Animwright is useful to you, a star helps other people find it.

## License

Animwright is [GPL-3.0](LICENSE). The license covers the program, not what you make with it: your animations and sprites are yours. The example models are CC0, and their sources are named in each example's folder.

Animwright is not affiliated with Epic Games or with the makers of the agents named here.

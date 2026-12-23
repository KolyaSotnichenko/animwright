# Godot

`export` with `engine = "godot"` writes the clips that the person accepted into `out`, a folder of its own for each character inside the Godot project (at or below `project.godot`). Clips that are not accepted are skipped; pass `drafts` only if the person asked for them.

Godot imports it when its window is next in front. If it is not open, run `godot --headless --path <project> --import`. Then read `imported`: it says how far each joint is from where it should be, and lists every problem.

The scene of the GLB holds:

- an `AnimationPlayer` with every clip under its own name, repeating where the clip loops;
- `AnimwrightEvents`, with the signal `event(name, clip)`: `Hit` from `hit_frame`, `Step_L` and `Step_R` from the feet coming down. Fix those in the clip, not in Godot.

```gdscript
@onready var player: AnimationPlayer = $Knight/AnimationPlayer

func _ready():
	$Knight/AnimwrightEvents.event.connect(func(what, clip): if what == "Hit": deal_damage())
	player.play("idle")

func attack():
	player.play("attack", 0.1)
	player.queue("idle")
```

A clip that travels, such as a death that falls back, moves the root bone. To let it move the body instead, set `root_motion_track` of the `AnimationPlayer` or `AnimationTree` to that bone (the answer of `export` names it) and add `get_root_motion_position()` in the character's own direction each frame.

Exporting again to the same folder updates the scene and keeps the person's import settings. Changes belong in a scene that instances the GLB, not in the files that Animwright wrote.

## Sprites

Write the sheets with `sprites` into a folder inside the project, then call `export_sprites` with `engine = "godot"`. It makes `<folder>.tscn`, an `AnimatedSprite2D` with every clip and direction (`play("attack_down_left")`), its origin on the ground under the character, and the same signal `event(name, clip)`. There is nothing to read with `imported`.

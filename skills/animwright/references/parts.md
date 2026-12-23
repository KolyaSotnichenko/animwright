# 2D characters made of parts

A `character.toml` with `kind = "parts"` describes pictures instead of a model. `cut` makes one from a two-legged 3D model. `rig`, `look`, `check`, `vary` and `sprites` work with it as usual. All places are in pixels of one common drawing of the figure at rest, x to the right and y down:

```toml
kind = "parts"
facing = "right"
ground = [157, 258]          # the point under the figure

[[part]]                     # from the front to the back
name = "arm"
image = "arm.png"
images = { open = "arm_open.png" }   # other pictures in the same place, for poses
at = [141, 165]              # top left corner of the picture in the drawing
pivot = [150, 167]           # the joint it turns around
parent = "body"

[[limb]]                     # two parts that bend so that the end goes where you put it
name = "leg_r"
parts = ["thigh_r", "shin_r", "foot_r"]   # the third is optional and keeps its own angle
tip = [155, 243]             # end of the second part
bend = "right"               # where the knee points
stands = true
```

Its clips have the same poses, keys, phases, `[lag]`, `loop` and `in_place`, but other channels:

| Channel | Meaning |
| --- | --- |
| a part | Its turn in degrees, clockwise, relative to its parent. Or `{ turn = 20, move = [right, up], scale = [1, 1], over = "head", image = "open" }`. `over` and `under` put it in front of or behind another part; they and `image` hold until the next key |
| a limb | `[right, up]` from where its end is at rest. Keep it equal between keys to keep the foot planted |
| `root` | `[right, up]` of the whole figure, but limbs stay where they are put, so for a jump raise them too |

In `[[vary]]` the channels are `head.turn`, `head.right`, `head.up`, `head.width`, `head.height` for a part, and `leg_r.right`, `leg_r.up` for a limb or `root`.

In `[require]`: `hit_frame` with `hit_with = "a part"`, `max_slide`, `max_below_ground`, `max_reach_miss` (pixels) and `max_turn` (degrees per frame).

# Objects: doors, turrets, vehicles, weapons, pickups

Anything that is not a body: `kind = "object"` in `character.toml`. The engine knows only stiff parts, what carries them and how they move, so describe the object yourself. A model may have a skeleton or be made of separate nodes. One solid mesh moves only as a whole.

1. Write only `kind` and `model`, call `rig`, and `look` at any clip with one empty key. `rig` lists every part with its pivot and its box, all as `[left, forward, up]`. If the front shows its back, add `forward = "-z"`. If it shows a side, `"+x"` or `"-x"`.
2. Then list the parts that move, each with an axis and limits:

```toml
kind = "object"
model = "Tank.glb"

[[part]]
name = "door"
bones = ["Door_Leaf", "Door_Handle"]  # nodes that move together. Left out: the node called `name`
turn = { axis = [0, 0, 1], limits = [0, 110] }
# pivot = [0.4, 0, 0]    # the hinge, if the node's own origin is not there
# parent = "wall"        # what carries it, if not what the model says

[[part]]
name = "wheel"
turn = { axis = [1, 0, 0], follows = "body.forward", ratio = 163.7 }  # 57.3 / radius: rolls by itself

[[part]]
name = "rod"
aim = "barrel"           # keeps pointing at another part, as pistons, springs and ropes do
through = ["barrel"]     # parts that it may pass through

[[part]]
name = "tread"
kind = "track"           # links that travel along the line through their own places
bones = ["Link_*"]       # all nodes that start so, by number; "Wheel#2" is the second of several with one name
slide = { follows = "body.forward", ratio = -1 }
# path = [[0, 0, 0], [0, 2, 1]]  # another line, for a conveyor or a sectional door; closed = true makes it a ring
```

A part without `slide`, `turn`, `size` and `aim` moves freely. If there is any `[[part]]`, nodes that you do not list stay with what carries them.

| Channel | Meaning |
| --- | --- |
| `body`, `body_turn`, `body_size` | The whole object: offset, `[pitch, yaw, roll]`, and size (1 is as made) |
| `<part>`, `<part>_turn`, `<part>_size` | The same for a part that moves freely, relative to what carries it |
| `<part>_turn` with an axis | One number, in degrees. About up it turns left, about left it pitches forward, about forward it leans right |
| `<part>_slide` | One number, in model units along the axis or the track |

A part that `follows` has no channel of its own. A follower can follow any channel, such as a second gear with `follows = "gear_turn", ratio = -0.5`.

**Timing of machines.** Between keys the engine speeds up and slows down softly, which suits a body and not always a machine. A key can say how it goes on: `ease = "linear"` (a motor), `"in"` (falls, slams), `"out"` (recoil, running out of speed), `"hold"` (stays, then jumps), or `ease = { door_turn = "in" }` for some channels. In a loop, `[advance]` says how much a channel grows each time:

```toml
loop = true
[advance]
body_turn = [0, 360, 0]  # a coin that keeps turning; one key is enough
```

What makes it look real: a heavy part starts late and stops with a small overswing, a door bounces once in its frame, recoil takes 1 or 2 frames and the return 8 or more, and what carries the moving part answers with a small movement of its own.

**Checks.** Parts past their limits, parts that pass through each other, and turns of 150 degrees or more in a frame, which a game shows the wrong way round. For fast wheels use a higher `fps`. Parts may go as deep into each other as the model has them at rest. `max_overlap` allows more, for example at hinges. The inside of an open or hollow model is not checked, only its walls if they have thickness, so look as well. The ground is checked only if `max_below_ground` is set: set it for what lands or rolls. A strike needs `hit_with = "<part>"` and is measured at the far end of the part. `hit_frame` may be anywhere from its fastest frame to its full reach.

`side = "top"` in `look` shows the object from above. Examples: turret (fire), fridge (open), digger (dig: treads, wheels and cylinders that follow).

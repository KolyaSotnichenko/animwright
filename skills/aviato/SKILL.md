---
name: aviato
description: Make or fix a game animation of a person, an animal or any other creature with Aviato, in 3D or 2D. Use when asked to create, change or check a clip such as an idle, walk, run, flight, attack, hit or death, to turn a clip into sprites, to align a sprite sheet, or to give a skeleton to a model that has none.
---

# Making an animation with Aviato

A clip is a TOML file of named poses and timed keys. You write poses; the engine solves the joints. You are the animator: look at every result before you go on.

`look`, `check`, `vary`, `rig`, `joints`, `bind`, `sprites`, `align` and `cut` exist as MCP tools and as commands. `feedback` and `close_mark` are MCP tools. The MCP tools show pictures directly. After a command, open the PNG it wrote.

## Work in this order

Start with `feedback`: the person's open marks, what they accepted and what they like. They may be watching in the Aviato window, so pass `note` to `look`: what you saw and what you changed, in their language. If a tool says that the person asked you to stop, stop.

1. **Plan.** Name the phases and the frame of each, for example ready 0, wind-up 7, hit 12, follow-through 14, ready 26. Copy the nearest existing clip instead of starting empty. If the model came with its own animations, `rig` names them, and `look` with `clip = "own:<name>"` shows one: a good reference for the style and the timing.
2. **Main poses only.** Write one key per phase, then `look`. Each pose must read as a silhouette. Do not add in-between keys until it does.
3. **Timing.** Set what must hold in `[require]`, such as `hit_frame`. Let the wind-up take longer than the strike. Hold the end pose a few frames. Use `[lag]` so the arms, head and weapon trail the body.
4. **Fix one thing.** Say what is wrong and at which frame, change only that, and `look` again with `before` set to the version before, whose path `look` gave you (with the command, copy the file first). If it got worse, copy that version back.
5. **Vary.** When the motion works but is not lively enough, add `[[vary]]` and use `vary`. Put them in a folder of their own. Choose by eye from the sheet: number 1 is only the one with the calmest measurements.
6. **Stop** when the checks pass and you see nothing wrong. Close each mark that you fixed with `close_mark`. After two changes in a row without improvement, show the best version and ask.

Passing checks means nothing is broken. It does not mean that the motion looks alive.

## Reading the sheet

- First two rows: the whole motion from the front and from the character's right side. If the weapon or the body hides the limb that matters, ask `look` for `side = left`, or for up to four `frames` twice as large. The next two, for a strike: every frame around the fastest moment.
- Orange line: path of the weapon tip, or of what `hit_with` names, over the last five frames. It should be an arc, without corners.
- Green and blue marks: the right and the left foot stand on the ground.
- Blue shape behind: the version before.

## Clip file

```toml
name = "attack"
frames = 26          # index of the last frame; in a loop it repeats frame 0, so do not key it
fps = 24
# loop = true        # idle, walk, run
# in_place = true    # the ground moves under the character, as in a run cycle

[require]
hit_frame = 12       # the striking part is fastest here, give or take one frame
# hit_with = "foot_r" # what strikes, if not the weapon: any bone that `rig` lists, such as foot_r or hand_l
# max_foot_slide, max_below_ground, max_reach_miss (model units), max_limb_turn (degrees per frame)

[lag]                # frames by which a channel trails the body
arm_l = 1.0

[pose.stance]
hips = [0, 0, -0.055]
weapon = [0.15, 0.85, 0.55]

[[key]]
frame = 0
pose = "stance"
phase = "ready"

[[key]]
frame = 12
pose = "stance"      # start from this pose
phase = "hit"
[key.set]            # and change these channels
chest = [10, 20, 4]
```

Start with `rig`: it lists the bones and channels of this model. If its first bone is `body`, it is a creature: read "Creatures" below for its channels.

A pose is the whole body: a channel that it leaves out is at rest there (arms down, feet on the ground). A key without `pose` sets only the channels under `[key.set]`; the others keep moving between their own keys.

## Channels of a two-legged character

Vectors are `[left, forward, up]`, so the character's right is negative. Turns are `[pitch, yaw, roll]` in degrees: positive bends forward, turns left, leans left.

| Channel | Meaning |
| --- | --- |
| `hips` | Offset from standing height, in model units. Lower the hips to bend the knees |
| `hips_turn`, `spine`, `chest`, `head` | Turn relative to the part below. They add up, so turn the head back when the chest turns |
| `arm_r`, `arm_l` | Direction from shoulder to wrist, relative to the chest |
| `reach_r`, `reach_l` | Arm extension, 1 is straight |
| `elbow_r`, `elbow_l` | Where the elbow points while the arm hangs |
| `weapon` | Direction of the weapon, relative to the chest |
| `hand_l` | Turn of the left hand relative to the forearm |
| `foot_r`, `foot_l` | Offset of the foot from its rest place on the ground. Keep it equal between keys to keep the foot planted |
| `foot_r_turn`, `foot_l_turn` | `[pitch, yaw]`: positive pitch lifts the heel, negative lifts the toes |
| `knee_r`, `knee_l` | Where the knee points |

`rig` shows the size of the model. A step longer than the leg makes the foot miss its target.

## Creatures

Any body that is not a person on two legs: four legs, eight, wings, none. `kind = "creature"` in `character.toml`. The engine finds the parts by itself, and `rig` lists them with the joints of each. `[left, forward, up]` and `[pitch, yaw, roll]` mean the same as above. Positive pitch lowers what points forward, such as a neck or a head, and lifts what points back, such as a tail.

| Channel | Meaning |
| --- | --- |
| `body`, `body_turn` | Offset and turn of the trunk. Standing paws stay where they are |
| `leg_front_l`, `leg_2_r`, ... | Offset of the paw from its rest place on the ground, in model units |
| `<leg>_turn` | `[pitch, yaw]` of the paw: positive pitch lifts the heel, negative lifts the toes. Legs that end in a tip, like a spider's, have none |
| `<leg>_knee` | Swings the middle of the leg outward, in degrees |
| `legs_hang` | 0: paws belong to the ground. 1: legs move with the body, for flight |
| `spine`, `neck`, `head`, `tail`, `jaw`, ... | Turn of the whole part, shared by its bones. They add up along the body, so turn the head back when the neck turns |
| `<part>_curl` | Bends a part of several bones into an S and keeps the direction of its tip |
| `wing_l`, `fin_r`, `ear_l`, ... | `[up, forward, twist]`. The same numbers on both sides are mirrored |
| `wing_l_1`, `wing_l_2`, ... | An extra turn of one bone of the wing, for example to fold it |

`[lag]` works for every channel. `[trail]` makes a wave run along a part of several bones: each bone comes so many frames after the one before it.

```toml
[trail]
tail = 1.5           # negative: the tip leads
```

**Walk and run cycles** (`loop = true`, `in_place = true`): a standing paw must go back at an even speed, the same for all paws, or it slides. Key it four times: where it lands (`up` 0), where it leaves (`up` 0), and, because the curve rounds its corners, one frame before landing a little further forward and in the air, and one frame after leaving a little further back and in the air. Add one key in the middle of the swing for the height. The orders of a four-legged animal:

- walk: hind left, front left, hind right, front right, a quarter of the cycle apart; each paw stands for 60 to 70 % of it;
- trot: diagonal pairs together, half a cycle apart;
- gallop: both hind paws almost together, a stretch, both front paws, then all four gathered in the air. The spine bends down as they gather and straightens as they stretch.

Eight legs: move 1 and 3 on one side with 2 and 4 on the other, half a cycle apart, or run a wave from the back to the front. Keep the body almost still.

**Other bodies:**

- Flight: `legs_hang = 1`, `body` up. The down stroke is stretched and slower at its end, on the up stroke the wing folds (`_curl`). Give wings a `[trail]` of about 0.7, and let the body rise on the down stroke.
- Fish and snakes: swing `tail` left and right with a `[trail]`, so that the wave runs backwards. The head turns against it by a little. If the model has bones both before and after `body`, the front part needs the opposite sign and a negative trail.
- Bites: `hit_with = "head"`. The body and the neck draw back and down, then the body leads and the head follows.

**When the build is found wrong** (see `rig` and `look`), say it in `character.toml`:

```toml
kind = "creature"
model = "Beast.glb"
forward = "-z"       # where the front is in the file: +x, -x, +z or -z
root = "Pelvis"      # the bone that carries the body

[[part]]             # if there is any, list all of them, each after the part that carries it
name = "leg_front_l" # mirrored parts end in _l and _r
kind = "leg"         # leg stands on the ground, chain bends, wing is a mirrored chain
bones = ["Shoulder_L", "Elbow_L", "Wrist_L", "Paw_L"]
# foot = true        # leg only: the last bone is a paw that lies on the ground
# toes = "Toes_L"    # leg only: stays on the ground when the heel lifts
```

Clips to start from are in the repository under `examples`: wolf (walk, gallop, bite), eagle (fly), spider (walk), piranha (swim), dragon (roar), snake (slither, strike).

## Variants

```toml
[[vary]]
name = "twist"
change = "scale"     # scale multiplies, add adds, move shifts the keys in time (no channels)
range = [0.7, 1.4]
keys = [7, 12]       # frames of existing keys
channels = ["hips_turn.yaw", "chest.yaw"]
```

`vary` writes each kept variant as a clip. To use one, copy it over the clip.

## A model without a skeleton

1. Call `joints` with the GLB. It writes `<model>.rig.toml` and shows the model from the front and the side with rulers in percent of its height. A two-legged model gets guessed joints. For any other body pass `kind = "creature"` and mark them yourself.
2. **Check the direction first.** In the side view the model must look to the right. If it does not, set `facing` to the axis along which it looks (`"+z"`, `"-z"`, `"+x"`, `"-x"`), or `up = "z"` if it lies down, and call `joints` with `guess`.
3. Compare every joint with the picture, first those with a `?`. A joint sits where the limb bends, in the middle of its thickness: `upper_arm` is the shoulder, `lower_arm` the elbow, `hand` the wrist, `upper_leg` the hip socket, `lower_leg` the knee, `foot` the ankle, `toes` the ball of the foot, `head` where the skull meets the neck. Armour, hair and wide clothes mislead the guess. Use `near` for a close look at one joint.
4. Edit the file and call `joints` again until nothing is off. Leave out `forward` to put a joint in the middle of the body. Leave out the `_r` joint when it mirrors the `_l` one.
5. Call `bind`. Look at each test pose: does the elbow bend at the elbow, does the armpit or the hip collapse, does a hard part bend? Skin stretched near a bone usually means that this joint or its neighbour is off. Move it and bind again.

```toml
facing = "+z"
height = 1.8                      # metres, if the model has another size
hide = ["Stand"]                  # nodes that are not part of the body
# replace_skeleton = true         # throw away a skeleton that is there but bad

[rigid]                           # hard things that follow one joint: node = joint
Sword = "hand_r"

[joints.lower_arm_l]
left = 26.0
up = 78.5
forward = -1.0
```

A creature's joints also need `parent`; exactly one, `pelvis`, has none. Say how they move with `[[part]]`: `kind` is `leg`, `chain` (spine, neck, head, tail) or `wing`, and `bones` go from the body outwards. For a leg, `foot = true` says that its last bone lies on the ground, and `toes` names a joint after it. Do not call a part `body`. Name the sides `_l` and `_r`.

```toml
kind = "creature"

[joints.pelvis]
left = 0.0
up = 60.0
forward = -20.0

[joints.leg_back_l_1]             # leg_back_r_1 mirrors it
left = 9.0
up = 58.0
forward = -24.0
parent = "pelvis"

[[part]]
name = "leg_back_l"
kind = "leg"
bones = ["leg_back_l_1", "leg_back_l_2", "leg_back_l_3"]
```

## Sprites

`sprites` draws a finished clip from 8 directions and writes a PNG atlas and a JSON. `sprites.toml` beside the character holds the look of the whole set, so that the character keeps its size from clip to clip. Everything in it may be left out:

```toml
size = 96            # side of a frame in pixels; a clip that does not fit gets larger frames
height = 48          # height of the standing character in pixels
frames = 12          # frames to keep of each clip; the hit and the named phases stay
directions = ["right", "down_right", "down", "down_left", "left", "up_left", "up", "up_right"]
tilt = 30            # how far the camera looks down: 0 for a side-scroller, 30 to 45 for a view from above
pixel = true         # solid pixels without smoothing
# colors = 24        # one palette for the whole clip
```

Look at the result in its own size: a pose that reads in 3D may be lost at 48 pixels. Then make the pose wider or the frame larger. If two phases fall on one kept frame, raise `frames`.

## 2D characters made of parts

A `character.toml` with `kind = "parts"` describes pictures instead of a model. `cut` makes one from a two-legged 3D model. `rig`, `look`, `check` and `sprites` work with it as usual; `vary` does not yet. All places are in pixels of one common drawing of the figure at rest, x to the right and y down:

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

In `[require]`: `hit_frame` with `hit_with = "a part"`, `max_slide`, `max_below_ground`, `max_reach_miss` (pixels) and `max_turn` (degrees per frame).

## Ready-made sprites

Frames that were drawn or generated one by one stand in slightly different places. Write a job file beside them and call `align`:

```toml
name = "walk"
sheet = "walk.png"           # or images = ["walk_0.png", "walk_1.png"]
grid = [8, 1]                # columns and rows; without it the drawings are found by the space around them
# count = 7                  # when the last cells are empty
fps = 12
loop = true
across = "match"             # by what looks the same; or "middle", "keep"
down = "ground"              # the lowest point stands on the ground; "match", or "keep" for a jump
# same_height = true         # when the figure changes its size from frame to frame; not for crouching
# height = 64                # height of the figure in the result
pixel = true
[shift]                      # corrections by hand, [right, up] in pixels of the source
3 = [1, 0]
```

In "all frames before" and "after" what stands still must be sharp. An even background is removed; `clear_background = false` keeps it.

## Another character

`aviato carry <character.toml> <other/character.toml>` takes the whole set to another character of the same kind. Steps are fitted to the new legs and every clip is checked. Fix only the clips that fail there, and look at the rest once: another body can pass every check and still look wrong.

## Common mistakes

- **Foot slides:** its `foot_*` or the yaw in `foot_*_turn` differs between keys while it stands. To step, key the foot in the air (`up` about 0.06) between the two places.
- **Out of reach:** lower the hips, move them towards the foot, or shorten the step.
- **Limb snaps round:** two keys are too far apart in too few frames. Add a frame or a key on the way.
- **Jump or step in the air:** `foot_*` and the legs of a creature are measured from the ground, not from the body, so raise the feet together with the hips, or use `legs_hang` on a creature. On landing, put the feet down first and let the hips sink after them.
- **Strike has no force:** "the strike is weak" means that the same limb moves almost as fast at another moment, often while it is lifted. Slow that part down or give the strike fewer frames. Then the hips should lead, then the chest, then the arm, and the body must move into the blow.
- **Fall looks weightless:** speed up towards the ground, land part by part, and leave the weapon and limbs lying on the ground.

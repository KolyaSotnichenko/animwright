---
name: aviato
description: Make or fix a game character animation with Aviato, in 3D or 2D. Use when asked to create, change or check a clip such as an idle, run, attack, hit or death, to turn a clip into sprites, or to align a sprite sheet.
---

# Making an animation with Aviato

A clip is a TOML file of named poses and timed keys. You write poses; the engine solves the joints. You are the animator: look at every result before you go on.

`look`, `check`, `vary`, `rig`, `pose`, `sprites`, `align` and `cut` exist as MCP tools and as commands. `from_video` is the command `aviato video`. `feedback` and `close_mark` are MCP tools. The MCP tools show pictures directly. After a command, open the PNG it wrote.

## Work in this order

Start with `feedback`: the person's open marks, what they accepted and what they like. They may be watching in the Aviato window, so pass `note` to `look`: what you saw and what you changed, in their language. If a tool says that the person asked you to stop, stop.

1. **Plan.** Name the phases and the frame of each, for example ready 0, wind-up 7, hit 12, follow-through 14, ready 26. Copy the nearest existing clip instead of starting empty.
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

A pose is the whole body: a channel that it leaves out is at rest there (arms down, feet on the ground). A key without `pose` sets only the channels under `[key.set]`; the others keep moving between their own keys.

## From a video

If the person gives a video of someone doing the move, there are two ways.

**Take the motion from it** with `from_video`, for a character with two legs. It needs GEM-X and a graphics card on this computer. The tool says if they are missing; then use the second way. Cut out only the move with `start` and `duration`. If the video is in slow motion, set `slowed`: 2 for half speed. The tool writes a clip like this one:

```toml
[base]
recording = "motion/punch.json"  # every frame of the recorded motion
from = 0                         # frame of the recording at frame 0 of the clip
speed = 2.0                      # plays the recording twice as fast
fade = 4                         # frames over which a changed channel returns to the recording
skip = ["knee_l"]                # channels to leave out of the recording

[[key]]
frame = 14
phase = "hit"                    # a key with only a phase names the moment and changes nothing
[key.set]
reach_r = 0.98                   # exactly this at frame 14, as recorded `fade` frames away
```

Over a recording a key changes only the channels that it or its pose names. Work like this:

1. `look`. The top row is the video at the same frames. Compare the silhouettes first, and check that the character faces the right way; if not, call `from_video` again with `turn`. That is quick, and your keys stay.
2. Cut the clip: raise `from`, lower `frames`, and move the keys to match.
3. Read the recorded values at the moments that matter with `pose`, and key what should be stronger or cleaner. Exaggerate the wind-up and the hit: real people move less than game characters. Models get knees, wrists and hidden arms wrong most often.
4. To hold a change for longer, repeat the key at both ends of the stretch, not more than twice `fade` frames apart.

The weapon and `hand_l` are not in a recording, so pose them. If the legs were not in the picture, pose `hips`, `foot_*` and `knee_*` too.

**Pose after it.** This works for any 3D character and needs only FFmpeg. Put the video into the clip, and `look` shows it above the result:

```toml
[reference]
video = "punch.mp4"
start = 1.4          # second of the video at frame 0
speed = 1.0          # 2 for a video at half speed
```

## Channels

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

## Common mistakes

- **Foot slides:** its `foot_*` or the yaw in `foot_*_turn` differs between keys while it stands. To step, key the foot in the air (`up` about 0.06) between the two places.
- **Out of reach:** lower the hips, move them towards the foot, or shorten the step.
- **Limb snaps round:** two keys are too far apart in too few frames. Add a frame or a key on the way.
- **Jump or step in the air:** `foot_*` is measured from the ground, not from the hips, so raise the feet together with the hips. On landing, put the feet down first and let the hips sink after them.
- **Strike has no force:** "the strike is weak" means that the same limb moves almost as fast at another moment, often while it is lifted. Slow that part down or give the strike fewer frames. Then the hips should lead, then the chest, then the arm, and the body must move into the blow.
- **Fall looks weightless:** speed up towards the ground, land part by part, and leave the weapon and limbs lying on the ground.

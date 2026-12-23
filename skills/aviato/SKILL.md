---
name: aviato
description: Make or fix a game character animation with Aviato. Use when asked to create, change or check a clip such as an idle, run, attack, hit or death, or to give a skeleton to a model that has none.
---

# Making an animation with Aviato

A clip is a TOML file of named poses and timed keys. You write poses; the engine solves the joints. You are the animator: look at every result before you go on.

`look`, `check`, `vary`, `rig`, `joints` and `bind` exist as MCP tools and as commands. `feedback` and `close_mark` are MCP tools. The MCP tools show pictures directly. After a command, open the PNG it wrote.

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

## Common mistakes

- **Foot slides:** its `foot_*` or the yaw in `foot_*_turn` differs between keys while it stands. To step, key the foot in the air (`up` about 0.06) between the two places.
- **Out of reach:** lower the hips, move them towards the foot, or shorten the step.
- **Limb snaps round:** two keys are too far apart in too few frames. Add a frame or a key on the way.
- **Jump or step in the air:** `foot_*` is measured from the ground, not from the hips, so raise the feet together with the hips. On landing, put the feet down first and let the hips sink after them.
- **Strike has no force:** "the strike is weak" means that the same limb moves almost as fast at another moment, often while it is lifted. Slow that part down or give the strike fewer frames. Then the hips should lead, then the chest, then the arm, and the body must move into the blow.
- **Fall looks weightless:** speed up towards the ground, land part by part, and leave the weapon and limbs lying on the ground.

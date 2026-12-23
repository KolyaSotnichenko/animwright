---
name: aviato
description: Make or fix a game animation of a person, an animal or any other creature with Aviato. Use when asked to create, change or check a clip such as an idle, walk, run, flight, attack, hit or death.
---

# Making an animation with Aviato

A clip is a TOML file of named poses and timed keys. You write poses; the engine solves the joints. You are the animator: look at every result before you go on.

`look`, `check`, `vary` and `rig` exist as MCP tools and as commands. `feedback` and `close_mark` are MCP tools. The MCP tools show pictures directly. After a command, open the PNG it wrote.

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

## Common mistakes

- **Foot slides:** its `foot_*` or the yaw in `foot_*_turn` differs between keys while it stands. To step, key the foot in the air (`up` about 0.06) between the two places.
- **Out of reach:** lower the hips, move them towards the foot, or shorten the step.
- **Limb snaps round:** two keys are too far apart in too few frames. Add a frame or a key on the way.
- **Jump or step in the air:** `foot_*` and the legs of a creature are measured from the ground, not from the body, so raise the feet together with the hips, or use `legs_hang` on a creature. On landing, put the feet down first and let the hips sink after them.
- **Strike has no force:** "the strike is weak" means that the same limb moves almost as fast at another moment, often while it is lifted. Slow that part down or give the strike fewer frames. Then the hips should lead, then the chest, then the arm, and the body must move into the blow.
- **Fall looks weightless:** speed up towards the ground, land part by part, and leave the weapon and limbs lying on the ground.

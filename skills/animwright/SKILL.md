---
name: animwright
description: Make, change or check game animations with Animwright, in 3D or 2D, of a person, an animal, any other creature or an object. Use it whenever someone wants something in a game to move (idle, walk, run, flight, jump, attack, hit, death, a door, turret, vehicle, reload or pickup), says that a motion looks weak, stiff, floaty or slides, works in a folder with a character.toml, has a model without a skeleton, wants clips in Unreal, Godot, Unity or another engine or as sprites, or has a sprite sheet that trembles, even if they do not name Animwright. Not for animating web pages, interfaces or video.
---

# Making an animation with Animwright

A clip is a TOML file of named poses and timed keys. You write poses; the engine solves the joints. You are the animator: look at every result before you go on.

`look`, `check`, `vary`, `rig`, `joints`, `bind`, `sprites`, `align`, `cut`, `unreal`, `unreal_sprites`, `export`, `export_sprites`, `imported`, `show` and `guide` exist as MCP tools and as commands. `feedback` and `close_mark` are MCP tools only, `solve` and `carry` commands only. The MCP tools show pictures directly. After a command, open the PNG it wrote.

This guide writes a command as `animwright <command>`; `animwright help` lists them. If the shell does not know `animwright`, use the program of the installed app in its place:

- Mac: `/Applications/Animwright.app/Contents/MacOS/animwright-app`
- Windows: `%LOCALAPPDATA%\Animwright\animwright-app.exe`
- Linux: `animwright-app`

Read a topic only when the work needs it. Each is a file beside this one; without the files, call `guide` with the topic, or run `animwright guide <topic>`.

| Topic | Read it when |
| --- | --- |
| [moves](references/moves.md) | you make a new 3D clip of a two-legged character: recipes with timing and poses for a walk, run, strike, jump, hit, fall, idle, and a pose to start from |
| [creatures](references/creatures.md) | `character.toml` has `kind = "creature"`, or the body is not a person on two legs |
| [objects](references/objects.md) | `kind = "object"`, or a door, machine, vehicle, weapon or pickup must move |
| [details](references/details.md) | fingers, a grip, a face, speech or cloth matter |
| [autorig](references/autorig.md) | the model has no skeleton, or a bad one, or is sculpted in one piece with its hair and clothes |
| [unreal](references/unreal.md) | clips or sprites go into Unreal Engine |
| [godot](references/godot.md) | clips or sprites go into Godot |
| [unity](references/unity.md) | clips or sprites go into Unity |
| [glb](references/glb.md) | clips go into any other engine, or into code of your own |
| [sprites](references/sprites.md) | a clip must become sprites |
| [parts](references/parts.md) | `character.toml` has `kind = "parts"`, or a 2D character is wanted |
| [align](references/align.md) | ready-made sprites tremble or stand unevenly |

## Where the character lives

A character is a folder with the model, `character.toml` and `clips`. It is the person's work, so keep it where they will find it next month: beside their model or in their game's project. If you work in a temporary or hidden folder, such as the scratch folder of a chat without a project, it is deleted together with the chat: make the character in the person's `Documents/Animwright/<name>` instead. If it is already in such a folder, the tools warn you: copy the whole folder there and go on in the copy. When a tool says that the person keeps the character in another folder now, go on in that one. If you cannot write there, tell the person that the work will be lost with the chat and which folder to move. Name the full path in your answer.

## Work in this order

If you have the MCP tools, start with `feedback`: the person's open marks, what they accepted and what they like. They may be watching in the Animwright window, so pass `note` to `look`: what you saw and what you changed, in their language. If a tool says that the person asked you to stop, stop.

1. **Plan.** Run `rig`: it lists the bones, channels and size of this model. If its first bone is `body`, it is a creature or an object, with other channels than those below. If the model came with its own animations, `rig` names them, and `look` with `clip = "own:<name>"` shows one: a good reference for the style and the timing. They cannot be edited, checked or used with `before`. Name the phases and the frame of each, for example ready 0, wind-up 7, hit 12, follow-through 14, ready 26. Start from the nearest clip of this character, or else from the recipe in `moves`.
2. **Main poses only.** Write one key per phase, then `look`. Each pose must read as a silhouette. Do not add in-between keys until it does.
3. **Look close.** `look` with `frames` for the two to four poses that matter most, twice as large. A raised arm can be inside the head, and a hand or the weapon inside the body or leg, while every check passes: nothing measures that, and on the small pictures you will miss it.
4. **Timing.** Set what must hold in `[require]`, such as `hit_frame`. Let the wind-up take longer than the strike. Hold the end pose a few frames. Use `[lag]` so the arms, head and weapon trail the body.
5. **Fix one thing.** Say what is wrong and at which frame, change only that, and `look` again with `before` set to the version before, whose path `look` gave you (with the command, copy the file first). If it got worse, copy that version back.
6. **Vary.** When the motion works but is not lively enough, add `[[vary]]` and use `vary`.
7. **Stop** when the checks pass and you see nothing wrong. Close each mark that you fixed with `close_mark`. After two changes in a row without improvement, show the best version and ask.
8. **Show it.** Call `show` with the character and the clip: the Animwright window opens on it, also when it is already running. The person has not seen your pictures, and a file path or an exported GLB does not show them the motion. Do this without being asked, also when you stop to ask, and whenever they want to see or open a clip. Do not start the app yourself, which shows only its launch screen. If `show` says that the person may not see it, tell them how: start Animwright, press the folder button and choose the character's folder, whose full path you give.

Passing checks means nothing is broken. It does not mean that the motion looks alive. Each `look` costs more than this whole guide and already contains the check, so change everything that one fault needs before the next look, and use `check` alone when only a number is in question.

## Reading the sheet

- First two rows: the whole motion from the front and from the character's right side. If the weapon or the body hides the limb that matters, ask for `side = left`. The next two, for a strike: every frame around the fastest moment.
- The first rows show eight moments, so a long recovery or a landing may fall between them. Ask for those with `frames`, up to four at a time.
- Orange line: path of the weapon tip, or of what `hit_with` names, over the last five frames, one point per frame. It should follow an arc and not turn back on itself.
- Green and blue marks, and `#` in the text: the right and the left foot stand on the ground.
- Blue shape behind: the version before.
- The sheet is too small for fingers, a face or a cape. After changing them ask for `zoom`: `face`, `hand_r`, `hand_l` or `cloth`. A joint as `zoom`, such as `chest`, `hips` or `upper_arm_r`, shows what is around it from the front and from `side` (also `back`). Torn or creased skin is only visible there, and no check finds it.
- A problem names its worst stretch of frames only. The same fault can be in other frames, so fix it in every key that shares the pose.

## Clip file

```toml
name = "attack"
frames = 26          # index of the last frame; in a loop it repeats frame 0, so do not key it
fps = 24
# loop = true        # idle, walk, run
# in_place = true    # the ground moves under the character, as in a walk or run cycle

[require]
hit_frame = 12       # the striking part is fastest here, give or take one frame
# hit_with = "foot_r" # what strikes, if not the weapon: any bone that `rig` lists, such as foot_r or hand_l
# max_foot_slide, max_below_ground, max_reach_miss (model units), max_limb_turn (degrees per frame),
# max_finger_bend, max_eye_turn (degrees), max_cloth_overlap (model units)

[lag]                # frames by which a channel trails the body: any channel name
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

A clip has at most 7200 `frames` (two minutes at 60 fps) and an `fps` of at most 240.

A pose is the whole body: a channel that it leaves out is at rest there (arms down, feet on the ground). A key without `pose` sets only the channels under `[key.set]`; the others keep moving between their own keys. Write the keys in the order of their frames.

**Between keys** a channel follows a smooth curve that never goes past a key. Where its direction turns back, and at the first and last key of a clip that does not loop, its speed is zero. So a movement is fastest in the middle between two such keys, not on a key. To be fastest at the hit, the hit pose must be passed through: key the follow-through further along the same path one to three frames later.

A key can also say how it goes on to the next: `ease = "linear"`, `"in"` (gathers speed, as in a fall), `"out"` (runs out of speed) or `"hold"` (stays, then jumps), or only for some channels, `ease = { hips = "in" }`.

## Channels of a two-legged character

Vectors are `[left, forward, up]`, so the character's right is negative. Turns are `[pitch, yaw, roll]` in degrees: positive bends forward, turns left, leans left.

| Channel | Meaning |
| --- | --- |
| `hips` | Offset from their place in the model, in model units. Lower the hips to bend the knees. `rig` tells the height at which the legs are straight, `check` how far the knees bend |
| `hips_turn`, `spine`, `chest`, `head` | Turn relative to the part below. They add up, so turn the head back when the chest turns |
| `arm_r`, `arm_l` | Direction from shoulder to wrist, relative to the chest |
| `reach_r`, `reach_l` | Arm extension, 1 is straight |
| `elbow_r`, `elbow_l` | Where the elbow points while the arm hangs; it turns with the arm. Under a raised arm it hangs down if this points away from where the arm goes: `[0.5, -1, 0]` for a right arm that goes right and forward. `rig` prints the arms as the model was made |
| `weapon` | Direction of the weapon, relative to the chest |
| `hand_l` | Turn of the left hand relative to the forearm |
| `foot_r`, `foot_l` | Offset of the foot from its rest place on the ground, not from the hips |
| `foot_r_turn`, `foot_l_turn` | `[pitch, yaw]`: positive pitch lifts the heel, negative lifts the toes |
| `knee_r`, `knee_l` | Where the knee points |

**Arms and weapon lean with the chest.** Decide where they point in the world, `[l, f, u]`, then turn that back by what `hips_turn`, `spine` and `chest` add up to, yaw Y and pitch P:

```
left    = l·cos Y − f·sin Y
ahead   = l·sin Y + f·cos Y
forward = ahead·cos P − u·sin P
up      = ahead·sin P + u·cos P
```

For more than two or three keys let a short script do it. For example, at P = 40 an arm that hangs straight down is `[0, 0.64, -0.77]`, and a level sword is `[0, 0.77, 0.64]`. Without this the weapon of a bent character goes into the ground, and that of a turned one into the head.

A long weapon cannot point far down: its `u` in the world must stay above −(height of the hand − half the width of the blade) / length. `rig` gives the length, and the command `animwright solve <character.toml> <clip.toml>` prints where the hand and the tip are in every frame. There the second number is backwards, not forward.

**Feet.** Keep `foot_*` and its yaw equal between keys to keep the foot planted. To step, key the foot in the air between the two places. With `in_place` the opposite holds: a standing foot moves back at an even speed, see `moves`.

## Variants

```toml
[[vary]]
name = "twist"
change = "scale"     # scale multiplies, add adds, move shifts the keys in time (no channels)
range = [0.7, 1.4]
keys = [7, 12]       # frames of existing keys
channels = ["hips_turn.yaw", "chest.yaw"]
```

`vary` writes each kept variant as a clip, so give it a folder of its own. Choose by eye from the sheet: number 1 is only the one with the calmest measurements. To use one, copy it over the clip.

## Another character

`animwright carry <character.toml> <other/character.toml>` takes the whole set to another character of the same kind. Steps are fitted to the new legs and every clip is checked. Motion files added to it (`motions/`) go along where the bones suit. Fix only the clips that fail there, and look at the rest once: another body can pass every check and still look wrong.

## Common mistakes

- **Foot slides:** its `foot_*` or the yaw in `foot_*_turn` differs between keys while it stands.
- **Out of reach:** lower the hips, move them towards the foot, or shorten the step.
- **Limb snaps round:** two keys are too far apart in too few frames. Add a frame or a key on the way.
- **Weapon or hand below the ground:** the chest leans, see above. Or `[lag]` still carries it down after the body has stopped: lower its lag, and key it a little higher at the landing.
- **Jump or step in the air:** raise the feet together with the hips, or use `legs_hang` on a creature. On landing, put the feet down first and let the hips sink after them.
- **Body comes through the cloth, or the cloth stretches:** the body moves too far in one frame there. Give it a frame more, or make the cloth stiffer. If it is crushed where nobody sees it, set `max_cloth_overlap`.
- **Body comes through a shirt, belt or other piece that lies over it, or the piece stands off, comes apart or is crushed** (checked for a model that Animwright gave a skeleton): the pose in those frames bends further than the skin allows. Bend less there. If the pictures show nothing wrong, `max_cloth_overlap` raises the limit for all but a crushed piece.
- **Strike at the wrong frame:** a key stands on the hit and the motion slows into it. Read "Between keys". `hit_frame` allows one frame either way; when the person named an exact frame, read the frame that `check` prints. If it is too early, key the weapon one frame before the hit, only a little past the top of its path; if too late, shorten what follows the hit.
- **Strike has no force:** "the strike is weak" means that the same limb moves almost as fast at another moment, often while it is lifted. Slow that part down or give the strike fewer frames. Then the hips should lead, then the chest, then the arm, and the body must move into the blow.

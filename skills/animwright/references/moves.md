# Recipes for moves

Lengths are given in L, the height of the hip joint: `up` of `upper_leg_r` in `rig`. Multiply before you write them. Times are for 24 fps. The numbers are places to start from, not targets: a tired, heavy or proud character differs in exactly these.

Contents: starting pose, idle, walk and run, strike, jump, hit, fall, kneeling, reaching the ground and lying.

## Starting pose

A guard with a one-handed weapon, for idle, strikes and hits. Every clip of a set should begin and end in the same pose, so that the game can join them.

```toml
[pose.stance]                  # hips and feet for L = 0.52
hips = [0, 0, -0.055]
hips_turn = [4, -18, 0]        # right shoulder back
spine = [3, 0, 0]
chest = [2, -6, 0]
head = [-6, 22, 0]             # looks ahead again
foot_r = [-0.05, -0.1, 0]
foot_l = [0.05, 0.1, 0]
foot_r_turn = [0, -32]
foot_l_turn = [0, -4]
arm_r = [-0.5, 0.35, -0.75]
reach_r = 0.8
elbow_r = [-0.7, -1, -0.2]
weapon = [0.15, 0.85, 0.55]
arm_l = [0.45, 0.55, -0.7]
reach_l = 0.72
elbow_l = [0.9, -0.6, -0.4]
```

Without a weapon leave out `weapon`.

## Idle

A loop of 48 to 72 frames with the feet planted. Two keys are enough: the stance, and halfway the hips 0.07 L lower and a little to one side, the spine 4 degrees further forward, the chest back by 7. The life comes from `[lag]`, growing outwards: spine 2, chest 4, arms 5, head 6, weapon 7.

## Walk and run

Use `loop` and `in_place`. The second half is the first with left and right exchanged; change it a little only for a limp or a wound.

The foot that stands must move back by the same distance in every frame. The curve stops where a movement turns round, so do not let the foot turn round on the ground: swing it a little too far forward in the air one frame before contact, and let it go on back in the air after it leaves. Here the foot keys between the main poses are needed from the start. The checks count a foot as standing only when its ball is down, so look yourself whether the heel slides at contact.

Speed in the game = distance per frame × fps. Tell the person that number, or the feet will slide in the engine.

In a calm walk the standing knee bends about 5 to 30 degrees. `check` prints it but does not judge it: twice that is a crouch. Raise the hips then, above 0 if the model was made with its legs apart (see `upright` in `rig`).

A walk that passes the checks, for L = 0.52, at 0.32 units per second:

```toml
frames = 24
fps = 24
loop = true
in_place = true

[[key]]
frame = 0
phase = "right contact"        # legs widest apart, heel down first
[key.set]
hips = [0, 0, -0.06]
hips_turn = [4, 8, 0]          # the right hip goes forward with the right foot
chest = [2, -14, 0]            # the chest turns against the hips
head = [-6, 6, 0]
foot_r = [0.04, 0.16, 0]
foot_r_turn = [-14, 0]
foot_l = [-0.04, -0.16, 0]
foot_l_turn = [25, 0]
arm_r = [-0.4, -0.35, -0.85]   # each arm goes with the opposite leg
arm_l = [0.4, 0.5, -0.8]
reach_r = 0.9
reach_l = 0.85
weapon = [-0.2, 0.95, 0.25]

[[key]]
frame = 3
phase = "right sinks"          # lowest: the weight arrives
[key.set]
hips = [-0.02, 0, -0.085]
foot_r = [0.04, 0.08, 0]
foot_r_turn = [0, 0]
foot_l = [-0.04, -0.22, 0.05]  # already in the air, still going back
foot_l_turn = [40, 0]

[[key]]
frame = 7
phase = "left passes"          # highest, over the standing leg
[key.set]
hips = [-0.03, 0, -0.03]
foot_r = [0.04, -0.027, 0]
foot_l = [-0.04, 0, 0.07]
foot_l_turn = [15, 0]

[[key]]
frame = 11
[key.set]
foot_l = [-0.04, 0.18, 0.025]  # a little too far, then back and down
foot_l_turn = [-14, 0]

# 12, 15, 19, 23: the same with left and right exchanged and the signs of left, yaw and roll turned over
```

- **Run:** 14 to 18 frames, stride about 0.7 L to each side, whole body 15 to 30 degrees forward with the head turned back up, elbows bent (`reach` 0.7). Both feet are in the air for a moment before each contact, with the hips highest there; the heel of the leg behind comes up high (`foot_*_turn` pitch 70).
- **Tired or wounded:** 32 to 44 frames, foot 0.2 to 0.25 L to each side, feet barely lifted, hips lower and 0.1 L or more to the standing side, spine bent and head hanging. The lean moves the arms and the weapon, so convert their directions.
- **Sneaking:** hips 0.25 L lower, the toes touch first, no bounce.
- **Which kind of loop:** a game usually wants the cycle on the spot, `in_place`, and moves and turns the character itself. That is also what "a walk in a loop" means. Make a real path only when the person asks for one.
- **Along a path or a circle:** without `in_place`, `hips` and `foot_*` are places on the ground, so work them out with a short script, one step after another, and keep the script. A foot stands with one place and one yaw from contact to lift, also in a turn. The yaw of the hips, and of each foot when it lands, follows the path; it may grow past 360 degrees, and a loop closes when it ends a whole number of turns later. Lean 2 to 5 degrees into the curve. A key on every frame is fine when a script writes them.
- **High heels:** a shoe with a heel stands on its ball and its heel as the model was made, and that is `foot_*_turn` pitch 0. Pitch the foot less at the contact than in a flat shoe, about -11, or the heel looks as if it stabbed the ground.

## Strike

| Phase | Light | Heavy | What must be seen |
| --- | --- | --- | --- |
| ready | 0 | 0 | the stance |
| wind-up | 5 to 7 | 10 to 14 | hips and chest turned or leaned away from the target, weapon far back, weight on the back foot |
| hold | 1 to 2 | 3 to 5 | the same pose creeping a little further; this is where weight comes from |
| hit | 3 after the hold | 4 after the hold | hips forward 0.15 to 0.45 L and lower, arm nearly straight |
| follow-through | +2 | +2 to 3 | further along the same path, body lowest |
| stay | 2 to 3 | 5 to 8 | almost still: a heavy weapon is hard to lift again |
| ready | the rest | the rest | slower than the blow |

- **Order:** let the hips start one or two frames before the arm: key the hips and the front foot on their way while `arm_r` and `weapon` are still back. The front foot lands a frame before the hit.
- **Path:** for an arc without corners give the weapon two keys between the wind-up and the hit: for an overhead blow straight up over the shoulder two frames before, and just past the top one frame before. They also keep the fastest moment on the hit.
- **Overhead:** the arm goes up beside the head, not through it. In the world the arm needs `left` of about -0.6, and -0.85 beside a large head or helmet. Keep the turn away small, 20 to 40 degrees in all, or the blow comes down slanting. Enlarge the wind-up and check. Backwards lean in the wind-up, forward lean of 35 to 50 degrees after the hit: convert `arm_r` and `weapon`, or the blade ends under the ground.
- **Free arm:** away from the body for balance, low and ahead in the wind-up and swinging back at the hit. Near the chin it goes into the face.
- **Way back after a step:** weight onto the back foot first, then lift the front foot, and put it down 3 to 6 frames later while the body is still rising. Look at one frame of it.
- **Swing from the side:** the turn does the work: hips, spine and chest together go from about -80 to +50 degrees of yaw, and the head stays on the target.
- **Kick:** `hit_with = "foot_r"`. Move the hips over the standing foot first, lift the knee, then extend. Lean the body away from the kick.
- **Thrust:** the weapon keeps its direction and the hand travels in a line; most of the way comes from the hips and the front foot.

## Jump

Ready 0, crouch 6 (hips 0.3 L lower, arms back), takeoff 9 (legs straight, heels up, arms swinging up), top 13, contact 17 (legs nearly straight), landing 19 (deepest), ready 26. Raise `foot_*` with `hips`, and a little more, so that the knees bend at the top.

Arms make or break a jump: straight and level they look like a sleepwalker's. They pass the hips just before the takeoff with bent elbows (`reach` 0.75), the hands rise to the height of the shoulders or the face at the top, one higher than the other, then they open to the sides (`reach` 0.8) and come down with the landing, a little later than the body. Keep the elbows under the raised arms: `elbow_*` has to point away from where the arm goes. For a jump with the hands in front:

```toml
[[key]]
frame = 13
phase = "top"
[key.set]
arm_r = [-0.6, 0.65, 0.15]
arm_l = [0.55, 0.6, 0.45]
reach_r = 0.78
reach_l = 0.84
elbow_r = [0.5, -1, 0]         # the arm goes right and forward, so left and back
elbow_l = [-0.5, -1, 0]
```

The time in the air depends on the height: twice as high is 1.4 times as long.

## Hit

The body answers within 2 frames: the part that was hit goes first and furthest, the head and arms stay behind and then whip over. Stay 1 or 2 frames, then recoil past the stance the other way (frame 8), then return slowly (frame 18). For a blow from the front the chest and spine go back 35 degrees together and the hips 0.2 L. For a blow from behind the hips go forward 0.3 L, the chest arches (spine and chest -14 each), and the head and arms stay back; then a foot steps after the body.

## Fall, kneeling and lying

A body falls slowly at first and then faster: from the moment it tips over to the ground takes 6 to 9 frames, and the last quarter of the turn takes only 2 of them. If the whole fall has even spacing, it looks weightless.

1. **Blow**, 2 to 3 frames, as in "Hit".
2. **The legs give way**, 4 to 6 frames. Hips sink 0.3 L, the head drops.
3. **Tips over.** Turn `hips_turn` pitch: towards +85 to fall on the face, -80 on the back. The hips also move that way, 0.7 L or more, because the feet stay behind.
4. **Lands part by part**, 2 frames each: hips or knees, then chest, then arms, head and weapon. After the chest lands let it come up 3 to 5 degrees and sink back once.
5. **Lies still** for 10 frames or more, with exactly equal keys.

- **Kneeling:** lower the hips until the knees reach the ground, about 0.3 L on short legs and 0.5 L on human ones, and move them 0.5 to 0.65 L ahead of the feet, or it looks like a squat; `foot_*_turn` pitch 80 to 85, so that the feet stand on their toes.
- **On one knee:** the front foot steps 0.9 to 1 L ahead, the hips stop in the middle between the feet and 0.3 L lower, the back foot pitches 80. Key the step in the air, or the foot slides.
- **Reaching the ground:** most of the way comes from the trunk: hips, spine and chest 20 degrees each, with a roll towards the hand of 5 to 10. Stay 4 frames when the hand closes.
- **Lying:** the hips are half the thickness of the body above the ground: with `hips` near rest `up` of the hips, less that half. Adjust until the body neither floats nor sinks; `look` from the side with `frames` shows it.
- **Arms when lying:** the chest is turned by about 90 degrees, so the axes change. On the face: `up` points ahead of the head, `forward` points into the ground. On the back: `up` still points past the head, `forward` points to the sky. Keep `forward` near 0 for arms and weapon to lie on the ground, or 0.2 to 0.45 on the face when the head or armour holds the chest up. A straight limp body looks stiff: bend one arm and one knee, and turn the head to a side.
- **Large head:** on the face it holds the chest up. Turn the head 20 to 60 degrees to a side and leave the chest a little raised.
- **Weapon:** it hits the ground after the hand. Keep its lag at 0.2 or less, and at the landing key it a little above where it will lie.

Two poses that pass, for L = 0.52 and a large head:

```toml
[pose.knees]
hips = [0, 0.34, -0.17]
hips_turn = [-4, -4, 0]
spine = [4, 0, 0]
chest = [4, 0, 2]
head = [12, 6, 4]
foot_r = [-0.05, 0.04, 0]
foot_l = [0.05, 0.1, 0]
foot_r_turn = [82, -8]
foot_l_turn = [82, -4]
arm_r = [-0.5, 0.26, -0.78]
arm_l = [0.45, 0.21, -0.84]
weapon = [-0.4, 0.91, -0.09]

[pose.face_down]
hips = [0, 0.51, -0.11]
hips_turn = [80, -4, 0]
chest = [-4, 0, 0]
head = [-12, 40, 0]
foot_r = [-0.05, 0.04, 0.03]
foot_l = [0.05, 0.1, 0.04]
foot_r_turn = [100, -8]
foot_l_turn = [100, -4]
arm_r = [-0.85, 0.28, 0.4]
reach_r = 0.9
elbow_r = [-0.7, 0, -1]
arm_l = [0.8, 0.45, -0.3]
reach_l = 0.75
elbow_l = [0.9, 0, 0.4]
weapon = [-0.45, 0.1, 0.9]
```

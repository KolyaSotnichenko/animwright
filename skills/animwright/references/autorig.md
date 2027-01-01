# A model without a skeleton

1. Call `joints` with the GLB. It writes `<model>.rig.toml` with guessed joints and shows the model from the front and the side with rulers in percent of its height. A body that does not stand on two legs like a person needs `kind = "creature"` in this first call: any number of legs, arms, wings, tails or heads. For a model that has a bad skeleton, the same call writes the file and then refuses: remove the `# ` before `replace_skeleton = true` at its top, and call `joints` again. It replaces the skeleton with the joints of the file, so the clips and animations made for the old bones do not fit the new model.
2. **Then hide what is not the body**, such as a stand, a floor or spare parts, with `hide`, before you move any joint. The rulers and every joint are counted from the shown meshes, those in `[rigid]` aside: `up` from their lowest point in percent of their height, `forward` from the middle of them. A mesh that is hidden later moves all of this, and the joints already written land elsewhere.
3. **Check the direction.** In the side view the model must look to the right. If it does not, set `facing` to the axis along which it looks (`"+z"`, `"-z"`, `"+x"`, `"-x"`), or `up = "z"` if it lies down, and call `joints` with `guess`.
4. Compare every joint with the picture, first those with a `?`, which says why it is in doubt. A joint sits where the limb bends, in the middle of its thickness. Most guesses are within 2 percent of the height, but the worst are at shoulders, hips and neck, under hair, armour and wide clothes, and on arms that touch the body. Look at those with `near`, and with `cut` where something hides them. If only the left side is right, delete the `_r` joint: it then mirrors the `_l` one.
   - A two-legged model has `hips`, `chest`, `head` and, with `_l` and `_r`, `upper_arm` (the shoulder), `lower_arm` (the elbow), `hand` (the wrist), `upper_leg` (the hip socket), `lower_leg` (the knee), `foot` (the ankle) and `toes` (the ball of the foot). `head` is where the skull meets the neck. `bind` adds a spine between hips and chest by itself, and finds the fingers, see below.
   - A creature gets a draft, see below.
5. Edit the file and call `joints` again until nothing is off. Leave out `forward` to put a joint in the middle of the body.
6. Is it one piece with its hair, sleeves or skirt, or do limbs touch the body? Then mark regions before binding, see below. Models made from a picture or for printing usually need this.
7. Call `bind`. Look at each test pose: does the elbow bend at the elbow, does the armpit or the hip collapse, does a hard part bend? Skin stretched near a bone usually means that this joint or its neighbour is off. Move it and bind again. A thin separate piece that lies over the body, such as a shirt, a collar or a belt, moves with the body under it, unless it is a region of its own. Small loose things that lie on each other, such as a badge with its pins or a pocket with its flap, and the strands of a net, move together with the one place right behind them, whether each is a mesh of its own or all are one mesh. A group that would be bent out of shape otherwise, such as a hoop or a badge, stays one thing even if the body then comes a little through it. `bind` also names a piece that the body comes through, that stands off it, that came apart from the one beside it, or that is crushed. Look at it in that pose.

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

**Fingers** are found in the model from the wrist on, so put `hand` right first. `joints` says how many it found, and with `near = "hand_l"` shows them as white lines, prints their places and, under `why`, what else was seen on the hand and why it was not taken for a finger. `bind` shows both hands closed in the row `fists`. Correct only what is wrong there, the rest is still found:

```toml
[fingers]                         # knuckle, two bends, tip, each left, forward, up
index_l = [[44.0, 1.2, 78.9], [45.6, 1.3, 78.8], [46.8, 1.3, 78.6], [47.9, 1.3, 78.4]]
pinky_r = []                      # leave this one out
# hand_l = []                     # leave out all that were found on this hand
```

- The names are `thumb`, `index`, `middle`, `ring` and `pinky`, and `fingers` for a mitten. Both sides need their own line.
- Fingers that touch are sometimes found as one. In the pictures from `top` and `front` read off where the missing one is and write all of them down.
- Look at `fists` even when nothing is reported. Where a finger is torn, thin or stays behind, open that hand with `near = "hand_l"`: a white line that does not lie in a finger is the reason. Write the right places for that finger, or `[]` if it is none, and `bind` again. `fists: hand_l hardly closes` means the same: look whether its knuckles lie where the fingers leave the palm.
- `bind` may say that the found fingers tore the skin and that this hand moves as a whole. The hand is usable then, but cannot close. If it should hold or grip something, write all its fingers in `[fingers]`: what you write is always used, even if it tears.
- On a model in one piece, paint sleeves and things beside the hand as regions first. What belongs to a region with chains is never taken for a finger.
- Fingers that touch all along are told apart by their round ends, three or four beside a thumb. A finger that is a mesh or an island of its own gets its bones along that piece and moves with nothing else.
- `fists: thumb_l hardly moves` names one finger whose tip stays nearly where it was, and `goes into the palm` one that sinks into it. Look at that finger.
- A closed fist, a stump or a hand of one block has no fingers to find. That is no mistake: it moves as a whole.
- `bind` prints a line for each hand that got no fingers, and why. Short thick fingers, three or four of them beside a thumb, are found too.

**A creature** starts with a draft: `pelvis`, `spine_1` and on, `leg_1_l_1` and on for what stands on the ground, the foremost pair first, `neck`, `tail`, and `limb` for everything else, such as arms, wings, fins and jaws. It knows where limbs are, not what they are, so go through it:

- Rename what you recognise, also in the `parent` of others: `limb_2_l_1` becomes `wing_l_1`. Delete what should not move by itself, such as a horn, with everything that hangs from it.
- Add what is missing. Short things (ears, claws, a jaw) and what lies close to the body are left out.
- Put a joint at each real knee, hock and wing bend. The draft places them where the middle line bends most, and spreads them evenly over a straight limb.
- A wing or a fan of feathers may have a second chain along its edge. Keep it only if it should fold.

A creature's joints also need `parent`; exactly one, `pelvis`, has none. Usually the parts are recognised from the joints. If not, say how they move with `[[part]]`: `kind` is `leg`, `chain` (spine, neck, head, tail) or `wing`, and `bones` go from the body outwards. For a leg, `foot = true` says that its last bone lies on the ground, and `toes` names a joint after it. Do not call a part `body`. Name the sides `_l` and `_r`.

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

Known limits with a stout cartoon body of many coarse pieces, which no new `bind` mends: where a mesh has only a few wide rings, such as the band of a shirt above a belt, a twist folds its long faces into saw teeth. What is hard and hangs, such as a net, keeps its shape, so a knee or the belly can come through it in a deep squat, and a pocket beside it in a twist. A thick strap over a shoulder can stretch and skew in a run and be squeezed with the arms up. A small strap on top of a shoulder goes with the shirt, so the sleeve under it can come through it with the arms up or in a twist.

## Look at the model

`joints` takes these, and as a command `--from back,left`, `--cut 40`, `--near 5,12,75` and `--plain`:

- `from`: any of `front`, `back`, `left`, `right`, `top`, `bottom`. Read the rulers: in `back` and `left` they run the other way.
- `cut`: hides everything nearer to you than this place on the ruler that points at you. `from = ["top"]` with `cut = 40` shows the legs cut open at 40 percent, `from = ["left"]` with `cut = 9` shows what a sleeve hides. The inner side of the skin is dark red. This is how to find an elbow in a sleeve, or a knee behind cloth.
- `near`: a joint, a soft place, or `left,forward,up`.
- `plain`: the model in its own colours, without joints and regions.

## A model in one piece

Without regions a sleeve that touches the hip is glued to it, and hair moves with the shoulder it lies on. You decide what the parts are and draw them on the pictures; the tool finds their borders, places the bones, shares out the skin and cuts what is only stuck together.

1. **List the parts** that swing by themselves (hair, ribbons, sleeves, skirt, tails of a coat, a cape) and those that only touch the body (an arm on the hip, a thing in the hand). Look with `plain` from all four sides.
2. **Paint.** Each part is a `[[region]]` with strokes over it, and `body` is the rest. Regions grow from their strokes until they meet, and stop most easily where the colour changes. A stroke stays on the layer where it starts, so start it on the part. One to four strokes for a part are enough to begin with, on each side that shows it.
3. **Call `joints`** and look at the colours, then paint where a colour is wrong: a stroke of the right region over the wrong patch. Look at hands, at the inside of sleeves and between the legs with `near`, because a finger that belongs to the hair flies off with it.
4. **Draw the chains**, each from where the part is attached to its tip, in the order in which they lie side by side. They are white in the pictures.
5. **`bind`.** In the row `swing` every part with own bones swings to one side: nothing of the body may go with it, and nothing of the part may stay behind.

```toml
[[region]]
name = "body"                     # everything that only the joints move; it always needs strokes too
paint = [
  { from = "front", at = [[0, 92], [0, 85]] },            # what the two rulers show, here left and up
  { from = "right", at = [[17, 42], [15, 24]] },          # here forward and up
]

[[region]]
name = "ponytail"
paint = [{ from = "back", at = [[-9, 92], [-9, 80], [-12, 55]] }]
on = ["head"]                     # the joint that holds it
chains = [
  { from = "back", at = [[-8, 93], [-9, 80], [-9, 49]] },
  { from = "back", at = [[-11, 93], [-18, 78], [-32, 56]] },
]
bones = 5                         # in each chain, 4 without this line
stiffness = 0.5                   # these two go to character.toml, see the topic details
air = 0.35

[[region]]
name = "skirt"
paint = [{ from = "front", at = [[-3, 55], [11, 56]] }]
on = ["hips", "upper_leg_l", "upper_leg_r"]   # the thighs carry it too, its bones hang from the first
loose = 0.55                      # how much of the movement is its own, the rest comes from `on`
chains = [{ from = "front", at = [[-2, 61], [-3, 51]] }, { from = "front", at = [[5, 61], [6, 50]] }]
bones = 2

[[region]]                        # no chains: it moves only with `on`
name = "arm_r"
paint = [{ from = "front", at = [[-15, 70], [-20, 58]] }]
on = ["upper_arm_r", "lower_arm_r", "hand_r"]
root = { from = "front", at = [[-9, 84], [-9, 74]] }      # joined to the body here, elsewhere it only touches it

[[soft]]                          # flesh without a border: a bust, buttocks, a belly
name = "belly"
on = "hips"
left = 0
forward = 12
up = 60
size = [9, 7, 8]                  # how far it reaches to the left, forward and up
```

- A stroke can have `cut` too, to paint what is hidden from that side.
- A sleeve hangs `on` the forearm first and the upper arm second. If only the forearm holds it, its upper end tears away at the elbow.
- Wide parts need a chain for about every third of their width, hair one for each thick strand, a ribbon one. A loose lock far from the rest is a region of its own.
- After binding, set `off_body = true` in character.toml for long hair that hangs beside the back, see the topic details.
- `bind` writes a `[[cloth]]` with `grown = true` for every chain and soft place into a new character.toml. It never changes one that exists, but tells you what differs. Tune `stiffness` and `air` there while you look at a clip, no new `bind` is needed.
- Before you hand over a model in one piece, make a clip and `look` at it with `zoom` on `chest`, `hips` and both `upper_arm`, also with `side = "back"`: small tears do not show in whole pictures, although every check passes.
- A part that is fused with another often loses its hidden inside to it. Compare a coloured and a `plain` picture with the same `cut`, and paint the inside with strokes that have that `cut`.
- A `[[soft]]` place fades out towards its `size`, so make it reach well past the shape, about one and a half times. If its rim shows as a ridge in a crouch, make it larger: for buttocks `[12, 10, 14]` is not too much. The swing in percent then falls, although the centimetres stay. Two beside each other, as for a bust, should overlap. If a crease stays between them, use one wide place for both.
- Triangles between parts that only touched are left out. `bind` tells between which parts. A few hundred in a dense model are normal; many between parts that should hang together mean that one of them took something from the other. A visible hole means that a border runs through the middle of a part.
- Skin that shows through a skirt or a coat in motion: let it follow the body more with a lower `loose`, such as 0.25, and bind again.
- Draw one chain for each fold or strand and none on top of another. A ponytail that moves as one needs a single chain along its middle, drawn from `back`, because from the side it takes its depth from whichever strand it meets and zigzags, with 7 or 8 bones when it is long.
- Where hair lay on the back or the skull, the model often has no skin under it, and the hair is open there too. `bind` closes both with new skin in the colours around the hole, and tells how many. The hollow inside of the hair can look like the back when you cut the model open: an oval dent with a ragged rim is hair, so paint the hair in it and the body around it. If a dark flap stands off the back when the hair swings, such a dent was painted as body. Skin that was made under hair can keep the dark colour that it has in the model's picture; tell the person if it shows.
- The model keeps its pose as rest pose, but a clip does not: arms that it leaves out hang down, and a sleeve sculpted on a raised arm then stands out like a board. `rig` prints the `arm_*`, `reach_*` and `elbow_*` that keep each arm as it was made; start from those. It also prints the `foot_*` that bring the feet under the body, and how high the hips can then go: a model sculpted with its legs apart rests lower than it stands, so measure `hips` in a walk from that height, not from 0. If it also names a roll, the model was made with its weight on one leg: add that roll in every key.

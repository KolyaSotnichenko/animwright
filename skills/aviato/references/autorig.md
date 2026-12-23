# A model without a skeleton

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

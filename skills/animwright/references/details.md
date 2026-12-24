# Fingers, face, speech and cloth

## Fingers

Only for a model with finger bones; `rig` lists what it has. 0 is straight and 1 is closed on every model.

| Channel | Meaning |
| --- | --- |
| `fingers_r`, `fingers_l` | `[index, middle, ring, pinky, spread]`. A fist is `[1, 1, 1, 1, 0]`, pointing is `[0, 1, 1, 1, 0]`, an open palm is `[0, 0, 0, 0, 0.7]` |
| `thumb_r`, `thumb_l` | `[bend, across]`: across lays it over the palm |
| `claw_r`, `claw_l` | Bends the fingertips and keeps the knuckles straight |
| `grip_r` | How firmly the hand holds the weapon. It is 1 without a key: the fingers close until they touch the handle. Below 1 the other channels show through |
| `hand_r` | Turn of the right hand, for a model without a weapon |

Fingers never move all at once. Let the little finger lead or trail by a frame, and use `[lag]` on `fingers_*` so that they follow the hand.

## Face

| Channel | Meaning |
| --- | --- |
| `eyes` | `[pitch, yaw]` in degrees: positive looks down and left |
| `blink` | `[left, right]`, 1 is shut |
| `squint` | 1 narrows the eyes, -1 opens them wide |
| `brows` | `[inner, outer]`, 1 raises, -1 lowers. Anger is `[-1, -0.2]`, sorrow is `[0.8, -0.3]` |
| `smile` | `[left, right]`, negative is a frown |
| `jaw`, `lips`, `teeth`, `sneer`, `puff` | Open mouth; `[round, press]`; bared teeth; wrinkled nose; full cheeks |
| `shape_<name>` | Any one blend shape of the model, added to the rest |

For speech write the words, and the mouth follows them. It reads Latin and Cyrillic letters:

```toml
[[say]]
from = 8             # frames
to = 18
text = "Stop!"
loud = 1.0           # how far the mouth opens
```

A blink takes 4 to 6 frames: shut within two, open in three. The eyes move before the head. A face that is at full strength in every channel tears, so use two or three at about 0.6.

If the model names its shapes in its own way, `character.toml` says which is which: `[face]` with lines such as `jawOpen = "Mouth_A"`, by the names of ARKit.

## Cloth

The engine moves cloth itself: from the motion of the body, its weight and the air. Do not key it. `character.toml` says what is cloth:

```toml
[[cloth]]
name = "cape"
mesh = "Knight_Cape"           # a part without bones; the engine gives it some
# bones = ["skirt_01", "skirt_02"]  # or the first bone of each chain that the model has, in order around the body
stiffness = 0.35               # 0 is silk, 1 is a board; 0.3 without this line
# air = 0.35                   # 0 is chain mail, 1 is a feather
# columns = 8                  # chains of bones, and bones in each, for `mesh`
# rows = 5
```

A sculpted model is often one piece: hair, sleeves and soft parts of the body have grown together with it. Give such a part bones, as regions and soft places in the topic autorig do, and say `grown = true`. It then keeps the shape that it was made in and only swings with the motion, more towards its end.

- **Hair and sleeves** move well at a stiffness of 0.4 to 0.5. `check` tells how far each tip swings, which still pictures do not show: in a calm walk about a tenth of the length is natural for long hair, and under a twentieth looks frozen. Then lower `stiffness` by 0.1, or let the hips and the head sway more, because hair moves only when what holds it does.
- **Long hair beside a back** needs `off_body = true`, or it sinks into the back as soon as the character leans, crouches or takes off. `check` names the part and the frame where that happens. Do not use it for skirts, short curls or what lies between the legs: a limb would throw them about.
- **Flesh**, such as a bust, buttocks or a belly, has mass and springs: it comes after the body, swings past its place and settles within two or three swings. Use a stiffness of 0.45 to 0.55 with `air = 0`. In a calm walk its tip should swing about a tenth to a sixth of its length. Under a twentieth it looks like plastic, and a person will call it stiff. In a jump or a landing 30 to 50 percent is right, not a fault: flesh resists more the further it moves, so one stiffness serves both clips. Go above 0.65 only for muscle or tight, firm clothes.

```toml
[[cloth]]
name = "ponytail"
bones = ["ponytail_1"]
grown = true
off_body = true
stiffness = 0.5

[[cloth]]
name = "breast_l"
bones = ["breast_l_1"]
grown = true
stiffness = 0.5
air = 0.0
```

**When the person wants it softer or firmer**, change `stiffness` of these parts in `character.toml`, nothing else. No new `bind` is needed, and every clip of the character changes with it, so check them all again.

| They say | Flesh, from 0.5 | How far the tip swings |
|---|---|---|
| a little softer | 0.45 | a fifth more |
| clearly softer, bouncier | 0.4 | half as much again |
| a little firmer | 0.6 | a quarter less |
| clearly firmer | 0.7 | two fifths less |

- These are averages of a walk and a jump: a very calm motion can change twice as much. Start from the value that the file has now and go by the same steps, so 0.55 becomes 0.45. Change both sides alike, and only the part that they named: "the bust" is not the buttocks. Hair goes by steps of 0.1 as well.
- Compare the swing that `check` prints before and after, and tell the person both. Up to about 55 percent in a jump is fine when they asked for it. Below 0.35 flesh stops looking like a body; say so before you go there.
- If only one clip should be softer, that is in the motion: let the hips drop faster or stop harder in it. The stiffness belongs to the character.

The channel `wind` blows on it: `[left, forward, up]` in model units per second. With `in_place` the air of the walk is there already. Add wind only for weather, not to hold hair off the body.

# Creatures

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
- Deep crouches and lunges: lift the heel of the back foot (`<leg>_turn = [30, 0]`), or its shin goes through the ground.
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

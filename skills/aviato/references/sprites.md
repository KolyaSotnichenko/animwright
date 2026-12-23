# Sprites from a clip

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

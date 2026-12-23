# Ready-made sprites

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

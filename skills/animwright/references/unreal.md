# Unreal Engine

`unreal` writes the clips that the person accepted, with an import script. Clips that are not accepted are skipped; pass `drafts` only if the person asked for them. If an earlier export already brought this character into the game, give its `skeleton`, so that only animations are added. In Git Bash on Windows, write `/Game/...` paths as they are: the app undoes the shell's rewrite and says so.

The person, or you if you can control their editor, runs `animwright_import.py` from that folder in Unreal. Then read `imported`: it lists the assets and every problem. `Hit` comes from `hit_frame`, and `Step_L` and `Step_R` from the feet coming down, so fix those in the clip and not in Unreal.

`unreal_sprites` adds `animwright_sprites.py` to a folder of finished sprite sheets, for Paper2D. It is run and read back in the same way.

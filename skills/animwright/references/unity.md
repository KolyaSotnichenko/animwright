# Unity

`export` with `engine = "unity"` writes the clips that the person accepted into `out`, a folder of its own for each character under the project's `Assets`. Clips that are not accepted are skipped; pass `drafts` only if the person asked for them. It also puts two scripts, shared by all characters, into `Assets/Animwright`.

The GLB needs Unity's own package `com.unity.cloud.gltfast`. The editor asks the person to add it; you can add it to `Packages/manifest.json` yourself if they agree.

Unity builds the rest when its window is next in front, and again from Tools > Animwright > Import Again:

- `<clip>.anim` for each clip, with its loop setting and animation events;
- `<character>.controller` with a state for each clip. States and transitions added by hand stay;
- `<character>.prefab` with the `Animator` and `AnimwrightEvents`, whose `onEvent` gives `Hit`, `Step_L` and `Step_R` as text. Fix those in the clip, not in Unity.

```csharp
GetComponent<AnimwrightEvents>().onEvent.AddListener(what => { if (what == "Hit") DealDamage(); });
GetComponent<Animator>().CrossFade("attack", 0.1f);
```

If a clip travels, such as a death that falls back, the prefab has root motion on.

Then read `imported`: it lists the assets, how far each joint is from where it should be, and every problem. This import has been compiled against Unity 6.6 but not yet run in the editor, so do not tell the person that it works before `imported` says so.

## Sprites

Write the sheets with `sprites` into a folder under `Assets`, then call `export_sprites` with `engine = "unity"`. Unity makes the sprites, a clip for each direction, a controller and a prefab named after the folder. Read `imported` for that folder in the same way.

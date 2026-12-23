"""Imports the sprite sheets beside this file into Unreal Engine 5.8, for Paper2D.

Run it in the editor with Tools > Execute Python Script. Each .png with its .json becomes a
texture, its sprites, and one flipbook for each direction. Running it again updates them.
A flipbook has no notifies, so the times of strikes and steps are kept in its metadata, in seconds.
"""

import json
import os
import traceback

import unreal

FOLDER = os.path.dirname(os.path.abspath(__file__))
MASKED = "/Paper2D/MaskedUnlitSpriteMaterial"
TRANSLUCENT = "/Paper2D/TranslucentUnlitSpriteMaterial"

assets = unreal.EditorAssetLibrary


def make(name, to, kind, factory):
    """The asset if it is there already, so that what uses it keeps working."""
    path = to + "/" + name
    if assets.does_asset_exist(path):
        found = assets.load_asset(path)
        if not isinstance(found, kind):
            raise RuntimeError("%s is something else already" % path)
        return found
    made = unreal.AssetToolsHelpers.get_asset_tools().create_asset(name, to, kind, factory)
    if made is None:
        raise RuntimeError("Unreal could not make " + path)
    return made


def import_texture(file, name, to, pixel):
    task = unreal.AssetImportTask()
    for key, value in {
        "filename": file,
        "destination_path": to,
        "destination_name": name,
        "automated": True,
        "replace_existing": True,
        "save": False,
    }.items():
        task.set_editor_property(key, value)
    unreal.AssetToolsHelpers.get_asset_tools().import_asset_tasks([task])
    texture = assets.load_asset(to + "/" + name)
    if not isinstance(texture, unreal.Texture2D):
        raise RuntimeError("Unreal could not import " + file)
    texture.set_editor_property("compression_settings", unreal.TextureCompressionSettings.TC_EDITOR_ICON)
    texture.set_editor_property("mip_gen_settings", unreal.TextureMipGenSettings.TMGS_NO_MIPMAPS)
    texture.set_editor_property("filter", unreal.TextureFilter.TF_NEAREST if pixel else unreal.TextureFilter.TF_BILINEAR)
    return texture


def make_sprite(name, to, texture, cell, scale, material):
    box, pivot = cell["frame"], cell["pivot"]
    sprite = make("S_" + name, to, unreal.PaperSprite, unreal.PaperSpriteFactory())
    corner = unreal.Vector2D(box["x"], box["y"])
    size = unreal.Vector2D(box["w"], box["h"])
    # The whole cell. Unreal would crop each sprite to its visible pixels.
    geometry = sprite.get_editor_property("render_geometry")
    geometry.set_editor_property("geometry_type", unreal.SpritePolygonMode.SOURCE_BOUNDING_BOX)
    for key, value in [
        ("render_geometry", geometry),
        ("source_texture", texture),
        ("source_uv", corner),
        ("source_dimension", size),
        ("snap_pivot_to_pixel_grid", False),
        ("pivot_mode", unreal.SpritePivotMode.CUSTOM),
        # In pixels of the whole texture.
        ("custom_pivot_point", unreal.Vector2D(box["x"] + pivot["x"] * box["w"], box["y"] + pivot["y"] * box["h"])),
        ("pixels_per_unreal_unit", scale),
        ("sprite_collision_domain", unreal.SpriteCollisionMode.NONE),
        ("default_material", material),
    ]:
        sprite.set_editor_property(key, value)
    return sprite


def rate(durations):
    """Fewest frames per second in which every duration, in ms, is a whole number of frames."""
    for fps in range(1, 241):
        runs = [d * fps / 1000.0 for d in durations]
        if all(round(r) >= 1 and abs(r - round(r)) < 0.01 for r in runs):
            return fps
    return 60


def make_flipbook(animation, cells, sprites, to, material):
    fps = rate([cells[f]["duration"] for f in animation["frames"]])
    book = make("FB_" + animation["name"], to, unreal.PaperFlipbook, unreal.PaperFlipbookFactory())
    keys = []
    for frame in animation["frames"]:
        key = unreal.PaperFlipbookKeyFrame()
        key.set_editor_property("sprite", sprites[frame])
        key.set_editor_property("frame_run", max(1, int(round(cells[frame]["duration"] * fps / 1000.0))))
        keys.append(key)
    book.set_editor_property("frames_per_second", float(fps))
    book.set_editor_property("key_frames", keys)
    book.set_editor_property("default_material", material)

    def start(index):
        return "%.4f" % (sum(cells[f]["duration"] for f in animation["frames"][:index]) / 1000.0)

    tags = {"Loop": str(bool(animation["loop"])).lower()}
    if animation.get("hit") is not None:
        tags["Hit"] = start(animation["hit"])
    for foot, frames in (animation.get("steps") or {}).items():
        # An update must also clear what an earlier import wrote.
        tags["Step_" + foot.split("_", 1)[-1].upper()] = ",".join(start(f) for f in frames)
    for key, value in tags.items():
        assets.set_metadata_tag(book, "Animwright." + key, value)
    return book


def check(animation, cells, book, sprite, scale):
    """Reads the flipbook back, and where its sprite lies around the pivot."""
    problems = []
    wanted = sum(cells[f]["duration"] for f in animation["frames"]) / 1000.0
    if abs(book.get_total_duration() - wanted) > 0.01:
        problems.append("lasts %.3f s, not %.3f s" % (book.get_total_duration(), wanted))
    if book.get_num_key_frames() != len(animation["frames"]):
        problems.append("has %d frames, not %d" % (book.get_num_key_frames(), len(animation["frames"])))
    cell = cells[animation["frames"][0]]
    component = unreal.new_object(unreal.PaperSpriteComponent)
    component.set_sprite(sprite)
    middle, half, _ = unreal.SystemLibrary.get_component_bounds(component)
    bottom = -(1.0 - cell["pivot"]["y"]) * cell["frame"]["h"] / scale
    height = cell["frame"]["h"] / scale
    if abs(half.z * 2 - height) > 0.02 * height or abs(middle.z - half.z - bottom) > 0.02 * height:
        problems.append(
            "is %.1f cm tall from %.1f, not %.1f cm from %.1f" % (half.z * 2, middle.z - half.z, height, bottom)
        )
    return problems


def import_sheet(name, to):
    with open(os.path.join(FOLDER, name + ".json"), encoding="utf-8") as file:
        sheet = json.load(file)
    about, cells = sheet["meta"]["animwright"], sheet["frames"]
    texture = import_texture(os.path.join(FOLDER, sheet["meta"]["image"]), "T_" + name, to, about["pixel"])
    # A model unit is a metre. A character without a 3D size gets a pixel for each centimetre.
    scale = (about.get("pixels_per_unit") or 100.0) / 100.0
    material = assets.load_asset(MASKED if about["pixel"] else TRANSLUCENT)
    sprites = {f: make_sprite(f, to + "/Sprites", texture, c, scale, material) for f, c in cells.items()}
    report = {"name": name, "texture": to + "/T_" + name, "flipbooks": [], "problems": []}
    for animation in sheet["animations"]:
        book = make_flipbook(animation, cells, sprites, to, material)
        report["flipbooks"].append(to + "/FB_" + animation["name"])
        first = sprites[animation["frames"][0]]
        report["problems"] += ["%s %s" % (animation["name"], p) for p in check(animation, cells, book, first, scale)]
    return report


def main():
    with open(os.path.join(FOLDER, "animwright_sprites.json"), encoding="utf-8") as file:
        settings = json.load(file)
    to = settings["to"]
    # Without the editor window nothing has looked for assets yet.
    unreal.AssetRegistryHelpers.get_asset_registry().scan_paths_synchronous(["/Paper2D", "/Game"])
    result = {"id": settings["id"], "engine": unreal.SystemLibrary.get_engine_version(), "sheets": []}
    for name in settings["sheets"]:
        try:
            result["sheets"].append(import_sheet(name, to))
        except Exception as error:
            traceback.print_exc()
            result["sheets"].append({"name": name, "texture": None, "flipbooks": [], "problems": [str(error)]})
    assets.save_directory(to)
    with open(os.path.join(FOLDER, "imported_sprites.json"), "w", encoding="utf-8") as file:
        json.dump(result, file, indent=2)

    failed = ["%s: %s" % (s["name"], p) for s in result["sheets"] for p in s["problems"]]
    for problem in failed:
        unreal.log_error("Animwright: " + problem)
    if not failed:
        unreal.log("Animwright: imported %d sprite sheets into %s" % (len(result["sheets"]), to))


main()

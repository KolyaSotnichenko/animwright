"""Imports the clips beside this file into Unreal Engine 5.8.

Run it in the editor with Tools > Execute Python Script. Running it again updates the same
assets. It only touches its own notify tracks, so notifies on other tracks are kept.
"""

import json
import os
import traceback

import unreal

FOLDER = os.path.dirname(os.path.abspath(__file__))
# Each event name has its own track, "Animwright_Hit": Unreal loses one of two notifies that share a
# track and a time.
TRACK = "Animwright_"
SYNC_TRACK = "AnimwrightSync"
# Runs after our own pipeline, as in the engine's glTF import, for the materials.
GLTF_MATERIALS = "/Interchange/Pipelines/DefaultGLTFPipeline"
# Centimetres. Interpolation and rounding stay far below this.
TOLERANCE = 0.5

anim = unreal.AnimationLibrary
poses = unreal.AnimPoseExtensions
assets = unreal.EditorAssetLibrary


def plain(name):
    """Importers may replace dots and spaces in bone names."""
    return "".join(c for c in str(name) if c.isalnum()).lower()


def load(path, kind):
    found = assets.load_asset(path) if assets.does_asset_exist(path) else None
    return found if isinstance(found, kind) else None


def import_file(name, to, asset_name, skeleton=None, physics=None, fps=None):
    """Imports one GLB: only the animation if `fps` is given, the character if not."""
    if not assets.does_asset_exist(GLTF_MATERIALS):
        raise RuntimeError("this engine has no %s, turn on the Interchange plugin" % GLTF_MATERIALS)
    # A new pipeline puts everything straight into the folder. These are the settings of the
    # engine's DefaultGLTFAssetsPipeline that differ from it and matter for a character.
    pipeline = unreal.new_object(unreal.InterchangeGenericAssetsPipeline)
    pipeline.common_meshes_properties.set_editor_property("recompute_normals", False)
    pipeline.material_pipeline.set_editor_property(
        "material_import", unreal.InterchangeMaterialImportOption.IMPORT_AS_MATERIAL_INSTANCES
    )
    pipeline.material_pipeline.texture_pipeline.set_editor_property("allow_non_power_of_two", True)
    pipeline.set_editor_property("asset_name", asset_name)
    pipeline.mesh_pipeline.set_editor_property(
        "combine_skeletal_meshes_behavior", unreal.InterchangeCombineSkeletalMeshesBehavior.BY_SKELETON
    )
    shared = pipeline.common_skeletal_meshes_and_animations_properties
    if skeleton is not None:
        shared.set_editor_property("skeleton", skeleton)
    if fps is None:
        pipeline.animation_pipeline.set_editor_property("import_animations", False)
        if physics is not None:
            pipeline.mesh_pipeline.set_editor_property("physics_asset", physics)
    else:
        shared.set_editor_property("import_only_animations", True)
        pipeline.animation_pipeline.set_editor_property("custom_bone_animation_sample_rate", int(round(fps)))

    parameters = unreal.ImportAssetParameters()
    parameters.is_automated = True
    parameters.replace_existing = True
    parameters.override_pipelines = [unreal.SoftObjectPath(p) for p in (pipeline.get_path_name(), GLTF_MATERIALS)]
    source = unreal.InterchangeManager.create_source_data(os.path.join(FOLDER, name))
    manager = unreal.InterchangeManager.get_interchange_manager_scripted()
    made = manager.import_asset(to, source, parameters)
    if not made:
        raise RuntimeError("Unreal could not import %s, see the Output Log" % name)
    return list(made)


def name_asset(asset, path):
    now = asset.get_path_name().split(".")[0]
    if now != path and (assets.does_asset_exist(path) or not assets.rename_asset(now, path)):
        raise RuntimeError("cannot name %s %s" % (now, path))


def one(made, kind, path):
    """The imported asset of this kind, under the name we want."""
    found = [a for a in made if isinstance(a, kind)]
    if len(found) != 1:
        raise RuntimeError("expected one %s, Unreal made %d" % (kind.__name__, len(found)))
    name_asset(found[0], path)
    return found[0]


def check_size(mesh, manifest):
    """The pose of the joints says nothing about a mesh that lies turned or in another size."""
    box = mesh.get_imported_bounds()
    low, high = box.origin - box.box_extent, box.origin + box.box_extent
    corners = manifest["corners"]
    for axis, at in enumerate("xyz"):
        wanted = sorted(corner[axis] for corner in corners)
        for now, want in zip((getattr(low, at), getattr(high, at)), wanted):
            if abs(now - want) > TOLERANCE:
                raise RuntimeError("the model ends at %s = %.1f cm in Unreal, not at %.1f cm" % (at, now, want))


def import_character(manifest, to):
    """Makes or updates the character, and returns its skeleton."""
    path = to + "/SK_" + manifest["character"]
    before = load(path, unreal.SkeletalMesh)
    skeleton = before.get_editor_property("skeleton") if before else None
    physics = before.get_editor_property("physics_asset") if before else None
    made = import_file(manifest["model"], to, "SK_" + manifest["character"], skeleton, physics)
    mesh = one(made, unreal.SkeletalMesh, path)
    check_size(mesh, manifest)
    skeleton = mesh.get_editor_property("skeleton")
    if before is None:
        # Unreal names these after the first part of the model.
        name_asset(skeleton, path + "_Skeleton")
        if mesh.get_editor_property("physics_asset"):
            name_asset(mesh.get_editor_property("physics_asset"), path + "_PhysicsAsset")
    assets.save_directory(to)
    return skeleton


def own_tracks(sequence):
    return [t for t in map(str, anim.get_animation_notify_track_names(sequence)) if t.startswith(TRACK)]


def add_track(sequence, track):
    if not anim.is_valid_anim_notify_track_name(sequence, track):
        anim.add_animation_notify_track(sequence, track)
    return track


def clear(sequence):
    for track in own_tracks(sequence):
        anim.remove_animation_notify_track(sequence, track)
    if anim.is_valid_anim_notify_track_name(sequence, SYNC_TRACK):
        anim.remove_animation_sync_markers_by_track(sequence, SYNC_TRACK)
        anim.remove_animation_notify_track(sequence, SYNC_TRACK)


def notify_class(name, to):
    """A Blueprint notify for this event. Python cannot write a notify that is only a name, and
    the one that montages use is not allowed in a sequence. Unreal shows it without the prefix."""
    name = "AnimNotify_" + name
    found = load(to + "/" + name, unreal.Blueprint)
    if found is None:
        factory = unreal.BlueprintFactory()
        factory.set_editor_property("parent_class", unreal.AnimNotify)
        found = unreal.AssetToolsHelpers.get_asset_tools().create_asset(name, to, unreal.Blueprint, factory)
        if found is None:
            raise RuntimeError("Unreal could not make the notify " + name)
        unreal.BlueprintEditorLibrary.compile_blueprint(found)
        assets.save_loaded_asset(found)
    return found.generated_class()


def add_events(sequence, clip, to):
    clear(sequence)
    for event in clip["events"]:
        track = add_track(sequence, TRACK + event["name"])
        anim.add_animation_notify_event(sequence, track, event["frame"] / clip["fps"], notify_class(event["name"], to))
    if clip["loop"] and any(e["step"] for e in clip["events"]):
        anim.add_animation_notify_track(sequence, SYNC_TRACK)
        for event in clip["events"]:
            if event["step"]:
                anim.add_animation_sync_marker(sequence, event["name"], event["frame"] / clip["fps"], SYNC_TRACK)


def add_montage(sequence, clip, to):
    name = "AM_" + clip["name"]
    montage = load(to + "/" + name, unreal.AnimMontage)
    if montage is None:
        factory = unreal.AnimMontageFactory()
        factory.set_editor_property("source_animation", sequence)
        factory.set_editor_property("target_skeleton", sequence.get_editor_property("skeleton"))
        tools = unreal.AssetToolsHelpers.get_asset_tools()
        montage = tools.create_asset(name, to, unreal.AnimMontage, factory)
        if montage is None:
            raise RuntimeError("Unreal could not make the montage " + name)
        montage.set_editor_property("enable_auto_blend_out", not clip["hold_end"])
    # "Play Montage" in a Blueprint hears only this kind of notify, and only from the montage.
    clear(montage)
    for event in [e for e in clip["events"] if not e["step"]]:
        track = add_track(montage, TRACK + event["name"])
        notify = anim.add_animation_notify_event(
            montage, track, event["frame"] / clip["fps"], unreal.AnimNotify_PlayMontageNotify
        )
        notify.set_editor_property("notify_name", event["name"])
    return montage


def measure(sequence, clip, every_bone, report):
    """Compares Unreal's own reading of the clip with where Animwright put the joints."""
    wanted = clip["frames"] / clip["fps"]
    length = sequence.get_play_length()
    if abs(length - wanted) > 0.001:
        report["problems"].append("it lasts %.3f s, not %.3f s" % (length, wanted))
    options = unreal.AnimPoseEvaluationOptions()
    options.set_editor_property("evaluation_type", unreal.AnimDataEvalType.RAW)
    worst, place, missing = -1.0, None, set()
    for sample in clip["joints"]:
        pose = poses.get_anim_pose_at_time(sequence, min(sample["frame"] / clip["fps"], length), options)
        bones = {plain(b): b for b in poses.get_bone_names(pose)}
        missing.update(b for b in every_bone if plain(b) not in bones)
        for joint, at in sample["at"].items():
            bone = bones.get(plain(joint))
            if bone is None:
                missing.add(joint)
                continue
            now = poses.get_bone_pose(pose, bone, unreal.AnimPoseSpaces.WORLD).translation
            off = (now - unreal.Vector(*at)).length()
            if off > worst:
                worst, place = off, "%s, frame %d" % (joint, sample["frame"])
    if missing:
        report["problems"].append("the skeleton has no bones " + ", ".join(sorted(missing)))
    if place is not None:
        report["off_by"], report["off_where"] = worst, place
        if worst > TOLERANCE:
            report["problems"].append("the pose differs from Animwright's")


def check_events(sequence, clip, report):
    """Reads the notifies back from the asset."""
    found = []
    for event in [e for t in own_tracks(sequence) for e in anim.get_animation_notify_events_for_track(sequence, t)]:
        frame = anim.get_anim_notify_event_trigger_time(event) * clip["fps"]
        found.append((str(event.get_editor_property("notify_name")), int(round(frame))))
    report["events"] = ["%s at frame %d" % e for e in sorted(found, key=lambda e: e[1])]
    if sorted(found) != sorted((e["name"], e["frame"]) for e in clip["events"]):
        report["problems"].append("the notifies are not where they should be")


def import_clip(clip, to, skeleton, every_bone, report):
    path = to + "/A_" + clip["name"]
    made = import_file(clip["file"], to, "A_" + clip["name"], skeleton, fps=clip["fps"])
    sequence = one(made, unreal.AnimSequence, path)
    report["asset"] = path
    anim.set_root_motion_enabled(sequence, clip["root_motion"])
    add_events(sequence, clip, to)
    if not clip["loop"]:
        montage = add_montage(sequence, clip, to)
        report["montage"] = to + "/AM_" + clip["name"]
        if abs(montage.get_play_length() - sequence.get_play_length()) > 0.001:
            report["problems"].append("the montage was made for another length, set its segment again")
        assets.save_loaded_asset(montage)
    measure(sequence, clip, every_bone, report)
    check_events(sequence, clip, report)
    assets.save_loaded_asset(sequence)


def main():
    with open(os.path.join(FOLDER, "animwright.json"), encoding="utf-8") as file:
        manifest = json.load(file)
    result = {
        "id": manifest["id"],
        "engine": unreal.SystemLibrary.get_engine_version(),
        "clips": [],
        "problems": [],
    }
    to = manifest["to"]
    try:
        # Without the editor window nothing has looked for assets yet.
        unreal.AssetRegistryHelpers.get_asset_registry().scan_paths_synchronous(["/Interchange", "/Game"])
        if manifest["skeleton"]:
            skeleton = load(manifest["skeleton"], unreal.Skeleton)
            if skeleton is None:
                raise RuntimeError("there is no skeleton " + manifest["skeleton"])
        else:
            skeleton = import_character(manifest, to)
        for clip in manifest["clips"]:
            report = {"name": clip["name"], "asset": None, "montage": None, "off_by": None, "off_where": None}
            report.update(events=[], problems=[])
            result["clips"].append(report)
            try:
                import_clip(clip, to, skeleton, manifest["bones"], report)
            except Exception as error:
                traceback.print_exc()
                report["problems"].append(str(error))
    except Exception as error:
        traceback.print_exc()
        result["problems"].append(str(error))
    with open(os.path.join(FOLDER, "imported.json"), "w", encoding="utf-8") as file:
        json.dump(result, file, indent=2)

    failed = list(result["problems"])
    failed += ["%s: %s" % (c["name"], p) for c in result["clips"] for p in c["problems"]]
    for problem in failed:
        unreal.log_error("Animwright: " + problem)
    if not failed:
        unreal.log("Animwright: imported %d clips into %s" % (len(result["clips"]), to))


main()

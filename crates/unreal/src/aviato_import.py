"""Imports the clips beside this file into Unreal Engine 5.8.

Run it in the editor with Tools > Execute Python Script. Running it again updates the same
assets. It only touches its own notify track, so notifies on other tracks are kept.
"""

import json
import os
import traceback

import unreal

FOLDER = os.path.dirname(os.path.abspath(__file__))
TRACK = "Aviato"
SYNC_TRACK = "AviatoSync"
GLTF_PIPELINE = "/Interchange/Pipelines/DefaultGLTFAssetsPipeline"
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


def import_file(name, to, asset_name, skeleton=None, fps=None):
    """Imports one GLB. With a skeleton it takes only the animation."""
    pipeline = unreal.EditorAssetLibrary.load_asset(GLTF_PIPELINE)
    if pipeline is None:
        raise RuntimeError("this engine has no %s, turn on the Interchange plugin" % GLTF_PIPELINE)
    pipeline = unreal.duplicate_object(pipeline, unreal.get_transient_package())
    pipeline.set_editor_property("asset_name", asset_name)
    pipeline.mesh_pipeline.set_editor_property(
        "combine_skeletal_meshes_behavior", unreal.InterchangeCombineSkeletalMeshesBehavior.BY_SKELETON
    )
    shared = pipeline.common_skeletal_meshes_and_animations_properties
    if skeleton is None:
        pipeline.animation_pipeline.set_editor_property("import_animations", False)
    else:
        shared.set_editor_property("skeleton", skeleton)
        shared.set_editor_property("import_only_animations", True)
        pipeline.animation_pipeline.set_editor_property("custom_bone_animation_sample_rate", int(round(fps)))

    parameters = unreal.ImportAssetParameters()
    parameters.is_automated = True
    parameters.replace_existing = True
    parameters.override_pipelines = [unreal.SoftObjectPath(pipeline.get_path_name())]
    source = unreal.InterchangeManager.create_source_data(os.path.join(FOLDER, name))
    manager = unreal.InterchangeManager.get_interchange_manager_scripted()
    made = manager.import_asset(to, source, parameters)
    if not made:
        raise RuntimeError("Unreal could not import %s, see the Output Log" % name)
    return list(made)


def one(made, kind, path):
    """The imported asset of this kind, under the name we want."""
    found = [a for a in made if isinstance(a, kind)]
    if len(found) != 1:
        raise RuntimeError("expected one %s, Unreal made %d" % (kind.__name__, len(found)))
    now = found[0].get_path_name().split(".")[0]
    if now != path:
        if assets.does_asset_exist(path) or not assets.rename_asset(now, path):
            raise RuntimeError("cannot name %s %s" % (now, path))
    return found[0]


def clear(sequence):
    for track in (TRACK, SYNC_TRACK):
        if anim.is_valid_anim_notify_track_name(sequence, track):
            anim.remove_animation_notify_track(sequence, track)


def add_events(sequence, clip):
    clear(sequence)
    if not clip["events"]:
        return
    anim.add_animation_notify_track(sequence, TRACK)
    for event in clip["events"]:
        notify = unreal.AnimNotifyEvent()
        notify.set_editor_property("notify_name", event["name"])
        notify.set_editor_property("notify_trigger_chance", 1.0)
        anim.add_animation_notify_event_from_source(sequence, event["frame"] / clip["fps"], notify, TRACK)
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
    hits = [e for e in clip["events"] if not e["step"]]
    if hits:
        anim.add_animation_notify_track(montage, TRACK)
    for event in hits:
        notify = anim.add_animation_notify_event(
            montage, TRACK, event["frame"] / clip["fps"], unreal.AnimNotify_PlayMontageNotify
        )
        notify.set_editor_property("notify_name", event["name"])
    return montage


def measure(sequence, clip, report):
    """Compares Unreal's own reading of the clip with where Aviato put the joints."""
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
            report["problems"].append("the pose differs from Aviato's")


def check_events(sequence, clip, report):
    """Reads the notifies back from the asset."""
    found = []
    for event in anim.get_animation_notify_events_for_track(sequence, TRACK) if clip["events"] else []:
        frame = anim.get_anim_notify_event_trigger_time(event) * clip["fps"]
        found.append((str(event.get_editor_property("notify_name")), int(round(frame))))
    report["events"] = ["%s at frame %d" % e for e in sorted(found, key=lambda e: e[1])]
    if sorted(found) != sorted((e["name"], e["frame"]) for e in clip["events"]):
        report["problems"].append("the notifies are not where they should be")


def import_clip(clip, to, skeleton, report):
    path = to + "/A_" + clip["name"]
    made = import_file(clip["file"], to, "A_" + clip["name"], skeleton, clip["fps"])
    sequence = one(made, unreal.AnimSequence, path)
    report["asset"] = path
    anim.set_root_motion_enabled(sequence, clip["root_motion"])
    add_events(sequence, clip)
    if not clip["loop"]:
        montage = add_montage(sequence, clip, to)
        report["montage"] = to + "/AM_" + clip["name"]
        if abs(montage.get_play_length() - sequence.get_play_length()) > 0.001:
            report["problems"].append("the montage was made for another length, set its segment again")
        assets.save_loaded_asset(montage)
    measure(sequence, clip, report)
    check_events(sequence, clip, report)
    assets.save_loaded_asset(sequence)


def main():
    with open(os.path.join(FOLDER, "aviato.json"), encoding="utf-8") as file:
        manifest = json.load(file)
    result = {
        "id": manifest["id"],
        "engine": unreal.SystemLibrary.get_engine_version(),
        "clips": [],
        "problems": [],
    }
    to = manifest["to"]
    try:
        if manifest["skeleton"]:
            skeleton = load(manifest["skeleton"], unreal.Skeleton)
            if skeleton is None:
                raise RuntimeError("there is no skeleton " + manifest["skeleton"])
        else:
            name = "SK_" + manifest["character"]
            mesh = one(import_file(manifest["model"], to, name), unreal.SkeletalMesh, to + "/" + name)
            skeleton = mesh.get_editor_property("skeleton")
            assets.save_directory(to)
        for clip in manifest["clips"]:
            report = {"name": clip["name"], "asset": None, "montage": None, "off_by": None, "off_where": None}
            report.update(events=[], problems=[])
            result["clips"].append(report)
            try:
                import_clip(clip, to, skeleton, report)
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
        unreal.log_error("Aviato: " + problem)
    if not failed:
        unreal.log("Aviato: imported %d clips into %s" % (len(result["clips"]), to))


main()

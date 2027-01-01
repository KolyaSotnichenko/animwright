"""Makes rig.fbx and wave.fbx beside this file, as Blender writes them with its default settings:
a small person of blocks in two skinned meshes with bones named `upperarm.l`, and a file with one more
motion of the same skeleton and no model. Run with Blender, `blender -b -P make.py`, or with Python
after `pip install bpy`."""

import os

import bpy

HERE = os.path.dirname(os.path.abspath(__file__))
# Name, parent, head and tail in Blender's axes: Z up, the front at -Y.
BONES = [
    ("root", None, (0, 0, 0), (0, 0.2, 0)),
    ("hips", "root", (0, 0, 1.0), (0, 0, 1.15)),
    ("spine", "hips", (0, 0, 1.15), (0, 0, 1.35)),
    ("chest", "spine", (0, 0, 1.35), (0, 0, 1.6)),
    ("head", "chest", (0, 0, 1.6), (0, 0, 1.9)),
]
for side, x in (("l", 1), ("r", -1)):
    BONES += [
        ("upperarm." + side, "chest", (0.2 * x, 0, 1.5), (0.5 * x, 0, 1.5)),
        ("lowerarm." + side, "upperarm." + side, (0.5 * x, 0, 1.5), (0.8 * x, 0, 1.5)),
        ("hand." + side, "lowerarm." + side, (0.8 * x, 0, 1.5), (0.95 * x, 0, 1.5)),
        ("upperleg." + side, "hips", (0.12 * x, 0, 1.0), (0.12 * x, 0, 0.55)),
        ("lowerleg." + side, "upperleg." + side, (0.12 * x, 0, 0.55), (0.12 * x, 0, 0.1)),
        ("foot." + side, "lowerleg." + side, (0.12 * x, 0, 0.1), (0.12 * x, -0.15, 0.02)),
    ]


def skeleton():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    rig = bpy.data.objects.new("Rig", bpy.data.armatures.new("Rig"))
    bpy.context.collection.objects.link(rig)
    bpy.context.view_layer.objects.active = rig
    bpy.ops.object.mode_set(mode="EDIT")
    for name, parent, head, tail in BONES:
        bone = rig.data.edit_bones.new(name)
        bone.head, bone.tail = head, tail
        if parent:
            bone.parent = rig.data.edit_bones[parent]
    bpy.ops.object.mode_set(mode="OBJECT")
    return rig


def blocks(rig, name, bones):
    """One mesh with a block around each of these bones, which alone moves it."""
    points, faces, owners = [], [], []
    for bone, _, head, tail in BONES:
        if bone not in bones:
            continue
        low = [min(a, b) - 0.05 for a, b in zip(head, tail)]
        high = [max(a, b) + 0.05 for a, b in zip(head, tail)]
        # The soles stand on the ground.
        low[2] = max(low[2], 0.0)
        start = len(points)
        points += [(x, y, z) for x in (low[0], high[0]) for y in (low[1], high[1]) for z in (low[2], high[2])]
        for face in ((0, 1, 3, 2), (4, 6, 7, 5), (0, 4, 5, 1), (2, 3, 7, 6), (0, 2, 6, 4), (1, 5, 7, 3)):
            faces.append([start + i for i in face])
        owners.append((bone, list(range(start, start + 8))))
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(points, [], faces)
    made = bpy.data.objects.new(name, mesh)
    bpy.context.collection.objects.link(made)
    for bone, owned in owners:
        made.vertex_groups.new(name=bone).add(owned, 1.0, "REPLACE")
    made.parent = rig
    made.modifiers.new("Armature", "ARMATURE").object = rig


def motion(rig, name, bone, turn):
    """One second in which the bone turns about its own X and back."""
    rig.animation_data_create()
    rig.animation_data.action = bpy.data.actions.new(name)
    bpy.context.scene.frame_start, bpy.context.scene.frame_end = 1, 25
    posed = rig.pose.bones[bone]
    posed.rotation_mode = "XYZ"
    for frame, angle in ((1, 0.0), (13, turn), (25, 0.0)):
        posed.rotation_euler = (angle, 0, 0)
        posed.keyframe_insert("rotation_euler", frame=frame)


rig = skeleton()
upper = [b[0] for b in BONES if b[0].startswith(("hips", "spine", "chest", "head", "upperarm", "lowerarm", "hand"))]
blocks(rig, "Body", upper)
blocks(rig, "Legs", [b[0] for b in BONES if b[0].startswith(("upperleg", "lowerleg", "foot"))])
motion(rig, "Nod", "head", 0.5)
bpy.ops.export_scene.fbx(filepath=os.path.join(HERE, "rig.fbx"))

rig = skeleton()
motion(rig, "Wave", "upperarm.l", 1.0)
bpy.ops.export_scene.fbx(filepath=os.path.join(HERE, "wave.fbx"))

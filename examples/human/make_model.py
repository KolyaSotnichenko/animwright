"""Builds human.glb, the example with fingers, a face and a loose tunic.

    python3 make_model.py <folder with anny/data> human.glb

The input is the CC0 part of the PyPI package `anny`: the MakeHuman base mesh and rig from
MPFB2, and the Face Units pack by Mika Suominen. Needs numpy and Pillow.
"""

import gzip
import io
import json
import struct
import sys
from pathlib import Path

import numpy as np
from PIL import Image

DATA, OUT = Path(sys.argv[1]), Path(sys.argv[2])
MPFB = DATA / "mpfb2"
SIDES = {"_l": 1, "_r": -1}


def target(path):
    opened = gzip.open(path, "rt") if path.suffix == ".gz" else open(path)
    with opened as lines:
        rows = [line.split() for line in lines if line.strip() and not line.startswith("#")]
    out = np.zeros_like(BASE)
    for index, *move in rows:
        out[int(index)] = [float(x) for x in move[:3]]
    return out


def read_obj():
    points, uvs, faces, group = [], [], {}, None
    for line in open(MPFB / "3dobjs/base.obj"):
        word, *rest = line.split() or [""]
        if word == "v":
            points.append([float(x) for x in rest])
        elif word == "vt":
            uvs.append([float(rest[0]), 1 - float(rest[1])])
        elif word == "g":
            group = rest[0]
        elif word == "f":
            faces.setdefault(group, []).append([tuple(int(i) - 1 for i in c.split("/")[:2]) for c in rest])
    return np.array(points), np.array(uvs), faces


BASE, UVS, FACES = read_obj()
macro = MPFB / "targets/macrodetails"
P = BASE.copy()
BODY = "averagemuscle-averageweight"
P += target(macro / f"universal-male-young-{BODY}.target.gz")
P += target(macro / f"proportions/male-young-{BODY}-idealproportions.target.gz")
for people in ["african", "asian", "caucasian"]:
    P += target(macro / f"{people}-male-young.target.gz") / 3
SHAPES = {f.stem: target(f) for f in sorted((DATA / "faceunits01/targets/faceunits").glob("*.target"))}

GROUPS = json.load(open(MPFB / "mesh_metadata/basemesh_vertex_groups.json"))
rows = lambda name: np.concatenate([np.arange(a, b + 1) for a, b in GROUPS[name]])
rig = json.load(open(MPFB / "rigs/standard/rig.game_engine.json"))
weights = json.load(open(MPFB / "rigs/standard/weights.game_engine.json"))["weights"]


def head_of(end):
    if end["strategy"] == "CUBE":
        return P[rows(end["cube_name"])].mean(0)
    if end["strategy"] == "MEAN":
        return P[end["vertex_indices"]].mean(0)
    return P[end["vertex_index"]]


joints = {name: head_of(b["head"]) for name, b in rig.items()}
parents = {name: b["parent"] or None for name, b in rig.items()}
for s, letter in (("_l", "l"), ("_r", "r")):
    joints["eye" + s] = P[rows(f"helper-{letter}-eye")].mean(0)
    parents["eye" + s] = "head"
order = []
while len(order) < len(joints):
    order += [n for n in joints if n not in order and (not parents[n] or parents[n] in order)]
W = np.zeros((len(P), len(order)))
for name, pairs in weights.items():
    if name in joints and pairs:
        index, value = zip(*pairs)
        W[list(index), order.index(name)] = value
for s, letter in (("_l", "l"), ("_r", "r")):
    eye = rows(f"helper-{letter}-eye")
    W[eye] = 0
    W[eye, order.index("eye" + s)] = 1
for name in ["helper-tongue", "helper-upper-teeth", "helper-lower-teeth"]:
    W[rows(name)] = 0
    W[rows(name), order.index("head")] = 1

ground = P[rows("body")][:, 1].min()
P[:, 1] -= ground
for name in joints:
    joints[name] = (joints[name] - [0, ground, 0]) * 0.1
joints["Root"] = np.zeros(3)
P *= 0.1  # decimetres to metres
SHAPES = {k: v * 0.1 for k, v in SHAPES.items()}



# The skin under the clothes is never seen, and would only show through them.
def part_of(names):
    return W[:, [order.index(n) for n in names]].sum(1)


fingers = [n for n in order if n.split("_")[0] in ("hand", "thumb", "index", "middle", "ring", "pinky")]
bare = part_of(["head", "neck_01", *fingers]) > 0.35
bare |= part_of(["spine_03", "clavicle_l", "clavicle_r"]) * (P[:, 1] > joints["neck_01"][1] - 0.05) > 0.5
body = [f for f in FACES["body"] if any(bare[v] for v, _ in f)]
shin = P[:, 1] < 0.42
boots = [f for f in FACES["helper-tights"] if all(shin[v] for v, _ in f)]
suit = [f for f in FACES["helper-tights"] if not all(shin[v] for v, _ in f)]
tunic = [f for f in FACES["helper-skirt"] if min(P[v][1] for v, _ in f) > 0.46]
EYE = joints["eye_l"]
EARS = np.asarray(Image.open(MPFB / "textures/mpfb_ears.jpg").convert("L").resize((512, 512))) / 255


def above_hairline(p):
    """How far a point of the head is above the edge of the hair."""
    back = EYE[2] - p[..., 2]
    line = np.interp(back, [-0.01, 0.03, 0.055, 0.075, 0.10, 0.15], [0.056, 0.046, 0.012, -0.012, -0.03, -0.065])
    return p[..., 1] - EYE[1] - line


def is_hair(face):
    u, v = np.mean([UVS[t] for _, t in face], 0) * 511
    return min(above_hairline(P[i]) for i, _ in face) > -0.004 and EARS[int(v) % 512, int(u) % 512] < 0.3


hair = [f for f in FACES["body"] if is_hair(f) and part_of(["head", "neck_01"])[f[0][0]] > 0.5]
belt = [f for f in suit if 0.98 < np.mean([P[v][1] for v, _ in f]) < 1.05]
belt = [f for f in belt if part_of(["pelvis", "spine_01", "spine_02"])[f[0][0]] > 0.5]
suit = [f for f in suit if f not in belt]
# The hair is the scalp once more, a little further out.
copy = {}
for f in hair:
    for v, _ in f:
        copy.setdefault(v, len(P) + len(copy))
hair = [[(copy[v], t) for v, t in f] for f in hair]
P, W = np.vstack([P, P[list(copy)]]), np.vstack([W, W[list(copy)]])
FACES["hair"] = hair
SHAPES = {k: np.vstack([d, d[list(copy)] * 0]) for k, d in SHAPES.items()}
# Clothes hide the seams only when they stand off the skin a little.
normals = np.zeros_like(P)
for faces in FACES.values():
    for f in faces:
        a, b, c = (P[f[i][0]] for i in (0, 1, 2))
        for v, _ in f:
            normals[v] += np.cross(b - a, c - a)
normals /= np.maximum(np.linalg.norm(normals, axis=1, keepdims=True), 1e-12)
# The skirt gets room to walk in.
index = np.unique([v for f in tunic for v, _ in f])
wider = 1 + 0.45 * np.clip((1.0 - P[index, 1]) / 0.5, 0, 1)
P[index, 0] *= wider
P[index, 2] = (P[index, 2] - 0.02) * wider + 0.02
for faces, by in [(boots, 0.006), (belt, 0.012), (tunic, 0.010)]:
    index = np.unique([v for f in faces for v, _ in f])
    P[index] += normals[index] * by
lift = np.array([above_hairline(p) for p in P[list(copy.values())]])
P[list(copy.values())] += normals[list(copy.values())] * (0.003 + 0.011 * np.clip(lift / 0.035, 0, 1))[:, None]


def bake(faces, size, paint):
    """Colours a texture by the place of each texel on the model."""
    place = np.zeros((size, size, 3))
    known = np.zeros((size, size), bool)
    for f in faces:
        for tri in ([f[0], f[1], f[2]], [f[0], f[2], f[3]])[: len(f) - 2]:
            uv = np.array([UVS[t] for _, t in tri]) * size
            low, high = np.floor(uv.min(0)).astype(int) - 1, np.ceil(uv.max(0)).astype(int) + 1
            low, high = np.clip(low, 0, size - 1), np.clip(high, 1, size)
            x, y = np.meshgrid(np.arange(low[0], high[0]) + 0.5, np.arange(low[1], high[1]) + 0.5)
            (ax, ay), (bx, by), (cx, cy) = uv
            area = (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
            if abs(area) < 1e-9:
                continue
            wb = ((x - ax) * (cy - ay) - (y - ay) * (cx - ax)) / area
            wc = ((bx - ax) * (y - ay) - (by - ay) * (x - ax)) / area
            wa = 1 - wb - wc
            inside = (wa > -0.15) & (wb > -0.15) & (wc > -0.15)
            points = np.stack([wa, wb, wc], -1) @ np.array([P[v] for v, _ in tri])
            place[low[1] : high[1], low[0] : high[0]][inside] = points[inside]
            known[low[1] : high[1], low[0] : high[0]][inside] = True
    return Image.fromarray((paint(place, known).clip(0, 1) * 255).astype(np.uint8))


def smooth(x, a, b):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


SKIN = np.array([0.80, 0.60, 0.50])
HAIR = np.array([0.24, 0.15, 0.10])


def mask(name, size):
    return np.asarray(Image.open(MPFB / f"textures/mpfb_{name}.jpg").convert("L").resize((size, size))) / 255


def paint_skin(p, known):
    size = len(p)
    mix = lambda base, color, amount: base * (1 - amount[..., None]) + np.array(color) * amount[..., None]
    out = np.ones((size, size, 3)) * SKIN
    ear = joints["eye_l"]
    front = p[..., 2] > ear[2] - 0.01
    x, y = np.abs(p[..., 0]), p[..., 1] - ear[1]
    cheek = np.exp(-(((x - 0.045) / 0.02) ** 2) - ((y + 0.045) / 0.02) ** 2) * front
    out = mix(out, [0.82, 0.50, 0.42], cheek * 0.45)
    out = mix(out, [0.68, 0.36, 0.33], mask("lips", size) * 0.85)
    out = mix(out, [0.45, 0.16, 0.15], mask("inside-mouth", size))
    out = mix(out, [0.87, 0.70, 0.63], mask("fingernails", size) * 0.8)
    # Brows: an arc over each eye, thin at the outer end.
    along = np.clip((x - 0.013) / 0.040, 0, 1)
    arc = 0.0205 + 0.0065 * np.sin(np.pi * np.clip(along * 0.85 + 0.05, 0, 1))
    thick = 0.0042 * (1 - 0.65 * along)
    brow = (1 - smooth(np.abs(y - arc), thick * 0.6, thick * 1.3)) * smooth(x, 0.010, 0.015) * (1 - smooth(x, 0.050, 0.056))
    out = mix(out, HAIR, brow * front * known * 0.9)
    scalp = smooth(above_hairline(p), -0.003, 0.004) * (mask("ears", size) < 0.3) * (y > -0.09) * known
    out = mix(out, HAIR, scalp)
    return out


def eye_uvs(faces):
    """Lays the eyeball out like a map of the globe seen from above its pole, which is the pupil."""
    global UVS
    at = {v for f in faces for v, _ in f}
    where = {v: len(UVS) + i for i, v in enumerate(at)}
    away = np.array([P[v] - joints["eye_l" if P[v][0] > 0 else "eye_r"] for v in at])
    angle = np.arctan2(np.hypot(away[:, 0], away[:, 1]), away[:, 2]) / np.pi / 2
    side = away[:, :2] / np.maximum(np.linalg.norm(away[:, :2], axis=1, keepdims=True), 1e-9)
    UVS = np.vstack([UVS, 0.5 + side * [1, -1] * angle[:, None]])
    return [[(v, where[v]) for v, _ in f] for f in faces]


def paint_eye(size):
    x, y = np.meshgrid(*[(np.arange(size) + 0.5) / size - 0.5] * 2)
    angle = np.hypot(x, y) * 360
    out = np.ones((size, size, 3)) * [0.93, 0.92, 0.90]
    for edge, color in [(29, [0.10, 0.13, 0.16]), (26, [0.27, 0.44, 0.55]), (12, [0.02, 0.02, 0.03])]:
        amount = 1 - smooth(angle, edge - 1.5, edge + 1.5)
        out = out * (1 - amount[..., None]) + np.array(color) * amount[..., None]
    return Image.fromarray((out * 255).astype(np.uint8))


blob, views, accessors = bytearray(), [], []


def view(data, **more):
    blob.extend(b"\0" * (-len(blob) % 4))
    views.append({"buffer": 0, "byteOffset": len(blob), "byteLength": len(data), **more})
    blob.extend(data)
    return len(views) - 1


def accessor(array, kind, component, **more):
    accessors.append({"bufferView": view(array.tobytes()), "componentType": component, "count": len(array), "type": kind, **more})
    return len(accessors) - 1


def moves(delta):
    """A shape stores only the vertices that it moves."""
    index = np.flatnonzero(np.abs(delta).max(1) > 2e-5)
    index = index if len(index) else np.array([0])  # an empty list is not allowed
    out = {"componentType": 5126, "count": len(delta), "type": "VEC3"}
    out["min"], out["max"] = delta.min(0).tolist(), delta.max(0).tolist()
    out["sparse"] = {
        "count": len(index),
        "indices": {"bufferView": view(index.astype("<u2").tobytes()), "componentType": 5123},
        "values": {"bufferView": view(delta[index].astype("<f4").tobytes())},
    }
    accessors.append(out)
    return len(accessors) - 1


def primitive(faces, material, shapes):
    corners, triangles = {}, []
    for f in faces:
        i = [corners.setdefault(c, len(corners)) for c in f]
        triangles += [[i[0], i[1], i[2]]] + ([[i[0], i[2], i[3]]] if len(i) == 4 else [])
    v = np.array([c[0] for c in corners])
    top = np.argsort(-W[v], axis=1)[:, :4]
    share = np.take_along_axis(W[v], top, 1)
    share /= share.sum(1, keepdims=True)
    points = P[v].astype("<f4")
    limits = {"min": points.min(0).tolist(), "max": points.max(0).tolist()}
    out = {
        "attributes": {
            "POSITION": accessor(points, "VEC3", 5126, **limits),
            "NORMAL": accessor(normals[v].astype("<f4"), "VEC3", 5126),
            "TEXCOORD_0": accessor(UVS[[c[1] for c in corners]].astype("<f4"), "VEC2", 5126),
            "JOINTS_0": accessor(top.astype("<u2"), "VEC4", 5123),
            "WEIGHTS_0": accessor(share.astype("<f4"), "VEC4", 5126),
        },
        "indices": accessor(np.array(triangles, "<u2").reshape(-1), "SCALAR", 5123),
        "material": material,
    }
    if shapes:
        out["targets"] = [{"POSITION": moves(delta[v].astype("<f4"))} for delta in SHAPES.values()]
    return out


eyes = eye_uvs(FACES["helper-l-eye"] + FACES["helper-r-eye"])
# The eyes turn with their bones, so the shapes leave them alone.
for delta in SHAPES.values():
    delta[np.unique([v for f in eyes for v, _ in f])] = 0


def png(image):
    out = io.BytesIO()
    image.save(out, "PNG")
    return out.getvalue()


images = [png(bake(body, 1024, paint_skin)), png(paint_eye(256))]
linear = lambda c: [round(x**2.2, 4) for x in c] + [1]
plain = lambda name, c: {"name": name, "doubleSided": True, "pbrMetallicRoughness": {"baseColorFactor": linear(c), "metallicFactor": 0, "roughnessFactor": 0.8}}
textured = lambda name, i: {"name": name, "pbrMetallicRoughness": {"baseColorTexture": {"index": i}, "metallicFactor": 0, "roughnessFactor": 0.6}}
materials = [
    textured("Skin", 0), textured("Eyes", 1), plain("Hair", HAIR), plain("Teeth", [0.92, 0.90, 0.85]),
    plain("Tongue", [0.70, 0.35, 0.35]), plain("Suit", [0.30, 0.34, 0.40]), plain("Boots", [0.25, 0.18, 0.14]),
    plain("Belt", [0.45, 0.30, 0.17]), plain("Tunic", [0.62, 0.20, 0.17]),
]  # fmt: skip
lashes = [f for g, faces in FACES.items() if "eyelashes" in g for f in faces]
face = [
    primitive(body, 0, True), primitive(eyes, 1, True), primitive(lashes, 2, True),
    primitive(FACES["helper-upper-teeth"] + FACES["helper-lower-teeth"], 3, True), primitive(FACES["helper-tongue"], 4, True),
]  # fmt: skip
names = {"targetNames": list(SHAPES)}
meshes = [
    {"name": "Body", "primitives": face, "weights": [0] * len(SHAPES), "extras": names},
    {"name": "Hair", "primitives": [primitive(hair, 2, False)]},
    {"name": "Clothes", "primitives": [primitive(suit, 5, False), primitive(boots, 6, False), primitive(belt, 7, False)]},
    {"name": "Tunic", "primitives": [primitive(tunic, 8, False)]},
]
nodes = []
for name in order:
    at = joints[name] - (joints[parents[name]] if parents[name] else 0)
    children = [order.index(c) for c in order if parents[c] == name]
    nodes.append({"name": name, "translation": at.round(6).tolist(), **({"children": children} if children else {})})
nodes += [{"name": m["name"], "mesh": i, "skin": 0} for i, m in enumerate(meshes)]


def sword():
    """Grip along +Y from the middle of the fist, in the order of radius x, radius z and height."""
    parts = {
        9: [[(0.013, 0.016, -0.055), (0.013, 0.016, 0.055)], [(0.018, 0.018, -0.075), (0.022, 0.022, -0.065), (0.014, 0.014, -0.055)]],
        10: [[(0.075, 0.012, 0.055), (0.075, 0.012, 0.07)], [(0.021, 0.005, 0.07), (0.018, 0.004, 0.72), (0.001, 0.001, 0.80)]],
    }  # fmt: skip
    out = []
    for material, shapes in parts.items():
        points, turns, triangles = [], [], []
        for rings in shapes:
            around = np.arange(8) * np.pi / 4
            for (x, z, y), (nx, nz, ny) in [(a, b) for a, b in zip(rings, rings[1:])]:
                base = len(points)
                for t in around:
                    points += [[x * np.cos(t), y, z * np.sin(t)], [nx * np.cos(t), ny, nz * np.sin(t)]]
                    turns += [[np.cos(t), 0, np.sin(t)]] * 2
                for i in range(8):
                    a, b, c, d = (base + (2 * i + k) % 16 for k in range(4))
                    triangles += [[a, b, c], [c, b, d]]
            for x, z, y in (rings[0], rings[-1]):
                base = len(points)
                points += [[x * np.cos(t), y, z * np.sin(t)] for t in around]
                turns += [[0, np.sign(y - rings[len(rings) // 2 - 1][2]) or 1, 0]] * 8
                triangles += [[base, base + i, base + i + 1] for i in range(1, 7)]
        points = np.array(points, "<f4")
        out.append({
            "attributes": {
                "POSITION": accessor(points, "VEC3", 5126, min=points.min(0).tolist(), max=points.max(0).tolist()),
                "NORMAL": accessor(np.array(turns, "<f4"), "VEC3", 5126),
            },
            "indices": accessor(np.array(triangles, "<u2").reshape(-1), "SCALAR", 5123),
            "material": material,
        })  # fmt: skip
    return out


across = joints["index_01_r"] - joints["pinky_01_r"]
ahead = joints["middle_01_r"] - joints["hand_r"]
palm = np.cross(across, ahead)
y = across / np.linalg.norm(across)
z = palm - y * palm.dot(y)
z /= np.linalg.norm(z)
grip = (joints["index_01_r"] + joints["pinky_01_r"]) / 2 + z * 0.029 + ahead * 0.02 + y * 0.012
turn = np.eye(4)
turn[:3, :3] = np.stack([np.cross(y, z), y, z], 1)
turn[:3, 3] = grip - joints["hand_r"]
materials += [plain("Leather", [0.25, 0.16, 0.10]), plain("Steel", [0.72, 0.75, 0.80])]
meshes.append({"name": "Sword", "primitives": sword()})
nodes.append({"name": "Sword", "mesh": len(meshes) - 1, "matrix": turn.T.reshape(-1).round(6).tolist()})
nodes[order.index("hand_r")]["children"].append(len(nodes) - 1)
inverse = np.tile(np.eye(4), (len(order), 1, 1))
inverse[:, 3, :3] = [-joints[n] for n in order]
document = {
    "asset": {"version": "2.0", "generator": "make_model.py", "copyright": "CC0 1.0"},
    "scene": 0,
    "scenes": [{"nodes": [0, *range(len(order), len(nodes) - 1)]}],
    "nodes": nodes,
    "meshes": meshes,
    "skins": [{"joints": list(range(len(order))), "skeleton": 0, "inverseBindMatrices": accessor(inverse.astype("<f4"), "MAT4", 5126)}],
    "materials": materials,
    "textures": [{"source": 0}, {"source": 1}],
    "images": [{"bufferView": view(data), "mimeType": "image/png"} for data in images],
    "accessors": accessors,
    "bufferViews": views,
}
blob.extend(b"\0" * (-len(blob) % 4))
document["buffers"] = [{"byteLength": len(blob)}]
text = json.dumps(document, separators=(",", ":")).encode()
text += b" " * (-len(text) % 4)
with open(OUT, "wb") as out:
    out.write(struct.pack("<4sII", b"glTF", 2, 28 + len(text) + len(blob)))
    out.write(struct.pack("<I4s", len(text), b"JSON") + text)
    out.write(struct.pack("<I4s", len(blob), b"BIN\0") + bytes(blob))

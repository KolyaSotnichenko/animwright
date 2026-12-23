"""Runs NVIDIA GEM-X on one video and writes the motion as an Aviato recording.

Aviato starts this with the Python of a GEM-X folder. It talks back in lines on stdout that begin
with "aviato:". The model code and its weights stay in that folder.
"""

import argparse
import json
import os
import shutil
import sys
import tempfile
from pathlib import Path

# Engine bone names and the SOMA joints that they are taken from.
BONES = {
    "hips": "Hips",
    "spine": "Spine2",
    "chest": "Chest",
    "head": "Head",
}
for side, soma in (("r", "Right"), ("l", "Left")):
    BONES |= {
        f"upper_arm_{side}": f"{soma}Arm",
        f"lower_arm_{side}": f"{soma}ForeArm",
        f"hand_{side}": f"{soma}Hand",
        f"upper_leg_{side}": f"{soma}Leg",
        f"lower_leg_{side}": f"{soma}Shin",
        f"foot_{side}": f"{soma}Foot",
        f"toes_{side}": f"{soma}ToeBase",
    }
LEGS = ("LeftShin", "LeftFoot", "RightShin", "RightFoot")


def tell(kind, text):
    print(f"aviato:{kind}:{text}", flush=True)


def make_ffmpeg_reachable(root):
    """GEM-X calls plain `ffmpeg`. GEM-X Studio brings one that is not on the PATH."""
    if shutil.which("ffmpeg"):
        return
    name = "ffmpeg.exe" if os.name == "nt" else "ffmpeg"
    folder = root / "studio_data" / "bin"
    if not (folder / name).is_file():
        try:
            import imageio_ffmpeg
        except ImportError:
            raise SystemExit("FFmpeg is not installed") from None
        folder = Path(tempfile.mkdtemp(prefix="aviato-ffmpeg-"))
        shutil.copy2(imageio_ffmpeg.get_ffmpeg_exe(), folder / name)
        (folder / name).chmod(0o755)
    os.environ["PATH"] = f"{folder}{os.pathsep}{os.environ.get('PATH', '')}"


def legs_seen(result, joint_names):
    """Share of the frames in which the knees and ankles are found inside the picture."""
    points = result["conditions"]["kp2d_native77"][0].float().cpu().numpy()
    size = result["video"]["normalized"]
    legs = points[:, [joint_names.index(n) for n in LEGS]]
    inside = (legs[..., 0] > 0) & (legs[..., 0] < size["width"]) & (legs[..., 1] > 0) & (legs[..., 1] < size["height"])
    return float((inside & (legs[..., 2] > 0.5)).all(axis=1).mean())


def recording(result, soma_assets, device):
    import numpy as np
    import torch
    from gem.motion.geometry import MotionGeometry
    from gem.motion.postprocess import contact
    from gem.motion.postprocess.api import PostprocessBody
    from scipy.spatial.transform import Rotation

    geometry = MotionGeometry(str(soma_assets), device=device, chunk_size=128)
    body = PostprocessBody(geometry.body_model)
    names = list(body.soma.public_joint_names)[1:]
    params = result["pred_soma_params_global"]
    length = params["transl"].shape[1]

    def joints(values):
        with torch.inference_mode():
            moved = contact._soma_forward(body, values)["transforms"][0, :, 1:].double().cpu().numpy()
        return moved[..., :3, :3], moved[..., :3, 3]

    turns, places = [], []
    for start in range(0, length, 128):
        chunk = {
            name: (value[:, start : start + 128] if value.ndim == 3 else value).to(device)
            for name, value in params.items()
        }
        turn, place = joints(chunk)
        turns.append(turn)
        places.append(place)
    turns, places = np.concatenate(turns), np.concatenate(places)

    rest = {name: (value[:, :1] if value.ndim == 3 else value).clone().to(device) for name, value in params.items()}
    for name in ("body_pose", "global_orient", "transl"):
        rest[name].zero_()
    rest_turns, rest_places = joints(rest)
    _, skin = next(iter(geometry.iter_chunks(rest)))
    rest_places = rest_places[0]
    middle = rest_places[names.index("Hips")]
    rest_places = rest_places - [middle[0], float(skin["vertices"][0, 0][:, 1].min()), middle[2]]

    use = [names.index(soma) for soma in BONES.values()]
    away = turns[:, use] @ rest_turns[0][use].transpose(0, 2, 1)
    turned = Rotation.from_matrix(away.reshape(-1, 3, 3)).as_quat().reshape(length, len(use), 4)
    sure = torch.sigmoid(result["static_conf_logits"][0].float()).cpu().numpy()
    source = result["video"]["source"]
    return {
        "format": "aviato-recording-1",
        "fps": 30.0,
        "made_by": "GEM-X",
        "video": {
            "file": source["path"],
            "start": source["requested_start"],
            "duration": source["selected_duration"],
            "fps": source["fps"],
        },
        "bones": list(BONES),
        "rest": np.round(rest_places[use], 5).tolist(),
        "positions": np.round(places[:, use], 5).tolist(),
        "turns": np.round(turned, 6).tolist(),
        # Left ankle, left ball, right ankle, right ball, and then the wrists.
        "contacts": {
            "foot_l": np.round(sure[:, 0:2].max(axis=1), 3).tolist(),
            "foot_r": np.round(sure[:, 2:4].max(axis=1), 3).tolist(),
        },
        "legs_seen": round(legs_seen(result, names), 3),
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--video")
    parser.add_argument("--out", type=Path)
    parser.add_argument("--start", type=float, default=0.0)
    parser.add_argument("--duration", type=float)
    parser.add_argument("--camera", choices=("static", "background"), default="static")
    parser.add_argument("--device", default="auto")
    parser.add_argument("--check", action="store_true", help="only say whether everything is there")
    args = parser.parse_args()
    root = args.root.resolve()
    sys.path.insert(0, str(root))

    config_path = root / "docs" / "configs" / "body_video_native77.yaml"
    soma_assets = root / "assets" / "soma"
    try:
        import torch
        from gem.inference.body_video import load_body_video_config, run_body_video
    except ImportError as error:
        raise SystemExit(f"GEM-X is not installed in {root}: {error}") from None
    config = load_body_video_config(config_path)
    needed = [config[s]["checkpoint"] for s in ("pose", "observations", "detector", "motion")]
    needed += [config["motion"]["stats"], soma_assets]
    missing = [str(path) for path in needed if not Path(path).exists()]
    if missing:
        raise SystemExit("GEM-X lacks these files: " + ", ".join(missing))
    make_ffmpeg_reachable(root)
    device = args.device
    if device == "auto":
        device = "cuda" if torch.cuda.is_available() else "cpu"
    name = torch.cuda.get_device_name() if device.startswith("cuda") else "processor"
    tell("device", name)
    if args.check:
        return

    config.setdefault("camera", {})["mode"] = args.camera
    result = run_body_video(
        args.video,
        config,
        device=device,
        start=args.start,
        duration=args.duration,
        progress=lambda message: tell("stage", message),
    )
    tell("stage", "Placing the joints")
    args.out.write_text(json.dumps(recording(result, soma_assets, device), allow_nan=False), encoding="utf-8")
    tell("done", args.out)


if __name__ == "__main__":
    main()

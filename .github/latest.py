"""Writes the file in which an installed app looks for a new version: latest.py <version> <folder of the installers>."""
import json
import pathlib
import sys

version, folder = sys.argv[1], pathlib.Path(sys.argv[2])
FILES = {
    "darwin-aarch64": "Animwright-Mac.app.tar.gz",
    "darwin-x86_64": "Animwright-Mac.app.tar.gz",
    "windows-x86_64": "Animwright-Windows.exe",
    "linux-x86_64": "Animwright-Linux.deb",
}
base = f"https://github.com/KolyaSotnichenko/animwright/releases/download/v{version}"
platforms = {
    platform: {"url": f"{base}/{name}", "signature": (folder / f"{name}.sig").read_text()}
    for platform, name in FILES.items()
}
print(json.dumps({"version": version, "platforms": platforms}, indent=2))

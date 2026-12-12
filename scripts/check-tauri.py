"""Check both shells against the shared UI before the native build (Python 3.11+)."""
import json
import sys
import tomllib
from pathlib import Path


def npm_version(root, section, package):
    pin = json.loads((root / "package.json").read_text())[section][package]
    lock = json.loads((root / "package-lock.json").read_text())["packages"]
    if pin != lock[""][section][package] or pin != lock["node_modules/" + package]["version"]:
        sys.exit(f"{root}: update package-lock.json for {package} {pin}")
    return pin


desktop, ios = Path("app"), Path("apps/ios")
api = npm_version(desktop, "dependencies", "@tauri-apps/api")
cli = "@tauri-apps/cli"
if npm_version(desktop, "devDependencies", cli) != npm_version(ios, "devDependencies", cli):
    sys.exit("Pin the same @tauri-apps/cli in app and apps/ios")

for root in (desktop, ios):
    shell = root / "src-tauri"
    manifest = tomllib.loads((shell / "Cargo.toml").read_text())
    lock = tomllib.loads((shell / "Cargo.lock").read_text())
    versions = {p["version"] for p in lock["package"] if p["name"] == "tauri"}
    for section in (["dependencies", "dev-dependencies"] if root == desktop else ["dependencies"]):
        pin = manifest[section]["tauri"]["version"]
        if versions != {pin.removeprefix("=")}:
            sys.exit(f"{shell}: tauri {pin} in [{section}] disagrees with Cargo.lock")
        # Tauri checks major and minor. Rust and JS patches can ship independently.
        if pin.removeprefix("=").split(".")[:2] != api.split(".")[:2]:
            sys.exit(f"{shell}: tauri {pin} must match @tauri-apps/api {api} major and minor")

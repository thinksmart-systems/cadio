"""Stage Cadio resources shared by native release targets."""
from pathlib import Path
import json
import shutil
import subprocess

ROOT = Path(__file__).resolve().parents[1]

def stage_sdk(dest):
    # The design SDK uses workspace dependencies. Ship source and its lock alongside
    # the executable so 'cadio init' never points at a release builder's checkout.
    dest.mkdir(parents=True)
    workspace = (ROOT / "Cargo.toml").read_text().replace('    "crates/cadio-app",\n', '')
    (dest / "Cargo.toml").write_text(workspace)
    for name in ("Cargo.lock", "LICENSE", "NOTICE", "THIRD-PARTY-NOTICES.md"):
        shutil.copy2(ROOT / name, dest / name)
    for name in ("model", "kernel", "viewer", "exchange", "design"):
        src = ROOT / "crates" / ("cadio-" + name)
        out = dest / "crates" / src.name
        out.mkdir(parents=True)
        shutil.copytree(src / "src", out / "src")
        shutil.copy2(src / "Cargo.toml", out / "Cargo.toml")
        if (src / "build.rs").is_file():
            shutil.copy2(src / "build.rs", out / "build.rs")


def stage_resources(res):
    shutil.copy2(ROOT / "crates/cadio-app/assets/cadio-icon.svg", res / "cadio-icon.svg")
    stage_sdk(res / "sdk")
    for name in ("LICENSE", "NOTICE", "THIRD-PARTY-NOTICES.md"):
        shutil.copy2(ROOT / name, res / name)
    shutil.copytree(ROOT / "examples", res / "examples")
    shutil.copytree(ROOT / "skills/cadio", res / "skills/cadio")


def stage_installer(dest):
    """Build outside the SDK workspace and sign alongside the main executable."""
    source = ROOT / "tools/cadio-installer"
    subprocess.run(["cargo", "build", "--release", "--locked"], cwd=source, check=True)
    metadata = subprocess.check_output(
        ["cargo", "metadata", "--no-deps", "--locked", "--format-version=1"], cwd=source)
    target = Path(json.loads(metadata)["target_directory"])
    shutil.copy2(target / "release/cadio-installer", dest / "cadio-installer")

#!/usr/bin/env python3
"""Assemble the GTK desktop and CLI for the build host."""
import argparse
import hashlib
import json
import os
import platform
import re
import shutil
import subprocess
import tarfile
import tempfile
from pathlib import Path

from native_resources import ROOT, stage_resources, stage_installer


VERSION_RE = re.compile(
    r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-beta\.((?:0|[1-9]\d*)(?:\.(?:0|[1-9]\d*))?))?"
)


def allowed_beta_bases(pkg_version):
    major, minor, patch = map(int, pkg_version.split("."))
    return {pkg_version, f"{major}.{minor}.{patch + 1}"}


def validate_version(version, pkg_version, channel):
    match = VERSION_RE.fullmatch(version)
    if not match:
        raise ValueError("expected a semantic release version")
    base = f"{match.group(1)}.{match.group(2)}.{match.group(3)}"
    is_beta = match.group(4) is not None
    if is_beta != (channel == "beta"):
        raise ValueError("version differs from the selected channel")
    if channel == "beta":
        if base not in allowed_beta_bases(pkg_version):
            raise ValueError("beta version differs from the workspace version or next patch")
    elif version != pkg_version:
        raise ValueError("version differs from the workspace")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--out", required=True, type=Path)
    p.add_argument("--profile", choices=["release","dev"], default="release")
    p.add_argument("--channel", choices=["stable","beta"], default="stable")
    p.add_argument("--version")
    p.add_argument("--commit", default="")
    a = p.parse_args()
    if platform.system() != "Linux": p.error("requires Linux")
    meta = json.loads(subprocess.check_output(["cargo","metadata","--locked","--no-deps","--format-version=1"],cwd=ROOT))
    base = next(r["version"] for r in meta["packages"] if r["name"]=="cadio-app")
    version = a.version or base
    try:
        validate_version(version, base, a.channel)
    except ValueError as exc:
        p.error(str(exc))
    triple = {"aarch64":"aarch64","x86_64":"x86_64"}[platform.machine()]+"-unknown-linux-gnu"
    subprocess.run(["cargo","build","--locked","-p","cadio-app","--bin","cadio","--no-default-features",
                    "--features","nsh","--profile",a.profile],cwd=ROOT,env={**os.environ,"CADIO_BUILD_VERSION":version},check=True)
    binary = Path(meta["target_directory"])/("debug" if a.profile=="dev" else "release")/"cadio"
    out = a.out.resolve()
    out.mkdir(parents=True,exist_ok=True)
    if (out/"Cadio").exists(): p.error("use a fresh output directory")
    with tempfile.TemporaryDirectory(dir=out) as tmp:
        bundle = Path(tmp)/"Cadio"
        (bundle/"bin").mkdir(parents=True)
        shutil.copy2(binary,bundle/"bin/cadio")
        res = bundle/"share/cadio"
        res.mkdir(parents=True)
        stage_resources(res)
        stage_installer(bundle / "bin")
        (res/"release.json").write_text(json.dumps({"product":"cadio","version":version,"target":triple}))
        if subprocess.check_output([bundle/"bin/cadio","--version"],text=True).strip() != "cadio "+version:
            raise ValueError("wrong executable version")
        archive = out/f"cadio-{version}-{triple}.tar.gz"
        with tarfile.open(archive,"w:gz") as tar: tar.add(bundle,arcname="Cadio")
        bundle.rename(out/"Cadio")
    sha = hashlib.sha256(archive.read_bytes()).hexdigest()
    artifact = {"url":f"https://github.com/thinksmart-systems/cadio/releases/download/v{version}/{archive.name}", "sha256":sha}
    manifest = {"schema_version":1,"product":"cadio","version":version,"channel":a.channel,"targets":{triple:artifact}}
    if a.commit:
        manifest["commit"] = a.commit
    (out/("latest.json" if a.channel=="stable" else "beta.json")).write_text(json.dumps(manifest,indent=2)+"\n")
    (out/"checksums.txt").write_text(f"{sha}  {archive.name}\n")
    print(archive)


if __name__ == "__main__":
    main()

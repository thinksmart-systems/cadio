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
COMMIT_RE = re.compile(r"^[0-9a-fA-F]{7,40}$")
TARGET_SHA_RE = re.compile(r"^[0-9a-f]{40}$")


def _repo_version_tags(pkg_version):
    major, minor, _ = map(int, pkg_version.split("."))
    probe = subprocess.run(
        ["git", "-C", str(ROOT), "tag", "--list", f"v{major}.{minor}.*"],
        capture_output=True,
        text=True,
        check=False,
    )
    if probe.returncode != 0:
        return None
    return {line.strip() for line in probe.stdout.splitlines() if line.strip()}


def allowed_beta_bases(pkg_version, existing_tags=None):
    major, minor, patch = map(int, pkg_version.split("."))
    allowed = {pkg_version, f"{major}.{minor}.{patch + 1}"}
    if existing_tags is not None:
        next_patch = patch
        while f"v{major}.{minor}.{next_patch}" in existing_tags:
            next_patch += 1
        allowed.add(f"{major}.{minor}.{next_patch}")
    return allowed


def validate_version(version, pkg_version, channel, *, existing_tags=None):
    match = VERSION_RE.fullmatch(version)
    if not match:
        raise ValueError("expected a semantic release version")
    base = f"{match.group(1)}.{match.group(2)}.{match.group(3)}"
    is_beta = match.group(4) is not None
    if is_beta != (channel == "beta"):
        raise ValueError("version differs from the selected channel")
    if channel == "beta":
        if base not in allowed_beta_bases(pkg_version, existing_tags=existing_tags):
            raise ValueError("beta version differs from the workspace version or next untagged patch")
    elif version != pkg_version:
        raise ValueError("version differs from the workspace")


def validate_commit_and_sha(commit, target_sha):
    if commit and not COMMIT_RE.fullmatch(commit):
        raise ValueError(f"invalid commit SHA: {commit!r}")
    if target_sha and not TARGET_SHA_RE.fullmatch(target_sha):
        raise ValueError(f"invalid 40-char lowercase target_sha: {target_sha!r}")
    if commit and target_sha and not target_sha.startswith(commit.lower()):
        raise ValueError(f"commit {commit!r} is not a prefix of target_sha {target_sha!r}")


def build_release_metadata(version, triple, *, commit="", channel_neutral=False):
    numeric = version.split("-")[0]
    bundle_version = numeric if (channel_neutral or "-beta." not in version) else version
    meta = {"product": "cadio", "version": bundle_version, "target": triple}
    if commit:
        meta["commit"] = commit
    return meta


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--out", required=True, type=Path)
    p.add_argument("--profile", choices=["release","dev"], default="release")
    p.add_argument("--channel", choices=["stable","beta"], default="stable")
    p.add_argument("--version")
    p.add_argument("--commit", default="")
    p.add_argument("--target-sha", default="")
    p.add_argument("--channel-neutral", action="store_true")
    a = p.parse_args()
    if platform.system() != "Linux": p.error("requires Linux")
    meta = json.loads(subprocess.check_output(["cargo","metadata","--locked","--no-deps","--format-version=1"],cwd=ROOT))
    base = next(r["version"] for r in meta["packages"] if r["name"]=="cadio-app")
    version = a.version or base
    try:
        validate_version(
            version,
            base,
            a.channel,
            existing_tags=_repo_version_tags(base) if a.channel == "beta" else None,
        )
        validate_commit_and_sha(a.commit, a.target_sha)
    except ValueError as exc:
        p.error(str(exc))
    triple = {"aarch64":"aarch64","x86_64":"x86_64"}[platform.machine()]+"-unknown-linux-gnu"
    release_meta = build_release_metadata(
        version, triple, commit=a.commit, channel_neutral=a.channel_neutral
    )
    bundle_version = release_meta["version"]
    build_env = {**os.environ, "CADIO_BUILD_VERSION": bundle_version}
    if a.commit:
        build_env["CADIO_BUILD_COMMIT"] = a.commit
    subprocess.run(["cargo","build","--locked","-p","cadio-app","--bin","cadio","--no-default-features",
                    "--features","nsh","--profile",a.profile],cwd=ROOT,env=build_env,check=True)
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
        (res/"release.json").write_text(json.dumps(release_meta))
        expected_version_out = f"cadio {bundle_version} ({a.commit})" if a.commit else f"cadio {bundle_version}"
        actual = subprocess.check_output([bundle/"bin/cadio","--version"],text=True).strip()
        if actual != expected_version_out:
            raise ValueError(f"wrong executable version: expected {expected_version_out!r}, got {actual!r}")
        archive = out/f"cadio-{version}-{triple}.tar.gz"
        with tarfile.open(archive,"w:gz") as tar: tar.add(bundle,arcname="Cadio")
        bundle.rename(out/"Cadio")
    sha = hashlib.sha256(archive.read_bytes()).hexdigest()
    artifact = {"url":f"https://github.com/thinksmart-systems/cadio/releases/download/v{version}/{archive.name}", "sha256":sha}
    manifest = {"schema_version":1,"product":"cadio","version":version,"channel":a.channel,"targets":{triple:artifact}}
    if a.channel == "beta":
        manifest["channel_neutral"] = bool(a.channel_neutral)
    if a.commit:
        manifest["commit"] = a.commit
    if a.target_sha:
        manifest["target_sha"] = a.target_sha
    (out/("latest.json" if a.channel=="stable" else "beta.json")).write_text(json.dumps(manifest,indent=2)+"\n")
    (out/"checksums.txt").write_text(f"{sha}  {archive.name}\n")
    print(archive)


if __name__ == "__main__":
    main()

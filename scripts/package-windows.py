#!/usr/bin/env python3
"""Assemble the native Windows desktop application and CLI for the build host."""
import argparse
import json
import os
import platform
import re
import shutil
import subprocess
import tempfile
import zipfile
from pathlib import Path

from native_resources import ROOT, sha256_file, stage_resources


VERSION_RE = re.compile(
    r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-beta\.((?:0|[1-9]\d*)(?:\.(?:0|[1-9]\d*))?))?"
)
COMMIT_RE = re.compile(r"^[0-9a-fA-F]{7,40}$")
TARGET_SHA_RE = re.compile(r"^[0-9a-f]{40}$")
REPO_RELEASES = "https://github.com/thinksmart-systems/cadio/releases/download"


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


def target_triple(machine=None):
    raw = (machine if machine is not None else platform.machine()).lower()
    arch_map = {
        "amd64": "x86_64",
        "x86_64": "x86_64",
        "x64": "x86_64",
        "arm64": "aarch64",
        "aarch64": "aarch64",
    }
    if raw not in arch_map:
        raise ValueError(f"unsupported Windows architecture: {raw!r}")
    return f"{arch_map[raw]}-pc-windows-msvc"


def create_windows_zip(bundle_dir, archive_path):
    """Archive `bundle_dir` under top-level `Cadio/` with deterministic POSIX zip paths."""
    bundle_dir = Path(bundle_dir)
    archive_path = Path(archive_path)
    entries = sorted(bundle_dir.rglob("*"), key=lambda p: p.relative_to(bundle_dir).as_posix())
    with zipfile.ZipFile(archive_path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        for entry in entries:
            rel = entry.relative_to(bundle_dir).as_posix()
            arcname = f"Cadio/{rel}"
            if entry.is_dir():
                info = zipfile.ZipInfo(f"{arcname}/")
                zf.writestr(info, b"")
            else:
                zf.write(entry, arcname=arcname)
    return archive_path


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


def build_manifest(
    version,
    channel,
    triple,
    archive_name,
    sha256_hex,
    size_bytes,
    commit="",
    target_sha="",
    channel_neutral=None,
):
    if not re.fullmatch(r"[0-9a-f]{64}", sha256_hex):
        raise ValueError("expected lowercase 64-digit SHA-256 hex digest")
    validate_commit_and_sha(commit, target_sha)
    artifact = {
        "url": f"{REPO_RELEASES}/v{version}/{archive_name}",
        "sha256": sha256_hex,
        "size": int(size_bytes),
    }
    manifest = {
        "schema_version": 1,
        "product": "cadio",
        "version": version,
        "channel": channel,
        "targets": {triple: artifact},
    }
    if channel == "beta" and channel_neutral is not None:
        manifest["channel_neutral"] = bool(channel_neutral)
    if commit:
        manifest["commit"] = commit
    if target_sha:
        manifest["target_sha"] = target_sha
    return manifest


def stage_windows_installer(dest, profile="release"):
    """Build tools/cadio-installer outside the SDK workspace and copy cadio-installer.exe."""
    source = ROOT / "tools/cadio-installer"
    cmd = ["cargo", "build", "--locked"]
    if profile == "release":
        cmd.append("--release")
    subprocess.run(cmd, cwd=source, check=True)
    metadata = subprocess.check_output(
        ["cargo", "metadata", "--no-deps", "--locked", "--format-version=1"],
        cwd=source,
    )
    target = Path(json.loads(metadata)["target_directory"])
    subdir = "debug" if profile == "dev" else "release"
    shutil.copy2(target / subdir / "cadio-installer.exe", Path(dest) / "cadio-installer.exe")


def stage_installer_and_checksums(archive):
    """Use the release manifest's exact two-space separator on every host."""
    out = archive.parent
    installer = out / "install.ps1"
    shutil.copyfile(ROOT / "scripts" / installer.name, installer)
    checksums = {path.name: sha256_file(path) for path in (archive, installer)}
    (out / "checksums.txt").write_text(
        "".join(f"{sha}  {name}\n" for name, sha in checksums.items()), encoding="utf-8", newline="\n"
    )
    return checksums[archive.name]


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--out", required=True, type=Path)
    p.add_argument("--profile", choices=["release", "dev"], default="release")
    p.add_argument("--channel", choices=["stable", "beta"], default="stable")
    p.add_argument("--version")
    p.add_argument("--commit", default="")
    p.add_argument("--target-sha", default="")
    p.add_argument("--channel-neutral", action="store_true")
    a = p.parse_args()
    if platform.system() != "Windows":
        p.error("requires Windows")

    meta = json.loads(
        subprocess.check_output(
            ["cargo", "metadata", "--locked", "--no-deps", "--format-version=1"],
            cwd=ROOT,
        )
    )
    base = next(r["version"] for r in meta["packages"] if r["name"] == "cadio-app")
    version = a.version or base
    try:
        validate_version(
            version,
            base,
            a.channel,
            existing_tags=_repo_version_tags(base) if a.channel == "beta" else None,
        )
        validate_commit_and_sha(a.commit, a.target_sha)
        triple = target_triple()
    except ValueError as exc:
        p.error(str(exc))

    release_meta = build_release_metadata(
        version, triple, commit=a.commit, channel_neutral=a.channel_neutral
    )
    bundle_version = release_meta["version"]
    build_env = {**os.environ, "CADIO_BUILD_VERSION": bundle_version}
    if a.commit:
        build_env["CADIO_BUILD_COMMIT"] = a.commit

    subprocess.run(
        [
            "cargo",
            "build",
            "--locked",
            "-p",
            "cadio-app",
            "--bin",
            "cadio",
            "--no-default-features",
            "--features",
            "nsh",
            "--profile",
            a.profile,
        ],
        cwd=ROOT,
        env=build_env,
        check=True,
    )
    binary = Path(meta["target_directory"]) / ("debug" if a.profile == "dev" else "release") / "cadio.exe"
    out = a.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    if (out / "Cadio").exists():
        p.error("use a fresh output directory")

    with tempfile.TemporaryDirectory(dir=out) as tmp:
        bundle = Path(tmp) / "Cadio"
        (bundle / "bin").mkdir(parents=True)
        shutil.copy2(binary, bundle / "bin" / "cadio.exe")
        res = bundle / "share" / "cadio"
        res.mkdir(parents=True)
        stage_resources(res)
        stage_windows_installer(bundle / "bin", profile=a.profile)
        (res / "release.json").write_text(
            json.dumps(release_meta),
            encoding="utf-8",
        )
        expected_version_out = f"cadio {bundle_version} ({a.commit})" if a.commit else f"cadio {bundle_version}"
        got = subprocess.check_output([bundle / "bin" / "cadio.exe", "--version"], text=True).strip()
        if got != expected_version_out:
            raise ValueError(f"wrong executable version: expected {expected_version_out!r}, got {got!r}")
        archive = out / f"cadio-{version}-{triple}.zip"
        create_windows_zip(bundle, archive)
        bundle.rename(out / "Cadio")

    sha = stage_installer_and_checksums(archive)
    manifest = build_manifest(
        version=version,
        channel=a.channel,
        triple=triple,
        archive_name=archive.name,
        sha256_hex=sha,
        size_bytes=archive.stat().st_size,
        commit=a.commit,
        target_sha=a.target_sha,
        channel_neutral=a.channel_neutral if a.channel == "beta" else None,
    )
    feed_name = "latest.json" if a.channel == "stable" else "beta.json"
    (out / feed_name).write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(archive)


if __name__ == "__main__":
    main()

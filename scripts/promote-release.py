#!/usr/bin/env python3
"""Promote a verified, signed, notarized Cadio beta release to Stable without rebuilding."""

from __future__ import annotations

import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import plistlib
import posixpath
import re
import shutil
import stat
import subprocess
import sys
import tarfile
import tomllib
import zipfile

TARGETS = {
    "aarch64-apple-darwin": ".zip",
    "x86_64-unknown-linux-gnu": ".tar.gz",
    "x86_64-pc-windows-msvc": ".zip",
}
SIGNING_PROOF = "signing-proof-aarch64-apple-darwin.txt"
NOTARY_JSON = "notary-aarch64-apple-darwin.json"
AUDIT_PROOFS = (SIGNING_PROOF, NOTARY_JSON)
INSTALLERS = ("install.sh", "install.ps1")
DEFAULT_REPO = "thinksmart-systems/cadio"
EXPECTED_BUNDLE_ID = "systems.thinksmart.cadio"

STRICT_SEMVER_RE = re.compile(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$")
BETA_SEMVER_RE = re.compile(
    r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)-beta\.((?:0|[1-9]\d*)(?:\.(?:0|[1-9]\d*))?)$"
)
HEX40_RE = re.compile(r"^[0-9a-f]{40}$")
HEX64_RE = re.compile(r"^[0-9a-f]{64}$")
COMMIT_RE = re.compile(r"^[0-9a-fA-F]{7,40}$")
DIGEST_SHA256_RE = re.compile(r"^sha256:([0-9a-f]{64})$")
TEAM_ID_RE = re.compile(r"^[A-Z0-9]{10}$")
CF_BUNDLE_VERSION_RE = re.compile(r"^\d+(?:\.\d+){0,2}$")
CHECKSUM_LINE_RE = re.compile(r"^([0-9a-f]{64})  (\S+)$")
REPO_RE = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$")

GIT_OVERRIDE_ENV_VARS = (
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_PREFIX",
)


class PromotionError(ValueError):
    """Raised when any fail-closed promotion precondition or verification fails."""


def require_regular_file(path: Path, label: str) -> None:
    if not path.exists() or path.is_symlink() or not path.is_file():
        raise PromotionError(f"Missing or non-regular {label}: {path}")


def compute_sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def compute_bytes_sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def atomic_write_text(path: Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp_path = path.with_name(f".{path.name}.tmp")
    tmp_path.write_text(content, encoding="utf-8", newline="\n")
    tmp_path.replace(path)


def sanitized_git_env() -> dict[str, str]:
    return {k: v for k, v in os.environ.items() if k not in GIT_OVERRIDE_ENV_VARS}


def run_git(
    repo_root: Path,
    args: list[str],
    *,
    check: bool = True,
) -> subprocess.CompletedProcess[str]:
    proc = subprocess.run(
        ["git", "-C", str(repo_root), *args],
        text=True,
        capture_output=True,
        env=sanitized_git_env(),
    )
    if check and proc.returncode != 0:
        detail = proc.stderr.strip() or proc.stdout.strip() or f"exit {proc.returncode}"
        raise PromotionError(f"git {' '.join(args)} failed: {detail}")
    return proc


def check_commit_prefix(commit: str, target_sha: str, label: str) -> str:
    if not isinstance(commit, str) or not COMMIT_RE.fullmatch(commit):
        raise PromotionError(f"Invalid {label}: {commit!r}")
    lowered = commit.lower()
    if not target_sha.startswith(lowered):
        raise PromotionError(f"{label} ({commit!r}) is not a prefix of target_sha ({target_sha!r})")
    return lowered


def parse_checksums(path: Path) -> dict[str, str]:
    require_regular_file(path, "checksums.txt")
    entries: dict[str, str] = {}
    lines = path.read_text(encoding="utf-8").splitlines()
    if not lines:
        raise PromotionError("checksums.txt is empty")
    for line in lines:
        match = CHECKSUM_LINE_RE.fullmatch(line)
        if not match:
            raise PromotionError(f"Invalid checksums.txt line: {line!r}")
        sha, name = match.group(1), match.group(2)
        if name in entries:
            raise PromotionError(f"Duplicate entry in checksums.txt: {name}")
        entries[name] = sha
    return entries


def parse_signing_proof(path: Path) -> dict[str, str]:
    require_regular_file(path, SIGNING_PROOF)
    proof: dict[str, str] = {}
    for raw_line in path.read_text(encoding="utf-8").splitlines():
        line = raw_line.strip()
        if not line:
            continue
        if "=" not in line:
            raise PromotionError(f"Invalid line in {SIGNING_PROOF}: {raw_line!r}")
        key, value = line.split("=", 1)
        key = key.strip()
        value = value.strip()
        if not key or key in proof:
            raise PromotionError(f"Invalid or duplicate key in {SIGNING_PROOF}: {key!r}")
        proof[key] = value
    return proof


def parse_notary_json(path: Path) -> dict[str, object]:
    require_regular_file(path, NOTARY_JSON)
    raw = path.read_text(encoding="utf-8")
    raw_json = raw[raw.find("{"):] if "{" in raw else raw
    try:
        data = json.loads(raw_json)
    except json.JSONDecodeError as exc:
        raise PromotionError(f"Invalid JSON in {NOTARY_JSON}: {exc}") from exc
    if not isinstance(data, dict):
        raise PromotionError(f"{NOTARY_JSON} must contain a JSON object")
    if data.get("status") != "Accepted":
        raise PromotionError(
            f"Apple notarization status must be 'Accepted', got {data.get('status')!r}"
        )
    notary_id = data.get("id")
    if not isinstance(notary_id, str) or not notary_id.strip():
        raise PromotionError(f"{NOTARY_JSON} is missing a non-empty submission 'id'")
    return data


def _contains_beta_marker(value: object) -> bool:
    if isinstance(value, str):
        return "-beta" in value.lower()
    if isinstance(value, dict):
        return any(_contains_beta_marker(k) or _contains_beta_marker(v) for k, v in value.items())
    if isinstance(value, (list, tuple)):
        return any(_contains_beta_marker(item) for item in value)
    return False


def _validate_zip_member_name(name: str, allowed_root: str, *, allow_macosx: bool) -> str:
    if not name or "\0" in name or "\\" in name or name.startswith("/"):
        raise PromotionError(f"Unsafe zip member path: {name!r}")
    normalized = posixpath.normpath(name)
    parts = [p for p in name.split("/") if p]
    if ".." in parts or normalized.startswith(".."):
        raise PromotionError(f"Path traversal in zip member: {name!r}")
    if parts[0] == allowed_root:
        return name.rstrip("/")
    if allow_macosx and (
        name.rstrip("/") == "__MACOSX"
        or name.startswith(f"__MACOSX/{allowed_root}/")
        or name.rstrip("/") == f"__MACOSX/._{allowed_root}"
    ):
        return name.rstrip("/")
    raise PromotionError(f"Unexpected zip member path outside {allowed_root}/: {name!r}")


def inspect_macos_zip(
    archive: Path,
    *,
    target_version: str,
    target_sha: str,
    expected_cf_bundle_version: str = "",
) -> dict[str, str]:
    try:
        zf = zipfile.ZipFile(archive, "r")
    except zipfile.BadZipFile as exc:
        raise PromotionError(f"Corrupt macOS zip archive {archive.name}: {exc}") from exc

    with zf:
        infos = zf.infolist()
        if not infos:
            raise PromotionError(f"Empty macOS zip archive: {archive.name}")
        files: dict[str, zipfile.ZipInfo] = {}
        for info in infos:
            cleaned = _validate_zip_member_name(info.filename, "Cadio.app", allow_macosx=True)
            mode = (info.external_attr >> 16) & 0o170000
            if mode not in (0, stat.S_IFDIR, stat.S_IFREG):
                raise PromotionError(f"Non-regular entry in macOS zip: {info.filename!r}")
            if not info.is_dir():
                if cleaned in files:
                    raise PromotionError(f"Duplicate entry in macOS zip: {cleaned}")
                files[cleaned] = info

        required_files = (
            "Cadio.app/Contents/Info.plist",
            "Cadio.app/Contents/MacOS/cadio",
            "Cadio.app/Contents/MacOS/cadio-installer",
            "Cadio.app/Contents/Resources/bin/alan",
            "Cadio.app/Contents/_CodeSignature/CodeResources",
            "Cadio.app/Contents/CodeResources",
        )
        for req in required_files:
            entry = files.get(req)
            if entry is None:
                raise PromotionError(f"macOS archive missing required file: {req}")
            if entry.file_size <= 0:
                raise PromotionError(f"macOS archive has empty required file: {req}")

        plist_bytes = zf.read(files["Cadio.app/Contents/Info.plist"])
        try:
            plist = plistlib.loads(plist_bytes)
        except Exception as exc:
            raise PromotionError(f"Failed to parse Cadio.app/Contents/Info.plist: {exc}") from exc
        if not isinstance(plist, dict):
            raise PromotionError("Cadio.app/Contents/Info.plist must be a dictionary")

        if plist.get("CFBundleIdentifier") != EXPECTED_BUNDLE_ID:
            raise PromotionError(
                f"Unexpected CFBundleIdentifier: {plist.get('CFBundleIdentifier')!r}"
            )
        if plist.get("CFBundleExecutable") != "cadio":
            raise PromotionError(
                f"Unexpected CFBundleExecutable: {plist.get('CFBundleExecutable')!r}"
            )
        if plist.get("CFBundlePackageType") != "APPL":
            raise PromotionError(
                f"Unexpected CFBundlePackageType: {plist.get('CFBundlePackageType')!r}"
            )

        short_ver = plist.get("CFBundleShortVersionString")
        if short_ver != target_version:
            raise PromotionError(
                f"Non-neutral or mismatched CFBundleShortVersionString: "
                f"expected {target_version!r}, got {short_ver!r}"
            )
        cf_build = plist.get("CFBundleVersion")
        if not isinstance(cf_build, str) or not CF_BUNDLE_VERSION_RE.fullmatch(cf_build):
            raise PromotionError(f"Invalid Apple CFBundleVersion in Info.plist: {cf_build!r}")
        if expected_cf_bundle_version and cf_build != expected_cf_bundle_version:
            raise PromotionError(
                f"Info.plist CFBundleVersion ({cf_build!r}) disagrees with signing proof "
                f"({expected_cf_bundle_version!r})"
            )

        if "CadioReleaseVersion" in plist and plist["CadioReleaseVersion"] != target_version:
            raise PromotionError(
                f"Non-neutral CadioReleaseVersion in Info.plist: "
                f"{plist['CadioReleaseVersion']!r} (expected absent or {target_version!r})"
            )
        if _contains_beta_marker(plist):
            raise PromotionError("Info.plist contains a channel-specific '-beta' marker")

        build_commit = plist.get("CadioBuildCommit")
        if build_commit is not None:
            check_commit_prefix(str(build_commit), target_sha, "Info.plist CadioBuildCommit")

        cadio_bytes = zf.read(files["Cadio.app/Contents/MacOS/cadio"])
        return {
            "cf_bundle_version": cf_build,
            "binary_sha256": compute_bytes_sha256(cadio_bytes),
        }


def inspect_linux_tarball(
    archive: Path,
    *,
    target_version: str,
    target_sha: str,
) -> dict[str, str]:
    try:
        tf = tarfile.open(archive, "r:gz")
    except (tarfile.TarError, OSError) as exc:
        raise PromotionError(f"Corrupt Linux tarball {archive.name}: {exc}") from exc

    with tf:
        members = tf.getmembers()
        if not members:
            raise PromotionError(f"Empty Linux tarball: {archive.name}")
        files: dict[str, tarfile.TarInfo] = {}
        for member in members:
            name = member.name
            if not name or "\0" in name or name.startswith("/"):
                raise PromotionError(f"Unsafe Linux tarball member path: {name!r}")
            parts = [p for p in name.split("/") if p]
            if not parts or parts[0] != "Cadio" or ".." in parts:
                raise PromotionError(f"Unexpected Linux tarball member path: {name!r}")
            if member.isdir():
                continue
            if not member.isfile():
                raise PromotionError(f"Non-regular entry in Linux tarball: {name!r}")
            cleaned = "/".join(parts)
            if cleaned in files:
                raise PromotionError(f"Duplicate entry in Linux tarball: {cleaned}")
            files[cleaned] = member

        required_files = (
            "Cadio/bin/cadio",
            "Cadio/bin/cadio-installer",
            "Cadio/share/cadio/release.json",
        )
        for req in required_files:
            member = files.get(req)
            if member is None:
                raise PromotionError(f"Linux archive missing required file: {req}")
            if member.size <= 0:
                raise PromotionError(f"Linux archive has empty required file: {req}")

        rel_handle = tf.extractfile(files["Cadio/share/cadio/release.json"])
        if rel_handle is None:
            raise PromotionError("Failed to read Cadio/share/cadio/release.json from Linux archive")
        try:
            rel_meta = json.loads(rel_handle.read().decode("utf-8"))
        except (UnicodeDecodeError, json.JSONDecodeError) as exc:
            raise PromotionError(f"Invalid Linux release.json: {exc}") from exc
        if not isinstance(rel_meta, dict):
            raise PromotionError("Linux release.json must be a JSON object")
        if rel_meta.get("product") != "cadio":
            raise PromotionError(f"Unexpected Linux release.json product: {rel_meta.get('product')!r}")
        if rel_meta.get("version") != target_version:
            raise PromotionError(
                f"Non-neutral or mismatched Linux release.json version: "
                f"expected {target_version!r}, got {rel_meta.get('version')!r}"
            )
        if "target" in rel_meta and rel_meta["target"] != "x86_64-unknown-linux-gnu":
            raise PromotionError(f"Unexpected Linux release.json target: {rel_meta['target']!r}")
        if "commit" in rel_meta and rel_meta["commit"]:
            check_commit_prefix(str(rel_meta["commit"]), target_sha, "Linux release.json commit")

        exe_handle = tf.extractfile(files["Cadio/bin/cadio"])
        if exe_handle is None:
            raise PromotionError("Failed to read Cadio/bin/cadio from Linux archive")
        exe_bytes = exe_handle.read()
        if len(exe_bytes) < 20 or exe_bytes[:6] != b"\x7fELF\x02\x01":
            raise PromotionError("Linux Cadio/bin/cadio is not a 64-bit little-endian ELF binary")
        machine = int.from_bytes(exe_bytes[18:20], "little")
        if machine != 62:
            raise PromotionError(f"Linux Cadio/bin/cadio has unexpected ELF machine: {machine}")

        return {"binary_sha256": compute_bytes_sha256(exe_bytes)}


def _verify_pe_x86_64(data: bytes, label: str) -> None:
    if len(data) < 64 or data[:2] != b"MZ":
        raise PromotionError(f"{label} is missing MZ DOS header")
    pe_offset = int.from_bytes(data[60:64], "little")
    if pe_offset + 6 > len(data):
        raise PromotionError(f"{label} has out-of-bounds PE header offset")
    if data[pe_offset : pe_offset + 4] != b"PE\0\0":
        raise PromotionError(f"{label} is missing PE signature")
    machine = int.from_bytes(data[pe_offset + 4 : pe_offset + 6], "little")
    if machine != 0x8664:
        raise PromotionError(f"{label} has unexpected PE machine 0x{machine:04x} (expected 0x8664)")


def inspect_windows_zip(
    archive: Path,
    *,
    target_version: str,
    target_sha: str,
) -> dict[str, str]:
    try:
        zf = zipfile.ZipFile(archive, "r")
    except zipfile.BadZipFile as exc:
        raise PromotionError(f"Corrupt Windows zip archive {archive.name}: {exc}") from exc

    with zf:
        infos = zf.infolist()
        if not infos:
            raise PromotionError(f"Empty Windows zip archive: {archive.name}")
        files: dict[str, zipfile.ZipInfo] = {}
        for info in infos:
            cleaned = _validate_zip_member_name(info.filename, "Cadio", allow_macosx=False)
            mode = (info.external_attr >> 16) & 0o170000
            if mode not in (0, stat.S_IFDIR, stat.S_IFREG):
                raise PromotionError(f"Non-regular entry in Windows zip: {info.filename!r}")
            if not info.is_dir():
                if cleaned in files:
                    raise PromotionError(f"Duplicate entry in Windows zip: {cleaned}")
                files[cleaned] = info

        required_files = (
            "Cadio/bin/cadio.exe",
            "Cadio/bin/cadio-installer.exe",
            "Cadio/share/cadio/release.json",
        )
        for req in required_files:
            entry = files.get(req)
            if entry is None:
                raise PromotionError(f"Windows archive missing required file: {req}")
            if entry.file_size <= 0:
                raise PromotionError(f"Windows archive has empty required file: {req}")

        try:
            rel_meta = json.loads(zf.read(files["Cadio/share/cadio/release.json"]).decode("utf-8"))
        except (UnicodeDecodeError, json.JSONDecodeError) as exc:
            raise PromotionError(f"Invalid Windows release.json: {exc}") from exc
        if not isinstance(rel_meta, dict):
            raise PromotionError("Windows release.json must be a JSON object")
        if rel_meta.get("product") != "cadio":
            raise PromotionError(
                f"Unexpected Windows release.json product: {rel_meta.get('product')!r}"
            )
        if rel_meta.get("version") != target_version:
            raise PromotionError(
                f"Non-neutral or mismatched Windows release.json version: "
                f"expected {target_version!r}, got {rel_meta.get('version')!r}"
            )
        if "target" in rel_meta and rel_meta["target"] != "x86_64-pc-windows-msvc":
            raise PromotionError(
                f"Unexpected Windows release.json target: {rel_meta['target']!r}"
            )
        if "commit" in rel_meta and rel_meta["commit"]:
            check_commit_prefix(str(rel_meta["commit"]), target_sha, "Windows release.json commit")

        exe_bytes = zf.read(files["Cadio/bin/cadio.exe"])
        _verify_pe_x86_64(exe_bytes, "Windows Cadio/bin/cadio.exe")
        _verify_pe_x86_64(
            zf.read(files["Cadio/bin/cadio-installer.exe"]),
            "Windows Cadio/bin/cadio-installer.exe",
        )
        return {"binary_sha256": compute_bytes_sha256(exe_bytes)}


def verify_release_api_assets(
    release_json_path: Path,
    *,
    beta_ver: str,
    target_sha: str,
    expected_files: dict[str, Path],
    require_digest: bool,
) -> None:
    require_regular_file(release_json_path, "beta release metadata JSON")
    try:
        release_meta = json.loads(release_json_path.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        raise PromotionError(f"Invalid beta release metadata JSON: {exc}") from exc
    if not isinstance(release_meta, dict):
        raise PromotionError("beta release metadata JSON must be an object")

    expected_tag = f"v{beta_ver}"
    if release_meta.get("tagName") != expected_tag:
        raise PromotionError(
            f"Beta release tag mismatch: expected {expected_tag!r}, got {release_meta.get('tagName')!r}"
        )
    if release_meta.get("isDraft") is not False:
        raise PromotionError("Source beta release must not be a draft")
    if release_meta.get("isPrerelease") is not True:
        raise PromotionError("Source beta release must be a prerelease")

    target_commitish = release_meta.get("targetCommitish")
    if target_commitish != target_sha:
        raise PromotionError(
            f"Source beta release targetCommitish ({target_commitish!r}) != "
            f"beta.json target_sha ({target_sha!r})"
        )

    raw_assets = release_meta.get("assets")
    if not isinstance(raw_assets, list):
        raise PromotionError("beta release metadata JSON missing assets list")
    by_name: dict[str, dict[str, object]] = {}
    for asset in raw_assets:
        if not isinstance(asset, dict) or not isinstance(asset.get("name"), str):
            raise PromotionError("Malformed asset entry in beta release metadata JSON")
        name = asset["name"]
        if name in by_name:
            raise PromotionError(f"Duplicate asset {name!r} in beta release metadata JSON")
        by_name[name] = asset

    for name, path in expected_files.items():
        asset = by_name.get(name)
        if asset is None:
            raise PromotionError(f"Source beta release API metadata missing asset: {name}")
        if asset.get("state") != "uploaded":
            raise PromotionError(
                f"Source beta asset {name!r} is not uploaded (state={asset.get('state')!r})"
            )
        actual_size = path.stat().st_size
        api_size = asset.get("size")
        if api_size is not None:
            if isinstance(api_size, bool) or not isinstance(api_size, int) or api_size != actual_size:
                raise PromotionError(
                    f"Source beta asset {name!r} size mismatch: API={api_size!r}, local={actual_size}"
                )
        actual_sha = compute_sha256(path)
        raw_digest = asset.get("digest")
        if isinstance(raw_digest, str) and raw_digest.strip():
            match = DIGEST_SHA256_RE.fullmatch(raw_digest.strip())
            if not match:
                raise PromotionError(f"Invalid GitHub asset digest for {name!r}: {raw_digest!r}")
            if match.group(1) != actual_sha:
                raise PromotionError(
                    f"GitHub Release API digest mismatch for {name!r}: "
                    f"API={match.group(1)}, local={actual_sha}"
                )
        elif require_digest:
            raise PromotionError(
                f"Source beta asset {name!r} missing required GitHub Release API SHA-256 digest"
            )


def resolve_remote_tag_commit(repo_root: Path, stable_tag: str) -> str | None:
    """Resolve remote tag commit SHA (handling both annotated and lightweight tags)."""
    probe = run_git(
        repo_root,
        [
            "ls-remote",
            "--tags",
            "origin",
            f"refs/tags/{stable_tag}",
            f"refs/tags/{stable_tag}^{{}}",
        ],
    )
    refs: dict[str, str] = {}
    for raw_line in probe.stdout.splitlines():
        line = raw_line.strip()
        if not line:
            continue
        parts = line.split("\t", 1)
        if len(parts) != 2:
            raise PromotionError(f"Unexpected git ls-remote output: {raw_line!r}")
        refs[parts[1]] = parts[0]
    if not refs:
        return None
    peeled = refs.get(f"refs/tags/{stable_tag}^{{}}")
    if peeled is not None:
        return peeled
    return refs.get(f"refs/tags/{stable_tag}")


def verify_existing_stable_release(
    release_json_path: Path,
    *,
    stable_tag: str,
    target_sha: str,
    expected_files: set[str],
) -> dict[str, object]:
    """Fail closed on published or incompatible Stable releases; allow resuming compatible drafts."""
    require_regular_file(release_json_path, "existing stable release metadata JSON")
    try:
        release_meta = json.loads(release_json_path.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        raise PromotionError(f"Invalid existing stable release metadata JSON: {exc}") from exc
    if not isinstance(release_meta, dict):
        raise PromotionError("Existing stable release metadata JSON must be an object")

    if release_meta.get("tagName") != stable_tag:
        raise PromotionError(
            f"Existing stable release tag mismatch: expected {stable_tag!r}, "
            f"got {release_meta.get('tagName')!r}"
        )
    if release_meta.get("isDraft") is not True:
        raise PromotionError(
            f"Stable GitHub Release {stable_tag} is already published "
            f"(refusing to overwrite or mutate an immutable release)"
        )
    if release_meta.get("isPrerelease") is not False:
        raise PromotionError(
            f"Existing draft release {stable_tag} must not be marked as a prerelease"
        )

    raw_assets = release_meta.get("assets")
    if not isinstance(raw_assets, list):
        raise PromotionError("Existing stable release metadata JSON missing assets list")
    present_names: set[str] = set()
    for asset in raw_assets:
        if not isinstance(asset, dict) or not isinstance(asset.get("name"), str):
            raise PromotionError("Malformed asset entry in existing stable release metadata JSON")
        present_names.add(asset["name"])

    unexpected = present_names - expected_files
    if unexpected:
        raise PromotionError(
            f"Existing draft release {stable_tag} contains unrecognized assets: {sorted(unexpected)}"
        )

    target_commitish = release_meta.get("targetCommitish")
    if present_names:
        if target_commitish != target_sha:
            raise PromotionError(
                f"Existing non-empty draft release {stable_tag} targets {target_commitish!r}, "
                f"expected {target_sha!r}"
            )
    else:
        if target_commitish not in ("", "main", target_sha):
            raise PromotionError(
                f"Existing draft release {stable_tag} targets incompatible revision {target_commitish!r}"
            )

    return {
        "resuming_draft": True,
        "existing_draft_assets": sorted(present_names),
    }


def load_publish_release_module():
    script_path = Path(__file__).resolve().parent / "publish-release.py"
    spec = importlib.util.spec_from_file_location("cadio_publish_release", script_path)
    if spec is None or spec.loader is None:
        raise PromotionError(f"Failed to load {script_path}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def promote(
    *,
    beta_dir: Path,
    output_dir: Path,
    repo_root: Path,
    repo: str = DEFAULT_REPO,
    version: str = "",
    source_beta_version: str = "",
    main_ref: str = "origin/main",
    beta_release_json: Path | None = None,
    stable_release_json: Path | None = None,
    rolling_beta_manifest: Path | None = None,
    require_release_digest: bool = False,
    check_remote_tags: bool = False,
    check_source_tag: bool = False,
    summary_out: Path | None = None,
) -> dict[str, object]:
    if not REPO_RE.fullmatch(repo):
        raise PromotionError(f"Invalid GitHub repository slug: {repo!r}")

    beta_manifest_path = beta_dir / "beta.json"
    checksums_path = beta_dir / "checksums.txt"
    signing_proof_path = beta_dir / SIGNING_PROOF
    notary_json_path = beta_dir / NOTARY_JSON
    require_regular_file(beta_manifest_path, "beta.json")
    require_regular_file(checksums_path, "checksums.txt")
    require_regular_file(signing_proof_path, SIGNING_PROOF)
    require_regular_file(notary_json_path, NOTARY_JSON)
    for installer in INSTALLERS:
        require_regular_file(beta_dir / installer, installer)

    if rolling_beta_manifest is not None:
        require_regular_file(rolling_beta_manifest, "rolling beta-v2.json")
        if rolling_beta_manifest.read_bytes() != beta_manifest_path.read_bytes():
            raise PromotionError(
                "Rolling beta/beta-v2.json differs from immutable versioned beta release beta.json"
            )

    try:
        beta_manifest = json.loads(beta_manifest_path.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        raise PromotionError(f"Invalid beta.json: {exc}") from exc
    if not isinstance(beta_manifest, dict):
        raise PromotionError("beta.json must be a JSON object")

    schema_version = beta_manifest.get("schema_version")
    if isinstance(schema_version, bool) or schema_version != 1:
        raise PromotionError(f"Unsupported beta.json schema_version: {schema_version!r}")
    if beta_manifest.get("product") != "cadio":
        raise PromotionError(f"Unexpected beta.json product: {beta_manifest.get('product')!r}")
    if beta_manifest.get("channel") != "beta":
        raise PromotionError(f"Unexpected beta.json channel: {beta_manifest.get('channel')!r}")
    if beta_manifest.get("channel_neutral") is False:
        raise PromotionError(
            "Source beta manifest is marked channel_neutral=false (transition betas cannot be promoted to Stable)"
        )

    beta_ver = beta_manifest.get("version")
    if not isinstance(beta_ver, str):
        raise PromotionError("beta.json missing string version")
    beta_match = BETA_SEMVER_RE.fullmatch(beta_ver)
    if not beta_match:
        raise PromotionError(f"Invalid beta version in beta.json: {beta_ver!r}")
    beta_base_semver = f"{beta_match.group(1)}.{beta_match.group(2)}.{beta_match.group(3)}"

    if source_beta_version:
        if not BETA_SEMVER_RE.fullmatch(source_beta_version):
            raise PromotionError(
                f"Invalid --source-beta-version (expected X.Y.Z-beta.N without leading 'v'): "
                f"{source_beta_version!r}"
            )
        if source_beta_version != beta_ver:
            raise PromotionError(
                f"--source-beta-version ({source_beta_version!r}) != beta.json version ({beta_ver!r})"
            )

    target_sha = beta_manifest.get("target_sha")
    if not isinstance(target_sha, str) or not HEX40_RE.fullmatch(target_sha):
        raise PromotionError(
            f"beta.json missing valid 40-char lowercase target_sha: {target_sha!r}"
        )
    raw_commit = beta_manifest.get("commit")
    if raw_commit is not None and raw_commit != "":
        short_commit = check_commit_prefix(str(raw_commit), target_sha, "beta.json commit")
    else:
        short_commit = target_sha[:7]

    targets_obj = beta_manifest.get("targets")
    if not isinstance(targets_obj, dict) or set(targets_obj.keys()) != set(TARGETS.keys()):
        raise PromotionError(
            f"beta.json targets must match {sorted(TARGETS.keys())}, "
            f"got {sorted(targets_obj.keys()) if isinstance(targets_obj, dict) else type(targets_obj).__name__}"
        )

    # Verify all target archives exist, match beta.json metadata, and match checksums.txt.
    checksum_entries = parse_checksums(checksums_path)
    expected_archive_names: dict[str, str] = {}
    expected_files: dict[str, Path] = {
        "beta.json": beta_manifest_path,
        "checksums.txt": checksums_path,
        SIGNING_PROOF: signing_proof_path,
        NOTARY_JSON: notary_json_path,
        **{name: beta_dir / name for name in INSTALLERS},
    }
    for target, ext in TARGETS.items():
        archive_name = f"cadio-{beta_ver}-{target}{ext}"
        archive_path = beta_dir / archive_name
        require_regular_file(archive_path, f"{target} beta archive")
        expected_archive_names[target] = archive_name
        expected_files[archive_name] = archive_path

    base_deliverables = set(expected_archive_names.values()) | set(INSTALLERS)
    if checksum_entries.keys() not in (base_deliverables, base_deliverables | set(AUDIT_PROOFS)):
        raise PromotionError(
            f"checksums.txt file set mismatch: got {sorted(checksum_entries.keys())}"
        )

    actual_shas: dict[str, str] = {}
    for name, expected_sha in checksum_entries.items():
        path = beta_dir / name
        require_regular_file(path, f"checksummed asset {name}")
        actual_sha = compute_sha256(path)
        if actual_sha != expected_sha:
            raise PromotionError(
                f"SHA-256 mismatch for {name}: checksums.txt={expected_sha}, actual={actual_sha}"
            )
        actual_shas[name] = actual_sha

    for target, ext in TARGETS.items():
        item = targets_obj[target]
        if not isinstance(item, dict):
            raise PromotionError(f"beta.json target entry for {target} must be an object")
        archive_name = expected_archive_names[target]
        archive_path = beta_dir / archive_name
        expected_url = f"https://github.com/{repo}/releases/download/v{beta_ver}/{archive_name}"
        if item.get("url") != expected_url:
            raise PromotionError(
                f"beta.json URL mismatch for {target}: expected {expected_url!r}, got {item.get('url')!r}"
            )
        manifest_sha = item.get("sha256")
        if not isinstance(manifest_sha, str) or not HEX64_RE.fullmatch(manifest_sha):
            raise PromotionError(f"Invalid beta.json sha256 for {target}: {manifest_sha!r}")
        if manifest_sha != actual_shas[archive_name]:
            raise PromotionError(
                f"beta.json sha256 mismatch for {target}: "
                f"manifest={manifest_sha}, actual={actual_shas[archive_name]}"
            )
        if "size" in item:
            size_val = item["size"]
            actual_size = archive_path.stat().st_size
            if isinstance(size_val, bool) or not isinstance(size_val, int) or size_val != actual_size:
                raise PromotionError(
                    f"beta.json size mismatch for {target}: manifest={size_val!r}, actual={actual_size}"
                )
        if target == "aarch64-apple-darwin":
            if item.get("signed") is not True or item.get("notarized") is not True:
                raise PromotionError(
                    "beta.json must declare macOS archive as signed=true and notarized=true"
                )

    if beta_release_json is not None:
        verify_release_api_assets(
            beta_release_json,
            beta_ver=beta_ver,
            target_sha=target_sha,
            expected_files=expected_files,
            require_digest=require_release_digest,
        )

    # Verify Git ancestry, Cargo.toml workspace version at target_sha, and tag non-existence.
    obj_type = run_git(repo_root, ["cat-file", "-t", target_sha]).stdout.strip()
    if obj_type != "commit":
        raise PromotionError(f"target_sha {target_sha} is not a commit (type={obj_type!r})")

    ancestry = run_git(
        repo_root, ["merge-base", "--is-ancestor", target_sha, main_ref], check=False
    )
    if ancestry.returncode != 0:
        raise PromotionError(f"target_sha {target_sha} is not an ancestor of {main_ref}")

    if check_source_tag:
        source_tag_probe = run_git(
            repo_root, ["rev-parse", "-q", "--verify", f"refs/tags/v{beta_ver}^{{commit}}"], check=False
        )
        if source_tag_probe.returncode != 0:
            raise PromotionError(f"Source beta git tag v{beta_ver} not found locally")
        source_tag_sha = source_tag_probe.stdout.strip()
        if source_tag_sha != target_sha:
            raise PromotionError(
                f"Source beta git tag v{beta_ver} points to {source_tag_sha}, expected {target_sha}"
            )

    cargo_toml_raw = run_git(repo_root, ["show", f"{target_sha}:Cargo.toml"]).stdout
    try:
        cargo_data = tomllib.loads(cargo_toml_raw)
        cargo_version = cargo_data["workspace"]["package"]["version"].strip()
    except (tomllib.TOMLDecodeError, KeyError, AttributeError) as exc:
        raise PromotionError(f"Failed to read [workspace.package].version at {target_sha}: {exc}") from exc
    cargo_match = STRICT_SEMVER_RE.fullmatch(cargo_version)
    if not cargo_match:
        raise PromotionError(
            f"Cargo.toml [workspace.package].version at {target_sha} is not strict X.Y.Z: {cargo_version!r}"
        )

    cargo_major, cargo_minor, cargo_patch = (
        int(cargo_match.group(1)),
        int(cargo_match.group(2)),
        int(cargo_match.group(3)),
    )
    beta_major, beta_minor, beta_patch = (
        int(beta_match.group(1)),
        int(beta_match.group(2)),
        int(beta_match.group(3)),
    )

    if beta_base_semver == cargo_version:
        resolved_version = cargo_version
    else:
        if beta_major != cargo_major or beta_minor != cargo_minor or beta_patch <= cargo_patch:
            raise PromotionError(
                f"Source beta base SemVer ({beta_base_semver}) is incompatible with "
                f"Cargo.toml version at {target_sha} ({cargo_version})"
            )
        for prior_patch in range(cargo_patch, beta_patch):
            prior_tag = f"v{cargo_major}.{cargo_minor}.{prior_patch}"
            prior_local = run_git(
                repo_root, ["rev-parse", "-q", "--verify", f"refs/tags/{prior_tag}"], check=False
            )
            exists_remote = (
                prior_local.returncode != 0
                and check_remote_tags
                and resolve_remote_tag_commit(repo_root, prior_tag) is not None
            )
            if prior_local.returncode != 0 and not exists_remote:
                raise PromotionError(
                    f"Source beta base ({beta_base_semver}) skips missing tag {prior_tag} "
                    f"(Cargo.toml version at {target_sha} is {cargo_version})"
                )
        resolved_version = beta_base_semver

    if version:
        if not STRICT_SEMVER_RE.fullmatch(version):
            raise PromotionError(
                f"Invalid --version (expected strict SemVer X.Y.Z without leading 'v'): {version!r}"
            )
        target_version = version
    else:
        target_version = resolved_version

    if target_version != resolved_version:
        raise PromotionError(
            f"Requested Stable version ({target_version}) != resolved version ({resolved_version}; "
            f"Cargo.toml at {target_sha} is {cargo_version})"
        )
    if target_version != beta_base_semver:
        raise PromotionError(
            f"Stable version ({target_version}) != source beta base SemVer ({beta_base_semver} from {beta_ver})"
        )

    stable_tag = f"v{target_version}"
    expected_stable_files = {
        "latest.json",
        "checksums.txt",
        *INSTALLERS,
        *AUDIT_PROOFS,
        *(f"cadio-{target_version}-{target}{ext}" for target, ext in TARGETS.items()),
    }

    resuming_draft = False
    if stable_release_json is not None:
        draft_state = verify_existing_stable_release(
            stable_release_json,
            stable_tag=stable_tag,
            target_sha=target_sha,
            expected_files=expected_stable_files,
        )
        resuming_draft = bool(draft_state["resuming_draft"])

    local_tag_exists = False
    local_tag_probe = run_git(
        repo_root, ["rev-parse", "-q", "--verify", f"refs/tags/{stable_tag}"], check=False
    )
    if local_tag_probe.returncode == 0:
        local_tag_commit = run_git(
            repo_root,
            ["rev-parse", "-q", "--verify", f"refs/tags/{stable_tag}^{{commit}}"],
            check=False,
        )
        resolved_local = local_tag_commit.stdout.strip() if local_tag_commit.returncode == 0 else ""
        if resolved_local != target_sha:
            raise PromotionError(
                f"Target Stable tag {stable_tag} already exists locally pointing to "
                f"{resolved_local or local_tag_probe.stdout.strip()!r}, expected {target_sha!r} "
                f"(refusing to overwrite or force-tag)"
            )
        local_tag_exists = True

    remote_tag_exists = False
    if check_remote_tags:
        resolved_remote = resolve_remote_tag_commit(repo_root, stable_tag)
        if resolved_remote is not None:
            if resolved_remote != target_sha:
                raise PromotionError(
                    f"Target Stable tag {stable_tag} already exists on origin pointing to "
                    f"{resolved_remote!r}, expected {target_sha!r} "
                    f"(refusing to overwrite or force-tag)"
                )
            remote_tag_exists = True

    # Verify Apple notarization report and signing proof.
    notary_data = parse_notary_json(notary_json_path)
    notary_id = str(notary_data["id"]).strip()
    proof = parse_signing_proof(signing_proof_path)
    if proof.get("product") != "cadio":
        raise PromotionError(f"{SIGNING_PROOF} product mismatch: {proof.get('product')!r}")
    if proof.get("version") != beta_ver:
        raise PromotionError(
            f"{SIGNING_PROOF} version mismatch: expected {beta_ver!r}, got {proof.get('version')!r}"
        )
    if proof.get("target") != "aarch64-apple-darwin":
        raise PromotionError(f"{SIGNING_PROOF} target mismatch: {proof.get('target')!r}")
    if (
        proof.get("signed") != "true"
        or proof.get("notarized") != "true"
        or proof.get("notary_status") != "Accepted"
    ):
        raise PromotionError(
            f"{SIGNING_PROOF} must confirm signed=true, notarized=true, and notary_status=Accepted"
        )
    team_id = proof.get("team_id", "")
    if not TEAM_ID_RE.fullmatch(team_id):
        raise PromotionError(f"{SIGNING_PROOF} missing valid 10-char team_id: {team_id!r}")
    if proof.get("bundle_version") != target_version:
        raise PromotionError(
            f"{SIGNING_PROOF} bundle_version ({proof.get('bundle_version')!r}) != {target_version!r}"
        )
    proof_cf_bundle_version = proof.get("cf_bundle_version", "")
    if not CF_BUNDLE_VERSION_RE.fullmatch(proof_cf_bundle_version):
        raise PromotionError(
            f"{SIGNING_PROOF} missing valid cf_bundle_version: {proof_cf_bundle_version!r}"
        )
    if proof.get("target_sha") != target_sha:
        raise PromotionError(
            f"{SIGNING_PROOF} target_sha ({proof.get('target_sha')!r}) != {target_sha!r}"
        )
    if "commit" in proof:
        check_commit_prefix(proof["commit"], target_sha, f"{SIGNING_PROOF} commit")
    if proof.get("notary_id") != notary_id:
        raise PromotionError(
            f"{SIGNING_PROOF} notary_id ({proof.get('notary_id')!r}) != {NOTARY_JSON} id ({notary_id!r})"
        )
    macos_beta_archive_name = expected_archive_names["aarch64-apple-darwin"]
    if proof.get("archive_sha256") != actual_shas[macos_beta_archive_name]:
        raise PromotionError(
            f"{SIGNING_PROOF} archive_sha256 ({proof.get('archive_sha256')!r}) != "
            f"actual macOS archive sha256 ({actual_shas[macos_beta_archive_name]!r})"
        )

    # Deep archive content & channel-neutrality inspection across all three platforms.
    macos_info = inspect_macos_zip(
        beta_dir / expected_archive_names["aarch64-apple-darwin"],
        target_version=target_version,
        target_sha=target_sha,
        expected_cf_bundle_version=proof.get("cf_bundle_version", ""),
    )
    linux_info = inspect_linux_tarball(
        beta_dir / expected_archive_names["x86_64-unknown-linux-gnu"],
        target_version=target_version,
        target_sha=target_sha,
    )
    windows_info = inspect_windows_zip(
        beta_dir / expected_archive_names["x86_64-pc-windows-msvc"],
        target_version=target_version,
        target_sha=target_sha,
    )
    binary_shas = {
        "aarch64-apple-darwin": macos_info["binary_sha256"],
        "x86_64-unknown-linux-gnu": linux_info["binary_sha256"],
        "x86_64-pc-windows-msvc": windows_info["binary_sha256"],
    }

    # Prepare fresh output directory and copy archives & installers byte-for-byte.
    if output_dir.is_symlink() or (output_dir.exists() and not output_dir.is_dir()):
        raise PromotionError(f"Output path is not a directory: {output_dir}")
    if output_dir.exists() and any(output_dir.iterdir()):
        raise PromotionError(f"Output directory must be empty: {output_dir}")
    output_dir.mkdir(parents=True, exist_ok=True)

    stable_targets: dict[str, dict[str, object]] = {}
    stable_checksums: dict[str, str] = {}
    summary_targets: dict[str, dict[str, object]] = {}

    for target, ext in TARGETS.items():
        src_name = expected_archive_names[target]
        dst_name = f"cadio-{target_version}-{target}{ext}"
        src_path = beta_dir / src_name
        dst_path = output_dir / dst_name
        shutil.copyfile(src_path, dst_path)
        copied_sha = compute_sha256(dst_path)
        if copied_sha != actual_shas[src_name] or dst_path.stat().st_size != src_path.stat().st_size:
            raise PromotionError(f"Byte-for-byte copy verification failed for {dst_name}")

        src_entry = targets_obj[target]
        stable_entry: dict[str, object] = {
            "url": f"https://github.com/{repo}/releases/download/{stable_tag}/{dst_name}",
            "sha256": copied_sha,
        }
        if target == "aarch64-apple-darwin":
            stable_entry["signed"] = True
            stable_entry["notarized"] = True
        if "size" in src_entry:
            stable_entry["size"] = int(src_entry["size"])
        stable_targets[target] = stable_entry
        stable_checksums[dst_name] = copied_sha
        summary_targets[target] = {
            "source_archive": src_name,
            "archive": dst_name,
            "sha256": copied_sha,
            "size": dst_path.stat().st_size,
            "binary_sha256": binary_shas[target],
        }

    for installer in INSTALLERS:
        src_path = beta_dir / installer
        dst_path = output_dir / installer
        shutil.copyfile(src_path, dst_path)
        if installer == "install.sh":
            dst_path.chmod(0o755)
        copied_sha = compute_sha256(dst_path)
        if copied_sha != actual_shas[installer]:
            raise PromotionError(f"Byte-for-byte copy verification failed for {installer}")
        stable_checksums[installer] = copied_sha

    notary_dst = output_dir / NOTARY_JSON
    shutil.copyfile(notary_json_path, notary_dst)
    if compute_sha256(notary_dst) != compute_sha256(notary_json_path):
        raise PromotionError(f"Byte-for-byte copy verification failed for {NOTARY_JSON}")

    promoted_proof_lines = [
        "product=cadio",
        f"version={target_version}",
        f"promoted_from={beta_ver}",
        "target=aarch64-apple-darwin",
        "signed=true",
        "notarized=true",
        "notary_status=Accepted",
        f"team_id={team_id}",
        f"bundle_version={target_version}",
        f"cf_bundle_version={macos_info['cf_bundle_version']}",
        f"commit={short_commit}",
        f"target_sha={target_sha}",
        f"notary_id={notary_id}",
        f"archive_sha256={stable_checksums[f'cadio-{target_version}-aarch64-apple-darwin.zip']}",
    ]
    atomic_write_text(output_dir / SIGNING_PROOF, "\n".join(promoted_proof_lines) + "\n")

    stable_manifest = {
        "schema_version": 1,
        "product": "cadio",
        "channel": "stable",
        "version": target_version,
        "commit": short_commit,
        "target_sha": target_sha,
        "promoted_from": beta_ver,
        "targets": stable_targets,
    }
    atomic_write_text(output_dir / "latest.json", json.dumps(stable_manifest, indent=2) + "\n")

    checksum_lines = "".join(
        f"{stable_checksums[name]}  {name}\n" for name in sorted(stable_checksums)
    )
    atomic_write_text(output_dir / "checksums.txt", checksum_lines)

    # Cross-check the assembled Stable bundle against publish-release.py's verifier.
    publish_mod = load_publish_release_module()
    try:
        has_proofs = publish_mod.verify(output_dir, target_version, "stable", repo)
    except ValueError as exc:
        raise PromotionError(f"Assembled Stable bundle failed publish verification: {exc}") from exc
    if not has_proofs:
        raise PromotionError("Assembled Stable bundle is missing required macOS audit proofs")

    summary: dict[str, object] = {
        "product": "cadio",
        "channel": "stable",
        "version": target_version,
        "tag": stable_tag,
        "promoted_from": beta_ver,
        "commit": short_commit,
        "target_sha": target_sha,
        "team_id": team_id,
        "notary_id": notary_id,
        "cf_bundle_version": macos_info["cf_bundle_version"],
        "tag_exists_locally": local_tag_exists,
        "tag_exists_remotely": remote_tag_exists,
        "resuming_draft": resuming_draft,
        "targets": summary_targets,
    }
    if summary_out is not None:
        atomic_write_text(summary_out, json.dumps(summary, indent=2) + "\n")
    return summary


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--beta-dir", type=Path, required=True)
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--repo-root", type=Path, required=True)
    parser.add_argument("--repo", default=DEFAULT_REPO)
    parser.add_argument("--version", default="")
    parser.add_argument("--source-beta-version", default="")
    parser.add_argument("--main-ref", default="origin/main")
    parser.add_argument("--beta-release-json", type=Path)
    parser.add_argument("--stable-release-json", type=Path)
    parser.add_argument("--rolling-beta-manifest", type=Path)
    parser.add_argument("--require-release-digest", action="store_true")
    parser.add_argument("--check-remote-tags", action="store_true")
    parser.add_argument("--check-source-tag", action="store_true")
    parser.add_argument("--summary-out", type=Path)
    args = parser.parse_args()

    try:
        summary = promote(
            beta_dir=args.beta_dir,
            output_dir=args.output_dir,
            repo_root=args.repo_root,
            repo=args.repo,
            version=args.version.strip(),
            source_beta_version=args.source_beta_version.strip(),
            main_ref=args.main_ref,
            beta_release_json=args.beta_release_json,
            stable_release_json=args.stable_release_json,
            rolling_beta_manifest=args.rolling_beta_manifest,
            require_release_digest=args.require_release_digest,
            check_remote_tags=args.check_remote_tags,
            check_source_tag=args.check_source_tag,
            summary_out=args.summary_out,
        )
    except (PromotionError, OSError) as exc:
        sys.exit(f"Cadio promote: {exc}")

    print(
        f"Promoted Cadio {summary['promoted_from']} -> {summary['tag']} "
        f"(commit {summary['commit']})"
    )


if __name__ == "__main__":
    main()

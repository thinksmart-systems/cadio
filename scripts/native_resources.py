"""Stage Cadio resources shared by native release targets."""
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
ALAN_RELEASE_BASE_URL = "https://github.com/thinksmart-systems/alan/releases/download"
ALAN_VERSION_RE = re.compile(
    r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-[0-9A-Za-z.-]+)?$"
)
ALAN_TARGET_RE = re.compile(r"^[A-Za-z0-9._-]+$")
SHA256_RE = re.compile(r"^[0-9a-f]{64}$")


def sha256_file(path):
    digest = hashlib.sha256()
    with Path(path).open("rb") as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def parse_sha256_sidecar(text, expected_filename):
    for raw_line in text.splitlines():
        line = raw_line.strip()
        if not line:
            continue
        parts = line.split(None, 1)
        if len(parts) != 2:
            raise ValueError(f"malformed SHA-256 sidecar line: {raw_line!r}")
        digest, name = parts[0].lower(), parts[1].strip()
        if name.startswith("*"):
            name = name[1:]
        if name.startswith("./"):
            name = name[2:]
        if name == expected_filename:
            if not SHA256_RE.fullmatch(digest):
                raise ValueError(f"invalid SHA-256 digest in sidecar: {digest!r}")
            return digest
    raise ValueError(f"SHA-256 sidecar missing entry for {expected_filename}")


def alan_bundle_urls(version, target, *, base_url=ALAN_RELEASE_BASE_URL):
    if not ALAN_VERSION_RE.fullmatch(version):
        raise ValueError(
            f"invalid ALAN_BUNDLE_VERSION {version!r} (expected SemVer without leading 'v')"
        )
    if not ALAN_TARGET_RE.fullmatch(target):
        raise ValueError(f"invalid ALAN_BUNDLE_TARGET {target!r}")
    archive_name = f"alan-host-{version}-{target}.tar.gz"
    base = base_url.rstrip("/")
    archive_url = f"{base}/v{version}/{archive_name}"
    return archive_name, archive_url, f"{archive_url}.sha256"


def _extract_alan_binary(archive_path, dest_bin):
    with tarfile.open(archive_path, "r:gz") as tf:
        alan_member = None
        for member in tf.getmembers():
            parts = Path(member.name).parts
            if member.name.startswith("/") or ".." in parts:
                raise ValueError(f"unsafe archive member path: {member.name!r}")
            normalized = member.name.lstrip("./")
            if normalized == "alan":
                if not member.isfile():
                    raise ValueError("archive member 'alan' is not a regular file")
                alan_member = member
        if alan_member is None:
            raise ValueError("alan-host archive missing 'alan' executable")
        extracted = tf.extractfile(alan_member)
        if extracted is None:
            raise ValueError("failed to read 'alan' from alan-host archive")
        tmp_dest = dest_bin.with_name(f".{dest_bin.name}.tmp")
        try:
            with extracted, tmp_dest.open("wb") as out:
                shutil.copyfileobj(extracted, out)
            tmp_dest.chmod(0o755)
            tmp_dest.replace(dest_bin)
        except Exception:
            tmp_dest.unlink(missing_ok=True)
            raise


def stage_bundled_alan(res, target, *, env=None, base_url=None):
    """Stage the trimmed `alan` runtime into `<res>/bin/alan` (chmod 0755)."""
    cfg = os.environ if env is None else env
    dest_bin = Path(res) / "bin" / "alan"
    dest_bin.parent.mkdir(parents=True, exist_ok=True)

    pinned_sha = cfg.get("ALAN_BUNDLE_SHA256", "").strip().lower()
    if pinned_sha and not SHA256_RE.fullmatch(pinned_sha):
        raise ValueError(f"invalid ALAN_BUNDLE_SHA256: {pinned_sha!r}")

    bundle_bin = cfg.get("ALAN_BUNDLE_BIN", "").strip()
    if bundle_bin:
        src = Path(bundle_bin)
        if not src.is_file():
            raise ValueError(f"ALAN_BUNDLE_BIN does not point to a regular file: {src}")
        if pinned_sha:
            actual = sha256_file(src)
            if actual != pinned_sha:
                raise ValueError(
                    f"ALAN_BUNDLE_BIN SHA-256 mismatch: expected {pinned_sha}, got {actual}"
                )
        shutil.copy2(src, dest_bin)
        dest_bin.chmod(0o755)
        return dest_bin

    version = cfg.get("ALAN_BUNDLE_VERSION", "").strip()
    if not version:
        raise ValueError(
            "bundled alan runtime is required: set ALAN_BUNDLE_BIN=/path/to/alan "
            "or ALAN_BUNDLE_VERSION=<semver>"
        )

    bundle_target = cfg.get("ALAN_BUNDLE_TARGET", "").strip() or target
    resolved_base = base_url or ALAN_RELEASE_BASE_URL
    archive_name, archive_url, sha_url = alan_bundle_urls(
        version, bundle_target, base_url=resolved_base
    )

    with tempfile.TemporaryDirectory(prefix=".alan-bundle-") as tmp:
        archive_path = Path(tmp) / archive_name
        with urllib.request.urlopen(sha_url, timeout=60) as resp:
            sidecar_text = resp.read().decode("utf-8")
        expected_sha = parse_sha256_sidecar(sidecar_text, archive_name)
        if pinned_sha and expected_sha != pinned_sha:
            raise ValueError(
                f"ALAN_BUNDLE_SHA256 ({pinned_sha}) disagrees with release sidecar ({expected_sha})"
            )
        with urllib.request.urlopen(archive_url, timeout=120) as resp, archive_path.open("wb") as fh:
            shutil.copyfileobj(resp, fh)
        actual_sha = sha256_file(archive_path)
        if actual_sha != expected_sha:
            raise ValueError(
                f"{archive_name} SHA-256 mismatch: expected {expected_sha}, got {actual_sha}"
            )
        _extract_alan_binary(archive_path, dest_bin)
    return dest_bin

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

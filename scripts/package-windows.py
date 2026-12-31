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
SHA1_THUMBPRINT_RE = re.compile(r"^[0-9a-fA-F]{40}$")
TIMESTAMP_URL_RE = re.compile(r"^https?://[^\s\x00-\x1f]+$")
ALLOWED_SIGN_DIGESTS = ("sha256", "sha384", "sha512")
DEFAULT_TIMESTAMP_URL = "http://timestamp.digicert.com"
DEFAULT_SIGN_DESCRIPTION = "Cadio"
DEFAULT_SIGN_URL = "https://github.com/thinksmart-systems/cadio"
WINDOWS_SIGNED_BINARIES = ("bin/cadio-installer.exe", "bin/cadio.exe")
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
    signed=None,
):
    if not re.fullmatch(r"[0-9a-f]{64}", sha256_hex):
        raise ValueError("expected lowercase 64-digit SHA-256 hex digest")
    validate_commit_and_sha(commit, target_sha)
    artifact = {
        "url": f"{REPO_RELEASES}/v{version}/{archive_name}",
        "sha256": sha256_hex,
        "size": int(size_bytes),
    }
    if signed is not None:
        artifact["signed"] = bool(signed)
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


def resolve_signing_config(env=None, *, signtool_which=None):
    """Inspect Windows Authenticode signing environment without leaking secret values.

    Supported explicit certificate selection modes (specify at most one):
    - `CADIO_WIN_CERT_PFX` (optional `CADIO_WIN_CERT_PASSWORD`): PKCS#12 `.pfx`/`.p12` file
    - `CADIO_WIN_CERT_SHA1` (optional `CADIO_WIN_CERT_STORE`, `CADIO_WIN_CERT_MACHINE_STORE`):
      40-hex SHA-1 thumbprint in the Windows certificate store / hardware token
    - `CADIO_WIN_CERT_SUBJECT` (optional `CADIO_WIN_CERT_STORE`, `CADIO_WIN_CERT_MACHINE_STORE`):
      certificate subject substring in the Windows certificate store
    """
    source = os.environ if env is None else env
    which = shutil.which if signtool_which is None else signtool_which

    signtool_env = (
        source.get("CADIO_WIN_SIGNTOOL", "").strip()
        or source.get("SIGNTOOL", "").strip()
    )
    signtool = signtool_env or which("signtool.exe") or which("signtool") or ""

    cert_pfx = source.get("CADIO_WIN_CERT_PFX", "").strip()
    cert_sha1 = source.get("CADIO_WIN_CERT_SHA1", "").strip()
    cert_subject = source.get("CADIO_WIN_CERT_SUBJECT", "").strip()
    cert_store = source.get("CADIO_WIN_CERT_STORE", "").strip()
    machine_store = source.get("CADIO_WIN_CERT_MACHINE_STORE", "").strip().lower() in (
        "1",
        "true",
        "yes",
    )
    has_pfx_password = bool(source.get("CADIO_WIN_CERT_PASSWORD", ""))

    digest_alg = (source.get("CADIO_WIN_SIGN_DIGEST", "sha256").strip() or "sha256").lower()
    timestamp_url = (
        source.get("CADIO_WIN_TIMESTAMP_URL", DEFAULT_TIMESTAMP_URL).strip()
        or DEFAULT_TIMESTAMP_URL
    )
    description = (
        source.get("CADIO_WIN_SIGN_DESCRIPTION", DEFAULT_SIGN_DESCRIPTION).strip()
        or DEFAULT_SIGN_DESCRIPTION
    )
    description_url = (
        source.get("CADIO_WIN_SIGN_URL", DEFAULT_SIGN_URL).strip()
        or DEFAULT_SIGN_URL
    )

    errors = []
    warnings = []
    configured_modes = [
        name
        for name, val in (
            ("pfx", cert_pfx),
            ("sha1", cert_sha1),
            ("subject", cert_subject),
        )
        if val
    ]
    if len(configured_modes) > 1:
        errors.append(
            "multiple Authenticode certificate selectors set "
            f"({', '.join(configured_modes)}); configure exactly one of "
            "CADIO_WIN_CERT_PFX, CADIO_WIN_CERT_SHA1, or CADIO_WIN_CERT_SUBJECT"
        )
        cert_mode = "conflict"
    elif len(configured_modes) == 1:
        cert_mode = configured_modes[0]
    else:
        cert_mode = "none"
        errors.append(
            "no Authenticode certificate configured; set one of "
            "CADIO_WIN_CERT_PFX, CADIO_WIN_CERT_SHA1, or CADIO_WIN_CERT_SUBJECT"
        )

    if cert_mode == "sha1" and not SHA1_THUMBPRINT_RE.fullmatch(cert_sha1):
        errors.append("CADIO_WIN_CERT_SHA1 must be a 40-character hexadecimal SHA-1 thumbprint")
    if cert_mode == "pfx" and not has_pfx_password:
        warnings.append("CADIO_WIN_CERT_PASSWORD is unset; assuming unprotected PFX or store prompt")
    if not signtool:
        errors.append(
            "signtool executable not found; set SIGNTOOL / CADIO_WIN_SIGNTOOL or add Windows SDK to PATH"
        )
    if digest_alg not in ALLOWED_SIGN_DIGESTS:
        errors.append(
            f"unsupported CADIO_WIN_SIGN_DIGEST {digest_alg!r}; expected one of {', '.join(ALLOWED_SIGN_DIGESTS)}"
        )
    if not TIMESTAMP_URL_RE.fullmatch(timestamp_url):
        errors.append(
            f"invalid CADIO_WIN_TIMESTAMP_URL {timestamp_url!r}; expected an http:// or https:// RFC 3161 URL"
        )
    if not TIMESTAMP_URL_RE.fullmatch(description_url):
        errors.append(f"invalid CADIO_WIN_SIGN_URL {description_url!r}")

    return {
        "ready": not errors,
        "signtool": signtool,
        "cert_mode": cert_mode,
        "cert_pfx": cert_pfx,
        "cert_sha1": cert_sha1.lower() if cert_mode == "sha1" else "",
        "cert_subject": cert_subject,
        "cert_store": cert_store,
        "machine_store": machine_store,
        "has_pfx_password": has_pfx_password,
        "digest_alg": digest_alg,
        "timestamp_url": timestamp_url,
        "description": description,
        "description_url": description_url,
        "targets": list(WINDOWS_SIGNED_BINARIES),
        "errors": errors,
        "warnings": warnings,
    }


def build_signtool_commands(
    bundle_dir,
    config,
    *,
    redact_secrets=False,
    pfx_password="",
):
    """Return ordered Authenticode `signtool sign` + `verify` commands for bundle executables."""
    bundle_dir = Path(bundle_dir)
    signtool = config.get("signtool") or "signtool.exe"
    cert_mode = config.get("cert_mode", "none")
    digest = config.get("digest_alg", "sha256")
    timestamp_url = config.get("timestamp_url", DEFAULT_TIMESTAMP_URL)
    description = config.get("description", DEFAULT_SIGN_DESCRIPTION)
    description_url = config.get("description_url", DEFAULT_SIGN_URL)

    cert_args = []
    if cert_mode == "pfx":
        cert_args.extend(["/f", config["cert_pfx"]])
        if config.get("has_pfx_password") or pfx_password:
            cert_args.extend(["/p", "<REDACTED>" if redact_secrets else pfx_password])
    elif cert_mode == "sha1":
        cert_args.extend(["/sha1", config["cert_sha1"]])
        if config.get("cert_store"):
            cert_args.extend(["/s", config["cert_store"]])
        if config.get("machine_store"):
            cert_args.append("/sm")
    elif cert_mode == "subject":
        cert_args.extend(["/n", config["cert_subject"]])
        if config.get("cert_store"):
            cert_args.extend(["/s", config["cert_store"]])
        if config.get("machine_store"):
            cert_args.append("/sm")
    else:
        cert_args.extend(["/f", "<CADIO_WIN_CERT_PFX>"])

    commands = []
    for rel in WINDOWS_SIGNED_BINARIES:
        exe_path = str(bundle_dir / Path(rel))
        commands.append(
            [
                signtool,
                "sign",
                "/v",
                *cert_args,
                "/fd",
                digest,
                "/tr",
                timestamp_url,
                "/td",
                digest,
                "/d",
                description,
                "/du",
                description_url,
                exe_path,
            ]
        )
        commands.append([signtool, "verify", "/pa", "/v", exe_path])
    return commands


def format_signing_dry_run_report(bundle_dir, config):
    """Build a secret-free diagnostic summary for `--sign-dry-run`."""
    commands = build_signtool_commands(bundle_dir, config, redact_secrets=True)
    return {
        "mode": "dry_run",
        "ready": bool(config["ready"]),
        "signtool": config["signtool"] or None,
        "cert_mode": config["cert_mode"],
        "digest_alg": config["digest_alg"],
        "timestamp_url": config["timestamp_url"],
        "targets": list(WINDOWS_SIGNED_BINARIES),
        "commands": commands,
        "errors": list(config["errors"]),
        "warnings": list(config["warnings"]),
    }


def run_authenticode_signing(
    bundle_dir,
    env=None,
    *,
    dry_run=False,
    runner=subprocess.run,
    signtool_which=None,
):
    """Sign and verify staged Windows binaries via Authenticode, or return dry-run diagnostics."""
    source = os.environ if env is None else env
    config = resolve_signing_config(source, signtool_which=signtool_which)
    if dry_run:
        return format_signing_dry_run_report(bundle_dir, config)

    if not config["ready"]:
        raise ValueError(
            "Windows Authenticode signing requested (--sign) but environment is incomplete: "
            + "; ".join(config["errors"])
        )
    bundle_dir = Path(bundle_dir)
    if config["cert_mode"] == "pfx" and not Path(config["cert_pfx"]).is_file():
        raise ValueError(f"CADIO_WIN_CERT_PFX file does not exist: {config['cert_pfx']}")
    for rel in WINDOWS_SIGNED_BINARIES:
        target_bin = bundle_dir / Path(rel)
        if not target_bin.is_file():
            raise ValueError(f"missing Windows binary to sign: {target_bin}")

    commands = build_signtool_commands(
        bundle_dir,
        config,
        redact_secrets=False,
        pfx_password=source.get("CADIO_WIN_CERT_PASSWORD", ""),
    )
    redacted_commands = build_signtool_commands(
        bundle_dir,
        config,
        redact_secrets=True,
    )
    for cmd, safe_cmd in zip(commands, redacted_commands):
        try:
            runner(cmd, check=True)
        except subprocess.CalledProcessError as exc:
            raise RuntimeError(
                f"Authenticode command failed with exit status {exc.returncode}: "
                f"{subprocess.list2cmdline(safe_cmd)}"
            ) from None
        except OSError as exc:
            detail = exc.strerror or type(exc).__name__
            raise RuntimeError(
                f"failed to invoke Authenticode tool ({safe_cmd[0]}): {detail}"
            ) from None
    return {
        "mode": "signed",
        "ready": True,
        "signtool": config["signtool"],
        "cert_mode": config["cert_mode"],
        "digest_alg": config["digest_alg"],
        "timestamp_url": config["timestamp_url"],
        "targets": list(WINDOWS_SIGNED_BINARIES),
        "errors": [],
        "warnings": list(config["warnings"]),
    }


def write_signing_proof(
    path,
    *,
    version,
    target,
    signed,
    authenticode_status,
    cert_mode="",
    digest_alg="sha256",
    timestamp_url="",
    bundle_version="",
    commit="",
    target_sha="",
    archive_sha256="",
):
    """Write a secret-free Authenticode signing proof record matching macOS proof conventions."""
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    lines = [
        "product=cadio",
        f"version={version}",
        f"target={target}",
        f"signed={'true' if signed else 'false'}",
        f"authenticode_status={authenticode_status}",
        f"digest_alg={digest_alg}",
        f"binaries={','.join(WINDOWS_SIGNED_BINARIES)}",
    ]
    if cert_mode:
        lines.append(f"cert_mode={cert_mode}")
    if timestamp_url:
        lines.append(f"timestamp_url={timestamp_url}")
    if bundle_version:
        lines.append(f"bundle_version={bundle_version}")
    if commit:
        lines.append(f"commit={commit}")
    if target_sha:
        lines.append(f"target_sha={target_sha}")
    if archive_sha256:
        lines.append(f"archive_sha256={archive_sha256}")
    path.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")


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
    p.add_argument("--out", type=Path)
    p.add_argument("--profile", choices=["release", "dev"], default="release")
    p.add_argument("--channel", choices=["stable", "beta"], default="stable")
    p.add_argument("--version")
    p.add_argument("--commit", default="")
    p.add_argument("--target-sha", default="")
    p.add_argument("--channel-neutral", action="store_true")
    p.add_argument(
        "--sign",
        action="store_true",
        help="opt in to Windows Authenticode signing of staged binaries via signtool",
    )
    p.add_argument(
        "--sign-dry-run",
        action="store_true",
        help="inspect Windows Authenticode signing readiness and emit sanitized command plan without invoking signtool",
    )
    p.add_argument("--sign-proof-out", type=Path)
    a = p.parse_args()

    if a.sign and a.sign_dry_run:
        p.error("--sign and --sign-dry-run are mutually exclusive")
    if a.sign_dry_run and a.out is None:
        report = run_authenticode_signing(Path("Cadio"), dry_run=True)
        print(json.dumps(report, indent=2))
        return
    if a.out is None:
        p.error("--out is required unless running standalone --sign-dry-run diagnostics")
    if platform.system() != "Windows":
        p.error("requires Windows")

    proof_env = os.getenv("CADIO_WIN_SIGN_PROOF_OUT", "").strip()
    sign_proof_out = a.sign_proof_out or (Path(proof_env) if proof_env else None)
    if a.sign:
        preflight = resolve_signing_config()
        if not preflight["ready"]:
            p.error(
                "Authenticode signing preflight failed: " + "; ".join(preflight["errors"])
            )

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

    authenticode_status = "skipped"
    sign_report = None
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
        if a.sign:
            try:
                sign_report = run_authenticode_signing(bundle, dry_run=False)
            except (ValueError, RuntimeError) as exc:
                sys.exit(f"error: {exc}")
            authenticode_status = "signed"
        elif a.sign_dry_run:
            sign_report = run_authenticode_signing(bundle, dry_run=True)
            authenticode_status = "dry_run"
            print(json.dumps(sign_report, indent=2))
        expected_version_out = f"cadio {bundle_version} ({a.commit})" if a.commit else f"cadio {bundle_version}"
        got = subprocess.check_output([bundle / "bin" / "cadio.exe", "--version"], text=True).strip()
        if got != expected_version_out:
            raise ValueError(f"wrong executable version: expected {expected_version_out!r}, got {got!r}")
        archive = out / f"cadio-{version}-{triple}.zip"
        create_windows_zip(bundle, archive)
        bundle.rename(out / "Cadio")

    sha = stage_installer_and_checksums(archive)
    if sign_proof_out:
        write_signing_proof(
            sign_proof_out,
            version=version,
            target=triple,
            signed=a.sign,
            authenticode_status=authenticode_status,
            cert_mode=(sign_report or {}).get("cert_mode", ""),
            digest_alg=(sign_report or {}).get("digest_alg", "sha256"),
            timestamp_url=(sign_report or {}).get("timestamp_url", ""),
            bundle_version=bundle_version,
            commit=a.commit,
            target_sha=a.target_sha,
            archive_sha256=sha,
        )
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
        signed=True if a.sign else None,
    )
    feed_name = "latest.json" if a.channel == "stable" else "beta.json"
    (out / feed_name).write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(archive)


if __name__ == "__main__":
    main()

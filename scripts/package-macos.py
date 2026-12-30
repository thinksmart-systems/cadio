#!/usr/bin/env python3
"""Build a native Cadio.app and the channel manifest consumed by install.sh."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile
from native_resources import stage_bundled_alan, stage_installer, stage_resources

ROOT = Path(__file__).resolve().parents[1]
APP_ID = "systems.thinksmart.cadio"
VERSION_RE = re.compile(
    r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-beta\.((?:0|[1-9]\d*)(?:\.(?:0|[1-9]\d*))?))?"
)
BUILD_NUMBER_RE = re.compile(r"^\d+(?:\.\d+){0,2}$")
COMMIT_RE = re.compile(r"^[0-9a-fA-F]{7,40}$")
TARGET_SHA_RE = re.compile(r"^[0-9a-f]{40}$")


def run(*cmd, **kwargs):
    return subprocess.run(cmd, check=True, **kwargs)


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
        raise ValueError("bundle version must match release channel")
    if channel == "beta":
        if base not in allowed_beta_bases(pkg_version, existing_tags=existing_tags):
            raise ValueError("beta bundle version must match workspace version or next untagged patch")
    elif version != pkg_version:
        raise ValueError("bundle version must match workspace version")


def extract_team_id(app):
    sig = subprocess.check_output(
        ["/usr/bin/codesign", "-dv", "--verbose=4", str(app)],
        stderr=subprocess.STDOUT,
        text=True,
    )
    match = re.search(r"^TeamIdentifier=([A-Z0-9]{10})$", sig, re.M)
    return match.group(1) if match else os.getenv("APPLE_TEAM_ID", "")


def codesign_commands(app, sign_args):
    """Return codesign commands in Apple notarization order (nested binaries before .app)."""
    app = Path(app)
    alan = app / "Contents/Resources/bin/alan"
    installer = app / "Contents/MacOS/cadio-installer"
    cadio = app / "Contents/MacOS/cadio"
    return [
        ["/usr/bin/codesign", "--force", *sign_args, str(alan)],
        ["/usr/bin/codesign", "--force", *sign_args, str(installer)],
        ["/usr/bin/codesign", "--force", *sign_args, str(cadio)],
        ["/usr/bin/codesign", "--force", *sign_args, str(app)],
        ["/usr/bin/codesign", "--verify", "--deep", "--strict", str(app)],
    ]


def validate_commit_and_sha(commit, target_sha):
    if commit and not COMMIT_RE.fullmatch(commit):
        raise ValueError(f"invalid commit SHA: {commit!r}")
    if target_sha and not TARGET_SHA_RE.fullmatch(target_sha):
        raise ValueError(f"invalid 40-char lowercase target_sha: {target_sha!r}")
    if commit and target_sha and not target_sha.startswith(commit.lower()):
        raise ValueError(f"commit {commit!r} is not a prefix of target_sha {target_sha!r}")


def build_info_plist(version, *, build_number="", commit="", channel_neutral=False):
    numeric = version.split("-")[0]
    is_neutral = channel_neutral or ("-beta." not in version)
    build = build_number or (version.split("-beta.")[-1] if "-beta." in version else numeric)
    if not BUILD_NUMBER_RE.fullmatch(build):
        raise ValueError(f"invalid Apple CFBundleVersion {build!r}")
    plist = {
        "CFBundleIdentifier": APP_ID,
        "CFBundleName": "Cadio",
        "CFBundleDisplayName": "Cadio",
        "CFBundleExecutable": "cadio",
        "CFBundleIconFile": "Cadio.icns",
        "CFBundlePackageType": "APPL",
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundleVersion": build,
        "CFBundleShortVersionString": numeric,
        "NSHighResolutionCapable": True,
        "CFBundleDocumentTypes": [
            {
                "CFBundleTypeName": "Cadio document",
                "CFBundleTypeRole": "Editor",
                "LSItemContentTypes": ["systems.thinksmart.cadio.document"],
                "LSHandlerRank": "Owner",
            }
        ],
        "UTExportedTypeDeclarations": [
            {
                "UTTypeIdentifier": "systems.thinksmart.cadio.document",
                "UTTypeDescription": "Cadio document",
                "UTTypeConformsTo": ["public.plain-text"],
                "UTTypeTagSpecification": {
                    "public.filename-extension": ["cadio"],
                    "public.mime-type": "application/x-cadio",
                },
            }
        ],
    }
    if not is_neutral:
        plist["CadioReleaseVersion"] = version
    if commit:
        plist["CadioBuildCommit"] = commit
    return plist


def write_signing_proof(
    path,
    *,
    version,
    target,
    signed,
    notarized,
    notary_status,
    team_id="",
    bundle_version="",
    cf_bundle_version="",
    commit="",
    target_sha="",
    notary_id="",
    archive_sha256="",
):
    path.parent.mkdir(parents=True, exist_ok=True)
    lines = [
        "product=cadio",
        f"version={version}",
        f"target={target}",
        f"signed={'true' if signed else 'false'}",
        f"notarized={'true' if notarized else 'false'}",
        f"notary_status={notary_status}",
    ]
    if signed and team_id:
        lines.append(f"team_id={team_id}")
    if bundle_version:
        lines.append(f"bundle_version={bundle_version}")
    if cf_bundle_version:
        lines.append(f"cf_bundle_version={cf_bundle_version}")
    if commit:
        lines.append(f"commit={commit}")
    if target_sha:
        lines.append(f"target_sha={target_sha}")
    if notary_id:
        lines.append(f"notary_id={notary_id}")
    if archive_sha256:
        lines.append(f"archive_sha256={archive_sha256}")
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--profile", choices=["dev", "release"], default="release")
    parser.add_argument("--channel", choices=["stable", "beta"], default="stable")
    parser.add_argument("--version")
    parser.add_argument("--commit", default="")
    parser.add_argument("--target-sha", default="")
    parser.add_argument("--build-number", default="")
    parser.add_argument("--channel-neutral", action="store_true")
    parser.add_argument("--sign-proof-out", type=Path)
    parser.add_argument("--notary-json-out", type=Path)
    parser.add_argument("--public", action="store_true", help="sign and notarize with configured Apple credentials")
    a = parser.parse_args()
    if sys.platform != "darwin": parser.error("requires macOS")
    identity = os.getenv("CADIO_SIGN_IDENTITY")
    notary_profile = os.getenv("CADIO_NOTARY_PROFILE")
    notary_key = os.getenv("CADIO_NOTARY_KEY")
    notary_key_id = os.getenv("CADIO_NOTARY_KEY_ID")
    notary_issuer = os.getenv("CADIO_NOTARY_ISSUER")
    has_api_key = bool(notary_key and notary_key_id and notary_issuer)
    if notary_key and not has_api_key:
        parser.error("CADIO_NOTARY_KEY requires CADIO_NOTARY_KEY_ID and CADIO_NOTARY_ISSUER")
    if a.public and (a.profile != "release" or not identity or not (has_api_key or notary_profile)):
        parser.error("--public requires release profile, Developer ID identity and notarytool credentials")
    proof_env = os.getenv("CADIO_SIGN_PROOF_OUT")
    sign_proof_out = a.sign_proof_out or (Path(proof_env) if proof_env else None)
    notary_env = os.getenv("CADIO_NOTARY_JSON_OUT")
    notary_json_out = a.notary_json_out or (Path(notary_env) if notary_env else None)
    meta = json.loads(subprocess.check_output(["cargo","metadata","--format-version=1","--no-deps","--locked"],cwd=ROOT))
    package = next(p for p in meta["packages"] if p["name"] == "cadio-app")
    version = a.version or package["version"]
    try:
        validate_version(
            version,
            package["version"],
            a.channel,
            existing_tags=_repo_version_tags(package["version"]) if a.channel == "beta" else None,
        )
        validate_commit_and_sha(a.commit, a.target_sha)
        plist = build_info_plist(
            version,
            build_number=a.build_number,
            commit=a.commit,
            channel_neutral=a.channel_neutral,
        )
    except ValueError as exc:
        parser.error(str(exc))
    machine = {"arm64":"aarch64","x86_64":"x86_64"}[platform.machine()]
    target = machine + "-apple-darwin"
    if a.public and a.channel == "stable" and version != package["version"]: parser.error("unexpected stable version")
    numeric = version.split("-")[0]
    bundle_version = numeric if (a.channel_neutral or a.channel == "stable") else version
    env = {**os.environ, "CADIO_BUILD_VERSION": bundle_version}
    if a.commit:
        env["CADIO_BUILD_COMMIT"] = a.commit
    run("cargo","build","--locked","-p","cadio-app","--bin","cadio","--no-default-features","--features","nsh",
        "--profile",a.profile,cwd=ROOT,env=env)
    binary = Path(meta["target_directory"]) / ("release" if a.profile == "release" else "debug") / "cadio"
    out = a.out.resolve()
    out.mkdir(parents=True,exist_ok=True)
    archive = out / f"cadio-{version}-{target}.zip"
    notary_status = "skipped"
    notary_id = ""
    team_id = ""
    with tempfile.TemporaryDirectory(dir=out, prefix=".package-") as tmp:
        stage = Path(tmp)
        app = stage / "Cadio.app"
        macos = app / "Contents/MacOS"
        res = app / "Contents/Resources"
        macos.mkdir(parents=True)
        res.mkdir()
        shutil.copy2(binary, macos / "cadio")
        stage_resources(res)
        bundled_alan = stage_bundled_alan(res, target)
        if not (bundled_alan.is_file() and os.access(bundled_alan, os.X_OK)):
            raise ValueError(f"bundled alan binary is not executable: {bundled_alan}")
        stage_installer(macos)
        icons = stage / "Cadio.iconset"
        icons.mkdir()
        for logical in (16,32,128,256,512):
            for scale in (1,2):
                out_icon = icons / ("icon_%dx%d%s.png" % (logical,logical,"@2x" if scale == 2 else ""))
                run("/usr/bin/sips","-s","format","png","-z",str(logical*scale),str(logical*scale),str(res/"cadio-icon.svg"),"--out",str(out_icon))
        run("/usr/bin/iconutil","-c","icns",str(icons),"-o",str(res/"Cadio.icns"))
        (app / "Contents/Info.plist").write_bytes(plistlib.dumps(plist))
        run("/usr/bin/plutil","-lint",str(app/"Contents/Info.plist"))
        keychain = os.environ.get("CADIO_SIGN_KEYCHAIN")
        sign_extra = ["--keychain", keychain] if (a.public and keychain) else []
        sign = ["--options","runtime","--timestamp",*sign_extra,"--sign",identity] if a.public else ["--sign","-"]
        for cmd in codesign_commands(app, sign):
            run(*cmd)
        expected_version_out = f"cadio {bundle_version} ({a.commit})" if a.commit else f"cadio {bundle_version}"
        actual = subprocess.check_output([macos/"cadio","--version"],text=True).strip()
        if actual != expected_version_out:
            raise ValueError(f"executable version mismatch: expected {expected_version_out!r}, got {actual!r}")
        def pack(output):
            run("/usr/bin/ditto","-c","-k","--sequesterRsrc","--keepParent",str(app),str(output))
        if a.public:
            team_id = extract_team_id(app)
            notary = stage / "notary.zip"
            pack(notary)
            if has_api_key:
                notary_cmd = ["xcrun","notarytool","submit",str(notary),
                              "--key",notary_key,"--key-id",notary_key_id,"--issuer",notary_issuer,
                              "--wait","--output-format","json"]
            else:
                extra = ["--keychain", keychain] if keychain else []
                notary_cmd = ["xcrun","notarytool","submit",str(notary),*extra,
                              "--keychain-profile",notary_profile,"--wait","--output-format","json"]
            raw_notary = subprocess.check_output(notary_cmd, text=True)
            if notary_json_out:
                notary_json_out.parent.mkdir(parents=True, exist_ok=True)
                notary_json_out.write_text(raw_notary, encoding="utf-8")
            raw_json = raw_notary[raw_notary.find("{"):] if "{" in raw_notary else raw_notary
            result = json.loads(raw_json)
            notary_status = result.get("status", "Unknown")
            notary_id = str(result.get("id", "")).strip()
            if notary_status != "Accepted":
                raise ValueError(f"Apple did not accept the package (status={notary_status})")
            run("xcrun","stapler","staple",str(app))
            run("xcrun","stapler","validate",str(app))
            run("/usr/sbin/spctl","--assess","--type","execute",str(app))
        packed = stage / archive.name
        pack(packed)
        packed.replace(archive)
        # Keep a development bundle usable with install.sh --local without unpacking it.
        if not a.public:
            local_app = out / "Cadio.app"
            if local_app.exists():
                raise ValueError("use a fresh --out directory; refusing to replace an existing app")
            app.rename(local_app)
    sha = hashlib.sha256()
    with archive.open("rb") as f:
        for chunk in iter(lambda: f.read(1024*1024),b""): sha.update(chunk)
    archive_sha = sha.hexdigest()
    if sign_proof_out:
        write_signing_proof(
            sign_proof_out,
            version=version,
            target=target,
            signed=a.public,
            notarized=a.public,
            notary_status=notary_status,
            team_id=team_id,
            bundle_version=bundle_version,
            cf_bundle_version=plist["CFBundleVersion"],
            commit=a.commit,
            target_sha=a.target_sha,
            notary_id=notary_id,
            archive_sha256=archive_sha,
        )
    url = f"https://github.com/thinksmart-systems/cadio/releases/download/v{version}/{archive.name}"
    artifact = {"url":url,"sha256":archive_sha,"signed":a.public,"notarized":a.public}
    manifest = {"schema_version":1,"product":"cadio","channel":a.channel,"version":version,"targets":{target:artifact}}
    if a.channel == "beta":
        manifest["channel_neutral"] = bool(a.channel_neutral)
    if a.commit:
        manifest["commit"] = a.commit
    if a.target_sha:
        manifest["target_sha"] = a.target_sha
    (out / ("latest.json" if a.channel=="stable" else "beta.json")).write_text(json.dumps(manifest,indent=2)+"\n")
    (out/"checksums.txt").write_text(f"{archive_sha}  {archive.name}\n")
    print(archive)


if __name__ == "__main__":
    main()

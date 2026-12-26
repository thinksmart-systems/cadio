#!/usr/bin/env python3
"""Publish a checked native package and resume an interrupted channel promotion."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

TARGETS = {
    "aarch64-apple-darwin": ".zip",
    "x86_64-unknown-linux-gnu": ".tar.gz",
    "x86_64-pc-windows-msvc": ".zip",
}
SIGNING_PROOF = "signing-proof-aarch64-apple-darwin.txt"
NOTARY_JSON = "notary-aarch64-apple-darwin.json"
AUDIT_PROOFS = (SIGNING_PROOF, NOTARY_JSON)
VERSION = r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)"
BETA_PRERELEASE = r"-beta\.((?:0|[1-9]\d*)(?:\.(?:0|[1-9]\d*))?)"
WATERMARK = "Cadio beta promotion: v"


def version_key(version, channel):
    match = re.fullmatch(VERSION + (BETA_PRERELEASE if channel == "beta" else ""), version)
    if not match:
        raise ValueError(f"invalid {channel} release version {version!r}")
    major, minor, patch = int(match.group(1)), int(match.group(2)), int(match.group(3))
    if channel == "beta":
        pre = tuple(int(part) for part in match.group(4).split("."))
        return (major, minor, patch, False, pre)
    return (major, minor, patch, True, ())


def digest(path):
    sha = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            sha.update(chunk)
    return sha.hexdigest()


def feed(channel):
    return "beta.json" if channel == "beta" else "latest.json"


def names(version, channel, include_proofs=False):
    base = {feed(channel), "install.sh", "install.ps1", "checksums.txt",
            *(f"cadio-{version}-{target}{ext}" for target, ext in TARGETS.items())}
    if include_proofs:
        base.update(AUDIT_PROOFS)
    return base


def verify_audit_proofs(folder, version):
    present = {name for name in AUDIT_PROOFS if (folder / name).exists()}
    if not present:
        return False
    if present != set(AUDIT_PROOFS):
        raise ValueError("incomplete macOS audit proof set")
    proof = {}
    for line in (folder / SIGNING_PROOF).read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line:
            continue
        if "=" not in line:
            raise ValueError("invalid macOS signing proof format")
        key, value = line.split("=", 1)
        proof[key.strip()] = value.strip()
    if (proof.get("signed") != "true" or proof.get("notarized") != "true"
            or proof.get("notary_status") != "Accepted"):
        raise ValueError("macOS signing proof must confirm signed, notarized and Accepted status")
    if "product" in proof and proof["product"] != "cadio":
        raise ValueError("macOS signing proof product mismatch")
    if "version" in proof and proof["version"] != version:
        raise ValueError("macOS signing proof version mismatch")
    if "target" in proof and proof["target"] != "aarch64-apple-darwin":
        raise ValueError("macOS signing proof target mismatch")
    raw_notary = (folder / NOTARY_JSON).read_text(encoding="utf-8")
    raw_json = raw_notary[raw_notary.find("{"):] if "{" in raw_notary else raw_notary
    try:
        notary = json.loads(raw_json)
    except json.JSONDecodeError as exc:
        raise ValueError("invalid macOS notary JSON") from exc
    if not isinstance(notary, dict) or notary.get("status") != "Accepted":
        raise ValueError("macOS notarization proof status must be Accepted")
    return True


def verify(folder, version, channel, repo):
    """Checks the two immutable URLs, version, platform metadata and every deliverable."""
    version_key(version, channel)
    record = json.loads((folder/feed(channel)).read_bytes())
    if (record["schema_version"], record["product"], record["version"], record["channel"]) != (1, "cadio", version, channel):
        raise ValueError("release manifest identity mismatch")
    if set(record["targets"]) != TARGETS.keys():
        raise ValueError("missing or unexpected desktop architecture")
    has_proofs = verify_audit_proofs(folder, version)
    entries = {}
    for line in (folder/"checksums.txt").read_text().splitlines():
        match = re.fullmatch(r"([0-9a-f]{64})  (\S+)", line)
        if not match or match[2] in entries:
            raise ValueError("invalid release checksum list")
        entries[match[2]] = match[1]
    base_checked = names(version, channel) - {feed(channel), "checksums.txt"}
    valid_sets = [base_checked, base_checked | set(AUDIT_PROOFS)] if has_proofs else [base_checked]
    if entries.keys() not in valid_sets:
        raise ValueError("release checksum list does not cover exactly both archives and the installer")
    for name, checksum in entries.items():
        if digest(folder/name) != checksum:
            raise ValueError(f"release checksum conflict for {name}")
    for target, ext in TARGETS.items():
        item = record["targets"][target]
        name = f"cadio-{version}-{target}{ext}"
        url = f"https://github.com/{repo}/releases/download/v{version}/{name}"
        if item["sha256"] != entries[name] or item["url"] != url:
            raise ValueError(f"release manifest and archive differ for {target}")
        if target == "aarch64-apple-darwin" and item.get("notarized") is not True:
            raise ValueError("macOS archive must be notarized")
    return has_proofs


class Github:
    def __init__(self, repo):
        self.repo = repo

    def run(self, *args, check=True):
        proc = subprocess.run(["gh", *map(str, args)], text=True, capture_output=True)
        if check and proc.returncode:
            raise RuntimeError(proc.stderr.strip() or f"gh {args[0]} failed")
        return proc

    def info(self, tag):
        proc = self.run("release", "view", tag, "--repo", self.repo, "--json",
                        "tagName,isDraft,isPrerelease,targetCommitish,assets,body", check=False)
        if proc.returncode:
            if proc.stderr.strip().lower() == "release not found" or "HTTP 404:" in proc.stderr:
                return None
            raise RuntimeError(proc.stderr.strip())
        return json.loads(proc.stdout)

    def tag_commit(self, tag):
        ref = self.run("api", f"repos/{self.repo}/git/ref/tags/{tag}", check=False)
        if ref.returncode:
            if "HTTP 404" in ref.stderr:
                return None
            raise RuntimeError(ref.stderr.strip())
        return self.run("api", f"repos/{self.repo}/commits/{tag}", "--jq", ".sha").stdout.strip()

    def draft(self, tag, sha, channel, rolling=False):
        args = ["release", "create", tag, "--repo", self.repo, "--draft", "--target", sha,
                "--title", "Cadio beta channel" if rolling else f"Cadio {tag[1:]}"]
        if channel == "beta":
            args += ["--prerelease", "--latest=false"]
        else:
            args += ["--verify-tag"]
        self.run(*args, *(["--notes", "The manifest points at an immutable version."] if rolling else ["--generate-notes"]))

    def download(self, tag, name, folder):
        self.run("release", "download", tag, "--repo", self.repo, "-p", name, "-D", folder)

    def upload(self, tag, path, replace=False):
        self.run("release", "upload", tag, path, "--repo", self.repo, *(["--clobber"] if replace else []))

    def make_public(self, tag, channel):
        self.run("release", "edit", tag, "--repo", self.repo, "--draft=false",
                 *(["--prerelease", "--latest=false"] if channel == "beta" else ["--prerelease=false", "--latest"]))

    def retarget(self, tag, sha):
        self.run("release", "edit", tag, "--repo", self.repo, "--target", sha)

    def notes(self, tag, text):
        self.run("release", "edit", tag, "--repo", self.repo, "--notes", text)


def release_info(server, tag, channel):
    info = server.info(tag)
    if info and (info["tagName"] != tag or info["isPrerelease"] != (channel == "beta")):
        raise ValueError(f"existing release {tag} has a different tag or channel")
    return info


def assets(info):
    return {item["name"] for item in info["assets"]}


def verify_channel_files(server, tag, source, files, temp):
    temp.mkdir()
    for name in files:
        server.download(tag, name, temp)
        if digest(temp/name) != digest(source/name):
            raise ValueError(f"rolling {name} differs from its immutable release")


def publish(server, candidate, version, channel, sha):
    tag = f"v{version}"
    has_proofs = verify(candidate, version, channel, server.repo)
    files = names(version, channel, include_proofs=has_proofs)
    info = release_info(server, tag, channel)
    def check_tag(required):
        existing = server.tag_commit(tag)
        if existing != sha and (existing is not None or required):
            raise ValueError(f"tag {tag} does not identify the qualified commit")

    check_tag(channel == "stable" or (info and not info["isDraft"]))
    if not info:
        server.draft(tag, sha, channel)
        info = release_info(server, tag, channel)
    if (info["isDraft"] and info["targetCommitish"] != sha
            and channel == "stable" and info["targetCommitish"] in ("", "main")
            and not assets(info)):
        server.retarget(tag, sha)
        info = release_info(server, tag, channel)
    if info["isDraft"] and info["targetCommitish"] != sha:
        raise ValueError(f"existing draft {tag} targets a different revision")
    with tempfile.TemporaryDirectory() as temp:
        temp = Path(temp)
        immutable = temp/"immutable"
        immutable.mkdir()
        present = assets(info)
        if info["isDraft"]:
            if present - files:
                raise ValueError(f"unrecognized assets in draft {tag}")
            # Drafts are private. A retry can start from a fresh notarized pair even
            # when the signed bytes changed; an incomplete pair is never published.
            for name in sorted(files):
                server.upload(tag, candidate/name, replace=name in present)
            for name in files:
                server.download(tag, name, immutable)
            verify(immutable, version, channel, server.repo)
            check_tag(channel == "stable")
            server.make_public(tag, channel)
        else:
            # Existing public bytes are authoritative, including their own manifest.
            # Repair a historical partial upload only when the union is self-consistent.
            if present & set(AUDIT_PROOFS):
                files = names(version, channel, include_proofs=True)
            elif names(version, channel) <= present:
                files = names(version, channel, include_proofs=False)
            for name in files:
                if name in present:
                    server.download(tag, name, immutable)
                else:
                    shutil.copyfile(candidate/name, immutable/name)
            verify(immutable, version, channel, server.repo)
            for name in sorted(files - present):
                server.upload(tag, immutable/name)  # Never clobber a public version.
        check_tag(True)
        if channel == "stable":
            return

        pointer = release_info(server, "beta", channel)
        if not pointer:
            server.draft("beta", sha, channel, rolling=True)
            pointer = release_info(server, "beta", channel)
        current = temp/"current"
        current.mkdir()
        prior = assets(pointer)
        # gh --clobber first removes its old asset. Persist the version before
        # replacing either file, so an older rerun cannot regress a torn pointer.
        guards = []
        for line in pointer["body"].splitlines():
            if line.startswith(WATERMARK):
                guards.append(version_key(line[len(WATERMARK):], "beta"))
        if "beta.json" in prior:
            server.download("beta", "beta.json", current)
            guards.append(version_key(json.loads((current/"beta.json").read_bytes())["version"], "beta"))
        if guards and max(guards) > version_key(version, "beta"):
            return
        marker = WATERMARK + version
        if marker not in pointer["body"].splitlines():
            rest = [line for line in pointer["body"].splitlines() if not line.startswith(WATERMARK)]
            server.notes("beta", "\n".join([*rest, marker]))
        for name in ("install.sh", "install.ps1", "beta.json"):
            if name in prior:
                if not (current/name).exists():
                    server.download("beta", name, current)
                if digest(current/name) == digest(immutable/name):
                    continue
            server.upload("beta", immutable/name, replace=name in prior)
        verify_channel_files(server, "beta", immutable, ("install.sh", "install.ps1", "beta.json"), temp/"rolling")
        if pointer["isDraft"]:
            server.make_public("beta", channel)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--repo", required=True)
    parser.add_argument("--channel", choices=["stable", "beta"], required=True)
    parser.add_argument("--sha", required=True)
    args = parser.parse_args()
    try:
        version = json.loads((args.directory/feed(args.channel)).read_bytes())["version"]
        publish(Github(args.repo), args.directory, version, args.channel, args.sha)
    except (ValueError, KeyError, OSError, RuntimeError) as exc:
        sys.exit(f"Cadio release: {exc}")

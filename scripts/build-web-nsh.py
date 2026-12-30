#!/usr/bin/env python3
"""Build and stage the full Cadio NSH WebAssembly bundle (`cadio-app` on `nsh-platform-web`)."""

from __future__ import annotations

import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib


ROOT = Path(__file__).resolve().parent.parent
CLOUDFLARE_STATIC_LIMIT_BYTES = 25 * 1024 * 1024
VALID_PROFILES = ("dev", "release", "wasm-release")
REQUIRED_BUNDLE_ASSETS = (
    "cadio_app.wasm",
    "nsh.js",
    "nsh-bindgen.js",
    "web-manifest.json",
)
CHECKSUMS_FILENAME = "SHA256SUMS.txt"
PUBLISH_UPLOAD_ORDER = (
    "cadio_app.wasm",
    "nsh-bindgen.js",
    "nsh.js",
    "web-manifest.json",
    CHECKSUMS_FILENAME,
)
REQUIRED_WASM_EXPORTS = (
    ("memory", "memory"),
    ("nsh_app_init", "function"),
    ("nsh_start_rust", "function"),
    ("nsh_alloc", "function"),
    ("nsh_dealloc", "function"),
)
ROLLING_RELEASE_TAG = "web-app"
ROLLING_RELEASE_TITLE = "Cadio Web Workbench (rolling)"
IMMUTABLE_RELEASE_TITLE_PREFIX = "Cadio Web Workbench"
IMMUTABLE_BUNDLE_TAG_RE = re.compile(r"^[A-Za-z0-9._-]+-[0-9a-f]{7,40}-[0-9a-f]{8,16}$")
WASM_MAGIC_HEADER = b"\x00asm\x01\x00\x00\x00"


def find_tool(env_var: str, binary_name: str) -> Path | None:
    env_bin = os.environ.get(env_var)
    if env_bin:
        candidate = Path(env_bin)
        if candidate.is_file():
            return candidate
    found = shutil.which(binary_name)
    if found:
        return Path(found)
    return None


def find_wasm_bindgen() -> Path | None:
    return find_tool("WASM_BINDGEN", "wasm-bindgen")


def find_wasm_opt() -> Path | None:
    return find_tool("WASM_OPT", "wasm-opt")


def find_brotli() -> Path | None:
    return find_tool("BROTLI", "brotli")


def cargo_profile_dir(profile: str) -> str:
    if profile == "dev":
        return "debug"
    if profile in ("release", "wasm-release"):
        return profile
    raise ValueError(f"unsupported build profile: {profile!r}")


def cargo_build_cmd(profile: str) -> list[str]:
    if profile not in VALID_PROFILES:
        raise ValueError(f"unsupported build profile: {profile!r}")
    cmd = [
        "cargo",
        "rustc",
        "--offline",
        "--locked",
        "--message-format=json-render-diagnostics",
        "--target",
        "wasm32-unknown-unknown",
        "--lib",
        "-p",
        "cadio-app",
        "--no-default-features",
        "--features",
        "nsh-web",
        "--crate-type",
        "cdylib",
    ]
    if profile == "release":
        cmd.append("--release")
    elif profile == "wasm-release":
        cmd.extend(["--profile", "wasm-release"])
    return cmd


def wasm_opt_cmd(wasm_opt: Path, src: Path, dst: Path) -> list[str]:
    return [
        str(wasm_opt),
        "-Oz",
        "--enable-bulk-memory",
        "--enable-nontrapping-float-to-int",
        "--enable-sign-ext",
        "--enable-mutable-globals",
        "--enable-multivalue",
        "--enable-reference-types",
        "-o",
        str(dst),
        str(src),
    ]


def resolve_wasm_bindgen_version(lock_path: Path | None = None) -> str:
    """Resolve the exact pinned `wasm-bindgen` crate version from `Cargo.lock`."""
    path = lock_path if lock_path is not None else (ROOT / "Cargo.lock")
    data = tomllib.loads(path.read_text(encoding="utf-8"))
    versions = sorted(
        {
            str(pkg["version"]).strip()
            for pkg in data.get("package", [])
            if pkg.get("name") == "wasm-bindgen" and pkg.get("version")
        }
    )
    if not versions:
        raise RuntimeError(f"no `wasm-bindgen` package found in {path}")
    if len(versions) > 1:
        raise RuntimeError(
            f"multiple `wasm-bindgen` versions found in {path}: {', '.join(versions)}"
        )
    version = versions[0]
    if not re.fullmatch(r"\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?", version):
        raise RuntimeError(f"invalid `wasm-bindgen` version in {path}: {version!r}")
    return version


def find_nsh_platform_web_js() -> Path | None:
    cmd = [
        "cargo",
        "metadata",
        "--offline",
        "--locked",
        "--format-version",
        "1",
        "--filter-platform",
        "wasm32-unknown-unknown",
        "--features",
        "cadio-app/nsh-web",
    ]
    proc = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True, check=False)
    if proc.returncode != 0:
        return None
    meta = json.loads(proc.stdout)
    for pkg in meta.get("packages", []):
        if pkg.get("name") == "nsh-platform-web":
            manifest = Path(pkg["manifest_path"])
            nsh_js = manifest.parent / "web" / "nsh.js"
            if nsh_js.is_file():
                return nsh_js
    return None


def adapt_wasm_bindgen_glue(raw_js: str) -> str:
    """Adapt `wasm-bindgen --target web` ES module output into NSH's `nsh-bindgen.js` contract.

    `nsh-platform-web`'s `nsh.js` imports `{ __nsh_imports, __nsh_finalize }` from its `glue`
    module so it can merge wasm-bindgen's `__wbindgen_placeholder__` imports alongside NSH's
    native `nsh` host imports before instantiating the single WebAssembly module.
    """
    has_get_imports = "__wbg_get_imports" in raw_js
    has_finalize = "__wbg_finalize_init" in raw_js
    if not (has_get_imports and has_finalize):
        raise RuntimeError(
            "unexpected wasm-bindgen output: missing __wbg_get_imports / __wbg_finalize_init"
        )
    # Strip any existing NSH export trailer if re-adapting.
    cleaned = re.sub(
        r"\n// --- NSH bindgen adapter ---[\s\S]*$",
        "",
        raw_js,
    )
    # `wasm-bindgen --target web` emits bare ES module imports (`import * as import1 from "nsh"`)
    # and `"nsh": import1,` entries for `nsh-platform-web`'s `extern "C"` host imports. The
    # browser cannot resolve bare specifier `"nsh"`, and `nsh.js` already injects its own `"nsh"`
    # import object before merging `__nsh_imports()`. Strip them cleanly.
    cleaned = re.sub(
        r'^import \* as import\d+ from "nsh";?\r?\n',
        "",
        cleaned,
        flags=re.MULTILINE,
    )
    cleaned = re.sub(
        r'^\s*"nsh": import\d+,\r?\n',
        "",
        cleaned,
        flags=re.MULTILINE,
    )
    adapter = (
        "\n// --- NSH bindgen adapter ---\n"
        "export function __nsh_imports() {\n"
        "  return __wbg_get_imports();\n"
        "}\n"
        "export function __nsh_finalize(instance, module) {\n"
        "  return __wbg_finalize_init(instance, module);\n"
        "}\n"
    )
    return cleaned + adapter


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def write_sha256sums(out_dir: Path) -> Path:
    """Write deterministic GNU `SHA256SUMS.txt` covering the four staged web bundle assets."""
    lines: list[str] = []
    for name in sorted(REQUIRED_BUNDLE_ASSETS):
        candidate = out_dir / name
        if candidate.is_symlink() or not candidate.is_file():
            raise ValueError(f"missing required web bundle asset for checksums: {name}")
        lines.append(f"{sha256_file(candidate)}  {name}")
    checksums_path = out_dir / CHECKSUMS_FILENAME
    checksums_path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return checksums_path


def verify_sha256sums(out_dir: Path) -> dict[str, str]:
    """Verify `SHA256SUMS.txt` covers exactly the four staged assets with matching SHA-256 digests."""
    checksums_path = out_dir / CHECKSUMS_FILENAME
    if checksums_path.is_symlink() or not checksums_path.is_file():
        raise ValueError(f"missing {CHECKSUMS_FILENAME} in {out_dir}")
    entries: dict[str, str] = {}
    for raw_line in checksums_path.read_text(encoding="utf-8").splitlines():
        if not raw_line.strip():
            continue
        match = re.fullmatch(r"([0-9a-f]{64})  (\S+)", raw_line)
        if not match:
            raise ValueError(f"malformed checksum line in {CHECKSUMS_FILENAME}: {raw_line!r}")
        digest, name = match.group(1), match.group(2)
        if name in entries:
            raise ValueError(f"duplicate checksum entry in {CHECKSUMS_FILENAME}: {name}")
        entries[name] = digest
    expected_names = set(REQUIRED_BUNDLE_ASSETS)
    if set(entries) != expected_names:
        raise ValueError(
            f"{CHECKSUMS_FILENAME} asset set {sorted(entries)} != expected {sorted(expected_names)}"
        )
    for name, expected_digest in entries.items():
        actual = sha256_file(out_dir / name)
        if actual != expected_digest:
            raise ValueError(
                f"{CHECKSUMS_FILENAME} digest mismatch for {name}: {actual} != {expected_digest}"
            )
    return entries


def check_wasm_module_with_node(wasm_path: Path, *, node_bin: Path | None = None) -> list[str]:
    """Validate `cadio_app.wasm` compiles as a `WebAssembly.Module` with required NSH exports."""
    node = node_bin if node_bin is not None else find_tool("NODE", "node")
    if node is None:
        raise RuntimeError("node CLI not found; required for WebAssembly.Module verification")
    script = (
        "const fs = require('fs');\n"
        "const required = JSON.parse(process.argv[2]);\n"
        "const bytes = fs.readFileSync(process.argv[1]);\n"
        "const mod = new WebAssembly.Module(bytes);\n"
        "const exportsList = WebAssembly.Module.exports(mod);\n"
        "const byName = new Map(exportsList.map(e => [e.name, e.kind]));\n"
        "const missing = [];\n"
        "for (const [name, kind] of required) {\n"
        "  if (byName.get(name) !== kind) {\n"
        "    missing.push(`${name}:${kind} (got ${byName.get(name) ?? 'missing'})`);\n"
        "  }\n"
        "}\n"
        "if (missing.length > 0) {\n"
        "  console.error('missing required WebAssembly exports: ' + missing.join(', '));\n"
        "  process.exit(1);\n"
        "}\n"
        "process.stdout.write(JSON.stringify(exportsList.map(e => e.name).sort()));\n"
    )
    proc = subprocess.run(
        [str(node), "-e", script, str(wasm_path), json.dumps(list(REQUIRED_WASM_EXPORTS))],
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        detail = (proc.stderr or proc.stdout).strip() or f"exit {proc.returncode}"
        raise ValueError(f"WebAssembly.Module validation failed for {wasm_path.name}: {detail}")
    return json.loads(proc.stdout)


def compute_immutable_bundle_tag(
    out_dir: Path,
    *,
    target_sha: str,
    tag: str = ROLLING_RELEASE_TAG,
) -> str:
    """Compute a content-addressed immutable release tag `<tag>-<sha12>-<hash8>` for a bundle."""
    hasher = hashlib.sha256()
    hasher.update(target_sha.encode("ascii"))
    for name in ("cadio_app.wasm", "nsh-bindgen.js", "nsh.js"):
        hasher.update(b"\x00")
        hasher.update(name.encode("ascii"))
        hasher.update(b"\x00")
        hasher.update(sha256_file(out_dir / name).encode("ascii"))
    return f"{tag}-{target_sha[:12]}-{hasher.hexdigest()[:8]}"


def prepare_versioned_bundle(
    src_dir: Path,
    dst_dir: Path,
    *,
    bundle_tag: str,
    target_sha: str,
) -> Path:
    """Stage a copy of a verified bundle with immutable `bundle_tag` and `commit_sha` in `web-manifest.json`."""
    dst_dir.mkdir(parents=True, exist_ok=True)
    for name in ("cadio_app.wasm", "nsh.js", "nsh-bindgen.js"):
        shutil.copy2(src_dir / name, dst_dir / name)
    manifest = json.loads((src_dir / "web-manifest.json").read_text(encoding="utf-8"))
    manifest["bundle_tag"] = bundle_tag
    manifest["commit_sha"] = target_sha
    (dst_dir / "web-manifest.json").write_text(
        json.dumps(manifest, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    write_sha256sums(dst_dir)
    return dst_dir


def verify_bundle(
    out_dir: Path,
    *,
    require_wasm_opt: bool = False,
    check_node: bool = True,
    check_checksums: bool = False,
    node_bin: Path | None = None,
) -> dict[str, object]:
    """Verify staged WebAssembly bundle integrity, Cloudflare 25 MiB limit, JS glue, and exports."""
    for name in REQUIRED_BUNDLE_ASSETS:
        candidate = out_dir / name
        if candidate.is_symlink() or not candidate.is_file():
            raise ValueError(f"missing required web bundle asset: {name}")
        if candidate.stat().st_size == 0:
            raise ValueError(f"web bundle asset is empty: {name}")

    manifest_path = out_dir / "web-manifest.json"
    try:
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        raise ValueError(f"invalid web-manifest.json: {exc}") from exc
    if not isinstance(manifest, dict):
        raise ValueError("web-manifest.json must be a JSON object")
    if manifest.get("schema_version") != 1:
        raise ValueError(f"unsupported web-manifest.json schema_version: {manifest.get('schema_version')!r}")
    bundle_tag = manifest.get("bundle_tag")
    if bundle_tag is not None:
        if not isinstance(bundle_tag, str) or not IMMUTABLE_BUNDLE_TAG_RE.fullmatch(bundle_tag):
            raise ValueError(f"invalid web-manifest.json bundle_tag: {bundle_tag!r}")
    commit_sha = manifest.get("commit_sha")
    if commit_sha is not None:
        if not isinstance(commit_sha, str) or not re.fullmatch(r"[0-9a-f]{40}", commit_sha):
            raise ValueError(f"invalid web-manifest.json commit_sha: {commit_sha!r}")
    if manifest.get("wasm_bindgen") is not True:
        raise ValueError("web-manifest.json must record wasm_bindgen=true")
    if require_wasm_opt and manifest.get("wasm_opt") is not True:
        raise ValueError("web-manifest.json must record wasm_opt=true when --require-wasm-opt is set")

    wasm_path = out_dir / "cadio_app.wasm"
    wasm_bytes = wasm_path.read_bytes()
    if not wasm_bytes.startswith(WASM_MAGIC_HEADER):
        raise ValueError("cadio_app.wasm does not start with a valid WebAssembly v1 header")
    raw_bytes = len(wasm_bytes)
    if raw_bytes > CLOUDFLARE_STATIC_LIMIT_BYTES:
        raise ValueError(
            f"cadio_app.wasm ({raw_bytes:,d} B / {format_mib(raw_bytes)}) exceeds "
            f"Cloudflare 25 MiB limit ({CLOUDFLARE_STATIC_LIMIT_BYTES:,d} B)"
        )
    wasm_sha = sha256_bytes(wasm_bytes)
    wasm_meta = manifest.get("wasm")
    if not isinstance(wasm_meta, dict):
        raise ValueError("web-manifest.json missing `wasm` metadata object")
    if wasm_meta.get("file") != "cadio_app.wasm":
        raise ValueError(f"unexpected wasm.file in web-manifest.json: {wasm_meta.get('file')!r}")
    if wasm_meta.get("raw_bytes") != raw_bytes:
        raise ValueError(
            f"web-manifest.json wasm.raw_bytes ({wasm_meta.get('raw_bytes')!r}) != disk ({raw_bytes})"
        )
    if wasm_meta.get("sha256") != wasm_sha:
        raise ValueError("web-manifest.json wasm.sha256 does not match cadio_app.wasm on disk")
    if not isinstance(wasm_meta.get("gzip_bytes"), int) or wasm_meta["gzip_bytes"] <= 0:
        raise ValueError("web-manifest.json wasm.gzip_bytes must be a positive integer")
    if wasm_meta.get("fits_cloudflare_static_limit") is not True:
        raise ValueError("web-manifest.json must record fits_cloudflare_static_limit=true")

    assets_meta = manifest.get("assets")
    if not isinstance(assets_meta, dict):
        raise ValueError("web-manifest.json missing `assets` object")
    for js_name in ("nsh.js", "nsh-bindgen.js"):
        entry = assets_meta.get(js_name)
        if not isinstance(entry, dict):
            raise ValueError(f"web-manifest.json missing assets[{js_name!r}]")
        js_bytes = (out_dir / js_name).read_bytes()
        if entry.get("raw_bytes") != len(js_bytes):
            raise ValueError(f"web-manifest.json raw_bytes mismatch for {js_name}")
        if entry.get("sha256") != sha256_bytes(js_bytes):
            raise ValueError(f"web-manifest.json sha256 mismatch for {js_name}")
        if not isinstance(entry.get("gzip_bytes"), int) or entry["gzip_bytes"] <= 0:
            raise ValueError(f"web-manifest.json gzip_bytes must be a positive integer for {js_name}")

    nsh_text = (out_dir / "nsh.js").read_text(encoding="utf-8")
    if not re.search(
        r"\bexport\s+(?:async\s+)?function\s+createPlayer\b|\bexport\s*\{[^}]*\bcreatePlayer\b[^}]*\}",
        nsh_text,
    ):
        raise ValueError("nsh.js does not export `createPlayer`")

    glue_text = (out_dir / "nsh-bindgen.js").read_text(encoding="utf-8")
    if re.search(
        r"""(?:^|\s)from\s+["']nsh["']|\bimport\s*\(\s*["']nsh["']\s*\)|^\s*import\s+["']nsh["']""",
        glue_text,
        flags=re.MULTILINE,
    ):
        raise ValueError('nsh-bindgen.js still contains a bare "nsh" ES module import')
    if re.search(r"""^\s*["']nsh["']\s*:""", glue_text, flags=re.MULTILINE):
        raise ValueError('nsh-bindgen.js still contains a `"nsh":` import-map entry')
    if "export function __nsh_imports()" not in glue_text or "export function __nsh_finalize(" not in glue_text:
        raise ValueError("nsh-bindgen.js is missing required __nsh_imports / __nsh_finalize exports")

    if check_node:
        check_wasm_module_with_node(wasm_path, node_bin=node_bin)
    if check_checksums:
        verify_sha256sums(out_dir)

    return manifest


def render_release_notes(
    out_dir: Path,
    *,
    repo: str,
    target_sha: str,
    run_url: str = "",
    title: str = ROLLING_RELEASE_TITLE,
    bundle_tag: str = "",
) -> str:
    """Render concise Markdown release notes with commit SHA, size summary, and SHA-256 check."""
    manifest = json.loads((out_dir / "web-manifest.json").read_text(encoding="utf-8"))
    wasm = manifest["wasm"]
    assets = manifest["assets"]
    short_sha = target_sha[:7]
    effective_bundle_tag = bundle_tag or str(manifest.get("bundle_tag") or "")
    raw_b = int(wasm["raw_bytes"])
    gz_b = int(wasm["gzip_bytes"])
    br_b = wasm.get("brotli_bytes")
    br_q = wasm.get("brotli_quality")
    br_cell = f"`{br_b:,d} B` ({format_mib(br_b)}, `-q {br_q}`)" if isinstance(br_b, int) else "—"
    cf_cell = "PASS (`<= 25 MiB`)" if wasm.get("fits_cloudflare_static_limit") else "EXCEEDS `25 MiB`"
    nsh_raw = int(assets["nsh.js"]["raw_bytes"])
    nsh_gz = int(assets["nsh.js"]["gzip_bytes"])
    glue_raw = int(assets["nsh-bindgen.js"]["raw_bytes"])
    glue_gz = int(assets["nsh-bindgen.js"]["gzip_bytes"])

    lines = [
        f"## {title}",
        "",
        "Pre-release WebAssembly workbench assets streamed by `website/worker/index.js` for "
        "[https://usecad.io/app/](https://usecad.io/app/).",
        "",
        f"- **Commit**: [`{short_sha}`](https://github.com/{repo}/commit/{target_sha}) (`{target_sha}`)",
    ]
    if effective_bundle_tag:
        lines.append(
            f"- **Immutable bundle**: [`{effective_bundle_tag}`](https://github.com/{repo}/releases/tag/{effective_bundle_tag})"
        )
    lines.extend(
        [
            f"- **Profile**: `{manifest.get('profile', 'wasm-release')}` "
            f"(`wasm-bindgen`: `{'yes' if manifest.get('wasm_bindgen') else 'no'}`, "
            f"`wasm-opt -Oz`: `{'yes' if manifest.get('wasm_opt') else 'no'}`)",
            f"- **Cloudflare 25 MiB cap**: {cf_cell}",
        ]
    )
    if run_url:
        lines.append(f"- **Workflow run**: {run_url}")
    lines.extend(
        [
            "",
            "| Asset | Raw | `gzip -9` | `brotli` | SHA-256 |",
            "| --- | ---: | ---: | ---: | --- |",
            f"| `cadio_app.wasm` | `{raw_b:,d} B` ({format_mib(raw_b)}) | `{gz_b:,d} B` ({format_mib(gz_b)}) | {br_cell} | `{wasm['sha256']}` |",
            f"| `nsh.js` | `{nsh_raw:,d} B` ({format_mib(nsh_raw)}) | `{nsh_gz:,d} B` ({format_mib(nsh_gz)}) | — | `{assets['nsh.js']['sha256']}` |",
            f"| `nsh-bindgen.js` | `{glue_raw:,d} B` ({format_mib(glue_raw)}) | `{glue_gz:,d} B` ({format_mib(glue_gz)}) | — | `{assets['nsh-bindgen.js']['sha256']}` |",
            "",
            "Verify downloaded assets:",
            "```bash",
            "sha256sum -c SHA256SUMS.txt",
            "```",
            "",
        ]
    )
    return "\n".join(lines)


class GithubReleaseClient:
    """Thin `gh` CLI wrapper for draft-staged atomic rolling `web-app` release publication."""

    def __init__(self, repo: str) -> None:
        self.repo = repo

    def _run(
        self,
        *args: str,
        check: bool = True,
        stdin_text: str | None = None,
    ) -> subprocess.CompletedProcess[str]:
        proc = subprocess.run(
            ["gh", *args],
            input=stdin_text,
            text=True,
            capture_output=True,
            check=False,
        )
        if check and proc.returncode != 0:
            detail = (proc.stderr or proc.stdout).strip() or f"gh {' '.join(args[:2])} failed"
            raise RuntimeError(detail)
        return proc

    def get_release_by_tag(self, tag: str) -> dict[str, object] | None:
        proc = self._run("api", f"repos/{self.repo}/releases/tags/{tag}", check=False)
        if proc.returncode != 0:
            err = proc.stderr.strip().lower()
            if "http 404" in err or "not found" in err:
                return None
            raise RuntimeError(proc.stderr.strip() or f"gh api releases/tags/{tag} failed")
        return json.loads(proc.stdout)

    def get_release_by_id(self, release_id: int) -> dict[str, object]:
        proc = self._run("api", f"repos/{self.repo}/releases/{release_id}")
        return json.loads(proc.stdout)

    def tag_commit(self, tag: str) -> str | None:
        ref = self._run("api", f"repos/{self.repo}/git/ref/tags/{tag}", check=False)
        if ref.returncode != 0:
            err = ref.stderr.strip().lower()
            if "http 404" in err or "not found" in err:
                return None
            raise RuntimeError(ref.stderr.strip() or f"gh api git/ref/tags/{tag} failed")
        return self._run("api", f"repos/{self.repo}/commits/{tag}", "--jq", ".sha").stdout.strip()

    def compare_status(self, base_sha: str, head_sha: str) -> str | None:
        proc = self._run(
            "api",
            f"repos/{self.repo}/compare/{base_sha}...{head_sha}",
            "--jq",
            ".status",
            check=False,
        )
        if proc.returncode != 0:
            err = proc.stderr.strip().lower()
            if "http 404" in err or "not found" in err:
                return None
            raise RuntimeError(proc.stderr.strip() or "gh api compare failed")
        return proc.stdout.strip()

    def sync_tag(self, tag: str, target_sha: str, *, exists: bool) -> None:
        if exists:
            self._run(
                "api",
                "-X",
                "PATCH",
                f"repos/{self.repo}/git/refs/tags/{tag}",
                "-f",
                f"sha={target_sha}",
                "-F",
                "force=true",
            )
        else:
            self._run(
                "api",
                "-X",
                "POST",
                f"repos/{self.repo}/git/refs",
                "-f",
                f"ref=refs/tags/{tag}",
                "-f",
                f"sha={target_sha}",
            )

    def create_draft_release(
        self,
        *,
        tag_name: str,
        target_commitish: str,
        name: str,
        body: str,
    ) -> dict[str, object]:
        payload = json.dumps(
            {
                "tag_name": tag_name,
                "target_commitish": target_commitish,
                "name": name,
                "body": body,
                "draft": True,
                "prerelease": True,
                "make_latest": "false",
            }
        )
        proc = self._run(
            "api",
            "-X",
            "POST",
            f"repos/{self.repo}/releases",
            "--input",
            "-",
            stdin_text=payload,
        )
        return json.loads(proc.stdout)

    def upload_assets(self, tag: str, paths: list[Path]) -> None:
        self._run(
            "release",
            "upload",
            tag,
            *(str(p) for p in paths),
            "--repo",
            self.repo,
            "--clobber",
        )

    def update_release(
        self,
        release_id: int,
        *,
        tag_name: str,
        draft: bool,
        prerelease: bool = True,
        target_commitish: str | None = None,
        name: str | None = None,
        body: str | None = None,
    ) -> dict[str, object]:
        fields: dict[str, object] = {
            "tag_name": tag_name,
            "draft": draft,
            "prerelease": prerelease,
            "make_latest": "false",
        }
        if target_commitish is not None:
            fields["target_commitish"] = target_commitish
        if name is not None:
            fields["name"] = name
        if body is not None:
            fields["body"] = body
        proc = self._run(
            "api",
            "-X",
            "PATCH",
            f"repos/{self.repo}/releases/{release_id}",
            "--input",
            "-",
            stdin_text=json.dumps(fields),
        )
        return json.loads(proc.stdout)

    def delete_release(self, release_id: int) -> None:
        self._run("api", "-X", "DELETE", f"repos/{self.repo}/releases/{release_id}")


def _verify_remote_release_assets(
    release: dict[str, object],
    expected_sizes: dict[str, int],
    expected_digests: dict[str, str],
    *,
    label: str,
) -> None:
    raw_assets = release.get("assets", [])
    if not isinstance(raw_assets, list):
        raise RuntimeError(f"{label} release assets field is not a list")
    by_name = {
        str(item["name"]): item
        for item in raw_assets
        if isinstance(item, dict) and "name" in item
    }
    missing = set(expected_sizes) - set(by_name)
    if missing:
        raise RuntimeError(f"{label} release missing expected assets: {sorted(missing)}")
    for name, expected_size in expected_sizes.items():
        asset = by_name[name]
        state = asset.get("state")
        if state is not None and state != "uploaded":
            raise RuntimeError(f"{label} release asset {name!r} has state {state!r}, expected 'uploaded'")
        actual_size = asset.get("size")
        if actual_size != expected_size:
            raise RuntimeError(
                f"{label} release asset {name!r} size mismatch: {actual_size!r} != {expected_size}"
            )
        actual_digest = asset.get("digest")
        if isinstance(actual_digest, str) and actual_digest:
            expected_digest = f"sha256:{expected_digests[name]}"
            if actual_digest != expected_digest:
                raise RuntimeError(
                    f"{label} release asset {name!r} digest mismatch: {actual_digest!r} != {expected_digest!r}"
                )


def _stage_and_verify_draft(
    gh: GithubReleaseClient,
    *,
    stage_tag: str,
    target_sha: str,
    title: str,
    notes_text: str,
    upload_paths: list[Path],
    expected_sizes: dict[str, int],
    expected_digests: dict[str, str],
) -> int:
    staged_draft = gh.create_draft_release(
        tag_name=stage_tag,
        target_commitish=target_sha,
        name=title,
        body=notes_text,
    )
    stage_id = int(staged_draft["id"])  # type: ignore[arg-type]
    try:
        gh.upload_assets(stage_tag, upload_paths)
        verified_draft = gh.get_release_by_id(stage_id)
        if verified_draft.get("draft") is not True:
            raise RuntimeError(f"staged release {stage_id} unexpectedly became public before cutover")
        if verified_draft.get("prerelease") is not True:
            raise RuntimeError(f"staged release {stage_id} must be marked prerelease")
        _verify_remote_release_assets(
            verified_draft,
            expected_sizes,
            expected_digests,
            label=f"staged draft {stage_id}",
        )
        return stage_id
    except Exception:
        try:
            gh.delete_release(stage_id)
        except Exception as cleanup_exc:
            print(
                f"[web-publish] warning: failed to delete incomplete draft {stage_id}: {cleanup_exc}",
                file=sys.stderr,
            )
        raise


def _publish_immutable_bundle_release(
    gh: GithubReleaseClient,
    *,
    immutable_tag: str,
    target_sha: str,
    notes_text: str,
    upload_paths: list[Path],
    expected_sizes: dict[str, int],
    expected_digests: dict[str, str],
    retry_delay_seconds: float,
) -> None:
    """Publish an immutable versioned release (`web-app-<sha12>-<hash8>`) if not already present."""
    title = f"{IMMUTABLE_RELEASE_TITLE_PREFIX} ({immutable_tag})"
    existing = gh.get_release_by_tag(immutable_tag)
    existing_tag_sha = gh.tag_commit(immutable_tag)
    if existing is not None:
        if existing.get("tag_name") != immutable_tag:
            raise RuntimeError(
                f"existing immutable release tag mismatch: {existing.get('tag_name')!r} != {immutable_tag!r}"
            )
        if existing.get("draft") is not False or existing.get("prerelease") is not True:
            raise RuntimeError(f"existing immutable release {immutable_tag!r} has unexpected flags")
        if existing_tag_sha != target_sha:
            raise RuntimeError(
                f"immutable tag {immutable_tag!r} points to {existing_tag_sha!r}, expected {target_sha!r}"
            )
        _verify_remote_release_assets(
            existing,
            expected_sizes,
            expected_digests,
            label=f"existing immutable {immutable_tag!r}",
        )
        return

    if existing_tag_sha is not None and existing_tag_sha != target_sha:
        raise RuntimeError(
            f"immutable tag {immutable_tag!r} already exists at {existing_tag_sha!r} != {target_sha!r}"
        )

    stage_tag = f"{immutable_tag}-stage-{secrets.token_hex(4)}"
    stage_id = _stage_and_verify_draft(
        gh,
        stage_tag=stage_tag,
        target_sha=target_sha,
        title=title,
        notes_text=notes_text,
        upload_paths=upload_paths,
        expected_sizes=expected_sizes,
        expected_digests=expected_digests,
    )
    published = False
    try:
        last_err: Exception | None = None
        for attempt in range(4):
            try:
                gh.update_release(
                    stage_id,
                    tag_name=immutable_tag,
                    target_commitish=target_sha,
                    name=title,
                    body=notes_text,
                    draft=False,
                    prerelease=True,
                )
                published = True
                last_err = None
                break
            except Exception as exc:
                last_err = exc
                if attempt < 3 and retry_delay_seconds > 0:
                    time.sleep(retry_delay_seconds * (attempt + 1))
        if last_err is not None:
            raise last_err

        live = gh.get_release_by_tag(immutable_tag)
        if live is None or int(live["id"]) != stage_id:  # type: ignore[arg-type]
            raise RuntimeError(f"immutable release {immutable_tag!r} not live after publish")
        if live.get("draft") is not False or live.get("prerelease") is not True:
            raise RuntimeError(f"immutable release {immutable_tag!r} has invalid publish flags")
        _verify_remote_release_assets(
            live,
            expected_sizes,
            expected_digests,
            label=f"immutable {immutable_tag!r}",
        )
        if gh.tag_commit(immutable_tag) != target_sha:
            raise RuntimeError(f"immutable tag {immutable_tag!r} does not resolve to {target_sha!r}")
    except Exception:
        if not published:
            try:
                gh.delete_release(stage_id)
            except Exception as cleanup_exc:
                print(
                    f"[web-publish] warning: failed to delete unused immutable draft {stage_id}: {cleanup_exc}",
                    file=sys.stderr,
                )
        raise


def publish_web_release(
    out_dir: Path,
    *,
    repo: str,
    target_sha: str,
    tag: str = ROLLING_RELEASE_TAG,
    run_url: str = "",
    require_wasm_opt: bool = True,
    check_node: bool = True,
    node_bin: Path | None = None,
    client: GithubReleaseClient | None = None,
    retry_delay_seconds: float = 1.0,
) -> str:
    """Publish an immutable versioned bundle release, then atomically flip the rolling `web-app` pointer.

    Phase 1 embeds the content-addressed immutable tag (`web-app-<sha12>-<hash8>`) into
    `web-manifest.json`, stages all five assets in a private draft, verifies remote asset state,
    byte sizes, and SHA-256 digests, and publishes the immutable versioned release without ever
    retiring previous immutable releases (so returning/in-flight browsers keep resolving pinned
    `/app/v/<bundle_tag>/*` assets with zero cross-version cache mixing).

    Phase 2 updates the rolling `web-app` pointer release via a draft-staged cutover with
    automatic rollback of the previous rolling release on failure. Returns the published immutable
    `bundle_tag`.
    """
    if not re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", repo):
        raise ValueError(f"invalid GitHub repository slug: {repo!r}")
    if not re.fullmatch(r"[0-9a-f]{40}", target_sha):
        raise ValueError(f"target_sha must be a 40-char lowercase hex commit SHA, got {target_sha!r}")
    if not re.fullmatch(r"[A-Za-z0-9._-]+", tag):
        raise ValueError(f"invalid release tag: {tag!r}")

    verify_bundle(
        out_dir,
        require_wasm_opt=require_wasm_opt,
        check_node=check_node,
        check_checksums=True,
        node_bin=node_bin,
    )
    gh = client if client is not None else GithubReleaseClient(repo)

    existing_live = gh.get_release_by_tag(tag)
    if existing_live is not None and existing_live.get("tag_name") != tag:
        raise ValueError(
            f"existing release tag mismatch: {existing_live.get('tag_name')!r} != {tag!r}"
        )
    existing_tag_sha = gh.tag_commit(tag)
    if existing_tag_sha is not None and existing_tag_sha != target_sha:
        status = gh.compare_status(target_sha, existing_tag_sha)
        if status == "ahead":
            raise RuntimeError(
                f"refusing to regress rolling release {tag!r} from newer commit "
                f"{existing_tag_sha[:7]} to older ancestor {target_sha[:7]}"
            )

    immutable_tag = compute_immutable_bundle_tag(out_dir, target_sha=target_sha, tag=tag)
    with tempfile.TemporaryDirectory() as tmp:
        versioned_dir = prepare_versioned_bundle(
            out_dir,
            Path(tmp) / "bundle",
            bundle_tag=immutable_tag,
            target_sha=target_sha,
        )
        verify_bundle(
            versioned_dir,
            require_wasm_opt=require_wasm_opt,
            check_node=False,  # Already validated identical cadio_app.wasm bytes above.
            check_checksums=True,
            node_bin=node_bin,
        )
        upload_paths = [versioned_dir / name for name in PUBLISH_UPLOAD_ORDER]
        expected_sizes = {p.name: p.stat().st_size for p in upload_paths}
        expected_digests = {p.name: sha256_file(p) for p in upload_paths}

        # Phase 1: Publish immutable versioned release (`web-app-<sha12>-<hash8>`) before touching `web-app`.
        immutable_notes = render_release_notes(
            versioned_dir,
            repo=repo,
            target_sha=target_sha,
            run_url=run_url,
            title=f"{IMMUTABLE_RELEASE_TITLE_PREFIX} ({immutable_tag})",
            bundle_tag=immutable_tag,
        )
        _publish_immutable_bundle_release(
            gh,
            immutable_tag=immutable_tag,
            target_sha=target_sha,
            notes_text=immutable_notes,
            upload_paths=upload_paths,
            expected_sizes=expected_sizes,
            expected_digests=expected_digests,
            retry_delay_seconds=retry_delay_seconds,
        )

        # Phase 2: Stage and atomically swap the rolling `web-app` pointer release.
        rolling_notes = render_release_notes(
            versioned_dir,
            repo=repo,
            target_sha=target_sha,
            run_url=run_url,
            title=ROLLING_RELEASE_TITLE,
            bundle_tag=immutable_tag,
        )
        nonce = secrets.token_hex(4)
        stage_tag = f"{tag}-stage-{target_sha[:12]}-{nonce}"
        stage_id = _stage_and_verify_draft(
            gh,
            stage_tag=stage_tag,
            target_sha=target_sha,
            title=ROLLING_RELEASE_TITLE,
            notes_text=rolling_notes,
            upload_paths=upload_paths,
            expected_sizes=expected_sizes,
            expected_digests=expected_digests,
        )

        old_id = int(existing_live["id"]) if existing_live is not None else None  # type: ignore[arg-type]
        old_target = (
            str(existing_live.get("target_commitish") or "")
            if existing_live is not None
            else ""
        )
        parked_old = False
        tag_moved = False
        stage_published = False
        try:
            if old_id is not None:
                gh.update_release(
                    old_id,
                    tag_name=f"{tag}-rollback-{nonce}",
                    draft=True,
                    prerelease=True,
                )
                parked_old = True

            if existing_tag_sha is not None and existing_tag_sha != target_sha:
                gh.sync_tag(tag, target_sha, exists=True)
                tag_moved = True

            last_err: Exception | None = None
            for attempt in range(4):
                try:
                    gh.update_release(
                        stage_id,
                        tag_name=tag,
                        target_commitish=target_sha,
                        name=ROLLING_RELEASE_TITLE,
                        body=rolling_notes,
                        draft=False,
                        prerelease=True,
                    )
                    stage_published = True
                    last_err = None
                    break
                except Exception as exc:
                    last_err = exc
                    if attempt < 3 and retry_delay_seconds > 0:
                        time.sleep(retry_delay_seconds * (attempt + 1))
            if last_err is not None:
                raise last_err

            final_release = gh.get_release_by_tag(tag)
            if final_release is None:
                raise RuntimeError(f"release {tag!r} not found after publish")
            if int(final_release["id"]) != stage_id:  # type: ignore[arg-type]
                raise RuntimeError(
                    f"published release id mismatch: {final_release.get('id')!r} != {stage_id}"
                )
            if final_release.get("tag_name") != tag:
                raise RuntimeError(
                    f"published release tag mismatch: {final_release.get('tag_name')!r} != {tag!r}"
                )
            if final_release.get("draft") is not False:
                raise RuntimeError(f"release {tag!r} remained a draft after publish")
            if final_release.get("prerelease") is not True:
                raise RuntimeError(
                    f"release {tag!r} must be a prerelease so it never hijacks releases/latest"
                )
            _verify_remote_release_assets(
                final_release,
                expected_sizes,
                expected_digests,
                label=f"published {tag!r}",
            )
            final_tag_sha = gh.tag_commit(tag)
            if final_tag_sha != target_sha:
                raise RuntimeError(
                    f"rolling tag {tag!r} points to {final_tag_sha!r}, expected {target_sha!r}"
                )
        except Exception:
            if stage_published:
                try:
                    gh.delete_release(stage_id)
                except Exception as rollback_exc:
                    print(
                        f"[web-publish] warning: rollback failed to delete bad release {stage_id}: {rollback_exc}",
                        file=sys.stderr,
                    )
            if tag_moved and existing_tag_sha is not None:
                try:
                    gh.sync_tag(tag, existing_tag_sha, exists=True)
                except Exception as rollback_exc:
                    print(
                        f"[web-publish] warning: rollback failed to restore tag {tag!r}: {rollback_exc}",
                        file=sys.stderr,
                    )
            if parked_old and old_id is not None:
                try:
                    gh.update_release(
                        old_id,
                        tag_name=tag,
                        target_commitish=old_target or (existing_tag_sha or target_sha),
                        draft=False,
                        prerelease=True,
                    )
                except Exception as rollback_exc:
                    print(
                        f"[web-publish] warning: rollback failed to restore previous release {old_id}: {rollback_exc}",
                        file=sys.stderr,
                    )
            if not stage_published:
                try:
                    gh.delete_release(stage_id)
                except Exception as cleanup_exc:
                    print(
                        f"[web-publish] warning: failed to delete unused draft {stage_id}: {cleanup_exc}",
                        file=sys.stderr,
                    )
            raise

        # Phase 3: Delete parked prior rolling release only after the new live `web-app` release is verified.
        if old_id is not None:
            try:
                gh.delete_release(old_id)
            except Exception as cleanup_exc:
                print(
                    f"[web-publish] warning: published {tag!r} cleanly but failed to delete retired draft {old_id}: {cleanup_exc}",
                    file=sys.stderr,
                )

    return immutable_tag


def measure_wasm_sizes(
    wasm_path: Path,
    *,
    brotli_bin: Path | None = None,
    brotli_quality: int = 9,
    emit_compressed: bool = False,
) -> dict[str, object]:
    """Measure raw, gzip -9, and optional brotli byte sizes for a staged `.wasm` file."""
    if not (0 <= brotli_quality <= 11):
        raise ValueError(f"brotli_quality must be in 0..=11, got {brotli_quality}")
    raw = wasm_path.read_bytes()
    gz = gzip.compress(raw, compresslevel=9, mtime=0)
    if emit_compressed:
        wasm_path.with_name(wasm_path.name + ".gz").write_bytes(gz)

    brotli_bytes: int | None = None
    if brotli_bin is not None:
        proc = subprocess.run(
            [str(brotli_bin), "-q", str(brotli_quality), "-c", str(wasm_path)],
            capture_output=True,
            check=True,
        )
        brotli_bytes = len(proc.stdout)
        if emit_compressed:
            wasm_path.with_name(wasm_path.name + ".br").write_bytes(proc.stdout)

    raw_bytes = len(raw)
    return {
        "file": wasm_path.name,
        "sha256": sha256_bytes(raw),
        "raw_bytes": raw_bytes,
        "gzip_bytes": len(gz),
        "brotli_bytes": brotli_bytes,
        "brotli_quality": brotli_quality if brotli_bytes is not None else None,
        "cloudflare_static_limit_bytes": CLOUDFLARE_STATIC_LIMIT_BYTES,
        "fits_cloudflare_static_limit": raw_bytes <= CLOUDFLARE_STATIC_LIMIT_BYTES,
    }


def write_web_manifest(
    out_dir: Path,
    *,
    profile: str,
    wasm_bindgen_used: bool,
    wasm_opt_used: bool,
    wasm_metrics: dict[str, object],
) -> Path:
    """Write `web-manifest.json` summarizing staged WebAssembly and JS bundle assets."""
    assets: dict[str, dict[str, object]] = {}
    for name in ("nsh.js", "nsh-bindgen.js"):
        candidate = out_dir / name
        if candidate.is_file():
            data = candidate.read_bytes()
            assets[name] = {
                "raw_bytes": len(data),
                "gzip_bytes": len(gzip.compress(data, compresslevel=9, mtime=0)),
                "sha256": sha256_bytes(data),
            }
    manifest = {
        "schema_version": 1,
        "profile": profile,
        "wasm_bindgen": wasm_bindgen_used,
        "wasm_opt": wasm_opt_used,
        "wasm": wasm_metrics,
        "assets": assets,
    }
    manifest_path = out_dir / "web-manifest.json"
    manifest_path.write_text(
        json.dumps(manifest, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    return manifest_path


def format_mib(num_bytes: int) -> str:
    return f"{num_bytes / (1024 * 1024):.2f} MiB"


def format_size_report(
    wasm_metrics: dict[str, object],
    *,
    profile: str,
    wasm_opt_used: bool,
) -> str:
    raw = int(wasm_metrics["raw_bytes"])  # type: ignore[arg-type]
    gz = int(wasm_metrics["gzip_bytes"])  # type: ignore[arg-type]
    br = wasm_metrics.get("brotli_bytes")
    br_q = wasm_metrics.get("brotli_quality")
    fits_cf = bool(wasm_metrics["fits_cloudflare_static_limit"])
    lines = [
        f"[web-build] size summary (profile={profile}, wasm-opt={'yes' if wasm_opt_used else 'no'}):",
        f"  raw:        {raw:>12,d} B ({format_mib(raw)})",
        f"  gzip -9:    {gz:>12,d} B ({format_mib(gz)})",
    ]
    if isinstance(br, int):
        lines.append(f"  brotli -{br_q}:  {br:>12,d} B ({format_mib(br)})")
    else:
        lines.append("  brotli:     (brotli CLI not installed)")
    cf_verdict = "PASS (<= 25 MiB)" if fits_cf else "EXCEEDS 25 MiB (serve via release/CDN proxy)"
    lines.append(f"  CF static:  {cf_verdict}")
    return "\n".join(lines)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--out",
        default="website/public/app",
        help="Output directory for staged WebAssembly bundle (default: website/public/app)",
    )
    parser.add_argument(
        "--profile",
        choices=VALID_PROFILES,
        default="wasm-release",
        help="Cargo build profile for wasm32 cdylib (default: wasm-release)",
    )
    parser.add_argument(
        "--skip-bindgen",
        action="store_true",
        help="Skip running wasm-bindgen CLI even if installed (stages raw cdylib .wasm only)",
    )
    parser.add_argument(
        "--skip-wasm-opt",
        action="store_true",
        help="Skip running Binaryen wasm-opt -Oz even if installed",
    )
    parser.add_argument(
        "--brotli-quality",
        type=int,
        default=9,
        help="Brotli compression quality (0..11, default: 9)",
    )
    parser.add_argument(
        "--emit-compressed",
        action="store_true",
        help="Also write sibling cadio_app.wasm.gz and cadio_app.wasm.br files",
    )
    parser.add_argument(
        "--print-wasm-bindgen-version",
        action="store_true",
        help="Print the exact `wasm-bindgen` version pinned in Cargo.lock and exit",
    )
    parser.add_argument(
        "--require-tools",
        action="store_true",
        help="Fail if nsh.js, wasm-bindgen, or wasm-opt is unavailable during build",
    )
    parser.add_argument(
        "--verify",
        action="store_true",
        help="Verify staged bundle assets, Cloudflare 25 MiB limit, JS glue, and Wasm exports after build",
    )
    parser.add_argument(
        "--verify-only",
        action="store_true",
        help="Skip building and only verify an already-staged bundle in --out",
    )
    parser.add_argument(
        "--require-wasm-opt",
        action="store_true",
        help="During verification/publish, require web-manifest.json to record wasm_opt=true",
    )
    parser.add_argument(
        "--skip-node-check",
        action="store_true",
        help="Skip Node.js WebAssembly.Module compilation check during verification",
    )
    parser.add_argument(
        "--write-checksums",
        action="store_true",
        help="Write SHA256SUMS.txt covering the four staged bundle assets",
    )
    parser.add_argument(
        "--publish-release",
        action="store_true",
        help="Verify --out (including SHA256SUMS.txt) and atomically create/update the rolling GitHub Release",
    )
    parser.add_argument(
        "--repo",
        default="",
        help="GitHub repository slug (owner/name) for --publish-release",
    )
    parser.add_argument(
        "--target-sha",
        default="",
        help="Full 40-char commit SHA for --publish-release",
    )
    parser.add_argument(
        "--release-tag",
        default=ROLLING_RELEASE_TAG,
        help=f"Rolling GitHub Release tag for --publish-release (default: {ROLLING_RELEASE_TAG})",
    )
    parser.add_argument(
        "--run-url",
        default="",
        help="Optional GitHub Actions run URL included in release notes",
    )
    args = parser.parse_args()

    if args.print_wasm_bindgen_version:
        print(resolve_wasm_bindgen_version())
        return 0

    out_dir = (ROOT / args.out).resolve() if not Path(args.out).is_absolute() else Path(args.out)

    if args.publish_release:
        if not args.repo or not args.target_sha:
            print("error: --publish-release requires --repo and --target-sha", file=sys.stderr)
            return 2
        try:
            immutable_tag = publish_web_release(
                out_dir,
                repo=args.repo,
                target_sha=args.target_sha,
                tag=args.release_tag,
                run_url=args.run_url,
                require_wasm_opt=args.require_wasm_opt,
                check_node=not args.skip_node_check,
            )
        except (ValueError, OSError, RuntimeError) as exc:
            print(f"[web-publish] error: {exc}", file=sys.stderr)
            return 1
        print(
            f"[web-publish] published immutable {immutable_tag} and rolling {args.release_tag} "
            f"for {args.repo}@{args.target_sha[:7]}",
            flush=True,
        )
        return 0

    if args.verify_only:
        try:
            verify_bundle(
                out_dir,
                require_wasm_opt=args.require_wasm_opt,
                check_node=not args.skip_node_check,
            )
            if args.write_checksums:
                checksums_path = write_sha256sums(out_dir)
                verify_sha256sums(out_dir)
                print(f"[web-verify] wrote {checksums_path}", flush=True)
        except (ValueError, OSError, RuntimeError) as exc:
            print(f"[web-verify] error: {exc}", file=sys.stderr)
            return 1
        print(f"[web-verify] OK: {out_dir}", flush=True)
        return 0

    if args.require_tools and (args.skip_bindgen or args.skip_wasm_opt):
        print(
            "error: --require-tools cannot be combined with --skip-bindgen or --skip-wasm-opt",
            file=sys.stderr,
        )
        return 2

    out_dir.mkdir(parents=True, exist_ok=True)

    target_dir = Path(
        os.environ.get("CARGO_TARGET_DIR", str(Path.home() / ".cache" / "cadio-target"))
    )
    cargo_cmd = cargo_build_cmd(args.profile)

    env = os.environ.copy()
    env.setdefault("CARGO_TARGET_DIR", str(target_dir))
    print(f"[web-build] running: {' '.join(cargo_cmd)}", flush=True)
    proc = subprocess.run(cargo_cmd, cwd=ROOT, env=env, capture_output=True, text=True, check=False)
    if proc.stderr:
        sys.stderr.write(proc.stderr)
    if proc.returncode != 0:
        return proc.returncode

    raw_wasm: Path | None = None
    for line in proc.stdout.splitlines():
        try:
            msg = json.loads(line)
        except json.JSONDecodeError:
            continue
        if msg.get("reason") == "compiler-artifact":
            for filename in msg.get("filenames", []):
                if filename.endswith(".wasm"):
                    candidate = Path(filename)
                    if candidate.is_file():
                        raw_wasm = candidate

    if raw_wasm is None:
        profile_dir = cargo_profile_dir(args.profile)
        candidates = [
            Path(env["CARGO_TARGET_DIR"])
            / "wasm32-unknown-unknown"
            / profile_dir
            / "cadio_app.wasm",
            ROOT / "target" / "wasm32-unknown-unknown" / profile_dir / "cadio_app.wasm",
        ]
        raw_wasm = next((p for p in candidates if p.is_file()), None)
    if raw_wasm is None:
        print("error: cadio_app.wasm artifact was not emitted by cargo rustc", file=sys.stderr)
        return 1

    nsh_js = find_nsh_platform_web_js()
    if nsh_js is not None:
        shutil.copy2(nsh_js, out_dir / "nsh.js")
        print(f"[web-build] staged {out_dir / 'nsh.js'}", flush=True)
    elif args.require_tools:
        print("error: could not locate nsh-platform-web web/nsh.js", file=sys.stderr)
        return 1
    else:
        print("[web-build] warning: could not locate nsh-platform-web web/nsh.js", file=sys.stderr)

    wasm_bindgen = None if args.skip_bindgen else find_wasm_bindgen()
    wasm_opt = None if args.skip_wasm_opt else find_wasm_opt()
    if args.require_tools:
        if wasm_bindgen is None:
            print("error: wasm-bindgen CLI not found (--require-tools)", file=sys.stderr)
            return 1
        if wasm_opt is None:
            print("error: wasm-opt CLI not found (--require-tools)", file=sys.stderr)
            return 1
    final_wasm = out_dir / "cadio_app.wasm"
    wasm_bindgen_used = False
    wasm_opt_used = False

    with tempfile.TemporaryDirectory() as tmp:
        tmp_path = Path(tmp)
        staged_wasm = raw_wasm
        if wasm_bindgen is not None:
            bg_cmd = [
                str(wasm_bindgen),
                "--target",
                "web",
                "--out-dir",
                str(tmp_path),
                "--out-name",
                "cadio_app",
                str(raw_wasm),
            ]
            print(f"[web-build] running: {' '.join(bg_cmd)}", flush=True)
            subprocess.run(bg_cmd, cwd=ROOT, check=True)
            staged_wasm = tmp_path / "cadio_app_bg.wasm"
            raw_glue = (tmp_path / "cadio_app.js").read_text(encoding="utf-8")
            (out_dir / "nsh-bindgen.js").write_text(
                adapt_wasm_bindgen_glue(raw_glue),
                encoding="utf-8",
            )
            wasm_bindgen_used = True
        else:
            print(
                "[web-build] warning: wasm-bindgen not found; staging raw cdylib .wasm only",
                file=sys.stderr,
            )

        if wasm_opt is not None:
            opt_wasm = tmp_path / "cadio_app.opt.wasm"
            opt_cmd = wasm_opt_cmd(wasm_opt, staged_wasm, opt_wasm)
            print(f"[web-build] running: {' '.join(opt_cmd)}", flush=True)
            subprocess.run(opt_cmd, cwd=ROOT, check=True)
            staged_wasm = opt_wasm
            wasm_opt_used = True

        shutil.copy2(staged_wasm, final_wasm)

    wasm_metrics = measure_wasm_sizes(
        final_wasm,
        brotli_bin=find_brotli(),
        brotli_quality=args.brotli_quality,
        emit_compressed=args.emit_compressed,
    )
    manifest_path = write_web_manifest(
        out_dir,
        profile=args.profile,
        wasm_bindgen_used=wasm_bindgen_used,
        wasm_opt_used=wasm_opt_used,
        wasm_metrics=wasm_metrics,
    )
    print(format_size_report(wasm_metrics, profile=args.profile, wasm_opt_used=wasm_opt_used), flush=True)
    print(f"[web-build] wrote {manifest_path}", flush=True)
    if args.verify:
        try:
            verify_bundle(
                out_dir,
                require_wasm_opt=args.require_wasm_opt or args.require_tools,
                check_node=not args.skip_node_check,
            )
        except (ValueError, OSError, RuntimeError) as exc:
            print(f"[web-verify] error: {exc}", file=sys.stderr)
            return 1
        print(f"[web-verify] OK: {out_dir}", flush=True)
    if args.write_checksums:
        try:
            checksums_path = write_sha256sums(out_dir)
            verify_sha256sums(out_dir)
        except (ValueError, OSError, RuntimeError) as exc:
            print(f"[web-verify] error: {exc}", file=sys.stderr)
            return 1
        print(f"[web-verify] wrote {checksums_path}", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

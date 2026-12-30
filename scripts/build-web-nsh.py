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
import shutil
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parent.parent
CLOUDFLARE_STATIC_LIMIT_BYTES = 25 * 1024 * 1024
VALID_PROFILES = ("dev", "release", "wasm-release")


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
        "-o",
        str(dst),
        str(src),
    ]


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
    args = parser.parse_args()

    out_dir = (ROOT / args.out).resolve() if not Path(args.out).is_absolute() else Path(args.out)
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
    else:
        print("[web-build] warning: could not locate nsh-platform-web web/nsh.js", file=sys.stderr)

    wasm_bindgen = None if args.skip_bindgen else find_wasm_bindgen()
    wasm_opt = None if args.skip_wasm_opt else find_wasm_opt()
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
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

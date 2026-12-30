#!/usr/bin/env python3
"""Build and stage the full Cadio NSH WebAssembly bundle (`cadio-app` on `nsh-platform-web`)."""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parent.parent


def find_wasm_bindgen() -> Path | None:
    env_bin = os.environ.get("WASM_BINDGEN")
    if env_bin:
        candidate = Path(env_bin)
        if candidate.is_file():
            return candidate
    found = shutil.which("wasm-bindgen")
    if found:
        return Path(found)
    return None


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


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--out",
        default="website/public/app",
        help="Output directory for staged WebAssembly bundle (default: website/public/app)",
    )
    parser.add_argument(
        "--profile",
        choices=("dev", "release"),
        default="release",
        help="Cargo build profile for wasm32 cdylib (default: release)",
    )
    parser.add_argument(
        "--skip-bindgen",
        action="store_true",
        help="Skip running wasm-bindgen CLI even if installed (stages raw cdylib .wasm only)",
    )
    args = parser.parse_args()

    out_dir = (ROOT / args.out).resolve() if not Path(args.out).is_absolute() else Path(args.out)
    out_dir.mkdir(parents=True, exist_ok=True)

    target_dir = Path(
        os.environ.get("CARGO_TARGET_DIR", str(Path.home() / ".cache" / "cadio-target"))
    )
    cargo_cmd = [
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
    if args.profile == "release":
        cargo_cmd.append("--release")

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
        profile_dir = "release" if args.profile == "release" else "debug"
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
    final_wasm = out_dir / "cadio_app.wasm"
    if wasm_bindgen is not None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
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
            shutil.copy2(tmp_path / "cadio_app_bg.wasm", final_wasm)
            raw_glue = (tmp_path / "cadio_app.js").read_text(encoding="utf-8")
            (out_dir / "nsh-bindgen.js").write_text(
                adapt_wasm_bindgen_glue(raw_glue),
                encoding="utf-8",
            )
            print(
                f"[web-build] staged {final_wasm} ({final_wasm.stat().st_size} B) + nsh-bindgen.js",
                flush=True,
            )
    else:
        shutil.copy2(raw_wasm, final_wasm)
        print(
            f"[web-build] staged raw {final_wasm} ({final_wasm.stat().st_size} B) "
            "(install matching `wasm-bindgen-cli` to generate nsh-bindgen.js)",
            flush=True,
        )

    return 0


if __name__ == "__main__":
    raise SystemExit(main())

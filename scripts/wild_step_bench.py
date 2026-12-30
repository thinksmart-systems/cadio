#!/usr/bin/env python3
"""50-case Clean-Provenance Wild STEP 4-Stage Benchmark Harness.

Evaluates all cases in `fixtures/exchange/wild-step/manifest.json` across 4 stages:
  Stage 1: STEP import (into mm), heal if needed, validate, watertight tessellation, volume parity.
  Stage 2: Local edit (through-bore / edge fillet / shell), each verified watertight & valid.
  Stage 3: HLR 4-view orthographic drawing generation (Front/Top/Right/Iso) + SVG output.
  Stage 4: STEP re-export + independent Open CASCADE 7.9 (`check-step-transfer`) readback.

Each case runs in an isolated subprocess with a hard timeout so panics/OOM/hangs never abort
the benchmark. Produces honest pass rates, refusal breakdowns, and ranked Top 5 root-cause
failure clusters with zero sugarcoating.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import time
from collections import Counter, defaultdict
from typing import Any


REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
DEFAULT_MANIFEST = REPO_ROOT / "fixtures" / "exchange" / "wild-step" / "manifest.json"
CORPUS_MANIFESTS = {
    "wild-step": DEFAULT_MANIFEST,
    "open-hardware-step": REPO_ROOT
    / "fixtures"
    / "exchange"
    / "open-hardware-step"
    / "manifest.json",
}
DEFAULT_STEP_TRANSFER_SRC = REPO_ROOT / "scripts" / "step-transfer"


def resolve_manifest(corpus: str | None, manifest: pathlib.Path | str | None) -> pathlib.Path:
    if corpus is not None and manifest is not None:
        raise SystemExit("error: pass either --corpus or --manifest, not both")
    if manifest is not None:
        return pathlib.Path(manifest)
    if corpus is not None:
        if corpus in CORPUS_MANIFESTS:
            return CORPUS_MANIFESTS[corpus]
        candidate = pathlib.Path(corpus)
        if candidate.is_dir():
            manifest_in_dir = candidate / "manifest.json"
            if manifest_in_dir.is_file():
                return manifest_in_dir
        if candidate.is_file():
            return candidate
        if not candidate.is_absolute():
            rel = REPO_ROOT / "fixtures" / "exchange" / corpus / "manifest.json"
            if rel.is_file():
                return rel
        raise FileNotFoundError(f"unknown STEP corpus or missing manifest: {corpus}")
    return DEFAULT_MANIFEST


def verify_manifest_digests(manifest_path: pathlib.Path, cases: list[dict[str, Any]]) -> None:
    fixture_dir = manifest_path.parent
    for entry in cases:
        step_file = fixture_dir / entry["file"]
        if not step_file.is_file():
            raise SystemExit(f"error: missing fixture {step_file}")
        actual = hashlib.sha256(step_file.read_bytes()).hexdigest()
        expected = entry.get("sha256")
        if expected and actual != expected:
            raise SystemExit(
                f"error: SHA-256 mismatch for {entry['file']}: got {actual}, expected {expected}"
            )


def build_rust_runner(cargo_target_dir: pathlib.Path) -> pathlib.Path:
    env = os.environ.copy()
    env.setdefault("CARGO_TARGET_DIR", str(cargo_target_dir))
    cmd = [
        "cargo",
        "build",
        "--quiet",
        "--offline",
        "--locked",
        "--profile",
        "ci",
        "--message-format=json",
        "-p",
        "cadio-exchange",
        "--example",
        "wild_step_bench",
    ]
    proc = subprocess.run(cmd, cwd=REPO_ROOT, env=env, check=True, capture_output=True, text=True)
    bin_path: pathlib.Path | None = None
    for line in proc.stdout.splitlines():
        line = line.strip()
        if not line.startswith("{"):
            continue
        msg = json.loads(line)
        if (
            msg.get("reason") == "compiler-artifact"
            and msg.get("target", {}).get("name") == "wild_step_bench"
            and msg.get("executable")
        ):
            bin_path = pathlib.Path(msg["executable"])
    if bin_path is None:
        bin_path = pathlib.Path(env["CARGO_TARGET_DIR"]) / "ci" / "examples" / "wild_step_bench"
        if not bin_path.exists() and bin_path.with_suffix(".exe").exists():
            bin_path = bin_path.with_suffix(".exe")
    if not bin_path.exists():
        raise SystemExit(f"error: compiled runner not found at {bin_path}")
    return bin_path


def ensure_occt_checker(build_dir: pathlib.Path) -> pathlib.Path | None:
    env_reader = os.environ.get("CADIO_STEP_READER")
    if env_reader and pathlib.Path(env_reader).is_file():
        return pathlib.Path(env_reader)
    if not shutil.which("cmake"):
        return None
    occt_build = build_dir / "occt-check-build"
    occt_build.mkdir(parents=True, exist_ok=True)
    cmake_args = ["cmake", "-S", str(DEFAULT_STEP_TRANSFER_SRC), "-B", str(occt_build)]
    occt_prefix = os.environ.get("OCCT_PREFIX")
    if occt_prefix:
        cmake_args.append(f"-DCMAKE_PREFIX_PATH={occt_prefix}")
    res = subprocess.run(cmake_args, capture_output=True, text=True)
    if res.returncode != 0:
        return None
    res = subprocess.run(["cmake", "--build", str(occt_build), "-j"], capture_output=True, text=True)
    if res.returncode != 0:
        return None
    exe = occt_build / "check-step-transfer"
    return exe if exe.is_file() else None


def normalize_cluster(stage: str, msg: str) -> str:
    line = msg.splitlines()[0].strip() if msg else "unknown"
    line = re.sub(r"#\d+", "#N", line)
    line = re.sub(r"\b(Face|Edge|Vertex|Shell|Loop)\(\d+\)", r"\1(N)", line)
    line = re.sub(r"body\[\d+\]", "body[N]", line)
    line = re.sub(r"got \d+, expected \d+", "got N, expected M", line)
    line = re.sub(r"got [-+]?\d+(\.\d+)? vs expected [-+]?\d+(\.\d+)? \(rel=[^)]+\)", "volume delta > 1e-2", line)
    line = re.sub(r"\b\d+\.\d+([eE][-+]?\d+)?\b", "<F>", line)
    line = re.sub(r"\s+", " ", line)
    if len(line) > 110:
        line = line[:110].rstrip() + "..."
    return f"{stage}: {line}"


def run_occt_readback(
    checker: pathlib.Path,
    reexport_path: pathlib.Path,
    expected_solids: int,
    expected_volume_mm3: float,
    timeout_s: float,
) -> dict[str, Any]:
    t0 = time.monotonic()
    try:
        res = subprocess.run(
            [str(checker), str(reexport_path), "--measure-solids"],
            capture_output=True,
            text=True,
            timeout=timeout_s,
        )
    except subprocess.TimeoutExpired:
        return {
            "occt_ok": False,
            "occt_solids": 0,
            "occt_vol_mm3": None,
            "occt_rel_vol_err": None,
            "occt_err": f"occt_timeout (>{timeout_s:.0f}s)",
            "occt_ms": (time.monotonic() - t0) * 1000.0,
        }
    dt_ms = (time.monotonic() - t0) * 1000.0
    if res.returncode != 0:
        err = (res.stderr.strip() or res.stdout.strip() or f"exit {res.returncode}").splitlines()[-1]
        return {
            "occt_ok": False,
            "occt_solids": 0,
            "occt_vol_mm3": None,
            "occt_rel_vol_err": None,
            "occt_err": f"occt_rc_{res.returncode}: {err}",
            "occt_ms": dt_ms,
        }
    solid_lines = [ln for ln in res.stdout.splitlines() if ln.startswith("SOLID ")]
    solids = len(solid_lines)
    vol = sum(float(ln.split()[13]) for ln in solid_lines)
    denom = max(abs(expected_volume_mm3), 1e-9)
    rel = abs(vol - expected_volume_mm3) / denom
    if solids != expected_solids:
        return {
            "occt_ok": False,
            "occt_solids": solids,
            "occt_vol_mm3": vol,
            "occt_rel_vol_err": rel,
            "occt_err": f"occt_solid_count_mismatch: got {solids}, expected {expected_solids}",
            "occt_ms": dt_ms,
        }
    if rel > 1e-2:
        return {
            "occt_ok": False,
            "occt_solids": solids,
            "occt_vol_mm3": vol,
            "occt_rel_vol_err": rel,
            "occt_err": f"occt_volume_mismatch: got {vol:.3f} vs expected {expected_volume_mm3:.3f} (rel={rel:.2e})",
            "occt_ms": dt_ms,
        }
    return {
        "occt_ok": True,
        "occt_solids": solids,
        "occt_vol_mm3": vol,
        "occt_rel_vol_err": rel,
        "occt_err": None,
        "occt_ms": dt_ms,
    }


def evaluate_suite(
    manifest_path: pathlib.Path,
    runner: pathlib.Path,
    checker: pathlib.Path | None,
    timeout_s: float,
    skip_occt: bool,
) -> dict[str, Any]:
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    cases: list[dict[str, Any]] = manifest["cases"]
    verify_manifest_digests(manifest_path, cases)
    fixture_dir = manifest_path.parent

    results: list[dict[str, Any]] = []
    with tempfile.TemporaryDirectory(prefix="cadio-wild-step-reexport-") as tmpdir:
        tmp_path = pathlib.Path(tmpdir)
        for entry in cases:
            cid = entry["id"]
            step_path = fixture_dir / entry["file"]
            reexport_path = tmp_path / f"{cid}_reexport.step"
            reexport_edited_path = tmp_path / f"{cid}_edited.step"
            cmd = [
                str(runner),
                "--step",
                str(step_path),
                "--id",
                cid,
                "--expected-solids",
                str(entry["expected_solids"]),
                "--expected-vol",
                repr(float(entry["expected_volume_mm3"])),
                "--reexport",
                str(reexport_path),
                "--reexport-edited",
                str(reexport_edited_path),
            ]
            t0 = time.monotonic()
            try:
                proc = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout_s)
                if proc.returncode != 0 or not proc.stdout.strip():
                    err_txt = (proc.stderr.strip() or f"runner exit {proc.returncode}")
                    row = {
                        "id": cid,
                        "stage1_ok": False,
                        "stage1_err": f"runner_crash: {err_txt}",
                        "stage2_ok": False,
                        "bore_ok": False,
                        "fillet_ok": False,
                        "shell_ok": False,
                        "stage2_err": "skipped: runner_crash",
                        "stage3_ok": False,
                        "stage3_err": "skipped: runner_crash",
                        "stage4_export_ok": False,
                        "stage4_export_err": "skipped: runner_crash",
                        "total_ms": (time.monotonic() - t0) * 1000.0,
                    }
                else:
                    row = json.loads(proc.stdout.strip().splitlines()[-1])
            except subprocess.TimeoutExpired:
                row = {
                    "id": cid,
                    "stage1_ok": False,
                    "stage1_err": f"runner_timeout (>{timeout_s:.0f}s)",
                    "stage2_ok": False,
                    "bore_ok": False,
                    "fillet_ok": False,
                    "shell_ok": False,
                    "stage2_err": "skipped: runner_timeout",
                    "stage3_ok": False,
                    "stage3_err": "skipped: runner_timeout",
                    "stage4_export_ok": False,
                    "stage4_export_err": "skipped: runner_timeout",
                    "total_ms": (time.monotonic() - t0) * 1000.0,
                }

            # Stage 4b: Independent OCCT 7.9 readback
            if skip_occt or checker is None:
                row.update(
                    {
                        "stage4_ok": False,
                        "occt_ran": False,
                        "occt_ok": False,
                        "occt_err": "occt_unavailable",
                        "occt_ms": 0.0,
                    }
                )
            elif row.get("stage4_export_ok") and reexport_path.is_file():
                occt = run_occt_readback(
                    checker,
                    reexport_path,
                    int(entry["expected_solids"]),
                    float(entry["expected_volume_mm3"]),
                    timeout_s,
                )
                row.update(occt)
                row["occt_ran"] = True
                row["stage4_ok"] = bool(occt["occt_ok"])
            else:
                row.update(
                    {
                        "stage4_ok": False,
                        "occt_ran": False,
                        "occt_ok": False,
                        "occt_err": row.get("stage4_export_err") or "skipped: export_failed",
                        "occt_ms": 0.0,
                    }
                )

            row["file"] = entry["file"]
            row["category"] = entry["category"]
            row["schema"] = entry["schema"]
            row["unit"] = entry["unit"]
            row["is_assembly"] = entry["is_assembly"]
            row["expected_solids"] = entry["expected_solids"]
            row["expected_faces"] = entry["expected_faces"]
            row["expected_volume_mm3"] = entry["expected_volume_mm3"]
            row["all4_ok"] = bool(
                row.get("stage1_ok")
                and row.get("stage2_ok")
                and row.get("stage3_ok")
                and row.get("stage4_ok")
            )
            results.append(row)

    # Aggregate metrics & root-cause clusters (excluding downstream skipped-due-to-stage1 noise)
    n = len(results)
    cluster_counts: Counter[str] = Counter()
    cluster_cases: dict[str, list[str]] = defaultdict(list)
    refusal_counts: Counter[str] = Counter()

    def record_cluster(stage: str, err: str | None, cid: str) -> None:
        if not err or err.startswith("skipped:"):
            return
        key = normalize_cluster(stage, err)
        cluster_counts[key] += 1
        if len(cluster_cases[key]) < 8 and cid not in cluster_cases[key]:
            cluster_cases[key].append(cid)

    for r in results:
        cid = r["id"]
        if not r.get("stage1_ok"):
            record_cluster("stage1", r.get("stage1_err"), cid)
        else:
            if not r.get("bore_ok"):
                refusal_counts[normalize_cluster("edit_bore", r.get("bore_err") or "failed")] += 1
            if not r.get("fillet_ok"):
                refusal_counts[normalize_cluster("edit_fillet", r.get("fillet_err") or "failed")] += 1
            if not r.get("shell_ok"):
                refusal_counts[normalize_cluster("edit_shell", r.get("shell_err") or "failed")] += 1
            if not r.get("stage2_ok"):
                record_cluster("stage2", r.get("stage2_err"), cid)
            if not r.get("stage3_ok"):
                record_cluster("stage3_hlr", r.get("stage3_err"), cid)
            if not r.get("stage4_export_ok"):
                record_cluster("stage4_export", r.get("stage4_export_err"), cid)
            elif r.get("occt_ran") and not r.get("occt_ok"):
                record_cluster("stage4_occt", r.get("occt_err"), cid)

    ranked_clusters = [
        {"rank": idx + 1, "cluster": k, "count": c, "cases": cluster_cases[k]}
        for idx, (k, c) in enumerate(
            sorted(cluster_counts.items(), key=lambda kv: (-kv[1], kv[0]))
        )
    ]
    ranked_refusals = [
        {"cluster": k, "count": c}
        for k, c in sorted(refusal_counts.items(), key=lambda kv: (-kv[1], kv[0]))
    ]

    # Per-category summary
    categories: dict[str, dict[str, int]] = {}
    for r in results:
        cat = r["category"]
        slot = categories.setdefault(
            cat, {"total": 0, "stage1": 0, "stage2": 0, "stage3": 0, "stage4": 0, "all4": 0}
        )
        slot["total"] += 1
        slot["stage1"] += int(bool(r.get("stage1_ok")))
        slot["stage2"] += int(bool(r.get("stage2_ok")))
        slot["stage3"] += int(bool(r.get("stage3_ok")))
        slot["stage4"] += int(bool(r.get("stage4_ok")))
        slot["all4"] += int(bool(r.get("all4_ok")))

    summary = {
        "suite": manifest.get("suite", "wild-step-50"),
        "total_cases": n,
        "raw_import_ok": sum(int(bool(r.get("raw_import_ok"))) for r in results),
        "raw_validate_ok": sum(int(bool(r.get("raw_validate_ok"))) for r in results),
        "healed_count": sum(int(bool(r.get("healed"))) for r in results),
        "stage1_ok": sum(int(bool(r.get("stage1_ok"))) for r in results),
        "stage2_ok": sum(int(bool(r.get("stage2_ok"))) for r in results),
        "stage2_bore_ok": sum(int(bool(r.get("bore_ok"))) for r in results),
        "stage2_fillet_ok": sum(int(bool(r.get("fillet_ok"))) for r in results),
        "stage2_shell_ok": sum(int(bool(r.get("shell_ok"))) for r in results),
        "stage3_ok": sum(int(bool(r.get("stage3_ok"))) for r in results),
        "stage4_export_ok": sum(int(bool(r.get("stage4_export_ok"))) for r in results),
        "stage4_ok": sum(int(bool(r.get("stage4_ok"))) for r in results),
        "all4_ok": sum(int(bool(r.get("all4_ok"))) for r in results),
        "occt_enabled": (not skip_occt) and (checker is not None),
        "categories": categories,
        "top_failure_clusters": ranked_clusters,
        "edit_refusal_breakdown": ranked_refusals,
        "cases": results,
    }
    return summary


def pct(num: int, den: int) -> str:
    return f"{(100.0 * num / den):.1f}%" if den else "0.0%"


def render_markdown(report: dict[str, Any]) -> str:
    n = report["total_cases"]
    suite = report.get("suite", "wild-step-50")
    title = (
        f"# Wild STEP {n}-Case 4-Stage Benchmark Scorecard"
        if str(suite).startswith("wild-step-50")
        else f"# STEP 4-Stage Benchmark Scorecard — `{suite}` ({n} Cases)"
    )
    lines = [
        title,
        "",
        "## Per-Stage Pass Rates",
        "",
        "| Stage | Passed | Rate |",
        "| --- | ---: | ---: |",
        f"| Raw STEP Parse/Import | {report['raw_import_ok']} / {n} | {pct(report['raw_import_ok'], n)} |",
        f"| Raw Validate (pre-heal) | {report['raw_validate_ok']} / {n} | {pct(report['raw_validate_ok'], n)} |",
        f"| **Stage 1 — STEP Import & Validation (incl. heal + watertight + volume)** | **{report['stage1_ok']} / {n}** | **{pct(report['stage1_ok'], n)}** |",
        f"| **Stage 2 — Local Edit (any of bore / fillet / shell)** | **{report['stage2_ok']} / {n}** | **{pct(report['stage2_ok'], n)}** |",
        f"|   ↳ Through-Bore (`cut_through_hole`) | {report['stage2_bore_ok']} / {n} | {pct(report['stage2_bore_ok'], n)} |",
        f"|   ↳ Edge Fillet (`fillet_edges`) | {report['stage2_fillet_ok']} / {n} | {pct(report['stage2_fillet_ok'], n)} |",
        f"|   ↳ Thin-Wall Shell (`shell`) | {report['stage2_shell_ok']} / {n} | {pct(report['stage2_shell_ok'], n)} |",
        f"| **Stage 3 — HLR 4-View Orthographic Drawing + SVG** | **{report['stage3_ok']} / {n}** | **{pct(report['stage3_ok'], n)}** |",
        f"|   ↳ Stage 4a — Cadio STEP Re-export | {report['stage4_export_ok']} / {n} | {pct(report['stage4_export_ok'], n)} |",
        f"| **Stage 4 — Independent OCCT 7.9 (`check-step-transfer`) Readback** | **{report['stage4_ok']} / {n}** | **{pct(report['stage4_ok'], n)}** |",
        f"| **End-to-End (All 4 Stages Passed)** | **{report['all4_ok']} / {n}** | **{pct(report['all4_ok'], n)}** |",
        "",
        "## Top 5 Failure Root-Cause Clusters",
        "",
        "| Rank | Root-Cause Cluster | Count | Sample Cases |",
        "| ---: | --- | ---: | --- |",
    ]
    for item in report["top_failure_clusters"][:10]:
        cases_str = ", ".join(f"`{c}`" for c in item["cases"])
        lines.append(
            f"| {item['rank']} | `{item['cluster'].replace('|', '/')}` | {item['count']} | {cases_str} |"
        )
    lines.extend(
        [
            "",
            "## Local-Edit Refusal Breakdown (on Stage-1 Passing Solids)",
            "",
            "| Operation & Refusal Signature | Count |",
            "| --- | ---: |",
        ]
    )
    for item in report["edit_refusal_breakdown"][:12]:
        lines.append(f"| `{item['cluster'].replace('|', '/')}` | {item['count']} |")

    lines.extend(
        [
            "",
            "## Per-Category Pass Rates",
            "",
            "| Category | Total | Stage 1 | Stage 2 | Stage 3 (HLR) | Stage 4 (OCCT) | All 4 |",
            "| --- | ---: | ---: | ---: | ---: | ---: | ---: |",
        ]
    )
    for cat, stats in report["categories"].items():
        lines.append(
            f"| `{cat}` | {stats['total']} | {stats['stage1']}/{stats['total']} | "
            f"{stats['stage2']}/{stats['total']} | {stats['stage3']}/{stats['total']} | "
            f"{stats['stage4']}/{stats['total']} | {stats['all4']}/{stats['total']} |"
        )

    lines.extend(
        [
            "",
            "## Per-Case Results",
            "",
            "| ID | File | Unit/Schema | S1 Import | S2 Edit | S3 HLR | S4 OCCT | Diagnostic |",
            "| --- | --- | --- | --- | --- | --- | --- | --- |",
        ]
    )
    for r in report["cases"]:
        s1 = "PASS" if r.get("stage1_ok") else "FAIL"
        s2 = f"PASS ({r.get('stage2_winner')})" if r.get("stage2_ok") else "FAIL"
        s3 = "PASS" if r.get("stage3_ok") else "FAIL"
        s4 = "PASS" if r.get("stage4_ok") else "FAIL"
        diag = (
            r.get("stage1_err")
            or (None if r.get("stage4_ok") else r.get("occt_err") or r.get("stage4_export_err"))
            or (None if r.get("stage3_ok") else r.get("stage3_err"))
            or (None if r.get("stage2_ok") else r.get("stage2_err"))
            or "-"
        )
        diag = str(diag).replace("|", "/").replace("\n", " ")[:120]
        lines.append(
            f"| `{r['id']}` | `{r['file']}` | `{r['unit']}/{r['schema']}` | {s1} | {s2} | {s3} | {s4} | {diag} |"
        )
    return "\n".join(lines) + "\n"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--corpus",
        type=str,
        default=None,
        help="Named corpus preset (`wild-step`, `open-hardware-step`), corpus directory, or manifest path",
    )
    parser.add_argument("--manifest", type=pathlib.Path, default=None)
    parser.add_argument("--format", choices=("markdown", "json"), default="markdown")
    parser.add_argument("--out", type=pathlib.Path, default=None)
    parser.add_argument("--timeout", type=float, default=30.0)
    parser.add_argument("--skip-occt", action="store_true")
    parser.add_argument(
        "--runner",
        type=pathlib.Path,
        default=None,
        help="Path to prebuilt wild_step_bench binary (builds automatically if omitted)",
    )
    args = parser.parse_args()
    manifest_path = resolve_manifest(args.corpus, args.manifest)

    cache_tmp = pathlib.Path(os.environ.get("TMPDIR", str(pathlib.Path.home() / ".cache" / "cadiotmp")))
    cache_tmp.mkdir(parents=True, exist_ok=True)
    cargo_target = pathlib.Path(
        os.environ.get("CARGO_TARGET_DIR", str(pathlib.Path.home() / ".cache" / "cadio-target"))
    )

    runner = args.runner if args.runner else build_rust_runner(cargo_target)
    checker = None if args.skip_occt else ensure_occt_checker(cache_tmp)
    if not args.skip_occt and checker is None:
        print("warning: OCCT check-step-transfer unavailable; Stage 4 readback disabled", file=sys.stderr)

    report = evaluate_suite(manifest_path, runner, checker, args.timeout, args.skip_occt)
    rendered = (
        json.dumps(report, indent=2) + "\n"
        if args.format == "json"
        else render_markdown(report)
    )
    if args.out:
        args.out.write_text(rendered, encoding="utf-8")
    else:
        sys.stdout.write(rendered)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

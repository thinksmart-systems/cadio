#!/usr/bin/env python3
"""Unified Cadio Golden User Journeys (C1-C6) deterministic E2E runner (`just e2e`).

Builds required Cadio binaries ONCE against the warm Cargo target directory,
executes curated real-binary and cross-crate journeys with `--no-tests=fail`,
ANSI-safe executed-test-count zero-work guards, and explicit OS/GPU scope tags,
and emits a structured JSON receipt (`target/harness/e2e/receipt.json`).

Python 3 stdlib-only (zero third-party dependencies, zero paid LLM calls).
"""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import platform
import re
import secrets
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from typing import Any, Callable

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_RECEIPT_PATH = ROOT / "target" / "harness" / "e2e" / "receipt.json"
DEFAULT_CHECK_TIMEOUT_SEC = 900.0
DEFAULT_BUILD_TIMEOUT_SEC = 900.0

JOURNEY_IDS: tuple[str, ...] = ("C1", "C2", "C3", "C4", "C5", "C6")

JOURNEY_META: dict[str, dict[str, str]] = {
    "C1": {
        "name": "Exact B-Rep kernel modeling, booleans, fillets & Blend Lab",
        "os_scope": "cross-os",
    },
    "C2": {
        "name": "STEP & neutral CAD exchange round-trip fidelity",
        "os_scope": "cross-os",
    },
    "C3": {
        "name": "Agent Unix-socket / MCP command surface & allow_paths confinement",
        "os_scope": "cross-os",
    },
    "C4": {
        "name": "Typed Design DSL compilation, rules & multi-SKU configurations",
        "os_scope": "cross-os",
    },
    "C5": {
        "name": "Host-neutral viewer & native NSH+wgpu desktop viewport contracts",
        "os_scope": "cross-os+gpu-display",
    },
    "C6": {
        "name": "Packaging, zero-rebuild promotion & zero-work CI invariants",
        "os_scope": "cross-os",
    },
}

ANSI_RE = re.compile(r"\x1b\[[0-9;?]*[ -/]*[@-~]")
NEXTEST_SUMMARY_RE = re.compile(r"Summary\s+\[[^\]]+\]\s+(\d+)\s+tests?\s+run:")
CARGO_TEST_RESULT_RE = re.compile(r"test result:\s+\w+\.\s+(\d+)\s+passed;\s+(\d+)\s+failed;")
UNITTEST_RAN_RE = re.compile(r"Ran\s+(\d+)\s+tests?\s+in\s+")
AGENT_DEMO_PASS_RE = re.compile(r"\bPASS\s+(\d+)\s+calls\b")
MANIFEST_VALID_RE = re.compile(r"Manifest valid:\s+(\d+)\s+tasks\b")

# Zero-tolerance Blend Lab geometric/topology integrity checks: a `False` on any of these
# always indicates geometric corruption regardless of strategy or baseline.
BLEND_LAB_CORRUPTION_CHECKS: tuple[str, ...] = (
    "valid",
    "mesh_closed",
    "volume",
    "land",
    "protected_mounting",
    "protected_bore",
    "topology_events",
    "replay",
)

# Zero-tolerance Blend Lab required-measurement checks: a `None` (missing/unmeasured evidence)
# on any of these always fails closed, even on baselined non-met rows.
BLEND_LAB_REQUIRED_MEASURED_CHECKS: tuple[str, ...] = (
    "valid",
    "mesh_closed",
    "volume",
    "protected_mounting",
    "protected_bore",
    "topology_events",
    "replay",
)

# Shrink-only baseline of pre-existing non-met `(case, strategy, outcome)` rows on `blend-lab-v2`.
# Never exempts BLEND_LAB_CORRUPTION_CHECKS == False, BLEND_LAB_REQUIRED_MEASURED_CHECKS == None,
# or negative-control false acceptances (`negative=True, outcome="met"`).
KNOWN_BLEND_LAB_BASELINE: frozenset[tuple[str, str, str]] = frozenset(
    {
        ("narrow_face_strict_r2_00", "one_shot", "mismatch"),
        ("narrow_face_strict_r2_00", "bounded_search", "mismatch"),
        ("narrow_face_strict_r2_50", "one_shot", "mismatch"),
        ("gearbox_boss_rim_and_ribs_strict_r1_50", "one_shot", "mismatch"),
        ("gearbox_boss_rim_and_ribs_strict_r1_50", "bounded_search", "mismatch"),
        ("gearbox_boss_rim_and_ribs_strict_r1_50", "joint_overlap", "mismatch"),
        ("unseen_manifold_mixed_rim_and_rails_strict_r1_50", "one_shot", "mismatch"),
        ("gearbox_boss_rim_and_ribs_design_r1_50", "one_shot", "unmeasured"),
        ("gearbox_boss_rim_and_ribs_design_r1_50", "bounded_search", "unmeasured"),
        ("gearbox_rib_to_boss_junction_strict_r1_50", "one_shot", "failed"),
        ("gearbox_rib_to_boss_junction_strict_r1_50", "bounded_search", "failed"),
        ("gearbox_rib_to_boss_junction_strict_r1_50", "joint_overlap", "failed"),
        ("rib_roots_design_overlap_r3_50", "one_shot", "refused"),
        ("gearbox_outer_bay_design_overlap_r3_50", "one_shot", "refused"),
        ("unseen_stepped_pocket_design_overlap_r3_00", "one_shot", "refused"),
        ("unseen_clevis_lug_design_overlap_r3_00", "one_shot", "refused"),
        ("unseen_manifold_rails_design_overlap_r4_00", "one_shot", "refused"),
        ("unseen_island_ribs_midface_strict_r1_50", "one_shot", "refused"),
        ("unseen_island_ribs_midface_strict_r1_50", "bounded_search", "refused"),
        ("unseen_island_ribs_midface_strict_r1_50", "joint_overlap", "refused"),
    }
)


def validate_blend_lab_results(results: list[Any]) -> list[str]:
    """Fail-closed allowlist validator for `kernel_eval.py` Blend Lab result rows."""
    violations: list[str] = []
    for item in results:
        if not isinstance(item, dict):
            violations.append("malformed_result_entry")
            continue
        case_id = str(item.get("case") or "unknown")
        strat = str(item.get("strategy") or "unknown")
        outcome = item.get("outcome")
        negative = bool(item.get("negative", False))
        checks = item.get("checks") if isinstance(item.get("checks"), dict) else {}

        if outcome in ("timeout", "crash"):
            violations.append(f"{case_id}/{strat}:{outcome}")
            continue

        bad_false = [f for f in BLEND_LAB_CORRUPTION_CHECKS if checks.get(f) is False]
        if bad_false:
            violations.append(f"{case_id}/{strat}:corruption({','.join(bad_false)})")
            continue

        bad_unmeasured = [f for f in BLEND_LAB_REQUIRED_MEASURED_CHECKS if f in checks and checks[f] is None]
        if bad_unmeasured:
            violations.append(f"{case_id}/{strat}:unmeasured({','.join(bad_unmeasured)})")
            continue

        if negative:
            if outcome in ("refused", "selection_failed"):
                continue
            if outcome == "met":
                violations.append(f"{case_id}/{strat}:false_acceptance")
                continue
            if (case_id, strat, str(outcome)) in KNOWN_BLEND_LAB_BASELINE:
                continue
            violations.append(f"{case_id}/{strat}:negative_{outcome}")
            continue

        if outcome == "met":
            unexpected_bad = [k for k, v in checks.items() if v is False or v is None]
            if unexpected_bad:
                violations.append(f"{case_id}/{strat}:met_with_invalid_checks({','.join(unexpected_bad)})")
            continue

        if (case_id, strat, str(outcome)) in KNOWN_BLEND_LAB_BASELINE:
            other_none = [k for k, v in checks.items() if v is None and k != "land"]
            if other_none:
                violations.append(f"{case_id}/{strat}:unmeasured({','.join(other_none)})")
                continue
            if outcome == "unmeasured" and not (
                checks.get("valid") is True
                and checks.get("mesh_closed") is True
                and checks.get("replay") is True
            ):
                violations.append(f"{case_id}/{strat}:unmeasured_missing_integrity_checks")
            continue

        bad_checks = [k for k, v in checks.items() if v is False or v is None]
        detail = f"{outcome}({','.join(bad_checks)})" if bad_checks else str(outcome)
        violations.append(f"{case_id}/{strat}:{detail}")
    return violations

GIT_OVERRIDE_ENV_VARS = (
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_PREFIX",
)


def strip_ansi(text: str | None) -> str:
    return ANSI_RE.sub("", text or "")


def normalize_platform(raw: str | None = None) -> str:
    value = (raw if raw is not None else sys.platform).strip().lower()
    if value in ("darwin", "macos"):
        return "darwin"
    if value.startswith("linux"):
        return "linux"
    if value in ("win32", "windows"):
        return "win32"
    raise ValueError(f"unsupported platform {raw!r}; expected darwin, linux, or win32")


def parse_journey_filter(raw_values: list[str] | None) -> list[str]:
    if not raw_values:
        return list(JOURNEY_IDS)
    out: list[str] = []
    seen: set[str] = set()
    for raw in raw_values:
        for part in str(raw).split(","):
            token = part.strip().upper()
            if not token:
                continue
            if token not in JOURNEY_IDS:
                raise ValueError(
                    f"unknown journey {part.strip()!r}; expected one of {', '.join(JOURNEY_IDS)}"
                )
            if token not in seen:
                seen.add(token)
                out.append(token)
    if not out:
        raise ValueError(
            f"--journey filter selected zero journeys; expected one of {', '.join(JOURNEY_IDS)}"
        )
    return out


def has_nextest_on_path(env_path: str | None = None) -> bool:
    search = env_path if env_path is not None else os.environ.get("PATH", "")
    return shutil.which("cargo-nextest", path=search) is not None


def detect_gpu_display(
    *,
    plat: str,
    gpu_flag: str = "auto",
    env: dict[str, str] | None = None,
    has_xvfb: bool | None = None,
) -> tuple[bool, bool, str | None]:
    """Return `(runnable, use_xvfb, skip_reason)` for C5 native desktop/GPU checks."""
    env_map = env if env is not None else dict(os.environ)
    mode = gpu_flag.strip().lower()
    if mode not in ("auto", "true", "false"):
        raise ValueError(f"invalid --gpu-available value {gpu_flag!r}; expected auto, true, or false")

    if mode == "false":
        return False, False, f"GPU/display checks explicitly disabled via --gpu-available=false on {plat}"

    if plat == "darwin":
        return True, False, None

    if plat == "win32":
        return True, False, None

    # Linux: either an active DISPLAY / WAYLAND_DISPLAY or xvfb-run.
    has_display = bool(env_map.get("DISPLAY") or env_map.get("WAYLAND_DISPLAY"))
    if has_display:
        return True, False, None

    xvfb_present = (
        has_xvfb if has_xvfb is not None else (shutil.which("xvfb-run", path=env_map.get("PATH", "")) is not None)
    )
    if xvfb_present:
        return True, True, None

    if mode == "true":
        return True, False, None

    return (
        False,
        False,
        "OS/GPU-scoped check skipped on headless linux: no DISPLAY/WAYLAND_DISPLAY and xvfb-run unavailable",
    )


def default_cargo_target_dir(env: dict[str, str] | None = None) -> str:
    env_map = env if env is not None else os.environ
    existing = env_map.get("CARGO_TARGET_DIR", "").strip()
    if existing:
        return existing
    return str(Path.home() / ".cache" / "cadio-target")


def build_execution_plan(
    journeys: list[str],
    *,
    plat: str | None = None,
    use_nextest: bool = True,
    profile: str = "ci",
    gpu_available: str = "auto",
    env: dict[str, str] | None = None,
    has_xvfb: bool | None = None,
    offline: bool = True,
    python_exe: str | None = None,
) -> dict[str, Any]:
    resolved_plat = normalize_platform(plat)
    py = python_exe or sys.executable or "python3"
    offline_args = ["--offline"] if offline else []

    if profile not in ("ci", "dev"):
        raise ValueError(f"unsupported profile {profile!r}; expected ci or dev")

    gpu_runnable, use_xvfb, gpu_skip_reason = detect_gpu_display(
        plat=resolved_plat,
        gpu_flag=gpu_available,
        env=env,
        has_xvfb=has_xvfb,
    )

    def rust_test(
        check_id: str,
        pkg: str,
        tests: list[str],
        *,
        serial: bool = False,
        manifest_path: str | None = None,
        os_scope: str = "cross-os",
        runnable: bool = True,
        skip_reason: str | None = None,
        wrap_xvfb: bool = False,
        isolated_data: bool = False,
        require_gpu: bool = False,
    ) -> dict[str, Any]:
        # Standalone crates (tools/cadio-installer) do not define [profile.ci].
        use_profile = profile if manifest_path is None else "dev"
        if use_nextest:
            args = [
                "nextest",
                "run",
                *offline_args,
                "--locked",
                "--color",
                "never",
                "--no-tests=fail",
            ]
            if manifest_path:
                args.extend(["--manifest-path", manifest_path])
            else:
                args.extend(["--cargo-profile", use_profile, "-p", pkg])
            for target in tests:
                args.extend(["--test", target])
            if serial:
                args.extend(["--test-threads=1"])
        else:
            args = ["test", *offline_args, "--locked", "--color", "never"]
            if manifest_path:
                args.extend(["--manifest-path", manifest_path])
            else:
                args.extend(["--profile", use_profile, "-p", pkg])
            for target in tests:
                args.extend(["--test", target])
            args.extend(["--", "--color", "never"])
            if serial:
                args.append("--test-threads=1")

        cmd = "cargo"
        final_args = args
        if wrap_xvfb:
            cmd = "xvfb-run"
            final_args = ["-a", "cargo", *args]

        env_overrides: dict[str, str] = {}
        if isolated_data:
            env_overrides["CADIO_DATA_HOME"] = f"<TMP_DIR>/{check_id}-data"
            env_overrides["CADIO_AGENT_DIR"] = f"<TMP_DIR>/{check_id}-agent"
        if require_gpu and runnable:
            env_overrides["CADIO_REQUIRE_GPU"] = "1"

        return {
            "id": check_id,
            "kind": "cargo-test",
            "os_scope": os_scope,
            "runnable": runnable,
            "skip_reason": skip_reason,
            "package": pkg,
            "tests": list(tests),
            "command": cmd,
            "args": final_args,
            "env": env_overrides,
        }

    c5_gpu_scope = (
        "darwin-metal"
        if resolved_plat == "darwin"
        else ("windows-gpu" if resolved_plat == "win32" else ("linux-xvfb-gpu" if use_xvfb else "linux-display-gpu"))
    )
    agent_demo_runnable = resolved_plat != "win32"
    agent_demo_skip_reason = (
        None
        if agent_demo_runnable
        else "OS-scoped skip on win32: scripts/agent-demo.py requires POSIX shell quoting and Unix domain sockets (agent.sock)"
    )

    definitions: dict[str, list[dict[str, Any]]] = {
        "C1": [
            rust_test("c1-model-contracts", "cadio-model", ["document", "parameters", "diff"]),
            rust_test(
                "c1-kernel-determinism-and-booleans",
                "cadio-kernel",
                ["determinism", "solid_boolean", "fillet_four_body", "blend_lab"],
            ),
            {
                "id": "c1-blend-lab-score",
                "kind": "kernel-eval",
                "os_scope": "cross-os",
                "runnable": True,
                "skip_reason": None,
                "script": "scripts/kernel_eval.py",
                "command": py,
                "args": [
                    "scripts/kernel_eval.py",
                    "--manifest",
                    "fixtures/kernel/blend-lab-manifest.json",
                    "--run",
                    "<PREBUILT_BLEND_LAB>",
                ],
                "env": {},
            },
        ],
        "C2": [
            rust_test(
                "c2-step-exchange-roundtrip",
                "cadio-exchange",
                ["step", "step_ap242", "assembly", "proptest_step_roundtrip"],
            ),
        ],
        "C3": [
            rust_test(
                "c3-agent-suite",
                "cadio-app",
                ["agent"],
                serial=True,
                isolated_data=True,
            ),
            {
                "id": "c3-agent-demo",
                "kind": "agent-demo",
                "os_scope": "posix",
                "runnable": agent_demo_runnable,
                "skip_reason": agent_demo_skip_reason,
                "script": "scripts/agent-demo.py",
                "command": py,
                "args": ["scripts/agent-demo.py"],
                "env": {"CADIO_BIN": "<PREBUILT_CADIO>"},
            },
            {
                "id": "c3-agent-bench-manifest",
                "kind": "agent-bench-manifest",
                "os_scope": "cross-os",
                "runnable": True,
                "skip_reason": None,
                "script": "scripts/agent-bench/scorer.py",
                "command": py,
                "args": ["scripts/agent-bench/scorer.py", "--mode", "validate-manifest"],
                "env": {},
            },
        ],
        "C4": [
            rust_test(
                "c4-design-crate",
                "cadio-design",
                ["eval_dsl", "configurations", "rules", "export"],
            ),
            rust_test(
                "c4-app-dsl-suite",
                "cadio-app",
                ["dsl"],
                serial=True,
                isolated_data=True,
            ),
        ],
        "C5": [
            rust_test(
                "c5-viewer-headless",
                "cadio-viewer",
                ["camera", "frame", "pick", "select"],
            ),
            rust_test(
                "c5-desktop-ui-and-gpu",
                "cadio-app",
                ["ui_ux", "gpu_display"],
                serial=True,
                os_scope=c5_gpu_scope,
                runnable=gpu_runnable,
                skip_reason=gpu_skip_reason,
                wrap_xvfb=use_xvfb and gpu_runnable,
                isolated_data=True,
                require_gpu=True,
            ),
        ],
        "C6": [
            {
                "id": "c6-release-publish-tests",
                "kind": "python-unittest",
                "os_scope": "cross-os",
                "runnable": True,
                "skip_reason": None,
                "script": "scripts/tests/test_release_publish.py",
                "command": py,
                "args": ["scripts/tests/test_release_publish.py"],
                "env": {},
            },
            {
                "id": "c6-promote-release-tests",
                "kind": "python-unittest",
                "os_scope": "cross-os",
                "runnable": True,
                "skip_reason": None,
                "script": "scripts/tests/test_promote_release.py",
                "command": py,
                "args": ["scripts/tests/test_promote_release.py"],
                "env": {},
            },
            {
                "id": "c6-release-workflow-tests",
                "kind": "python-unittest",
                "os_scope": "cross-os",
                "runnable": True,
                "skip_reason": None,
                "script": "scripts/tests/test_release_promotion_workflows.py",
                "command": py,
                "args": ["scripts/tests/test_release_promotion_workflows.py"],
                "env": {},
            },
            rust_test(
                "c6-installer-crate-tests",
                "cadio-installer",
                [],
                manifest_path="tools/cadio-installer/Cargo.toml",
            ),
        ],
    }

    builds: list[dict[str, Any]] = []
    if "C1" in journeys:
        builds.append(
            {
                "id": "blend-lab-bin",
                "target_name": "blend_lab",
                "expect_test": False,
                "cwd": str(ROOT),
                "command": "cargo",
                "args": [
                    "build",
                    *offline_args,
                    "--locked",
                    "--profile",
                    profile,
                    "-p",
                    "cadio-kernel",
                    "--example",
                    "blend_lab",
                    "--message-format=json-render-diagnostics",
                ],
            }
        )
    if "C3" in journeys and agent_demo_runnable:
        builds.append(
            {
                "id": "cadio-bin",
                "target_name": "cadio",
                "expect_test": False,
                "cwd": str(ROOT),
                "command": "cargo",
                "args": [
                    "build",
                    *offline_args,
                    "--locked",
                    "--profile",
                    profile,
                    "-p",
                    "cadio-app",
                    "--bin",
                    "cadio",
                    "--message-format=json-render-diagnostics",
                ],
            }
        )

    plan_journeys = []
    for jid in journeys:
        scope = JOURNEY_META[jid]["os_scope"]
        if jid == "C3" and not agent_demo_runnable:
            scope = f"cross-os (posix agent-demo skipped on {resolved_plat})"
        elif jid == "C5" and not gpu_runnable:
            scope = f"cross-os (gpu-display skipped on {resolved_plat})"
        plan_journeys.append(
            {
                "journey": jid,
                "name": JOURNEY_META[jid]["name"],
                "os_scope": scope,
                "checks": definitions[jid],
            }
        )

    return {
        "platform": resolved_plat,
        "profile": profile,
        "use_nextest": use_nextest,
        "gpu_runnable": gpu_runnable,
        "builds": builds,
        "journeys": plan_journeys,
    }


def parse_executed_test_count(output: str, *, use_nextest: bool) -> int:
    plain = strip_ansi(output)
    if use_nextest:
        matches = NEXTEST_SUMMARY_RE.findall(plain)
        return sum(int(count) for count in matches) if matches else 0
    matches = CARGO_TEST_RESULT_RE.findall(plain)
    return sum(int(passed) + int(failed) for passed, failed in matches) if matches else 0


def parse_unittest_count(output: str) -> int:
    plain = strip_ansi(output)
    if not re.search(r"(?m)^OK(?:\s|\(|$)", plain):
        return 0
    matches = UNITTEST_RAN_RE.findall(plain)
    return sum(int(count) for count in matches) if matches else 0


def parse_check_executed_count(
    kind: str,
    stdout: str,
    stderr: str,
    *,
    use_nextest: bool,
) -> tuple[int, str | None]:
    """Parse executed check count for any check kind; returns `(count, error_or_none)`."""
    combined = f"{stdout}\n{stderr}"
    plain = strip_ansi(combined)
    if kind == "cargo-test":
        return parse_executed_test_count(combined, use_nextest=use_nextest), None
    if kind == "python-unittest":
        return parse_unittest_count(combined), None
    if kind == "agent-demo":
        match = AGENT_DEMO_PASS_RE.search(plain)
        return (int(match.group(1)) if match else 0), None
    if kind == "agent-bench-manifest":
        match = MANIFEST_VALID_RE.search(plain)
        return (int(match.group(1)) if match else 0), None
    if kind == "kernel-eval":
        try:
            payload = json.loads(stdout)
        except json.JSONDecodeError as exc:
            return 0, f"kernel_eval emitted invalid JSON: {exc}"
        if not isinstance(payload, dict) or not isinstance(payload.get("results"), list):
            return 0, "kernel_eval JSON missing results array"
        results = payload["results"]
        if not results:
            return 0, "kernel_eval reported zero results"
        violations = validate_blend_lab_results(results)
        if violations:
            return len(results), f"kernel_eval geometric/integrity failures: {', '.join(violations[:6])}"
        return len(results), None
    return 0, f"unsupported check kind: {kind}"


def extract_cargo_executable(
    json_lines: str,
    expected_target_name: str,
    *,
    expect_test: bool = False,
) -> str:
    candidates: list[tuple[str, str]] = []
    for raw_line in (json_lines or "").splitlines():
        line = raw_line.strip()
        if not line.startswith("{"):
            continue
        try:
            msg = json.loads(line)
        except json.JSONDecodeError:
            continue
        if msg.get("reason") == "compiler-artifact" and msg.get("executable"):
            is_test = bool((msg.get("profile") or {}).get("test"))
            if expect_test and not is_test:
                continue
            if not expect_test and is_test:
                continue
            target_name = str((msg.get("target") or {}).get("name") or "")
            candidates.append((target_name, str(msg["executable"])))

    exact = [exe for name, exe in candidates if name == expected_target_name] if expected_target_name else []
    selected = exact[-1] if exact else (candidates[-1][1] if candidates else None)
    if not selected:
        raise RuntimeError(
            f"cargo build produced no executable artifact (expected {expected_target_name or 'any'!r})"
        )
    return os.path.realpath(selected)


def evaluate_zero_work_guard(journey_result: dict[str, Any]) -> dict[str, Any]:
    if journey_result.get("status") != "passed":
        return journey_result
    runnable = [c for c in journey_result.get("checks", []) if c.get("status") != "os_scoped_skip"]
    if not runnable:
        return {
            **journey_result,
            "status": "failed",
            "error": f"zero-work guard: journey {journey_result.get('journey')} had zero runnable checks",
        }
    for check in runnable:
        count = check.get("executed_count")
        if isinstance(count, bool) or not isinstance(count, int) or count < 1:
            return {
                **journey_result,
                "status": "failed",
                "error": f"zero-work guard: check {check.get('id')!r} executed 0 tests/checks",
            }
    total = journey_result.get("executed_count")
    if isinstance(total, bool) or not isinstance(total, int) or total < 1:
        return {
            **journey_result,
            "status": "failed",
            "error": f"zero-work guard: journey {journey_result.get('journey')} executed 0 tests/checks",
        }
    return journey_result


def _kill_process_group(proc: subprocess.Popen[str]) -> None:
    try:
        if os.name == "posix":
            os.killpg(proc.pid, signal.SIGKILL)
        else:
            proc.kill()
    except OSError:
        try:
            proc.kill()
        except OSError:
            pass


def default_invoke(
    command: str,
    args: list[str],
    *,
    cwd: str,
    env: dict[str, str],
    timeout_sec: float = DEFAULT_CHECK_TIMEOUT_SEC,
) -> dict[str, Any]:
    popen_kwargs: dict[str, Any] = {
        "cwd": cwd,
        "env": env,
        "stdin": subprocess.DEVNULL,
        "stdout": subprocess.PIPE,
        "stderr": subprocess.PIPE,
        "text": True,
    }
    if os.name == "posix":
        popen_kwargs["start_new_session"] = True
    try:
        proc = subprocess.Popen([command, *args], **popen_kwargs)
    except OSError as exc:
        return {"status": 127, "stdout": "", "stderr": str(exc), "timed_out": False}
    try:
        stdout, stderr = proc.communicate(timeout=timeout_sec)
        return {
            "status": proc.returncode if proc.returncode is not None else 1,
            "stdout": stdout or "",
            "stderr": stderr or "",
            "timed_out": False,
        }
    except subprocess.TimeoutExpired:
        _kill_process_group(proc)
        try:
            stdout, stderr = proc.communicate(timeout=5)
        except subprocess.TimeoutExpired:
            stdout, stderr = "", ""
        return {
            "status": 124,
            "stdout": stdout or "",
            "stderr": f"{stderr or ''}\ncommand timed out after {timeout_sec:.0f}s".strip(),
            "timed_out": True,
        }


def _git_revision(invoke: Callable[..., dict[str, Any]]) -> str:
    clean_env = {k: v for k, v in os.environ.items() if k not in GIT_OVERRIDE_ENV_VARS}
    try:
        res = invoke("git", ["rev-parse", "HEAD"], cwd=str(ROOT), env=clean_env, timeout_sec=15.0)
        return res["stdout"].strip() if res.get("status") == 0 else "unknown"
    except Exception:
        return "unknown"


def _substitute_placeholders(text: str, mapping: dict[str, str]) -> str:
    out = text
    for key, value in mapping.items():
        out = out.replace(key, value)
    return out


def run_golden_e2e(
    *,
    journeys: list[str],
    dry_run: bool = False,
    receipt_path: Path = DEFAULT_RECEIPT_PATH,
    plat: str | None = None,
    profile: str = "ci",
    gpu_available: str = "auto",
    offline: bool = True,
    use_nextest: bool | None = None,
    invoke: Callable[..., dict[str, Any]] = default_invoke,
    base_env: dict[str, str] | None = None,
) -> dict[str, Any]:
    env_snapshot = dict(base_env if base_env is not None else os.environ)
    env_snapshot["CARGO_TARGET_DIR"] = default_cargo_target_dir(env_snapshot)
    env_snapshot.setdefault("TMPDIR", str(Path.home() / ".cache" / "cadiotmp"))
    env_snapshot["NEXTEST_HIDE_PROGRESS_BAR"] = "1"
    env_snapshot["NEXTEST_NO_TESTS"] = "fail"
    resolved_nextest = use_nextest if use_nextest is not None else has_nextest_on_path(env_snapshot.get("PATH", ""))

    plan = build_execution_plan(
        journeys,
        plat=plat,
        use_nextest=resolved_nextest,
        profile=profile,
        gpu_available=gpu_available,
        env=env_snapshot,
        offline=offline,
    )
    if dry_run:
        return {"dry_run": True, "plan": plan}

    Path(env_snapshot["TMPDIR"]).mkdir(parents=True, exist_ok=True)
    total_start = time.monotonic()
    build_start = time.monotonic()
    artifacts: dict[str, str] = {}

    for step in plan["builds"]:
        print(f"==> build [{step['id']}]: {step['command']} {' '.join(step['args'])}", file=sys.stderr)
        res = invoke(
            step["command"],
            step["args"],
            cwd=step["cwd"],
            env=env_snapshot,
            timeout_sec=DEFAULT_BUILD_TIMEOUT_SEC,
        )
        if res.get("status") != 0:
            detail = (res.get("stderr") or "").strip()[-600:]
            raise RuntimeError(f"build step {step['id']!r} failed (exit {res.get('status')}): {detail}")
        artifacts[step["id"]] = extract_cargo_executable(
            res.get("stdout", ""),
            step["target_name"],
            expect_test=bool(step.get("expect_test", False)),
        )
        print(f"    built: {artifacts[step['id']]}", file=sys.stderr)
    build_duration_ms = int(round((time.monotonic() - build_start) * 1000))

    tmp_root = Path(tempfile.mkdtemp(prefix="cadio-golden-e2e-"))
    placeholders = {
        "<PREBUILT_BLEND_LAB>": artifacts.get("blend-lab-bin", ""),
        "<PREBUILT_CADIO>": artifacts.get("cadio-bin", ""),
        "<TMP_DIR>": str(tmp_root),
    }
    journey_results: list[dict[str, Any]] = []

    try:
        for journey in plan["journeys"]:
            j_start = time.monotonic()
            check_results: list[dict[str, Any]] = []
            journey_failed = False
            journey_error: str | None = None
            total_executed = 0

            print(
                f"\n==> Journey {journey['journey']}: {journey['name']} ({journey['os_scope']})",
                file=sys.stderr,
            )
            for check in journey["checks"]:
                if not check["runnable"]:
                    print(f"    [os-scoped-skip] {check['id']}: {check['skip_reason']}", file=sys.stderr)
                    check_results.append(
                        {
                            "id": check["id"],
                            "status": "os_scoped_skip",
                            "executed_count": 0,
                            "duration_ms": 0,
                            "os_scope": check["os_scope"],
                            "reason": check["skip_reason"],
                        }
                    )
                    continue

                resolved_args = [_substitute_placeholders(a, placeholders) for a in check["args"]]
                check_env = dict(env_snapshot)
                for k, v in (check.get("env") or {}).items():
                    substituted = _substitute_placeholders(v, placeholders)
                    if k in ("CADIO_DATA_HOME", "CADIO_AGENT_DIR"):
                        Path(substituted).mkdir(parents=True, exist_ok=True)
                    check_env[k] = substituted

                c_start = time.monotonic()
                print(
                    f"    -> {check['id']}: {check['command']} {' '.join(resolved_args)}",
                    file=sys.stderr,
                )
                res = invoke(
                    check["command"],
                    resolved_args,
                    cwd=str(ROOT),
                    env=check_env,
                    timeout_sec=DEFAULT_CHECK_TIMEOUT_SEC,
                )
                c_duration_ms = int(round((time.monotonic() - c_start) * 1000))
                stdout = res.get("stdout", "")
                stderr = res.get("stderr", "")

                executed_count, parse_error = parse_check_executed_count(
                    check["kind"],
                    stdout,
                    stderr,
                    use_nextest=resolved_nextest,
                )

                if res.get("status") != 0:
                    journey_failed = True
                    reason = (
                        f"check {check['id']!r} timed out"
                        if res.get("timed_out")
                        else f"check {check['id']!r} exited with status {res.get('status')}"
                    )
                    journey_error = reason
                    check_results.append(
                        {
                            "id": check["id"],
                            "status": "failed",
                            "executed_count": executed_count,
                            "duration_ms": c_duration_ms,
                            "os_scope": check["os_scope"],
                            "error": reason,
                        }
                    )
                    tail = f"{stdout}\n{stderr}".strip()[-1200:]
                    if tail:
                        print(tail, file=sys.stderr)
                    print(f"    FAIL {check['id']} ({reason}, {c_duration_ms}ms)", file=sys.stderr)
                    break

                if parse_error is not None:
                    journey_failed = True
                    journey_error = f"check {check['id']!r}: {parse_error}"
                    check_results.append(
                        {
                            "id": check["id"],
                            "status": "failed",
                            "executed_count": executed_count,
                            "duration_ms": c_duration_ms,
                            "os_scope": check["os_scope"],
                            "error": journey_error,
                        }
                    )
                    print(f"    FAIL {check['id']}: {parse_error}", file=sys.stderr)
                    break

                if executed_count < 1:
                    journey_failed = True
                    journey_error = f"zero-work guard: check {check['id']!r} executed 0 tests/checks"
                    check_results.append(
                        {
                            "id": check["id"],
                            "status": "failed",
                            "executed_count": 0,
                            "duration_ms": c_duration_ms,
                            "os_scope": check["os_scope"],
                            "error": journey_error,
                        }
                    )
                    print(f"    FAIL {check['id']}: zero tests/checks executed", file=sys.stderr)
                    break

                total_executed += executed_count
                check_results.append(
                    {
                        "id": check["id"],
                        "status": "passed",
                        "executed_count": executed_count,
                        "duration_ms": c_duration_ms,
                        "os_scope": check["os_scope"],
                    }
                )
                print(
                    f"    ok {check['id']} ({executed_count} executed, {c_duration_ms / 1000.0:.2f}s)",
                    file=sys.stderr,
                )

            raw_journey: dict[str, Any] = {
                "journey": journey["journey"],
                "name": journey["name"],
                "status": "failed" if journey_failed else "passed",
                "executed_count": total_executed,
                "duration_ms": int(round((time.monotonic() - j_start) * 1000)),
                "os_scope": journey["os_scope"],
                "checks": check_results,
            }
            if journey_error:
                raw_journey["error"] = journey_error
            journey_results.append(evaluate_zero_work_guard(raw_journey))
    finally:
        shutil.rmtree(tmp_root, ignore_errors=True)

    passed = bool(journey_results) and all(r["status"] == "passed" for r in journey_results)
    receipt = {
        "schema_version": 1,
        "kind": "cadio-e2e-receipt",
        "revision": _git_revision(invoke),
        "platform": plan["platform"],
        "arch": platform.machine(),
        "profile": profile,
        "use_nextest": resolved_nextest,
        "passed": passed,
        "build_duration_ms": build_duration_ms,
        "total_duration_ms": int(round((time.monotonic() - total_start) * 1000)),
        "journeys": journey_results,
    }

    receipt_path.parent.mkdir(parents=True, exist_ok=True)
    tmp_receipt = receipt_path.with_name(f".{receipt_path.name}.{os.getpid()}.{secrets.token_hex(6)}.tmp")
    try:
        tmp_receipt.write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf-8")
        tmp_receipt.replace(receipt_path)
    except Exception:
        tmp_receipt.unlink(missing_ok=True)
        raise
    return receipt


def parse_cli_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Unified Cadio Golden User Journeys (C1-C6) deterministic E2E runner."
    )
    parser.add_argument(
        "--journey",
        action="append",
        default=None,
        help="Comma-separated or repeated journey IDs to run (subset of C1..C6; default: all).",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Print the build and execution plan JSON without compiling or running checks.",
    )
    parser.add_argument(
        "--receipt-out",
        "--receipt",
        dest="receipt_out",
        type=Path,
        default=DEFAULT_RECEIPT_PATH,
        help="Output path for the structured JSON E2E receipt.",
    )
    parser.add_argument(
        "--platform",
        default=None,
        help="Override host platform for plan/scope selection (darwin, linux, win32).",
    )
    parser.add_argument(
        "--profile",
        choices=("ci", "dev"),
        default="ci",
        help="Cargo profile for workspace builds and tests (default: ci).",
    )
    parser.add_argument(
        "--gpu-available",
        choices=("auto", "true", "false"),
        default="auto",
        help="Override GPU/display availability for C5 native desktop checks.",
    )
    parser.add_argument(
        "--online",
        action="store_true",
        help="Allow online Cargo resolution instead of passing --offline.",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    try:
        args = parse_cli_args(argv)
        journeys = parse_journey_filter(args.journey)
        receipt_path = (
            args.receipt_out if args.receipt_out.is_absolute() else (ROOT / args.receipt_out)
        )
        result = run_golden_e2e(
            journeys=journeys,
            dry_run=args.dry_run,
            receipt_path=receipt_path,
            plat=args.platform,
            profile=args.profile,
            gpu_available=args.gpu_available,
            offline=not args.online,
        )
    except (ValueError, RuntimeError, OSError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    print(json.dumps(result, indent=2))
    if not args.dry_run and not result.get("passed"):
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

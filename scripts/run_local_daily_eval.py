#!/usr/bin/env python3
"""Local Mac / Mac mini launchd daily Eval driver for Cadio.

Evaluates the latest rolling `beta` release candidate locally using Alan's `/mnt/llm`
bridge (avoiding public-repo self-hosted runner exposure and GitHub LLM API secrets),
persists the verified exact-SHA Eval Receipt locally, uploads `eval-receipt-<sha>.json`
to the rolling `beta` GitHub Release, and dispatches `promote-stable.yml`.

Defaults to primary `chatgpt-main` (`gpt-6.3-astra`) with automatic fail-closed fallback
to `vertex-main` (`gemini-4-neon`, `reasoning_effort=medium`) strictly when the primary
account hits quota / rate-limit / 429 / cooldown / credit exhaustion / unavailability
(never on genuine geometry/STEP redlines, deterministic substrate failures, or modeling
regressions).

Python 3 stdlib-only (zero third-party dependencies). Fail-closed on every precondition.
"""

from __future__ import annotations

import argparse
from contextlib import contextmanager
from datetime import datetime, timezone
import errno
import fcntl
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import posixpath
import re
import subprocess
import sys
import tarfile
import tempfile
import time
import tomllib
from typing import Any, Iterator

DEFAULT_REPO = "thinksmart-systems/cadio"
DEFAULT_ACCOUNT = "chatgpt-main"
DEFAULT_MODEL = "gpt-6.3-astra"
DEFAULT_FALLBACK_ACCOUNT = "vertex-main"
DEFAULT_FALLBACK_MODEL = "gemini-4-neon"
DEFAULT_FALLBACK_REASONING_EFFORT = "medium"
DEFAULT_MAX_BUDGET_USD = 15.0
DEFAULT_MIN_PASS_RATE = 0.90
DEFAULT_MAX_REGRESSION_DELTA = 0.05
DEFAULT_PROMOTE_WORKFLOW = "promote-stable.yml"
DEFAULT_STATE_DIR = Path.home() / ".local" / "state" / "thinksmart-daily-eval" / "cadio"

REPO_RE = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$")
SHA40_RE = re.compile(r"^[0-9a-f]{40}$")
SHA64_RE = re.compile(r"^[0-9a-f]{64}$")
DIGEST_SHA256_RE = re.compile(r"^sha256:([0-9a-f]{64})$")
STRICT_SEMVER_RE = re.compile(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$")
BETA_SEMVER_RE = re.compile(
    r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)-beta\.((?:0|[1-9]\d*)(?:\.(?:0|[1-9]\d*))?)$"
)
CHECKSUM_LINE_RE = re.compile(r"^([0-9a-f]{64})  (\S+)$")

GIT_OVERRIDE_ENV_VARS: tuple[str, ...] = (
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_PREFIX",
)

SCORECARD_STRIP_ENV_VARS: tuple[str, ...] = (
    "CADIO_EVAL_RUNNER",
    "CADIO_EVAL_LIVE",
    "CADIO_EVAL_API_KEY",
    "CADIO_EVAL_MODEL",
    "CADIO_EVAL_REASONING_EFFORT",
    "OPENAI_API_KEY",
    "OPENAI_BASE_URL",
    "CANDIDATE_SHA",
)

SUPPORTED_TARGETS: dict[str, dict[str, str]] = {
    "aarch64-apple-darwin": {
        "ext": ".zip",
        "binary_rel": "Cadio.app/Contents/MacOS/cadio",
    },
    "x86_64-unknown-linux-gnu": {
        "ext": ".tar.gz",
        "binary_rel": "Cadio/bin/cadio",
    },
}

# Product / deterministic hard redlines that MUST NEVER trigger fallback to a secondary account.
PRODUCT_REDLINE_CODES: frozenset[str] = frozenset(
    {
        "geometry_corruption",
        "step_corruption",
        "confinement_breach",
        "process_hang",
        "ci_not_green",
        "sha_mismatch",
    }
)

QUOTA_FALLBACK_PATTERNS: tuple[tuple[str, re.Pattern[str]], ...] = (
    (
        "http_429",
        re.compile(
            r"\bhttp(?:\s+error)?\s*429\b|\bstatus(?:\s+code)?[:=\s]+429\b|\b429\s+too\s+many\s+requests\b",
            re.IGNORECASE,
        ),
    ),
    (
        "rate_limit",
        re.compile(
            r"stream_error:(?:rate_limit|usage_limit)|\brate[-_ ]?limit(?:ed|ing|s)?\b|\btoo\s+many\s+requests\b",
            re.IGNORECASE,
        ),
    ),
    (
        "quota_exhausted",
        re.compile(
            r"\binsufficient[-_ ]?quota\b|\bquota[-_ ]?(?:exceeded|exhausted|depleted|limit)\b"
            r"|\bresource[-_ ]?exhausted\b|\busage\s+limit\s+reached\b",
            re.IGNORECASE,
        ),
    ),
    (
        "cooldown",
        re.compile(r"\bcooldown\b|\bcool[-_ ]?down\b", re.IGNORECASE),
    ),
    (
        "credit_exhausted",
        re.compile(
            r"stream_error:credit_exhausted|\b(?:insufficient|exhausted|depleted|out\s+of)\s+credits?\b"
            r"|\bcredits?\s+(?:exhausted|depleted|limit|balance\s+is\s+too\s+low)\b"
            r"|\bbilling[-_ ]?hard[-_ ]?limit\b",
            re.IGNORECASE,
        ),
    ),
    (
        "llmfs_rejected",
        re.compile(r"\bllmfs\s+generation\s+rejected\b", re.IGNORECASE),
    ),
    (
        "ap_no_access",
        re.compile(r"\baP\s+error:\s*(?:no_access|noaccess)\b", re.IGNORECASE),
    ),
    (
        "account_unavailable",
        re.compile(
            r"\baccount\b[^\n]{0,60}\b(?:unavailable|not\s+found|expired|revoked|unconfigured|disabled|missing)\b"
            r"|\baP\s+error:\s*(?:not_found|notfound)\b",
            re.IGNORECASE,
        ),
    ),
)

UNAVAILABLE_CREDENTIAL_VALUES: frozenset[str] = frozenset(
    {"unset", "missing", "unconfigured", "expired", "revoked", "invalid", "disabled"}
)
EXHAUSTED_QUOTA_VALUES: frozenset[str] = frozenset(
    {"exhausted", "exceeded", "depleted", "rate_limited", "rate-limited", "cooldown", "blocked"}
)
QUOTA_COOLDOWN_KINDS: frozenset[str] = frozenset(
    {"rate_limited", "quota_window_exhausted", "credit_exhausted"}
)
AUTH_FAILURE_PATTERN = re.compile(
    r"\bauth_failed\b|stream_error:(?:authentication|unauthenticated|forbidden|permission_denied)"
    r"|\bhttp(?:\s+error)?\s*(?:401|403)\b|\bstatus(?:\s+code)?[:=\s]+(?:401|403)\b"
    r"|\binvalid_grant\b|\binvalid_api_key\b",
    re.IGNORECASE,
)


class LocalEvalError(RuntimeError):
    """Raised when any fail-closed precondition, download, build, or verification fails."""


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def atomic_write_bytes(path: Path, data: bytes) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(prefix=f".{path.name}.", suffix=".tmp", dir=str(path.parent))
    tmp_path = Path(tmp_name)
    try:
        with os.fdopen(fd, "wb") as handle:
            handle.write(data)
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(tmp_path, path)
    except Exception:
        try:
            tmp_path.unlink(missing_ok=True)
        except OSError:
            pass
        raise


def sanitized_env(
    base_env: dict[str, str] | None = None,
    *,
    strip_keys: tuple[str, ...] = GIT_OVERRIDE_ENV_VARS,
    extra: dict[str, str] | None = None,
) -> dict[str, str]:
    src = os.environ if base_env is None else base_env
    cleaned = {k: v for k, v in src.items() if k not in strip_keys}
    if extra:
        cleaned.update(extra)
    return cleaned


def run_cmd(
    argv: list[str],
    *,
    cwd: Path | None = None,
    env: dict[str, str] | None = None,
    check: bool = True,
    timeout: float | None = None,
) -> subprocess.CompletedProcess[str]:
    try:
        proc = subprocess.run(
            argv,
            cwd=str(cwd) if cwd is not None else None,
            env=env,
            capture_output=True,
            text=True,
            timeout=timeout,
            check=False,
        )
    except FileNotFoundError as exc:
        raise LocalEvalError(f"Required executable not found: {argv[0]}") from exc
    except subprocess.TimeoutExpired as exc:
        raise LocalEvalError(f"Command timed out after {timeout}s: {' '.join(argv)}") from exc
    if check and proc.returncode != 0:
        detail = (proc.stderr or proc.stdout or f"exit {proc.returncode}").strip()
        raise LocalEvalError(f"Command failed ({proc.returncode}): {' '.join(argv)}: {detail}")
    return proc


@contextmanager
def acquire_state_lock(state_dir: Path) -> Iterator[Path]:
    """Acquire a non-blocking exclusive advisory lock in state_dir (fail closed on contention)."""
    state_dir.mkdir(parents=True, exist_ok=True)
    lock_path = state_dir / "daily-eval.lock"
    fd = os.open(str(lock_path), os.O_CREAT | os.O_RDWR, 0o600)
    try:
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError as exc:
            if exc.errno in (errno.EACCES, errno.EAGAIN, errno.EWOULDBLOCK):
                raise LocalEvalError(
                    f"Another local daily eval instance is already running (lock busy: {lock_path})"
                ) from exc
            raise LocalEvalError(f"Failed to lock {lock_path}: {exc}") from exc
        payload = json.dumps(
            {
                "pid": os.getpid(),
                "acquired_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
            }
        )
        os.ftruncate(fd, 0)
        os.lseek(fd, 0, os.SEEK_SET)
        os.write(fd, (payload + "\n").encode("utf-8"))
        os.fsync(fd)
        yield lock_path
    finally:
        try:
            fcntl.flock(fd, fcntl.LOCK_UN)
        except OSError:
            pass
        try:
            os.close(fd)
        except OSError:
            pass


def resolve_host_target_triple(
    system_name: str | None = None,
    machine_name: str | None = None,
) -> str:
    sys_norm = (platform.system() if system_name is None else system_name).strip().lower()
    mach_norm = (platform.machine() if machine_name is None else machine_name).strip().lower()
    if sys_norm == "darwin" and mach_norm in ("arm64", "aarch64"):
        return "aarch64-apple-darwin"
    if sys_norm == "linux" and mach_norm in ("x86_64", "amd64"):
        return "x86_64-unknown-linux-gnu"
    raise LocalEvalError(
        f"Unsupported host platform for Cadio local daily eval: {sys_norm}/{mach_norm} "
        f"(supported: darwin/arm64, linux/x86_64)"
    )


def _is_not_found_error(stderr: str) -> bool:
    lowered = stderr.lower()
    return (
        "http 404" in lowered
        or "release not found" in lowered
        or ("not found" in lowered and "404" in lowered)
    )


def _is_finite_number(value: Any) -> bool:
    return isinstance(value, (int, float)) and not isinstance(value, bool) and math.isfinite(value)


def _match_quota_pattern(text: str) -> str | None:
    if not text or not text.strip():
        return None
    for code, pattern in QUOTA_FALLBACK_PATTERNS:
        if pattern.search(text):
            return code
    return None


def inspect_alan_account_row_fallback_reason(
    row: dict[str, Any],
    *,
    now_unix: float | None = None,
) -> str | None:
    """Inspect a single structured `alan account list --json` row for exhaustion/cooldown."""
    now = time.time() if now_unix is None else float(now_unix)

    # Note: `credential == "none"` is valid for no-auth custom endpoints; only reject unset/invalid.
    credential = str(row.get("credential") or "").strip().lower()
    if credential in UNAVAILABLE_CREDENTIAL_VALUES:
        return f"preflight:account_unavailable:credential={credential}"

    cooldown = row.get("cooldown")
    if isinstance(cooldown, dict):
        until_unix = cooldown.get("until_unix")
        kind = str(cooldown.get("kind") or "").strip().lower()
        if (
            _is_finite_number(until_unix)
            and float(until_unix) > now
            and kind in QUOTA_COOLDOWN_KINDS
        ):
            return f"preflight:cooldown:{kind}:until_unix={int(until_unix)}"

    quota = row.get("quota")
    if isinstance(quota, dict):
        availability = str(quota.get("availability") or "").strip().lower()
        if availability in EXHAUSTED_QUOTA_VALUES:
            return f"preflight:quota_exhausted:availability={availability}"

        balance = quota.get("balance")
        if isinstance(balance, dict) and str(balance.get("kind") or "").strip().lower() == "reported":
            amount = balance.get("amount")
            if _is_finite_number(amount) and float(amount) <= 0.0:
                return f"preflight:credit_exhausted:balance={amount}"

        windows = quota.get("windows")
        if isinstance(windows, list):
            for win in windows:
                if not isinstance(win, dict):
                    continue
                resets_at = win.get("resets_at_unix")
                if _is_finite_number(resets_at) and float(resets_at) <= now:
                    continue
                win_id = str(win.get("id") or "window").strip() or "window"
                remaining = win.get("remaining")
                if _is_finite_number(remaining) and float(remaining) <= 0.0:
                    return f"preflight:quota_exhausted:window={win_id}"
                limit = win.get("limit")
                used = win.get("used")
                if (
                    remaining is None
                    and _is_finite_number(limit)
                    and float(limit) > 0.0
                    and _is_finite_number(used)
                    and float(used) >= float(limit)
                ):
                    return f"preflight:quota_exhausted:window={win_id}"

    return None


def inspect_alan_account_row_blocking_cooldown_reason(
    row: dict[str, Any],
    *,
    now_unix: float | None = None,
) -> str | None:
    """Return a fail-closed reason when a row has an active non-quota cooldown (e.g. auth_failed)."""
    now = time.time() if now_unix is None else float(now_unix)
    cooldown = row.get("cooldown")
    if not isinstance(cooldown, dict):
        return None
    until_unix = cooldown.get("until_unix")
    if not (_is_finite_number(until_unix) and float(until_unix) > now):
        return None
    kind = str(cooldown.get("kind") or "").strip().lower()
    if kind in QUOTA_COOLDOWN_KINDS:
        return None
    kind_label = kind or "unknown"
    return f"preflight:non_quota_cooldown:{kind_label}:until_unix={int(until_unix)}"


def _query_alan_account_rows(
    *,
    env: dict[str, str],
) -> dict[str, dict[str, Any]] | None:
    try:
        proc = subprocess.run(
            ["alan", "account", "list", "--json"],
            env=env,
            capture_output=True,
            text=True,
            timeout=10.0,
            check=False,
        )
    except (FileNotFoundError, subprocess.TimeoutExpired, OSError):
        return None
    if proc.returncode != 0:
        return None

    try:
        parsed = json.loads(proc.stdout)
    except json.JSONDecodeError:
        return None
    if not isinstance(parsed, list):
        return None

    rows_by_id: dict[str, dict[str, Any]] = {}
    for item in parsed:
        if isinstance(item, dict) and isinstance(item.get("id"), str) and item["id"].strip():
            rows_by_id[item["id"].strip()] = item
    return rows_by_id or None


def detect_primary_account_preflight_blocking_reason(
    account: str,
    *,
    env: dict[str, str],
    now_unix: float | None = None,
) -> str | None:
    """Best-effort upfront check via `alan account list --json` for active non-quota cooldowns.

    Returns a non-empty fail-closed reason when the primary account has an active cooldown outside
    `QUOTA_COOLDOWN_KINDS` (e.g. `auth_failed`, `upstream_unavailable`, or missing/unknown kind).
    """
    rows_by_id = _query_alan_account_rows(env=env)
    if not rows_by_id or account not in rows_by_id:
        return None
    return inspect_alan_account_row_blocking_cooldown_reason(rows_by_id[account], now_unix=now_unix)


def detect_primary_account_preflight_fallback_reason(
    account: str,
    *,
    env: dict[str, str],
    now_unix: float | None = None,
) -> str | None:
    """Best-effort upfront check via `alan account list --json` for cooldown/exhausted/unavailable account.

    Returns a non-empty fallback reason only when `alan account list --json` affirmatively shows
    the primary account is missing, has unset/invalid credentials, has an active cooldown, or has
    exhausted quota/balance/windows. If `alan` is unavailable or returns unrecognized/non-JSON
    output, returns None so the primary attempt proceeds normally.
    """
    rows_by_id = _query_alan_account_rows(env=env)
    if not rows_by_id:
        return None
    if account not in rows_by_id:
        return f"preflight:account_unavailable:not_listed({account})"

    return inspect_alan_account_row_fallback_reason(rows_by_id[account], now_unix=now_unix)


def _classify_failed_agent_bench_task_quota_reason(task: dict[str, Any]) -> str | None:
    """Require EVERY failed benchmark case in a slice (not merely the aggregate) to be quota-only."""
    fr = task.get("failure_reason")
    if isinstance(fr, str) and AUTH_FAILURE_PATTERN.search(fr):
        return None
    failed_cases = task.get("failed_cases")
    if failed_cases is not None:
        if not isinstance(failed_cases, list) or not failed_cases:
            return None
        matched_reasons: list[str] = []
        for case in failed_cases:
            if not isinstance(case, dict):
                return None
            if case.get("has_non_error_failure") is True:
                return None
            bad_checks = case.get("bad_checks")
            if isinstance(bad_checks, list) and len(bad_checks) > 0:
                return None
            errors = case.get("errors")
            if not isinstance(errors, list) or not errors:
                return None
            for err in errors:
                if not isinstance(err, str) or not err.strip():
                    return None
                if AUTH_FAILURE_PATTERN.search(err):
                    return None
                reason_code = _match_quota_pattern(err)
                if reason_code is None:
                    return None
                matched_reasons.append(reason_code)
        return next((r for r in matched_reasons if r != "ap_no_access"), matched_reasons[0]) if matched_reasons else None

    # No structured per-case breakdown: fail closed on aggregated multi-case slice strings
    # (which could mix a modeling failure and a 429), and only match top-level runtime errors.
    if not isinstance(fr, str) or not fr.strip():
        return None
    if fr.strip().startswith("agent-bench failures in "):
        return None
    return _match_quota_pattern(fr)


def classify_quota_fallback_reason(
    *,
    receipt: dict[str, Any] | None,
    stderr: str,
    stdout: str,
) -> str | None:
    """Fail-closed classifier deciding whether a failed primary Eval may fall back.

    Returns a short reason code ONLY when:
    1. Zero product/deterministic hard redlines fired (geometry/STEP/confinement/hang/CI/SHA).
    2. Zero deterministic non-`agent_bench` substrates failed.
    3. The primary run did NOT exceed `--max-budget-usd`.
    4. When a structured receipt with tasks exists, EVERY failed `agent_bench` task AND every
       failed benchmark case within each slice must individually carry a quota / rate-limit /
       429 / cooldown / credit / unavailable error (so mixed genuine modeling regressions + 429
       within or across slices NEVER fall back).
    5. Only when no structured task receipt was produced does stderr/stdout get inspected.
    """
    has_structured_tasks = False
    failed_agent_bench: list[dict[str, Any]] = []

    if isinstance(receipt, dict):
        # 1. Any product/deterministic hard redline strictly forbids fallback.
        for violation in receipt.get("hard_redline_violations") or []:
            if isinstance(violation, dict) and str(violation.get("code") or "") in PRODUCT_REDLINE_CODES:
                return None

        # 2. Budget exhaustion strictly forbids fallback (never double-spend).
        summary = receipt.get("summary")
        if isinstance(summary, dict) and summary.get("budget_exceeded") is True:
            return None
        for reason in receipt.get("failure_reasons") or []:
            if isinstance(reason, str) and reason.startswith("budget_exceeded:"):
                return None

        # 3. Inspect all structured task results.
        tasks = receipt.get("tasks")
        if isinstance(tasks, list) and len(tasks) > 0:
            has_structured_tasks = True
            for task in tasks:
                if not isinstance(task, dict):
                    return None
                for code in task.get("hard_redlines") or []:
                    if str(code) in PRODUCT_REDLINE_CODES:
                        return None
                if task.get("status") != "pass":
                    if task.get("substrate") != "agent_bench":
                        return None
                    failed_agent_bench.append(task)

    if has_structured_tasks:
        if not failed_agent_bench:
            return None
        matched_reasons: list[str] = []
        for task in failed_agent_bench:
            reason_code = _classify_failed_agent_bench_task_quota_reason(task)
            if reason_code is None:
                return None
            matched_reasons.append(reason_code)
        return next((r for r in matched_reasons if r != "ap_no_access"), matched_reasons[0])

    # No structured task receipt was produced (e.g. scorecard aborted pre-catalog); check stderr/stdout.
    if AUTH_FAILURE_PATTERN.search(stderr) or (receipt is None and AUTH_FAILURE_PATTERN.search(stdout[:4000])):
        return None
    stderr_reason = _match_quota_pattern(stderr)
    if stderr_reason is not None:
        return stderr_reason
    if receipt is None and stdout.strip():
        return _match_quota_pattern(stdout[:4000])
    return None


def _load_receipt_if_valid_json(path: Path) -> dict[str, Any] | None:
    if not path.is_file() or path.is_symlink():
        return None
    try:
        parsed = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return None
    return parsed if isinstance(parsed, dict) else None


def _extract_receipt_spend_usd(receipt: dict[str, Any] | None) -> float:
    if not isinstance(receipt, dict):
        return 0.0
    summary = receipt.get("summary")
    if not isinstance(summary, dict):
        return 0.0
    raw = summary.get("total_cost_usd")
    if isinstance(raw, (int, float)) and not isinstance(raw, bool) and math.isfinite(raw) and raw > 0:
        return float(raw)
    return 0.0


def fetch_rolling_beta_manifest(
    repo: str,
    download_dir: Path,
    *,
    env: dict[str, str],
) -> tuple[str, dict[str, Any]]:
    """Fetch and validate rolling beta release metadata and beta-v2.json (fallback beta.json)."""
    view_proc = run_cmd(
        [
            "gh",
            "release",
            "view",
            "beta",
            "--repo",
            repo,
            "--json",
            "tagName,isDraft,isPrerelease,targetCommitish,assets",
        ],
        env=env,
    )
    try:
        release_meta = json.loads(view_proc.stdout)
    except json.JSONDecodeError as exc:
        raise LocalEvalError(f"Invalid JSON from gh release view beta: {exc}") from exc
    if not isinstance(release_meta, dict):
        raise LocalEvalError("Rolling beta release metadata must be a JSON object")
    if (
        release_meta.get("tagName") != "beta"
        or release_meta.get("isDraft") is not False
        or release_meta.get("isPrerelease") is not True
    ):
        raise LocalEvalError(
            "Rolling beta release is missing, draft, or not marked prerelease "
            f"(tag={release_meta.get('tagName')!r}, draft={release_meta.get('isDraft')!r}, "
            f"prerelease={release_meta.get('isPrerelease')!r})"
        )

    raw_assets = release_meta.get("assets")
    if not isinstance(raw_assets, list):
        raise LocalEvalError("Rolling beta release metadata missing assets list")
    assets_by_name: dict[str, dict[str, Any]] = {}
    for item in raw_assets:
        if not isinstance(item, dict) or not isinstance(item.get("name"), str):
            continue
        state = item.get("state")
        if state is not None and state != "uploaded":
            continue
        assets_by_name[item["name"]] = item

    if "beta-v2.json" in assets_by_name:
        manifest_name = "beta-v2.json"
    elif "beta.json" in assets_by_name:
        manifest_name = "beta.json"
    else:
        raise LocalEvalError(
            "Rolling beta release contains neither uploaded beta-v2.json nor beta.json"
        )

    download_dir.mkdir(parents=True, exist_ok=True)
    run_cmd(
        [
            "gh",
            "release",
            "download",
            "beta",
            "--repo",
            repo,
            "--dir",
            str(download_dir),
            "--pattern",
            manifest_name,
            "--clobber",
        ],
        env=env,
    )
    manifest_path = download_dir / manifest_name
    if not manifest_path.is_file() or manifest_path.is_symlink():
        raise LocalEvalError(f"Downloaded rolling manifest missing or non-regular: {manifest_path}")

    raw_digest = assets_by_name[manifest_name].get("digest")
    if isinstance(raw_digest, str) and raw_digest.strip():
        digest_match = DIGEST_SHA256_RE.fullmatch(raw_digest.strip())
        if not digest_match:
            raise LocalEvalError(f"Invalid GitHub Release digest for {manifest_name}: {raw_digest!r}")
        actual_sha = sha256_file(manifest_path)
        if actual_sha != digest_match.group(1):
            raise LocalEvalError(
                f"Downloaded {manifest_name} SHA-256 ({actual_sha}) != "
                f"GitHub Release asset digest ({digest_match.group(1)})"
            )

    try:
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        raise LocalEvalError(f"Invalid JSON in {manifest_name}: {exc}") from exc
    if not isinstance(manifest, dict):
        raise LocalEvalError(f"{manifest_name} must be a JSON object")

    schema_version = manifest.get("schema_version")
    if isinstance(schema_version, bool) or schema_version != 1:
        raise LocalEvalError(f"Unsupported {manifest_name} schema_version: {schema_version!r}")
    if manifest.get("product") != "cadio" or manifest.get("channel") != "beta":
        raise LocalEvalError(
            f"Unexpected {manifest_name} identity: product={manifest.get('product')!r}, "
            f"channel={manifest.get('channel')!r}"
        )
    if manifest.get("channel_neutral") is False:
        raise LocalEvalError(
            f"Rolling {manifest_name} ({manifest.get('version')!r}) is marked channel_neutral=false; "
            "refusing to evaluate or promote transition beta"
        )

    beta_version = str(manifest.get("version") or "").strip()
    if not BETA_SEMVER_RE.fullmatch(beta_version):
        raise LocalEvalError(f"Invalid beta version in {manifest_name}: {beta_version!r}")
    target_sha = str(manifest.get("target_sha") or "").strip().lower()
    if not SHA40_RE.fullmatch(target_sha):
        raise LocalEvalError(f"Invalid 40-char target_sha in {manifest_name}: {target_sha!r}")

    manifest["version"] = beta_version
    manifest["target_sha"] = target_sha
    return manifest_name, manifest


def fetch_latest_stable_release(
    repo: str,
    download_dir: Path,
    *,
    env: dict[str, str],
) -> tuple[str | None, str | None]:
    """Query GitHub releases/latest for (stable_version, stable_sha), handling 404 cleanly."""
    proc = run_cmd(
        ["gh", "api", f"repos/{repo}/releases/latest"],
        env=env,
        check=False,
    )
    if proc.returncode != 0:
        if _is_not_found_error(proc.stderr or proc.stdout):
            return None, None
        detail = (proc.stderr or proc.stdout or f"exit {proc.returncode}").strip()
        raise LocalEvalError(f"Failed to query latest stable release: {detail}")

    try:
        latest = json.loads(proc.stdout)
    except json.JSONDecodeError as exc:
        raise LocalEvalError(f"Invalid JSON from releases/latest: {exc}") from exc
    if not isinstance(latest, dict):
        raise LocalEvalError("releases/latest response must be a JSON object")

    stable_tag = str(latest.get("tag_name") or "").strip()
    if not stable_tag:
        raise LocalEvalError("releases/latest missing tag_name")
    stable_version = stable_tag[1:] if stable_tag.startswith("v") else stable_tag
    if not STRICT_SEMVER_RE.fullmatch(stable_version):
        raise LocalEvalError(f"Unexpected latest stable release tag: {stable_tag!r}")

    stable_sha: str | None = None
    stable_dir = download_dir / "stable"
    stable_dir.mkdir(parents=True, exist_ok=True)
    dl_latest = run_cmd(
        [
            "gh",
            "release",
            "download",
            stable_tag,
            "--repo",
            repo,
            "--dir",
            str(stable_dir),
            "--pattern",
            "latest.json",
            "--clobber",
        ],
        env=env,
        check=False,
    )
    latest_json_path = stable_dir / "latest.json"
    if dl_latest.returncode == 0 and latest_json_path.is_file() and not latest_json_path.is_symlink():
        try:
            latest_manifest = json.loads(latest_json_path.read_text(encoding="utf-8"))
        except json.JSONDecodeError as exc:
            raise LocalEvalError(f"Invalid JSON in {stable_tag}/latest.json: {exc}") from exc
        if isinstance(latest_manifest, dict):
            raw_sha = str(latest_manifest.get("target_sha") or "").strip().lower()
            if SHA40_RE.fullmatch(raw_sha):
                stable_sha = raw_sha

    if stable_sha is None:
        commit_proc = run_cmd(
            ["gh", "api", f"repos/{repo}/commits/{stable_tag}", "--jq", ".sha"],
            env=env,
            check=False,
        )
        if commit_proc.returncode == 0:
            candidate = commit_proc.stdout.strip().lower()
            if SHA40_RE.fullmatch(candidate):
                stable_sha = candidate

    if stable_sha is None:
        commitish = str(latest.get("target_commitish") or "").strip().lower()
        if SHA40_RE.fullmatch(commitish):
            stable_sha = commitish

    if stable_sha is None:
        raise LocalEvalError(f"Could not resolve 40-char commit SHA for latest stable release {stable_tag}")
    return stable_version, stable_sha


def verify_cross_os_ci_green(
    repo: str,
    target_sha: str,
    *,
    env: dict[str, str],
) -> dict[str, Any]:
    """Fail closed unless ci.yml has a completed successful push run on main for target_sha."""
    proc = run_cmd(
        [
            "gh",
            "api",
            f"repos/{repo}/actions/workflows/ci.yml/runs?head_sha={target_sha}&event=push&per_page=100",
        ],
        env=env,
    )
    try:
        payload = json.loads(proc.stdout)
    except json.JSONDecodeError as exc:
        raise LocalEvalError(f"Invalid JSON from ci.yml runs API: {exc}") from exc
    runs = payload.get("workflow_runs") if isinstance(payload, dict) else None
    if not isinstance(runs, list):
        raise LocalEvalError("ci.yml runs API response missing workflow_runs list")

    for run in runs:
        if not isinstance(run, dict):
            continue
        if (
            str(run.get("head_sha") or "").strip().lower() == target_sha
            and run.get("head_branch") == "main"
            and run.get("event") == "push"
            and run.get("status") == "completed"
            and run.get("conclusion") == "success"
        ):
            return run

    raise LocalEvalError(
        f"Cross-OS CI (ci.yml) has no completed successful push run on main for candidate SHA {target_sha}"
    )


def ensure_commit_on_origin_main(
    repo_dir: Path,
    target_sha: str,
    *,
    env: dict[str, str],
) -> None:
    """Fetch origin/main in repo_dir without mutating checkout and verify target_sha is on origin/main."""
    if not repo_dir.is_dir():
        raise LocalEvalError(f"--repo-dir does not exist or is not a directory: {repo_dir}")
    run_cmd(["git", "-C", str(repo_dir), "rev-parse", "--git-dir"], env=env)
    run_cmd(["git", "-C", str(repo_dir), "fetch", "--no-tags", "origin", "main"], env=env)

    has_commit = run_cmd(
        ["git", "-C", str(repo_dir), "cat-file", "-t", target_sha],
        env=env,
        check=False,
    )
    if has_commit.returncode != 0 or has_commit.stdout.strip() != "commit":
        run_cmd(["git", "-C", str(repo_dir), "fetch", "--no-tags", "origin", target_sha], env=env)
        verify_commit = run_cmd(
            ["git", "-C", str(repo_dir), "cat-file", "-t", target_sha],
            env=env,
        )
        if verify_commit.stdout.strip() != "commit":
            raise LocalEvalError(f"target_sha {target_sha} is not a git commit in {repo_dir}")

    ancestry = run_cmd(
        ["git", "-C", str(repo_dir), "merge-base", "--is-ancestor", target_sha, "origin/main"],
        env=env,
        check=False,
    )
    if ancestry.returncode != 0:
        raise LocalEvalError(
            f"Candidate SHA {target_sha} is not an ancestor of origin/main in {repo_dir}; "
            "refusing to build or execute untrusted revision"
        )


def read_cargo_version_at_sha(
    repo_dir: Path,
    target_sha: str,
    *,
    env: dict[str, str],
) -> str:
    proc = run_cmd(["git", "-C", str(repo_dir), "show", f"{target_sha}:Cargo.toml"], env=env)
    try:
        data = tomllib.loads(proc.stdout)
        version = str(data["workspace"]["package"]["version"]).strip()
    except (tomllib.TOMLDecodeError, KeyError, AttributeError, TypeError) as exc:
        raise LocalEvalError(f"Failed to read [workspace.package].version at {target_sha}: {exc}") from exc
    if not STRICT_SEMVER_RE.fullmatch(version):
        raise LocalEvalError(f"Cargo.toml version at {target_sha} is not strict SemVer: {version!r}")
    return version


def compute_next_stable_version(
    scorecard_script: Path,
    *,
    cargo_version: str,
    beta_version: str,
    stable_version: str | None,
    env: dict[str, str],
) -> tuple[str, str]:
    cmd = [
        sys.executable,
        str(scorecard_script),
        "next-version",
        "--cargo-version",
        cargo_version,
        "--beta-version",
        beta_version,
    ]
    if stable_version:
        cmd.extend(["--stable-version", stable_version])
    proc = run_cmd(cmd, env=env)
    try:
        parsed = json.loads(proc.stdout)
    except json.JSONDecodeError as exc:
        raise LocalEvalError(f"Invalid JSON from next-version: {exc}") from exc
    version = str(parsed.get("version") or "").strip()
    tag = str(parsed.get("tag") or "").strip()
    if not STRICT_SEMVER_RE.fullmatch(version) or tag != f"v{version}":
        raise LocalEvalError(f"Unexpected next-version output: {parsed!r}")
    return version, tag


def _parse_checksums(path: Path) -> dict[str, str]:
    if not path.is_file() or path.is_symlink():
        raise LocalEvalError(f"checksums.txt missing or non-regular: {path}")
    entries: dict[str, str] = {}
    for raw_line in path.read_text(encoding="utf-8").splitlines():
        line = raw_line.strip()
        if not line:
            continue
        match = CHECKSUM_LINE_RE.fullmatch(line)
        if not match or match.group(2) in entries:
            raise LocalEvalError(f"Invalid or duplicate checksums.txt line: {raw_line!r}")
        entries[match.group(2)] = match.group(1)
    if not entries:
        raise LocalEvalError("checksums.txt is empty")
    return entries


def _safe_extract_tar_gz(archive_path: Path, dest_dir: Path) -> None:
    dest_dir.mkdir(parents=True, exist_ok=True)
    dest_resolved = dest_dir.resolve()
    with tarfile.open(archive_path, mode="r:gz") as tf:
        members = tf.getmembers()
        if not members:
            raise LocalEvalError(f"Empty tarball archive: {archive_path.name}")
        for member in members:
            name = member.name
            if not name or "\0" in name or "\\" in name or name.startswith("/"):
                raise LocalEvalError(f"Unsafe tar member path: {name!r}")
            normalized = posixpath.normpath(name)
            parts = [p for p in normalized.split("/") if p]
            if not parts or parts[0] != "Cadio" or ".." in parts:
                raise LocalEvalError(f"Unexpected tar member outside Cadio/: {name!r}")
            if member.issym() or member.islnk():
                link_target = member.linkname
                if not link_target or link_target.startswith("/") or ".." in link_target.split("/"):
                    raise LocalEvalError(f"Unsafe tar link target in {name!r}: {link_target!r}")
            elif not (member.isfile() or member.isdir()):
                raise LocalEvalError(f"Unsupported non-file/dir tar entry: {name!r}")
            out_path = (dest_resolved / normalized).resolve()
            if out_path != dest_resolved and dest_resolved not in out_path.parents:
                raise LocalEvalError(f"Tar member escapes destination root: {name!r}")
        try:
            tf.extractall(path=dest_dir, filter="data")
        except TypeError:
            tf.extractall(path=dest_dir)


def download_and_verify_beta_binary(
    *,
    repo: str,
    manifest: dict[str, Any],
    triple: str,
    work_dir: Path,
    env: dict[str, str],
) -> tuple[Path, str]:
    """Download immutable v<beta_version> archive, verify SHA-256 + codesign (macOS), extract binary."""
    if triple not in SUPPORTED_TARGETS:
        raise LocalEvalError(f"Unsupported target triple: {triple!r}")
    beta_version = manifest["version"]
    targets = manifest.get("targets")
    if not isinstance(targets, dict) or triple not in targets or not isinstance(targets[triple], dict):
        raise LocalEvalError(f"Beta manifest missing target metadata for {triple}")

    target_meta = targets[triple]
    ext = SUPPORTED_TARGETS[triple]["ext"]
    archive_name = f"cadio-{beta_version}-{triple}{ext}"
    expected_url = f"https://github.com/{repo}/releases/download/v{beta_version}/{archive_name}"
    actual_url = str(target_meta.get("url") or "").strip()
    if actual_url != expected_url:
        raise LocalEvalError(
            f"Beta manifest URL mismatch for {triple}: expected {expected_url!r}, got {actual_url!r}"
        )
    expected_sha256 = str(target_meta.get("sha256") or "").strip().lower()
    if not SHA64_RE.fullmatch(expected_sha256):
        raise LocalEvalError(f"Beta manifest invalid sha256 for {triple}: {expected_sha256!r}")
    if triple == "aarch64-apple-darwin" and target_meta.get("notarized") is not True:
        raise LocalEvalError("macOS beta archive must declare notarized=true")

    dl_dir = work_dir / "download"
    app_dir = work_dir / "app"
    dl_dir.mkdir(parents=True, exist_ok=True)
    app_dir.mkdir(parents=True, exist_ok=True)

    beta_tag = f"v{beta_version}"
    run_cmd(
        [
            "gh",
            "release",
            "download",
            beta_tag,
            "--repo",
            repo,
            "--dir",
            str(dl_dir),
            "--pattern",
            archive_name,
            "--pattern",
            "checksums.txt",
            "--clobber",
        ],
        env=env,
    )

    archive_path = dl_dir / archive_name
    if not archive_path.is_file() or archive_path.is_symlink():
        raise LocalEvalError(f"Downloaded beta archive missing or non-regular: {archive_path}")
    actual_sha256 = sha256_file(archive_path)
    if actual_sha256 != expected_sha256:
        raise LocalEvalError(
            f"Downloaded {archive_name} SHA-256 ({actual_sha256}) != "
            f"beta manifest SHA-256 ({expected_sha256})"
        )

    checksums = _parse_checksums(dl_dir / "checksums.txt")
    if checksums.get(archive_name) != expected_sha256:
        raise LocalEvalError(
            f"checksums.txt SHA-256 for {archive_name} ({checksums.get(archive_name)!r}) != "
            f"beta manifest SHA-256 ({expected_sha256})"
        )

    if triple == "aarch64-apple-darwin":
        run_cmd(["ditto", "-x", "-k", str(archive_path), str(app_dir)], env=env)
        app_bundle = app_dir / "Cadio.app"
        if not app_bundle.is_dir():
            raise LocalEvalError(f"Extracted macOS archive missing Cadio.app in {app_dir}")
        run_cmd(
            ["codesign", "--verify", "--deep", "--strict", "--verbose=2", str(app_bundle)],
            env=env,
        )
    else:
        _safe_extract_tar_gz(archive_path, app_dir)

    binary_path = app_dir / SUPPORTED_TARGETS[triple]["binary_rel"]
    if not binary_path.is_file() or binary_path.is_symlink() or not os.access(binary_path, os.X_OK):
        raise LocalEvalError(f"Extracted cadio binary missing or non-executable: {binary_path}")
    return binary_path, actual_sha256


@contextmanager
def ephemeral_detached_worktree(
    repo_dir: Path,
    target_sha: str,
    worktree_path: Path,
    *,
    env: dict[str, str],
) -> Iterator[Path]:
    """Create a detached worktree at target_sha and always clean it up on exit."""
    created = False
    try:
        run_cmd(
            [
                "git",
                "-C",
                str(repo_dir),
                "worktree",
                "add",
                "--detach",
                str(worktree_path),
                target_sha,
            ],
            env=env,
        )
        created = True
        yield worktree_path
    finally:
        if created or worktree_path.exists():
            run_cmd(
                [
                    "git",
                    "-C",
                    str(repo_dir),
                    "worktree",
                    "remove",
                    "--force",
                    str(worktree_path),
                ],
                env=env,
                check=False,
            )
            run_cmd(["git", "-C", str(repo_dir), "worktree", "prune"], env=env, check=False)


def build_exact_sha_blend_lab(
    worktree_dir: Path,
    cargo_target_dir: Path,
    *,
    env: dict[str, str],
) -> Path:
    cargo_target_dir.mkdir(parents=True, exist_ok=True)
    build_env = sanitized_env(env, extra={"CARGO_TARGET_DIR": str(cargo_target_dir)})
    run_cmd(
        [
            "cargo",
            "build",
            "--locked",
            "--profile",
            "ci",
            "-p",
            "cadio-kernel",
            "--example",
            "blend_lab",
        ],
        cwd=worktree_dir,
        env=build_env,
    )
    blend_lab = cargo_target_dir / "ci" / "examples" / "blend_lab"
    if not blend_lab.is_file() and (cargo_target_dir / "ci" / "examples" / "blend_lab.exe").is_file():
        blend_lab = cargo_target_dir / "ci" / "examples" / "blend_lab.exe"
    if not blend_lab.is_file() or blend_lab.is_symlink() or not os.access(blend_lab, os.X_OK):
        raise LocalEvalError(f"Built blend_lab binary missing or non-executable: {blend_lab}")
    return blend_lab


def find_verified_baseline_receipt(
    *,
    state_dir: Path,
    stable_sha: str | None,
    scorecard_script: Path,
    env: dict[str, str],
) -> Path | None:
    if not stable_sha:
        return None
    candidate = state_dir / "receipts" / f"eval-receipt-{stable_sha}.json"
    if not candidate.is_file() or candidate.is_symlink():
        return None
    probe = run_cmd(
        [
            sys.executable,
            str(scorecard_script),
            "verify-receipt",
            "--receipt",
            str(candidate),
            "--expected-sha",
            stable_sha,
        ],
        env=env,
        check=False,
    )
    if probe.returncode == 0:
        return candidate
    print(
        f"warning: ignoring unverified or non-passing local baseline receipt {candidate}",
        file=sys.stderr,
    )
    return None


def resolve_cargo_target_dir(repo_dir: Path, explicit: str, env: dict[str, str]) -> Path:
    if explicit.strip():
        return Path(explicit.strip()).expanduser().resolve()
    env_target = env.get("CARGO_TARGET_DIR", "").strip()
    if env_target:
        return Path(env_target).expanduser().resolve()
    return (repo_dir / "target").resolve()


def _invoke_scorecard_attempt(
    *,
    wt_dir: Path,
    wt_scorecard: Path,
    target_sha: str,
    extracted_binary: Path,
    beta_version: str,
    blend_lab_bin: Path | None,
    baseline_receipt: Path | None,
    max_budget_usd: float,
    min_pass_rate: float,
    max_regression_delta: float,
    trials: int,
    account: str,
    model: str,
    reasoning_effort: str,
    alan_ap_socket: str,
    dry_run: bool,
    attempt_dir: Path,
    receipt_filename: str,
    regression_filename: str,
    clean_env: dict[str, str],
) -> tuple[subprocess.CompletedProcess[str], Path, Path]:
    attempt_dir.mkdir(parents=True, exist_ok=True)
    tmp_receipt_path = attempt_dir / receipt_filename
    tmp_regression_path = attempt_dir / regression_filename

    scorecard_cmd = [
        sys.executable,
        str(wt_scorecard),
        "--candidate-sha",
        target_sha,
        "--binary",
        str(extracted_binary),
        "--beta-version",
        beta_version,
        "--ci-green",
        "true",
        "--max-budget-usd",
        str(round(float(max_budget_usd), 6)),
        "--min-pass-rate",
        str(min_pass_rate),
        "--max-regression-delta",
        str(max_regression_delta),
        "--model",
        model.strip(),
        "--trials",
        str(trials),
        "--receipt-out",
        str(tmp_receipt_path),
        "--regression-out",
        str(tmp_regression_path),
    ]
    if blend_lab_bin is not None:
        scorecard_cmd.extend(["--blend-lab-bin", str(blend_lab_bin)])
    if baseline_receipt is not None:
        scorecard_cmd.extend(["--baseline-receipt", str(baseline_receipt)])

    scorecard_extra_env: dict[str, str] = {
        "CADIO_EVAL_MODEL": model.strip(),
    }
    if dry_run:
        scorecard_cmd.append("--dry-run")
    else:
        scorecard_cmd.extend(
            [
                "--live",
                "--i-accept-live-api-spend",
                "--alan-account",
                account.strip(),
            ]
        )
        scorecard_extra_env["CADIO_EVAL_ALAN_ACCOUNT"] = account.strip()
        if alan_ap_socket.strip():
            scorecard_cmd.extend(["--alan-ap-socket", alan_ap_socket.strip()])
            scorecard_extra_env["ALAN_AP_SOCKET"] = alan_ap_socket.strip()
        if reasoning_effort.strip():
            scorecard_cmd.extend(["--reasoning-effort", reasoning_effort.strip()])
            scorecard_extra_env["CADIO_EVAL_REASONING_EFFORT"] = reasoning_effort.strip()

    scorecard_env = sanitized_env(
        clean_env,
        strip_keys=GIT_OVERRIDE_ENV_VARS + SCORECARD_STRIP_ENV_VARS,
        extra=scorecard_extra_env,
    )
    if not reasoning_effort.strip():
        scorecard_env.pop("CADIO_EVAL_REASONING_EFFORT", None)

    proc = run_cmd(scorecard_cmd, cwd=wt_dir, env=scorecard_env, check=False)
    return proc, tmp_receipt_path, tmp_regression_path


def run_local_daily_eval(
    *,
    repo: str,
    repo_dir: Path,
    account: str,
    model: str,
    reasoning_effort: str,
    fallback_account: str = DEFAULT_FALLBACK_ACCOUNT,
    fallback_model: str = DEFAULT_FALLBACK_MODEL,
    fallback_reasoning_effort: str = DEFAULT_FALLBACK_REASONING_EFFORT,
    alan_ap_socket: str = "",
    max_budget_usd: float = DEFAULT_MAX_BUDGET_USD,
    min_pass_rate: float = DEFAULT_MIN_PASS_RATE,
    max_regression_delta: float = DEFAULT_MAX_REGRESSION_DELTA,
    state_dir: Path = DEFAULT_STATE_DIR,
    cargo_target_dir_override: str = "",
    promote_workflow: str = DEFAULT_PROMOTE_WORKFLOW,
    trials: int = 1,
    dry_run: bool = False,
    force: bool = False,
    base_env: dict[str, str] | None = None,
) -> tuple[int, dict[str, Any]]:
    if not REPO_RE.fullmatch(repo):
        raise LocalEvalError(f"Invalid --repo slug (expected owner/repo): {repo!r}")
    if not math.isfinite(max_budget_usd) or max_budget_usd <= 0:
        raise LocalEvalError(f"--max-budget-usd must be > 0 (got {max_budget_usd!r})")
    if not math.isfinite(min_pass_rate) or min_pass_rate < 0 or min_pass_rate > 1:
        raise LocalEvalError(f"--min-pass-rate must be in [0, 1] (got {min_pass_rate!r})")
    if not math.isfinite(max_regression_delta) or max_regression_delta < 0 or max_regression_delta > 1:
        raise LocalEvalError(f"--max-regression-delta must be in [0, 1] (got {max_regression_delta!r})")
    if not dry_run and not account.strip():
        raise LocalEvalError("--account must not be empty for live local daily eval")
    if not model.strip():
        raise LocalEvalError("--model must not be empty")
    fallback_acct_norm = fallback_account.strip()
    fallback_model_norm = fallback_model.strip()
    fallback_effort_norm = fallback_reasoning_effort.strip()
    if fallback_acct_norm and not fallback_model_norm:
        raise LocalEvalError("--fallback-model must not be empty when --fallback-account is set")
    if trials < 1:
        raise LocalEvalError(f"--trials must be >= 1 (got {trials!r})")
    if not promote_workflow.strip() or "/" in promote_workflow or "\\" in promote_workflow:
        raise LocalEvalError(f"Invalid --promote-workflow filename: {promote_workflow!r}")

    fallback_enabled = bool(
        fallback_acct_norm
        and (
            fallback_acct_norm != account.strip()
            or fallback_model_norm != model.strip()
            or fallback_effort_norm != reasoning_effort.strip()
        )
    )

    clean_env = sanitized_env(base_env)
    resolved_repo_dir = repo_dir.expanduser().resolve()
    resolved_state_dir = state_dir.expanduser().resolve()
    receipts_dir = resolved_state_dir / "receipts"

    with acquire_state_lock(resolved_state_dir):
        with tempfile.TemporaryDirectory(prefix="cadio-local-daily-eval-") as raw_tmp:
            tmp_dir = Path(raw_tmp)

            # 1. Fetch rolling beta manifest and current Stable release.
            manifest_name, beta_manifest = fetch_rolling_beta_manifest(
                repo, tmp_dir / "rolling", env=clean_env
            )
            target_sha = beta_manifest["target_sha"]
            beta_version = beta_manifest["version"]
            stable_version, stable_sha = fetch_latest_stable_release(
                repo, tmp_dir / "rolling", env=clean_env
            )

            # 2. No-op short-circuit when Beta already matches Stable (unless --force).
            if not force and stable_sha and target_sha == stable_sha:
                return 0, {
                    "status": "noop",
                    "reason": "candidate_matches_stable",
                    "repo": repo,
                    "manifest_source": manifest_name,
                    "candidate_sha": target_sha,
                    "beta_version": beta_version,
                    "stable_sha": stable_sha,
                    "stable_version": stable_version,
                    "account": account.strip(),
                    "model": model.strip(),
                    "reasoning_effort": reasoning_effort.strip() or None,
                    "fallback_used": False,
                    "fallback_reason": None,
                    "dry_run": dry_run,
                    "uploaded": False,
                    "dispatched": False,
                }

            # 2b. Fail fast before CI/worktree/download/blend_lab/scorecard when the primary account
            #     has an active non-quota cooldown (e.g. auth_failed, upstream_unavailable).
            if not dry_run:
                blocking_reason = detect_primary_account_preflight_blocking_reason(
                    account.strip(), env=clean_env
                )
                if blocking_reason is not None:
                    print(
                        f"error: primary account '{account.strip()}' has active non-quota cooldown "
                        f"({blocking_reason}); failing fast without downloading/building or falling back",
                        file=sys.stderr,
                    )
                    return 1, {
                        "status": "preflight_failed",
                        "reason": blocking_reason,
                        "failure_reason": blocking_reason,
                        "repo": repo,
                        "manifest_source": manifest_name,
                        "candidate_sha": target_sha,
                        "beta_version": beta_version,
                        "stable_sha": stable_sha,
                        "stable_version": stable_version,
                        "account": account.strip(),
                        "model": model.strip(),
                        "reasoning_effort": reasoning_effort.strip() or None,
                        "primary_account": account.strip(),
                        "primary_model": model.strip(),
                        "fallback_used": False,
                        "fallback_reason": None,
                        "dry_run": False,
                        "uploaded": False,
                        "dispatched": False,
                    }

            # 3. Fail closed unless full cross-OS push CI on main passed on target_sha.
            ci_run = verify_cross_os_ci_green(repo, target_sha, env=clean_env)

            # 4. Fetch origin/main, verify target_sha ancestry, read Cargo.toml, compute next Stable SemVer.
            ensure_commit_on_origin_main(resolved_repo_dir, target_sha, env=clean_env)
            cargo_version = read_cargo_version_at_sha(resolved_repo_dir, target_sha, env=clean_env)

            # 5. Resolve host target triple BEFORE downloading archives (fail fast on unsupported hosts).
            triple = resolve_host_target_triple()
            wt_path = tmp_dir / "worktree"

            with ephemeral_detached_worktree(
                resolved_repo_dir, target_sha, wt_path, env=clean_env
            ) as wt_dir:
                wt_scorecard = wt_dir / "scripts" / "run_eval_scorecard.py"
                if not wt_scorecard.is_file() or wt_scorecard.is_symlink():
                    raise LocalEvalError(
                        f"Exact-SHA worktree missing scripts/run_eval_scorecard.py at {target_sha}"
                    )

                next_stable_version, next_stable_tag = compute_next_stable_version(
                    wt_scorecard,
                    cargo_version=cargo_version,
                    beta_version=beta_version,
                    stable_version=stable_version,
                    env=clean_env,
                )

                # Download & verify immutable v<beta_version> archive for this host platform.
                extracted_binary, archive_sha256 = download_and_verify_beta_binary(
                    repo=repo,
                    manifest=beta_manifest,
                    triple=triple,
                    work_dir=tmp_dir,
                    env=clean_env,
                )

                # 6. Build exact-SHA blend_lab (sharing warm CARGO_TARGET_DIR) and run scorecard.
                cargo_target_dir = resolve_cargo_target_dir(
                    resolved_repo_dir, cargo_target_dir_override, clean_env
                )
                blend_lab_bin: Path | None = None
                if not dry_run:
                    blend_lab_bin = build_exact_sha_blend_lab(
                        wt_dir, cargo_target_dir, env=clean_env
                    )

                baseline_receipt = find_verified_baseline_receipt(
                    state_dir=resolved_state_dir,
                    stable_sha=stable_sha,
                    scorecard_script=wt_scorecard,
                    env=clean_env,
                )

                receipt_filename = f"eval-receipt-{target_sha}.json"
                regression_filename = f"regression-candidates-{target_sha}.json"

                active_account = account.strip()
                active_model = model.strip()
                active_effort = reasoning_effort.strip()
                fallback_used = False
                fallback_reason: str | None = None

                preflight_reason: str | None = None
                if not dry_run and fallback_enabled:
                    preflight_reason = detect_primary_account_preflight_fallback_reason(
                        active_account, env=clean_env
                    )

                if preflight_reason is not None:
                    fallback_used = True
                    fallback_reason = preflight_reason
                    active_account = fallback_acct_norm
                    active_model = fallback_model_norm
                    active_effort = fallback_effort_norm
                    print(
                        f"info: primary account '{account.strip()}' unavailable/exhausted "
                        f"({preflight_reason}); switching directly to fallback "
                        f"'{active_account}' ({active_model}, reasoning_effort={active_effort or 'default'})",
                        file=sys.stderr,
                    )
                    scorecard_proc, tmp_receipt_path, tmp_regression_path = _invoke_scorecard_attempt(
                        wt_dir=wt_dir,
                        wt_scorecard=wt_scorecard,
                        target_sha=target_sha,
                        extracted_binary=extracted_binary,
                        beta_version=beta_version,
                        blend_lab_bin=blend_lab_bin,
                        baseline_receipt=baseline_receipt,
                        max_budget_usd=max_budget_usd,
                        min_pass_rate=min_pass_rate,
                        max_regression_delta=max_regression_delta,
                        trials=trials,
                        account=active_account,
                        model=active_model,
                        reasoning_effort=active_effort,
                        alan_ap_socket=alan_ap_socket,
                        dry_run=False,
                        attempt_dir=tmp_dir / "out" / "fallback",
                        receipt_filename=receipt_filename,
                        regression_filename=regression_filename,
                        clean_env=clean_env,
                    )
                else:
                    scorecard_proc, tmp_receipt_path, tmp_regression_path = _invoke_scorecard_attempt(
                        wt_dir=wt_dir,
                        wt_scorecard=wt_scorecard,
                        target_sha=target_sha,
                        extracted_binary=extracted_binary,
                        beta_version=beta_version,
                        blend_lab_bin=blend_lab_bin,
                        baseline_receipt=baseline_receipt,
                        max_budget_usd=max_budget_usd,
                        min_pass_rate=min_pass_rate,
                        max_regression_delta=max_regression_delta,
                        trials=trials,
                        account=active_account,
                        model=active_model,
                        reasoning_effort=active_effort,
                        alan_ap_socket=alan_ap_socket,
                        dry_run=dry_run,
                        attempt_dir=tmp_dir / "out" / "primary",
                        receipt_filename=receipt_filename,
                        regression_filename=regression_filename,
                        clean_env=clean_env,
                    )

                    if not dry_run and scorecard_proc.returncode != 0 and fallback_enabled:
                        primary_receipt = _load_receipt_if_valid_json(tmp_receipt_path)
                        quota_reason = classify_quota_fallback_reason(
                            receipt=primary_receipt,
                            stderr=scorecard_proc.stderr or "",
                            stdout=scorecard_proc.stdout or "",
                        )
                        # `aP error: no_access` is returned for both quota cooldowns AND non-quota
                        # states (disabled account, auth_failed, upstream_unavailable). Require
                        # affirmative postflight quota/cooldown confirmation before falling back.
                        if quota_reason == "ap_no_access":
                            postflight_reason = detect_primary_account_preflight_fallback_reason(
                                active_account, env=clean_env
                            )
                            quota_reason = postflight_reason
                        if quota_reason is not None:
                            primary_spend = _extract_receipt_spend_usd(primary_receipt)
                            remaining_budget = round(max_budget_usd - primary_spend, 6)
                            if remaining_budget > 0:
                                fallback_used = True
                                fallback_reason = quota_reason
                                active_account = fallback_acct_norm
                                active_model = fallback_model_norm
                                active_effort = fallback_effort_norm
                                print(
                                    f"info: primary account '{account.strip()}' hit {quota_reason}; "
                                    f"retrying Eval on fallback '{active_account}' ({active_model}, "
                                    f"reasoning_effort={active_effort or 'default'}, "
                                    f"remaining_budget_usd={remaining_budget})",
                                    file=sys.stderr,
                                )
                                scorecard_proc, tmp_receipt_path, tmp_regression_path = _invoke_scorecard_attempt(
                                    wt_dir=wt_dir,
                                    wt_scorecard=wt_scorecard,
                                    target_sha=target_sha,
                                    extracted_binary=extracted_binary,
                                    beta_version=beta_version,
                                    blend_lab_bin=blend_lab_bin,
                                    baseline_receipt=baseline_receipt,
                                    max_budget_usd=remaining_budget,
                                    min_pass_rate=min_pass_rate,
                                    max_regression_delta=max_regression_delta,
                                    trials=trials,
                                    account=active_account,
                                    model=active_model,
                                    reasoning_effort=active_effort,
                                    alan_ap_socket=alan_ap_socket,
                                    dry_run=False,
                                    attempt_dir=tmp_dir / "out" / "fallback",
                                    receipt_filename=receipt_filename,
                                    regression_filename=regression_filename,
                                    clean_env=clean_env,
                                )

                persisted_regression: Path | None = None
                if tmp_regression_path.is_file() and not tmp_regression_path.is_symlink():
                    persisted_regression = receipts_dir / regression_filename
                    atomic_write_bytes(persisted_regression, tmp_regression_path.read_bytes())

                if dry_run:
                    ok = scorecard_proc.returncode == 0
                    return (0 if ok else 1), {
                        "status": "dry_run" if ok else "dry_run_failed",
                        "repo": repo,
                        "manifest_source": manifest_name,
                        "candidate_sha": target_sha,
                        "beta_version": beta_version,
                        "stable_sha": stable_sha,
                        "stable_version": stable_version,
                        "next_stable_version": next_stable_version,
                        "next_stable_tag": next_stable_tag,
                        "ci_run_id": ci_run.get("id"),
                        "target_triple": triple,
                        "archive_sha256": archive_sha256,
                        "baseline_receipt": str(baseline_receipt) if baseline_receipt else None,
                        "account": active_account,
                        "model": active_model,
                        "reasoning_effort": active_effort or None,
                        "fallback_used": False,
                        "fallback_reason": None,
                        "dry_run": True,
                        "scorecard_exit_code": scorecard_proc.returncode,
                        "uploaded": False,
                        "dispatched": False,
                    }

                # 7. Verify receipt BEFORE writing the canonical passing file so failed re-runs
                #    never clobber a previously verified canonical receipt.
                has_tmp_receipt = tmp_receipt_path.is_file() and not tmp_receipt_path.is_symlink()
                failed_receipt_filename = f"eval-receipt-{target_sha}.failed.json"

                if scorecard_proc.returncode != 0 or not has_tmp_receipt:
                    failed_receipt_path: Path | None = None
                    if has_tmp_receipt:
                        failed_receipt_path = receipts_dir / failed_receipt_filename
                        atomic_write_bytes(failed_receipt_path, tmp_receipt_path.read_bytes())
                    return 1, {
                        "status": "eval_failed",
                        "repo": repo,
                        "manifest_source": manifest_name,
                        "candidate_sha": target_sha,
                        "beta_version": beta_version,
                        "stable_sha": stable_sha,
                        "stable_version": stable_version,
                        "next_stable_version": next_stable_version,
                        "next_stable_tag": next_stable_tag,
                        "ci_run_id": ci_run.get("id"),
                        "target_triple": triple,
                        "account": active_account,
                        "model": active_model,
                        "reasoning_effort": active_effort or None,
                        "primary_account": account.strip(),
                        "primary_model": model.strip(),
                        "fallback_used": fallback_used,
                        "fallback_reason": fallback_reason,
                        "scorecard_exit_code": scorecard_proc.returncode,
                        "receipt_path": str(failed_receipt_path) if failed_receipt_path else None,
                        "regression_path": str(persisted_regression) if persisted_regression else None,
                        "dry_run": False,
                        "uploaded": False,
                        "dispatched": False,
                    }

                verify_proc = run_cmd(
                    [
                        sys.executable,
                        str(wt_scorecard),
                        "verify-receipt",
                        "--receipt",
                        str(tmp_receipt_path),
                        "--expected-sha",
                        target_sha,
                        "--expected-beta-version",
                        beta_version,
                    ],
                    cwd=wt_dir,
                    env=clean_env,
                    check=False,
                )
                if verify_proc.returncode != 0:
                    failed_receipt_path = receipts_dir / failed_receipt_filename
                    atomic_write_bytes(failed_receipt_path, tmp_receipt_path.read_bytes())
                    detail = (verify_proc.stderr or verify_proc.stdout or f"exit {verify_proc.returncode}").strip()
                    raise LocalEvalError(
                        f"Output Eval Receipt failed verify-receipt (saved to {failed_receipt_path}): {detail}"
                    )

                persisted_receipt = receipts_dir / receipt_filename
                atomic_write_bytes(persisted_receipt, tmp_receipt_path.read_bytes())
                receipt_file_sha256 = sha256_file(persisted_receipt)

            # 8. Upload verified exact-SHA receipt to rolling beta Release & dispatch promote-stable.yml.
            run_cmd(
                [
                    "gh",
                    "release",
                    "upload",
                    "beta",
                    str(persisted_receipt),
                    "--repo",
                    repo,
                    "--clobber",
                ],
                env=clean_env,
            )

            run_cmd(
                [
                    "gh",
                    "workflow",
                    "run",
                    promote_workflow,
                    "--repo",
                    repo,
                    "--ref",
                    "main",
                    "-f",
                    f"version={next_stable_version}",
                    "-f",
                    f"source_beta_version={beta_version}",
                    "-f",
                    "dry_run=false",
                    "-f",
                    f"eval_receipt_release_asset={receipt_filename}",
                    "-f",
                    f"eval_receipt_sha256={receipt_file_sha256}",
                    "-f",
                    "require_eval_receipt=true",
                ],
                env=clean_env,
            )

            return 0, {
                "status": "promoted_dispatched",
                "repo": repo,
                "manifest_source": manifest_name,
                "candidate_sha": target_sha,
                "beta_version": beta_version,
                "stable_sha": stable_sha,
                "stable_version": stable_version,
                "next_stable_version": next_stable_version,
                "next_stable_tag": next_stable_tag,
                "ci_run_id": ci_run.get("id"),
                "target_triple": triple,
                "archive_sha256": archive_sha256,
                "baseline_receipt": str(baseline_receipt) if baseline_receipt else None,
                "account": active_account,
                "model": active_model,
                "reasoning_effort": active_effort or None,
                "primary_account": account.strip(),
                "primary_model": model.strip(),
                "fallback_used": fallback_used,
                "fallback_reason": fallback_reason,
                "receipt_asset": receipt_filename,
                "receipt_sha256": receipt_file_sha256,
                "receipt_path": str(persisted_receipt),
                "regression_path": str(persisted_regression) if persisted_regression else None,
                "dry_run": False,
                "uploaded": True,
                "dispatched": True,
            }


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", default=DEFAULT_REPO, help="GitHub repository slug (owner/repo).")
    parser.add_argument(
        "--repo-dir",
        type=Path,
        default=Path(__file__).resolve().parents[1],
        help="Local Cadio git checkout used to create an ephemeral detached worktree at target_sha.",
    )
    parser.add_argument(
        "--account",
        default=DEFAULT_ACCOUNT,
        help="Primary Alan /mnt/llm account name passed via CADIO_EVAL_ALAN_ACCOUNT.",
    )
    parser.add_argument(
        "--alan-ap-socket",
        default="",
        help="Optional Alan AP socket path override (defaults to ambient ALAN_AP_SOCKET or standard path).",
    )
    parser.add_argument("--model", default=DEFAULT_MODEL, help="Primary live Eval model name.")
    parser.add_argument(
        "--reasoning-effort",
        default="",
        help="Optional primary reasoning effort passed via CADIO_EVAL_REASONING_EFFORT.",
    )
    parser.add_argument(
        "--fallback-account",
        default=DEFAULT_FALLBACK_ACCOUNT,
        help="Fallback Alan /mnt/llm account used strictly on quota/429/cooldown/unavailable (pass '' to disable).",
    )
    parser.add_argument(
        "--fallback-model",
        default=DEFAULT_FALLBACK_MODEL,
        help="Fallback live Eval model name.",
    )
    parser.add_argument(
        "--fallback-reasoning-effort",
        default=DEFAULT_FALLBACK_REASONING_EFFORT,
        help="Fallback reasoning effort passed via CADIO_EVAL_REASONING_EFFORT.",
    )
    parser.add_argument(
        "--max-budget-usd",
        type=float,
        default=DEFAULT_MAX_BUDGET_USD,
        help="Hard LLM spend cap in USD.",
    )
    parser.add_argument(
        "--min-pass-rate",
        type=float,
        default=DEFAULT_MIN_PASS_RATE,
        help="Minimum required Eval pass rate (0..1).",
    )
    parser.add_argument(
        "--max-regression-delta",
        type=float,
        default=DEFAULT_MAX_REGRESSION_DELTA,
        help="Maximum allowed pass-rate regression relative to prior Stable baseline receipt.",
    )
    parser.add_argument(
        "--state-dir",
        type=Path,
        default=DEFAULT_STATE_DIR,
        help="Local state directory for lockfile and verified Eval receipts.",
    )
    parser.add_argument(
        "--cargo-target-dir",
        default="",
        help="Optional shared CARGO_TARGET_DIR for warm blend_lab builds (defaults to env or <repo-dir>/target).",
    )
    parser.add_argument(
        "--promote-workflow",
        default=DEFAULT_PROMOTE_WORKFLOW,
        help="Workflow filename to dispatch via gh workflow run on pass.",
    )
    parser.add_argument(
        "--trials",
        type=int,
        default=1,
        help="Live Eval trials per task forwarded to run_eval_scorecard.py.",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Run discovery, CI check, binary verification, and scorecard --dry-run with zero LLM spend, upload, or dispatch.",
    )
    parser.add_argument(
        "--force",
        action="store_true",
        help="Run Eval even when the rolling beta target_sha already matches the latest Stable release.",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    try:
        rc, summary = run_local_daily_eval(
            repo=args.repo,
            repo_dir=args.repo_dir,
            account=args.account,
            model=args.model,
            reasoning_effort=args.reasoning_effort,
            fallback_account=args.fallback_account,
            fallback_model=args.fallback_model,
            fallback_reasoning_effort=args.fallback_reasoning_effort,
            alan_ap_socket=args.alan_ap_socket,
            max_budget_usd=args.max_budget_usd,
            min_pass_rate=args.min_pass_rate,
            max_regression_delta=args.max_regression_delta,
            state_dir=args.state_dir,
            cargo_target_dir_override=args.cargo_target_dir,
            promote_workflow=args.promote_workflow,
            trials=args.trials,
            dry_run=args.dry_run,
            force=args.force,
        )
    except LocalEvalError as exc:
        print(json.dumps({"status": "error", "error": str(exc)}, indent=2))
        print(f"error: {exc}", file=sys.stderr)
        return 1
    print(json.dumps(summary, indent=2))
    return rc


if __name__ == "__main__":
    raise SystemExit(main())

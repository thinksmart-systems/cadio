#!/usr/bin/env python3
"""Local flagship heterogeneous blind review policy, tool-free `/mnt/llm` runner (Engine A), and schema v1 receipts."""

from __future__ import annotations

import argparse
import datetime as dt
import json
import math
import os
import re
import secrets
import subprocess
import sys
from pathlib import Path
from typing import Any, Callable

_SCRIPTS_DIR = str(Path(__file__).resolve().parent)
if _SCRIPTS_DIR not in sys.path:
    sys.path.insert(0, _SCRIPTS_DIR)

import eval_llmfs_bridge as llmfs_bridge  # noqa: E402

SCHEMA_VERSION = 1
MAX_REVIEW_ROUNDS = 2
DIFF_CONTEXT_LINES = 8
DEFAULT_LLMFS_MAX_TOKENS = 16384
DEFAULT_LLMFS_TIMEOUT_SECONDS = 180
DEFAULT_PRIMARY_ACCOUNT = "chatgpt-main"
DEFAULT_FALLBACK_ACCOUNT = "vertex-main"
DEFAULT_FALLBACK_MODEL = "gemini-4-neon"
DEFAULT_FALLBACK_REASONING_EFFORT = "medium"
VALID_REASONING_EFFORTS = ("low", "medium", "high", "xhigh")
VALID_ISOLATION_BACKENDS = frozenset({"llmfs-tool-free"})

DEFAULT_ACCOUNT_BY_FAMILY: dict[str, str] = {
    "openai": DEFAULT_PRIMARY_ACCOUNT,
    "gemini": DEFAULT_FALLBACK_ACCOUNT,
}
DEFAULT_FAMILY_BY_ACCOUNT: dict[str, str] = {
    DEFAULT_PRIMARY_ACCOUNT: "openai",
    DEFAULT_FALLBACK_ACCOUNT: "gemini",
}
DEFAULT_MODEL_BY_ACCOUNT: dict[str, str] = {
    DEFAULT_PRIMARY_ACCOUNT: "gpt-6.3-astra",
    DEFAULT_FALLBACK_ACCOUNT: DEFAULT_FALLBACK_MODEL,
}
QUOTA_ERROR_RE = re.compile(
    r"(?:stream_error:(?:rate_limit|usage_limit|credit_exhausted)|\b429\b|rate[-_ ]?limit|"
    r"too many requests|insufficient[_ ]quota|quota[-_ ]?(?:exceeded|window[-_ ]?exhausted)|"
    r"credit[-_ ]?exhausted|usage[-_ ]?limit)",
    re.IGNORECASE,
)
QUOTA_COOLDOWN_KINDS = frozenset({"rate_limited", "quota_window_exhausted", "credit_exhausted"})
LLMFS_REVIEW_SYSTEM_PROMPT = (
    "You are a strictly read-only heterogeneous code reviewer. You have zero tools and zero filesystem access. "
    "Inspect ONLY the unified diff provided in the user message and reply with a single JSON object matching the exact schema requested."
)

GOLDEN_JOURNEYS: dict[str, dict[str, str]] = {
    "C1": {
        "id": "C1",
        "name": "B-Rep kernel modeling, booleans & fillets",
        "entrypoint": "cadio-kernel / cadio-model tests + blend_lab",
        "contract": "Deterministic B-Rep evaluation using ordered collections (K0); exact geometry & explicit capability closure refusals.",
    },
    "C2": {
        "id": "C2",
        "name": "STEP exchange round-trip & corpus fidelity",
        "entrypoint": "cadio-exchange tests + STEP transfer suite",
        "contract": "Exact STEP import/export reporting preserved, approximated, unavailable, or unsupported entities without silent distortion.",
    },
    "C3": {
        "id": "C3",
        "name": "Agent Unix-socket typed commands & allow_paths confinement",
        "entrypoint": "cadio agent socket + just agent-demo",
        "contract": "Every action is typed over Unix socket; agent mutations emit patches; allow_paths confinement fails closed.",
    },
    "C4": {
        "id": "C4",
        "name": "Design DSL compile & evaluation determinism",
        "entrypoint": "just test-dsl + cadio-design",
        "contract": "Design Source lowers cleanly to Document Program; rules/checks emit deterministic measured findings.",
    },
    "C5": {
        "id": "C5",
        "name": "Headless NSH + wgpu desktop UI layering",
        "entrypoint": "just test-ui + ui-tokens/ui-type/ui-layering",
        "contract": "Zero windowing/GPU dependencies outside cadio-app; theme tokens and type scale invariants hold.",
    },
    "C6": {
        "id": "C6",
        "name": "Packaging, release integrity & CI zero-work invariants",
        "entrypoint": "just check + installer/release tests",
        "contract": "Zero-work guards fail closed on 0 executed tests; offline checks, architecture DAG, and source-size ratchets stay green.",
    },
}

DEFAULT_DESIGN_PRINCIPLES: tuple[str, ...] = (
    "Preserve K0 kernel determinism (BTreeMap/BTreeSet, no HashMap/HashSet in crate src, exact analytic geometry without silent approximation).",
    "Maintain strict crate-DAG and UI isolation (cadio-model/kernel/exchange/viewer/design free of cloud/windowing/GPU dependencies).",
    "Enforce fail-closed authority and verification boundaries (allow_paths confinement, zero prod unwrap/expect, zero-work test guards, linear fast-forward history).",
)

# Calibrated flagship reviewer allowlist (fast/lightweight/DeepSeek models intentionally excluded).
DEFAULT_FLAGSHIP_REVIEWERS: tuple[dict[str, str], ...] = (
    {"id": "gpt-6.3-astra", "family": "openai", "runner_hint": "codex"},
    {"id": "gpt-5.4", "family": "openai", "runner_hint": "codex"},
    {"id": "gpt-5.4-codex", "family": "openai", "runner_hint": "codex"},
    {"id": "gpt-5.3-codex", "family": "openai", "runner_hint": "codex"},
    {"id": "gpt-5.2-codex", "family": "openai", "runner_hint": "codex"},
    {"id": "gpt-5.2", "family": "openai", "runner_hint": "codex"},
    {"id": "gpt-5", "family": "openai", "runner_hint": "codex"},
    {"id": "o3", "family": "openai", "runner_hint": "codex"},
    {"id": "o3-pro", "family": "openai", "runner_hint": "codex"},
    {"id": "gemini-4-neon", "family": "gemini", "runner_hint": "gemini"},
    {"id": "gemini-3.1-pro", "family": "gemini", "runner_hint": "gemini"},
    {"id": "gemini-3-pro", "family": "gemini", "runner_hint": "gemini"},
    {"id": "gemini-2.5-pro", "family": "gemini", "runner_hint": "gemini"},
    {"id": "claude-opus-4-6", "family": "anthropic", "runner_hint": "claude"},
    {"id": "claude-opus-4.6", "family": "anthropic", "runner_hint": "claude"},
    {"id": "claude-opus-4-5", "family": "anthropic", "runner_hint": "claude"},
    {"id": "claude-opus-4.5", "family": "anthropic", "runner_hint": "claude"},
    {"id": "claude-opus-4-1", "family": "anthropic", "runner_hint": "claude"},
    {"id": "claude-opus-4", "family": "anthropic", "runner_hint": "claude"},
    {"id": "claude-sonnet-4-6", "family": "anthropic", "runner_hint": "claude"},
    {"id": "claude-sonnet-4.6", "family": "anthropic", "runner_hint": "claude"},
    {"id": "claude-sonnet-4-5", "family": "anthropic", "runner_hint": "claude"},
    {"id": "claude-sonnet-4.5", "family": "anthropic", "runner_hint": "claude"},
)

ROUTER_PREFIXES = frozenset({"openrouter", "litellm", "gateway", "bedrock"})
PROVIDER_PREFIX_FAMILIES: dict[str, str] = {
    "openai": "openai",
    "codex": "openai",
    "chatgpt": "openai",
    "google": "gemini",
    "vertex": "gemini",
    "google-vertex": "gemini",
    "google-ai": "gemini",
    "gemini": "gemini",
    "anthropic": "anthropic",
    "claude": "anthropic",
    "deepseek": "deepseek",
    "qwen": "qwen",
    "alibaba": "qwen",
    "meta": "meta",
    "meta-llama": "meta",
    "xai": "xai",
    "x-ai": "xai",
    "mistral": "mistral",
    "mistralai": "mistral",
    "moonshot": "moonshot",
    "moonshotai": "moonshot",
    "zhipu": "zhipu",
    "zai": "zhipu",
}
BASE_MODEL_FAMILY_PATTERNS: tuple[tuple[str, re.Pattern[str]], ...] = (
    ("openai", re.compile(r"^(?:gpt(?:[-._\d]|$)|codex(?:[-._\d]|$)|chatgpt(?:[-._\d]|$)|o[134](?:[-._]|$))")),
    ("gemini", re.compile(r"^(?:gemini(?:[-._\d]|$)|gemma(?:[-._\d]|$))")),
    ("anthropic", re.compile(r"^(?:anthropic\.)?claude(?:[-._\d]|$)")),
    ("deepseek", re.compile(r"^deepseek(?:[-._\d]|$)")),
    ("qwen", re.compile(r"^qwen(?:[-._\d]|$)")),
    ("meta", re.compile(r"^llama(?:[-._\d]|$)")),
    ("xai", re.compile(r"^grok(?:[-._\d]|$)")),
    ("mistral", re.compile(r"^(?:mistral|codestral|devstral|pixtral|ministral)(?:[-._\d]|$)")),
    ("moonshot", re.compile(r"^(?:kimi|moonshot)(?:[-._\d]|$)")),
    ("zhipu", re.compile(r"^glm(?:[-._\d]|$)")),
)
FORBIDDEN_PROMPT_KEYS = frozenset({
    "chatHistory",
    "chat_history",
    "builderChatHistory",
    "builder_chat_history",
    "builderHistory",
    "builder_history",
    "conversationHistory",
    "conversation_history",
    "transcript",
    "messages",
})
BLOCKER_SEVERITIES = frozenset({"blocker", "critical", "error", "high", "p0", "p1"})
NON_BLOCKING_SEVERITIES = frozenset({
    "note",
    "info",
    "suggestion",
    "nit",
    "low",
    "warning",
    "non-blocking",
    "non_blocking",
})
GIT_ENV_OVERRIDES = (
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_PREFIX",
)
HEX_SHA_RE = re.compile(r"^[0-9a-f]{7,64}$", re.IGNORECASE)


def _infer_base_family(base_id: str) -> str | None:
    for family, pattern in BASE_MODEL_FAMILY_PATTERNS:
        if pattern.match(base_id):
            return family
    return None


def parse_model_id(model_id: Any) -> dict[str, Any] | None:
    if not isinstance(model_id, str):
        return None
    raw = model_id.strip()
    if not raw:
        return None
    normalized = raw.lower()
    segments = [seg for seg in normalized.split("/") if seg]
    if not segments:
        return None

    idx = 0
    while idx < len(segments) - 1 and segments[idx] in ROUTER_PREFIXES:
        idx += 1
    remaining = segments[idx:]
    prefix: str | None = None
    prefix_family: str | None = None
    base_id = remaining[-1]
    if len(remaining) >= 2:
        prefix = remaining[0]
        prefix_family = PROVIDER_PREFIX_FAMILIES.get(prefix)
        base_id = "/".join(remaining[1:])
    if base_id.startswith("anthropic."):
        prefix = prefix or "anthropic"
        prefix_family = prefix_family or "anthropic"
        base_id = base_id[len("anthropic."):]
    # Strip optional effort suffix such as `@high` or `@medium` for base matching.
    base_clean = base_id.split("@", 1)[0]
    normalized_clean = normalized.split("@", 1)[0]
    base_family = _infer_base_family(base_clean)
    return {
        "raw": raw,
        "normalized": normalized_clean,
        "prefix": prefix,
        "prefix_family": prefix_family,
        "base_id": base_clean,
        "base_family": base_family,
        "conflict": bool(prefix_family and base_family and prefix_family != base_family),
    }


def _normalize_allowlist_entries(raw_input: Any, source_label: str = "allowlist") -> tuple[dict[str, str], ...]:
    if isinstance(raw_input, (list, tuple)):
        items = list(raw_input)
    elif isinstance(raw_input, dict):
        if "reviewers" in raw_input:
            if not isinstance(raw_input["reviewers"], list):
                raise ValueError(f'{source_label}: "reviewers" must be a list')
            items = raw_input["reviewers"]
        else:
            items = [
                {"id": k, "family": v} if isinstance(v, str) else {"id": k, **v}
                for k, v in raw_input.items()
            ]
    else:
        raise ValueError(f"{source_label}: expected a list or mapping of flagship reviewers")

    by_id: dict[str, dict[str, str]] = {}
    for item in items:
        if not isinstance(item, dict) or not isinstance(item.get("id"), str) or not item["id"].strip():
            raise ValueError(f"{source_label}: every flagship reviewer entry must have a non-empty string id")
        entry_id = item["id"].strip().lower()
        family_raw = item.get("family")
        family = family_raw.strip().lower() if isinstance(family_raw, str) and family_raw.strip() else None
        if not family:
            parsed = parse_model_id(entry_id)
            if not parsed or parsed["conflict"]:
                raise ValueError(f'{source_label}: reviewer "{item["id"]}" has an ambiguous or missing family')
            family = parsed["base_family"] or parsed["prefix_family"]
        if not family:
            raise ValueError(f'{source_label}: reviewer "{item["id"]}" must declare a model family')
        entry: dict[str, str] = {"id": entry_id, "family": family}
        hint = item.get("runner_hint") or item.get("runnerHint")
        if isinstance(hint, str) and hint.strip():
            entry["runner_hint"] = hint.strip()
        by_id[entry_id] = entry
    return tuple(by_id.values())


def _merge_allowlist_source(
    current: tuple[dict[str, str], ...], payload: Any, source_label: str
) -> tuple[dict[str, str], ...]:
    replace = False
    if isinstance(payload, dict) and "reviewers" in payload:
        replace = payload.get("replace") is True or payload.get("mode") == "replace"
    normalized = _normalize_allowlist_entries(payload, source_label)
    if replace:
        return normalized
    merged = {entry["id"]: entry for entry in current}
    for entry in normalized:
        merged[entry["id"]] = entry
    return tuple(merged.values())


def load_flagship_allowlist(
    config_path: str | None = None, env: dict[str, str] | None = None
) -> tuple[dict[str, str], ...]:
    environ = env if env is not None else os.environ
    effective_path = config_path or environ.get("CADIO_BLIND_REVIEW_ALLOWLIST_PATH", "")
    env_json = environ.get("CADIO_BLIND_REVIEW_ALLOWLIST", "")
    if not effective_path and not env_json:
        return DEFAULT_FLAGSHIP_REVIEWERS

    allowlist = DEFAULT_FLAGSHIP_REVIEWERS
    if effective_path:
        try:
            payload = json.loads(Path(effective_path).read_text(encoding="utf-8"))
            allowlist = _merge_allowlist_source(allowlist, payload, effective_path)
        except Exception as exc:
            raise ValueError(f"failed to load flagship allowlist from {effective_path}: {exc}") from exc
    if env_json:
        try:
            payload = json.loads(env_json)
            allowlist = _merge_allowlist_source(allowlist, payload, "CADIO_BLIND_REVIEW_ALLOWLIST")
        except Exception as exc:
            raise ValueError(f"failed to parse CADIO_BLIND_REVIEW_ALLOWLIST JSON: {exc}") from exc
    return allowlist


def _effective_allowlist(allowlist: Any, env: dict[str, str] | None = None) -> tuple[dict[str, str], ...]:
    if allowlist is None:
        return load_flagship_allowlist(env=env)
    return _normalize_allowlist_entries(allowlist)


def _lookup_flagship_entry(model_id: str, allowlist: tuple[dict[str, str], ...]) -> dict[str, str] | None:
    parsed = parse_model_id(model_id)
    if not parsed or parsed["conflict"]:
        return None
    for entry in allowlist:
        if entry["id"] == parsed["normalized"]:
            return entry
    for entry in allowlist:
        if entry["id"] == parsed["base_id"]:
            if not parsed["prefix"] or (parsed["prefix_family"] and parsed["prefix_family"] == entry["family"]):
                return entry
    return None


def resolve_model_family(model_id: str, allowlist: Any = None) -> str | None:
    parsed = parse_model_id(model_id)
    if not parsed or parsed["conflict"]:
        return None
    entry = _lookup_flagship_entry(model_id, _effective_allowlist(allowlist))
    if entry:
        return entry["family"]
    return parsed["base_family"] or (parsed["prefix_family"] if parsed["prefix"] else None)


def validate_reviewer_policy(
    builder_model: str, reviewer_model: str, allowlist: Any = None
) -> dict[str, Any]:
    effective = _effective_allowlist(allowlist)
    errors: list[str] = []
    builder_text = builder_model.strip() if isinstance(builder_model, str) else ""
    reviewer_text = reviewer_model.strip() if isinstance(reviewer_model, str) else ""

    if not builder_text:
        errors.append("builder_model must be a non-empty model identifier")
    if not reviewer_text:
        errors.append("reviewer_model must be a non-empty model identifier")

    builder_family = resolve_model_family(builder_text, effective) if builder_text else None
    reviewer_entry = _lookup_flagship_entry(reviewer_text, effective) if reviewer_text else None
    reviewer_flagship = reviewer_entry is not None
    reviewer_family = (
        reviewer_entry["family"]
        if reviewer_entry
        else (resolve_model_family(reviewer_text, effective) if reviewer_text else None)
    )

    if builder_text and not builder_family:
        errors.append(f'unknown builder model family for "{builder_text}" (fail-closed)')
    if reviewer_text and not reviewer_flagship:
        errors.append(
            f'reviewer model "{reviewer_text}" is not in the flagship reviewer allowlist (no downgrade allowed)'
        )
    if reviewer_text and not reviewer_family:
        errors.append(f'unknown reviewer model family for "{reviewer_text}" (fail-closed)')
    if builder_family and reviewer_family and builder_family == reviewer_family:
        errors.append(
            f'same-family review forbidden: builder "{builder_text}" ({builder_family}) and '
            f'reviewer "{reviewer_text}" ({reviewer_family}) share family "{builder_family}"'
        )

    return {
        "ok": len(errors) == 0,
        "errors": errors,
        "builder_model": builder_text,
        "builder_family": builder_family,
        "reviewer_model": reviewer_entry["id"] if reviewer_entry else reviewer_text,
        "reviewer_family": reviewer_family,
        "reviewer_flagship": reviewer_flagship,
        "reviewer_entry": reviewer_entry,
    }


def select_flagship_reviewer(
    builder_model: str, allowlist: Any = None, preferred_family: str | None = None
) -> dict[str, str]:
    effective = _effective_allowlist(allowlist)
    builder_text = builder_model.strip() if isinstance(builder_model, str) else ""
    if not builder_text:
        raise ValueError("builder_model is required to auto-select a flagship reviewer")
    builder_family = resolve_model_family(builder_text, effective)
    if not builder_family:
        raise ValueError(f'cannot auto-select reviewer: unknown builder model family for "{builder_text}"')
    preferred = preferred_family.strip().lower() if isinstance(preferred_family, str) and preferred_family.strip() else None
    if preferred and preferred == builder_family:
        raise ValueError(f'preferred reviewer family "{preferred}" matches builder family "{builder_family}"')
    for entry in effective:
        if entry["family"] != builder_family and (not preferred or entry["family"] == preferred):
            policy = validate_reviewer_policy(builder_text, entry["id"], effective)
            if not policy["ok"]:
                raise ValueError(f'auto-selected reviewer failed policy: {"; ".join(policy["errors"])}')
            return entry
    raise ValueError(f'no eligible heterogeneous flagship reviewer found for builder "{builder_text}" ({builder_family})')


def is_blocking_finding(finding: Any) -> bool:
    if not isinstance(finding, dict):
        return True
    if finding.get("blocking") is True or finding.get("blocker") is True:
        return True
    severity = str(finding.get("severity", "")).strip().lower()
    if severity in BLOCKER_SEVERITIES:
        return True
    if finding.get("blocking") is False and severity in NON_BLOCKING_SEVERITIES:
        return False
    if severity in NON_BLOCKING_SEVERITIES and finding.get("blocking") is None:
        return False
    return True


def is_resolved_finding(finding: Any) -> bool:
    if not isinstance(finding, dict):
        return False
    if finding.get("resolved") is True:
        return True
    status = str(finding.get("status", "")).strip().lower()
    return status in ("resolved", "fixed")


def find_unresolved_blockers(findings: Any) -> list[dict[str, Any]]:
    if not isinstance(findings, list):
        return [{"severity": "blocker", "description": "invalid findings payload"}]
    return [f for f in findings if is_blocking_finding(f) and not is_resolved_finding(f)]


def normalize_journeys(journeys: str | list[str] | tuple[str, ...] | None) -> list[str]:
    if not journeys:
        return list(GOLDEN_JOURNEYS.keys())
    if isinstance(journeys, str):
        raw = [part.strip().upper() for part in journeys.split(",") if part.strip()]
    else:
        raw = [str(item).strip().upper() for item in journeys if str(item).strip()]
    seen: list[str] = []
    for item in raw:
        if item not in GOLDEN_JOURNEYS:
            raise ValueError(f'unknown Golden User Journey "{item}" (expected one of {", ".join(GOLDEN_JOURNEYS)})')
        if item not in seen:
            seen.append(item)
    return seen or list(GOLDEN_JOURNEYS.keys())


def build_blind_review_prompt(
    *,
    diff: str,
    goal: str,
    design_principles: list[str] | tuple[str, ...] | None = None,
    journeys: str | list[str] | tuple[str, ...] | None = None,
    round_num: int = 1,
    max_rounds: int = MAX_REVIEW_ROUNDS,
    previous_findings: list[dict[str, Any]] | None = None,
    **extra: Any,
) -> str:
    leaked = [k for k in extra if k in FORBIDDEN_PROMPT_KEYS and extra[k] is not None]
    if leaked:
        raise ValueError(
            f'blind review violation: builder chat history is strictly excluded (forbidden field(s): {", ".join(leaked)})'
        )
    if not isinstance(diff, str) or not diff.strip():
        raise ValueError("blind review prompt requires a non-empty diff")
    if not isinstance(goal, str) or not goal.strip():
        raise ValueError("blind review prompt requires a non-empty task goal")
    if not isinstance(round_num, int) or round_num < 1 or round_num > max_rounds:
        raise ValueError(f"invalid review round {round_num}/{max_rounds}")

    principles = list(design_principles) if design_principles else list(DEFAULT_DESIGN_PRINCIPLES)
    journey_ids = normalize_journeys(journeys)
    journey_lines = [
        f"- {GOLDEN_JOURNEYS[jid]['id']} ({GOLDEN_JOURNEYS[jid]['name']}): {GOLDEN_JOURNEYS[jid]['contract']}"
        for jid in journey_ids
    ]
    lines = [
        f"# Independent Blind Code Review (Round {round_num}/{max_rounds}, Read-Only)",
        "",
        "You are an independent flagship reviewer auditing a candidate Cadio diff.",
        "You have NO access to the builder's conversation history or repository write permissions.",
        "Only report blockers that are concrete, reproducible defects in this diff (no speculative style nits).",
        "",
        "## Task Goal",
        goal.strip(),
        "",
        "## Design Principles",
        *[f"- {p}" for p in principles],
        "",
        "## Golden User Journeys (C1-C6)",
        *journey_lines,
        "",
    ]
    if previous_findings:
        lines.extend([
            "## Prior Round Blockers To Re-Verify",
            json.dumps(previous_findings, indent=2),
            "",
        ])
    lines.extend([
        "## Candidate Diff (-U8)",
        "```diff",
        diff.rstrip("\n"),
        "```",
        "",
        "## Required Output Contract",
        'Return ONLY a single JSON object: {"decision":"approve"|"reject","summary":"...","findings":[{"id":"F1","severity":"blocker"|"note","blocking":true|false,"location":"path:line","description":"...","repro":"..."}]}',
    ])
    return "\n".join(lines) + "\n"


def _extract_balanced_json_objects(text: str) -> list[str]:
    candidates: list[str] = []
    depth = 0
    start = -1
    in_string = False
    escaped = False
    for idx, ch in enumerate(text):
        if in_string:
            if escaped:
                escaped = False
            elif ch == "\\":
                escaped = True
            elif ch == '"':
                in_string = False
            continue
        if ch == '"':
            in_string = True
            continue
        if ch == "{":
            if depth == 0:
                start = idx
            depth += 1
        elif ch == "}" and depth > 0:
            depth -= 1
            if depth == 0 and start >= 0:
                candidates.append(text[start : idx + 1])
                start = -1
    return candidates


def parse_runner_verdict(output: str) -> dict[str, Any]:
    if not isinstance(output, str) or not output.strip():
        raise ValueError("runner produced empty output (fail-closed)")
    trimmed = output.strip()
    parsed: Any = None
    try:
        parsed = json.loads(trimmed)
    except json.JSONDecodeError:
        blocks = [m.group(1).strip() for m in re.finditer(r"```(?:json)?\s*([\s\S]*?)```", trimmed, re.IGNORECASE)]
        blocks.extend(_extract_balanced_json_objects(trimmed))
        for block in reversed(blocks):
            try:
                candidate = json.loads(block)
                if isinstance(candidate, dict) and isinstance(candidate.get("decision"), str):
                    parsed = candidate
                    break
            except json.JSONDecodeError:
                continue

    if not isinstance(parsed, dict):
        raise ValueError("runner output did not contain a valid JSON verdict object (fail-closed)")
    decision = parsed.get("decision", "").strip().lower() if isinstance(parsed.get("decision"), str) else ""
    if decision not in ("approve", "reject"):
        raise ValueError(f'runner verdict decision must be "approve" or "reject" (got {parsed.get("decision")!r})')
    findings = parsed.get("findings", [])
    if not isinstance(findings, list) or any(not isinstance(item, dict) for item in findings):
        raise ValueError("runner verdict findings must be a list of objects")
    summary = parsed.get("summary", "").strip() if isinstance(parsed.get("summary"), str) else ""
    return {"decision": decision, "summary": summary, "findings": findings}


def verify_blind_review_receipt(
    receipt: Any, expected_head_sha: str, allowlist: Any = None
) -> dict[str, Any]:
    errors: list[str] = []
    if not isinstance(receipt, dict):
        return {"ok": False, "errors": ["receipt must be a JSON object"], "receipt": None}
    if receipt.get("schema_version") != SCHEMA_VERSION:
        errors.append(f"schema_version must be {SCHEMA_VERSION} (got {receipt.get('schema_version')!r})")

    head_sha = receipt.get("head_sha")
    if not isinstance(head_sha, str) or not HEX_SHA_RE.match(head_sha):
        errors.append("receipt head_sha must be a valid hex git SHA")
    elif not isinstance(expected_head_sha, str) or not HEX_SHA_RE.match(expected_head_sha):
        errors.append("expected_head_sha must be a valid hex git SHA")
    elif head_sha.lower() != expected_head_sha.lower():
        errors.append(f"receipt head_sha ({head_sha}) does not match candidate head ({expected_head_sha})")

    base_sha = receipt.get("base_sha")
    if not isinstance(base_sha, str) or not HEX_SHA_RE.match(base_sha):
        errors.append("receipt base_sha must be a valid hex git SHA")

    if receipt.get("decision") != "approve":
        errors.append(f'receipt decision must be "approve" (got {receipt.get("decision")!r})')

    rounds = receipt.get("rounds")
    if not isinstance(rounds, int) or isinstance(rounds, bool) or rounds < 1 or rounds > MAX_REVIEW_ROUNDS:
        errors.append(f"receipt rounds must be an integer between 1 and {MAX_REVIEW_ROUNDS} (got {rounds!r})")

    if receipt.get("reviewer_flagship") is not True:
        errors.append("receipt reviewer_flagship must be true")

    isolation = receipt.get("isolation")
    if not isinstance(isolation, dict):
        errors.append("receipt isolation metadata is required")
    else:
        if isolation.get("mode") != "ro":
            errors.append(f'receipt isolation.mode must be "ro" (got {isolation.get("mode")!r})')
        if isolation.get("backend") not in VALID_ISOLATION_BACKENDS:
            errors.append(
                f"receipt isolation.backend must be one of {sorted(VALID_ISOLATION_BACKENDS)} "
                f"(got {isolation.get('backend')!r})"
            )

    policy = validate_reviewer_policy(
        receipt.get("builder_model", ""),
        receipt.get("reviewer_model", ""),
        allowlist=allowlist,
    )
    if not policy["ok"]:
        errors.extend(policy["errors"])
    else:
        if receipt.get("builder_family") != policy["builder_family"]:
            errors.append(
                f"receipt builder_family ({receipt.get('builder_family')!r}) does not match resolved family ({policy['builder_family']!r})"
            )
        if receipt.get("reviewer_family") != policy["reviewer_family"]:
            errors.append(
                f"receipt reviewer_family ({receipt.get('reviewer_family')!r}) does not match resolved family ({policy['reviewer_family']!r})"
            )

    blockers = find_unresolved_blockers(receipt.get("findings", []))
    if blockers:
        errors.append(f"receipt contains {len(blockers)} unresolved blocking finding(s)")

    return {"ok": len(errors) == 0, "errors": errors, "receipt": receipt}


def _clean_git_env(base_env: dict[str, str] | None = None) -> dict[str, str]:
    env = dict(base_env if base_env is not None else os.environ)
    for key in GIT_ENV_OVERRIDES:
        env.pop(key, None)
    return env


def _run_git(repo: str, args: list[str]) -> str:
    res = subprocess.run(
        ["git", "-C", repo, *args],
        env=_clean_git_env(),
        capture_output=True,
        text=True,
    )
    if res.returncode != 0:
        raise RuntimeError((res.stderr or res.stdout or f"git {args[0]} failed").strip())
    return res.stdout


def _resolve_git_commit(repo: str, ref: str) -> str:
    return _run_git(repo, ["rev-parse", "--verify", "--end-of-options", f"{ref}^{{commit}}"]).strip()


def _resolve_merge_base(repo: str, base_sha: str, head_sha: str) -> str:
    mb = _run_git(repo, ["merge-base", base_sha, head_sha]).strip()
    if not mb:
        raise RuntimeError(f"could not determine merge-base between {base_sha} and {head_sha}")
    return mb


def _read_git_diff(repo: str, merge_base: str, head_sha: str) -> str:
    return _run_git(
        repo,
        ["diff", "--no-color", "--no-ext-diff", f"-U{DIFF_CONTEXT_LINES}", f"{merge_base}..{head_sha}"],
    )


def _derive_default_goal(repo: str, base_sha: str, head_sha: str) -> str:
    try:
        subjects = [line.strip() for line in _run_git(repo, ["log", "--format=%s", f"{base_sha}..{head_sha}"]).splitlines() if line.strip()]
        if subjects:
            return f"Review commit(s): {'; '.join(subjects)}"
    except Exception:
        pass
    return f"Review diff from {base_sha[:12]} to {head_sha[:12]}."


def _write_json_atomic(file_path: str | Path, data: Any) -> None:
    resolved = Path(file_path).resolve()
    resolved.parent.mkdir(parents=True, exist_ok=True)
    tmp_path = resolved.parent / f".{resolved.name}.{os.getpid()}.{secrets.token_hex(6)}.tmp"
    fd = os.open(tmp_path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as fh:
            fh.write(json.dumps(data, indent=2) + "\n")
            fh.flush()
            os.fsync(fh.fileno())
        os.replace(tmp_path, resolved)
    except Exception:
        try:
            tmp_path.unlink(missing_ok=True)
        except OSError:
            pass
        raise


class LlmFsReviewError(RuntimeError):
    """Error raised during Alan `/mnt/llm` blind-review generation."""

    def __init__(
        self,
        message: str,
        *,
        http_status: int | None = None,
        ap_code: str | None = None,
        llmfs_refusal: bool = False,
    ) -> None:
        super().__init__(message)
        self.http_status = http_status
        self.ap_code = ap_code
        self.llmfs_refusal = llmfs_refusal


def resolve_default_account_for_family(family: str | None) -> str | None:
    normalized = family.strip().lower() if isinstance(family, str) else ""
    return DEFAULT_ACCOUNT_BY_FAMILY.get(normalized)


def resolve_llmfs_reasoning_effort(reviewer_model: str, explicit_effort: Any = None) -> str | None:
    if explicit_effort is not None and str(explicit_effort).strip() != "":
        normalized = str(explicit_effort).strip().lower()
        if normalized not in VALID_REASONING_EFFORTS:
            raise ValueError(
                f'invalid --reasoning-effort "{explicit_effort}"; '
                f"expected one of {', '.join(VALID_REASONING_EFFORTS)}"
            )
        return normalized
    if isinstance(reviewer_model, str) and "@" in reviewer_model:
        suffix = reviewer_model.split("@", 1)[1].strip().lower()
        if suffix not in VALID_REASONING_EFFORTS:
            raise ValueError(
                f'invalid model reasoning effort suffix "@{suffix}" in "{reviewer_model}"; '
                f"expected one of {', '.join(VALID_REASONING_EFFORTS)}"
            )
        return suffix
    parsed = parse_model_id(reviewer_model)
    if parsed and parsed["base_id"] == "gpt-6.3-astra":
        return "high"
    if parsed and parsed["base_id"] == "gemini-4-neon":
        return "medium"
    return None


def resolve_llmfs_model_id(reviewer_model: str) -> str:
    raw = reviewer_model.strip() if isinstance(reviewer_model, str) else ""
    if not raw:
        raise ValueError("reviewer model must be a non-empty string for llmfs review")
    raw_no_effort = raw.split("@", 1)[0].strip()
    if not raw_no_effort:
        raise ValueError("reviewer model must be a non-empty string for llmfs review")
    parsed = parse_model_id(raw_no_effort)
    if parsed and parsed["prefix"] in ("vertex", "google-vertex"):
        return parsed["base_id"]
    return raw_no_effort


def resolve_blind_review_ap_socket_path(
    explicit_socket: str | None = None,
    env: dict[str, str] | None = None,
    platform_name: str | None = None,
    uid: int | None = None,
) -> str:
    if isinstance(explicit_socket, str) and explicit_socket.strip():
        return os.path.abspath(os.path.expanduser(explicit_socket.strip()))
    source = env if env is not None else os.environ
    env_override = (source.get("CADIO_BLIND_REVIEW_AP_SOCKET") or "").strip()
    if env_override:
        return os.path.abspath(os.path.expanduser(env_override))
    clean_env = dict(source)
    clean_env.pop("ALAN_EVAL_AP_SOCKET", None)
    return llmfs_bridge.default_alan_ap_socket_path(
        env=clean_env,
        platform_name=platform_name,
        uid=uid,
    )


def is_quota_or_rate_limit_error(error: Any) -> bool:
    if error is None:
        return False
    if getattr(error, "llmfs_refusal", False) is True:
        return False
    if getattr(error, "http_status", None) == 429 or getattr(error, "transient_status", None) == 429:
        return True
    message = error if isinstance(error, str) else str(error)
    return bool(QUOTA_ERROR_RE.search(message))


def _is_ambiguous_llmfs_refusal(error: Any) -> bool:
    if error is None:
        return False
    if getattr(error, "llmfs_refusal", False) is True:
        return True
    ap_code = getattr(error, "ap_code", None)
    if isinstance(ap_code, str) and ap_code.strip().lower() in ("noaccess", "no_access"):
        return True
    return bool(re.search(r"aP error:\s*(?:noaccess|no_access)\b", str(error), re.IGNORECASE))


def _confirm_quota_cooldown_over_ap(
    *,
    socket_path: str,
    account: str,
    timeout_seconds: float = 5.0,
    read_account_json_impl: Callable[..., dict[str, Any]] | None = None,
) -> str | None:
    reader = read_account_json_impl or llmfs_bridge.read_llmfs_account_json
    try:
        info_doc = reader(
            socket_path=socket_path,
            account=account,
            file_name="info",
            timeout_seconds=min(5.0, float(timeout_seconds)),
        )
        cooldown_doc = reader(
            socket_path=socket_path,
            account=account,
            file_name="cooldown",
            timeout_seconds=min(5.0, float(timeout_seconds)),
        )
        # Disabled / revoked accounts must fail closed, never silently switch providers.
        if not isinstance(info_doc, dict) or info_doc.get("enabled") is not True:
            return None
        cooldown = cooldown_doc.get("cooldown") if isinstance(cooldown_doc, dict) else None
        if not isinstance(cooldown, dict) or cooldown.get("active") is not True:
            return None
        kind = str(cooldown.get("kind") or "").strip().lower()
        if kind not in QUOTA_COOLDOWN_KINDS:
            return None
        reason = str(cooldown.get("reason") or "").strip()
        detail = f": {reason}" if reason else ""
        return f'account "{account}" active quota cooldown ({kind}{detail})'
    except Exception:
        return None


def build_llmfs_review_doc(
    *,
    prompt: str,
    reviewer_model: str,
    reasoning_effort: Any = None,
    max_tokens: int = DEFAULT_LLMFS_MAX_TOKENS,
) -> dict[str, Any]:
    if not isinstance(prompt, str) or not prompt.strip():
        raise ValueError("build_llmfs_review_doc requires a non-empty prompt")
    if not isinstance(max_tokens, int) or isinstance(max_tokens, bool) or max_tokens < 1:
        raise ValueError(f"max_tokens must be a positive integer (got {max_tokens!r})")
    resolved_effort = resolve_llmfs_reasoning_effort(reviewer_model, reasoning_effort)
    doc = llmfs_bridge.build_llmfs_request_doc(
        {
            "messages": [
                {"role": "system", "content": LLMFS_REVIEW_SYSTEM_PROMPT},
                {"role": "user", "content": prompt},
            ],
            "max_tokens": max_tokens,
        },
        reasoning_effort=resolved_effort,
        default_max_tokens=max_tokens,
    )
    doc.pop("tools", None)
    return doc


def invoke_llmfs_review(
    *,
    account: str,
    reviewer_model: str,
    prompt: str,
    socket_path: str | None = None,
    reasoning_effort: Any = None,
    timeout_seconds: float = DEFAULT_LLMFS_TIMEOUT_SECONDS,
    max_tokens: int = DEFAULT_LLMFS_MAX_TOKENS,
    invoke_impl: Callable[..., list[dict[str, Any]]] | None = None,
    env: dict[str, str] | None = None,
) -> dict[str, Any]:
    safe_account = llmfs_bridge.assert_safe_ap_walk_component(
        "account", account.strip() if isinstance(account, str) else ""
    )
    llmfs_model = resolve_llmfs_model_id(reviewer_model)
    resolved_socket = resolve_blind_review_ap_socket_path(socket_path, env=env)
    if (
        not isinstance(timeout_seconds, (int, float))
        or isinstance(timeout_seconds, bool)
        or not math.isfinite(timeout_seconds)
        or timeout_seconds <= 0
    ):
        raise ValueError(f"timeout_seconds must be a positive number (got {timeout_seconds!r})")

    doc = build_llmfs_review_doc(
        prompt=prompt,
        reviewer_model=reviewer_model,
        reasoning_effort=reasoning_effort,
        max_tokens=max_tokens,
    )
    invoker = invoke_impl or llmfs_bridge.invoke_llmfs_generation
    events = invoker(
        socket_path=resolved_socket,
        account=safe_account,
        model=llmfs_model,
        doc=doc,
        timeout_seconds=float(timeout_seconds),
    )
    was_rejected_event = any(isinstance(ev, dict) and ev.get("rejected") is True for ev in (events or []))
    assembled = llmfs_bridge.assemble_openai_response_from_llmfs_events(
        events, stream=False, model=llmfs_model
    )
    if not assembled.get("ok"):
        if was_rejected_event or assembled.get("error") == "llmfs generation rejected":
            raise LlmFsReviewError(
                f"blind review llmfs generation failed: {assembled.get('error')}",
                http_status=None,
                llmfs_refusal=True,
            )
        raise LlmFsReviewError(
            f"blind review llmfs generation failed: {assembled.get('error')}",
            http_status=assembled.get("http_status"),
        )
    try:
        payload = json.loads(assembled["raw_text"])
    except Exception as exc:
        raise RuntimeError(f"blind review llmfs returned invalid OpenAI payload: {exc}") from exc

    choices = payload.get("choices") if isinstance(payload, dict) else None
    choice = choices[0] if isinstance(choices, list) and choices and isinstance(choices[0], dict) else {}
    finish_reason = choice.get("finish_reason")
    message = choice.get("message") if isinstance(choice.get("message"), dict) else {}
    tool_calls = message.get("tool_calls")
    if finish_reason == "tool_calls" or (isinstance(tool_calls, list) and len(tool_calls) > 0):
        raise RuntimeError("blind review llmfs returned unexpected tool_calls in strictly tool-free mode")
    if finish_reason != "stop":
        raise RuntimeError(
            f"blind review llmfs generation incomplete (finish_reason={finish_reason}); refusing partial verdict"
        )
    content = message.get("content")
    if not isinstance(content, str) or not content.strip():
        raise RuntimeError("blind review llmfs returned empty verdict content")
    return {
        "stdout": content,
        "backend": "llmfs-tool-free",
        "usage": assembled.get("usage"),
        "finish_reason": finish_reason,
    }


def _resolve_fallback_plan(
    *,
    builder_model: str,
    primary_account: str,
    primary_model: str,
    primary_family: str,
    fallback_account: str | None,
    fallback_model: str | None,
    fallback_reasoning_effort: str | None,
    allowlist: tuple[dict[str, str], ...],
    env: dict[str, str],
) -> dict[str, Any]:
    has_explicit_account = fallback_account is not None
    has_env_account = not has_explicit_account and "CADIO_BLIND_REVIEW_FALLBACK_ACCOUNT" in env
    if has_explicit_account:
        raw_account: str | None = str(fallback_account).strip()
    elif has_env_account:
        raw_account = str(env.get("CADIO_BLIND_REVIEW_FALLBACK_ACCOUNT") or "").strip()
    else:
        raw_account = None

    # Explicit empty string (`--fallback-account ""` or `CADIO_BLIND_REVIEW_FALLBACK_ACCOUNT=""`) disables fallback.
    if raw_account == "":
        return {"configured": False, "eligible": False, "reason": "fallback disabled"}

    has_explicit_model = isinstance(fallback_model, str) and bool(fallback_model.strip())
    env_fallback_model = (env.get("CADIO_BLIND_REVIEW_FALLBACK_MODEL") or "").strip()
    is_automatic_fallback = raw_account is None and not has_explicit_model and not env_fallback_model

    resolved_account = raw_account
    if resolved_account is None:
        # Default quota-only fallback: chatgpt-main (openai) -> vertex-main (gemini-4-neon@medium).
        if primary_account != DEFAULT_PRIMARY_ACCOUNT or primary_family != "openai":
            if has_explicit_model:
                raise ValueError(
                    f'--fallback-account is required when --fallback-model is specified with primary account "{primary_account}"'
                )
            return {"configured": False, "eligible": False, "reason": "no default fallback for non-chatgpt primary account"}
        resolved_account = DEFAULT_FALLBACK_ACCOUNT

    safe_account = llmfs_bridge.assert_safe_ap_walk_component("fallback-account", resolved_account)
    if has_explicit_model:
        raw_model = fallback_model.strip()
    else:
        raw_model = env_fallback_model or DEFAULT_MODEL_BY_ACCOUNT.get(safe_account, "")

    if not raw_model:
        raise ValueError(f'--fallback-model is required for custom --fallback-account "{safe_account}"')

    llmfs_model = resolve_llmfs_model_id(raw_model)
    raw_effort = (
        fallback_reasoning_effort
        if fallback_reasoning_effort is not None and str(fallback_reasoning_effort).strip() != ""
        else env.get("CADIO_BLIND_REVIEW_FALLBACK_REASONING_EFFORT")
    )
    resolved_effort = resolve_llmfs_reasoning_effort(raw_model, raw_effort)
    policy = validate_reviewer_policy(builder_model, raw_model, allowlist=allowlist)

    # Explicitly configured non-flagship fallback models fail closed upfront (no downgrade allowed).
    # Automatic default fallback excluded by a replacement allowlist is marked ineligible so valid
    # primary reviews still run, while quota fallback still fails closed without calling it.
    if not policy["reviewer_flagship"] and not is_automatic_fallback:
        raise ValueError(f'invalid fallback reviewer "{raw_model}": {"; ".join(policy["errors"])}')

    if safe_account == primary_account and llmfs_model == primary_model:
        return {"configured": False, "eligible": False, "reason": "fallback matches primary target"}

    if not policy["ok"]:
        return {
            "configured": True,
            "eligible": False,
            "account": safe_account,
            "model": llmfs_model,
            "reasoning_effort": resolved_effort,
            "policy": policy,
            "ineligible_reason": "; ".join(policy["errors"]),
        }

    return {
        "configured": True,
        "eligible": True,
        "account": safe_account,
        "model": llmfs_model,
        "reasoning_effort": resolved_effort,
        "policy": policy,
        "ineligible_reason": None,
    }


def run_blind_review(
    *,
    repo: str | None = None,
    base: str,
    head: str,
    builder_model: str,
    reviewer_model: str | None = None,
    goal: str | None = None,
    design_principles: list[str] | tuple[str, ...] | None = None,
    journeys: str | list[str] | tuple[str, ...] | None = None,
    max_rounds: int = MAX_REVIEW_ROUNDS,
    account: str | None = None,
    ap_socket: str | None = None,
    reasoning_effort: str | None = None,
    fallback_account: str | None = None,
    fallback_model: str | None = None,
    fallback_reasoning_effort: str | None = None,
    timeout_seconds: float = DEFAULT_LLMFS_TIMEOUT_SECONDS,
    max_tokens: int = DEFAULT_LLMFS_MAX_TOKENS,
    receipt_out: str | None = None,
    allowlist: Any = None,
    dry_run: bool = False,
    env: dict[str, str] | None = None,
    llmfs_invoke_impl: Callable[..., list[dict[str, Any]]] | None = None,
    read_account_json_impl: Callable[..., dict[str, Any]] | None = None,
) -> dict[str, Any]:
    effective_repo = repo or os.getcwd()
    source_env = dict(env) if env is not None else dict(os.environ)
    if not base:
        raise ValueError("--base <ref> is required")
    if not head:
        raise ValueError("--head <ref> is required")
    if not builder_model:
        raise ValueError("--builder-model <id> is required")
    if (
        not isinstance(max_rounds, int)
        or isinstance(max_rounds, bool)
        or max_rounds < 1
        or max_rounds > MAX_REVIEW_ROUNDS
    ):
        raise ValueError(f"--max-rounds must be an integer between 1 and {MAX_REVIEW_ROUNDS} (got {max_rounds})")
    if (
        not isinstance(timeout_seconds, (int, float))
        or isinstance(timeout_seconds, bool)
        or not math.isfinite(timeout_seconds)
        or timeout_seconds <= 0
    ):
        raise ValueError(f"--timeout-seconds must be a positive number (got {timeout_seconds!r})")

    effective_allowlist = _effective_allowlist(allowlist, env=source_env)
    journey_ids = normalize_journeys(journeys)
    explicit_account = (
        account.strip()
        if isinstance(account, str) and account.strip()
        else (source_env.get("CADIO_BLIND_REVIEW_ACCOUNT") or "").strip()
    )
    preferred_family = (
        DEFAULT_FAMILY_BY_ACCOUNT.get(explicit_account)
        if not reviewer_model and explicit_account
        else None
    )
    selected_reviewer = (
        reviewer_model.strip()
        if isinstance(reviewer_model, str) and reviewer_model.strip()
        else select_flagship_reviewer(
            builder_model, allowlist=effective_allowlist, preferred_family=preferred_family
        )["id"]
    )
    policy = validate_reviewer_policy(builder_model, selected_reviewer, allowlist=effective_allowlist)
    if not policy["ok"]:
        return {"ok": False, "exit_code": 1, "errors": policy["errors"], "policy": policy, "receipt": None}

    resolved_account = explicit_account or resolve_default_account_for_family(policy["reviewer_family"])
    if not resolved_account:
        raise ValueError(
            f'--account <id> (or CADIO_BLIND_REVIEW_ACCOUNT env) is required for reviewer family "{policy["reviewer_family"]}"'
        )
    safe_account = llmfs_bridge.assert_safe_ap_walk_component("account", resolved_account)
    llmfs_model = resolve_llmfs_model_id(selected_reviewer)
    raw_effort = (
        reasoning_effort
        if reasoning_effort is not None and str(reasoning_effort).strip() != ""
        else source_env.get("CADIO_BLIND_REVIEW_REASONING_EFFORT")
    )
    resolved_effort = resolve_llmfs_reasoning_effort(selected_reviewer, raw_effort)
    socket_path = resolve_blind_review_ap_socket_path(ap_socket, env=source_env)

    fallback = _resolve_fallback_plan(
        builder_model=builder_model,
        primary_account=safe_account,
        primary_model=llmfs_model,
        primary_family=policy["reviewer_family"],
        fallback_account=fallback_account,
        fallback_model=fallback_model,
        fallback_reasoning_effort=fallback_reasoning_effort,
        allowlist=effective_allowlist,
        env=source_env,
    )

    base_ref_sha = _resolve_git_commit(effective_repo, base)
    head_sha = _resolve_git_commit(effective_repo, head)
    merge_base = _resolve_merge_base(effective_repo, base_ref_sha, head_sha)
    diff = _read_git_diff(effective_repo, merge_base, head_sha)
    if not diff.strip():
        raise ValueError(f"empty diff between merge-base {merge_base} (from {base}) and {head} ({head_sha})")
    effective_goal = (
        goal.strip()
        if isinstance(goal, str) and goal.strip()
        else _derive_default_goal(effective_repo, merge_base, head_sha)
    )

    fallback_preview: dict[str, Any] | None = None
    if fallback["configured"]:
        fallback_preview = {
            "account": fallback["account"],
            "model": fallback["model"],
            "reasoning_effort": fallback["reasoning_effort"],
            "eligible": fallback["eligible"],
        }
        if fallback.get("ineligible_reason"):
            fallback_preview["reason"] = fallback["ineligible_reason"]

    llmfs_meta = {
        "account": safe_account,
        "model": llmfs_model,
        "socket_path": socket_path,
        "reasoning_effort": resolved_effort,
        "timeout_seconds": timeout_seconds,
        "fallback": fallback_preview,
    }

    if dry_run:
        return {
            "ok": True,
            "exit_code": 0,
            "dry_run": True,
            "policy": policy,
            "base_sha": merge_base,
            "merge_base": merge_base,
            "head_sha": head_sha,
            "max_rounds": max_rounds,
            "journeys": journey_ids,
            "llmfs": llmfs_meta,
            "prompt_preview": build_blind_review_prompt(
                diff=diff,
                goal=effective_goal,
                design_principles=design_principles,
                journeys=journey_ids,
                round_num=1,
                max_rounds=max_rounds,
            ),
            "receipt": None,
        }

    previous_findings: list[dict[str, Any]] = []
    final_verdict: dict[str, Any] | None = None
    completed_rounds = 0
    isolation_backend = "llmfs-tool-free"
    active: dict[str, Any] = {
        "account": safe_account,
        "model": llmfs_model,
        "reasoning_effort": resolved_effort,
        "policy": policy,
    }
    fallback_used: dict[str, Any] | None = None

    for round_num in range(1, max_rounds + 1):
        completed_rounds = round_num
        if round_num > 1:
            head_sha = _resolve_git_commit(effective_repo, head)
            merge_base = _resolve_merge_base(effective_repo, base_ref_sha, head_sha)
            diff = _read_git_diff(effective_repo, merge_base, head_sha)
            if not diff.strip():
                raise ValueError(f"empty diff on round {round_num} between {merge_base} and {head_sha}")
        prompt = build_blind_review_prompt(
            diff=diff,
            goal=effective_goal,
            design_principles=design_principles,
            journeys=journey_ids,
            round_num=round_num,
            max_rounds=max_rounds,
            previous_findings=previous_findings,
        )
        try:
            run_res = invoke_llmfs_review(
                account=active["account"],
                reviewer_model=active["model"],
                prompt=prompt,
                socket_path=socket_path,
                reasoning_effort=active["reasoning_effort"],
                timeout_seconds=timeout_seconds,
                max_tokens=max_tokens,
                invoke_impl=llmfs_invoke_impl,
                env=source_env,
            )
        except Exception as primary_err:
            if fallback_used:
                raise
            quota_reason: str | None = str(primary_err) if is_quota_or_rate_limit_error(primary_err) else None
            if not quota_reason and _is_ambiguous_llmfs_refusal(primary_err):
                quota_reason = _confirm_quota_cooldown_over_ap(
                    socket_path=socket_path,
                    account=active["account"],
                    timeout_seconds=timeout_seconds,
                    read_account_json_impl=read_account_json_impl,
                )
            if not quota_reason:
                raise
            if not fallback["configured"]:
                raise
            # Enforce strict heterogeneity + flagship policy right before invoking fallback (NO self-review ever).
            recheck = validate_reviewer_policy(
                policy["builder_model"], fallback["model"], allowlist=effective_allowlist
            )
            if not fallback["eligible"] or not recheck["ok"]:
                reason = fallback.get("ineligible_reason") or "; ".join(recheck["errors"])
                raise RuntimeError(
                    f'primary reviewer "{active["account"]}/{active["model"]}" hit quota/rate-limit ({quota_reason}), '
                    f'and fallback "{fallback["account"]}/{fallback["model"]}" was refused fail-closed: {reason}'
                ) from primary_err
            from_account = active["account"]
            from_model = active["model"]
            active = {
                "account": fallback["account"],
                "model": fallback["model"],
                "reasoning_effort": fallback["reasoning_effort"],
                "policy": recheck,
            }
            fallback_used = {
                "used": True,
                "from_account": from_account,
                "from_model": from_model,
                "to_account": active["account"],
                "to_model": active["model"],
                "reason": quota_reason,
            }
            run_res = invoke_llmfs_review(
                account=active["account"],
                reviewer_model=active["model"],
                prompt=prompt,
                socket_path=socket_path,
                reasoning_effort=active["reasoning_effort"],
                timeout_seconds=timeout_seconds,
                max_tokens=max_tokens,
                invoke_impl=llmfs_invoke_impl,
                env=source_env,
            )

        isolation_backend = run_res["backend"]
        verdict = parse_runner_verdict(run_res["stdout"])
        unresolved = find_unresolved_blockers(verdict["findings"])
        if verdict["decision"] == "approve" and not unresolved:
            final_verdict = verdict
            break
        if verdict["decision"] == "approve" and unresolved:
            final_verdict = {
                "decision": "reject",
                "summary": verdict["summary"] or "Runner returned approve with unresolved blockers; failing closed.",
                "findings": verdict["findings"],
            }
        else:
            final_verdict = verdict
        previous_findings = unresolved if unresolved else verdict["findings"]

    active_policy = active["policy"]
    approved = bool(final_verdict and final_verdict["decision"] == "approve")
    receipt: dict[str, Any] = {
        "schema_version": SCHEMA_VERSION,
        "head_sha": head_sha,
        "base_sha": merge_base,
        "builder_model": active_policy["builder_model"],
        "builder_family": active_policy["builder_family"],
        "reviewer_model": active_policy["reviewer_model"],
        "reviewer_family": active_policy["reviewer_family"],
        "reviewer_flagship": active_policy["reviewer_flagship"],
        "isolation": {"mode": "ro", "backend": isolation_backend},
        "rounds": completed_rounds,
        "max_rounds": max_rounds,
        "decision": "approve" if approved else "reject",
        "findings": final_verdict["findings"] if final_verdict else [],
        "created_at": dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    }
    if fallback_used:
        receipt["fallback"] = fallback_used
    if approved:
        check = verify_blind_review_receipt(receipt, head_sha, allowlist=effective_allowlist)
        if not check["ok"]:
            raise RuntimeError(f"internal self-check failed on generated receipt: {'; '.join(check['errors'])}")
    if receipt_out:
        _write_json_atomic(receipt_out, receipt)

    return {
        "ok": approved,
        "exit_code": 0 if approved else 1,
        "errors": []
        if approved
        else [f"blind review rejected after {completed_rounds}/{max_rounds} round(s); escalate to human decision"],
        "policy": active_policy,
        "receipt": receipt,
    }


def _build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)

    p_policy = sub.add_parser("check-policy", help="Validate heterogeneous flagship reviewer policy")
    p_policy.add_argument("--builder-model", required=True)
    p_policy.add_argument("--reviewer-model", required=True)
    p_policy.add_argument("--allowlist")

    p_verify = sub.add_parser("verify-receipt", help="Verify a blind-review JSON receipt against a candidate SHA")
    p_verify.add_argument("--receipt", required=True)
    p_verify.add_argument("--head-sha", required=True)
    p_verify.add_argument("--allowlist")

    p_review = sub.add_parser("review", help="Run a bounded, tool-free `/mnt/llm` flagship blind review (Engine A)")
    p_review.add_argument("--base", required=True)
    p_review.add_argument("--head", required=True)
    p_review.add_argument("--builder-model", required=True)
    p_review.add_argument("--reviewer-model")
    p_review.add_argument("--goal")
    p_review.add_argument("--design-principles", action="append")
    p_review.add_argument("--journeys")
    p_review.add_argument("--max-rounds", type=int, default=MAX_REVIEW_ROUNDS)
    p_review.add_argument("--account")
    p_review.add_argument("--ap-socket")
    p_review.add_argument("--reasoning-effort")
    p_review.add_argument("--fallback-account", default=None)
    p_review.add_argument("--fallback-model")
    p_review.add_argument("--fallback-reasoning-effort")
    p_review.add_argument("--timeout-seconds", type=int, default=DEFAULT_LLMFS_TIMEOUT_SECONDS)
    p_review.add_argument("--receipt-out")
    p_review.add_argument("--repo", default=os.getcwd())
    p_review.add_argument("--allowlist")
    p_review.add_argument("--dry-run", action="store_true")
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = _build_parser()
    args = parser.parse_args(argv)
    try:
        allowlist = load_flagship_allowlist(config_path=getattr(args, "allowlist", None))
        if args.command == "check-policy":
            result = validate_reviewer_policy(args.builder_model, args.reviewer_model, allowlist=allowlist)
            print(json.dumps(result, indent=2))
            if not result["ok"]:
                for err in result["errors"]:
                    print(f"policy error: {err}", file=sys.stderr)
                return 1
            return 0

        if args.command == "verify-receipt":
            try:
                data = json.loads(Path(args.receipt).read_text(encoding="utf-8"))
            except Exception as exc:
                result = {"ok": False, "errors": [f"failed to read receipt {args.receipt}: {exc}"], "receipt": None}
                print(json.dumps(result, indent=2))
                print(f"receipt error: {result['errors'][0]}", file=sys.stderr)
                return 1
            result = verify_blind_review_receipt(data, args.head_sha, allowlist=allowlist)
            print(json.dumps(result, indent=2))
            if not result["ok"]:
                for err in result["errors"]:
                    print(f"receipt error: {err}", file=sys.stderr)
                return 1
            return 0

        if args.command == "review":
            result = run_blind_review(
                repo=args.repo,
                base=args.base,
                head=args.head,
                builder_model=args.builder_model,
                reviewer_model=args.reviewer_model,
                goal=args.goal,
                design_principles=args.design_principles,
                journeys=args.journeys,
                max_rounds=args.max_rounds,
                account=args.account,
                ap_socket=args.ap_socket,
                reasoning_effort=args.reasoning_effort,
                fallback_account=args.fallback_account,
                fallback_model=args.fallback_model,
                fallback_reasoning_effort=args.fallback_reasoning_effort,
                timeout_seconds=args.timeout_seconds,
                receipt_out=args.receipt_out,
                allowlist=allowlist,
                dry_run=args.dry_run,
            )
            if result.get("dry_run"):
                print(json.dumps(result, indent=2))
                return 0
            print(json.dumps(result.get("receipt") or result, indent=2))
            if not result["ok"]:
                for err in result.get("errors", []):
                    print(f"review error: {err}", file=sys.stderr)
                return int(result.get("exit_code", 1))
            return 0
    except Exception as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2
    return 2


if __name__ == "__main__":
    sys.exit(main())

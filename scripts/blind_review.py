#!/usr/bin/env python3
"""Local flagship heterogeneous blind review policy, OS :ro sandbox runner, and schema v1 receipts."""

from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import re
import secrets
import shutil
import stat
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Any

SCHEMA_VERSION = 1
MAX_REVIEW_ROUNDS = 2
DIFF_CONTEXT_LINES = 8
VALID_ISOLATION_BACKENDS = frozenset({"seatbelt", "bwrap"})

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
FORBIDDEN_PASS_ENV_RE = re.compile(
    r"^(?:PYTHON|NODE_OPTIONS|NODE_EXTRA_CA_CERTS|GIT_|LD_|DYLD_|HOME|TMPDIR|TEMP|TMP|PWD|PATH|CADIO_REVIEW_|BASH_ENV|ENV|SHELLOPTS)",
    re.IGNORECASE,
)
SHELL_OPERATOR_TOKENS = frozenset({"|", "||", "&", "&&", ";", ">", ">>", "<", "<<", "2>", "2>&1", "&>"})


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


def _effective_allowlist(allowlist: Any) -> tuple[dict[str, str], ...]:
    if allowlist is None:
        return load_flagship_allowlist()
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


def _is_subpath(parent: str, child: str) -> bool:
    rel = os.path.relpath(child, parent)
    return rel == "." or (not rel.startswith("..") and not os.path.isabs(rel))


def _paths_overlap(a: str, b: str) -> bool:
    return _is_subpath(a, b) or _is_subpath(b, a)


def _assert_clean_path(value: str, label: str) -> None:
    if not isinstance(value, str) or not value.strip() or re.search(r"[\0\r\n]", value):
        raise ValueError(f"{label} contains invalid path characters")


def parse_runner_command(command: str) -> list[str]:
    if not isinstance(command, str) or not command.strip():
        raise ValueError("runner command must be a non-empty string")
    if re.search(r"[\0\r\n]", command):
        raise ValueError("runner command must not contain newlines or NUL bytes")
    tokens: list[str] = []
    current: list[str] = []
    quote: str | None = None
    has_token = False
    i = 0
    n = len(command)
    while i < n:
        ch = command[i]
        if quote == "'":
            if ch == "'":
                quote = None
            else:
                current.append(ch)
            i += 1
            continue
        if quote == '"':
            if ch == '"':
                quote = None
            elif ch == "\\" and i + 1 < n and command[i + 1] in ('"', "\\", "$", "`"):
                i += 1
                current.append(command[i])
            elif ch == "`" or (ch == "$" and i + 1 < n and command[i + 1] == "("):
                raise ValueError("runner command must not use shell command substitution; pass direct executable and args")
            else:
                current.append(ch)
            i += 1
            continue
        if ch.isspace():
            if has_token:
                tokens.append("".join(current))
                current = []
                has_token = False
            i += 1
            continue
        if ch in ("'", '"'):
            quote = ch
            has_token = True
            i += 1
            continue
        if ch == "\\" and i + 1 < n:
            i += 1
            current.append(command[i])
            has_token = True
            i += 1
            continue
        if ch in ("|", "&", ";", "<", ">", "`") or (ch == "$" and i + 1 < n and command[i + 1] == "("):
            raise ValueError(f'runner command must not contain shell metacharacter "{ch}"; pass direct executable and args')
        current.append(ch)
        has_token = True
        i += 1
    if quote is not None:
        raise ValueError("runner command has an unterminated quote")
    if has_token:
        tokens.append("".join(current))
    if not tokens:
        raise ValueError("runner command must specify an executable")
    if any(tok in SHELL_OPERATOR_TOKENS for tok in tokens):
        raise ValueError("runner command must not contain shell operators")
    return tokens


def _resolve_executable_path(exe: str, cwd: str, real_python: str) -> str:
    _assert_clean_path(exe, "runner executable")
    if exe in ("python3", "python"):
        return real_python
    candidates: list[str] = []
    if "/" in exe or os.path.isabs(exe):
        candidates.append(os.path.abspath(os.path.join(cwd, exe)))
    else:
        for directory in os.environ.get("PATH", "").split(os.pathsep):
            if directory:
                candidates.append(os.path.join(directory, exe))
    for candidate in candidates:
        if os.access(candidate, os.X_OK):
            real = os.path.realpath(candidate)
            if os.path.isfile(real):
                return real
    raise ValueError(f'runner executable "{exe}" not found or not executable')


def _resolve_repo_isolation_roots(repo: str) -> dict[str, str | None]:
    repo_real = os.path.realpath(os.path.abspath(repo))
    git_common_real = repo_real
    try:
        raw_common = _run_git(repo, ["rev-parse", "--git-common-dir"]).strip()
        if raw_common:
            git_common_real = os.path.realpath(os.path.join(repo_real, raw_common))
    except Exception:
        pass
    home_real = os.path.realpath(os.path.expanduser("~")) if os.path.expanduser("~") else None
    tmp_real = os.path.realpath(tempfile.gettempdir()) if tempfile.gettempdir() else None
    return {
        "repo_real": repo_real,
        "git_common_real": git_common_real,
        "home_real": home_real,
        "tmp_real": tmp_real,
    }


def _assert_not_exposing_forbidden_roots(real_target: str, label: str, roots: dict[str, str | None]) -> None:
    _assert_clean_path(real_target, label)
    if _paths_overlap(real_target, roots["repo_real"] or "") or _paths_overlap(real_target, roots["git_common_real"] or ""):
        raise ValueError(f"blind review isolation violation: {label} ({real_target}) overlaps repository or .git")
    if real_target == "/" or (roots["home_real"] and real_target == roots["home_real"]):
        raise ValueError(f"blind review isolation violation: {label} ({real_target}) is too broad")


def _normalize_grant_ro_paths(grant_ro: list[str] | tuple[str, ...] | None, cwd: str, roots: dict[str, str | None]) -> list[str]:
    resolved: list[str] = []
    seen: set[str] = set()
    for raw in grant_ro or []:
        _assert_clean_path(raw, "--grant-ro")
        abs_path = os.path.abspath(os.path.join(cwd, raw.strip()))
        if not os.path.exists(abs_path):
            raise ValueError(f'--grant-ro path "{raw}" does not exist')
        real = os.path.realpath(abs_path)
        _assert_not_exposing_forbidden_roots(real, "--grant-ro", roots)
        if real not in seen:
            seen.add(real)
            resolved.append(real)
    return resolved


def _safe_runtime_prefixes(real_exe: str, is_python: bool, roots: dict[str, str | None]) -> list[str]:
    candidates: list[str] = []
    if os.path.basename(os.path.dirname(real_exe)) == "bin":
        candidates.append(os.path.dirname(os.path.dirname(real_exe)))
    if is_python:
        for pref in (sys.base_prefix, sys.prefix):
            if pref:
                candidates.append(os.path.realpath(pref))
    blocked = {"/", "/usr", "/bin", "/sbin", "/opt", "/var", "/tmp", "/private/tmp", "/private/var", roots["home_real"], roots["tmp_real"]}
    accepted: list[str] = []
    for prefix in candidates:
        if not prefix or prefix in blocked:
            continue
        if _paths_overlap(prefix, roots["repo_real"] or "") or _paths_overlap(prefix, roots["git_common_real"] or ""):
            continue
        if roots["tmp_real"] and _paths_overlap(prefix, roots["tmp_real"]):
            continue
        if prefix not in accepted:
            accepted.append(prefix)
    return accepted


def _append_bwrap_sys_mounts(args: list[str]) -> list[str]:
    bound: list[str] = []
    for sys_dir in ("/usr", "/lib", "/lib64", "/bin", "/sbin", "/etc"):
        try:
            st = os.lstat(sys_dir)
        except OSError:
            continue
        if stat.S_ISLNK(st.st_mode):
            args.extend(["--symlink", os.readlink(sys_dir), sys_dir])
        else:
            args.extend(["--ro-bind", sys_dir, sys_dir])
            bound.append(sys_dir)
    return bound


def _detect_working_bwrap(*, allow_network: bool = False) -> str | None:
    bwrap = shutil.which("bwrap")
    if not bwrap:
        return None
    probe_args = [bwrap, "--die-with-parent", "--unshare-pid"]
    if not allow_network:
        probe_args.append("--unshare-net")
    _append_bwrap_sys_mounts(probe_args)
    probe_args.extend(["--proc", "/proc", "--dev", "/dev", "--remount-ro", "/", "--", "/bin/true"])
    try:
        probe = subprocess.run(
            probe_args,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=5,
        )
        if probe.returncode == 0:
            return os.path.realpath(bwrap)
    except Exception:
        pass
    return None


def _build_seatbelt_profile(
    *,
    workdir: str,
    real_exe: str,
    runtime_prefixes: list[str],
    script_path: str | None,
    grant_ro_paths: list[str],
    allow_network: bool,
    roots: dict[str, str | None],
) -> str:
    read_rules = [
        '(literal "/")',
        '(subpath "/usr")',
        '(subpath "/bin")',
        '(subpath "/System")',
        '(subpath "/Library/Frameworks")',
        '(subpath "/Library/Keychains")',
        '(subpath "/private/etc")',
        '(subpath "/etc")',
        '(subpath "/opt/homebrew")',
        '(literal "/dev/urandom")',
        '(literal "/dev/random")',
        '(literal "/dev/null")',
        f"(subpath {json.dumps(workdir)})",
        f"(literal {json.dumps(real_exe)})",
    ]
    for prefix in runtime_prefixes:
        read_rules.append(f"(subpath {json.dumps(prefix)})")
    if script_path:
        read_rules.append(f"(literal {json.dumps(script_path)})")
    for grant in grant_ro_paths:
        if os.path.isdir(grant):
            read_rules.append(f"(subpath {json.dumps(grant)})")
        else:
            read_rules.append(f"(literal {json.dumps(grant)})")

    lines = [
        "(version 1)",
        "(deny default)",
        "(allow process-exec process-fork sysctl-read file-read-metadata file-map-executable)",
        "(allow signal (target self))",
        f"(allow file-read* {' '.join(read_rules)})",
        '(allow file-write* (literal "/dev/null"))',
    ]
    if allow_network:
        lines.extend([
            "(allow network-outbound)",
            '(allow mach-lookup (global-name "com.apple.SystemConfiguration.configd") '
            '(global-name "com.apple.TrustEvaluationAgent") (global-name "com.apple.SecurityServer") '
            '(global-name "com.apple.networkd") (global-name "com.apple.mDNSResponder"))',
        ])
    # Last-match-wins hard deny on repository and .git common dir.
    lines.append(f"(deny file-read* file-write* (subpath {json.dumps(roots['repo_real'])}))")
    if roots["git_common_real"] and roots["git_common_real"] != roots["repo_real"]:
        lines.append(f"(deny file-read* file-write* (subpath {json.dumps(roots['git_common_real'])}))")
    return "\n".join(lines)


def _build_bwrap_args(
    *,
    workdir: str,
    real_exe: str,
    runtime_prefixes: list[str],
    script_path: str | None,
    grant_ro_paths: list[str],
    allow_network: bool,
    inner_command: str,
    inner_args: list[str],
) -> list[str]:
    args = ["--die-with-parent", "--unshare-pid"]
    if not allow_network:
        args.append("--unshare-net")
    bound = _append_bwrap_sys_mounts(args)
    args.extend(["--proc", "/proc", "--dev", "/dev"])
    for target in [*runtime_prefixes, real_exe, script_path, *grant_ro_paths]:
        if not target or any(_is_subpath(existing, target) for existing in bound):
            continue
        bound.append(target)
        args.extend(["--ro-bind", target, target])
    args.extend(
        ["--ro-bind", workdir, workdir, "--remount-ro", "/", "--chdir", workdir, "--", inner_command, *inner_args]
    )
    return args


def build_isolated_runner_plan(
    *,
    runner: str,
    repo: str,
    workdir: str,
    grant_ro: list[str] | tuple[str, ...] | None = None,
    allow_network: bool = False,
    cwd: str | None = None,
    platform_name: str | None = None,
    sandbox_exec_path: str = "/usr/bin/sandbox-exec",
    bwrap_path: str | None = None,
) -> dict[str, Any]:
    effective_cwd = cwd or os.getcwd()
    effective_platform = platform_name or sys.platform
    tokens = parse_runner_command(runner)
    real_python = os.path.realpath(sys.executable)
    roots = _resolve_repo_isolation_roots(repo)
    grant_ro_paths = _normalize_grant_ro_paths(grant_ro, effective_cwd, roots)
    real_exe = _resolve_executable_path(tokens[0], effective_cwd, real_python)
    _assert_not_exposing_forbidden_roots(real_exe, "runner executable", roots)

    is_python_runner = real_exe == real_python or bool(
        re.match(r"^python(?:\d+(?:\.\d+)*)?$", os.path.basename(real_exe), re.IGNORECASE)
    )
    script_path: str | None = None
    inner_command = real_exe
    inner_args = tokens[1:]

    if is_python_runner:
        if len(tokens) < 2 or tokens[1].startswith("-"):
            raise ValueError(
                "Python blind review runner must specify a script file path (flags such as -c/-m are forbidden)"
            )
        resolved_script = os.path.abspath(os.path.join(effective_cwd, tokens[1]))
        if not os.path.exists(resolved_script):
            raise ValueError(f'Python runner script "{tokens[1]}" not found')
        script_path = os.path.realpath(resolved_script)
        if not os.path.isfile(script_path):
            raise ValueError(f'Python runner script "{tokens[1]}" must be a regular file')
        _assert_not_exposing_forbidden_roots(script_path, "runner script", roots)
        inner_args = ["-B", "-I", script_path, *tokens[2:]]

    runtime_prefixes = _safe_runtime_prefixes(real_exe, is_python_runner, roots)

    if effective_platform == "darwin":
        if not os.access(sandbox_exec_path, os.X_OK):
            raise RuntimeError(
                f"read-only OS sandbox unavailable: {sandbox_exec_path} is missing or not executable (fail-closed)"
            )
        profile = _build_seatbelt_profile(
            workdir=workdir,
            real_exe=real_exe,
            runtime_prefixes=runtime_prefixes,
            script_path=script_path,
            grant_ro_paths=grant_ro_paths,
            allow_network=allow_network,
            roots=roots,
        )
        return {
            "backend": "seatbelt",
            "command": sandbox_exec_path,
            "args": ["-p", profile, inner_command, *inner_args],
            "grant_ro_paths": grant_ro_paths,
        }

    if effective_platform.startswith("linux"):
        resolved_bwrap = (
            bwrap_path if bwrap_path is not None else _detect_working_bwrap(allow_network=allow_network)
        )
        if resolved_bwrap:
            return {
                "backend": "bwrap",
                "command": resolved_bwrap,
                "args": _build_bwrap_args(
                    workdir=workdir,
                    real_exe=real_exe,
                    runtime_prefixes=runtime_prefixes,
                    script_path=script_path,
                    grant_ro_paths=grant_ro_paths,
                    allow_network=allow_network,
                    inner_command=inner_command,
                    inner_args=inner_args,
                ),
                "grant_ro_paths": grant_ro_paths,
            }

    raise RuntimeError(
        f'read-only sandbox isolation unavailable for runner "{tokens[0]}" on {effective_platform}: '
        "requires /usr/bin/sandbox-exec (macOS) or functional bwrap (Linux) (fail-closed)"
    )


def _build_sanitized_runner_env(
    workdir: str, review_vars: dict[str, str], pass_env: list[str] | tuple[str, ...] | None = None
) -> dict[str, str]:
    env = {
        "PATH": "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin",
        "HOME": workdir,
        "TMPDIR": workdir,
        "PYTHONDONTWRITEBYTECODE": "1",
        "OPENSSL_CONF": "/dev/null",
        "LANG": os.environ.get("LANG", "C.UTF-8"),
        "LC_ALL": os.environ.get("LC_ALL", "C.UTF-8"),
        "NO_COLOR": "1",
        **review_vars,
    }
    for raw_name in pass_env or []:
        name = str(raw_name).strip()
        if not name:
            continue
        if not re.match(r"^[A-Za-z_][A-Za-z0-9_]*$", name) or FORBIDDEN_PASS_ENV_RE.match(name):
            raise ValueError(f'--pass-env "{name}" is not permitted inside read-only review sandbox')
        if name in os.environ:
            env[name] = os.environ[name]
    return env


def invoke_isolated_runner(
    *,
    runner: str,
    repo: str,
    prompt: str,
    review_vars: dict[str, str],
    grant_ro: list[str] | tuple[str, ...] | None = None,
    allow_network: bool = False,
    pass_env: list[str] | tuple[str, ...] | None = None,
    cwd: str | None = None,
    isolation_options: dict[str, Any] | None = None,
) -> dict[str, str]:
    workdir = os.path.realpath(tempfile.mkdtemp(prefix="cadio-blind-review-ro-"))
    try:
        os.chmod(workdir, 0o500)
        plan = build_isolated_runner_plan(
            runner=runner,
            repo=repo,
            workdir=workdir,
            grant_ro=grant_ro,
            allow_network=allow_network,
            cwd=cwd,
            **(isolation_options or {}),
        )
        env = _build_sanitized_runner_env(
            workdir,
            {**review_vars, "CADIO_REVIEW_ISOLATION_BACKEND": plan["backend"]},
            pass_env=pass_env,
        )
        res = subprocess.run(
            [plan["command"], *plan["args"]],
            cwd=workdir,
            env=env,
            input=prompt,
            capture_output=True,
            text=True,
        )
        if res.returncode != 0:
            detail = (res.stderr or res.stdout or f"exit code {res.returncode}").strip()
            raise RuntimeError(
                f"blind review runner failed under {plan['backend']} sandbox (exit {res.returncode}): {detail}"
            )
        return {"stdout": res.stdout, "backend": plan["backend"]}
    finally:
        try:
            os.chmod(workdir, 0o700)
        except OSError:
            pass
        shutil.rmtree(workdir, ignore_errors=True)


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
    runner: str | None = None,
    receipt_out: str | None = None,
    allowlist: Any = None,
    grant_ro: list[str] | tuple[str, ...] | None = None,
    allow_network: bool = False,
    pass_env: list[str] | tuple[str, ...] | None = None,
    dry_run: bool = False,
    cwd: str | None = None,
    isolation_options: dict[str, Any] | None = None,
) -> dict[str, Any]:
    effective_repo = repo or os.getcwd()
    if not base:
        raise ValueError("--base <ref> is required")
    if not head:
        raise ValueError("--head <ref> is required")
    if not builder_model:
        raise ValueError("--builder-model <id> is required")
    if not isinstance(max_rounds, int) or isinstance(max_rounds, bool) or max_rounds < 1 or max_rounds > MAX_REVIEW_ROUNDS:
        raise ValueError(f"--max-rounds must be an integer between 1 and {MAX_REVIEW_ROUNDS} (got {max_rounds})")

    effective_allowlist = _effective_allowlist(allowlist)
    journey_ids = normalize_journeys(journeys)
    selected_reviewer = (
        reviewer_model.strip()
        if isinstance(reviewer_model, str) and reviewer_model.strip()
        else select_flagship_reviewer(builder_model, allowlist=effective_allowlist)["id"]
    )
    policy = validate_reviewer_policy(builder_model, selected_reviewer, allowlist=effective_allowlist)
    if not policy["ok"]:
        return {"ok": False, "exit_code": 1, "errors": policy["errors"], "policy": policy, "receipt": None}

    base_ref_sha = _resolve_git_commit(effective_repo, base)
    head_sha = _resolve_git_commit(effective_repo, head)
    merge_base = _resolve_merge_base(effective_repo, base_ref_sha, head_sha)
    diff = _read_git_diff(effective_repo, merge_base, head_sha)
    if not diff.strip():
        raise ValueError(f"empty diff between merge-base {merge_base} (from {base}) and {head} ({head_sha})")
    effective_goal = goal.strip() if isinstance(goal, str) and goal.strip() else _derive_default_goal(effective_repo, merge_base, head_sha)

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

    effective_runner = (runner or os.environ.get("CADIO_BLIND_REVIEW_RUNNER", "")).strip()
    if not effective_runner:
        raise ValueError("missing --runner <cmd> (or CADIO_BLIND_REVIEW_RUNNER env); refusing to fake approval")

    previous_findings: list[dict[str, Any]] = []
    final_verdict: dict[str, Any] | None = None
    completed_rounds = 0
    isolation_backend: str | None = None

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
        run_res = invoke_isolated_runner(
            runner=effective_runner,
            repo=effective_repo,
            prompt=prompt,
            cwd=cwd,
            grant_ro=grant_ro,
            allow_network=allow_network,
            pass_env=pass_env,
            isolation_options=isolation_options,
            review_vars={
                "CADIO_REVIEW_MODE": "ro",
                "CADIO_REVIEW_ROUND": str(round_num),
                "CADIO_REVIEW_MAX_ROUNDS": str(max_rounds),
                "CADIO_REVIEW_BUILDER_MODEL": policy["builder_model"],
                "CADIO_REVIEW_BUILDER_FAMILY": policy["builder_family"],
                "CADIO_REVIEW_REVIEWER_MODEL": policy["reviewer_model"],
                "CADIO_REVIEW_REVIEWER_FAMILY": policy["reviewer_family"],
                "CADIO_REVIEW_BASE_SHA": merge_base,
                "CADIO_REVIEW_HEAD_SHA": head_sha,
                "CADIO_REVIEW_JOURNEYS": ",".join(journey_ids),
            },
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

    approved = bool(final_verdict and final_verdict["decision"] == "approve")
    receipt = {
        "schema_version": SCHEMA_VERSION,
        "head_sha": head_sha,
        "base_sha": merge_base,
        "builder_model": policy["builder_model"],
        "builder_family": policy["builder_family"],
        "reviewer_model": policy["reviewer_model"],
        "reviewer_family": policy["reviewer_family"],
        "reviewer_flagship": policy["reviewer_flagship"],
        "isolation": {"mode": "ro", "backend": isolation_backend},
        "rounds": completed_rounds,
        "max_rounds": max_rounds,
        "decision": "approve" if approved else "reject",
        "findings": final_verdict["findings"] if final_verdict else [],
        "created_at": dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    }
    if approved:
        check = verify_blind_review_receipt(receipt, head_sha, allowlist=effective_allowlist)
        if not check["ok"]:
            raise RuntimeError(f"internal self-check failed on generated receipt: {'; '.join(check['errors'])}")
    if receipt_out:
        _write_json_atomic(receipt_out, receipt)

    return {
        "ok": approved,
        "exit_code": 0 if approved else 1,
        "errors": [] if approved else [f"blind review rejected after {completed_rounds}/{max_rounds} round(s); escalate to human decision"],
        "policy": policy,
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

    p_review = sub.add_parser("review", help="Run a bounded, read-only flagship blind review")
    p_review.add_argument("--base", required=True)
    p_review.add_argument("--head", required=True)
    p_review.add_argument("--builder-model", required=True)
    p_review.add_argument("--reviewer-model")
    p_review.add_argument("--goal")
    p_review.add_argument("--design-principles", action="append")
    p_review.add_argument("--journeys")
    p_review.add_argument("--max-rounds", type=int, default=MAX_REVIEW_ROUNDS)
    p_review.add_argument("--runner")
    p_review.add_argument("--grant-ro", action="append", default=[])
    p_review.add_argument("--pass-env", action="append", default=[])
    p_review.add_argument("--allow-network", action="store_true")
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
                runner=args.runner,
                receipt_out=args.receipt_out,
                allowlist=allowlist,
                grant_ro=args.grant_ro,
                allow_network=args.allow_network,
                pass_env=args.pass_env,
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

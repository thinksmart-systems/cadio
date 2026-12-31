#!/usr/bin/env python3
"""Pure Python 3 stdlib (+ openssl) GitHub App push authentication helper for Cadio Merge Queue.

Mints short-lived, single-repository GitHub App installation tokens and authenticates linear
fast-forward `git push` operations via an ephemeral `GIT_ASKPASS` helper (never persisting
tokens in `.git/config`, argv, or logs).
"""

from __future__ import annotations

import base64
import contextlib
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
import time
from typing import Any, Callable, Iterator
import urllib.error
import urllib.parse
import urllib.request

DEFAULT_GITHUB_API_URL = "https://api.github.com"
DEFAULT_ENV_FILE = "~/.config/thinksmart/merge-queue.env"
GITHUB_SSH_RE = re.compile(r"^git@github\.com:([A-Za-z0-9_.-]+)/([A-Za-z0-9_.-]+?)(?:\.git)?/?$")
GITHUB_URL_RE = re.compile(r"^(?:https|ssh)://(?:[^/@]+@)?github\.com/([A-Za-z0-9_.-]+)/([A-Za-z0-9_.-]+?)(?:\.git)?/?$")
SAFE_APP_ID_RE = re.compile(r"^[A-Za-z0-9_.-]+$")
UNSAFE_KEYCHAIN_ARG_RE = re.compile(r"[\0\r\n]")


def _assert_safe_keychain_arg(label: str, value: str) -> str:
    text = str(value or "").strip()
    if not text or text.startswith("-") or UNSAFE_KEYCHAIN_ARG_RE.search(text):
        raise ValueError(f"Invalid macOS Keychain {label}: {value!r}")
    return text


def decode_private_key_pem(raw_secret: str) -> bytes:
    """Decode single-line base64 PEM or raw PEM private key without leaking secret bytes in errors."""
    text = str(raw_secret or "").strip()
    if not text:
        raise ValueError("GitHub App private key secret from Keychain is empty")

    if "-----BEGIN " in text and "PRIVATE KEY-----" in text:
        pem_text = text.replace("\r\n", "\n").replace("\r", "\n")
    else:
        compact = re.sub(r"\s+", "", text)
        try:
            decoded_bytes = base64.b64decode(compact, validate=True)
            pem_text = decoded_bytes.decode("utf-8").replace("\r\n", "\n").replace("\r", "\n").strip()
        except Exception as exc:
            raise ValueError(
                "Invalid GitHub App private key in Keychain: expected base64-encoded PEM or raw PEM"
            ) from exc

    if (
        "-----BEGIN " not in pem_text
        or "PRIVATE KEY-----" not in pem_text
        or "-----END " not in pem_text
    ):
        raise ValueError("Decoded GitHub App Keychain secret is not a valid PEM private key")
    return (pem_text.rstrip("\n") + "\n").encode("utf-8")


def read_keychain_private_key_pem(
    service: str,
    account: str,
    *,
    platform_name: str | None = None,
    security_bin: str = "security",
    run_cmd: Callable[..., subprocess.CompletedProcess[bytes]] = subprocess.run,
) -> bytes:
    """Read and decode a GitHub App PEM private key from the macOS Keychain (fail-closed)."""
    effective_platform = platform_name or sys.platform
    if effective_platform != "darwin":
        raise RuntimeError(
            f"macOS Keychain auth is unsupported on {effective_platform}; configure MERGE_QUEUE_APP_PRIVATE_KEY_PATH"
        )
    safe_service = _assert_safe_keychain_arg("service", service)
    safe_account = _assert_safe_keychain_arg("account", account)
    try:
        extra_kwargs: dict[str, Any] = {"timeout": 15} if run_cmd is subprocess.run else {}
        res = run_cmd(
            [security_bin, "find-generic-password", "-s", safe_service, "-a", safe_account, "-w"],
            capture_output=True,
            check=False,
            **extra_kwargs,
        )
    except (OSError, subprocess.TimeoutExpired) as exc:
        raise RuntimeError(
            f"Failed to invoke macOS Keychain CLI ({security_bin}) for service {safe_service!r}: {exc}"
        ) from exc

    raw_stdout = (res.stdout or b"").decode("utf-8", errors="replace").strip()
    if res.returncode != 0 or not raw_stdout:
        err_text = redact_secrets(
            (res.stderr or b"").decode("utf-8", errors="replace").strip(),
            [raw_stdout] if raw_stdout else [],
        )
        detail = f": {err_text[:200]}" if err_text else ""
        raise RuntimeError(
            f"macOS Keychain item not found or unreadable (service={safe_service!r}, account={safe_account!r}, exit={res.returncode}){detail}"
        )
    return decode_private_key_pem(raw_stdout)


def _zero_and_unlink(path: str) -> None:
    try:
        if os.path.isfile(path):
            size = os.path.getsize(path)
            if size > 0:
                with open(path, "r+b") as fh:
                    fh.write(b"\x00" * size)
                    fh.flush()
                    os.fsync(fh.fileno())
    except OSError:
        pass
    try:
        os.unlink(path)
    except OSError:
        pass


@contextlib.contextmanager
def ephemeral_private_key_file(pem_bytes: bytes) -> Iterator[str]:
    """Write PEM bytes to a 0600 file inside a 0700 temp dir, then zero and unlink on exit."""
    tmp_dir = tempfile.mkdtemp(prefix="cadio-mq-key-")
    os.chmod(tmp_dir, 0o700)
    key_path = os.path.join(tmp_dir, "app.pem")
    try:
        fd = os.open(key_path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        try:
            with os.fdopen(fd, "wb") as fh:
                fh.write(pem_bytes)
                fh.flush()
                os.fsync(fh.fileno())
        except Exception:
            _zero_and_unlink(key_path)
            raise
        yield key_path
    finally:
        _zero_and_unlink(key_path)
        shutil.rmtree(tmp_dir, ignore_errors=True)


def _b64url(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode("ascii")


def parse_github_repo_from_remote_url(remote_url: str) -> tuple[str, str] | None:
    """Return `(owner, repo)` for a github.com remote URL, or `None` for local/non-GitHub remotes."""
    text = str(remote_url or "").strip()
    if not text:
        return None
    for pattern in (GITHUB_SSH_RE, GITHUB_URL_RE):
        match = pattern.match(text)
        if match:
            return match.group(1), match.group(2)
    return None


def parse_dotenv_file(path: Path) -> dict[str, str]:
    """Parse simple KEY=VALUE / `export KEY=VALUE` lines without executing shell code."""
    values: dict[str, str] = {}
    for raw_line in path.read_text(encoding="utf-8").splitlines():
        line = raw_line.strip()
        if not line or line.startswith("#"):
            continue
        if line.startswith("export "):
            line = line[len("export ") :].strip()
        if "=" not in line:
            continue
        key, raw_val = line.split("=", 1)
        key = key.strip()
        val = raw_val.strip()
        if not key or not re.match(r"^[A-Za-z_][A-Za-z0-9_]*$", key):
            continue
        if len(val) >= 2 and val[0] == val[-1] and val[0] in ("'", '"'):
            val = val[1:-1]
        values[key] = val
    return values


def load_merge_queue_app_config(
    env: dict[str, str] | None = None,
    *,
    env_file: str | Path | None = None,
    platform_name: str | None = None,
) -> dict[str, str] | None:
    """Resolve optional GitHub App config from env vars or `~/.config/thinksmart/merge-queue.env`.

    Supports either `MERGE_QUEUE_APP_PRIVATE_KEY_PATH` (explicit file path, highest precedence)
    or macOS Keychain via `MERGE_QUEUE_APP_KEYCHAIN_SERVICE` + optional
    `MERGE_QUEUE_APP_KEYCHAIN_ACCOUNT` (defaults to `MERGE_QUEUE_APP_ID`).
    Returns `None` if App auth is completely unconfigured; raises ValueError fail-closed on
    partial or invalid configuration.
    """
    source = env if env is not None else os.environ
    auth_toggle = (source.get("MERGE_QUEUE_APP_AUTH") or "").strip().lower()
    if auth_toggle in ("0", "false", "off", "no"):
        return None
    file_vals: dict[str, str] = {}
    if env_file is not None:
        candidate_env_file = str(env_file)
    elif "MERGE_QUEUE_APP_ENV_FILE" in source:
        candidate_env_file = source["MERGE_QUEUE_APP_ENV_FILE"]
    elif "MERGE_QUEUE_ENV_FILE" in source:
        candidate_env_file = source["MERGE_QUEUE_ENV_FILE"]
    else:
        candidate_env_file = DEFAULT_ENV_FILE
    if candidate_env_file and candidate_env_file.strip():
        expanded = Path(os.path.expanduser(candidate_env_file.strip()))
        if expanded.is_file():
            file_vals = parse_dotenv_file(expanded)

    def get_opt(name: str) -> str:
        raw = source.get(name)
        if raw is not None and raw.strip():
            return raw.strip()
        return file_vals.get(name, "").strip()

    app_id = get_opt("MERGE_QUEUE_APP_ID")
    key_path_raw = get_opt("MERGE_QUEUE_APP_PRIVATE_KEY_PATH")
    keychain_service = get_opt("MERGE_QUEUE_APP_KEYCHAIN_SERVICE")
    keychain_account_raw = get_opt("MERGE_QUEUE_APP_KEYCHAIN_ACCOUNT")
    installation_id = get_opt("MERGE_QUEUE_APP_INSTALLATION_ID")
    api_url = get_opt("MERGE_QUEUE_GITHUB_API_URL") or DEFAULT_GITHUB_API_URL

    if not app_id and not key_path_raw and not keychain_service and not keychain_account_raw:
        return None
    if not app_id or (not key_path_raw and not keychain_service):
        raise ValueError(
            "Incomplete GitHub App merge-queue config: MERGE_QUEUE_APP_ID and either "
            "MERGE_QUEUE_APP_PRIVATE_KEY_PATH or MERGE_QUEUE_APP_KEYCHAIN_SERVICE must be set (fail-closed)"
        )
    if not SAFE_APP_ID_RE.match(app_id):
        raise ValueError(f"Invalid MERGE_QUEUE_APP_ID: {app_id!r}")
    if installation_id and not installation_id.isdigit():
        raise ValueError(f"Invalid MERGE_QUEUE_APP_INSTALLATION_ID: {installation_id!r}")

    if key_path_raw:
        key_path = os.path.abspath(os.path.expanduser(key_path_raw))
        if not os.path.isfile(key_path):
            raise ValueError(f"MERGE_QUEUE_APP_PRIVATE_KEY_PATH not found: {key_path}")
        return {
            "app_id": app_id,
            "private_key_path": key_path,
            "keychain_service": "",
            "keychain_account": "",
            "key_source": "file",
            "installation_id": installation_id,
            "api_url": api_url.rstrip("/"),
        }

    effective_platform = platform_name or sys.platform
    if effective_platform != "darwin":
        raise ValueError(
            f"MERGE_QUEUE_APP_KEYCHAIN_SERVICE is only supported on macOS (darwin), not {effective_platform}; "
            "configure MERGE_QUEUE_APP_PRIVATE_KEY_PATH instead"
        )
    safe_service = _assert_safe_keychain_arg("service", keychain_service)
    safe_account = _assert_safe_keychain_arg("account", keychain_account_raw or app_id)
    return {
        "app_id": app_id,
        "private_key_path": "",
        "keychain_service": safe_service,
        "keychain_account": safe_account,
        "key_source": "keychain",
        "installation_id": installation_id,
        "api_url": api_url.rstrip("/"),
    }


load_github_app_push_config = load_merge_queue_app_config


def build_github_app_jwt(
    *,
    app_id: str,
    private_key_path: str = "",
    private_key_pem: bytes | str | None = None,
    keychain_service: str = "",
    keychain_account: str = "",
    now_ts: int | None = None,
    platform_name: str | None = None,
    security_bin: str = "security",
    openssl_bin: str = "openssl",
    run_cmd: Callable[..., subprocess.CompletedProcess[bytes]] = subprocess.run,
) -> str:
    """Create an RS256 GitHub App JWT signed via `openssl dgst -sha256 -sign`."""
    if not app_id or not SAFE_APP_ID_RE.match(str(app_id)):
        raise ValueError(f"Invalid GitHub App ID: {app_id!r}")

    issued = int(time.time() if now_ts is None else now_ts)
    header = _b64url(json.dumps({"alg": "RS256", "typ": "JWT"}, separators=(",", ":")).encode("utf-8"))
    payload = _b64url(
        json.dumps({"iat": issued - 60, "exp": issued + 540, "iss": str(app_id)}, separators=(",", ":")).encode("utf-8")
    )
    signing_input = f"{header}.{payload}".encode("ascii")

    def _sign_with_path(key_file: str, secret_scrubs: list[str]) -> str:
        res = run_cmd(
            [openssl_bin, "dgst", "-sha256", "-sign", key_file],
            input=signing_input,
            capture_output=True,
            check=False,
        )
        if res.returncode != 0 or not res.stdout:
            err = redact_secrets((res.stderr or b"").decode("utf-8", errors="replace").strip(), secret_scrubs)
            raise RuntimeError(f"openssl RS256 JWT signing failed (exit {res.returncode}): {err}")
        return f"{header}.{payload}.{_b64url(res.stdout)}"

    if private_key_path:
        if not os.path.isfile(private_key_path):
            raise ValueError(f"GitHub App private key not found: {private_key_path}")
        return _sign_with_path(private_key_path, [])

    pem_bytes: bytes | None = None
    if private_key_pem is not None:
        raw_pem = private_key_pem.decode("utf-8", errors="strict") if isinstance(private_key_pem, bytes) else private_key_pem
        pem_bytes = decode_private_key_pem(raw_pem)
    elif keychain_service:
        pem_bytes = read_keychain_private_key_pem(
            keychain_service,
            keychain_account or str(app_id),
            platform_name=platform_name,
            security_bin=security_bin,
            run_cmd=run_cmd,
        )
    else:
        raise ValueError("GitHub App private_key_path, private_key_pem, or keychain_service is required")

    pem_text = pem_bytes.decode("utf-8", errors="replace")
    pem_scrubs = [pem_text, *(line.strip() for line in pem_text.splitlines() if len(line.strip()) >= 12)]
    with ephemeral_private_key_file(pem_bytes) as temp_key_path:
        return _sign_with_path(temp_key_path, pem_scrubs)


def _github_json_request(
    url: str,
    *,
    method: str = "GET",
    bearer: str,
    payload: dict[str, Any] | None = None,
    timeout_sec: float = 20.0,
    urlopen_fn: Callable[..., Any] = urllib.request.urlopen,
) -> Any:
    data = json.dumps(payload, separators=(",", ":")).encode("utf-8") if payload is not None else None
    headers = {
        "Accept": "application/vnd.github+json",
        "Authorization": f"Bearer {bearer}",
        "X-GitHub-Api-Version": "2022-11-28",
        "User-Agent": "cadio-merge-queue",
    }
    if data is not None:
        headers["Content-Type"] = "application/json"
    req = urllib.request.Request(url, data=data, headers=headers, method=method)
    try:
        with urlopen_fn(req, timeout=timeout_sec) as resp:
            raw = resp.read().decode("utf-8")
            return json.loads(raw) if raw.strip() else {}
    except urllib.error.HTTPError as exc:
        body = ""
        try:
            body = redact_secrets(exc.read().decode("utf-8", errors="replace"), [bearer])[:300]
        except Exception:
            pass
        finally:
            try:
                exc.close()
            except Exception:
                pass
        raise RuntimeError(f"GitHub API {method} {url} failed (HTTP {exc.code}): {body}") from exc
    except urllib.error.URLError as exc:
        raise RuntimeError(f"GitHub API {method} {url} connection error: {exc.reason}") from exc


def mint_github_app_installation_token(
    *,
    app_id: str,
    private_key_path: str = "",
    private_key_pem: bytes | str | None = None,
    keychain_service: str = "",
    keychain_account: str = "",
    owner: str,
    repo: str,
    installation_id: str = "",
    include_workflows: bool = False,
    api_url: str = DEFAULT_GITHUB_API_URL,
    platform_name: str | None = None,
    security_bin: str = "security",
    openssl_bin: str = "openssl",
    run_cmd: Callable[..., subprocess.CompletedProcess[bytes]] = subprocess.run,
    urlopen_fn: Callable[..., Any] = urllib.request.urlopen,
) -> str:
    """Mint a short-lived, single-repo GitHub App installation token (`contents: write`, optional `workflows: write`)."""
    jwt = build_github_app_jwt(
        app_id=app_id,
        private_key_path=private_key_path,
        private_key_pem=private_key_pem,
        keychain_service=keychain_service,
        keychain_account=keychain_account,
        platform_name=platform_name,
        security_bin=security_bin,
        openssl_bin=openssl_bin,
        run_cmd=run_cmd,
    )
    base = api_url.rstrip("/")
    resolved_inst_id = str(installation_id or "").strip()

    if not resolved_inst_id:
        safe_owner = urllib.parse.quote(owner, safe="")
        safe_repo = urllib.parse.quote(repo, safe="")
        inst_resp = _github_json_request(
            f"{base}/repos/{safe_owner}/{safe_repo}/installation",
            method="GET",
            bearer=jwt,
            urlopen_fn=urlopen_fn,
        )
        if not isinstance(inst_resp, dict) or inst_resp.get("id") is None:
            raise RuntimeError(f"No GitHub App installation found for repository {owner}/{repo}")
        resolved_inst_id = str(inst_resp["id"])

    permissions: dict[str, str] = {"contents": "write"}
    if include_workflows:
        permissions["workflows"] = "write"
    token_resp = _github_json_request(
        f"{base}/app/installations/{resolved_inst_id}/access_tokens",
        method="POST",
        bearer=jwt,
        payload={"repositories": [repo], "permissions": permissions},
        urlopen_fn=urlopen_fn,
    )
    token = token_resp.get("token") if isinstance(token_resp, dict) else None
    if not isinstance(token, str) or not token.strip():
        raise RuntimeError("GitHub /access_tokens response did not include a valid installation token")
    return token.strip()


def redact_secrets(text: str, secret_values: list[str] | tuple[str, ...]) -> str:
    """Scrub raw and URL-encoded occurrences of secret strings from output or diagnostics."""
    cleaned = str(text or "")
    for secret in secret_values:
        if isinstance(secret, str) and len(secret) >= 6:
            cleaned = cleaned.replace(secret, "[REDACTED]")
            encoded = urllib.parse.quote(secret, safe="")
            if encoded and encoded != secret:
                cleaned = cleaned.replace(encoded, "[REDACTED]")
    return cleaned


@contextlib.contextmanager
def ephemeral_git_askpass(token: str) -> Iterator[dict[str, str]]:
    """Create a 0700 temp directory with a `GIT_ASKPASS` script reading a 0600 token file.

    Guarantees the token never enters `.git/config`, command argv, or child env variables,
    and removes all temporary files immediately on exit.
    """
    if not isinstance(token, str) or not token.strip():
        raise ValueError("GitHub App token must be non-empty")
    tmp_dir = tempfile.mkdtemp(prefix="cadio-mq-askpass-")
    os.chmod(tmp_dir, 0o700)
    token_path = os.path.join(tmp_dir, "token")
    try:
        fd = os.open(token_path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        try:
            with os.fdopen(fd, "w", encoding="utf-8") as fh:
                fh.write(token.strip() + "\n")
                fh.flush()
                os.fsync(fh.fileno())
        except Exception:
            _zero_and_unlink(token_path)
            raise

        askpass_path = os.path.join(tmp_dir, "askpass.sh")
        quoted_token_path = shlex.quote(token_path)
        script = (
            "#!/bin/sh\n"
            'case "$1" in\n'
            "  *[Uu]sername*) printf '%s\\n' 'x-access-token' ;;\n"
            f"  *[Pp]assword*) cat {quoted_token_path} ;;\n"
            "  *) printf '\\n' ;;\n"
            "esac\n"
        )
        script_fd = os.open(askpass_path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o700)
        with os.fdopen(script_fd, "w", encoding="utf-8") as fh:
            fh.write(script)
            fh.flush()

        yield {
            "GIT_ASKPASS": askpass_path,
            "GIT_TERMINAL_PROMPT": "0",
            "GCM_INTERACTIVE": "never",
        }
    finally:
        _zero_and_unlink(token_path)
        shutil.rmtree(tmp_dir, ignore_errors=True)

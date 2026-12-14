# Design: Cadio `aP` FileServer (`/mnt/cadio`) and Phase 2 `⌘K` Command Bar

## Architectural Principles

1. **One command surface, projected as files**: Every mutation over `/mnt/cadio/ctl` and `/mnt/cadio/plan/run` routes through `AgentCore` and `Registry::call` — the exact same path used by the desktop ribbon, `agent.sock`, and `cadio mcp`. No second command vocabulary is introduced.
2. **Structural read-only enforcement**: Read-only observations (`/doc/revision`, `/doc/tree.json`, `/doc/report.json`, `/view/capture.png`, `/journal`) and all directories reject write opens (`OpenMode::Write`, `OpenMode::WriteExclusive`, `OpenMode::ReadWrite`) at dial time with `ErrorCode::NoAccess`. The tree is fixed: `create` and `remove` return `ErrorCode::Unsupported`.
3. **A person's edit wins**: `/ctl` and `/plan/run` carry `if_revision` into `AgentCore` / `plan::run_steps`. If the document revision has advanced, nothing is applied and the structured refusal reports `stale_revision` with the current revision.
4. **Core independence & zero heavy Alan deps**: The `aP` adapter lives strictly inside `crates/cadio-app/src/agent/`. Core crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, `cadio-design`) never depend on `aP`, Unix sockets, or Alan.

## Phase 1: `/mnt/cadio` `aP` FileServer

### Tree Layout

```text
/ (Dir, RO)
├── doc/ (Dir, RO)
│   ├── revision     (File, RO) — decimal revision + "\n" (e.g. "0\n")
│   ├── tree.json    (File, RO) — observe.document JSON
│   └── report.json  (File, RO) — observe.report JSON (Model Report)
├── view/ (Dir, RO)
│   └── capture.png  (File, RO) — raw PNG bytes from deterministic view.capture
├── plan/ (Dir, RO)
│   └── run          (File, RW) — JSON Plan -> PlanReport (with if_revision & rollback)
├── ctl              (File, RW) — JSON CtlRequest -> Response (single registry command)
└── journal          (File, RO) — chronological JSONL audit stream (one Entry per line)
```

### Wire Protocol & Transport

- **Socket**: Unix domain socket `cadio.ap.sock` in `channel::run_dir()` (or explicit `--socket <path>`), with mode `0600` inside a `0700` user-owned, non-symlink directory (reusing `Channel`'s private-directory invariants in 100% safe Rust under `unsafe_code = "deny"`).
- **Framing**: `alan-ap` v1 newline-delimited JSON (`\n`), `MAX_WIRE_FRAME_BYTES = 1 MiB`:
  - Request envelope: `{"tag": <u64>, "request": {"op": "walk"|"open"|"read"|"write"|"stat"|"create"|"remove"|"clunk", ...}}`
  - Response envelope: `{"status": "ok", "tag": <u64>, "response": {"op": ..., ...}}` or `{"status": "error", "tag": <u64>, "code": "<error_code>"}`
- **Fid lifecycle**: `Fid::ROOT = Fid(0)` is pre-bound to `/`. `walk` binds a fresh `newfid` (rejecting `Fid::ROOT` or already-live `newfid` with `BadRequest`). `open` rejects already-open fids with `BadRequest` and non-serviceable modes with `NoAccess`. Directory `read` returns child names sorted deterministically (`BTreeMap` order) joined by `\n`.
- **Snapshot consistency on read**: Opening a read-only dynamic file (`/doc/revision`, `/doc/tree.json`, `/doc/report.json`, `/view/capture.png`, `/journal`) materializes its bytes once at `open` time so multi-chunk offset reads on the same fid observe a consistent snapshot (especially critical for binary PNG frames and multi-kilobyte JSON reports). Reading any RO file never mutates `session.revision()` and never appends to the journal.
- **Qid versioning**: `/doc/revision`, `/doc/tree.json`, and `/doc/report.json` derive their `Qid.version` from `session.revision() as u32` so clients comparing `stat`/`open` qids detect document changes immediately.

### Control (`/ctl`) and Plan (`/plan/run`) Semantics

- Both `/ctl` and `/plan/run` support two standard Plan 9 / `aP` interaction patterns:
  1. **Interactive `ReadWrite` fid**: client opens `ReadWrite`, writes JSON payload, and reads the JSON response back from the same fid (executing on write when complete or on first read if written in chunks), then `clunk`s.
  2. **Commit-on-clunk `Write` fid**: client opens `Write` (or `WriteExclusive`), writes JSON payload, and commits on `clunk`. The response is retained as the file's last-result buffer, readable via a subsequent `OpenMode::Read`.
- **Error vs. refusal distinction**:
  - Malformed JSON, unknown fields (`#[serde(deny_unknown_fields)]`), or empty commit payload -> `ErrorCode::BadRequest` (protocol/commit error).
  - Well-formed request refused by Cadio (`stale_revision`, `path_refused`, `stopped`, `unknown_command`, `invalid_params`, `unsupported`) -> `Ok` at the `aP` layer, with the structured refusal JSON (`ok: false`, `error.kind`, `error.message`) returned in the readable response payload.
- **No unscoped file default**: Omitting `allow_paths` in a `/ctl` or `/plan/run` payload passes an empty `allow_paths` list to `AgentCore`, so any file-touching command is refused with `path_refused`.

### Viewport Capture (`/view/capture.png`)

- Invokes Cadio's existing `view.capture` command through the session's deterministic renderer (`crate::gpu::capture`, default `640×480`), decodes the base64 PNG payload to raw PNG bytes, and serves them with exact byte length in `Stat`.
- If no rendering adapter is available on the current host, `open` returns `ErrorCode::Unsupported` rather than fabricated bytes.

## Phase 2: Lightweight `⌘K` Floating Command Bar (Deferred)

Deferred until `alan-app-sdk` and `alan host serve --mount` (Alan ADR-0069, `replace-embedded-alan-with-app-sdk`) land in the `alan` repository:

- **UI surface**: A compact `⌘K` floating command bar in `crates/cadio-app/src/shell_nsh/` (no persistent chat sidebar). Pressing `⌘K` captures a concise engineering intent, displays live progress/status from `AlanAppClient::event_stream() -> AppEventStream` (`AppEvent::{TextDelta, ToolStarted, ToolProgress, ToolFinished, PendingRequest, Error, TurnFinished, AgentSettled}`), and shows the resulting Cadio revision diff / journal entries.
- **Runtime attach**: Uses thin `alan-app-sdk` (`AlanRuntimeConfig::for_app("cadio")`, `AlanRuntime::spawn(config)`, `AlanAppClient`) to discover `alan` via `discover_alan_binary` (`explicit -> ALAN_BIN -> ~/.local/bin/alan -> PATH -> bundled Contents/Resources/bin/alan`) and lazy-spawn a lifecycle-bound `alan host serve` child process (bound to child stdin pipe, zero ambient `aland` daemon).
- **State isolation**: Passes `--app-id cadio` (or explicit `--state-dir`) so Cadio's `memfs`, rollouts, and checkpoints isolate under `<System Store>/apps/cadio/` while sharing Alan's global `Connection Service` and `Host Store` (single login/API key).
- **Mount**: Passes `--mount /mnt/cadio=<cadio.ap.sock>:rw` (and optional `--definition <dir>`) so the spawned Alan agent operates on the live Cadio window through the exact Phase 1 `aP` FileServer with human edits always winning (`if_revision` / `stale_revision`).

## Verification

- Unit tests in `crates/cadio-app/src/agent/ap_fs.rs` and `ap_server.rs` covering wire codec round-trips, directory listing, RO dial-time `NoAccess` rejections, `create`/`remove` `Unsupported`, `/ctl` mutations, `if_revision` -> `stale_revision`, `allow_paths` -> `path_refused`, `/plan/run` rollback, `/journal` chronological JSONL stream, and `/view/capture.png` PNG header validation.
- End-to-end Unix socket integration tests in `crates/cadio-app/tests/agent/` exercising real `cadio.ap.sock` connections over newline-delimited `aP` v1 frames.
- Repository gates: `just fmt-check`, `just spec-check`, `just arch-check`, `just source-size`, `just deterministic-collections`, `just test-fast`, and `just test-agent`.

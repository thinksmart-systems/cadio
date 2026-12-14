# Expose Cadio as an aP FileServer (`/mnt/cadio`) and plan thin `⌘K` Alan attach

## Why

Cadio already has a mature, schema-driven agent surface (`264` registry commands, `if_revision` optimistic concurrency, `plan.run` transactional rollback, `allow_paths` confinement, deterministic `view.capture`, and `agent.journal`) served over a local Unix socket (`agent.sock`) and bridged to MCP (`cadio mcp`).

Under the Plan 9 / `alan9` integration architecture, vertical apps should not link Alan's kernel, agent engine, or LLM runtime in-process. Instead, integration splits cleanly into two decoupled sides:

1. **Export (`App-as-FileServer`)**: Cadio exports its live document, viewport renderer, command control file, transactional plan runner, and audit journal as a standard `aP` filesystem over a local Unix domain socket (`cadio.ap.sock`), mountable at `/mnt/cadio` by any external Alan (`alan` CLI or `Alan.app`).
2. **Attach (Thin `aP` Client, Phase 2)**: In-app AI interaction uses a lightweight `⌘K` floating command bar (not a heavy chat sidebar) backed by thin `alan-app-sdk`, which lazy-spawns a lifecycle-bound `alan host serve` child process sharing global `Connection Service` + `Host Store` credentials with an isolated Cadio state directory.

## What Changes

### Phase 1 (Delivered by this change)

- Implement an `aP` v1 wire-compatible `FileServer` adapter inside `cadio-app` (`crates/cadio-app/src/agent/ap_fs.rs` and `ap_server.rs`) wrapping Cadio's existing `Host` / `AgentCore` / `Registry` without adding any new workspace crates or heavy external dependencies.
- Export the `/mnt/cadio` synthetic tree over a same-user Unix domain socket (`cadio.ap.sock`, mode `0600` in a `0700` private directory):
  - `/doc/revision` (RO) — current decimal document revision
  - `/doc/tree.json` (RO) — `observe.document` JSON projection
  - `/doc/report.json` (RO) — `observe.report` Model Report JSON
  - `/view/capture.png` (RO) — raw PNG bytes from Cadio's deterministic `view.capture` renderer
  - `/plan/run` (RW) — accepts a JSON `Plan` with `if_revision` and `allow_paths`, runs through `plan.run` with rollback on failure, and returns the `PlanReport` JSON
  - `/ctl` (RW) — accepts a single JSON command request (`id`, `params`, `if_revision`, `allow_paths`) through `AgentCore` and returns the `Response` JSON
  - `/journal` (RO) — chronological newline-delimited JSON audit stream of executed and refused calls
- Add `cadio agent ap [--document <path>] [--socket <path>]` to run a headless `aP` FileServer host over `cadio.ap.sock`.
- Enforce structural read-only access at the `aP` `open` boundary (`ErrorCode::NoAccess` on write attempts to RO files or directories) and preserve Cadio's "a person's edit wins" (`stale_revision`) and `allow_paths` invariants.

### Phase 2 (Documented here, deferred until `alan-app-sdk` lands)

- Add a lightweight `⌘K` floating command bar in `cadio-app`'s NSH desktop shell (not a chat sidebar) that connects via `alan-app-sdk` to a lifecycle-bound `alan host serve` process (`system alan -> bundled Contents/Resources/bin/alan` fallback) mounting `cadio.ap.sock` at `/mnt/cadio:rw`.

## Impact

- **Core crate independence preserved**: `cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, and `cadio-design` are untouched and gain zero dependencies.
- **Zero heavy Alan dependencies**: `cadio-app` speaks the `aP` v1 newline-delimited JSON wire protocol directly using existing `std` + `serde` + `serde_json` dependencies, keeping `Cargo.lock`, `scripts/rust-dependency-baseline.txt`, `just deny`, and `--offline --locked` builds clean.
- **Existing surfaces unchanged**: `agent.sock`, `cadio agent serve/status/call/journal`, `cadio mcp`, and `cadio run` keep their existing behavior and contracts.

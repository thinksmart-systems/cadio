## Phase 1: `/mnt/cadio` `aP` FileServer (This Deliverable)

- [x] Author OpenSpec change (`proposal.md`, `design.md`, `specs/agent-surface/spec.md`, `tasks.md`) and validate with `just spec-check`.
- [x] Implement `aP` v1 wire protocol types and newline-delimited JSON framing in `crates/cadio-app/src/agent/ap_wire.rs` (pure safe Rust, zero new external crates, `BTreeMap` only).
- [x] Implement `CadioApFs` FileServer in `crates/cadio-app/src/agent/ap_fs.rs` exporting `/doc/{revision,tree.json,report.json}`, `/view/capture.png`, `/plan/run`, `/ctl`, and `/journal` over `Host` / `AgentCore` with structural RO enforcement (`NoAccess`), `if_revision` / `stale_revision`, `allow_paths`, and `plan.run` rollback.
- [x] Implement Unix domain socket server (`cadio.ap.sock`, `0700` dir, `0600` socket) in `crates/cadio-app/src/agent/ap_server.rs` and wire `cadio agent ap [--document <path>] [--socket <path>]` in `crates/cadio-app/src/agent_cli.rs`.
- [x] Add unit tests and Unix-socket integration tests under `crates/cadio-app/tests/agent/` covering full tree traversal, RO write rejection, `/ctl` mutations, `stale_revision`, `allow_paths` refusal, `/plan/run` rollback, `/journal` chronological JSONL, and `/view/capture.png`.
- [x] Run `just fmt-check`, `just spec-check`, `just arch-check`, `just source-size`, `just deterministic-collections`, `just test-fast`, and `just test-agent`.

## Phase 2: Lightweight `⌘K` Floating Command Bar (Implemented in Wave 2)

- [x] Add thin `alan-app-sdk` dependency to `cadio-app` (zero heavy Alan crates; core crates untouched).
- [x] Implement lightweight `⌘K` floating command bar in `crates/cadio-app/src/shell_nsh/` (`alan_bar.rs` + `controls/palette.rs`) that lazy-spawns lifecycle-bound `alan host serve` with `--app-id cadio` and `--mount /mnt/cadio=<cadio.ap.sock>:rw`, live progress, and one-click Undo Alan rollback.
- [x] Verify real end-to-end `alan host serve --mount /mnt/cadio=<cadio.ap.sock>:rw` modeling loop and co-editing where a human edit wins (`stale_revision`).

# Tasks: `compact-mcp-agent-facade`

## 1. Wire `nsh-ui-agent` & `nsh-agent-mcp` into `cadio-app`
- [x] Add `nsh-ui-agent` and `nsh-agent-mcp` dependencies to `crates/cadio-app/Cargo.toml` (only in `cadio-app`; verify `just arch-check` and `just deny` pass).
- [x] Implement `CadioCatalogAdapter` and `CadioExecutorAdapter` over `session::Registry` and `mcp::Backend`, preserving domain grouping, `allow_paths` enforcement, journaling, and `if_revision` locking.

## 2. Compact Default Mode, `--raw-tools`, and Fused Extension Tools
- [x] Update `cadio mcp` CLI flags to default to compact facade mode (`cmd_catalog`, `cmd_exec`, `cadio_eval`, `cadio_inspect`) and add `--raw-tools` for 1:1 264-command enumeration.
- [x] Implement `cadio_eval` supporting single-turn transactional DSL / step execution + fused `out[]` export and inline PNG preview return (rolling back with zero disk writes on any failure or `path_refused`).
- [x] Implement `cadio_inspect` with delta-first body summaries (collapsing unchanged healthy bodies) and `sync:` staleness reporting relative to exported/captured revisions.

## 3. Public-Interface TDD & Negative Controls (`crates/cadio-app/tests/agent/`)
- [x] Add regression tests asserting compact `tools/list` serialized budget is `<= 8,000` bytes (~1,500–2,000 tokens including CAD extension tools) while `--raw-tools` still matches all 264 registry commands 1:1.
- [x] Add negative controls: `cadio_eval` with a path outside `allow_paths` refuses before mutation; `cadio_eval` with a mid-batch kernel refusal or `stale_revision` rolls back and writes zero output files; `cadio_inspect` reports `sync:` staleness after a mutation and clears it after re-export.
- [x] Run `just test-fast`, `just test-agent`, `just spec-check`, and update `skills/cadio/SKILL.md` to document compact mode and `--raw-tools`.

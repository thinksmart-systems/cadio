# Proposal: Compact MCP Agent Facade (`compact-mcp-agent-facade`)

## Why

Cadio's command registry currently exposes 264 typed commands across four equivalent channels (Desktop UI, Headless CLI, Unix Socket, and MCP). Today, `cadio mcp` (`crates/cadio-app/src/mcp.rs`) dumps every single registered command and its full JSON Schema flat into `tools/list`.

For LLM agents, loading 264 tool definitions consumes tens of thousands of prompt tokens before the first modeling turn, increases tool-selection errors on mid-sized models, and forces multi-turn imperative chatter (`doc.create_body` -> `doc.cut_hole` -> `doc.place` -> `observe.report` -> `view.capture` -> `doc.export_step`) where a single transactional turn would suffice.

Meanwhile, `nsh-ui-sdk` (`nsh-ui-agent` + `nsh-agent-mcp`) is adding a generic, UI-independent `CommandCatalog` / `CatalogMcpServer` progressive-disclosure facade (`compact-command-catalog-mcp`). Cadio should adopt that shared facade in `cadio-app` so all ThinkSmart NSH apps share one token-budgeted MCP protocol without inventing a second command vocabulary.

## What Changes

- **Long-term target vs. this deliverable**: Long-term, Cadio aims to unify both live-window semantic UI driving (`nsh_*`) and domain CAD execution on one token-efficient agent protocol. This change delivers the **compact progressive-disclosure MCP facade** for `cadio mcp` (both `--headless` and live-window forwarding) while preserving 1:1 registry fidelity and `--raw-tools` compatibility.
- **Default compact MCP mode (`<= 1,500` tokens in `tools/list`)**:
  - Adopt `nsh-ui-agent::catalog::CommandCatalog` + `nsh-agent-mcp::CatalogMcpServer` in `cadio-app` (core crates remain strictly free of `nsh-*` dependencies).
  - Expose `cmd_catalog` (domain summaries, fuzzy search, on-demand exact `ids[]` schema lookup) and `cmd_exec` (single or transactional batch execution with `if_revision` and atomic rollback) backed 100% by Cadio's authoritative 264-command registry.
  - Add Cadio-specific fused extension tools:
    - `cadio_eval`: evaluate a Rust DSL / Document Program snippet or typed command batch in one atomic transaction with optional `out: [...]` (writing STEP/STL/3MF/glTF/SVG/PDF inside `allow_paths` and returning inline PNG previews in the same turn).
    - `cadio_inspect`: read-only delta-first document/body observation, single-part drill-down, and `sync:` staleness indicators showing whether prior renders/exports are outdated relative to the current document revision.
  - Keep `cadio mcp --raw-tools` to enumerate all 264 registered commands 1:1 for legacy clients and contract-matrix parity tests.
- **Delta-first observation & staleness tracking**:
  - Track the last exported/captured revision per output target in the MCP session and emit concise `sync:` staleness markers when mutations invalidate earlier captures or exports.

## Impact

- Updates `openspec/specs/agent-surface/spec.md` (`The agent's verbs are the registry` + new compact facade, fused evaluation, and delta/staleness requirements).
- Refactors `crates/cadio-app/src/mcp.rs` to delegate MCP stdio framing and catalog routing to `nsh-agent-mcp` while keeping Unix socket (`cadio agent`) and headless CLI (`cadio run`) behavior unchanged.
- Preserves all path-scoping (`allow_paths`), `if_revision` human-precedence locking, and journaling guarantees.

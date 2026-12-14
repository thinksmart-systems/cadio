# Design: Compact MCP Agent Facade

## Dependency Direction & Layering

Preserves `docs/architecture.md` strictly:
- `cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, and `cadio-design` gain **zero** new dependencies.
- Only `cadio-app` depends on `nsh-ui-agent` and `nsh-agent-mcp` (and updates `scripts/rust-dependency-baseline.txt` + `deny.toml` if needed).

```text
cadio mcp [--headless] [--raw-tools] [--allow <dir>]
  └── cadio-app::mcp
        ├── CadioCatalogAdapter (implements nsh_ui_agent::CommandCatalog over Registry)
        ├── CadioExecutorAdapter (implements nsh_ui_agent::CommandExecutor over Backend)
        ├── CadioEvalTool (CustomToolHandler: transactional DSL/plan + fused out[] + inline PNG)
        └── CadioInspectTool (CustomToolHandler: delta-first observe + sync staleness)
              │
              ▼
        nsh_agent_mcp::CatalogMcpServer (stdio JSON-RPC 2.0)
```

## Key Design Decisions

1. **No Second Vocabulary**:
   - `CadioCatalogAdapter` projects every command directly from `session::Registry` grouped by its existing domain prefix (`doc`, `sketch`, `view`, `observe`, `plan`, `system`, `ui`, `agent`).
   - Every `cmd_catalog(ids=[...])` call returns the exact `command.params_schema()` and `command.result_schema()` declared by the registry.
   - `cadio mcp --raw-tools` continues to pass all existing 264-command contract matrix tests verbatim.
2. **Single-Turn Fused `cadio_eval`**:
   - Accepts `{ dsl?: string, steps?: ExecStep[], if_revision?: u64, strict?: bool, out?: string[], view?: "quad"|"front"|"right"|"top"|"iso", size?: u32 }`.
   - Executes inside one atomic transaction: any parse error, rule failure (in strict mode), or path-scope refusal rolls back the document completely and writes zero files.
   - Any `.png` entry in `out[]` is both written (when inside `allow_paths`) and returned inline as an MCP `image/png` content block alongside the compact delta text summary.
3. **Delta-First `cadio_inspect` & `sync:` Staleness**:
   - The MCP session tracks `last_observed_revision` and `artifact_revisions: BTreeMap<String, u64>`.
   - After a mutating call, unchanged healthy bodies are collapsed into a one-line count (`unchanged: 4 bodies`) while created/modified bodies report exact `id`, `faces`, `edges`, `volume`, `area`, and `bbox`.
   - If `current_revision > artifact_revisions[path]`, the summary appends `sync: stale(<path>@rev<old> vs rev<now>)`.
4. **Security & Co-Edit Invariants**:
   - Every path in `cadio_eval.out[]` is validated through the exact same `allow_paths` resolver used by `doc.export_*` before any mutation executes.
   - `if_revision` mismatch returns structured `stale_revision` and leaves both the document and disk untouched.

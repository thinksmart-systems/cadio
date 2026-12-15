## MODIFIED Requirements

### Requirement: The agent's verbs are the registry

The channel SHALL derive every exposed verb and parameter schema exclusively from the authoritative command registry without a second vocabulary. The Unix socket (`system.commands`) and `cadio mcp --raw-tools` SHALL enumerate every command 1:1; default `cadio mcp` compact mode SHALL expose the same registry through an O(1) progressive-disclosure facade (`cmd_catalog`, `cmd_exec`, `cadio_eval`, `cadio_inspect`).

#### Scenario: A command registered today is a tool today

- **WHEN** the tool list is requested via `system.commands` or `cadio mcp --raw-tools`
- **THEN** every id the command registry reports appears exactly once, with the parameter schema the command declared
- **AND** every listed tool names an id the registry has

#### Scenario: A tool call runs the command a person's click runs

- **WHEN** a tool is called with parameters (directly in raw mode or via `cmd_exec` in compact mode)
- **THEN** the same registry entry runs with those parameters
- **AND** the tool's result is that command's result, field for field

#### Scenario: Compact MCP mode keeps `tools/list` O(1) without losing registry access

- **WHEN** `tools/list` is requested from `cadio mcp` in default compact mode
- **THEN** `tools/list` returns `cmd_catalog`, `cmd_exec`, `cadio_eval`, and `cadio_inspect` within `<= 8,000` serialized JSON bytes
- **AND** calling `cmd_catalog` with any registered command id returns that command's exact parameter and result schema from the registry

## ADDED Requirements

### Requirement: Single-turn fused evaluation (`cadio_eval`) is atomic and path-scoped

`cadio_eval` SHALL evaluate a Rust DSL source or typed step batch and execute any requested `out[]` exports or captures within one transactional turn, validating every `out[]` path against `allow_paths` before mutating the document and returning `.png` captures inline as MCP image blocks.

#### Scenario: Fused build, export, and inline PNG preview succeed in one turn

- **WHEN** `cadio_eval` is called with valid geometry steps and `out: ["<allowed>/part.step", "<allowed>/preview.png"]`
- **THEN** the document advances once, both files are written inside `allow_paths`, and the tool response includes a compact delta summary plus an inline `image/png` block

#### Scenario: Out-of-scope output path refuses before any mutation

- **WHEN** `cadio_eval` is called with valid geometry steps and an `out[]` path outside `allow_paths`
- **THEN** it refuses with `path_refused`, writes no files, and leaves the document revision unchanged

### Requirement: Compact inspection reports delta-first observations and `sync:` staleness

`cadio_inspect` SHALL return delta-first summaries that collapse unchanged healthy bodies on multi-body edits and SHALL report `sync:` staleness markers whenever the document revision exceeds the revision of a previously exported or captured artifact in the session.

#### Scenario: Editing a body after export flags the prior artifact as stale

- **WHEN** a session exports `part.step` at revision `r` and subsequently mutates the document to revision `r + 1`
- **THEN** `cadio_inspect` reports `sync:` staleness naming `part.step` and both revisions
- **AND** re-exporting `part.step` at revision `r + 1` clears that staleness marker

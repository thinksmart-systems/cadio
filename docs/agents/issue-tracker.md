# Issue Tracker and Wayfinding

OpenSpec (`openspec/`) is the authoritative source for capability proposals,
architecture specs, and implementation task checklists.

## Conventions

- Apply the [OpenSpec scope rule](../../AGENTS.md#openspec-scope) before opening a change. Keep its tasks in the change directory and archive it with `openspec archive <change-id>` after acceptance on main.
- Keep transient local scratch notes outside tracked repository paths (e.g. under `$TMPDIR`).
- Validate all specifications with `just spec-check` before merging.

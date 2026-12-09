# Issue Tracker and Wayfinding

OpenSpec (`openspec/`) is the authoritative source for capability proposals,
architecture specs, and implementation task checklists.

## Conventions

- Keep capability changes and task checklists under `openspec/changes/<change-id>/`.
- Keep transient local scratch notes outside tracked repository paths (e.g. under `$TMPDIR`).
- Validate all specifications with `just spec-check` before merging.

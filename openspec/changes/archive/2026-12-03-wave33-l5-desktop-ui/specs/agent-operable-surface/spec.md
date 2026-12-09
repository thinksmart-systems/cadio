# agent-operable-surface Delta Specification (Wave 33 L5 Desktop UI)

## ADDED Requirements

### Requirement: Typed blend continuity parameter on fillet commands

`doc.fillet` (`FilletParams`) and `doc.fillet_variable` (`FilletVariableParams`) SHALL accept an optional `continuity` parameter typed as `BlendContinuityMode` (`"g1"` default, `"g2"` curvature-continuous), preserving full backwards compatibility with legacy `.cadio` records that omit `continuity` and preserving the `255`-command registry with `doc.partition` `.off_tile()`.

#### Scenario: Dispatch and replay G2 fillet commands with backwards-compatible schemas

- **WHEN** a caller invokes `doc.fillet` or `doc.fillet_variable` with `"continuity": "g2"`
- **THEN** the session dispatches to `cadio_kernel::blend::fillet_edges_g2` or `fillet_edges_variable_with_continuity(..., BlendContinuity::G2Curvature, ...)`, produces a validated body distinct from `G1`, and replays deterministically
- **AND** legacy `.cadio` records omitting `"continuity"` continue to validate and replay identically
- **AND** combining `"continuity": "g2"` with `chordal_width` or `overflow_mode` is refused explicitly at validation time

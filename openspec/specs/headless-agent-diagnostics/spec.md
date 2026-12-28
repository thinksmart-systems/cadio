# headless-agent-diagnostics Specification

## Purpose
Provide deterministic zero-GPU software previews, exact B-Rep geometric fact extraction, pairwise assembly contact diagnostics, and offline MCP replay benchmarks for headless and agent-driven workflows.

## Requirements

### Requirement: `cadio-viewer` SHALL provide a deterministic zero-GPU software preview renderer

`cadio-viewer` SHALL render single-view (`front`, `back`, `right`, `left`, `top`, `iso`) and 2x2 `quad` contact-sheet images directly from `DisplayScene` in pure safe Rust without requiring `wgpu`, a display server, or native GPU drivers, and repeated renders of the same scene and camera SHALL be byte-identical.

#### Scenario: Headless `view.capture` succeeds without a GPU or display server

- **WHEN** `view.capture` is called in a headless session with `backend: "software"` and `view: "quad"` at `512 x 512`
- **THEN** it returns a valid `512 x 512` PNG showing all four framed orthographic/isometric views with depth-occluded B-Rep feature edges
- **AND** calling `view.capture` twice with the same inputs produces byte-identical PNG bytes
- **AND** the document revision is unchanged

### Requirement: `cadio-kernel` SHALL compile exact B-Rep geometric facts and pairwise assembly contact graphs

`cadio-kernel` SHALL provide deterministic geometric fact extraction (`planes`, `cylinders` classified as exact `bore` vs `boss`, `symmetry`, and `wall_thickness`) and pairwise assembly contact classification (`INTERSECTING`, `CONTACT`, `NEAR_GAP`, `DISJOINT`) over exact B-Rep geometry, exposed read-only via `observe.facts` and `observe.lint`.

#### Scenario: Bored plate facts report exact analytic planes and bore diameter

- **WHEN** `observe.facts` runs on a 20 x 10 x 4 plate containing a radius-3 through-bore
- **THEN** it reports the exact `+z` and `-z` planar faces and a single `bore` cylinder with diameter `6.0` (within `1e-9`) and axis `[0, 0, 1]`
- **AND** the document revision is unchanged

#### Scenario: Assembly contact graph distinguishes contact, near-gap, and intersection

- **WHEN** `observe.lint` runs on an assembly containing a touching pair (gap `0.0`), a slightly separated pair (gap `0.05 mm`), and an overlapping pair (interference `1.0 mm`)
- **THEN** the contact graph classifies them as `CONTACT`, `NEAR_GAP`, and `INTERSECTING` respectively
- **AND** on a valid single-body or cleanly touching assembly with zero defects, `observe.lint` returns `{ "clean": true }` without spurious warnings

### Requirement: Deterministic offline benchmark replay SHALL gate MCP turn and token budgets

Cadio SHALL include an offline deterministic benchmark harness that replays compact MCP sessions against its mechanical benchmark parts and asserts closed-form volume, valid topology, and bounded MCP response size without invoking paid live LLM APIs during CI.

#### Scenario: Offline benchmark replay verifies geometry and token budget in CI

- **WHEN** the offline agent benchmark suite runs in CI
- **THEN** every benchmark part validates as a closed manifold matching its closed-form volume within tolerance
- **AND** median tool turns and serialized MCP response bytes remain within the declared budget ceilings

### Requirement: Multi-view review sheet returns visual and numeric evidence in one call

The command surface SHALL provide `observe.review_sheet`, a read-only command that renders a deterministic 2×2 contact sheet (`Iso`, `Top`, `Front`, `Right`), an optional section cutaway when requested, and a structured engineering summary (`body_count`, `clash_count`, `rule_failures`, `refusals`) in a single invocation. Invalid section specifications SHALL be refused with a structured error before rendering.

#### Scenario: Agent requests a four-view review sheet with section cutaway

- **WHEN** an agent calls `observe.review_sheet` with `{ "section": { "axis": "z", "offset": 0.0 } }` on a loaded assembly
- **THEN** the command returns a single 2×2 contact-sheet image, the Z-section image, and the structured clash/rule counts in one response without mutating document revision or undo history

#### Scenario: Invalid section axis is refused explicitly

- **WHEN** an agent calls `observe.review_sheet` with `{ "section": { "axis": "w", "offset": 0.0 } }`
- **THEN** the command fails with a typed `invalid_params` refusal naming the supported axes (`x`, `y`, `z`)

### Requirement: Comparison verdicts remain independently checkable offline

The comparison runner SHALL keep local evidence for each attempt and verify
its integrity before publishing a report, resuming or regrading. It SHALL
retain reported usage when file capture fails and block reuse of that run.

#### Scenario: Recheck an existing delivery

- **WHEN** a reviewer regrades a completed attempt offline
- **THEN** the verifier checks the retained delivery and a fresh native export where applicable, using the recorded requirements and required readers without changing the original evidence or invoking a model

#### Scenario: A trial loses its evidence

- **WHEN** a declared file changes or disappears during capture or before reporting
- **THEN** the runner refuses publication and cannot resume with incomplete evidence

#### Scenario: Partial files survive a timeout

- **WHEN** an attempt times out after writing files
- **THEN** the runner retains the available files and refuses to regrade the timeout as a completed attempt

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

### Requirement: Bind benchmark results to the executed trial

The benchmark scorer SHALL preserve the frozen manifest identity, execution mode, channel and attempt when recounting scores. Each represented channel SHALL retain the full scheduled task denominator.

#### Scenario: Recount a recorded benchmark

- **WHEN** the scorer reads a current scorecard for the same manifest
- **THEN** it recomputes totals from the recorded trials, retains missing tasks and reports each attempt separately
- **AND** an incomplete offline result or a false pass retains exit code 1
- **AND** it rejects older formats, a different manifest or conflicting trial identities with exit code 2 before publishing a score

#### Scenario: A recorded success contradicts its checks

- **WHEN** a trial claims a pass with an absent, unknown or unsuccessful required check
- **THEN** recounting rejects the inconsistent scorecard before publishing a score

#### Scenario: Headless replay and channel separation

- **WHEN** the user selects GUI or mixed input for an offline MCP replay
- **THEN** the runner refuses that label before invoking Cadio
- **WHEN** the same task passes in one channel and fails in another
- **THEN** the combined score includes two scheduled outcomes for that task and one success

### Requirement: Verify measured benchmark results

Recording and recounting SHALL apply the same frozen task limits to each credited stage. Missing or contradictory measurements SHALL prevent publication of a claimed success.

#### Scenario: Validate a geometric result

- **WHEN** a recorded edit, native reopen or STEP readback claims success
- **THEN** its own observations must satisfy the required body count, volume, extents, bore, wall, placement, fit and lint checks
- **AND** only near gaps between declared pairs may explain raw STEP lint findings before restoring fit declarations

#### Scenario: Failed edits and timeouts

- **WHEN** an edit fails but its native reopen or STEP readback succeeds
- **THEN** each successful stage requires its own recorded checks and measurements for credit
- **AND** a timeout retains its scheduled place and earns no stage credit

#### Scenario: Verify a refusal

- **WHEN** a negative control claims success
- **THEN** the required request must have been refused for an allowed reason on unchanged stock
- **AND** missing stock observations alone establish neither a correct refusal nor a confirmed change

#### Scenario: A later attempt contradicts a correct refusal

- **WHEN** a requested operation succeeds or a change to protected stock is measured
- **THEN** the task counts as a false pass even if the attempt times out or lacks its summary flag
- **AND** an earlier correct refusal cannot cancel the false pass

#### Scenario: The recorder stops after a completed operation

- **WHEN** an offline or live run stops before verification
- **THEN** retain completed requests and measured stock states
- **AND** keep the interruption status without granting a pass or querying a broken session

### Requirement: Draft edits remain distinct from verified outcomes

Both benchmark drivers SHALL distinguish successful edits of drafts from verified outcomes. Where the task permits draft edits, an observed lint failure SHALL exclude a trial from passes while preserving the edit result if all other required checks succeed. Missing lint evidence SHALL earn neither outcome.

#### Scenario: A placed assembly has a known interference

- **WHEN** the edit and both readbacks preserve all required geometry but the submitted STEP or a reopened assembly contains an interference
- **THEN** the score retains the draft in the denominator and reports the edit separately from passes

#### Scenario: A draft is shifted or missing an observation

- **WHEN** a required member moves out of bounds or a required observation is missing
- **THEN** the edit earns neither a pass nor draft credit in the initial score or a recount

### Requirement: Measure the position of requested features

Where the manifest specifies wall orientation, face area or exterior cylinder locations, the benchmark SHALL verify these features in world coordinates on the edit, native reopen and STEP readback. The comparison SHALL require independent STEP location evidence. The original and recomputed scores SHALL enforce the same checks.

#### Scenario: Matching mass and bounds conceal a moved feature

- **WHEN** a shell opens on the wrong side, a taper reverses, a boss shifts, a chamfer replaces a fillet, or a frame turns within its original bounds
- **THEN** unchanged volume and bounds cannot earn credit for the affected stage or the edit, including draft credit

#### Scenario: A centered cylinder has incorrect ends

- **WHEN** a full cylindrical wall ends short, has incomplete coverage or moves a rim center outside the position tolerance
- **THEN** the affected edit, reopen or STEP readback cannot earn credit even if the volume, diameter and midpoint match
- **AND** reversing the direction of an unchanged cylinder preserves the result

#### Scenario: Verify a feature on its intended assembly member

- **WHEN** the task specifies holes, cylinders or walls on placed assembly members
- **THEN** the scorer and each full STEP reader match the members independently by world bounds and check each feature only on its designated member
- **AND** linear feature measurements respect the assembly tolerance even if contacts still pass
- **AND** a correct refusal cannot earn credit for a submitted file with displaced features

### Requirement: Retain the edited parameter and its dependencies

For an existing-design task with a declared native parameter edit, the scorer SHALL check the named value and each required binding in the live document and on native reopen. After measuring the submitted state, it SHALL set the original value on the disposable reopened document and check the resulting binding values, original volume and original world bounds of every member. Recounts SHALL require the same observations for every credited native stage.

#### Scenario: Correct geometry with disconnected design intent

- **WHEN** the delivered and reopened STEP solids match but a binding is disconnected or a later placement prevents a member from returning on the reverse edit
- **THEN** the native edit receives no pass, draft or reopen credit
- **AND** the independent STEP result remains available separately

#### Scenario: Missing observations on a credited reopen

- **WHEN** a recorded native reopen claims success without measurements of the reverse edit
- **THEN** recounting rejects the claim even if the final edit failed for a separate reason

### Requirement: Cylindrical wall area

For each bore and boss, `observe.facts` SHALL report the area of the
edge-connected trimmed faces in square millimetres. If a contributing face
cannot be measured, the area SHALL be unavailable.

#### Scenario: A bore split into several faces

- **WHEN** adjoining cylindrical faces form one full straight bore
- **THEN** the wall area equals the circumference times its height

#### Scenario: A notch interrupts a bore

- **WHEN** a notch removes part of a wall while its axial and angular bounds remain unchanged
- **THEN** the measured area excludes the notch
- **AND** a full-wall task with reduced or unknown area cannot pass on any readback

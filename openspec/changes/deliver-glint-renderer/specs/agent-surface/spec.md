## ADDED Requirements

### Requirement: Glint preserves the two-mode command contract

The registry SHALL accept `glint`, `studio_rt` and `rt` for the same path-traced mode in `view.render_mode.mode` and `view.capture.render_mode`. Existing canonical results, persisted identifiers, controls and toggling SHALL remain compatible. Typed discovery SHALL describe accepted inputs and output names.

#### Scenario: Cross the UI, CLI and registry
- **WHEN** a client sets `glint` from Interactive then repeats with `rt` and `studio_rt`
- **THEN** the result mode is `studio_rt` each time, `changed` is true only for the first call and the native control displays Glint
- **AND** omitting mode toggles back to `interactive`, invalid values are refused without changes and `eval --render-mode glint` selects the same mode as `--render-mode rt`
- **AND** socket, compact MCP discovery and execution, raw registry calls and the viewer parser agree on the shared values with no third mode

### Requirement: Photographic settings are reusable view state

The registry SHALL expose `view.photography` with a closed schema for applying, saving, loading and resetting versioned photographic settings. The desktop SHALL use the same validated operation. View changes MUST leave CAD source, revision, selection, dirty state and undo history unchanged.

#### Scenario: Discover and apply one complete settings version
- **WHEN** a caller retrieves the command schema and supplies `op=apply` with a complete version 1 settings object
- **THEN** the schema identifies units, required fields, ranges and defaults for optical, lighting, background and finish inputs
- **AND** a successful response identifies the effective version, content digest, changed flag and limitations, while repeating an identical apply reports no change

#### Scenario: Reproduce an industrial shot
- **WHEN** a user configures a lens, focus, lighting, flags, exposure, background and finish orientation, saves a rig and loads it in another tab with matching geometry and assets
- **THEN** the effective settings, asset identities and fixed-seed capture agree at the same pose and output size
- **AND** subsequent edits and reset affect only the target tab, with no saved camera or GPU resources in the CAD document

#### Scenario: Reject a partial or unauthorized rig
- **WHEN** a request has unknown fields or version, nonfinite values, invalid units, duplicate light identifiers, missing or changed assets, a missing target or any path outside the caller's allowed roots
- **THEN** refuse with a field or resource reason and remediation before changing live settings or replacing any file, including nested references and symlink escapes

#### Scenario: Preserve the existing material distinction
- **WHEN** `view.material` changes a global display preset and then assigns a material name to a document entity
- **THEN** the global preset creates no undo entry, the entity assignment retains its existing dirty, undo and supported document round-trip semantics, and no asset payload or unsupported Rust source edit is silently persisted

### Requirement: Captures preserve deterministic output and disclose substitutions

Glint captures SHALL use an isolated snapshot, independent raw samples and a fixed seed, sharing physical inputs with the native viewport. They MUST preserve the existing PNG interfaces, size and projection rules, path policy and document immutability. A substituted preview MUST NOT claim Glint execution.

#### Scenario: Repeat a capture after unrelated work
- **WHEN** a client repeats the same inputs on the same build, device, driver and path after orbiting back, changing another tab or running a concurrent capture
- **THEN** the PNG bytes agree, with no desktop chrome, pointer or live temporal history, and the request override changes neither view mode nor interactive progress
- **AND** `spp` retains default 16 and range 1 through 512, `data`, `mime`, dimensions and optional `notes` retain their meanings, MCP returns one image payload and `/view/capture.png` still returns raw PNG or `Unsupported` if no adapter renders

#### Scenario: Retain engineering overlays in diagnostic captures
- **WHEN** a client captures a view with active Zebra, curvature, PMI or machining diagnostics
- **THEN** supported overlays follow the same pose and depth, while an incompatible combination reports the executed fallback in notes or refuses a strict request
- **AND** no diagnostic layer silently disappears and a photographic Share still remains free of diagnostic overlays

#### Scenario: Distinguish a software contact sheet from a traced view
- **WHEN** `quad` is requested with `auto` or `software`, or automatic capture has to use a software preview
- **THEN** the deterministic preview remains available, the response notes any Glint substitution and the execution record identifies software
- **AND** a forced GPU quad, missing forced GPU path or unsupported required effect yields an explicit refusal with a compatible alternative when available
- **AND** deterministic software review sheets remain available without a window or GPU

### Requirement: Execution observations identify the frame or request

The read-only `observe.ui` result SHALL expose bounded `render` state separating requested mode, available capabilities, latest submission and last confirmed presentation. Capture and evaluation SHALL attribute execution to their own requests. Unknown execution MUST remain unknown.

#### Scenario: Observe pending and fallback work
- **WHEN** pose B is pending while A is visible, or presentation confirmation is unavailable
- **THEN** the observation identifies A as displayed or reports no confirmed pose, never B on submission alone
- **AND** each known frame reports scene and pose identifiers, path, reconstruction method, sampling and output sizes, phase, valid sample count and degradation reason if any

#### Scenario: Run concurrent and headless requests
- **WHEN** a headless capture overlaps a native frame on a different path
- **THEN** the capture and CLI `rt_backend` and `rt_denoiser` observations reflect that capture alone, with no fabricated presentation time, capability guess or process-global last result
- **AND** querying observations does not initialize a window, trigger rendering or advance the document

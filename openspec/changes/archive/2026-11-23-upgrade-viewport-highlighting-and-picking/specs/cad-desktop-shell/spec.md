# Cad desktop shell

## Purpose

Define the observable Wave 2 viewport highlighting, cached GPU identity picking,
diagnostic refusal/finding highlighting, and Wave 1.5 shell interaction polish
requirements in `cadio-app` while preserving downlevel GPU compatibility, token
hygiene, and layered crate boundaries.

## ADDED Requirements

### Requirement: Multi-entity, individual-edge, and mode-complete GPU viewport highlighting

The GPU renderer SHALL highlight up to `MAX_HIGHLIGHTS` (`64`) concurrent faces,
individual edges (`edge_id`), and entities within a downlevel-compatible uniform
table using theme-token colours, SHALL preserve depth occlusion behind nearer
solids, and SHALL render highlights in `SeeThrough` and `Wireframe` while
emitting zero edges in unhighlighted `Shaded` mode.

#### Scenario: Concurrent multi-entity, multi-face, and preselection highlights under downlevel limits

- **WHEN** multiple committed picks (`selection.picks()`) and an active hover preselection (`selection.preselect()`) are supplied to `Renderer::set_highlights` up to `MAX_HIGHLIGHTS` (`64`) using linear theme-token colours (`Tokens::accent` with lighter hover preselection alpha on GPU, `Tokens::preview_face` on CPU fallback, and `Tokens::warning`)
- **THEN** all matching faces, edges, and entities highlight concurrently in one render pass on a `wgpu::Limits::downlevel_defaults()` device without storage buffers
- **AND** when two highlight entries address the same fragment, the earlier entry in slice order takes precedence

#### Scenario: Individual edge highlight uses per-edge edge_id without highlighting adjacent faces

- **WHEN** a specific edge of a body is targeted with `HighlightKind::Edge` (or `PickKind::Edge`)
- **THEN** only the quads of that edge matching `edge_id` are tinted in the highlight pass, leaving neighbouring faces and sibling edges unhighlighted
- **AND** targeting a face with `HighlightKind::Face` continues to outline its bounding edges while washing only that face

#### Scenario: Highlights appear in SeeThrough and Wireframe while unhighlighted Shaded draws zero lines

- **WHEN** a highlight is active in `SeeThrough` (`ghost = true`) or `Wireframe` (`faces = false, edges = true`)
- **THEN** `SeeThrough` renders both translucent face/entity highlight washes and edge outlines, and `Wireframe` renders highlighted edge lines with zero filled face pixels
- **AND** when `highlights` is empty in `Shaded` mode (`faces = true, edges = false`), `Renderer::render` emits zero edge line pixels

#### Scenario: Highlighted faces and edges remain occluded behind nearer solid bodies

- **WHEN** a highlighted face, edge, or entity sits behind a nearer opaque solid body along a view ray
- **THEN** depth testing against the solid depth buffer prevents any highlight accent pixels from painting inside the nearer body's covered interior

### Requirement: Cached GPU identity picking across stationary frames

`Renderer::pick` SHALL cache the full `R32Uint` identity image keyed on
`(mesh_generation, view_projection, size)` using reusable readback buffers so
repeated picks on an unchanged mesh and stationary camera perform zero GPU
render passes and zero blocking `device.poll` calls, and SHALL invalidate
deterministically when mesh geometry, camera projection, or target size changes.

#### Scenario: Repeated picks on a stationary scene and camera reuse the cached identity image

- **WHEN** `Renderer::pick` is queried multiple times across distinct viewport coordinates with the same `Mesh` (`generation`), identical `view_projection` matrix, and unchanged renderer dimensions
- **THEN** only the first query executes the `picking` GPU pass and `device.poll` (`pick_passes()` increments by `1`)
- **AND** subsequent queries return identical `(entity, face)` hits or `None` directly from cached memory with zero additional GPU passes or polls

#### Scenario: Pick cache invalidates deterministically on mesh, camera, or size changes

- **WHEN** a new `Mesh` is uploaded (new `generation`), `view_projection` changes, or the renderer is recreated at a new viewport size
- **THEN** the next `Renderer::pick` call executes one fresh identity pass for the updated state rather than returning stale identities
- **AND** out-of-bounds coordinates or empty meshes (`mesh.count == 0`) return `None` without submitting invalid GPU work

### Requirement: Diagnostic viewport highlighting for failing design findings and active command refusals

Failing `design:finding:*` findings and active command refusals (`panel:refusal`,
`report:refusal:*`) SHALL highlight offending scene entities in `Tokens::warning`
on both GPU and CPU fallback viewport paths, and SHALL clear deterministically
when resolved, escaped, or selected away.

#### Scenario: Failing design findings highlight offending entities on GPU and CPU paths

- **WHEN** an opened design project reports one or more `design:finding:*` entries with `outcome != "ok"`
- **THEN** every visible scene entity matching a failing finding (by exact feature id, part prefix, or `" ↔ "` fit/interference pair name) is highlighted in `Tokens::warning` on both the GPU render path and the CPU fallback `sheet()` path
- **AND** when the design is edited and reloaded so the finding passes (`"ok"`), or the project is replaced or closed, the warning highlight clears

#### Scenario: Active command refusals highlight offending entities and clear deterministically

- **WHEN** a command or `ui.task_commit` is refused (surfacing `panel:refusal` or `report:refusal:*`) or a pending feature carries `pending.error`
- **THEN** offending entities referenced by the command parameters, active `TaskState`, refusal text, or `pending` body are highlighted in `Tokens::warning` on both GPU and CPU fallback paths even if currently selected
- **AND** the active refusal warning clears deterministically when resolved by a succeeding command or parameter fix, when cancelled/escaped (`ui.escape`, `ui.task_cancel`, `doc.cancel_body`), or when selection moves or clears via a committed `select.*` command (while hover `select.hover*` preserves the diagnostic)

### Requirement: Wave 1.5 palette refusal retention, task exclusivity, fillet edge reset, and text input isolation

The shell SHALL keep the command palette open with inline `picker:refusal` on
unavailable commands while closing for `confirm:open`, SHALL enforce mutual
exclusion between `Session::pending` and `Shell::task`, SHALL clear stale
`doc.fillet` `edges` when `id` changes via `ui.task_param`, SHALL isolate
`task:input:{key}` from multi-char shortcuts, and SHALL drop unused `Choice::Command.short`.

#### Scenario: Palette keeps open with inline picker refusal on unavailable commands and closes for unsaved-work confirmation

- **WHEN** the user activates an unavailable command in the command palette via `Enter`, click, or `ui.palette_run`
- **THEN** the palette remains open displaying `picker:refusal` with the command's unavailability reason in `Tokens::warning` and leaves the document unchanged
- **AND** when opening a document from the palette or picker triggers `confirm:open` due to unsaved changes, the palette closes so `confirm:open` and `confirm:cancel` remain unobstructed

#### Scenario: Pending body build and parameter task card are mutually exclusive

- **WHEN** a parameter task card is opened via `ui.task` while `Session::pending` is active, or `doc.begin_body` / `doc.begin_cylinder` / `doc.begin` starts a pending build while `Shell::task` is open
- **THEN** the previously active workflow is cancelled cleanly before activating the new one so `Session::pending` and `Shell::task` never coexist
- **AND** pressing `Enter` (`doc.commit_body`) or `Escape` (`ui.escape`) acts strictly on the visible workflow

#### Scenario: Changing fillet target via ui.task_param clears stale edge indices

- **WHEN** a `doc.fillet` task card has seeded `edges` indices for one body and the user switches `id` to another body via `ui.task_param`
- **THEN** stale `edges` from the previous body are removed (or re-derived solely from explicit edge picks belonging to the new target `id`) before `ui.task_commit` executes

#### Scenario: Focused task text input isolates multi-char shortcuts and drops unused Choice command short

- **WHEN** a `task:input:{key}` text field inside an open task card has focus
- **THEN** printable characters edit the field, `Enter` commits (`ui.task_commit`), `Escape` unfocuses/cancels, and multi-character shortcuts (`tab`, `shift-delete`, `ctrl-z`, `ctrl-n`, `ctrl-o`, `ctrl-k`) do not mutate selection or document state
- **AND** `Choice::Command` contains no dead `short` field requiring `#[allow(dead_code)]`

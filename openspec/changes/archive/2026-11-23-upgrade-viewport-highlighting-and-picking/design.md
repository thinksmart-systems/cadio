# Design

## Dependency boundaries and architectural invariants

Per `docs/architecture.md` and `just ui-layering`, `cadio-app/src/gpu.rs` is the
only module in the workspace that names `wgpu`, `cadio-app/src/session/` remains
free of `gpui`, `winit`, and `wgpu`, and `cadio-model`, `cadio-kernel`,
`cadio-exchange`, and `cadio-viewer` are unchanged. Every colour passed to the
GPU renderer or painted on the CPU fallback canvas derives from `theme::Tokens`
in `crates/cadio-app/src/theme.rs` (`just ui-tokens`), and every typography size
comes from `Tokens::text_*` (`just ui-type`).

`shared_device()` in `gpu.rs` continues to request
`wgpu::Limits::downlevel_defaults()` without storage buffers. Multi-highlight
state therefore travels inside the existing `@group(0) @binding(0)` uniform
buffer within downlevel uniform buffer size limits.

## GPU multi-highlight table and edge identity (`crates/cadio-app/src/gpu.rs`)

### Public API

- `pub const MAX_HIGHLIGHTS: usize = 64;`
- `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum HighlightKind { Face, Edge, Entity }`
- `#[derive(Clone, Copy, Debug, PartialEq)] pub struct Highlight { pub kind: HighlightKind, pub entity: u32, pub index: u32, pub rgba: [f32; 4] }`
- `Renderer::set_highlights(&self, highlights: &[Highlight])` stores up to
  `MAX_HIGHLIGHTS` entries in slice precedence order (first matching entry wins
  for a fragment matching multiple entries).
- `Renderer::set_highlight(&self, identity: u32, rgba: [f32; 4])` remains as a
  compatibility wrapper: `identity == 0` clears the highlight list, while a
  non-zero packed face identity unpacks `(entity, face)` into a single
  `Highlight { kind: HighlightKind::Face, entity, index: face, rgba }`.
- `Renderer::identity(entity: u32, face: usize) -> u32` and `pack(entity, face)`
  mask `(face as u32) & 0xffff`.

### Vertex layout and edge identity

- `Vertex` (`#[repr(C)]`, 48 bytes) adds `edge_id: u32` at `@location(5)`
  (byte offset 44, `wgpu::VertexFormat::Uint32`), forwarded flat through `HOut`
  (`@location(1) @interpolate(flat) edge_id: u32`).
- Face triangles (`push_polygon`, `push_band`, empty dummy vertex) emit
  `id = pack(visible, owner)` and `edge_id = 0`.
- Edge quads (`push_line` in `Renderer::upload`) emit `id = pack(visible, owner)`
  (so `HighlightKind::Face` continues to outline every edge bounding that face)
  and `edge_id = pack(visible, edge_index)` where `edge_index` is the edge's
  0-based index in `SceneEntity::edges`.

### Downlevel-safe uniform buffer and WGSL shaders

- `#[repr(C)] struct GpuHighlight { identity: u32, kind: u32, _pad: [u32; 2], colour: [f32; 4] }`
  (32 bytes — valid 16-byte stride inside WGSL `uniform` arrays):
  - `kind == 1` (`Face`): `identity = pack(entity, index as usize)`
  - `kind == 2` (`Edge`): `identity = pack(entity, index as usize)`
  - `kind == 3` (`Entity`): `identity = (entity + 1) << 16`
- `#[repr(C)] struct Uniforms` (`2176` bytes) holds `view_projection`, `light`,
  `edge_colour`, `viewport`, `highlight_count: u32`, `_padding: [u32; 3]`, and
  `highlights: [GpuHighlight; MAX_HIGHLIGHTS]`.
- `fs_highlight_face` scans `0..min(highlight_count, 64)`, matching
  `(h.kind == 1u && in.id == h.identity) || (h.kind == 3u && (in.id >> 16u) == (h.identity >> 16u))`,
  and returns the first match's `vec4<f32>(h.colour.bgr, h.colour.a)` or
  `discard;`.
- `fs_highlight_line` scans `0..min(highlight_count, 64)`, matching
  `(h.kind == 1u && in.id == h.identity) || (h.kind == 2u && in.edge_id == h.identity) || (h.kind == 3u && (in.id >> 16u) == (h.identity >> 16u))`,
  and returns the first match's `vec4<f32>(h.colour.bgr, min(max(h.colour.a, h.colour.a * 2.2), 1.0))`
  or `discard;`.
- `vs_highlight_edge` preserves `expand(in, 0.0)` and both highlight pipelines
  keep `DepthCompare::LessEqual` with `depth_write_enabled: Some(false)` so
  occluded highlights behind nearer solid faces paint zero accent pixels.

### Display-mode gating in `Renderer::render`

- `has_face_highlights = highlights.iter().any(|h| matches!(h.kind, HighlightKind::Face | HighlightKind::Entity))`
- `has_any_highlights = !highlights.is_empty()`
- Run `highlight_faces` when `has_face_highlights && mesh.count > 0 && (faces || ghost)`.
  This paints face/entity washes in `Shaded`, `ShadedEdges`, and `SeeThrough`,
  while keeping `Wireframe` (`!faces && !ghost`) free of face fills.
- Run `highlight_lines` when `has_any_highlights && mesh.edge_count > 0 && (edges_on || faces || ghost)`.
  This draws highlighted face outlines, individual edges, and entity edges in
  all four modes (`Shaded`, `ShadedEdges`, `Wireframe`, `SeeThrough`), while
  `Shaded` (`edges_on == false`) draws zero edge pixels when `highlights` is
  empty.

## Cached `Renderer::pick` and reusable readback buffers (`crates/cadio-app/src/gpu.rs`)

- Every `Mesh` created by `Renderer::upload` receives a unique monotonic
  `generation: u64` from `static NEXT_MESH_GENERATION: AtomicU64`.
- `Renderer` holds:
  - `pick_cache: RefCell<Option<PickCache>>` storing `(mesh_generation: u64, matrix_bits: [[u32; 4]; 4], ids: Vec<u32>)`,
  - `pick_readback: RefCell<Option<wgpu::Buffer>>` lazily allocated for full
    `(width, height)` `R32Uint` readback aligned to
    `wgpu::COPY_BYTES_PER_ROW_ALIGNMENT` (256 bytes),
  - `frame_readback: RefCell<Option<wgpu::Buffer>>` lazily allocated for
    `Renderer::render`,
  - `pick_passes: Cell<u64>` exposed via `pub fn pick_passes(&self) -> u64`.
- `Renderer::pick(&self, mesh: &Mesh, view_projection: [[f32; 4]; 4], x: u32, y: u32) -> Option<(u32, u32)>`:
  1. Bounds-checks `x < self.width && y < self.height`; out-of-bounds coordinates
     return `None` without touching GPU work.
  2. Converts `view_projection` to exact bit patterns `matrix_bits`.
  3. On cache hit (`mesh.generation == cached.mesh_generation && matrix_bits == cached.matrix_bits`),
     looks up `cached.ids[y * width + x]` and unpacks if non-zero — performing
     zero GPU passes and zero blocking `device.poll` calls.
  4. On cache miss:
     - If `mesh.count == 0`, caches `vec![0; (width * height) as usize]` without
       submitting a GPU pass and returns `None`.
     - Otherwise runs `self.picking` once, copies the entire `(width, height)`
       `R32Uint` attachment into `pick_readback`, maps and polls once, strips
       row padding into `Vec<u32>`, unmaps, increments `pick_passes`, populates
       `pick_cache`, and unpacks `(x, y)`.
  5. Resizing the viewport rebuilds `Renderer` in `Shell::gpu_prepare`, creating
     a fresh `Renderer` with an unpopulated `pick_cache`.

## Diagnostic viewport highlighting (`crates/cadio-app/src/shell/mod.rs`)

### Offending entity resolution and handles

1. **Failing `design:finding:*` findings:**
   When `Session::design()` holds an open `design::Project`, every row in
   `project.findings` with `finding.outcome != "ok"` resolves offending visible
   scene entities (`drawn(entity)`):
   - Exact feature ID match (`entity.id == finding.entity`),
   - Part prefix match (`entity.id.starts_with(&format!("{}/", finding.entity))`),
   - Fit/interference pair match (`finding.entity.split(" ↔ ")`, trimming any
     `#<n>` instance suffix and matching exact ID, `part/` prefix, or trailing
     occurrence/definition segment).
2. **Active command refusals (`panel:refusal`, `report:refusal:*`):**
   - `properties()` wraps the header active refusal notice in
     `named("panel:refusal", ...)` styled with `Tokens::warning` when active, and
     names each refusal row inside `report:refusals` as `report:refusal:{index}`.
   - When a command refuses (`Outcome::Refused`, refused `ui.task_commit`, or
     `Session::pending().is_some_and(|p| p.error.is_some())`), `Shell` records
     offending entity IDs resolved from:
     - Entity parameter keys (`"id"`, `"ids"`, `"target"`, `"tool"`, `"a"`,
       `"b"`, `"entity"`, `"definition"`) in the refused call or active
       `TaskState.params`,
     - `session::PENDING_ID` (`"pending"`) when a pending preview carries
       `pending.error`,
     - Feature IDs quoted in backticks in the refusal text matching existing
       features, or active selection when a selection-bound command refuses.

### Deterministic clearing rules

- Active command refusal highlights clear deterministically when:
  - **Resolved:** a subsequent mutating/task/design command (`doc.*`,
    `ui.task_commit`, `design.*`) succeeds, or `ui.task_param` /
    `doc.set_pending_param` clears the error state.
  - **Escaped:** `ui.escape`, `ui.task_cancel`, or `doc.cancel_body` runs.
  - **Selected away:** a committed selection change (`select.entity`,
    `select.face`, `select.at`, `select.next`, `select.clear`) changes or
    clears selection. Hover preselection (`select.hover*`) does not clear an
    active refusal so inspecting the scene does not discard diagnostics.
- Failing `design:finding:*` highlights track `project.findings` (`outcome != "ok"`)
  and clear when edits/reloads turn those findings `"ok"`, when the design
  project is replaced/closed (`doc.new`, `doc.open`), or when dismissed by
  `ui.escape`.

### GPU and CPU fallback rendering parity

- **GPU (`Shell::render_gpu`):** builds a `Vec<Highlight>` (capped at
  `MAX_HIGHLIGHTS`) from:
  1. Active hover preselection (`selection.preselect()`) in a translucent
     `Tokens::accent` tint (`HighlightKind::Face` or `HighlightKind::Edge`),
  2. Active diagnostic warning entities (failing findings + active refusal
     entities) as `HighlightKind::Entity` in `Tokens::warning`, so offending
     entities still show warning styling even if currently selected,
  3. Committed selection picks (`selection.picks()`) as `HighlightKind::Face` or
     `HighlightKind::Edge` in `Tokens::accent` (showing all committed picks
     concurrently alongside hover preselection).
- **CPU fallback (`sheet()`):** `SheetOptions` carries the resolved diagnostic
  warning entity IDs. When `!faces_on_gpu`, entities matching active diagnostic
  warning IDs receive `Tokens::warning` face/edge styling and warning overlay
  wash/stroke, clearing under the exact same rules as GPU rendering.

## Wave 1.5 shell interaction polish (`crates/cadio-app/src/shell/mod.rs`)

1. **Inline `picker:refusal` and `confirm:open` compatibility:**
   - `Picker` holds `refusal: Option<String>`.
   - `picker_open_selected` and `Shell::call("ui.palette_run", ...)` do not
     clear `self.picker` before executing the target entry.
   - If the command is unknown or `unavailable_reason(&self.session).is_some()`,
     `self.picker` remains open with `picker.refusal = Some(...)`, rendered in
     `picker_overlay` as `named("picker:refusal", ...)` in `Tokens::warning`,
     and `self.last_outcome` records the refusal without mutating the document.
   - If opening a document (`Choice::Document` / `Choice::Path`) triggers
     `self.confirm` (`confirm:open` for unsaved changes), `self.picker` closes
     (`None`) so the confirmation bar is unobstructed.
   - Typing (`picker_push`, `backspace`) or moving cursor (`up`, `down`) clears
     stale `picker.refusal`.
2. **Mutual exclusion between `Session::pending` (`Build body`) and `Shell::task`:**
   - Succeeding `ui.task` cancels any active `self.session.cancel_pending()`.
   - Succeeding `doc.begin_body`, `doc.begin_cylinder`, or `doc.begin` calls
     `self.cancel_task()`.
   - `self.session.pending().is_some()` and `self.task.is_some()` can never
     both be true simultaneously.
3. **Clearing stale `doc.fillet` `edges` on target `id` change:**
   - Inside `Shell::call("ui.task_param", ...)`, when `task.command == cadio_model::commands::FILLET`
     and `key == "id"`, look up `selected_vertical_edges(new_id)`: if explicit
     edges on `new_id` are selected, update `task.params["edges"]`; otherwise
     remove stale `"edges"` from `task.params`.
4. **`task:input:{key}` multi-char shortcut isolation & dead field cleanup:**
   - Remove `#[allow(dead_code)] short: &'static str` from `Choice::Command`.
   - In `on_action(RunCommand)` while `task.focused_text` is `Some(text_key)`,
     handle `doc.commit_body` (`ui.task_commit`), `ui.escape`
     (`handle_task_text_escape`), and single-character printable shortcuts
     (`key.chars().count() == 1` -> `append_task_text`), and consume all other
     bound multi-character shortcuts (`tab`, `shift-delete`, `ctrl-z`, etc.) as
     no-ops so they never alter selection or document state while typing into
     `task:input:{key}`.

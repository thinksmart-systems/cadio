# Proposal

## Why

Wave 1 unlocked the typed command catalogue, schema-driven task cards, and
scrollable workspace panes inside `cadio-app`. Four viewport-feedback, picking,
and shell-interaction gaps remain directly observable to users and automated
tests:

- **Single-target, face-only GPU highlighting and blind display modes (`gpu.rs`, `shell/mod.rs`).**
  `Renderer` currently stores a single `highlight_id: u32`, `Shell::render_gpu`
  passes only `selection.preselect().or_else(|| selection.picks().first())`,
  edge vertices in `push_line` carry only the owning face identity rather than
  an edge identity (`edge_id`), and `Renderer::render` gates both
  `highlight_faces` and `highlight_lines` on `!ghost && faces`. Consequently,
  multi-entity selections only highlight one item, hover preselection hides
  committed selection, picking an individual edge highlights its adjacent face,
  and `SeeThrough` and `Wireframe` modes render zero GPU highlights.
- **Uncached per-hover GPU identity readbacks (`gpu.rs`).**
  Every call to `Renderer::pick` runs a full `self.picking` render pass,
  allocates a fresh 256-byte readback buffer, copies one pixel, and blocks on
  `device.poll(wgpu::PollType::wait_indefinitely())` even while the pointer moves
  across a stationary camera and unchanged mesh.
- **Diagnostic findings and command refusals absent from the 3D viewport (`shell/mod.rs`).**
  Failing `design:finding:*` rows in the design pane and active command refusals
  surfaced in the properties panel or report remain text-only, without
  highlighting offending entities in `Tokens::warning` on the GPU or CPU
  fallback viewport paths.
- **Wave 1.5 shell interaction edge cases (`shell/mod.rs`).**
  Four subtle UX bugs surfaced during Wave 1 verification:
  1. `picker_open_selected` and `ui.palette_run` close `self.picker` even when
     an unavailable command is activated instead of keeping the palette open with
     an inline `picker:refusal` notice (while still needing to close cleanly
     when `doc.open` raises `confirm:open` over unsaved changes).
  2. `Session::pending` (`Build body`) and `Shell::task` do not cancel each
     other, allowing a hidden task card to intercept `Enter` or `ui.escape`.
  3. Changing `doc.fillet` target `id` via `ui.task_param` retains stale
     `edges` indices seeded from the prior body.
  4. Focused `task:input:{key}` text fields suppress only single-character
     bindings in `RunCommand`, allowing multi-char shortcuts (`tab`,
     `shift-delete`, `ctrl-z`, etc.) to execute behind the text field, and
     `Choice::Command.short` sits unused under `#[allow(dead_code)]`.

Longer-term capabilities — non-blocking cross-frame async `gpu_pick` scheduling,
3D viewport drag gizmos/manipulators with fast preview separation, a contextual
`SketchGraph` constraint canvas, GPU section planes with caps, orthographic
projection / Normal-To camera modes, and B-rep vertex picking (`PickKind::Vertex`)
— require deeper viewer, kernel, or frame-loop work and remain explicitly
deferred beyond Wave 2.

## What Changes

Scope is strictly **`crates/cadio-app/`** (`src/gpu.rs`, `src/shell/mod.rs`,
and `tests/`), with **zero changes to `cadio-model`, `cadio-kernel`,
`cadio-exchange`, `cadio-viewer`, or `crates/cadio-app/src/session/`**, and
preserving `wgpu::Limits::downlevel_defaults()`, `just ui-tokens`,
`just ui-type`, `just ui-layering`, and `just naming`:

- **GPU multi-highlight table, individual edge identity, and mode coverage (`gpu.rs`):**
  Replace the single-slot highlight uniform with a fixed `MAX_HIGHLIGHTS = 64`
  uniform table compatible with `wgpu::Limits::downlevel_defaults()` (no storage
  buffers), add per-edge `edge_id` vertex data, support `HighlightKind::{Face, Edge, Entity}`,
  preserve depth occlusion behind nearer solid faces, and enable highlights in
  `SeeThrough` and `Wireframe` while preserving zero edge lines in `Shaded` when
  nothing is highlighted.
- **Cached `Renderer::pick` and reusable readback buffers (`gpu.rs`):**
  Tag every uploaded `Mesh` with a monotonic `generation: u64`, cache the full
  `R32Uint` identity readback per `(mesh_generation, view_projection, size)` in
  a lazily reused readback buffer so repeated picks on a stationary camera and
  mesh perform zero GPU passes and zero blocking `device.poll`, and invalidate
  deterministically on mesh, camera, or size changes.
- **Diagnostic viewport highlighting (`shell/mod.rs`):**
  Feed multi-selection, hover preselection, and `Tokens::warning` diagnostic
  highlights into both `Renderer::set_highlights` (GPU) and `sheet()` (CPU
  fallback) for failing `design:finding:*` findings and active command refusals
  (`panel:refusal`, `report:refusal:*`), clearing deterministically when
  resolved, escaped, or selected away.
- **Wave 1.5 shell polish (`shell/mod.rs`):**
  Keep the palette open with inline `picker:refusal` on unavailable commands
  while closing it for `confirm:open`; enforce mutual exclusion between
  `Session::pending` and `Shell::task`; clear/re-sync stale `doc.fillet`
  `edges` when `id` changes via `ui.task_param`; isolate `task:input:{key}`
  from multi-char shortcuts; and remove unused `Choice::Command.short`.

## Capabilities

### Modified Capabilities

- `cad-desktop-shell`: multi-entity, individual-edge, and mode-complete GPU
  viewport highlighting (`MAX_HIGHLIGHTS = 64` downlevel-safe uniform table);
  cached `Renderer::pick` identity readback; `Tokens::warning` diagnostic
  viewport highlights for failing `design:finding:*` findings and active command
  refusals (`panel:refusal`, `report:refusal:*`) across GPU and CPU paths; and
  Wave 1.5 palette, task exclusivity, fillet target edge, and text-input polish.

## Impact

- Modified files are confined to `crates/cadio-app/src/gpu.rs`,
  `crates/cadio-app/src/shell/mod.rs`, and new/updated integration tests under
  `crates/cadio-app/tests/` (such as `gpu_highlights_wave2.rs` and
  `shell_ux_wave2.rs`).
- Dependency direction in `docs/architecture.md` and `just ui-layering` is
  preserved: `gpu.rs` remains the sole module naming `wgpu`, `session/` stays
  free of UI/GPU imports, and no core crate changes.

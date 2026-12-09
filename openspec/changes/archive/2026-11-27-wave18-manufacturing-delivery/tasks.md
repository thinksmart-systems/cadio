# Tasks

## 1. OpenSpec

- [x] 1.1 Author `openspec/changes/wave18-manufacturing-delivery/` (`proposal.md`, `design.md`, `tasks.md`, `specs/cadio-architecture/spec.md`, `specs/design-source/spec.md`, `specs/cad-desktop-shell/spec.md`) and validate with `just spec-check`.

## 2. Exact Kernel HLR Projection (`crates/cadio-kernel`)

- [x] 2.1 Implement `crates/cadio-kernel/src/hlr.rs` (`pub mod hlr;`) with `ProjectionView`, `ProjectedEdgeKind::{Visible, Hidden, Silhouette}`, `ProjectedCurve2D::{Line, Arc, Circle}`, `ProjectedSegment`, `DrawingProjection`, and `OrthographicSheet`.
- [x] 2.2 Implement `project_body`, `project_scene`, and `orthographic_sheet` with analytic cylinder/cone/sphere silhouettes, deterministic 2D edge-vs-face occlusion splitting, collinear span merging, and order-independent deduplication.
- [x] 2.3 Add `crates/cadio-kernel/tests/hlr.rs` covering box ortho/iso views, cylinder silhouettes, through/blind bore hidden lines, multi-body partial occlusion splits, and byte-for-byte determinism.

## 3. Pure-Rust Exchange Formats (`crates/cadio-exchange`)

- [x] 3.1 Implement zero-dependency **3MF** Core 1.2.3 writer and `read_3mf` (OPC/ZIP STORE + IEEE CRC-32, units, `<basematerials>` sRGB colors, multi-body meshes, `<build><item transform=...>`) and tests.
- [x] 3.2 Implement zero-dependency **DXF R12** (`AC1009`) writer and `read_dxf` (`$INSUNITS`, `VISIBLE`/`HIDDEN`/`SILHOUETTE`/`PROFILE` layers, `LINE`/`ARC`/`CIRCLE`) and tests.
- [x] 3.3 Implement zero-dependency **SVG 1.1** writer and 4-view third-angle orthographic engineering sheet + title block (`viewBox` in mm, layered `<g>` groups) and tests.

## 4. Rule-Gated Design Delivery (`crates/cadio-design`)

- [x] 4.1 Extend `Manifest` `[export]` (`Exports`) and `crates/cadio-design/src/export.rs` (`Checked::export_3mf`, `Checked::export_dxf`, `Checked::export_svg`) gated identically by design rules and atomic pre-write checks alongside `step` and `stl`.
- [x] 4.2 Add public-interface tests in `crates/cadio-design/tests/` verifying `Manifest` `[export]` format parsing, rule-failure export blocking, unclosed-mesh refusal, and valid `3mf`/`dxf`/`svg` emission.

## 5. Desktop Shell Export & HLR Integration (`crates/cadio-app`)

- [x] 5.1 Register `#[serde(deny_unknown_fields)]` `doc.export_3mf`, `doc.export_dxf`, `doc.export_svg` (reviewed in `scoped_commands`), and path-free read-only `.off_tile()` `observe.hlr_projection` in `crates/cadio-app/src/session/builtin.rs`.
- [x] 5.2 Add `3MF`, `DXF`, and `SVG` controls in `ribbon:section:File` backed by curated inline SVG `CadioIcon` entries (zero `IconName`) preserving `112 px` / `66 px` fixed chrome.
- [x] 5.3 Add public-interface tests in `crates/cadio-app/tests/` covering export commands, `the_scoped_commands_are_the_reviewed_ones`, `observe.hlr_projection`, Ribbon `File` controls, and chrome invariants.

## 6. Verification

- [x] 6.1 Verify `just fmt-check`, `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just spec-check`, `cargo clippy --workspace --all-targets --offline --locked -- -D warnings`, and affected crate tests.

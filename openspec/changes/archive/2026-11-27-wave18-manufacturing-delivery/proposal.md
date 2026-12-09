# Change: Wave 18 Manufacturing Delivery (3MF, DXF R12, SVG 1.1, and Exact Kernel HLR Projection)

## Why

Cadio currently exports only single-body `STEP` and `STL` files and lacks a kernel-owned exact B-Rep Hidden-Line Removal (HLR) projection engine or manufacturing drawing/3D-print delivery formats. Engineers and downstream fabrication workflows require:

1. **Exact deterministic 2D engineering projections (`cadio-kernel::hlr`)**: Projecting B-Rep bodies and multi-body scenes into canonical third-angle orthographic and isometric views with exact `Line`/`Arc`/`Circle` primitives, analytic `Silhouette` generators, and deterministic 2D edge-vs-face occlusion classification (`Visible`, `Hidden`, `Silhouette`).
2. **Zero-dependency pure-Rust manufacturing formats (`cadio-exchange`)**: **3MF** Core 1.2.3 (OPC/ZIP STORE + IEEE CRC-32, units, `<basematerials>` sRGB colors, multi-body meshes, `<build><item transform=...>`, and `read_3mf`), **DXF R12** (`AC1009`, `$INSUNITS`, layered `LINE`/`ARC`/`CIRCLE`, and `read_dxf`), and **SVG 1.1** (exact mm `viewBox`, layered `<g>` groups, 4-view third-angle orthographic engineering sheet with title block).
3. **Rule-gated design exports and desktop shell integration (`cadio-design`, `cadio-app`)**: Extending `Manifest` `[export]` and `Checked` exports to deliver `3mf`, `dxf`, and `svg` only when design rules pass, registering reviewed `doc.export_3mf`/`doc.export_dxf`/`doc.export_svg` and path-free `observe.hlr_projection` commands, and exposing `3MF`/`DXF`/`SVG` controls in the Ribbon `File` section without growing chrome or reintroducing `IconName`.

## What Changes

- **Kernel HLR (`crates/cadio-kernel`)**:
  - Add `crates/cadio-kernel/src/hlr.rs` (`pub mod hlr;`) with `ProjectionView`, `ProjectedEdgeKind::{Visible, Hidden, Silhouette}`, `ProjectedCurve2D::{Line, Arc, Circle}`, `ProjectedSegment`, `DrawingProjection`, `OrthographicSheet`, `project_body`, `project_scene`, and `orthographic_sheet`.
- **Exchange Formats (`crates/cadio-exchange`)**:
  - Add zero-external-dep pure-Rust **3MF** Core 1.2.3 writer/reader (`write_3mf`, `read_3mf`), **DXF R12** (`AC1009`) writer/reader (`write_dxf`, `read_dxf`), and **SVG 1.1** writer + 4-view third-angle engineering sheet generator (`write_svg`, `write_orthographic_svg`).
- **Design Source (`crates/cadio-design`)**:
  - Extend `Manifest` `[export]` (`Exports`) and `export.rs` (`Checked::export_3mf`, `Checked::export_dxf`, `Checked::export_svg`) so manufacturing outputs are gated identically by design rules and atomic pre-write checks alongside `step` and `stl`.
- **Desktop Shell (`crates/cadio-app`)**:
  - Register closed-schema (`#[serde(deny_unknown_fields)]`) file-export commands `doc.export_3mf`, `doc.export_dxf`, `doc.export_svg` (reviewed in `scoped_commands`), and path-free read-only `.off_tile()` `observe.hlr_projection`.
  - Add Ribbon `File` group `3MF`/`DXF`/`SVG` tiles backed by curated inline SVG `CadioIcon` variants (zero `IconName`), preserving `112 px` top and `66 px` bottom chrome heights.

## Impact

- Affected specs: `cadio-architecture`, `design-source`, `cad-desktop-shell`.
- Affected crates: `cadio-kernel`, `cadio-exchange`, `cadio-design`, `cadio-app`.
- Preserves `docs/architecture.md` dependency direction, zero new external crates (`--offline --locked`), `just naming`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `the_scoped_commands_are_the_reviewed_ones`, and fixed shell chrome (`112 px` / `66 px`).

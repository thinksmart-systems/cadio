# Design: Zero-GPU Headless Preview, Geometric Fact Compiler & Agent Benchmark Harness

## Dependency Direction & Crate Ownership

All three capabilities fit cleanly into existing crates per `docs/architecture.md`:
- **`cadio-viewer::software_render`**: Consumes the same `DisplayScene` and `Camera` already prepared by `cadio-viewer` for `wgpu`. Zero `wgpu`, zero `nsh-*`, zero `unsafe` code. Outputs RGBA/RGB pixel buffers (PNG encoding lives in `cadio-app` or via pure-Rust PNG encoder without adding native C deps).
- **`cadio-kernel::facts` & `cadio-kernel::contact`**: Pure deterministic geometric queries over exact `Body` topology (`Plane`, `Cylinder`, `Cone`, `Sphere`, `Torus`, existing exact `gap` and `wall` modules).
- **`cadio-app`**: Exposes `observe.facts`, `observe.lint`, and `view.capture { backend: "auto"|"software"|"gpu", view: "quad"|"front"|"right"|"top"|"iso" }` through the standard typed command registry (and automatically through `cadio_inspect` / `cadio_eval` in `compact-mcp-agent-facade`).

## Technical Details

### 1. Pure-Rust Zero-GPU Software Preview (`cadio-viewer::software_render`)
- Integer top-left edge-function triangle rasterizer (1/16-pixel fixed-point snapping) with `f32` Z-buffer so shared edges never crack or double-draw.
- Two-light hemisphere + key/rim shading in linear RGB with exact B-Rep feature-edge overlay (depth-biased so hidden edges stay occluded, matching the GPU viewport's occlusion invariants).
- `quad` mode renders a 2x2 contact sheet (`Front` / `Right` / `Top` / `Iso`) with automatic camera framing on the scene bounding box.
- Determinism contract: identical scene, camera, and dimensions produce byte-identical pixels on macOS arm64 and Linux x86_64.

### 2. Geometric Fact Compiler & Pairwise Assembly Contact Graph
- **Exact B-Rep Facts (not mesh heuristics)**:
  - `planes`: exact `Surface::Plane` faces merged by coplanarity, sorted by area descending, reporting orientation (`+z`, `-z`, `+x`, `-x`, `+y`, `-y`, or normal), offset, area, centroid, and span.
  - `cylinders`: exact `Surface::Cylinder` faces classified by `same_sense` into `bore` vs `boss`, reporting exact diameter, axis, center, height, and angular span.
  - `symmetry`: X/Y/Z mirror-symmetry flags checked against exact body bounds and feature centroids.
  - `wall_thickness`: delegates to `cadio-kernel`'s existing `wall` query (`min`, `p01`, `median`).
- **Pairwise Contact Graph**:
  - Uses AABB broad-phase + `cadio-kernel`'s exact distance/interference predicates.
  - Classifies each active pair into `INTERSECTING` (`overlap > tol`), `CONTACT` (`0 <= gap <= contact_tol`), `NEAR_GAP` (`contact_tol < gap <= near_tol`), or `DISJOINT` (`gap > near_tol`).
- **0-Token-on-Clean `observe.lint`**:
  - Evaluates body validity (`validate`), minimum wall threshold (if configured), and unexpected `INTERSECTING` / `NEAR_GAP` assembly pairs.
  - When zero issues exist, returns compact `{ "clean": true }` (omitting empty arrays and verbose boilerplate).

### 3. Agent Benchmark Harness
- Lives under `scripts/agent-bench/` (or Rust test harness in `crates/cadio-app/tests/benchmarks/` for deterministic offline replay + optional Python driver for live LLM runs).
- Offline CI mode replays recorded compact-MCP transcripts against `cadio mcp --headless` and asserts exact closed-form volume, face/shell counts, `observe.lint` cleanliness, and token-budget ceilings (zero live LLM API calls in CI, adhering to the `tm` LLM cost gate).

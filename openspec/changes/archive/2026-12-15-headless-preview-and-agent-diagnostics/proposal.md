# Proposal: Zero-GPU Headless Preview, Geometric Fact Compiler & Agent Benchmark Harness (`headless-preview-and-agent-diagnostics`)

## Why

Three gaps currently limit Cadio's effectiveness in headless CI pipelines, CPU-only cloud/container agent sandboxes, and automated LLM evaluation:

1. **Headless visual capture requires `wgpu` / Xvfb / Mesa lavapipe**: While Cadio's desktop viewport uses `wgpu` for real-time interactive rendering and pixel-exact picking, headless CLI/MCP sessions (`cadio mcp --headless`) currently cannot produce fast multi-view PNG previews on CPU-only environments without a GPU driver or software Vulkan stack.
2. **Agent inspection lacks a compact compiled fact sheet & assembly contact graph**: `observe.report` reports counts, volume, and area, but agents inspecting an imported STEP part or multi-body assembly still lack a compact (~80–180 token) deterministic summary of primary mounting planes, cylindrical bores/bosses (exact diameter & axis), wall thickness percentiles, and pairwise assembly contact states (`INTERSECTING`, `CONTACT`, `NEAR_GAP`, `DISJOINT`) with zero-token-on-clean linting.
3. **No automated LLM agent benchmark harness**: Cadio has eight verified mechanical benchmarks with closed-form volume and BOM assertions, but no reproducible harness measuring real LLM Pass@1 / Pass@3, completion tokens, tool turns, and geometric accuracy across Cadio's compact MCP surface.

## What Changes

- **Long-term target vs. this deliverable**: Long-term, Cadio will expand vertical manufacturing DFM (opt-in `cadio-dfm` for 3D printing and CNC machinability) on top of exact B-Rep facts. This change delivers the three foundational building blocks inside existing crates (no speculative new crates):
  1. **Zero-GPU pure-Rust software preview renderer (`cadio-viewer`)**: A deterministic, `unsafe_code = "deny"`, zero-GPU software rasterizer consuming `cadio-viewer`'s existing `DisplayScene` to render single-view (`front|back|right|left|top|iso`) or 2x2 `quad` studio PNG contact sheets with Z-buffered shading and sharp B-Rep feature edges. Wired into headless `view.capture` (with `backend: "software" | "gpu" | "auto"`) and `cadio_eval.out[]`.
  2. **Deterministic Geometric Fact Compiler & Assembly Contact Graph (`cadio-kernel` + `cadio-app`)**:
     - `compile_body_facts(body)` extracts exact analytic mounting planes, cylindrical bores/bosses (diameter, axis, center, span), symmetry axes, and wall-thickness summary directly from exact B-Rep faces.
     - `assembly_contact_graph(bodies)` classifies every placed body pair into `INTERSECTING` (with overlap depth), `CONTACT`, `NEAR_GAP` (within configurable tolerance band), or `DISJOINT` (with exact minimum gap).
     - `observe.lint` runs deterministic geometric + contact checks and emits **zero warning noise** on clean assemblies (`clean: true`, empty findings list).
  3. **Reproducible Agent Benchmark Harness**: A scriptable harness + benchmark manifest over Cadio's mechanical benchmarks (`examples/benchmarks/*.cadio` and Stage 1 parts) recording Pass@1, tool turns, MCP response tokens, and exact closed-form volume/topology verification (runnable offline with deterministic replay fixtures in CI, and live against LLM providers on demand).

## Impact

- New spec capability `headless-agent-diagnostics` under `openspec/specs/`.
- Keeps `cadio-viewer` and `cadio-kernel` strictly free of `wgpu`, windowing, and external C dependencies (`just arch-check` and `just deny` stay green).
- Unlocks zero-GPU visual verification for `cadio mcp --headless`, faster CI diagnostics, and quantitative tracking of Agent DX improvements.

# Tasks: `headless-preview-and-agent-diagnostics`

## 1. Zero-GPU Software Preview Rasterizer (`crates/cadio-viewer`, `crates/cadio-app`)
- [x] Implement `crates/cadio-viewer/src/software_render.rs` (pure safe Rust, zero GPU/windowing deps) supporting single-view (`front|back|right|left|top|iso`) and 2x2 `quad` studio contact sheets with depth-occluded B-Rep feature edges.
- [x] Wire `backend: "auto" | "software" | "gpu"` and `view` options into `view.capture` in `cadio-app` so headless sessions default cleanly to software rendering when no GPU adapter is present.
- [x] Add deterministic pixel tests verifying exact image dimensions, non-empty framed silhouette bounds, hidden-edge occlusion, and byte-identical output across repeated renders.

## 2. Geometric Fact Compiler, Contact Graph & `observe.lint` (`crates/cadio-kernel`, `crates/cadio-app`)
- [x] Implement `crates/cadio-kernel/src/facts.rs` extracting exact B-Rep `planes`, `cylinders` (`bore`/`boss` with exact diameter/axis), `symmetry`, and `wall_thickness`.
- [x] Implement `crates/cadio-kernel/src/contact.rs` computing pairwise `INTERSECTING`, `CONTACT`, `NEAR_GAP`, and `DISJOINT` classification across placed bodies.
- [x] Register `observe.facts` and `observe.lint` in `cadio-app` with closed-object schemas and 0-noise compact output on clean builds.
- [x] Add unit and negative-control tests on bored plates, clean mated assemblies, intentionally overlapping bodies (`INTERSECTING`), and 0.05 mm misaligned bodies (`NEAR_GAP`).

## 3. Deterministic Offline Agent Benchmark Harness
- [x] Add an offline deterministic MCP replay benchmark suite over Cadio's mechanical benchmarks (`nema17_bracket`, `flanged_coupling`, `enclosure_shell`, `bolted_flange`) measuring tool turns, serialized MCP response bytes/tokens, and exact closed-form volume & topology invariants (zero live LLM calls in CI).
- [x] Add an opt-in live-LLM evaluation driver script (documented as manual/non-CI) that scores Pass@1, Pass@3, and token cost against the same closed-form verifier.

## 4. Verification
- [x] Run `just test-fast`, `just test-agent`, `just arch-check`, `just source-size`, and `just spec-check`.

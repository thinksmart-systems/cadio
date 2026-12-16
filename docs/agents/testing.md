# Testing and Verification Guide

Cadio relies on layered automated verification anchored in the typed `Session` / `Document` core, analytical geometric ground truth, and cross-channel equivalence. Preserve this structure whenever adding features or fixing bugs.

## Consolidated `cadio-app` Integration Suites

All `crates/cadio-app/tests/` integration tests live in **6 domain suites** (each with `main.rs` + domain submodules):

- `crates/cadio-app/tests/ui_ux/` — native workbench, real mounted nsh controls and pointer gestures, layout invariants, real-click parity and end-to-end user journeys.
- `crates/cadio-app/tests/gpu_display/` — Tessellation display fidelity, all `SurfaceDef` variants (`surface_display_matrix.rs`), culling, shading, and headless `view.capture`.
- `crates/cadio-app/tests/agent/` — Full registry command contract matrix (`command_contract_matrix.rs`), 4-channel equivalence (`channel_equivalence.rs`), desktop co-edit safety (`agent_window_coedit.rs`), MCP, driver, and doc citations.
- `crates/cadio-app/tests/dsl/` — Live Rust DSL evaluation, bidirectional UI <-> DSL round-trip & diagnostics (`dsl_roundtrip_and_diagnostics.rs`), and end-to-end engineering golden parts (`dsl_golden_corpus.rs`).
- `crates/cadio-app/tests/modeling/` — Core session modeling commands, document replay, assemblies, configurations, and exports.
- `crates/cadio-app/tests/benchmarks/` — Benchmark corpus digest and regression gates.

Do **not** create loose top-level `crates/cadio-app/tests/*.rs` binaries; add modules inside the owning domain suite and register `mod <name>;` in its `main.rs`. `just test-layout` enforces this rule mechanically.

## Change-to-Verification Mapping

| What you changed | Required tests to add / update | Required `just` / verification commands |
| --- | --- | --- |
| UI chrome, controls, overlays, hit-testing, or layout (`crates/cadio-app/src/shell_nsh/**`) | Exercise mounted NSH press and responder events alongside `system.press` in the `ui_ux` suite. Use `native_chrome.rs` for layouts and the shipped-window probes under `scripts/tests/` for OS input and compositor pixels. Check that overlays consume pointer input. | `just ui-tokens && just ui-type && just ui-layering && just test-ui` |
| Surface display, edge sampling, viewport, or display tessellation (`session/display.rs`, `cadio-viewer`, `cadio-kernel/src/tessellate.rs`) | Add coverage to `tests/gpu_display/surface_display_matrix.rs` verifying mesh closure/orientation, curved edge sampling, and headless `view.capture` output. | `just test-ui` |
| Session commands, schemas, undo, or Agent/MCP/window channels | Add explicit entries to `tests/agent/command_contract_matrix.rs` (schema, valid call, undo/N-A class, invalid/refusal zero-partial-mutation); update `channel_equivalence.rs` / `agent_window_coedit.rs` if channel semantics changed; sync tool counts in `docs/agent-workflow.md`, `docs/roadmap.md`, and `skills/cadio/SKILL.md`. | `just test-agent && just agent-demo` and `CADIO_BIN="$CARGO_TARGET_DIR/debug/cadio" python3 scripts/agent-e2e-audit.py` |
| Rust DSL builders, units/intervals, compile-time guards, or UI <-> DSL editing (`cadio-design`, `cadio-app` DSL) | Cover new primitives/ops in `crates/cadio-design/tests/dsl_feature_matrix.rs` (analytical mass/bounds + closure + pcurves), negative type rules in `crates/cadio-design/tests/compile_fail.rs` + `tests/ui/`, round-trip/diagnostics in `dsl_roundtrip_and_diagnostics.rs`, and major workflows in `dsl_golden_corpus.rs`. | `just test-dsl` |
| Core geometry, B-Rep, exchange, or canonical document serialization (`cadio-model`, `cadio-kernel`, `cadio-exchange`) | Add analytical ground-truth, tolerance/boundary, and external round-trip tests in the owning crate (`Document::to_text()` must stay byte-canonical regardless of `serde_json` features). | Owning crate tests + `just check` |

## Kernel Eval

For each new or widened geometric claim, include the following evidence in
its review. Use the smallest independent check that can disprove the claim.

1. Name the operation, supported inputs, units, hard bounds, adjustable
   targets and tolerances. Identify the observable property before solving.
2. Supply a positive case, a case at the limit and a negative control with
   an expected refusal or independently known contradiction. Check actual
   geometry against an analytic result or a separately derived measurement.
3. Compare the same cases and strategies on the base and proposed revisions.
   Record the revision, platform, command, scheduled counts, changed outcomes
   and unmeasured properties. A missing case stays in the denominator.
4. Preserve a minimal counterexample when a check fails. Separate a solver
   change from a changed oracle. Explain any tolerance or corpus change and
   rerun both revisions before attributing an improvement to the solver.

For the two blend sections run `just kernel-eval`. Test the evaluator with
`python3 -B scripts/tests/test_kernel_eval.py`. See [Blend Lab](../product/blend-lab.md)
for score interpretation. Use the [external STEP controls](../../fixtures/exchange/README.md#nist-geometry-controls)
for exchange claims. Neither experiment is a universal release gate.

## Oracle & Hygiene Rules

1. **Never weaken or delete assertions to silence failures.** Fix root causes in the owning crate or update explicitly stale specifications/citations when contracts intentionally evolve.
2. **Avoid circular oracles.** Verify behavior against independent mathematical ground truth, real pointer click vs command equivalence, cross-channel parity, compile-time type rejection (`trybuild`), or multi-format pipeline closure (DSL -> B-Rep -> STEP/3MF -> HLR/PDF -> `view.capture`).
3. **Isolate runtime state.** Pass `CADIO_DATA_HOME=$(mktemp -d)` when exercising recovery snapshots, recent files, or agent sockets; run `cadio-app` integration targets single-threaded (`--test-threads=1`) per `justfile`.
4. **Check in layers.** Iterate quickly with `just test-fast`, validate affected domains with `just test-ui` / `just test-agent` / `just test-dsl`, and finish cross-crate or contract work with `just check` and `just agent-demo`.

## Mounted workbench and shipping host

The `nsh-workbench` Cargo feature builds the NSH workbench and its wgpu renderer for mounted tests. The default `nsh` feature also links the platform window host. Linux PR CI uses the mounted workbench for UI, GPU and DSL tests, including the live DSL editor and GPU readback. DSL subprocesses run the same `init`, `run` and `lsp` command handlers as the shipping binary. One macOS runner builds the default workspace, exercises the shipping binary and reuses the full NSH build for UI, Metal and installer checks. Release qualification runs the suites with the shipping `nsh` feature. Linux PR CI exercises the shipping executable under both X11 and Wayland.

## Independent STEP transfer

Run `scripts/check-step-transfer.sh` to open CLI exports of a plain plate and a bored plate with the Open CASCADE STEP reader. It also checks that the double taper and grooved pulley each transfer as one valid solid with the expected volume, and verifies the world center of every solid in a three-level STEP assembly. The check requires CMake, a C++ compiler and Open CASCADE development headers and libraries. The Linux workspace CI job runs it. The reader is a test dependency only. Use `scripts/check-step-transfer.sh step_transfer::cut_` to check placed and resized cuts, including a tilted cylinder, through the default CLI.

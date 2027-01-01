# Glint implementation ledger

Each group belongs to **one** production renderer. Numbers express build dependencies, not product releases. Start each behavior with a failing public-interface test or an independently replayable measurement. Extend existing test suites. Update the owning schema, help and evidence index with each behavior. A task closes only with its stated result on the implementation revision.

## 1. Evidence and instrumentation (D6)

- [ ] 1.1 Freeze the five-case manifest, input time series, masks, expected selections, tolerances and both physical device profiles. Verify content hashes and reject an omitted scene or a mutated profile.
- [ ] 1.2 Author the calibration part, enclosure, mirror, frosted and opaque controls. Check known normals, dimensions and optical constants independently and record rights under `docs/provenance.md`.
- [ ] 1.3 Add a release native replay runner and frame record format. Verify input, scene, pose, GPU and presentation joins against an independent visible marker and detect a missing presentation callback.
- [ ] 1.4 Implement per-run scoring and negative controls. Reject repeats, an unmatched release, late input, an all-black substitute, blurred fins and a three-frame ghost. Preserve failures in denominators.
- [ ] 1.5 Run the base revision on the same manifest, publish scoped raw results or explicit unavailable outcomes and link the replay recipe from the evidence index. Check that offscreen timing cannot qualify native display.

## 2. Scene and precision (D1, uses 1.1–1.2)

- [ ] 2.1 Exercise placement, preview, commit, refusal and undo through the session. Publish immutable snapshots with stable occurrence paths and revisions. Verify no stale publication or extra undo entry.
- [ ] 2.2 Derive shared boundary samples and oriented normals using existing Kernel evaluation. Test inner and reversed tapers, trims, seams and degenerate tips against the geometry thresholds.
- [ ] 2.3 Add projected refinement tiers and explicit approximation coverage. Zoom through boundaries in both projections with no cracks. Assert that mesh-only inputs gain no exact measurement claims.
- [ ] 2.4 Share geometry and acceleration resources across occurrences. Instrument builds and validate zero rigid rebuilds on the engine, one changed spring definition on the coilover and equivalence to cold replay.
- [ ] 2.5 Publish pose and material deltas independently. Count affected resources for hover, camera, same-name pack reload, isolation and topology edits, including superseded results.

## 3. Public commands and photography (D2, D5, uses 2.1)

- [ ] 3.1 Add the `glint` alias to the registry, viewer parser, CLI and capture override. Check generated schemas, old spellings, canonical results, repeated settings and omitted-mode toggles via `just test-agent`.
- [ ] 3.2 Define versioned per-tab settings and register `view.photography`. Round-trip a complete rig with content identities. Reject unknown fields, nonfinite values, inaccessible nested assets, changed digests and failed saves atomically.
- [ ] 3.3 Connect the unified Focus controls and the Glint label to the same state. Run mounted pointer and command parity tests including reset, tab switching and unchanged document history.
- [ ] 3.4 Preserve entity assignments, global overrides, supported save formats and source-save refusals. Test undo and replay, session-only packs and missing resources without grey substitution.
- [ ] 3.5 Expose frame and capture observations in the registry and CLI. Test pending versus confirmed frames, concurrent captures, unknown state, compact MCP budget and headless operation without a window.

## 4. Resident device and scheduling (D4, uses 1.3 and 2.1)

- [ ] 4.1 Negotiate a shared tracing and presentation device with the native host. Prove matching device identities and zero CPU colour transfer on real orbit, including the macOS IOSurface path.
- [ ] 4.2 Separate pipeline, transient and history lifetimes. Record allocation and peak residency under repeated resize, tier switches and tab teardown. Detect use after retirement and unbounded growth.
- [ ] 4.3 Bound the pose queue, interrupt refinement and drive sampling tiers from GPU time. Inject delayed completions and load changes. Verify forward progress, no stale replacement and stable pick dimensions.
- [ ] 4.4 Handle failed feature negotiation, device loss and adapter replacement. Force each outcome and verify visible fallback or refusal, safe resource retirement and fresh history after recovery.

## 5. Light transport and reference (D2–D3, uses 2–4)

- [ ] 5.1 Share one compact primary hit across direct light, continuation and guides. Count hits per jittered camera sample and compare miss, ground, thin silhouette, instance and back-face results with independent rays.
- [ ] 5.2 Resolve finish layers, local scale, filtering, linear data and anisotropic axes. Validate rotated and instanced turned and brushed parts, equivalent units, external packs and the white furnace.
- [ ] 5.3 Implement environment rotation, strip lights, flags, emissive geometry and ground. Verify finite-distance highlights, occlusion, indirect illumination and UI-theme independence on the controlled rig.
- [ ] 5.4 Implement calibrated lens, focus, exposure, white balance, output transform and independent background. Verify orthographic and perspective controls, focal plane, grey ramp and transparent edge composition.
- [ ] 5.5 Trace nested dielectrics, transmission, reflection and shadows with local ray offsets. Check two thicknesses, offscreen targets, opaque blockers, small gaps and remote extent controls.
- [ ] 5.6 Add fixed-seed raw integration and independent reference batches. Verify convergence, reproducibility, analytic tolerances and failure on a deliberately biased estimator.
- [ ] 5.7 Combine light and material sampling with explicit weights. Compare multi-light reuse and diffuse caching to an uncached control at equal time. Disable variants that fail quality or invalidation tests.

## 6. Reconstruction and continuity (D3–D4, uses 4–5)

- [ ] 6.1 Emit inspectable, finite signal guides and confidence. Test zero motion under jitter, signed pan, independently moving occurrences, moving mirrors and acrylic layers against known correspondences.
- [ ] 6.2 Implement portable HDR reconstruction with local history rejection. Exercise occlusion, light edits, lens changes, resize, camera cuts and unreliable secondary hits against fixed references.
- [ ] 6.3 Separate display history and raw accumulation. Prove count and sum invariants, continuity across release and dynamic sampling, immediate interruption and zero tracing submissions after convergence.
- [ ] 6.4 Integrate the authorized Metal reconstruction path at the application boundary. Check actual texture formats, synchronization, jitter and output against the shared suite on the Mac and force a safe fallback.
- [ ] 6.5 Exercise the native RTX path and any admitted reconstruction adapter on the workstation. Verify single reconstruction, no SDK requirement for offline builds, portable fallback and correct executed-backend reports.
- [ ] 6.6 Run equivalent portable, limited, software and Web cases. Record actual coverage with explicit unavailable effects and confirm `just web-check` and `just arch-check` keep core crates independent.

## 7. Engineering interaction and output (D5, uses 2–6)

- [ ] 7.1 Bind unjittered depth, ID and edge queries to the presented snapshot. Test stationary cache reuse, resize, pending poses, empty hits, repeated occurrences and edits between pointer events.
- [ ] 7.2 Apply sections to every visibility query and preserve hatched caps and bores. Verify depth-correct highlights, diagnostics, pins, measurement leaders and gizmos during movement in both projections.
- [ ] 7.3 Share shot evaluation with isolated PNG and Share jobs. Assert byte repeatability, correct dimensions, unchanged close-up framing, diagnostic-layer compatibility, clean Share output, no live-history mutation and atomic cancellation with a pre-existing output.
- [ ] 7.4 Exercise software quad, review sheet, forced GPU refusal, `/view/capture.png`, CLI, MCP, Interactive presets, raster transmission, section opt-out and GIF regression controls. Verify no silent Glint substitution.

## 8. Production acceptance (D6, uses 1–7)

- [ ] 8.1 Verify the complete candidate through `just fast-check`, `just fmt-check`, `just test-fast`, `just clippy`, `just test-ui`, `just test-agent`, `just test-dsl`, `just agent-demo`, `just check` and applicable dependency, platform and formal gates. Document skips individually.
- [ ] 8.2 Execute the locked release traces in an isolated `CADIO_DATA_HOME` with `NSH_AGENT_BACKGROUND=1` and `scripts/verify-lock.sh` for real-window verification. Report both sustained runs per case on each reference device and reject missing or simulated presents.
- [ ] 8.3 Replay the fidelity suite, score every region, at least 100 releases per case per configuration and 100 immediate picks per configuration. Include failed frames, original images, references, differences and timing evidence. Verify an independent rerun from the manifest.
- [ ] 8.4 Compare base and candidate at identical settings, record each platform outcome and limitations in the evidence index and verify rollback with legacy documents and commands. Require every flagship gate to pass before declaring the capability delivered.

## Workflow follow-up

- Archive only after the implementation, executable acceptance tests and qualifying evidence have landed on main. Reconcile any intervening shell or registry changes before merging the deltas.

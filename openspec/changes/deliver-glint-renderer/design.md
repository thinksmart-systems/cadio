# Glint renderer design

## Context

[Proposal](proposal.md) sets the scope. At `e4a67a62`, `shell_nsh/viewport/studio_rt.rs` limits ordinary orbit to 650,000 internal pixels. `gpu/pathtrace.rs` invalidates SVGF and direct-light history on entering progressive rendering. A separate device can return RGBA8 through `studio_rt_offload.rs`. The presenter then scales a display-referred image. `gpu/bvh.rs` resolves external packs to a constant finish. These choices affect different parts of the same frame.

The earlier M1 Pro radial-engine probe (1044 × 622, 120 timed frames on the default path, median 25.18 ms, p95 30.90 ms) included synchronization and colour readback. It did not measure presentation. Its restarted 1-spp image isolates a transition risk, not the actual first visible frame. Reproduce against the implementation base before attributing gains. The release contract lives in the [renderer spec](specs/glint-rendering/spec.md).

## Goals / Non-Goals

Keep the same product, camera and lighting recognizable during motion, release, selection and export. Spend precision on highlights, occlusion, glass and small manufactured features. Keep the engineering meaning of a click independent of a stochastic image.

The scope excludes a separate authoring engine, universal analytic ray intersection, new CAD geometry claims, mandatory proprietary libraries, frame generation and flagship performance claims for unmeasured configurations. Interactive remains a separate deliberate choice. There is no temporary preview renderer or intermediate product milestone.

## Decisions

### D1. Keep the Engineering Model authoritative

Follow [crate ownership](../../../docs/architecture.md) and [ADR 0040](../../../docs/adr/0040-native-desktop-and-gpu-presentation.md). A second imported scene would have to duplicate identity, undo and placement logic.

| Owner | Responsibility |
| --- | --- |
| Model and Kernel | Existing identity, units, source coverage, surface evaluation, topology and approximation bounds. Derive normals and shared boundary samples from admitted geometry. |
| Viewer | Host-neutral camera, projection, logical-to-physical mapping, interaction, display values and software preview. Keep zero workspace dependencies. |
| Application session | Join evaluated bodies and occurrences to display data, validate view settings, freeze one immutable snapshot per request and preserve transactional previews. No host handles here. |
| Application GPU and NSH adapters | Own device, acceleration structures, pipelines, history, profiling and presentation. The host owns its surface. Share the same GPU implementation with offscreen capture. |

Extend the existing `RtScene`, `CaptureStyle` and view state where the first public test requires it. Each snapshot names the tab, scene epoch, definition revisions, occurrence paths, current transforms, camera, clipping, visibility, material and light versions. Give every input update, computed pose, submission and presentation a joinable sequence number. Keep the last displayed snapshot alive for picking and reprojection. Frames submitted but superseded cannot become its history.

Cache geometry and bottom-level acceleration structures by definition, geometry revision and detail tier. Pick a tier by projected chord error with hysteresis. Share oriented edge samples across adjacent faces, keep trimmed boundaries and separate geometric normals from shading normals. Derive the cone normal from its radius slope. Use local coordinates and transform-error bounds for ray offsets. Preserve explicitly faceted data and report unsupported trims or exhausted precision. Never feed a display approximation back into Kernel measurement.

| Change | Publish and invalidate |
| --- | --- |
| Camera motion | New pose and footprint. Reproject valid values. Reuse geometry unless a tier changes. |
| Rigid placement or explode | Update occurrence transforms and top-level structure. Preserve local definitions. Recompute affected visibility including shadows. |
| Dirty definition or visibility change | Replace affected geometry and instances atomically, invalidate correspondence and dependent paths. Reuse untouched definitions from incremental rebuild. |
| Light, emission, texture content or section | Invalidate affected reservoirs, radiance caches, sums and reconstructed regions. Unknown indirect dependencies invalidate the entire dependent signal. |
| Display-only exposure or background | Reapply display or background composition. Preserve scene-linear radiance if illumination is unchanged. |
| Camera cut, incompatible output grid, tab or device generation | Drop incompatible history. Reject stale completions. Retire GPU storage only after the last referencing submission completes. |

### D2. Define one physical shot

The registry owns `view.photography`. Use a closed `op` discriminator. `apply` takes `settings`, `save` and `load` each take a scoped `path`, and `reset` takes no other fields. Apply replaces one complete validated set. Return the effective settings version, content identity, changed flag and bounded limitations. The UI edits the same values with the same validation. Save writes a versioned local rig atomically, with a sibling temporary file, sync and rename. Validate before publication. Resolve every referenced asset relative to the rig under the caller's path policy, verify its recorded content digest and reject remote references or escapes. An explicit rebind changes the digest.

Version 1 records projection-compatible optics (positive focal length and sensor width in mm, focus distance in mm and optional positive f-number), white balance, exposure in stops, environment rotation and linear intensity, finite area lights and flags with stable IDs, poses and sizes, ground, independent background and finish bindings. Use right-handed scene coordinates converted via the model unit, metres for inverse-square lighting, degrees for angles and linear RGB for emission. Reject nonfinite, nonpositive physical sizes and unsupported combinations. Preserve the existing fitted projection by default. Pose and selection stay with the tab. Depth of field is opt-in for perspective, with the central unjittered camera authoritative for selection.

Support HDR environments, strip lights, emissive geometry, negative fill and transparent photographic backgrounds. Reflected surroundings and incident light are independent of the UI and background plate. Compose coverage in linear space. Use a single documented exposure, white balance and display transform for viewport and PNG, with negotiated premultiplied sRGB presentation and correct straight-alpha PNG encoding. Preserve unclamped linear data for analysis. A display transform never modifies the material inputs.

Resolve entity assignment before global override and default preset. Retain existing `! material` records and source-save refusals. Keep the rig's texture references and physical finish settings outside CAD history. Use an explicitly supported OpenPBR subset, decode colour textures from sRGB, treat normal and roughness maps as data and filter by projected footprint. Derive turning and brushing tangents from local machining axes or explicit bindings in mm. Report missing coordinates, unsupported layers, missing packs and invalid closed-media boundaries. Do not silently synthesize manufacturing intent.

### D3. Trace one sample and preserve its signals

```text
immutable pose -> resident scene -> jittered camera sample -> compact first hit
  -> direct sampling + continuation paths -> linear HDR signals and guides
  -> one reconstruction -> display transform -> depth-aware CAD overlays -> host
same pose -> unjittered visibility and engineering targets ----------------^
fixed snapshot -> independent raw integration -> deterministic still / linear oracle
```

Select hardware ray queries for primary visibility on the flagship path. A separate full raster shading buffer duplicates bandwidth and complicates transparency. Share one primary intersection per camera sample between direct lighting, path continuation and guides. Consume in registers or retain only instance, primitive, barycentrics, orientation and distance with explicit miss and ground cases. The independent native identity pass does not shade the image.

Evaluate direct lighting with next-event estimation and multiple importance sampling against material sampling. Keep independent random dimensions. Use ReSTIR DI for competing lights only where equal-time comparisons support it, re-evaluating visibility, weights and source versions. Follow specular and transmitted paths through nested media with Fresnel splitting or weighted sampling, Beer-Lambert absorption, transparent shadows and compensated termination. Limit approximate spatial radiance reuse to validated low-frequency indirect diffuse. Preserve sharp paths across screen boundaries. Measure extra passes against a fixed-seed uncached control at the same budget.

Reconstruct in scene-linear HDR. Use a documented unjittered previous-minus-current displacement in output pixels, positive linear view depth, world normals, linear roughness, diffuse and specular albedos, identity, confidence and exposure metadata. Convert units, sign, depth convention and camera jitter once at each adapter. Separate reflected and transmitted guides using secondary hit distance, motion and layer weights. For single-layer adapters use Fresnel-weighted guidance and rejection masks where correspondence is unreliable. Allocate fresh samples to reveals, edges and uncertain highlights.

Maintain distinct state for raw radiance sums with counts, proposal reservoirs, indirect caches and filtered display history. Reset raw sums whenever the integral or sampling grid is incompatible. Each valid raw sample contributes once with weight 1/N. No reconstructed colour enters a physical sum. Hold reconstruction history at output size through internal resolution changes, remapping valid data or rejecting unsafe taps locally. Release alone cannot clear valid history. Settling raises the raw sample budget, stops at the declared error or count limit and sleeps until work arrives.

### D4. Bound latency on the native GPU

Have NSH negotiate required features before device creation or accept a shared device and queue. If the pinned host cannot expose them, adapt the embedded GPU view and device integration while preserving host surface ownership. Remove the colour readback and re-upload route from navigation. Explicit still export, test-only readback, identity queries and bounded timing telemetry remain separate. Keep safe Rust and isolate platform integration in the application. An unavailable safe bridge disables that adapter.

Use wgpu as the common execution layer. Target Metal with MetalFX temporal denoising on capable Macs and DX12 or Vulkan with DLSS Ray Reconstruction on eligible RTX systems. Provide portable signal-aware reconstruction and evaluate an AMD adapter under the same contract. Use exactly one final temporal reconstruction path. Never chain two long histories or duplicate the material implementation per vendor. Check actual creation, formats, shared resource access, barriers, synchronization and recovery. Follow [provenance policy](../../../docs/provenance.md). Offline operation requires no vendor SDK or external model download.

Keep a single replaceable pending pose and bounded in-flight work. Split refinement into interruptible submissions. Queue the latest pose without starving valid completed motion frames. Use measured GPU time, discrete internal sampling tiers and hysteresis. Preserve native output and pick dimensions. Alias nonoverlapping transient resources only after lifetime checks. Allocate guide textures per active backend, measure peak residency and bandwidth, and preserve integer IDs. At 60 Hz the initial GPU budget in ms is 2.00 for scene and visibility, 6.00 for direct and specular work, 3.00 for indirect and transmission, 3.50 for reconstruction and colour, 2.17 for composition and margin. These are scheduling estimates. Measure CPU solve, publishing, queue delay and display separately.

### D5. Keep engineering interaction and capture independent

Key native-depth and identity caching on displayed geometry, occurrence transforms, camera, viewport and scale, section, isolation, visibility and selection policy. Reuse stationary picks across lighting changes. Revalidate stale engineering IDs before acting. Honor the existing face, edge, whole-entity and empty-hit semantics. Clip all path segments consistently. Use the existing stencil parity and world-space hatch treatment for closed opaque cuts, excluding holes and fabricated pick IDs. Render highlights, dimensions, pins, diagnostics and handles after reconstruction with the same depth semantics.

Map UI label Glint and input alias `glint` to the existing mode. Retain the viewer's extra spellings, CLI `rt`, existing wire names, `focus:view:rt` and `studio_rt_still_png`. Keep the two-mode toggle, schema discovery and compact MCP limits. Expose frame state through `observe.ui.render`. Add bounded request-local execution metadata to capture responses without changing PNG or MCP image payloads. Preserve compatibility previews with explicit notes. Route forced GPU failures to a structured refusal. Isolate export work from the live state and publish files atomically.

Freeze the Share snapshot before background execution. For a framed current view preserve the pose and vertical extent, changing horizontal coverage symmetrically for a new aspect ratio. Only fit named views, unframed sessions or an explicit fit. Replace the unconditional still fit in `shell_nsh/share/render.rs` without changing turntable framing. Share omits all overlays. Diagnostic `view.capture` retains requested engineering layers, with a reported compatibility path or refusal when unsupported.

Choose capture detail deterministically from the frozen pose, output size and quality settings without interactive tier hysteresis. Use fixed sample ordering, seed and deterministic postprocessing for stills. Compare byte identity under identical inputs and execution configuration. Compare different devices against tolerances. The test-only linear reference shares the integrator, bypasses all biased shortcuts and display processing, and can accumulate beyond the public 512-spp limit in independent batches. Cross-check analytic energy, absorption, normals and measured geometry because a shared shader can reproduce its own defect.

### D6. Make qualification reproducible

Use the [normative gates](specs/glint-rendering/spec.md) and [native interaction cases](specs/cad-desktop-shell/spec.md). Freeze one versioned manifest before comparison, including scene hashes, seed sequences, lighting, material packs, lens, FOV, transforms, region masks, expected identities, input timestamps, tolerances and device profiles. Use a Mac with M4 Max on Metal and a GeForce RTX 5090 workstation on Windows DX12 as the proposed reference pair. Freeze the hardware profile before collecting the baseline. A replacement profile requires an explicit evidence scope change and a fresh baseline. Record exact SKU, OS, driver, RAM, power mode and display refresh. M1 Pro is a compatibility control. Never infer support for a family from one machine.

| Required case | Replay and disproof |
| --- | --- |
| `examples/showcase/radial_5_aircraft_engine.rs` | Isolated orbit, `crank_deg` sweep and coupled motion. Track fin pairs, metal highlights, shadow changes and acceleration builds. |
| `examples/verified-edits/robot_joint.cadio` | Add controlled no-cover, opaque, clear and frosted variants, a moving internal target and independent mirror target. Use the opaque variant to detect missing transmission. |
| `examples/showcase/coilover_shock_absorber.rs` | Sweep `travel_mm` both ways, check piston placement, spring continuity, commit, undo and refused overtravel. Compare cold replay. |
| New authored calibration part | Reversed cones, known radii, shared trims, machined panels, thin fins, small gaps and a bored plate. Test section flips, lighting gradients, scale and explicit target IDs. |
| New authored enclosed rig | White furnace and separate dark enclosure controls, blocked light, many LEDs, offscreen mirror target, nested glass and abrupt emitter switch. |

For each case run the fixed continuous-motion path and a separately instrumented fidelity replay through the same production settings. Include both projections across the suite. Sample a deterministic input stream at 120 Hz or faster. Use a display above 60 Hz, full 4K drawable and at least ten minutes of sustained load before the two timed runs. Freeze the warm-up procedure and report thermal throttling. Unobserved presentation cannot be replaced with GPU completion.

- Count monotonic, distinct source poses at actual presentation in the 60 s window. Include gaps to both window boundaries. Record duplicates, superseded, stale and dropped frames. For every input, measure to the first confirmed frame incorporating it or a later coalesced state in the same trace. Drain pending inputs after the window without crediting extra frames. A missing confirmation fails the run. Compute nearest-rank percentiles per run without trimming.
- Record build SHA, settings hash, paths, per-frame events, memory, stage timings, colour transfers, BLAS counts, screenshots and linear references. Correlate native presentation feedback with a visible pose marker on an independent check run. A serial screenshot callback is insufficient for timing.
- Before either build runs, lock at least 60 scoring poses per trajectory distributed across the motion and include every frame from the last occluded pose through five fresh frames after each scripted reveal or emitter change. In the quality replay match each displayed pose to its own 4K reference. Missing pairs fail. Use fixed masks for highlights, thin edges, glass, mirror targets and reveals. Record linear errors relative to unit white and display errors as mean absolute RGB channel differences in [0,1] after the same display transform. Use a fixed neutral background for transparent comparisons. Measure contrast as the absolute luminance difference of the premarked adjacent patches. Measure target location on predeclared scanlines. Apply the same display transform to the linear reference and independently to B and C to derive the regional release noise floor. Measure release to the first freshly computed and presented settled frame, excluding old texture repeats. Score the exact displayed endpoint, including the wait to the first fresh settled result.
- Retain per-case results and a failing trace with masks and difference images. Test the scorer with intentionally blurred detail, a three-frame ghost, fake repeats, stale poses, missing samples and a black substitute. Report passed, failed, unsupported or unmeasured per gate. Only complete passing evidence qualifies.

## Risks / Trade-offs

- Low sample counts can hide thin detail. Restrict adaptive sampling by the fidelity gates and reject a performance claim if either gate fails.
- A backend can report support yet fail under real texture sharing or thermal load. Require on-device runs and identify the actual replacement path on failure.
- Reused lighting can bias a plausible image. Compare against both linear references and independent controls. Disable a failing reuse optimization.
- Shallow depth of field and click targeting can disagree. Retain central visibility, unblurred engineering feedback and explicit selection policy.

## Migration Plan

Land the complete contracts behind the existing selection boundary. Preserve legacy data and compare the same traces against the base. Switch the public labels, aliases and production renderer together after passing qualification. No automatic document rewrite. Before rollout, verify that reverting the renderer and UI selection preserves saved documents and old commands. A downgrade leaves separately saved rigs untouched and reports unknown versions. Record any newly unsupported device explicitly. Archive only after implementation and acceptance evidence reach main.

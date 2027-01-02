# Glint native benchmark v1

Use the [D6 protocol](../../openspec/changes/deliver-glint-renderer/design.md) and [gates](../../openspec/changes/deliver-glint-renderer/specs/glint-rendering/spec.md).
Run one case, path and control per private window. Each output directory must be new. Run these commands from the repository root with Python 3.10+ on a desktop host.

```sh
python3 -B -m unittest scripts.tests.test_glint_benchmark
cargo test --locked -p cadio-app --test benchmarks glint -- --test-threads=1
cargo build --release --locked -p cadio-app --bin cadio
scripts/verify-lock.sh python3 scripts/glint/benchmark.py \
  --exe "${CARGO_TARGET_DIR:-target}/release/cadio" --out /tmp/glint-smoke --case calibration --smoke
```

Exit 2 and an `unavailable` report are expected on hosts without native presentation timestamps. The harness uses a temporary private socket and data home, operates a background NSH window, and waits for the first RT encode. Smoke sends 24 commands. For sustained replay omit `--smoke`. The harness measures the RT drawable and backing scale in a private window. It allows up to two corrections for window chrome and screen constraints. The report records each actual drawable. A mismatch with 3840 × 2160 stops the run before warmup as unsupported. The driver targets 120 inputs/s for a 600-second warmup followed by two 60-second windows. It records actual send and reply times, and retains shortfalls against the original count. A slow serial command path can miss that rate. Capture both builds with the same driver and manifest. Verify the release binary digest against build provenance separately. The checkout SHA identifies the harness.

| Case | Paths | Controls |
| --- | --- | --- |
| engine | orbit, crank, coupled | Coupled interleaves yaw/pitch with the 0–720° crank sweep. |
| joint | orbit, flange, reveal | clear, frosted, opaque, absent. Reveal removes a fitted cover. Chrome panel and red target are separate bodies. |
| coilover | travel, orbit | 0–38–0 mm. Commit, undo and 70 mm refusal have dedicated tests in `modeling/coil_spring_showcase.rs`. |
| calibration | orbit, section | Ø8 bore, opposed 1:1 tapers, 0.05 mm fins and gaps, Z section flip. |
| enclosure | orbit | open, sealed, furnace. The roof can be hidden. Lighting control is unavailable on the baseline. The eight emitter bodies define geometry only. |

Use `--path` and `--control` to select non-default entries. The manifest fixes both GPU/API profiles, controls, materials, camera, target entity and zero-based face index, 4K rectangle masks [left, top, right, bottom] (exclusive right and bottom), and scoring indices. Reports hash each mask as ascending little-endian 32-bit row-major pixel indices, origin at top left. The SHA-256 lock includes source bytes and every scheduled command with its timestamp. Changes require a reviewed new lock and fresh baseline. Confirm masks and pick coordinates against actual 4K views before qualification. Record the exact GPU SKU, RAM, OS, driver, display Hz, thermal and power state alongside the run. Only the named hardware at 3840 × 2160 and above 60 Hz is eligible.

## Evidence boundary

- `inputs.jsonl` uses runner-relative nanoseconds. The app writes `CADIO_GLINT` JSON lines to `app.log` when `CADIO_GLINT_TRACE=1`. On macOS the app uses the Metal host clock. Elsewhere its clock starts at its first event. Sequence numbers join the two streams. The driver never subtracts timestamps from different clocks.
- `frames.jsonl` keeps the encode and GPU callback times separately. The worker generation links a completed upload to its original scene, view epoch and input. Repeat blits and raster fallback have their own paths. Renderer transfer counts exclude host readbacks. Unknown values remain null.
- `report.json` counts inputs and states per window. Metal events provide separate display and callback times. Zero display time records a drop. Absent or invalid feedback invalidates timing. It includes boundary gaps and drained inputs and uses nearest-rank percentiles. The patch scorer requires 100 matched endpoints per region and checks adjacent patches, independent reference batches, third-frame residual and release delay. Synthetic tests exercise rejection only. Full 4K reference images, optical controls, physical pick latency and flagship comparisons are still unmeasured.
- On macOS, optionally compile `swiftc -parse-as-library scripts/tests/viewport-frames-macos.swift -o /tmp/glint-observer` and add `--observer /tmp/glint-observer` to a **separate smoke**. With existing screen recording permission this records the arrival times and digests of changed centre pixels in this app's window. Neither ScreenCaptureKit arrival nor IOSurface publication establishes the display instant.

## Base evidence

For `14537c24207fbf1ffd2415d8e551954859e22de7`, all five native timing and fidelity results on both reference profiles are **unavailable**. The base exposes no frame-specific display feedback or independent pose marker. No 4K device pair, converged reference set or qualifying thermal run is asserted. Offscreen profilers cannot populate these results.

## Separate visibility check on macOS

Compile the observer with `swiftc -O -parse-as-library scripts/tests/viewport-frames-macos.swift -o /tmp/glint-observer`.
Run the smoke command with `CADIO_GLINT_MARKER=1` and `--observer /tmp/glint-observer`.
A 256 × 16 pixel marker identifies the encoded frame in that window. The observer
decodes its sync word and verifies an inverted copy. Check `observed_markers` and
`unknown_markers` in the report. This opt-in pass changes pixels and cannot
qualify timing or image quality. The unmarked run remains the default.

For an unmarked release replay supply `--marker-run /path/to/marked-smoke`.
Keep the executable, case, path, control, OS and manifest identical. Require at
least two distinct independently decoded IDs, all confirmed by native feedback,
and no unknown IDs. Frame IDs are local to each process. Each timed frame uses
its own callback, never an ID copied from another run. Exit codes 0 and 1 cover
the two timing windows only (pass or fail), 2 means unavailable. Smoke always
returns 2. Check the hardware, warmup and quality evidence independently.

## Pacing and reconstruction

The driver schedules sends independently of ordered replies, with a bounded
32-entry reply queue. Backpressure or a refused command stops the run and
retains the original denominator. On macOS, compare the actual sender
monotonic time to native presentation. Include dispatch delay and reject
a late final input, even if delivery to the app was delayed before input one.
The other platforms still require a native clock and display integration.

On a timestamp-capable direct device, `gpu.elapsed_ns` covers the first
instrumented pass through composition. `gpu.stages_ns` lists ordered
pass durations (including repeated filters). ReSTIR initial visibility and
candidate generation are fused. A busy map, unsupported device or invalid
sample leaves GPU timing unavailable. The tiny timing buffer has no pixels.
CPU scene preparation, device queue completion and native feedback are
separate measurements. Acceleration builds submitted before the first
instrumented pass are excluded from this GPU interval.

The direct path changes only the internal sample grid. When at least three
consecutive GPU measurements exceed 18 ms, reduce one tier. Require eight
consecutive measurements at or below 10 ms to raise it. Ignore missing
samples and retire the old feedback slot on a tier switch. Full-resolution
output and the unjittered engineering pick remain independent.

Reconstruction consumes the scene-linear signal and guides from the same
encoded sample. Preserve the tab, scene, material and lighting revisions,
current and previous transforms, jitter, exposure, sampled and drawable
sizes. Motion points from current to previous unjittered position in output
pixels with positive Y down. Pair positive view depth, world normal,
roughness, linear diffuse and specular albedos, instance and primitive IDs
with confidence. Unreliable secondary correspondences reject history.
A repeated blit cannot advance the pose or sample count. A changed
view invalidates the raw sum and count. Direct-light reservoirs, any
indirect cache and filtered HDR display history have separate validity
tests. Never write the filtered result back to the raw integrator.

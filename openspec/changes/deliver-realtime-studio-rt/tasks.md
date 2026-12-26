# Tasks: Real-Time Interactive Studio RT

## Wave 2: Motion Vectors, SVGF & Zero-Raster-Fallback Interactive Orbit

- [x] Carry 1-based `body_id` in `GpuTri` / `GpuTriShade` and `PrimaryGBuffer` (`geom_n.w`), and extend `PtUniforms` with `prev_view_proj`, `prev_cam_eye`, and `prev_cam_forward`.
- [x] Emit screen-space motion vectors (`prev_uv - cur_uv`), `expected_prev_t`, `cur_linear_t`, and `surface_id` in `pathtrace_hw.wgsl` and `pathtrace.wgsl` within `downlevel_defaults()` limits.
- [x] Implement `gpu/pathtrace_svgf.rs` and `gpu/pathtrace_svgf.wgsl` with ping-pong temporal history buffers, 2×2 bilinear disocclusion validation, responsive interactive EMA + luminance moments, 3×3 spatial variance bootstrapping (`history_len < 4`), and 3-pass variance-guided A-Trous filtering.
- [x] Wire zero-raster-fallback interactive orbit into `shell_nsh/viewport/{studio_rt.rs,studio_rt_offload.rs}` and `shell_nsh/viewport.rs` with adaptive interactive resolution, non-livelocking generation superseding, seamless step-up to 64/64 spp on settle, and `CADIO_RT_INTERACTIVE_RASTER=1` / CPU-adapter fallback.
- [x] Add unit and GPU tests in `gpu/pathtrace_svgf.rs`, `viewport/studio_rt*.rs`, and `tests/gpu_display/studio_rt.rs`; keep all Rust files `<= 1,500` LOC and all existing `gpu_display` tests green.
- [x] Benchmark `--release` interactive orbit and 64/64 spp settle on 619-body `radial_5_aircraft_engine.rs` (`CADIO_NSH_BACKGROUND=1`) and capture visual verification frames.

## Wave 3: Hardware Instancing, ReSTIR DI & Native Interop

- [x] Implement two-level TLAS/BLAS per-definition instancing (`gpu/pathtrace_instancing.rs`, `gpu/pathtrace_hw.{rs,wgsl}`, `gpu/pathtrace_gbuffer.{rs,wgsl}`, `session/scene.rs`) with `< 2 ms` TLAS-only kinematic updates (`0` BLAS rebuilds) and exact per-instance world-space motion vectors (`cur_to_prev`).
- [x] Add 3-pass ReSTIR DI direct-lighting reservoir resampling (`gpu/pathtrace_restir.{rs,wgsl}`: `M = 8` initial RIS + motion-vector temporal reuse `M <= 20` + 4-tap Pairwise MIS spatial reuse) preserving unbiased energy parity and `downlevel_defaults()` binding budgets.
- [x] Document macOS native interop assessment in `design.md` (measured M1 Pro readback+upload overhead, upstream `nsh-engine` opt-in `EXPERIMENTAL_RAY_QUERY` vs unsafe `IOSurface` FFI, and `MTLFXTemporalDenoiserScaler` fit), verify Wave 3 GPU tests, and benchmark `--release` 619-body `radial_5_aircraft_engine.rs` with live visual captures.

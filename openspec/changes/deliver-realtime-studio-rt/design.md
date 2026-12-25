# Design: Real-Time Interactive Studio RT (Wave 2 & Wave 3)

## Architecture & Dependency Direction

All rendering code stays inside `crates/cadio-app/src/gpu/` and `crates/cadio-app/src/shell_nsh/viewport/`, strictly preserving `docs/architecture.md` and `scripts/rust-dependency-baseline.txt`. Every compute and render pass stays within `wgpu::Limits::downlevel_defaults()` (`<= 4` storage buffers and `<= 4` storage textures per shader stage; `<= 32` color-attachment bytes per sample).

## Wave 2: Motion Vectors + SVGF + Zero-Raster-Fallback Orbit

### 1. Primary-Hit G-Buffer & Screen-Space Motion Vectors
- Reuse padding slots in `GpuTri` (`body_id`) and `GpuTriShade` (`body_id`) at zero extra buffer size (96 B / 48 B unchanged) and pack `surface_id = (body_id & 0xffff) * 256 + (material_index & 255) + 1` (exact in IEEE-754 `f32` up to `2^24`), with `0.0` for sky and `-1.0` for ground shadow-catcher.
- Output `body_id` in `PrimaryGBuffer` `geom_n.w` without adding a fourth render attachment.
- Extend `PtUniforms` with column-major `prev_view_proj`, `prev_cam_eye`, and `prev_cam_forward` (256 B total, 16-byte aligned).
- Emit `motion_out` at binding `19` (`Rgba32Float`: `prev_uv - cur_uv`, `expected_prev_t`, `cur_linear_t`) and store `surface_id` in `albedo_out.a` (leaving `.rgb` untouched for OIDN / UNet compatibility).
- Computing `expected_prev_t` from the primary world hit position against `prev_cam_eye`/`prev_cam_forward` prevents false disocclusion rejections during camera dolly/zoom.

### 2. SVGF Pipeline (`gpu/pathtrace_svgf.{rs,wgsl}`)
- **Ping-pong temporal history**: `history_radiance[2]` (`rad.rgb, surface_id`), `history_moments[2]` (`E[L], E[L^2], history_len, variance`), and `history_gbuffer[2]` (`smooth_n.xyz, linear_t`).
- **Pass 1 (`svgf_reproject_main`)**: Pure sky pixels bypass temporal blending (zero ghost trails). Surface/ground pixels run 2×2 bilinear tap validation rejecting disocclusions by surface/material/body ID, normal alignment (`dot >= 0.90`), relative depth against `expected_prev_t`, and viewport bounds. Valid pixels integrate with responsive EMA (`alpha = max(1 / history_len, alpha_min)` plus motion-velocity boost, capped `history_len = 12`) and update first/second luminance moments.
- **Pass 2 (`svgf_variance_main`)**: Demodulates radiance by primary albedo and computes 3×3 edge-aware spatial variance for newly disoccluded / short-history pixels (`history_len < 4`).
- **Pass 3 (`svgf_atrous_main`, 3 passes: steps 1, 2, 4)**: 3×3 Gaussian variance pre-filter feeds `sigma_l = phi_color * sqrt(g_var) + 1e-4` with surface-ID, normal, and depth edge stoppers and quadratic variance propagation (`sum(w^2 * var) / sum(w)^2`), remodulating albedo on pass 3.

### 3. Dual-Regime Accumulation & Zero-Raster-Fallback Viewport
- **Interactive regime (`interacting == true` or continuous camera orbit)**: On hardware ray-query backends (`HwOffload` or HW `Direct`, excluding CPU software adapters and active section clips, with `CADIO_RT_INTERACTIVE_RASTER=1` escape hatch), render at an interactive pixel budget (`<= 650_000` px) at 1 spp + SVGF and upscale via `RtPresenter`.
- **Non-livelocking offload superseding**: `HwOffloadWorker` overwrites queued unstarted poses in `desired_job` while still publishing completed interactive frames belonging to the active `scene_epoch`, so continuous 60 Hz mouse dragging never starves presentation and never flashes back to the rasterizer.
- **Settled regime (`interacting == false` and motion settled)**: Step up seamlessly to full interactive RT resolution (`2.0M` px HW / `1.5M` px SW) while retaining the latest RT texture on screen during the first full-res batch, then converge unbiased `1/N` to `64/64 spp`.

## Wave 3: Roadmap (Future PRs)

1. **Two-Level TLAS/BLAS Instancing**: Build one BLAS per unique part definition and update per-occurrence 3×4 TLAS instance transforms in `< 1 ms` during kinematic/slider/placement edits without re-flattening triangles.
2. **ReSTIR DI**: Spatiotemporal reservoir resampling over studio softboxes and future emissive CAD lights for lower 1-spp variance on complex multi-light interior cavities.
3. **Optional macOS MetalFX & Native Interop**: Share `IOSurface` / native Metal texture handles between the hardware RT device and NSH swapchain (eliminating RGBA8 readback/upload copy) and optionally hook MetalFX temporal upscaling on supported Apple Silicon hosts.

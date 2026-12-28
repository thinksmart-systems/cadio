# Proposal: Real-Time Interactive Studio RT (SVGF & Wave 3 Roadmap)

## Why

Wave 1 (`#390`) accelerated Studio RT progressive convergence on Apple Silicon by introducing cross-device Metal hardware ray queries (`MTLAccelerationStructure`), cache-line-aligned Aila-Laine BVH2, and adaptive GPU-paced batching. However, during interactive camera manipulation (orbit, pan, zoom), `shell_nsh/viewport.rs` still falls back to the rasterizer and resets path-tracing accumulation on every pointer drag or wheel event.

That creates two user-visible gaps:

1. **Visual pop on every camera drag**: Moving the camera flashes from physically-based path-traced lighting, shadows, and reflections back to the rasterizer, then flashes back to noisy 1-spp path tracing on release.
2. **No temporal reuse across frames**: Each camera pose starts from zero history instead of reprojecting valid surface radiance and luminance moments from the previous frame.

## What changes

Deliver **Wave 2 (True Interactive Realtime Path Tracing)** and establish the architecture roadmap for **Wave 3**:

1. **Screen-Space Motion Vectors & Primary-Hit G-Buffer Enrichment (Wave 2)**: Track previous-frame camera projection (`prev_view_proj`, `prev_cam_eye`, `prev_cam_forward`), carry per-body/material `surface_id` through `GpuTriShade` and `PrimaryGBuffer`, and emit per-pixel screen-space motion vectors (`prev_uv - cur_uv`), expected previous linear depth, and current linear depth cleanly across geometry, ground shadow-catcher, and sky without ghost trails.
2. **SVGF Temporal Reprojection & Variance-Guided A-Trous Denoising (Wave 2)**: Add a dedicated `gpu/pathtrace_svgf.{rs,wgsl}` compute pipeline with 2×2 bilinear disocclusion-validated temporal reprojection (normal alignment `dot >= 0.90`, relative depth threshold, surface/material/body ID match, viewport bounds), dual-regime accumulation (responsive EMA + luminance moments during motion; unbiased `1/N` convergence up to 64 spp when settled), 3×3 spatial variance bootstrapping for short history (`history_len < 4`), and 3-pass variance-guided A-Trous filtering.
3. **Zero-Raster-Fallback Interactive Orbit (Wave 2)**: Keep Studio RT active during `interacting == true` and continuous camera orbits on hardware ray-query backends (`HwOffload` and HW `Direct`) at an adaptive interactive resolution budget (`<= 20-30 ms/frame`) with non-livelocking latest-pose superseding and seamless step-up to full settled resolution on motion settle. Preserve safe rasterizer fallback on CPU software adapters (e.g., Mesa lavapipe), active section planes, or explicit `CADIO_RT_INTERACTIVE_RASTER=1`.
4. **Wave 3 Roadmap (Next Phase)**: Two-level TLAS/BLAS per-definition instancing (eliminating flattened mesh rebuilds on placement/kinematic edits), ReSTIR DI direct-lighting reservoir resampling for complex multi-light studio rigs, and optional macOS MetalFX temporal upscaling / native texture interop to eliminate cross-device CPU readback overhead.

### Non-goals

- Does not alter headless `render_spp` determinism or break existing `gpu_display` progressive/capture contracts.
- Does not introduce windowing/GPU dependencies into core crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, `cadio-design`).
- Does not force real-time path tracing onto CPU software adapters such as Mesa lavapipe.

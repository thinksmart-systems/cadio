## ADDED Requirements

### Requirement: Studio RT temporally reprojects and denoises interactive frames via SVGF

During interactive camera motion in `RenderMode::StudioRt`, the path tracer SHALL compute screen-space motion vectors from previous-frame projection, validate 2×2 reprojected history taps against normal alignment (`dot >= 0.90`), relative depth, surface/material/body ID, and viewport bounds, integrate radiance and luminance moments via responsive exponential moving average, and run variance-guided A-Trous denoising with 3×3 spatial variance bootstrapping for short history (`history_len < 4`).

#### Scenario: Interactive camera orbit rejects disocclusions without sky or silhouette ghosting

- **WHEN** a camera orbits across an assembly with adjacent metal bodies and a studio ground shadow-catcher
- **THEN** newly disoccluded pixels reject mismatched history taps, pure sky pixels bypass temporal blending, and every frame remains finite with lower variance than raw 1-spp output

#### Scenario: Settled views preserve unbiased progressive convergence and headless determinism

- **WHEN** camera motion stops or headless `view.capture` runs in `RenderMode::StudioRt`
- **THEN** the tracer accumulates unbiased `1/N` progressive samples up to the target sample count and produces deterministic captures matching identical inputs

### Requirement: Hardware Studio RT stays active during interactive camera orbit without rasterizer fallback

When `RenderMode::StudioRt` runs on a hardware ray-query backend without an active section clipping plane or CPU software adapter (and unless `CADIO_RT_INTERACTIVE_RASTER=1` is set), the desktop viewport SHALL remain in Studio RT throughout interactive orbit, pan, and zoom at an adaptive interactive resolution budget with latest-pose superseding, then step up seamlessly to settled full-resolution convergence without flashing back to the rasterizer.

#### Scenario: Dragging or orbiting on hardware ray-query never flashes the rasterizer

- **WHEN** a user orbits or zooms a multi-body assembly in `RenderMode::StudioRt` on a hardware ray-query GPU
- **THEN** the viewport presents live SVGF Studio RT frames continuously during motion and retains the latest RT frame on screen while stepping up to settled `64/64 spp` convergence

#### Scenario: CPU software adapters and explicit opt-out keep rasterizer interaction

- **WHEN** `RenderMode::StudioRt` runs on a CPU software adapter, with an active section plane, or with `CADIO_RT_INTERACTIVE_RASTER=1`
- **THEN** interactive camera drags fall back safely to the interactive rasterizer while idle views still converge progressively in Studio RT

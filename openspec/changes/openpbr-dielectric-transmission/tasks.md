## Phase 1: Studio RT OpenPBR Dielectric & Transmission

- [x] Add `Glass`, `FrostedGlass`, `TintedGlass`, and `FrostedAcrylic` presets and `DielectricParams` in `crates/cadio-app/src/gpu/pbr_presets.rs`, wired through `pbr.rs` and `view.rs`.
- [x] Upgrade `GpuMaterial` to 64 bytes (16-byte aligned) in `bvh.rs`, `pathtrace.wgsl`, and `pathtrace_hw.wgsl`.
- [x] Implement exact dielectric Fresnel, Walter 2007 GGX reflection + BTDF, Beer-Lambert absorption, per-lobe bounce budgets, clearcoat, and transparent shadow transmittance in both `pathtrace.wgsl` and `pathtrace_hw.wgsl`.
- [x] Add Studio RT integration tests covering preset parsing, rendering, transmission onto an interior object, and Beer-Lambert tinting (`studio_rt_openpbr_transparent_presets_transmit_and_tint_cleanly`).

## Phase 2: Interactive 120fps 2-Pass Screen-Space Transmission

- [ ] Partition opaque vs transmissive entities in interactive viewport rendering with a zero-overhead fast path for opaque scenes.
- [ ] Implement 5-level blurred opaque mip chain and screen-space refraction + frosted LOD + Fresnel + Beer-Lambert tinting in `scene.wgsl`.
- [ ] Add interactive 2-pass transmission GPU tests and visual verification.

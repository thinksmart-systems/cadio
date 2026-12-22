# Design

## Material Parameters & Layering

- `crates/cadio-app/src/gpu/pbr_presets.rs` defines `MaterialPreset` and `DielectricParams`, keeping `pbr.rs` within the 1,500-line ratchet and keeping core crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, `cadio-design`) free of GPU dependencies.
- `view.material` resolves both classic session presets and GPU studio presets (`glass`, `frosted_glass`, `tinted_glass`, `clear_acrylic`, `frosted_acrylic`) by canonical name or hyphenated alias.

## Phase 1: Studio RT Dielectric Transport (`bvh.rs`, `pathtrace.wgsl`, `pathtrace_hw.wgsl`)

- `GpuMaterial` is 64 bytes (`#[repr(C)]`, `bytemuck::Pod`, 16-byte WGSL aligned).
- Exact dielectric Fresnel `fresnel_dielectric(cos_theta_i, eta)` handles both air-to-solid and solid-to-air interfaces including TIR (`R = 1.0`).
- Unified Walter 2007 GGX VNDF reflection + transmission samples microfacet normal `h`, reflects with probability `F`, and refracts through `h` with probability `1 - F`, yielding crisp refraction at `roughness ~ 0.02` and physically blurred transmission at `roughness ~ 0.28–0.32`.
- Solid dielectrics (`thin_walled < 0.5`) track `in_medium` and `sigma_a = -log(attenuation_color) / attenuation_distance` for Beer-Lambert attenuation `exp(-sigma_a * t)`; thin-walled sheets skip Snell refraction bending and volume absorption.
- Per-lobe bounce budgets (`MAX_DIFFUSE_BOUNCES = 4`, `MAX_GLOSSY_BOUNCES = 6`, `MAX_TRANSMISSION_BOUNCES = 12`, `MAX_TOTAL_BOUNCES = 14`) keep multi-wall enclosures bright without slowing diffuse GI.
- `trace_shadow_transmittance` marches through transparent surfaces with Fresnel + Beer-Lambert attenuation, propagates the current absorption medium, uses external Snell reciprocity on straight shadow rays, applies `t_frac` only on entry/thin-walled boundaries, and conservatively returns `vec3(0.0)` on opaque hits or exhausted traversal budget.

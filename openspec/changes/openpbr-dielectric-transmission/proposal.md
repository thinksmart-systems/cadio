# OpenPBR Dielectric & Optical Transmission

## Why

Cadio's studio material library previously excluded physical optical transmission, limiting acrylic and glass enclosures to flat Fresnel shading or simple delta refraction without frosted roughness, volumetric Beer-Lambert absorption, or transparent shadow transmission.

## What Changes

- Add industry-standard transparent presets (`glass`, `frosted_glass`, `tinted_glass`, `frosted_acrylic`) alongside upgraded `acrylic` and `clear_acrylic` with physical OpenPBR / Principled BSDF v2 `DielectricParams` (`ior`, `transmission`, `attenuation_color`, `attenuation_distance`, `thin_walled`, `coat`, `coat_roughness`).
- Phase 1 (Studio RT): Upgrade `GpuMaterial` (64 bytes, 16-byte aligned) and both `pathtrace.wgsl` and `pathtrace_hw.wgsl` with exact unpolarized Snell-Fresnel + TIR, unified Walter 2007 GGX VNDF reflection and BTDF transmission, Beer-Lambert volumetric absorption, per-lobe bounce budgets (`4/6/12`, total cap `14`), clearcoat, and Fresnel/Beer-Lambert transparent shadow transmittance.
- Phase 2 (Interactive 120fps Viewport): Add zero-overhead-when-opaque 2-pass screen-space transmission with blurred mip chain refraction and frosted roughness LOD.

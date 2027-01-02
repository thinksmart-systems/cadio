#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures fail fast"
)]

mod annulus;
mod band_orientation;
mod band_side;
mod cap_holes;
mod capture;
mod cpu_cull;
mod culling_identity;
mod display_target;
mod freeform_loft_display;
mod ghost_preview;
mod glint_physical;
mod glint_reference;
mod gpu_highlights_wave2;
mod gpu_modes;
mod gpu_picking;
mod gpu_projection;
mod gpu_shading;
mod gpu_viewport_wave6;
mod gpu_wave9;
mod instancing_lod;
mod loop_convention;
mod occurrence_picking;
mod open_surface;
mod orbit_perf;
mod ring_orientation;
mod stress_heatmap;
mod studio_rt;
mod studio_rt_wave3;
mod surface_diagnostics;
mod surface_display_matrix;
mod transmission;
mod viewport_craft;
mod wall_coverage;
mod winding_compare;

mod edges_and_depth;
mod frame;
#[cfg(feature = "nsh-workbench")]
mod framing;
#[cfg(feature = "nsh-workbench")]
mod software_zbuf;
#[cfg(feature = "nsh-workbench")]
mod view;

mod geometry_pixels;
#[cfg(feature = "nsh-workbench")]
#[path = "../support/native.rs"]
mod native;

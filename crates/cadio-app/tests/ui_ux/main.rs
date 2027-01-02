#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures fail fast"
)]

#[cfg(feature = "nsh-workbench")]
#[path = "../support/design_fixture.rs"]
mod design_fixture;
mod gallery;

#[cfg(feature = "nsh-workbench")]
mod native_workbench;

#[cfg(feature = "nsh-workbench")]
mod native_configurations;

mod sketch_contract;
mod tab_contract;

#[cfg(feature = "nsh-workbench")]
mod native_drawing;

#[cfg(feature = "nsh-workbench")]
mod native_rebuild;

#[cfg(feature = "nsh-workbench")]
mod native_recovery;

#[cfg(feature = "nsh-workbench")]
mod native_review;

#[cfg(feature = "nsh-workbench")]
mod native_source;

#[cfg(feature = "nsh-workbench")]
mod native_panels;

#[cfg(feature = "nsh-workbench")]
mod native_gizmo;

#[cfg(feature = "nsh-workbench")]
mod native_gestures;

#[cfg(feature = "nsh-workbench")]
mod native_design;

#[cfg(feature = "nsh-workbench")]
mod icon_contact_sheet;

#[cfg(feature = "nsh-workbench")]
mod native_chrome;
#[cfg(feature = "nsh-workbench")]
mod native_drawing_links;
#[cfg(feature = "nsh-workbench")]
mod native_focus;

#[cfg(feature = "nsh-workbench")]
mod native_focus_parity_p0;

#[cfg(feature = "nsh-workbench")]
mod native_focus_create;

#[cfg(feature = "nsh-workbench")]
mod native_focus_custom_features;

#[cfg(feature = "nsh-workbench")]
mod native_focus_parity_p1;

#[cfg(feature = "nsh-workbench")]
mod native_focus_parity_p2;

#[cfg(feature = "nsh-workbench")]
mod native_focus_dogfood;

#[cfg(feature = "nsh-workbench")]
mod native_focus_dogfood_rework_and_drawings;

#[cfg(feature = "nsh-workbench")]
mod native_focus_sketch_inference;

#[cfg(feature = "nsh-workbench")]
mod native_focus_slider;

#[cfg(feature = "nsh-workbench")]
mod native_agent_bar_ghost;

#[cfg(feature = "nsh-workbench")]
mod native_assembly_browser;

#[cfg(feature = "nsh-workbench")]
mod native_inference;

#[cfg(feature = "nsh-workbench")]
mod native_sdk_semantics;

#[cfg(feature = "nsh-workbench")]
mod native_pin_to_agent;

#[cfg(feature = "nsh-workbench")]
mod native_print_preview;

#[cfg(feature = "nsh-workbench")]
mod drawing_polish;

#[cfg(feature = "nsh-workbench")]
mod native_stress_heatmap;

#[cfg(feature = "nsh-workbench")]
mod surface_diagnostics;

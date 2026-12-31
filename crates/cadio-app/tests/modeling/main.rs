#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures fail fast"
)]

mod body;
mod bore;
mod cam_gcode;
mod class_a_surfacing;
mod coil_spring_showcase;
mod coupled_assembly_mates;
#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
mod curved_boolean;
mod custom_feature_packages;
mod custom_features;
mod drawing_import;
mod drawing_polish;
mod example_delivery;
mod four_edge;
mod happy_path;
mod import_assembly;
mod interop_and_drawing;
mod linked_step_placements;
mod mass_properties;
mod mbd_pmi;
mod mbd_pmi_step;
mod modal_cae;
mod mold_castings;
#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
#[path = "../support/native.rs"]
mod native;
#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
mod pending;
mod piping_routing;
mod program;
mod projected_sketch;
mod rebuild_scheduler;
#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
mod rollback;
#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
mod selection;
mod semantic_selectors;
mod sheet_metal;
mod sketch3d;
mod sketch_arcs_and_projection;
mod sketch_constraint_solver;
mod sketch_constraints_persistence;
mod step_transfer;
mod support;
mod sweep;
mod wave15_parameters_and_sketch;
mod wave17_assembly_mates;
mod wave18_manufacturing_delivery;
mod wave19_mate_and_sketch_ux;
mod wave20_configs_patterns_polish;
mod wave21_exchange_ecosystem;
mod wave22_drawing_pdf_and_ui;
mod wave23_m4_modeling_wiring;
mod wave24_m5_direct_recognition_heal;
mod wave25_solvers_and_drawing_ui;
mod wave27_kernel_wiring;
mod wave28_kernel_wiring;
mod wave29_tnp_and_kinematics;
mod wave2b_blends_and_sweep_laws;
mod wave30_partition_and_kinematics;
mod wave31_tnp_reattach;
mod wave34_signature_anchors;
mod wave37_external_subassemblies;
#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
mod workbench;

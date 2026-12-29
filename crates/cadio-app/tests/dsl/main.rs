#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures fail fast"
)]

mod class_a_surfacing;
mod coupled_mates;
mod definition;
#[path = "../support/design_fixture.rs"]
mod design_fixture;
mod design_pane;
mod design_project;
mod design_replay;
mod design_source;
mod dsl_golden_corpus;
mod dsl_roundtrip_and_diagnostics;
mod lsp_and_stdlib;
mod run_program_and_patch;
mod rust_dsl_workbench;
mod semantic_selectors;
mod sketch3d;
mod standard_parts;
mod verticals;
mod wave16_rust_dsl_live;
mod wave19_rust_dsl_editor;
mod wave2b_blends_and_sweep_laws;
mod weld_drawing_symbols;
mod weldment_cut_list;

#[path = "../support/native.rs"]
mod native;

fn mounted() -> native::Mounted {
    native::Mounted::sized(cadio_app::shell_nsh::state::Workbench::new(), 1440., 900.)
}

// fs::copy can preserve the fixture's old modification time on macOS. A second run in
// the same Cargo target directory must recompile the original source after a test edited it.
fn write_fresh_source(source: &std::path::Path, copy: &std::path::Path) {
    std::fs::write(
        copy.join("src/lib.rs"),
        std::fs::read(source.join("src/lib.rs")).unwrap(),
    )
    .expect("a fresh copy of the fixture source");
}

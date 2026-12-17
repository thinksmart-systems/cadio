//! The states that must not compile, checked by compiling them.
//!
//! The offline registry has no `trybuild`, so the evidence is a fixture crate and a real
//! `cargo check`: a small package that depends on this one by path, one source per case, and
//! the diagnostic asserted from the compiler's own words. A compile error is the only proof
//! that a combination is unexpressible.

#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use std::path::{Path, PathBuf};
use std::process::Command;

/// Write a package that depends on this crate, then check one source against it.
fn check(crate_root: &Path, target: &Path, name: &str, source: &str) -> String {
    let dir = target.join(name);
    std::fs::create_dir_all(dir.join("src")).expect("a scratch package");
    std::fs::write(
        dir.join("Cargo.toml"),
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n\
             [workspace]\n\n[dependencies]\ncadio-design = {{ path = {:?} }}\n",
            crate_root.display().to_string()
        ),
    )
    .expect("a manifest");
    std::fs::write(dir.join("src/main.rs"), source).expect("a source");
    let workspace_lock = crate_root.join("../../Cargo.lock");
    if workspace_lock.is_file() {
        let _ = std::fs::copy(&workspace_lock, dir.join("Cargo.lock"));
    }

    let output = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned()))
        .arg("check")
        .arg("--offline")
        .arg("--quiet")
        .current_dir(&dir)
        .env("CARGO_TARGET_DIR", target.join("target"))
        .env_remove("RUSTC_WRAPPER")
        .output()
        .expect("cargo runs");
    assert!(
        !output.status.success(),
        "{name} compiled, which means the state is expressible"
    );
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn the_illegal_states_do_not_compile() {
    let crate_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let scratch =
        std::env::temp_dir().join(format!("cadio-design-compile-fail-{}", std::process::id()));

    // A tolerance stack whose worst case exceeds the budget, refused by a `const` assertion.
    let stack = check(
        &crate_root,
        &scratch,
        "stack",
        include_str!("ui/interval_budget_exceeded.rs"),
    );
    assert!(stack.contains("the worst case fits the budget"), "{stack}");

    // A length in millimetres added to a length in inches.
    let units = check(
        &crate_root,
        &scratch,
        "units",
        include_str!("ui/unit_add_mismatch.rs"),
    );
    assert!(units.contains("E0308"), "{units}");

    // A length in metres subtracted by a length in centimetres.
    let unit_sub = check(
        &crate_root,
        &scratch,
        "unit_sub",
        include_str!("ui/unit_sub_mismatch.rs"),
    );
    assert!(unit_sub.contains("E0308"), "{unit_sub}");

    // Placement::at refuses non-millimetre length types.
    let placement_unit = check(
        &crate_root,
        &scratch,
        "placement_unit",
        include_str!("ui/placement_wrong_unit.rs"),
    );
    assert!(placement_unit.contains("E0308"), "{placement_unit}");

    // An outline that never closes, asked to extrude.
    let open = check(
        &crate_root,
        &scratch,
        "open",
        include_str!("ui/open_profile_extrude.rs"),
    );
    assert!(open.contains("E0599") && open.contains("extrude"), "{open}");

    // A part that was never checked, asked to export STL or STEP.
    let unchecked = check(
        &crate_root,
        &scratch,
        "unchecked",
        include_str!("ui/unchecked_part_export.rs"),
    );
    assert!(
        unchecked.contains("E0599") && unchecked.contains("export_stl"),
        "{unchecked}"
    );

    let unchecked_step = check(
        &crate_root,
        &scratch,
        "unchecked_step",
        include_str!("ui/unchecked_part_export_step.rs"),
    );
    assert!(
        unchecked_step.contains("E0599") && unchecked_step.contains("export_step"),
        "{unchecked_step}"
    );

    // Checked::export_3mf refuses an unchecked Part receiver.
    let checked_recv = check(
        &crate_root,
        &scratch,
        "checked_recv",
        include_str!("ui/checked_export_wrong_receiver.rs"),
    );
    assert!(checked_recv.contains("E0308"), "{checked_recv}");

    let _ = std::fs::remove_dir_all(&scratch);
}

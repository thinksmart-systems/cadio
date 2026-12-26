//! End-to-end Rust DSL -> Session replay -> observe.sketch_3d / observe.cut_list ->
//! lift_document zero-unlifted round-trip tests for Wave 3 Track 3C Constrained 3D Sketch.

use cadio_app::session::{ParamCheck, Registry, UiSnapshot, builtin, program};
use cadio_design::{eval_rust_dsl, lift_document};
use cadio_kernel::validate::validate;
use serde_json::json;

#[test]
fn dsl_sketch3d_hollow_tube_and_weldment_replay_and_lift_losslessly() {
    let source = r#"
use cadio_design::prelude::*;

pub fn coolant_manifold() -> Part {
    let centerline = Sketch3D::new()
        .named("coolant_centerline")
        .point([0.0, 0.0, 0.0])
        .point([80.5, 1.0, -0.5])
        .point([80.0, 0.0, 0.0])
        .point([94.1421356237, 5.8578643763, 0.0])
        .point([100.0, 20.0, 0.0])
        .point([100.0, 90.0, 0.0])
        .line_3d(0, 1)
        .arc_3d(2, 3, 4)
        .line_3d(4, 5)
        .fixed(0, [0.0, 0.0, 0.0])
        .along_axis(0, Axis3D::X)
        .distance(0, 1, 80.0)
        .coincident(1, 2)
        .tangent(0, 1, 1)
        .distance(2, 4, 28.284271247461902)
        .on_plane(4, "xy")
        .tangent(1, 2, 4)
        .along_axis(2, Axis3D::Y)
        .distance(4, 5, 70.0);

    Part::new("coolant_manifold")
        .sketch_3d("centerline", centerline)
        .sweep_hollow_tube("pipe", 6.0, 4.0, Sketch3DRef::new("centerline"))
}

pub fn support_frame() -> Weldment {
    let frame_sketch = Sketch3D::new()
        .named("frame_skeleton")
        .point([0.0, 0.0, 0.0])
        .point([299.0, 1.0, -0.5])
        .point([300.5, 198.5, 0.4])
        .point([299.5, 200.5, 149.0])
        .line_3d(0, 1)
        .line_3d(1, 2)
        .line_3d(2, 3)
        .fixed(0, [0.0, 0.0, 0.0])
        .along_axis(0, Axis3D::X)
        .distance(0, 1, 300.0)
        .along_axis(1, Axis3D::Y)
        .distance(1, 2, 200.0)
        .along_axis(2, Axis3D::Z)
        .distance(2, 3, 150.0);

    let shs = Profile::square_tube(30.0, 3.0, 0.0);
    Weldment::build("support_frame", |w| {
        let _members = w.frame_from_sketch_3d("rail", &shs, &frame_sketch);
        w.trim("rail_0", "rail_1", JointKind::Miter);
        w.trim("rail_2", "rail_1", JointKind::Butt);
    })
}
"#;

    let eval = eval_rust_dsl(source).expect("evaluate Sketch3D hollow tube + weldment DSL");
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let mut session = program::replay(&registry, &eval.document)
        .expect("replay evaluated Sketch3D + weldment document");

    // 1. Inspect solved 3D sketch via read-only `observe.sketch_3d`.
    let ui = UiSnapshot::default();
    let obs = registry
        .call(
            "observe.sketch_3d",
            json!({ "id": "coolant_manifold/centerline" }),
            &mut session,
            &ui,
        )
        .expect("observe.sketch_3d")
        .result;
    assert_eq!(obs["chain_connected"], json!(true));
    assert!(obs["residual"].as_f64().unwrap() < 1e-8);

    // 2. Verify swept hollow tube solid is watertight.
    let pipe_feat = session
        .document_feature("coolant_manifold/pipe")
        .expect("swept pipe feature");
    let pipe_body = pipe_feat.body.as_deref().expect("swept pipe body");
    validate(pipe_body).expect("pipe must be a valid solid");
    let orig_pipe_vol = cadio_kernel::mass::volume(pipe_body);
    assert!(orig_pipe_vol > 1000.0);

    // 3. Verify weldment cut list from the 3D-sketch-driven spatial frame.
    let cut_list = registry
        .call("observe.cut_list", json!({}), &mut session, &ui)
        .expect("observe.cut_list")
        .result;
    let totals = cut_list["stock_totals"].as_array().expect("stock_totals");
    assert!(!totals.is_empty(), "cut list must report structural stock");
    let total_len: f64 = totals
        .iter()
        .map(|row| row["total_length_mm"].as_f64().unwrap())
        .sum();
    assert!(
        (620.0..=720.0).contains(&total_len),
        "expected ~650 mm spatial 3D frame stock, got {total_len}"
    );

    // 4. Lossless `lift_document` round-trip (`unlifted.is_empty()`).
    let lifted = lift_document(&eval.document);
    assert!(
        lifted.unlifted.is_empty(),
        "lift_document must lift all 3D sketch, hollow tube, and weldment records with zero unlifted: {:?}\n--- lifted ---\n{}",
        lifted.unlifted,
        lifted.source
    );

    // 5. Re-evaluate the lifted source and replay it to verify semantic equivalence.
    let re_eval = eval_rust_dsl(&lifted.source).unwrap_or_else(|err| {
        panic!(
            "re-evaluating lifted Sketch3D source failed: {err}\n--- lifted ---\n{}",
            lifted.source
        )
    });
    let re_session =
        program::replay(&registry, &re_eval.document).expect("replay re-evaluated lifted document");
    let re_pipe_vol = cadio_kernel::mass::volume(
        re_session
            .document_feature("coolant_manifold/pipe")
            .and_then(|f| f.body.as_deref())
            .expect("replayed lifted pipe body"),
    );
    assert!(
        (re_pipe_vol - orig_pipe_vol).abs() / orig_pipe_vol < 1e-6,
        "lifted pipe volume {re_pipe_vol} drifted from original {orig_pipe_vol}"
    );
}

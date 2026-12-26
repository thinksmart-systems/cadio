//! Wave 3C `cadio-design` DSL, `eval_rust_dsl`, and lossless `lift_document` round-trip tests
//! for Constrained 3D Sketch (`Sketch3D`) driving sweeps, hollow tubes, and spatial weldments.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use cadio_design::prelude::*;
use cadio_design::{eval_rust_dsl, lift_document};
use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
use cadio_kernel::validate::validate;
use cadio_model::Tolerance;

fn build_tube_sketch3d() -> Sketch3D {
    let r = 20.0_f64;
    let s45 = std::f64::consts::FRAC_1_SQRT_2;
    let chord = r * 2.0_f64.sqrt();
    Sketch3D::new()
        .named("coolant_tube_path")
        // 0..1: Run 1 along +X
        .point([0.1, -0.2, 0.1])
        .point([59.0, 1.0, -0.5])
        // 2..4: Arc 1 (90 deg in XY, R=20)
        .point([60.2, -0.3, 0.2])
        .point([60.0 + r * s45 + 0.5, 20.0 - r * s45 - 0.5, 0.3])
        .point([79.5, 20.5, -0.3])
        // 5: Run 2 along +Y (EqualLength to Run 1)
        .point([80.5, 79.0, 0.4])
        // 6..8: Spline3D outlet in Y=80 plane
        .point([80.5, 95.0, 1.0])
        .point([92.0, 110.0, 12.0])
        .point([108.0, 120.0, 28.0])
        .line_3d(0, 1) // entity 0
        .arc_3d(2, 3, 4) // entity 1
        .line_3d(4, 5) // entity 2
        .spline_3d([5, 6, 7, 8], 3) // entity 3
        .fixed(0, [0.0, 0.0, 0.0])
        .along_axis(0, Axis3D::X)
        .distance(0, 1, 60.0)
        .coincident(1, 2)
        .tangent(0, 1, 1)
        .on_plane(4, "xy")
        .distance(2, 4, chord)
        .tangent(1, 2, 4)
        .perpendicular(0, 2)
        .equal_length(0, 2)
        .tangent(2, 3, 5)
        .angle(0, 3, 45.0)
        .distance(5, 8, 50.0)
}

#[test]
fn compiled_sketch3d_drives_hollow_tube_part_and_weldment_frame() {
    let tube_part = Part::new("coolant_tube")
        .sketch_3d("path", build_tube_sketch3d())
        .sweep_hollow_tube("tube", 4.0.mm(), 2.5.mm(), Sketch3DRef::new("path"));

    let built = tube_part.body().expect("hollow tube part builds cleanly");
    validate(&built).expect("hollow tube validates");
    let mesh = tessellate(&built, Tolerance::default()).expect("tessellate");
    assert!(is_closed(&mesh), "hollow tube mesh must be watertight");
    assert!(mesh_volume(&mesh) > 5000.0);

    // Spatial 3D sketch weldment frame
    let clean_frame_sketch = Sketch3D::new()
        .point([0.0, 0.0, 0.0])
        .point([198.0, 2.0, -1.0])
        .point([201.0, 148.0, 2.0])
        .point([199.0, 151.0, 118.0])
        .line_3d(0, 1)
        .line_3d(1, 2)
        .line_3d(2, 3)
        .fixed(0, [0.0, 0.0, 0.0])
        .along_axis(0, Axis3D::X)
        .distance(0, 1, 200.0)
        .along_axis(1, Axis3D::Y)
        .distance(1, 2, 150.0)
        .along_axis(2, Axis3D::Z)
        .distance(2, 3, 120.0);

    let shs = Profile::square_tube(20.0, 2.0, 3.0);
    let weld = Weldment::build("rack_frame", |w| {
        let members = w
            .frame_from_sketch_3d("beam", &shs, &clean_frame_sketch)
            .expect("3D sketch weldment members");
        assert_eq!(members.len(), 3);
        w.trim(&members[0], &members[1], JointKind::Miter);
    });
    let doc = weld.to_document();
    assert_eq!(doc.program.len(), 4);

    // Lossless lift_document round-trip on the weldment document.
    let lifted = lift_document(&doc);
    assert!(
        lifted.unlifted.is_empty(),
        "expected zero unlifted records on weldment, got: {:?}",
        lifted.unlifted
    );
    let re_eval = eval_rust_dsl(&lifted.source).expect("re-evaluate lifted weldment DSL");
    assert_eq!(re_eval.document.program.len(), doc.program.len());
}

#[test]
fn eval_rust_dsl_and_lift_document_roundtrip_all_10_constraints_tube_and_weldment() {
    let source = r#"
use cadio_design::prelude::*;

pub fn tube_assembly_part() -> Part {
    let path = Sketch3D::new()
        .named("spatial_tube")
        .point([0.1, -0.1, 0.0])
        .point([58.0, 1.0, 0.2])
        .point([60.2, -0.2, 0.1])
        .point([74.5, 5.5, 0.2])
        .point([79.5, 20.5, -0.2])
        .point([80.5, 79.0, 0.3])
        .point([80.2, 95.0, 0.5])
        .point([92.0, 110.0, 12.0])
        .point([108.0, 120.0, 28.0])
        .line_3d(0, 1)
        .arc_3d(2, 3, 4)
        .line_3d(4, 5)
        .spline_3d([5, 6, 7, 8], 3)
        .fixed(0, [0.0, 0.0, 0.0])
        .along_axis(0, Axis3D::X)
        .distance(0, 1, 60.0)
        .coincident(1, 2)
        .tangent(0, 1, 1)
        .on_plane(4, "xy")
        .distance(2, 4, 28.284271247461902)
        .tangent(1, 2, 4)
        .perpendicular(0, 2)
        .equal_length(0, 2)
        .tangent(2, 3, 5)
        .angle(0, 3, 45.0)
        .distance(5, 8, 50.0);

    Part::new("tube_part")
        .sketch_3d("spine", path)
        .sweep_hollow_tube("tube", 4.0, 2.5, Sketch3DRef::new("spine"))
}

pub fn frame_weldment() -> Weldment {
    let rect = Sketch3D::new()
        .point([0.0, 0.0, 0.0])
        .point([98.0, 1.0, 0.0])
        .point([101.0, 59.0, 0.5])
        .point([1.0, 61.0, -0.5])
        .line_3d(0, 1)
        .line_3d(1, 2)
        .line_3d(2, 3)
        .fixed(0, [0.0, 0.0, 0.0])
        .along_axis(0, Axis3D::X)
        .distance(0, 1, 100.0)
        .perpendicular(0, 1)
        .on_plane(2, "xy")
        .distance(1, 2, 60.0)
        .parallel(0, 2)
        .equal_length(0, 2);

    let shs = Profile::square_tube(20.0, 2.0, 3.0);
    Weldment::build("spatial_frame", |w| {
        let members = w.frame_from_sketch_3d("m", &shs, &rect);
        w.trim("m_0", "m_1", JointKind::Miter);
        w.trim("m_1", "m_2", JointKind::Miter);
    })
}
"#;

    let eval1 = eval_rust_dsl(source).expect("eval_rust_dsl succeeds");
    assert_eq!(eval1.parts.len(), 1);
    let body1 = eval1.parts[0].body().expect("evaluate tube part body");
    validate(&body1).expect("tube part validates");
    let mesh1 = tessellate(&body1, Tolerance::default()).expect("tessellate tube");
    assert!(is_closed(&mesh1));
    let vol1 = mesh_volume(&mesh1);

    // Lossless lift_document round-trip across BOTH Sketch3D+hollow-tube part AND weldment!
    let lifted = lift_document(&eval1.document);
    assert!(
        lifted.unlifted.is_empty(),
        "lift_document must have zero unlifted records, got: {:?}\nsource:\n{}",
        lifted.unlifted,
        lifted.source
    );

    let eval2 = eval_rust_dsl(&lifted.source).expect("re-eval lifted source succeeds");
    let body2 = eval2.parts[0].body().expect("re-evaluate lifted tube part");
    validate(&body2).expect("lifted tube validates");
    let mesh2 = tessellate(&body2, Tolerance::default()).expect("tessellate lifted");
    let vol2 = mesh_volume(&mesh2);
    assert!(
        (vol1 - vol2).abs() < 1e-6,
        "lifted tube volume mismatch: vol1={vol1}, vol2={vol2}"
    );
    assert_eq!(eval1.document.program.len(), eval2.document.program.len());
}

#[test]
fn invalid_sketch3d_constraints_and_unknown_ids_refuse_upfront_before_lowering() {
    // 1. Undeclared point ID refuses before lowering with typed error naming sketch & id.
    let bad_pt = Sketch3D::new()
        .point([0.0, 0.0, 0.0])
        .point([10.0, 0.0, 0.0])
        .line_3d(0, 1)
        .fixed(99, [0.0, 0.0, 0.0]);
    let err = Part::new("p")
        .try_sketch_3d("bad_pt_sk", bad_pt)
        .unwrap_err();
    assert_eq!(err.feature, "p/bad_pt_sk");
    assert!(err.message.contains("99"), "unexpected error: {err}");

    // 2. Non-positive distance refuses upfront in eval_rust_dsl.
    let bad_dist_src = r#"
use cadio_design::prelude::*;
pub fn bad_part() -> Part {
    let sk = Sketch3D::new()
        .point([0.0, 0.0, 0.0])
        .point([10.0, 0.0, 0.0])
        .line_3d(0, 1)
        .distance(0, 1, -5.0);
    Part::new("p").sketch_3d("sk", sk)
}
"#;
    let err = eval_rust_dsl(bad_dist_src).unwrap_err();
    assert!(
        err.message.contains("distance") && err.message.contains("-5"),
        "expected distance refusal, got: {err}"
    );

    // 3. Out-of-range angle refuses upfront in eval_rust_dsl.
    let bad_angle_src = r#"
use cadio_design::prelude::*;
pub fn bad_part() -> Part {
    let sk = Sketch3D::new()
        .point([0.0, 0.0, 0.0])
        .point([10.0, 0.0, 0.0])
        .point([10.0, 10.0, 0.0])
        .line_3d(0, 1)
        .line_3d(1, 2)
        .angle(0, 1, 180.0);
    Part::new("p").sketch_3d("sk", sk)
}
"#;
    let err = eval_rust_dsl(bad_angle_src).unwrap_err();
    assert!(
        err.message.contains("angle") && err.message.contains("180"),
        "expected angle refusal, got: {err}"
    );
}

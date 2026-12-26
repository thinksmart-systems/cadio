//! Behavioral tests for Wave 4A Class-A surfacing & Catmull-Clark Sub-D <-> NURBS
//! builders, `eval_rust_dsl`, lossless `lift_document` round-trip, and upfront refusals.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures fail fast"
)]

use cadio_design::{
    FairingBoundaryConstraint, MatchReferenceBuilder, NurbsCurveBuilder, NurbsSurfaceBuilder, Part,
    SubdCageBuilder, SurfaceBoundarySide, SurfaceContinuityOrder, eval_rust_dsl, lift_document,
};
use cadio_kernel::mass::try_volume;
use cadio_kernel::validate::validate;
use cadio_model::{BodyKind, Unit};

fn wavy_curve_builder() -> NurbsCurveBuilder {
    let knots = [0.0, 0.0, 0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0, 1.0, 1.0];
    let n = 7usize;
    let pts: Vec<[f64; 3]> = (0..n)
        .map(|i| {
            let x = (knots[i + 1] + knots[i + 2] + knots[i + 3]) / 3.0 * 100.0;
            let z = if i == 3 { 4.0 } else { 0.0 };
            [x, 0.0, z]
        })
        .collect();
    NurbsCurveBuilder::new(3)
        .control(pts)
        .weights([1.0; 7])
        .knots(knots)
}

fn wavy_surface_builder() -> NurbsSurfaceBuilder {
    let knots = [0.0, 0.0, 0.0, 0.0, 0.33, 0.66, 1.0, 1.0, 1.0, 1.0];
    let g: Vec<f64> = (0..6)
        .map(|i| (knots[i + 1] + knots[i + 2] + knots[i + 3]) / 3.0)
        .collect();
    let mut b = NurbsSurfaceBuilder::new(3, 3);
    for (i, &u) in g.iter().enumerate() {
        let mut row = Vec::with_capacity(6);
        for (j, &v) in g.iter().enumerate() {
            let ripple = if (2..=3).contains(&i) && (2..=3).contains(&j) {
                2.5
            } else {
                0.0
            };
            row.push([u * 60.0, v * 60.0, ripple]);
        }
        b = b.row(row);
    }
    b.weights(vec![vec![1.0; 6]; 6])
        .knots_u(knots)
        .knots_v(knots)
}

#[test]
fn subd_builder_fair_face_and_extract_produce_valid_geometry() {
    let part = Part::new("hull")
        .subd_to_nurbs("subd_body", SubdCageBuilder::cube(12.0))
        .fair_face(
            "faired_face",
            "subd_body",
            0,
            FairingBoundaryConstraint::C0,
            0.5,
        )
        .nurbs_to_subd("extracted", "subd_body");

    let wire = part
        .body()
        .expect("subd + fair_face + nurbs_to_subd builds");
    assert_eq!(wire.kind, BodyKind::Wire);
    assert!(wire.edges.len() >= 12);

    let solid_part = Part::new("solid_hull")
        .subd_to_nurbs("subd_body", SubdCageBuilder::cube(12.0))
        .fair_face(
            "faired_face",
            "subd_body",
            0,
            FairingBoundaryConstraint::C0,
            0.5,
        );
    let solid = solid_part.body().expect("solid hull builds");
    assert_eq!(solid.kind, BodyKind::Solid);
    validate(&solid).expect("faired Sub-D solid must remain watertight");
    let vol = try_volume(&solid).expect("solid volume measurable");
    assert!(vol > 500.0, "expected solid volume > 500, got {vol}");
}

#[test]
fn inline_fair_curve_fair_surface_and_match_surface_build_and_lift_losslessly() {
    let target_patch = NurbsSurfaceBuilder::new(3, 3)
        .row([
            [0.0, 0.0, 0.0],
            [0.0, 10.0, 0.0],
            [0.0, 20.0, 0.0],
            [0.0, 30.0, 0.0],
        ])
        .row([
            [10.0, 0.0, 3.0],
            [10.0, 10.0, 3.0],
            [10.0, 20.0, 3.0],
            [10.0, 30.0, 3.0],
        ])
        .row([
            [20.0, 0.0, 1.5],
            [20.0, 10.0, 1.5],
            [20.0, 20.0, 1.5],
            [20.0, 30.0, 1.5],
        ])
        .row([
            [30.0, 0.0, 0.0],
            [30.0, 10.0, 0.0],
            [30.0, 20.0, 0.0],
            [30.0, 30.0, 0.0],
        ])
        .weights(vec![vec![1.0; 4]; 4])
        .knots_u([0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0])
        .knots_v([0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);

    let part = Part::new("class_a")
        .fair_curve(
            "c1",
            wavy_curve_builder(),
            FairingBoundaryConstraint::G1,
            5.0,
        )
        .fair_surface(
            "s1",
            wavy_surface_builder(),
            FairingBoundaryConstraint::C0,
            3.0,
        )
        .match_surface_with(
            "m1",
            target_patch,
            SurfaceBoundarySide::LowU,
            MatchReferenceBuilder::plane([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            SurfaceContinuityOrder::G2,
            FairingBoundaryConstraint::C0,
            1e-3,
        )
        .subd_to_nurbs("subd1", SubdCageBuilder::cube(10.0))
        .nurbs_to_subd("cage1", "subd1");

    let doc = part.program(Unit::Millimetre);
    let lifted = lift_document(&doc);
    assert!(
        lifted.is_complete(),
        "expected lossless lifting with zero unlifted records, got: {:?}",
        lifted.unlifted
    );

    let re_eval = eval_rust_dsl(&lifted.source).expect("lifted Class-A Rust DSL must evaluate");
    assert_eq!(
        re_eval.document.program.len(),
        doc.program.len(),
        "lifted program must preserve exact record count"
    );
    for (orig, roundtrip) in doc.program.iter().zip(&re_eval.document.program) {
        assert_eq!(orig.command, roundtrip.command);
    }

    let orig_body = part.body().expect("original part builds");
    let rt_body = re_eval.parts[0].body().expect("re-evaluated part builds");
    assert_eq!(orig_body.kind, rt_body.kind);
    assert_eq!(orig_body.edges.len(), rt_body.edges.len());
}

#[test]
fn eval_rust_dsl_supports_subd_fairing_and_continuity_builders() {
    let source = r#"
use cadio_design::{
    FairingBoundaryConstraint, MatchReferenceBuilder, NurbsSurfaceBuilder, Part,
    SubdCageBuilder, SurfaceBoundarySide, SurfaceContinuityOrder,
};

pub fn shell_part() -> Part {
    let cage = SubdCageBuilder::cube(16.0).crease(0, 1, 1.0);
    let patch = NurbsSurfaceBuilder::new(3, 3)
        .row([[0.0, 0.0, 0.0], [0.0, 10.0, 0.0], [0.0, 20.0, 0.0], [0.0, 30.0, 0.0]])
        .row([[10.0, 0.0, 2.0], [10.0, 10.0, 2.0], [10.0, 20.0, 2.0], [10.0, 30.0, 2.0]])
        .row([[20.0, 0.0, 1.0], [20.0, 10.0, 1.0], [20.0, 20.0, 1.0], [20.0, 30.0, 1.0]])
        .row([[30.0, 0.0, 0.0], [30.0, 10.0, 0.0], [30.0, 20.0, 0.0], [30.0, 30.0, 0.0]])
        .weights([
            [1.0, 1.0, 1.0, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [1.0, 1.0, 1.0, 1.0],
        ])
        .knots_u([0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0])
        .knots_v([0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);

    Part::new("shell_part")
        .match_surface(
            "matched",
            patch,
            SurfaceBoundarySide::LowU,
            MatchReferenceBuilder::plane([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            SurfaceContinuityOrder::G3,
        )
        .subd_to_nurbs("subd_solid", cage)
}
"#;
    let evaluated = eval_rust_dsl(source).expect("DSL source must evaluate cleanly");
    assert_eq!(evaluated.parts.len(), 1);
    let body = evaluated.parts[0].body().expect("DSL part builds");
    assert_eq!(body.kind, BodyKind::Solid);
    validate(&body).expect("DSL-evaluated Sub-D solid must be watertight");
    let vol_orig = try_volume(&body).expect("volume");

    // Lift and re-evaluate to verify full round-trip geometry equivalence.
    let lifted = lift_document(&evaluated.document);
    assert!(lifted.is_complete(), "unlifted: {:?}", lifted.unlifted);
    let rt = eval_rust_dsl(&lifted.source).expect("lifted DSL must re-evaluate");
    let rt_body = rt.parts[0].body().expect("re-evaluated DSL builds");
    let vol_rt = try_volume(&rt_body).expect("rt volume");
    assert!(
        (vol_orig - vol_rt).abs() <= 1e-6,
        "volume mismatch after lift round-trip: {vol_orig} vs {vol_rt}"
    );
}

#[test]
fn surfacing_builders_and_dsl_refuse_invalid_parameters_upfront() {
    let err = Part::new("bad_curve")
        .try_fair_curve(
            "c",
            &wavy_curve_builder(),
            FairingBoundaryConstraint::C0,
            0.0,
        )
        .expect_err("delta_max == 0.0 must refuse before lowering");
    assert!(err.to_string().contains("delta_max"));

    let err = Part::new("bad_surf")
        .try_fair_surface(
            "s",
            &wavy_surface_builder(),
            FairingBoundaryConstraint::G1,
            -0.25,
        )
        .expect_err("negative delta_max must refuse before lowering");
    assert!(err.to_string().contains("delta_max"));

    let err = Part::new("empty_subd")
        .try_subd_to_nurbs("q", &SubdCageBuilder::new(), None)
        .expect_err("empty SubdCageBuilder must refuse before lowering");
    assert!(!err.to_string().is_empty());

    let bad_dsl = r#"
use cadio_design::{FairingBoundaryConstraint, NurbsCurveBuilder, Part};
pub fn bad() -> Part {
    let c = NurbsCurveBuilder::new(3)
        .control([[0.0, 0.0, 0.0], [1.0, 0.0, 1.0], [2.0, 0.0, -1.0], [3.0, 0.0, 0.0]])
        .weights([1.0, 1.0, 1.0, 1.0])
        .knots([0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
    Part::new("bad").fair_curve("c1", c, FairingBoundaryConstraint::C0, -1.0)
}
"#;
    let dsl_err = eval_rust_dsl(bad_dsl).expect_err("negative delta_max must fail eval_rust_dsl");
    assert!(dsl_err.message.contains("delta_max"));
}

#[test]
fn match_face_side_preserves_explicit_target_side_losslessly_across_lift_and_eval() {
    let part = Part::new("side_match")
        .subd_to_nurbs("hull", SubdCageBuilder::cube(12.0))
        .match_face_side(
            "m_side",
            "hull",
            0,
            SurfaceBoundarySide::HighU,
            1,
            SurfaceContinuityOrder::G2,
            FairingBoundaryConstraint::G1,
            2e-3,
        );
    let doc = part.program(Unit::Millimetre);
    let lifted = lift_document(&doc);
    assert!(
        lifted.is_complete(),
        "match_face_side must lift losslessly: {:?}",
        lifted.unlifted
    );
    assert!(
        lifted.source.contains(".match_face_side(")
            && lifted.source.contains("SurfaceBoundarySide::HighU"),
        "lifted source must emit .match_face_side with explicit SurfaceBoundarySide::HighU:\n{}",
        lifted.source
    );

    let re_eval = eval_rust_dsl(&lifted.source).expect("lifted match_face_side must re-evaluate");
    assert_eq!(re_eval.document.program.len(), doc.program.len());
    let orig_params = &doc.program[1].params;
    let rt_params = &re_eval.document.program[1].params;
    assert_eq!(orig_params["target_side"], rt_params["target_side"]);
    assert_eq!(rt_params["target_side"], serde_json::json!("high_u"));
    assert_eq!(
        orig_params["preserve_opposite"],
        rt_params["preserve_opposite"]
    );
    assert_eq!(orig_params["c0_tolerance"], rt_params["c0_tolerance"]);
}

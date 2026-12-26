//! End-to-end Rust DSL -> Session replay -> `lift_document` round-trip tests for
//! Wave 4A Class-A variational fairing, G1/G2/G3 continuity matching, and Sub-D <-> NURBS.

use cadio_app::session::{ParamCheck, Registry, builtin, program};
use cadio_design::{eval_rust_dsl, lift_document};
use cadio_kernel::mass::try_volume;
use cadio_kernel::validate::validate;

#[test]
fn class_a_rust_dsl_replays_in_session_and_lifts_losslessly() {
    let source = r#"
use cadio_design::{
    FairingBoundaryConstraint, MatchReferenceBuilder, NurbsCurveBuilder,
    NurbsSurfaceBuilder, Part, SubdCageBuilder, SurfaceBoundarySide,
    SurfaceContinuityOrder,
};

pub fn class_a_hull() -> Part {
    let curve = NurbsCurveBuilder::new(3)
        .control([
            [0.0, 0.0, 0.0],
            [16.6666666667, 0.0, 0.0],
            [33.3333333333, 0.0, 0.0],
            [50.0, 0.0, 3.0],
            [66.6666666667, 0.0, 0.0],
            [83.3333333333, 0.0, 0.0],
            [100.0, 0.0, 0.0],
        ])
        .weights([1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0])
        .knots([0.0, 0.0, 0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0, 1.0, 1.0]);

    let patch = NurbsSurfaceBuilder::new(3, 3)
        .row([[0.0, 0.0, 0.0], [0.0, 10.0, 0.0], [0.0, 20.0, 0.0], [0.0, 30.0, 0.0]])
        .row([[10.0, 0.0, 2.5], [10.0, 10.0, 2.5], [10.0, 20.0, 2.5], [10.0, 30.0, 2.5]])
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

    Part::new("class_a_hull")
        .fair_curve("profile", curve, FairingBoundaryConstraint::G1, 3.0)
        .match_surface(
            "transition",
            patch,
            SurfaceBoundarySide::LowU,
            MatchReferenceBuilder::plane([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            SurfaceContinuityOrder::G2,
            FairingBoundaryConstraint::C0,
            0.001,
        )
        .subd_to_nurbs("hull_solid", SubdCageBuilder::cube(14.0))
        .nurbs_to_subd("hull_cage", "hull_solid")
}
"#;

    let eval = eval_rust_dsl(source).expect("DSL evaluates cleanly");
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let session =
        program::replay(&registry, &eval.document).expect("DSL document replays into live Session");

    assert_eq!(session.features().len(), 4);
    let hull_body = session.features()[2].body.as_ref().expect("hull solid");
    validate(hull_body).expect("replayed Sub-D solid validates");
    let vol_1 = try_volume(hull_body).expect("volume");

    // Lift -> re-evaluate -> replay and confirm identical volume & zero unlifted records.
    let lifted = lift_document(&eval.document);
    assert!(
        lifted.is_complete(),
        "expected zero unlifted records, got {:?}",
        lifted.unlifted
    );
    let eval_2 = eval_rust_dsl(&lifted.source).expect("lifted DSL re-evaluates");
    assert_eq!(eval_2.document.program.len(), eval.document.program.len());
    let session_2 =
        program::replay(&registry, &eval_2.document).expect("lifted DSL replays cleanly");
    assert_eq!(session_2.features().len(), 4);
    let hull_body_2 = session_2.features()[2]
        .body
        .as_ref()
        .expect("replayed hull");
    let vol_2 = try_volume(hull_body_2).expect("volume 2");
    assert!(
        (vol_1 - vol_2).abs() <= 1e-6,
        "volume drifted across DSL -> Session -> lift -> DSL round-trip: {vol_1} vs {vol_2}"
    );
}

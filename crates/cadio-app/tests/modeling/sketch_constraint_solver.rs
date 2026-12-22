//! Behavior-driven regression tests for the 2D sketch geometric constraint solver,
//! coupled `doc.dimension` routing, DOF diagnostics in `observe.sketch`,
//! save/reopen/undo/redo determinism, and exact closed-form extruded volumes.

use super::support::{call_session, strict_registry};
use cadio_app::session::Session;
use cadio_app::session::sketch_constraints::{
    ConstraintKind, ConstraintStatus, SketchConstraint, constraint_status_label, solve_constraints,
};
use cadio_model::Point2;
use serde_json::{Value, json};

fn call(
    session: &mut Session,
    id: &str,
    params: Value,
) -> Result<Value, cadio_app::session::CommandError> {
    let registry = strict_registry();
    call_session(&registry, session, id, params)
}

fn feature_volume(session: &Session, id: &str) -> f64 {
    let body = session
        .features()
        .iter()
        .find(|f| f.id == id)
        .and_then(|f| f.body.as_ref())
        .expect("built feature body");
    cadio_kernel::validate::validate(body).expect("closed manifold B-Rep");
    cadio_kernel::mass::volume(body)
}

#[test]
fn dof_diagnostics_distinguish_under_well_over_and_inconsistent() {
    let base_pts = vec![
        Point2::new(0.0, 0.0),
        Point2::new(20.0, 0.5),
        Point2::new(20.5, 10.0),
        Point2::new(-0.3, 10.2),
    ];

    // 1. Under-constrained: H/V + 2 lengths without Fixed retains 2 translational DOF.
    let mut under_pts = base_pts.clone();
    let mut arcs = Vec::new();
    let base = vec![
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
        SketchConstraint::new(ConstraintKind::Vertical { segment: 1 }),
        SketchConstraint::new(ConstraintKind::Horizontal { segment: 2 }),
        SketchConstraint::new(ConstraintKind::Vertical { segment: 3 }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 0,
            b: 1,
            value: 30.0,
        }),
        SketchConstraint::new(ConstraintKind::Distance {
            a: 1,
            b: 2,
            value: 15.0,
        }),
    ];
    let under = solve_constraints(&mut under_pts, &mut arcs, &base, &[], None);
    assert_eq!(under.status, ConstraintStatus::UnderConstrained(2));
    assert_eq!(constraint_status_label(under.status), "under_constrained");
    assert_eq!(under.dof, 2);
    assert!(under.residual < 1e-6);
    assert!(under.conflicting_constraints.is_empty());
    assert!(under.redundant_constraints.is_empty());

    // 2. Well-constrained: pin vertex 0 -> 0 DOF, zero residual, no redundancy.
    let mut well_pts = base_pts.clone();
    let mut well_constraints = base.clone();
    well_constraints.push(SketchConstraint::new(ConstraintKind::Fixed {
        vertex: 0,
        x: 0.0,
        y: 0.0,
    }));
    let well = solve_constraints(&mut well_pts, &mut arcs, &well_constraints, &[], None);
    assert_eq!(well.status, ConstraintStatus::FullyConstrained);
    assert_eq!(constraint_status_label(well.status), "well_constrained");
    assert_eq!(well.dof, 0);
    assert!(well.residual < 1e-6);
    assert!(well.conflicting_constraints.is_empty());
    assert!(well.redundant_constraints.is_empty());

    // 3. Over-constrained (consistent but redundant): add matching distance on opposite edge.
    let mut over_pts = base_pts.clone();
    let mut over_constraints = well_constraints.clone();
    over_constraints.push(SketchConstraint::new(ConstraintKind::Distance {
        a: 2,
        b: 3,
        value: 30.0,
    }));
    let over = solve_constraints(&mut over_pts, &mut arcs, &over_constraints, &[], None);
    assert_eq!(over.status, ConstraintStatus::OverConstrained);
    assert_eq!(constraint_status_label(over.status), "over_constrained");
    assert_eq!(over.dof, 0);
    assert!(over.residual < 1e-6);
    assert!(
        !over.redundant_constraints.is_empty(),
        "over-constrained report must identify redundant constraints: {over:?}"
    );
    assert!(over.conflicting_constraints.is_empty());

    // 4. Inconsistent: conflicting opposite edge length (30 vs 45).
    let mut bad_pts = base_pts;
    let mut bad_constraints = well_constraints;
    bad_constraints.push(SketchConstraint::new(ConstraintKind::Distance {
        a: 2,
        b: 3,
        value: 45.0,
    }));
    let bad = solve_constraints(&mut bad_pts, &mut arcs, &bad_constraints, &[], None);
    assert_eq!(bad.status, ConstraintStatus::Inconsistent);
    assert_eq!(constraint_status_label(bad.status), "inconsistent");
    assert!(bad.residual > 1e-6);
    assert!(
        !bad.conflicting_constraints.is_empty(),
        "inconsistent report must identify conflicting constraints: {bad:?}"
    );
}

#[test]
fn coupled_multi_dimension_rectangle_solves_and_extrudes_to_closed_form_volume() {
    let mut session = Session::new();
    call(
        &mut session,
        "doc.create_profile",
        json!({
            "points": [[0.0, 0.0], [20.0, 0.0], [20.0, 10.0], [0.0, 10.0]],
            "below": 5.0,
            "above": 5.0
        }),
    )
    .expect("create profile");

    call(
        &mut session,
        "doc.set_constraints",
        json!({
            "id": "f1",
            "constraints": [
                {"kind": "fixed", "vertex": 0, "x": 0.0, "y": 0.0},
                {"kind": "horizontal", "segment": 0},
                {"kind": "vertical", "segment": 1},
                {"kind": "horizontal", "segment": 2},
                {"kind": "vertical", "segment": 3}
            ]
        }),
    )
    .expect("attach rectangle constraints");

    // Two adjacent segments sharing vertex 1: both route through the 2D constraint solver.
    call(
        &mut session,
        "doc.dimension",
        json!({"id": "f1", "segment": 0, "kind": "length", "value": 30.0}),
    )
    .expect("first dimension");
    call(
        &mut session,
        "doc.dimension",
        json!({"id": "f1", "segment": 1, "kind": "length", "value": 15.0}),
    )
    .expect("second coupled dimension sharing vertex 1");

    // Exact closed-form volume: 30 * 15 * 10 = 4500 mm^3.
    let vol = feature_volume(&session, "f1");
    assert!(
        (vol - 4500.0).abs() < 1e-6,
        "expected 4500.0 mm^3, got {vol}"
    );

    // observe.sketch exposes well_constrained / 0 DOF on the persisted sketch.
    let obs = call(&mut session, "observe.sketch", json!({"id": "f1"})).expect("observe.sketch");
    assert_eq!(obs["constraint_status"], json!("well_constrained"));
    assert_eq!(obs["dof"], json!(0));
    assert_eq!(
        obs["sketches"][0]["constraint_status"],
        json!("well_constrained")
    );
    assert_eq!(obs["sketches"][0]["dof"], json!(0));
    assert_eq!(
        obs["sketches"][0]["dimensions"].as_array().unwrap().len(),
        2
    );

    // A redundant third dimension on the opposite side is refused cleanly without mutating.
    let rev_before = session.revision();
    let err = call(
        &mut session,
        "doc.dimension",
        json!({"id": "f1", "segment": 2, "kind": "length", "value": 30.0}),
    )
    .expect_err("redundant opposite-side dimension refused");
    assert!(
        err.to_string().contains("over-constrained"),
        "expected over-constrained refusal, got: {err}"
    );
    assert_eq!(session.revision(), rev_before);
    assert!((feature_volume(&session, "f1") - 4500.0).abs() < 1e-6);
}

#[test]
fn l_bracket_coupled_constraints_and_dimensions_match_exact_closed_form() {
    let mut session = Session::new();
    // 6-vertex L-bracket: overall 30x20, with 10x10 legs (notch 20x10 cut out of top-right).
    // Start from rough perturbed coordinates.
    call(
        &mut session,
        "doc.create_profile",
        json!({
            "points": [
                [0.0, 0.0],
                [24.0, 0.5],
                [24.5, 8.0],
                [11.0, 8.2],
                [10.8, 18.0],
                [-0.2, 18.5]
            ],
            "below": 5.0,
            "above": 5.0
        }),
    )
    .expect("create rough L-bracket");

    // H/V + Perpendicular + Equal legs + Fixed origin.
    call(
        &mut session,
        "doc.set_constraints",
        json!({
            "id": "f1",
            "constraints": [
                {"kind": "fixed", "vertex": 0, "x": 0.0, "y": 0.0},
                {"kind": "horizontal", "segment": 0},
                {"kind": "perpendicular", "a": 0, "b": 1},
                {"kind": "horizontal", "segment": 2},
                {"kind": "vertical", "segment": 3},
                {"kind": "horizontal", "segment": 4},
                {"kind": "vertical", "segment": 5},
                {"kind": "equal", "a": 1, "b": 4}
            ]
        }),
    )
    .expect("constrain L-bracket");

    // Drive three coupled dimensions: bottom=30, right-leg-height=10 (=top-leg-width via Equal), left-height=20.
    call(
        &mut session,
        "doc.dimension",
        json!({"id": "f1", "segment": 0, "kind": "length", "value": 30.0}),
    )
    .expect("bottom length 30");
    call(
        &mut session,
        "doc.dimension",
        json!({"id": "f1", "segment": 1, "kind": "length", "value": 10.0}),
    )
    .expect("leg thickness 10");
    call(
        &mut session,
        "doc.dimension",
        json!({"id": "f1", "segment": 5, "kind": "length", "value": 20.0}),
    )
    .expect("left height 20");

    // Area = 30*10 + 10*10 = 400 mm^2; depth = 10 mm => volume = 4000 mm^3.
    let vol = feature_volume(&session, "f1");
    assert!(
        (vol - 4000.0).abs() < 1e-5,
        "expected L-bracket volume 4000.0 mm^3, got {vol}"
    );
}

#[test]
fn angled_polygon_with_angle_and_coincident_constraints_solves_to_tolerance() {
    // 1. Coincident vertex constraint snaps two vertices together within 1e-6.
    let mut pts = vec![
        Point2::new(0.0, 0.0),
        Point2::new(10.0, 0.0),
        Point2::new(10.5, 0.4),
        Point2::new(0.0, 8.0),
    ];
    let mut arcs = Vec::new();
    let coinc = vec![
        SketchConstraint::new(ConstraintKind::Fixed {
            vertex: 0,
            x: 0.0,
            y: 0.0,
        }),
        SketchConstraint::new(ConstraintKind::Fixed {
            vertex: 1,
            x: 10.0,
            y: 0.0,
        }),
        SketchConstraint::new(ConstraintKind::Coincident { a: 1, b: 2 }),
    ];
    let rep = solve_constraints(&mut pts, &mut arcs, &coinc, &[], None);
    assert!(rep.residual < 1e-6, "coincident residual: {}", rep.residual);
    assert!(pts[1].distance(pts[2]) < 1e-6);

    // 2. Angled right trapezoid in Session: bottom=20 (horizontal), left=10 (vertical),
    //    top horizontal, and right edge at 45 degrees to bottom -> top width = 20 - 10 = 10,
    //    area = 0.5 * (20 + 10) * 10 = 150 mm^2, depth = 4 mm => volume = 600 mm^3.
    let mut session = Session::new();
    call(
        &mut session,
        "doc.create_profile",
        json!({
            "points": [[0.0, 0.0], [20.0, 0.0], [12.0, 9.0], [0.0, 9.0]],
            "below": 2.0,
            "above": 2.0
        }),
    )
    .expect("create trapezoid");

    call(
        &mut session,
        "doc.set_constraints",
        json!({
            "id": "f1",
            "constraints": [
                {"kind": "fixed", "vertex": 0, "x": 0.0, "y": 0.0},
                {"kind": "horizontal", "segment": 0},
                {"kind": "horizontal", "segment": 2},
                {"kind": "vertical", "segment": 3},
                {"kind": "distance", "a": 0, "b": 1, "value": 20.0},
                {"kind": "distance", "a": 3, "b": 0, "value": 10.0},
                {"kind": "angle", "a": 0, "b": 1, "value": 135.0}
            ]
        }),
    )
    .expect("constrain angled trapezoid");

    let vol = feature_volume(&session, "f1");
    assert!(
        (vol - 600.0).abs() < 1e-5,
        "expected angled trapezoid volume 600.0 mm^3, got {vol}"
    );
    let obs = call(&mut session, "observe.sketch", json!({"id": "f1"})).expect("observe.sketch");
    assert_eq!(obs["constraint_status"], json!("well_constrained"));
    assert_eq!(obs["dof"], json!(0));
}

#[test]
fn coupled_line_length_and_adjacent_arc_radius_solve_together() {
    let mut session = Session::new();
    call(
        &mut session,
        "doc.create_profile",
        json!({
            "points": [[0.0, 0.0], [10.0, 0.0], [10.0, 6.0], [0.0, 6.0]],
            "arcs": [{"after": 2, "through": [5.0, 11.0]}],
            "below": 2.5,
            "above": 2.5
        }),
    )
    .expect("create arched profile");

    // Dimension straight segment 1 (shares vertex 2 with arc segment 2), then arc segment 2 radius.
    call(
        &mut session,
        "doc.dimension",
        json!({"id": "f1", "segment": 1, "kind": "length", "value": 8.0}),
    )
    .expect("dimension straight segment 1");
    call(
        &mut session,
        "doc.dimension",
        json!({"id": "f1", "segment": 2, "kind": "radius", "value": 6.0}),
    )
    .expect("dimension adjacent arc segment 2 sharing vertex 2");

    let edit = session.sketch_edit_data("f1").expect("sketch edit data");
    let seg1_len = Point2::new(edit.points[1][0], edit.points[1][1])
        .distance(Point2::new(edit.points[2][0], edit.points[2][1]));
    assert!(
        (seg1_len - 8.0).abs() < 1e-6,
        "segment 1 length should stay 8.0, got {seg1_len}"
    );
    let arc = cadio_model::Segment::arc_through(
        Point2::new(edit.points[2][0], edit.points[2][1]),
        Point2::new(edit.arcs[0].through[0], edit.arcs[0].through[1]),
        Point2::new(edit.points[3][0], edit.points[3][1]),
    )
    .expect("valid circular arc");
    let cadio_model::Segment::Arc { radius, .. } = arc else {
        panic!("expected arc segment");
    };
    assert!(
        (radius - 6.0).abs() < 1e-6,
        "arc radius should be 6.0, got {radius}"
    );
    let _vol = feature_volume(&session, "f1");
}

#[test]
fn infeasible_triangle_inequality_is_refused_leaving_document_intact() {
    let mut session = Session::new();
    call(
        &mut session,
        "doc.create_profile",
        json!({
            "points": [[0.0, 0.0], [10.0, 0.0], [5.0, 8.0]],
            "below": 2.5,
            "above": 2.5
        }),
    )
    .expect("create triangle");

    call(
        &mut session,
        "doc.dimension",
        json!({"id": "f1", "segment": 0, "kind": "length", "value": 10.0}),
    )
    .expect("edge 0 = 10");
    call(
        &mut session,
        "doc.dimension",
        json!({"id": "f1", "segment": 1, "kind": "length", "value": 10.0}),
    )
    .expect("edge 1 = 10");

    let rev_before = session.revision();
    let pts_before = session.sketch_edit_data("f1").expect("before").points;
    let vol_before = feature_volume(&session, "f1");

    // 10 + 10 < 25 violates triangle inequality -> must refuse naming conflicting constraints.
    let err = call(
        &mut session,
        "doc.dimension",
        json!({"id": "f1", "segment": 2, "kind": "length", "value": 25.0}),
    )
    .expect_err("infeasible triangle inequality must be refused");
    let msg = err.to_string();
    assert!(
        msg.contains("inconsistent") && msg.contains("constraints"),
        "expected named inconsistent refusal with conflicting constraints, got: {msg}"
    );

    // Document must be completely unchanged.
    assert_eq!(session.revision(), rev_before);
    assert_eq!(
        session.sketch_edit_data("f1").expect("after").points,
        pts_before
    );
    assert!((feature_volume(&session, "f1") - vol_before).abs() < 1e-12);
}

#[test]
fn coupled_dimensions_are_deterministic_across_save_reopen_and_undo_redo() {
    let mut session = Session::new();

    call(
        &mut session,
        "doc.create_profile",
        json!({
            "points": [[0.0, 0.0], [20.0, 0.0], [20.0, 10.0], [0.0, 10.0]],
            "below": 5.0,
            "above": 5.0
        }),
    )
    .expect("create profile");
    call(
        &mut session,
        "doc.set_constraints",
        json!({
            "id": "f1",
            "constraints": [
                {"kind": "fixed", "vertex": 0, "x": 0.0, "y": 0.0},
                {"kind": "horizontal", "segment": 0},
                {"kind": "vertical", "segment": 1},
                {"kind": "horizontal", "segment": 2},
                {"kind": "vertical", "segment": 3}
            ]
        }),
    )
    .expect("set constraints");
    call(
        &mut session,
        "doc.dimension",
        json!({"id": "f1", "segment": 0, "kind": "length", "value": 25.0}),
    )
    .expect("first dimension");
    let vol_after_first = feature_volume(&session, "f1");
    call(
        &mut session,
        "doc.dimension",
        json!({"id": "f1", "segment": 1, "kind": "length", "value": 12.0}),
    )
    .expect("second coupled dimension");

    let solved_pts = session.sketch_edit_data("f1").expect("solved pts").points;
    let solved_vol = feature_volume(&session, "f1");
    assert!((solved_vol - 3000.0).abs() < 1e-6);

    // Undo and redo must be bit-for-bit deterministic.
    call(&mut session, "doc.undo", json!({})).expect("undo");
    assert!((feature_volume(&session, "f1") - vol_after_first).abs() < 1e-9);
    call(&mut session, "doc.redo", json!({})).expect("redo");
    let redone_pts = session.sketch_edit_data("f1").expect("redone pts").points;
    assert_eq!(redone_pts, solved_pts);
    assert!((feature_volume(&session, "f1") - solved_vol).abs() < 1e-12);

    // Save and reopen in a fresh Session: points, volume, and DOF must match identically.
    let tmp = std::env::temp_dir().join(format!(
        "cadio-sketch-solver-determinism-{}.cadio",
        std::process::id()
    ));
    let tmp_str = tmp.to_string_lossy().to_string();
    call(&mut session, "doc.save", json!({"path": tmp_str})).expect("save");

    let mut reopened = Session::new();
    let open_res = call(&mut reopened, "doc.open", json!({"path": tmp_str}));
    let _ = std::fs::remove_file(&tmp);
    open_res.expect("reopen saved document");

    let reopened_pts = reopened
        .sketch_edit_data("f1")
        .expect("reopened pts")
        .points;
    for (a, b) in solved_pts.iter().zip(reopened_pts.iter()) {
        assert!((a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9);
    }
    assert!((feature_volume(&reopened, "f1") - solved_vol).abs() < 1e-9);
    let obs = call(&mut reopened, "observe.sketch", json!({"id": "f1"})).expect("observe.sketch");
    assert_eq!(obs["constraint_status"], json!("well_constrained"));
    assert_eq!(obs["dof"], json!(0));
}

#[test]
fn observe_sketch_counts_projected_vertices_as_fixed_anchors_in_dof() {
    let mut session = Session::new();
    call(
        &mut session,
        "doc.create_body",
        json!({"width": 20.0, "height": 10.0, "below": 1.0, "above": 1.0}),
    )
    .expect("create base body");

    // Project a 20 mm edge of `f1` onto the XY sketch plane and build a 3-vertex triangle
    // whose vertices 0 and 1 are associatively projected:
    // 6 total coordinates - 4 fixed projected coordinates = 2 remaining DOF.
    let (link, [a, b]) = (0..12)
        .find_map(|edge| {
            let result = call(
                &mut session,
                "sketch.project_edge",
                json!({"entity": "f1", "edge": edge}),
            )
            .ok()?;
            let points: [Point2; 2] =
                serde_json::from_value(result["link"]["points"].clone()).ok()?;
            ((points[0].distance(points[1]) - 20.0).abs() < 1e-9)
                .then(|| (result["link"].clone(), points))
        })
        .expect("project 20 mm edge from f1");
    let normal = [(a.y - b.y) / 20.0, (b.x - a.x) / 20.0];
    let tip = [a.x + normal[0] * 5.0, a.y + normal[1] * 5.0];
    call(
        &mut session,
        "doc.create_profile",
        json!({
            "points": [[a.x, a.y], [b.x, b.y], tip],
            "projections": [{
                "entity": "f1",
                "edge": link["edge"],
                "vertices": [0, 1]
            }],
            "below": 1.0,
            "above": 1.0
        }),
    )
    .expect("create projected triangle");

    let obs = call(&mut session, "observe.sketch", json!({"id": "f2"})).expect("observe.sketch");
    assert_eq!(obs["constraint_status"], json!("under_constrained"));
    assert_eq!(obs["dof"], json!(2));
    assert_eq!(obs["sketches"][0]["dof"], json!(2));
    assert_eq!(obs["sketches"][0]["rank"], json!(4));
}

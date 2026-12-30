//! Behavior-driven tests for generalized cylindrical through-hole cutting across
//! arbitrary closed B-Rep solids (`cut_through_hole`, `cut_through_hole_journalled`,
//! `cut_through_hole_along`, and `cut_through_hole_along_journalled`).

#![allow(clippy::expect_used, reason = "integration tests fail fast")]

use std::f64::consts::PI;

use cadio_kernel::boolean::{
    Hole, OrientedHole, cut_through_hole, cut_through_hole_along,
    cut_through_hole_along_journalled, cut_through_hole_journalled,
};
use cadio_kernel::capability::{BooleanOperation, Capability};
use cadio_kernel::error::KernelError;
use cadio_kernel::fillet_four_body;
use cadio_kernel::fuse::general_fuse;
use cadio_kernel::mass;
use cadio_kernel::revolve::{plane_for, revolve, ring_profile};
use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
use cadio_kernel::validate::validate;
use cadio_kernel::{Limit, extrude, extrude_on};
use cadio_model::{
    Axis, Body, BodyKind, Plane, Point2, Point3, Profile, Tolerance, TopologyChange, Vector3,
};

fn assert_valid_watertight_volume(label: &str, body: &Body, expected_volume: f64, rel_tol: f64) {
    validate(body).unwrap_or_else(|err| panic!("{label}: validate failed: {err:?}"));
    let mesh = tessellate(body, body.tolerance)
        .unwrap_or_else(|err| panic!("{label}: tessellate failed: {err:?}"));
    assert!(is_closed(&mesh), "{label}: tessellated mesh must be closed");
    let exact_vol = mass::volume(body);
    let denom = expected_volume.abs().max(1.0);
    assert!(
        (exact_vol - expected_volume).abs() / denom <= rel_tol,
        "{label}: exact volume {exact_vol:.6} vs expected {expected_volume:.6}"
    );
    let m_vol = mesh_volume(&mesh);
    assert!(
        (m_vol - expected_volume).abs() / denom <= 2e-2,
        "{label}: mesh volume {m_vol:.6} vs expected {expected_volume:.6}"
    );
}

fn assert_journal_tracks_bore(label: &str, before: &Body, result: &cadio_kernel::fuse::FuseResult) {
    let changes = result.journal.changes();
    assert!(
        !changes.is_empty(),
        "{label}: topology journal must record face evolution"
    );
    let has_created = changes
        .iter()
        .any(|change| matches!(change, TopologyChange::Created { .. }));
    assert!(
        has_created,
        "{label}: topology journal must record created bore wall entities"
    );
    let before_face_ids: std::collections::BTreeSet<_> = before
        .shells
        .iter()
        .flat_map(|s| s.faces.iter().map(|f| f.id))
        .collect();
    let after_face_ids: std::collections::BTreeSet<_> = result
        .body
        .shells
        .iter()
        .flat_map(|s| s.faces.iter().map(|f| f.id))
        .collect();
    assert!(
        after_face_ids
            .iter()
            .any(|id| !before_face_ids.contains(id)),
        "{label}: bore must introduce at least one new face identity"
    );
}

/// Extruded 2D concave L-profile:
/// `[0, 30] x [0, 12]` union `[0, 12] x [12, 30]`, extruded along Z from `-5` to `+5` (height 10).
fn concave_l_profile_solid() -> Body {
    let profile = Profile::polyline(&[
        Point2::new(0.0, 0.0),
        Point2::new(30.0, 0.0),
        Point2::new(30.0, 12.0),
        Point2::new(12.0, 12.0),
        Point2::new(12.0, 30.0),
        Point2::new(0.0, 30.0),
    ])
    .expect("L-profile");
    extrude(
        &profile,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("extruded L-profile")
}

/// 3D stepped L-bracket:
/// Base flange `[0, 30] x [-10, 10] x [0, 6]` unioned with riser `[0, 12] x [-10, 10] x [0, 16]`.
/// Volume = 30*20*6 + 12*20*10 = 3600 + 2400 = 6000.
fn stepped_l_bracket() -> Body {
    let tol = Tolerance::default();
    let base = extrude_on(
        &Profile::rectangle(30.0, 20.0),
        Plane::new(
            Point3::new(15.0, 0.0, 3.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(3.0),
        Limit::offset(3.0),
        tol,
    )
    .expect("base flange");
    let riser = extrude_on(
        &Profile::rectangle(12.0, 20.0),
        Plane::new(
            Point3::new(6.0, 0.0, 8.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(8.0),
        Limit::offset(8.0),
        tol,
    )
    .expect("riser");
    general_fuse(&base, &riser, BooleanOperation::Union, tol)
        .expect("stepped L-bracket union")
        .body
}

/// Vertically corner-filleted 24 x 18 x 12 block (10 faces: 4 planar walls, 4 fillet cylinders, 2 caps).
fn filleted_block() -> Body {
    let tol = Tolerance::default();
    let box_ = extrude(
        &Profile::rectangle(24.0, 18.0),
        Limit::offset(6.0),
        Limit::offset(6.0),
        tol,
    )
    .expect("base box");
    let edges = cadio_kernel::fillet::convex_vertical_edges(&box_);
    let rounded = cadio_kernel::fillet::fillet_vertical_edges(&box_, &edges, 3.0)
        .expect("filleted vertical corners");
    validate(&rounded).expect("filleted block valid");
    rounded
}

/// Top-beveled housing: `[0, 24] x [0, 24] x [0, 12]` with equal-radius R=2.5 fillet across all four top edges.
fn top_beveled_housing() -> Body {
    let beveled = fillet_four_body::body(24.0, 24.0, 12.0, 2.5).expect("four-edge beveled housing");
    validate(&beveled).expect("beveled housing valid");
    beveled
}

#[test]
fn stepped_l_bracket_through_bore_exact_volume_watertight_and_journalled() {
    // 1. Extruded concave L-profile (8 faces, non-rectangular outline).
    let l_solid = concave_l_profile_solid();
    assert_eq!(l_solid.face_count(), 8);
    let l_vol_before = mass::volume(&l_solid);
    let r = 2.5;
    let res_a = cut_through_hole_journalled(&l_solid, Hole::at(21.0, 6.0, r))
        .expect("bore through concave L-profile");
    let res_b = cut_through_hole_journalled(&l_solid, Hole::at(21.0, 6.0, r))
        .expect("deterministic repeat");
    assert_eq!(res_a.body, res_b.body, "general bore must be deterministic");
    assert_eq!(
        res_a.journal, res_b.journal,
        "general bore journal must be deterministic"
    );
    assert_valid_watertight_volume(
        "concave L-profile bore",
        &res_a.body,
        l_vol_before - PI * r * r * 10.0,
        1e-6,
    );
    assert_journal_tracks_bore("concave L-profile bore", &l_solid, &res_a);

    // 2. 3D stepped L-bracket (two different Z thicknesses: 16 on riser, 6 on flange).
    let bracket = stepped_l_bracket();
    let bracket_vol = mass::volume(&bracket);
    assert!((bracket_vol - 6000.0).abs() < 1e-6);

    let thick_bore = cut_through_hole_journalled(&bracket, Hole::at(6.0, 0.0, 2.0))
        .expect("bore through 16mm stepped riser");
    assert_valid_watertight_volume(
        "stepped L-bracket thick riser bore",
        &thick_bore.body,
        bracket_vol - PI * 4.0 * 16.0,
        1e-6,
    );
    assert_journal_tracks_bore("stepped L-bracket thick riser bore", &bracket, &thick_bore);

    let thin_bore = cut_through_hole_journalled(&bracket, Hole::at(21.0, 0.0, 2.0))
        .expect("bore through 6mm flange");
    assert_valid_watertight_volume(
        "stepped L-bracket thin flange bore",
        &thin_bore.body,
        bracket_vol - PI * 4.0 * 6.0,
        1e-6,
    );
    assert_journal_tracks_bore("stepped L-bracket thin flange bore", &bracket, &thin_bore);

    // 3. Bore straddling the step line x = 12 (half height 16, half height 6 -> average 11).
    let straddle_bore = cut_through_hole_journalled(&bracket, Hole::at(12.0, 0.0, 2.0))
        .expect("bore straddling the step");
    assert_valid_watertight_volume(
        "stepped L-bracket step-straddling bore",
        &straddle_bore.body,
        bracket_vol - PI * 4.0 * 11.0,
        1e-5,
    );
}

#[test]
fn filleted_block_and_beveled_housing_through_bores_along_x_y_z_and_tilted_axes() {
    let block = filleted_block();
    let block_vol = mass::volume(&block);

    // Z-axis via standard cut_through_hole.
    let bore_z = cut_through_hole_journalled(&block, Hole::at(0.0, 0.0, 2.5))
        .expect("Z-axis bore on filleted block");
    assert_valid_watertight_volume(
        "filleted block Z-bore",
        &bore_z.body,
        block_vol - PI * 2.5 * 2.5 * 12.0,
        1e-6,
    );
    assert_journal_tracks_bore("filleted block Z-bore", &block, &bore_z);

    // X-axis via cut_through_hole_along.
    let bore_x = cut_through_hole_along_journalled(&block, OrientedHole::along_x(0.0, 0.0, 2.0))
        .expect("X-axis bore on filleted block");
    assert_valid_watertight_volume(
        "filleted block X-bore",
        &bore_x.body,
        block_vol - PI * 4.0 * 24.0,
        1e-6,
    );
    assert_journal_tracks_bore("filleted block X-bore", &block, &bore_x);

    // Y-axis via cut_through_hole_along.
    let bore_y = cut_through_hole_along_journalled(&block, OrientedHole::along_y(0.0, 0.0, 2.0))
        .expect("Y-axis bore on filleted block");
    assert_valid_watertight_volume(
        "filleted block Y-bore",
        &bore_y.body,
        block_vol - PI * 4.0 * 18.0,
        1e-6,
    );
    assert_journal_tracks_bore("filleted block Y-bore", &block, &bore_y);

    // Tilted / oblique axis cutting cleanly between the two parallel Z = ±6 cap faces.
    // Volume of an oblique cylinder slice between parallel planes H apart is pi * r^2 * H / cos(theta).
    let tilt_axis = Vector3::new(0.2, 0.1, 1.0);
    let unit_tilt = tilt_axis.normalized().expect("non-zero tilt");
    let tilted = cut_through_hole_along_journalled(
        &block,
        OrientedHole::new(Point3::new(0.0, 0.0, 0.0), tilt_axis, 1.5),
    )
    .expect("tilted bore on filleted block");
    let expected_tilted_vol = block_vol - PI * 1.5 * 1.5 * 12.0 / unit_tilt.z;
    assert_valid_watertight_volume(
        "filleted block tilted bore",
        &tilted.body,
        expected_tilted_vol,
        1e-5,
    );
    assert_journal_tracks_bore("filleted block tilted bore", &block, &tilted);

    // Top-beveled housing `[0, 24] x [0, 24] x [0, 12]` bored along Z, X, and Y.
    let housing = top_beveled_housing();
    let housing_vol = mass::volume(&housing);
    let housing_z =
        cut_through_hole(&housing, Hole::at(12.0, 12.0, 3.0)).expect("Z-bore on beveled housing");
    assert_valid_watertight_volume(
        "beveled housing Z-bore",
        &housing_z,
        housing_vol - PI * 9.0 * 12.0,
        1e-5,
    );

    let housing_x = cut_through_hole_along(&housing, OrientedHole::along_x(12.0, 4.5, 2.0))
        .expect("X-bore on beveled housing");
    assert_valid_watertight_volume(
        "beveled housing X-bore",
        &housing_x,
        housing_vol - PI * 4.0 * 24.0,
        1e-5,
    );

    let housing_y = cut_through_hole_along(&housing, OrientedHole::along_y(12.0, 4.5, 2.0))
        .expect("Y-bore on beveled housing");
    assert_valid_watertight_volume(
        "beveled housing Y-bore",
        &housing_y,
        housing_vol - PI * 4.0 * 24.0,
        1e-5,
    );
}

#[test]
fn sequential_multi_hole_drilling_rotated_solid_and_revolved_flange() {
    let tol = Tolerance::default();

    // 1. Sequential multi-hole pattern on a plate: 1st hole uses plate fast path (7 faces),
    // 2nd and 3rd holes automatically use the generalized solid path.
    let plate = extrude(
        &Profile::rectangle(40.0, 20.0),
        Limit::offset(4.0),
        Limit::offset(4.0),
        tol,
    )
    .expect("plate");
    let v0 = mass::volume(&plate);
    let h1 = cut_through_hole(&plate, Hole::at(-10.0, 0.0, 2.5)).expect("first bore");
    let h2 = cut_through_hole(&h1, Hole::at(0.0, 0.0, 3.0)).expect("second bore");
    let h3 = cut_through_hole(&h2, Hole::at(10.0, 0.0, 2.0)).expect("third bore");
    let expected = v0 - PI * (2.5 * 2.5 + 3.0 * 3.0 + 2.0 * 2.0) * 8.0;
    assert_valid_watertight_volume("three-hole plate", &h3, expected, 1e-6);

    // 2. Rotated 45-degree rectangular stock (non-axis-aligned 6-face solid).
    let rotated = extrude_on(
        &Profile::rectangle(20.0, 10.0),
        Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 1.0, 0.0),
        ),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("rotated box");
    let rotated_bored =
        cut_through_hole(&rotated, Hole::at(0.0, 0.0, 2.0)).expect("bore through rotated box");
    assert_valid_watertight_volume(
        "rotated 45-deg box bore",
        &rotated_bored,
        2000.0 - PI * 4.0 * 10.0,
        1e-6,
    );

    // 3. Revolved cylindrical collar/ring with an off-axis bolt hole through its wall.
    let ring = revolve(
        &ring_profile(4.0, 12.0, 12.0, 8.0),
        plane_for(Axis::Z),
        Axis::Z,
        tol,
    )
    .expect("revolved ring");
    let ring_vol = mass::volume(&ring);
    let bolt =
        cut_through_hole(&ring, Hole::at(8.0, 0.0, 1.5)).expect("bolt hole through revolved ring");
    assert_valid_watertight_volume(
        "revolved ring bolt hole",
        &bolt,
        ring_vol - PI * 1.5 * 1.5 * 8.0,
        1e-5,
    );
}

#[test]
fn general_bore_negative_controls_refuse_cleanly_and_preserve_target() {
    let l_solid = concave_l_profile_solid();
    let snapshot_before = serde_json::to_string(&l_solid).expect("serialize before");

    // 1. Disjoint hole completely outside target AABB.
    let far_miss = cut_through_hole(&l_solid, Hole::at(100.0, 100.0, 2.0))
        .expect_err("disjoint hole outside AABB must refuse");
    assert!(
        matches!(
            far_miss,
            KernelError::Unsupported {
                capability: Capability::Boolean(BooleanOperation::Removal),
                ..
            }
        ),
        "expected Unsupported Removal, got {far_miss:?}"
    );

    // 2. Hole inside target AABB ([0,30]x[0,30]) but inside the empty notch quadrant (x>12, y>12).
    let notch_miss = cut_through_hole(&l_solid, Hole::at(22.0, 22.0, 2.0))
        .expect_err("hole in empty L-bracket quadrant must refuse");
    assert!(
        matches!(
            notch_miss,
            KernelError::Unsupported {
                capability: Capability::Boolean(BooleanOperation::Removal),
                ..
            }
        ),
        "expected Unsupported Removal, got {notch_miss:?}"
    );

    // 3. Oversized hole swallowing the entire solid (AABB-engulfing fast check).
    let engulf = cut_through_hole(&l_solid, Hole::at(15.0, 15.0, 100.0))
        .expect_err("oversized engulfing hole must refuse");
    assert!(
        matches!(
            engulf,
            KernelError::Unsupported {
                capability: Capability::Boolean(BooleanOperation::Removal),
                ..
            }
        ),
        "expected Unsupported Removal, got {engulf:?}"
    );

    // 4. Oversized hole smaller than AABB diagonal yet engulfing a cylindrical solid
    //    (exercises cellular boolean empty-selection refusal).
    let cyl = extrude(
        &Profile::circle(5.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("cylinder");
    let cyl_engulf = cut_through_hole(&cyl, Hole::at(0.0, 0.0, 6.0))
        .expect_err("radius-6 hole engulfs radius-5 cylinder");
    assert!(
        matches!(
            cyl_engulf,
            KernelError::Unsupported {
                capability: Capability::Boolean(BooleanOperation::Removal),
                ..
            }
        ),
        "expected Unsupported Removal, got {cyl_engulf:?}"
    );

    // 5. Degenerate radii, origins, and axes.
    for bad_hole in [
        Hole::at(6.0, 6.0, 0.0),
        Hole::at(6.0, 6.0, -2.0),
        Hole::at(6.0, 6.0, f64::NAN),
        Hole::at(6.0, 6.0, f64::INFINITY),
        Hole::at(6.0, 6.0, 1e-12),
        Hole::at(f64::NAN, 6.0, 2.0),
        Hole::at(6.0, f64::INFINITY, 2.0),
    ] {
        let err = cut_through_hole(&l_solid, bad_hole).expect_err("degenerate 2D hole");
        assert!(
            matches!(err, KernelError::Degenerate { .. }),
            "expected Degenerate for {bad_hole:?}, got {err:?}"
        );
    }

    for bad_oriented in [
        OrientedHole::new(Point3::new(6.0, 6.0, 0.0), Vector3::new(0.0, 0.0, 0.0), 2.0),
        OrientedHole::new(
            Point3::new(6.0, 6.0, 0.0),
            Vector3::new(f64::NAN, 0.0, 1.0),
            2.0,
        ),
        OrientedHole::new(
            Point3::new(6.0, 6.0, f64::INFINITY),
            Vector3::new(0.0, 0.0, 1.0),
            2.0,
        ),
        OrientedHole::new(Point3::new(6.0, 6.0, 0.0), Vector3::new(1.0, 0.0, 0.0), 0.0),
        OrientedHole::new(
            Point3::new(6.0, 6.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
            -1.0,
        ),
    ] {
        let err =
            cut_through_hole_along(&l_solid, bad_oriented).expect_err("degenerate oriented hole");
        assert!(
            matches!(err, KernelError::Degenerate { .. }),
            "expected Degenerate for {bad_oriented:?}, got {err:?}"
        );
    }

    // 6. Non-solid targets and open/unclosed shell target refuse cleanly.
    for kind in [BodyKind::Sheet, BodyKind::Wire, BodyKind::NonManifold] {
        let mut non_solid = l_solid.clone();
        non_solid.kind = kind;
        let err = cut_through_hole(&non_solid, Hole::at(6.0, 6.0, 2.0))
            .expect_err("non-solid target must refuse");
        assert!(matches!(err, KernelError::Unsupported { .. }));
        let err_along = cut_through_hole_along(&non_solid, OrientedHole::along_z(6.0, 6.0, 2.0))
            .expect_err("non-solid target must refuse along");
        assert!(matches!(err_along, KernelError::Unsupported { .. }));
    }

    let mut open_solid = l_solid.clone();
    open_solid.shells[0].faces.pop();
    let open_err = cut_through_hole(&open_solid, Hole::at(6.0, 6.0, 2.0))
        .expect_err("open shell solid must refuse");
    assert!(matches!(open_err, KernelError::Unsupported { .. }));

    // Input body remained byte-for-byte untouched across every refusal.
    assert_eq!(
        serde_json::to_string(&l_solid).expect("serialize after"),
        snapshot_before
    );
}

#[test]
fn plate_fast_path_preserves_exact_notch_refusal_and_plate_topology() {
    let plate = extrude(
        &Profile::rectangle(20.0, 30.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("plate");

    let notch = cut_through_hole(&plate, Hole::at(9.0, 0.0, 4.0))
        .expect_err("plate notch refusal must remain intact");
    match notch {
        KernelError::Unsupported { capability, reason } => {
            assert_eq!(capability, Capability::Boolean(BooleanOperation::Removal));
            assert!(reason.contains("notch"), "unexpected reason: {reason}");
        }
        other => panic!("expected Unsupported notch refusal, got {other:?}"),
    }

    let res = cut_through_hole_journalled(&plate, Hole::at(0.0, 0.0, 4.0))
        .expect("plate fast path succeeds");
    assert_eq!(res.body.face_count(), 7);
    assert_eq!(res.body.edges.len(), 14);
    assert_eq!(res.body.vertices.len(), 10);
    assert_valid_watertight_volume(
        "plate fast path",
        &res.body,
        20.0 * 30.0 * 10.0 - PI * 16.0 * 10.0,
        1e-9,
    );
    assert_journal_tracks_bore("plate fast path", &plate, &res);
}

#[test]
fn micro_scale_and_large_magnitude_axis_inputs_remain_exact() {
    // 1. Scale-invariance on a 0.2mm micro-scale L-profile solid.
    let micro_tol = Tolerance::for_scale(0.2);
    let micro_profile = Profile::polyline(&[
        Point2::new(0.0, 0.0),
        Point2::new(0.20, 0.0),
        Point2::new(0.20, 0.08),
        Point2::new(0.08, 0.08),
        Point2::new(0.08, 0.20),
        Point2::new(0.0, 0.20),
    ])
    .expect("micro L-profile");
    let micro_solid = extrude(
        &micro_profile,
        Limit::offset(0.05),
        Limit::offset(0.05),
        micro_tol,
    )
    .expect("micro solid");
    let micro_vol = mass::volume(&micro_solid);
    let micro_r = 0.015;
    let micro_bored = cut_through_hole(&micro_solid, Hole::at(0.14, 0.04, micro_r))
        .expect("micro through-bore succeeds");
    assert_valid_watertight_volume(
        "micro-scale L-profile bore",
        &micro_bored,
        micro_vol - PI * micro_r * micro_r * 0.10,
        1e-5,
    );

    // 2. Sub-unit (0.001 extent) solid with explicit 1e-10 linear tolerance preserves its stated
    //    tolerance instead of clamping to Body::extent()'s 1.0 floor (Codex P2 regression).
    let sub_unit_tol = Tolerance::for_scale(1e-3);
    assert!(sub_unit_tol.linear() <= 1e-9);
    let sub_profile = Profile::polyline(&[
        Point2::new(0.0, 0.0),
        Point2::new(1.0e-3, 0.0),
        Point2::new(1.0e-3, 4.0e-4),
        Point2::new(4.0e-4, 4.0e-4),
        Point2::new(4.0e-4, 1.0e-3),
        Point2::new(0.0, 1.0e-3),
    ])
    .expect("sub-unit L-profile");
    let mut sub_solid = extrude(
        &sub_profile,
        Limit::offset(2.5e-4),
        Limit::offset(2.5e-4),
        sub_unit_tol,
    )
    .expect("sub-unit solid");
    // Stamp explicit sub-unit tolerance across the body (extrude_on clamps its default scale to 1.0).
    sub_solid.tolerance = sub_unit_tol;
    for v in &mut sub_solid.vertices {
        v.tolerance = sub_unit_tol;
    }
    for e in &mut sub_solid.edges {
        e.tolerance = sub_unit_tol;
    }
    for f in sub_solid.shells.iter_mut().flat_map(|s| &mut s.faces) {
        f.tolerance = sub_unit_tol;
    }
    let sub_vol = mass::volume(&sub_solid);
    let sub_r = 1.0e-4;
    let sub_bored = cut_through_hole(&sub_solid, Hole::at(7.0e-4, 2.0e-4, sub_r))
        .expect("sub-unit solid bore must succeed");
    assert!(
        sub_bored.tolerance.linear() < 1e-8,
        "sub-unit tolerance must not be floored at 1e-7: {:?}",
        sub_bored.tolerance
    );
    assert_valid_watertight_volume(
        "sub-unit L-profile bore (r=1e-4)",
        &sub_bored,
        sub_vol - PI * sub_r * sub_r * 5.0e-4,
        1e-4,
    );

    // Verify sub-unit bores down to r = 1e-6 (well below Body::extent()'s old 1.0 clamp) remove
    // exact volume, stay single-shell watertight, and preserve the sub-unit tolerance.
    for fine_r in [1.0e-5, 2.0e-6, 1.0e-6] {
        let fine_bored = cut_through_hole(&sub_solid, Hole::at(7.0e-4, 2.0e-4, fine_r))
            .unwrap_or_else(|err| panic!("sub-unit r={fine_r:.1e} bore must succeed: {err:?}"));
        assert_eq!(fine_bored.shells.len(), 1);
        assert_eq!(fine_bored.face_count(), 9);
        assert!(
            fine_bored.tolerance.linear() < 1e-8,
            "sub-unit tolerance must stay fine for r={fine_r:.1e}: {:?}",
            fine_bored.tolerance
        );
        validate(&fine_bored).expect("fine sub-unit bore validates");
        let actual_diff = sub_vol - mass::volume(&fine_bored);
        let expected_diff = PI * fine_r * fine_r * 5.0e-4;
        assert!(
            (actual_diff - expected_diff).abs() / expected_diff < 1e-4,
            "sub-unit r={fine_r:.1e}: removed {actual_diff:.6e} vs expected {expected_diff:.6e}"
        );
    }

    // A bore below the cellular boolean's internal 1e-6 weld threshold (r = 1e-7) must NOT be
    // rejected as Degenerate by a clamped 1.0 extent floor, and must never silently return an
    // unchanged-volume body.
    let ultra_fine = cut_through_hole(&sub_solid, Hole::at(7.0e-4, 2.0e-4, 1.0e-7));
    match ultra_fine {
        Ok(b) => {
            validate(&b).expect("ultra-fine bore validates");
            assert!(
                mass::volume(&b) < sub_vol,
                "ultra-fine bore returning Ok must remove positive material"
            );
        }
        Err(err) => {
            assert!(
                matches!(err, KernelError::Unsupported { .. }),
                "sub-unit r=1e-7 must not be misclassified as Degenerate, got {err:?}"
            );
        }
    }

    // 3. Unnormalized huge-magnitude axis vector must normalize without overflow.
    let block = filleted_block();
    let block_vol = mass::volume(&block);
    let huge_axis = OrientedHole::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1e200),
        2.0,
    );
    let bored = cut_through_hole_along(&block, huge_axis)
        .expect("huge-magnitude finite axis normalizes cleanly");
    assert_valid_watertight_volume(
        "huge-magnitude axis bore",
        &bored,
        block_vol - PI * 4.0 * 12.0,
        1e-6,
    );
}

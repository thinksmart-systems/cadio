//! Integration tests for Wave 4B Mold & Castings (`cadio-kernel::mold`):
//! - Exact pull-direction `SurfaceEval` draft-angle & geometric ray-undercut analysis
//! - Closed parting-line extraction & ruled/planar parting surface construction
//! - Isotropic & anisotropic shrinkage scaling (`|V'/V - sx*sy*sz| <= 1e-6`)
//! - Watertight core/cavity mold-block splitting via `general_fuse` with closed-form volume
//!   conservation (`|V_core + V_cavity + V_part - V_block| <= 1e-5 * V_block`)
//! - Undercut & invalid-parameter negative-control refusals and K0 bit-identical determinism.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures fail fast"
)]

use cadio_kernel::capability::{BooleanOperation, Limit};
use cadio_kernel::draft::draft_faces;
use cadio_kernel::extrude::{extrude, extrude_on};
use cadio_kernel::fuse::general_fuse;
use cadio_kernel::mass;
use cadio_kernel::mold::{
    analyze_draft_undercuts, apply_shrinkage, extract_parting_loops, split_mold_block,
};
use cadio_kernel::surface_eval::SurfaceEval;
use cadio_kernel::validate::validate;
use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, DraftClassification, Edge, EntityId, Face, Loop,
    MoldBlockSpec, MoldSide, MoldSplitSpec, Plane, Point2, Point3, Profile, Sense, Shell,
    ShrinkageSpec, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

fn build_sphere_solid(centre: Point3, radius: f64, tol: Tolerance) -> Body {
    let mut body = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(1),
        tolerance: tol,
        sweep: None,
        shells: vec![Shell::default()],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![SurfaceDef::Sphere { centre, radius }],
        curves: Vec::new(),
    };
    let vid = EntityId::new(2);
    body.curves.push(CurveDef::Circle {
        centre,
        normal: Vector3::new(0.0, 0.0, 1.0),
        radius,
        start: 0.0,
        span: std::f64::consts::TAU,
    });
    body.vertices.push(Vertex {
        id: vid,
        point: body.curves[0].point_at(0.0),
        tolerance: tol,
    });
    let eid = EntityId::new(3);
    body.edges.push(Edge {
        id: eid,
        curve: CurveRef(0),
        vertices: [vid, vid],
        tolerance: tol,
    });
    for (idx, sense) in [Sense::Forward, Sense::Reversed].into_iter().enumerate() {
        body.shells[0].faces.push(Face {
            id: EntityId::new(10 + idx as u64),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![Coedge {
                    pcurve: None,
                    edge: eid,
                    sense,
                }],
            }],
            domain: None,
            tolerance: tol,
        });
    }
    body
}

fn build_drafted_block(
    width: f64,
    depth: f64,
    height: f64,
    draft_deg: f64,
    tol: Tolerance,
) -> Body {
    let profile = Profile::rectangle(width, depth);
    // Extrude from z = 0 to z = height by centering the sketch plane at z = height / 2.
    let raw = extrude_on(
        &profile,
        Plane::xy().translated(Vector3::new(0.0, 0.0, 0.5 * height)),
        Limit::offset(0.5 * height),
        Limit::offset(0.5 * height),
        tol,
    )
    .expect("extrude base block");
    // Select all 4 vertical side faces (outward normal perpendicular to +Z).
    let pull = Vector3::new(0.0, 0.0, 1.0);
    let side_faces: Vec<EntityId> = raw
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter(|face| {
            let surf = raw.surface(face.surface).unwrap();
            let s_sign = match face.sense {
                Sense::Forward => 1.0,
                Sense::Reversed => -1.0,
            };
            let n = surf.eval(0.0, 0.0).normal * s_sign;
            n.dot(pull).abs() < 1e-3
        })
        .map(|f| f.id)
        .collect();
    assert_eq!(side_faces.len(), 4, "box should have 4 vertical walls");
    draft_faces(
        &raw,
        &side_faces,
        Plane::xy(),
        pull,
        draft_deg.to_radians(),
        tol,
    )
    .expect("draft side walls")
    .body
}

#[test]
fn drafted_housing_isotropic_and_anisotropic_shrinkage_split_conserves_exact_volume() {
    let tol = Tolerance::default();
    let pull = Vector3::new(0.0, 0.0, 1.0);
    let housing = build_drafted_block(40.0, 30.0, 20.0, 3.0, tol);
    validate(&housing).expect("valid drafted housing");

    // 1. Draft analysis reports zero undercuts and exact +3 deg side walls, +90 top, -90 bottom.
    let report = analyze_draft_undercuts(&housing, pull, 2.0, tol).expect("draft analysis");
    assert_eq!(report.undercut_count, 0, "drafted housing has no undercuts");
    assert_eq!(report.zero_draft_count, 0);
    assert_eq!(report.insufficient_draft_count, 0);
    assert_eq!(report.positive_draft_count, 6);
    assert!(report.undercut_face_ids.is_empty());

    let mut top_seen = false;
    let mut bottom_seen = false;
    let mut drafted_wall_count = 0usize;
    for entry in report.faces.values() {
        if (entry.min_draft_deg - 90.0).abs() < 1e-4 {
            top_seen = true;
            assert_eq!(entry.side, MoldSide::Cavity);
        } else if (entry.min_draft_deg + 90.0).abs() < 1e-4 {
            bottom_seen = true;
            assert_eq!(entry.side, MoldSide::Core);
        } else {
            assert!(
                (entry.min_draft_deg - 3.0).abs() < 1e-3
                    && (entry.max_draft_deg - 3.0).abs() < 1e-3,
                "expected 3.0 deg drafted wall, got {:?}",
                entry
            );
            assert_eq!(entry.side, MoldSide::Cavity);
            drafted_wall_count += 1;
        }
        assert_eq!(entry.classification, DraftClassification::PositiveDraft);
        assert!(!entry.ray_undercut);
    }
    assert!(top_seen && bottom_seen && drafted_wall_count == 4);

    // 2. Isotropic shrinkage 1.5%: V'/V == 1.015^3 within 1e-6.
    let iso_spec = ShrinkageSpec::isotropic(1.5);
    let iso = apply_shrinkage(&housing, iso_spec, None, tol).expect("isotropic shrinkage");
    validate(&iso.body).expect("valid isotropic scaled housing");
    let expected_iso = 1.015_f64.powi(3);
    assert!(
        (iso.volume_ratio - expected_iso).abs() <= 1e-6,
        "iso ratio {} vs expected {expected_iso}",
        iso.volume_ratio
    );

    // 3. Anisotropic shrinkage (1.2%, 1.8%, 1.0%): V'/V == sx*sy*sz within 1e-6.
    let aniso_spec = ShrinkageSpec::anisotropic(1.2, 1.8, 1.0);
    let aniso = apply_shrinkage(&housing, aniso_spec, None, tol).expect("anisotropic shrinkage");
    validate(&aniso.body).expect("valid anisotropic scaled housing");
    let expected_aniso = 1.012 * 1.018 * 1.010;
    assert!(
        (aniso.volume_ratio - expected_aniso).abs() <= 1e-6,
        "aniso ratio {} vs expected {expected_aniso}",
        aniso.volume_ratio
    );

    // 4. Core/cavity mold-block split with anisotropic shrinkage + closed-form volume conservation.
    let split_spec = MoldSplitSpec {
        pull_direction: [0.0, 0.0, 1.0],
        min_draft_angle_deg: 2.0,
        shrinkage: Some(aniso_spec),
        shrinkage_origin: None,
        block: MoldBlockSpec::padding(15.0, 15.0, 15.0),
        parting_plane_z: None,
    };
    let split = split_mold_block(&housing, &split_spec, tol).expect("mold split");
    validate(&split.core_body).expect("valid watertight core solid");
    validate(&split.cavity_body).expect("valid watertight cavity solid");
    assert_eq!(split.parting_loops.len(), 1);
    assert!(split.parting_loops[0].is_planar);
    assert_eq!(split.parting_loops[0].segments.len(), 4);
    assert!(split.core_volume > 0.0);
    assert!(split.cavity_volume > 0.0);
    assert!(
        split.volume_conservation_error <= 1e-5 * split.mold_block_volume,
        "volume conservation residual {} exceeded 1e-5 * {}",
        split.volume_conservation_error,
        split.mold_block_volume
    );

    // 5. K0 determinism: second run produces bit-identical report and volumes.
    let split2 = split_mold_block(&housing, &split_spec, tol).expect("second mold split");
    assert_eq!(split.draft_report, split2.draft_report);
    assert_eq!(split.core_volume.to_bits(), split2.core_volume.to_bits());
    assert_eq!(
        split.cavity_volume.to_bits(),
        split2.cavity_volume.to_bits()
    );
    assert_eq!(split.core_body.face_count(), split2.core_body.face_count());
    assert_eq!(
        split.cavity_body.face_count(),
        split2.cavity_body.face_count()
    );
}

#[test]
fn hollow_drafted_cup_splits_into_raised_core_plug_and_cavity_conserving_volume() {
    let tol = Tolerance::default();
    let outer = build_drafted_block(40.0, 30.0, 20.0, 3.0, tol);
    // Inner cavity tool (also drafted 3 deg, open at z = 0, height = 16 mm) subtracted from outer.
    let inner_tool = build_drafted_block(32.0, 22.0, 16.0, 3.0, tol);
    // Extend inner_tool slightly below z = 0 so it breaks cleanly through the bottom face.
    let bottom_ext = extrude_on(
        &Profile::rectangle(32.0, 22.0),
        Plane::xy(),
        Limit::offset(2.0),
        Limit::offset(0.5),
        tol,
    )
    .expect("bottom ext");
    let combined_tool = general_fuse(&inner_tool, &bottom_ext, BooleanOperation::Union, tol)
        .expect("union inner tool")
        .body;
    let cup = general_fuse(&outer, &combined_tool, BooleanOperation::Removal, tol)
        .expect("hollow drafted cup")
        .body;
    validate(&cup).expect("valid hollow drafted cup");

    let split_spec = MoldSplitSpec {
        pull_direction: [0.0, 0.0, 1.0],
        min_draft_angle_deg: 2.0,
        shrinkage: Some(ShrinkageSpec::isotropic(1.5)),
        shrinkage_origin: Some([0.0, 0.0, 0.0]),
        block: MoldBlockSpec::padding(12.0, 12.0, 12.0),
        parting_plane_z: None,
    };
    let res = split_mold_block(&cup, &split_spec, tol).expect("hollow cup mold split");
    validate(&res.core_body).expect("core with raised plug valid");
    validate(&res.cavity_body).expect("cavity valid");

    // Core must be strictly larger than a flat lower plate because it carries the raised core plug!
    let block_xy_area = {
        let mut x0 = f64::INFINITY;
        let mut x1 = f64::NEG_INFINITY;
        let mut y0 = f64::INFINITY;
        let mut y1 = f64::NEG_INFINITY;
        for v in &res.mold_block.vertices {
            x0 = x0.min(v.point.x);
            x1 = x1.max(v.point.x);
            y0 = y0.min(v.point.y);
            y1 = y1.max(v.point.y);
        }
        (x1 - x0) * (y1 - y0)
    };
    let flat_lower_vol = block_xy_area * 12.0;
    assert!(
        res.core_volume > flat_lower_vol + 5000.0,
        "core volume ({}) should include raised inner plug above flat lower plate ({})",
        res.core_volume,
        flat_lower_vol
    );
    assert!(
        res.volume_conservation_error <= 1e-5 * res.mold_block_volume,
        "hollow cup volume residual {} > 1e-5 * {}",
        res.volume_conservation_error,
        res.mold_block_volume
    );
}

#[test]
fn curved_cylinder_and_sphere_shrinkage_and_equatorial_parting_split() {
    let tol = Tolerance::default();

    // 1. Anisotropic shrinkage on a curved cylinder promotes to exact elliptical NURBS with exact V'/V.
    let cyl = extrude(
        &Profile::circle(10.0),
        Limit::offset(10.0),
        Limit::offset(10.0),
        tol,
    )
    .expect("cylinder");
    let aniso = apply_shrinkage(&cyl, ShrinkageSpec::anisotropic(2.0, 5.0, 3.0), None, tol)
        .expect("aniso cylinder");
    validate(&aniso.body).expect("valid anisotropically scaled cylinder");
    let expected_ratio = 1.02 * 1.05 * 1.03;
    assert!(
        (aniso.volume_ratio - expected_ratio).abs() <= 1e-6,
        "aniso cylinder ratio {} vs {expected_ratio}",
        aniso.volume_ratio
    );

    // 2. Sphere equatorial parting silhouette and hemisphere core/cavity mold split.
    let ball = build_sphere_solid(Point3::new(0.0, 0.0, 0.0), 10.0, tol);
    let draft = analyze_draft_undercuts(&ball, Vector3::new(0.0, 0.0, 1.0), 1.0, tol)
        .expect("sphere draft analysis");
    assert_eq!(draft.undercut_count, 0);
    let loops = extract_parting_loops(&ball, Vector3::new(0.0, 0.0, 1.0), &draft, None, tol)
        .expect("sphere equatorial parting loop");
    assert_eq!(loops.len(), 1);
    assert!(loops[0].is_planar);

    let split = split_mold_block(
        &ball,
        &MoldSplitSpec {
            pull_direction: [0.0, 0.0, 1.0],
            min_draft_angle_deg: 1.0,
            shrinkage: Some(ShrinkageSpec::isotropic(2.0)),
            shrinkage_origin: Some([0.0, 0.0, 0.0]),
            block: MoldBlockSpec::padding(10.0, 10.0, 10.0),
            parting_plane_z: None,
        },
        tol,
    )
    .expect("sphere mold split");
    validate(&split.core_body).expect("sphere core valid");
    validate(&split.cavity_body).expect("sphere cavity valid");
    // Symmetric sphere split => core and cavity volumes match.
    assert!(
        (split.core_volume - split.cavity_volume).abs() <= 1e-4 * split.mold_block_volume,
        "core {} vs cavity {}",
        split.core_volume,
        split.cavity_volume
    );
    assert!(
        split.volume_conservation_error <= 1e-5 * split.mold_block_volume,
        "sphere volume conservation residual {}",
        split.volume_conservation_error
    );
    let expected_ball_vol = (4.0 / 3.0) * std::f64::consts::PI * (10.2_f64).powi(3);
    assert!((mass::try_volume(&split.part_scaled).unwrap() - expected_ball_vol).abs() <= 1e-4);
}

#[test]
fn undercut_side_pocket_is_diagnosed_and_invalid_parameters_refuse_explicitly() {
    let tol = Tolerance::default();
    let pull = Vector3::new(0.0, 0.0, 1.0);

    // Build a block with a recessed side pocket creating an overhanging lip along +Z.
    let block = extrude_on(
        &Profile::rectangle(40.0, 30.0),
        Plane::xy().translated(Vector3::new(0.0, 0.0, 15.0)),
        Limit::offset(15.0),
        Limit::offset(15.0),
        tol,
    )
    .expect("main block");
    // Side pocket entering from +X wall at z in [10, 20], y in [-6, 6], x in [10, 25].
    let pocket_profile = Profile::polyline(&[
        Point2::new(10.0, -6.0),
        Point2::new(25.0, -6.0),
        Point2::new(25.0, 6.0),
        Point2::new(10.0, 6.0),
    ])
    .expect("pocket profile");
    let pocket_tool = extrude_on(
        &pocket_profile,
        Plane::xy().translated(Vector3::new(0.0, 0.0, 15.0)),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("pocket tool");
    let undercut_part = general_fuse(&block, &pocket_tool, BooleanOperation::Removal, tol)
        .expect("block with side undercut pocket")
        .body;
    validate(&undercut_part).expect("valid undercut part");

    let report = analyze_draft_undercuts(&undercut_part, pull, 2.0, tol).expect("analyze undercut");
    assert!(
        report.undercut_count >= 2,
        "side pocket must flag overhanging ceiling & floor as undercuts, got {:?}",
        report
    );
    assert_eq!(report.undercut_face_ids.len(), report.undercut_count);
    for &fid in &report.undercut_face_ids {
        let entry = &report.faces[&fid];
        assert_eq!(entry.classification, DraftClassification::Undercut);
        assert!(entry.ray_undercut);
    }

    // Straight-pull mold split refuses undercut part cleanly.
    let split_err = split_mold_block(
        &undercut_part,
        &MoldSplitSpec {
            pull_direction: [0.0, 0.0, 1.0],
            min_draft_angle_deg: 2.0,
            shrinkage: None,
            shrinkage_origin: None,
            block: MoldBlockSpec::padding(10.0, 10.0, 10.0),
            parting_plane_z: None,
        },
        tol,
    )
    .expect_err("undercut part must refuse straight-pull mold split");
    assert!(
        split_err.to_string().contains("undercut"),
        "expected undercut refusal, got: {split_err}"
    );

    // Negative controls: zero pull direction, non-enclosing bounds, non-positive shrinkage.
    assert!(analyze_draft_undercuts(&block, Vector3::ZERO, 2.0, tol).is_err());
    assert!(analyze_draft_undercuts(&block, pull, 0.0, tol).is_err());
    assert!(apply_shrinkage(&block, ShrinkageSpec::isotropic(-100.0), None, tol).is_err());

    let drafted = build_drafted_block(40.0, 30.0, 20.0, 3.0, tol);
    let protrude_err = split_mold_block(
        &drafted,
        &MoldSplitSpec {
            pull_direction: [0.0, 0.0, 1.0],
            min_draft_angle_deg: 2.0,
            shrinkage: None,
            shrinkage_origin: None,
            // Bounds smaller than the 40x30x20 part -> protrudes!
            block: MoldBlockSpec::bounds([-15.0, -15.0, -5.0], [15.0, 15.0, 25.0]),
            parting_plane_z: None,
        },
        tol,
    )
    .expect_err("undersized mold block must refuse");
    assert!(
        protrude_err.to_string().contains("protrudes")
            || protrude_err.to_string().contains("clearance"),
        "expected protrusion refusal, got: {protrude_err}"
    );

    // Explicit `parting_plane_z` strictly outside the [0, 20] part pull extent must refuse upfront
    // rather than producing an enclosed negative-volume void shell inside a single mold half.
    for bad_z in [-5.0, 25.0] {
        let z_err = split_mold_block(
            &drafted,
            &MoldSplitSpec {
                pull_direction: [0.0, 0.0, 1.0],
                min_draft_angle_deg: 2.0,
                shrinkage: None,
                shrinkage_origin: None,
                block: MoldBlockSpec::padding(12.0, 12.0, 12.0),
                parting_plane_z: Some(bad_z),
            },
            tol,
        )
        .expect_err("parting_plane_z outside part pull extent must refuse");
        assert!(
            z_err.to_string().contains("parting_plane_z"),
            "expected parting_plane_z refusal for z={bad_z}, got: {z_err}"
        );
    }
}

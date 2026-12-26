//! Unit tests for Wave 4A Class-A surfacing and Catmull-Clark Sub-D neutral model contracts.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures fail fast"
)]

use std::collections::BTreeMap;

use cadio_model::commands::{
    AnalyticMatchSurfaceSpec, FAIR_CURVE, FAIR_SURFACE, FairCurveParams, FairSurfaceParams,
    MATCH_SURFACE, MatchReferenceSpec, MatchSurfaceParams, NURBS_TO_SUBD, NurbsCurveSpec,
    NurbsSurfaceSpec, NurbsToSubdParams, OBSERVE_SURFACE_CONTINUITY,
    ObserveSurfaceContinuityParams, SUBD_TO_NURBS, SubdCageSpec, SubdCreaseSpec, SubdToNurbsParams,
    validate_record,
};
use cadio_model::{
    FairingBoundaryConstraint, Point3, SubdCage, SubdError, SurfaceBoundarySide,
    SurfaceContinuityOrder,
};

fn unit_cube_cage() -> SubdCage {
    let vertices = vec![
        Point3::new(-1.0, -1.0, -1.0), // 0
        Point3::new(1.0, -1.0, -1.0),  // 1
        Point3::new(1.0, 1.0, -1.0),   // 2
        Point3::new(-1.0, 1.0, -1.0),  // 3
        Point3::new(-1.0, -1.0, 1.0),  // 4
        Point3::new(1.0, -1.0, 1.0),   // 5
        Point3::new(1.0, 1.0, 1.0),    // 6
        Point3::new(-1.0, 1.0, 1.0),   // 7
    ];
    let quads = vec![
        [0, 3, 2, 1], // -Z
        [4, 5, 6, 7], // +Z
        [0, 1, 5, 4], // -Y
        [2, 3, 7, 6], // +Y
        [0, 4, 7, 3], // -X
        [1, 2, 6, 5], // +X
    ];
    SubdCage::new(vertices, quads).expect("valid cube cage")
}

fn cubic_curve_spec(n: usize) -> NurbsCurveSpec {
    let degree = 3;
    let control: Vec<[f64; 3]> = (0..n).map(|i| [i as f64 * 10.0, 0.0, 0.0]).collect();
    let weights = vec![1.0; n];
    let mut knots = vec![0.0; degree + 1];
    let internal = n - degree - 1;
    for k in 1..=internal {
        knots.push(k as f64 / (internal + 1) as f64);
    }
    knots.extend(std::iter::repeat_n(1.0, degree + 1));
    NurbsCurveSpec {
        degree,
        control,
        weights,
        knots,
    }
}

fn bicubic_surface_spec(nu: usize, nv: usize) -> NurbsSurfaceSpec {
    let du = 3;
    let dv = 3;
    let control: Vec<Vec<[f64; 3]>> = (0..nu)
        .map(|i| {
            (0..nv)
                .map(|j| [i as f64 * 10.0, j as f64 * 10.0, 0.0])
                .collect()
        })
        .collect();
    let weights = vec![vec![1.0; nv]; nu];
    let make_knots = |n: usize, deg: usize| {
        let mut knots = vec![0.0; deg + 1];
        let internal = n - deg - 1;
        for k in 1..=internal {
            knots.push(k as f64 / (internal + 1) as f64);
        }
        knots.extend(std::iter::repeat_n(1.0, deg + 1));
        knots
    };
    NurbsSurfaceSpec {
        degree_u: du,
        degree_v: dv,
        control,
        weights,
        knots_u: make_knots(nu, du),
        knots_v: make_knots(nv, dv),
    }
}

#[test]
fn subd_cage_serde_roundtrip_and_topology_queries_are_deterministic() {
    let mut creases = BTreeMap::new();
    creases.insert((5, 4), 0.75); // reversed key must normalize to (4, 5)
    creases.insert((0, 1), 1.0);
    let base = unit_cube_cage();
    let cage = SubdCage::with_creases(base.vertices, base.quads, creases).expect("valid creases");
    assert!(cage.is_closed());
    assert_eq!(cage.boundary_edge_count(), 0);
    assert_eq!(cage.vertex_valence(0), 3);
    assert!((cage.signed_volume() - 8.0).abs() < 1e-12);
    assert!((cage.crease_weight(4, 5) - 0.75).abs() < 1e-12);
    assert!((cage.crease_weight(5, 4) - 0.75).abs() < 1e-12);

    let json = serde_json::to_string(&cage).expect("serialize cage");
    let decoded: SubdCage = serde_json::from_str(&json).expect("deserialize cage");
    assert_eq!(cage, decoded);

    let spec = SubdCageSpec::from_subd_cage(&cage);
    let rebuilt = spec.to_subd_cage().expect("spec -> cage");
    assert_eq!(cage, rebuilt);
}

#[test]
fn subd_cage_refuses_non_manifold_winding_oob_and_degenerate_inputs() {
    assert!(matches!(
        SubdCage::new(vec![], vec![]),
        Err(SubdError::EmptyCage)
    ));

    // Out-of-range vertex index
    let oob = SubdCage::new(
        vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ],
        vec![[0, 1, 2, 9]],
    );
    assert!(matches!(oob, Err(SubdError::VertexOutOfRange { .. })));

    // Duplicate vertex in quad
    let dup = SubdCage::new(
        vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ],
        vec![[0, 1, 2, 1]],
    );
    assert!(matches!(dup, Err(SubdError::DuplicateQuadVertex { .. })));

    // Degenerate zero-area quad
    let deg = SubdCage::new(
        vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(2.0, 0.0, 0.0),
            Point3::new(3.0, 0.0, 0.0),
        ],
        vec![[0, 1, 2, 3]],
    );
    assert!(matches!(deg, Err(SubdError::DegenerateQuad { quad: 0 })));

    // Non-manifold edge shared by 3 quads
    let nm = SubdCage::new(
        vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(1.0, -1.0, 0.0),
            Point3::new(0.0, -1.0, 0.0),
            Point3::new(1.0, 0.0, 1.0),
            Point3::new(0.0, 0.0, 1.0),
        ],
        vec![[0, 1, 2, 3], [1, 0, 5, 4], [0, 1, 6, 7]],
    );
    assert!(matches!(
        nm,
        Err(SubdError::NonManifoldEdge {
            edge: (0, 1),
            face_count: 3
        })
    ));

    // Inconsistent winding across shared edge (0, 1)
    let bad_wind = SubdCage::new(
        vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(1.0, -1.0, 0.0),
            Point3::new(0.0, -1.0, 0.0),
        ],
        vec![[0, 1, 2, 3], [0, 1, 4, 5]],
    );
    assert!(matches!(
        bad_wind,
        Err(SubdError::InconsistentWinding { edge: (0, 1), .. })
    ));

    // Invalid crease weight
    let base = unit_cube_cage();
    let mut bad_creases = BTreeMap::new();
    bad_creases.insert((0, 1), 1.5);
    assert!(matches!(
        SubdCage::with_creases(base.vertices.clone(), base.quads.clone(), bad_creases),
        Err(SubdError::InvalidCreaseWeight { .. })
    ));

    // Crease on nonexistent diagonal edge (0, 6)
    let mut missing_crease = BTreeMap::new();
    missing_crease.insert((0, 6), 0.5);
    assert!(matches!(
        SubdCage::with_creases(base.vertices, base.quads, missing_crease),
        Err(SubdError::InvalidCreaseEdge { edge: (0, 6) })
    ));
}

#[test]
fn surfacing_command_payloads_validate_and_roundtrip_json() {
    let fair_curve = FairCurveParams {
        curve: Some(cubic_curve_spec(7)),
        id: None,
        edge: None,
        boundary: FairingBoundaryConstraint::G2,
        delta_max: 0.5,
        smoothing_weight: Some(1e-4),
        name: Some("faired_c".to_owned()),
    };
    let val = serde_json::to_value(&fair_curve).expect("to_value");
    validate_record(FAIR_CURVE, &val).expect("valid fair_curve");
    assert_eq!(
        serde_json::from_value::<FairCurveParams>(val).expect("roundtrip"),
        fair_curve
    );

    // Non-positive delta_max refuses
    let mut bad_fc = fair_curve.clone();
    bad_fc.delta_max = 0.0;
    assert!(bad_fc.validate().is_err());

    // Insufficient control points for G2 refuses
    let mut short_fc = fair_curve;
    short_fc.curve = Some(cubic_curve_spec(5));
    assert!(short_fc.validate().is_err());

    let fair_surface = FairSurfaceParams {
        surface: Some(bicubic_surface_spec(7, 7)),
        id: None,
        face: None,
        boundary: FairingBoundaryConstraint::G2,
        delta_max: 0.5,
        smoothing_weight: None,
        name: None,
    };
    let val = serde_json::to_value(&fair_surface).expect("to_value");
    validate_record(FAIR_SURFACE, &val).expect("valid fair_surface");

    let mut bad_fs = fair_surface;
    bad_fs.delta_max = -1.0;
    assert!(bad_fs.validate().is_err());

    let match_params = MatchSurfaceParams {
        id: None,
        target_face: None,
        reference_id: None,
        reference_face: None,
        target_surface: Some(bicubic_surface_spec(5, 5)),
        target_side: Some(SurfaceBoundarySide::LowU),
        reference: Some(MatchReferenceSpec::Analytic {
            surface: AnalyticMatchSurfaceSpec::Plane {
                origin: [0.0, 0.0, 0.0],
                normal: [0.0, 0.0, 1.0],
            },
        }),
        order: SurfaceContinuityOrder::G3,
        preserve_opposite: FairingBoundaryConstraint::C0,
        c0_tolerance: Some(1e-3),
        name: Some("matched".to_owned()),
    };
    let val = serde_json::to_value(&match_params).expect("to_value");
    validate_record(MATCH_SURFACE, &val).expect("valid match_surface");
    assert_eq!(
        serde_json::from_value::<MatchSurfaceParams>(val).expect("roundtrip"),
        match_params
    );

    let subd_params = SubdToNurbsParams {
        cage: SubdCageSpec {
            vertices: unit_cube_cage()
                .vertices
                .iter()
                .map(|p| [p.x, p.y, p.z])
                .collect(),
            quads: unit_cube_cage().quads,
            creases: vec![SubdCreaseSpec {
                edge: [0, 1],
                weight: 0.5,
            }],
        },
        subdivision_levels: Some(1),
        name: Some("subd_cube".to_owned()),
    };
    let val = serde_json::to_value(&subd_params).expect("to_value");
    validate_record(SUBD_TO_NURBS, &val).expect("valid subd_to_nurbs");

    let n2s = NurbsToSubdParams {
        id: "f1".to_owned(),
        name: None,
    };
    let val = serde_json::to_value(&n2s).expect("to_value");
    validate_record(NURBS_TO_SUBD, &val).expect("valid nurbs_to_subd");

    let obs = ObserveSurfaceContinuityParams {
        id: Some("f1".to_owned()),
        face_a: Some(0),
        reference_id: None,
        face_b: Some(1),
        surface_a: None,
        side_a: None,
        reference: None,
        samples: Some(17),
    };
    let val = serde_json::to_value(&obs).expect("to_value");
    validate_record(OBSERVE_SURFACE_CONTINUITY, &val).expect("valid observe");

    // Body mode with inline world-space `reference` (no `face_b`) must validate cleanly.
    let obs_inline_ref = ObserveSurfaceContinuityParams {
        id: Some("f1".to_owned()),
        face_a: Some(0),
        reference_id: None,
        face_b: None,
        surface_a: None,
        side_a: Some(SurfaceBoundarySide::LowU),
        reference: Some(MatchReferenceSpec::Analytic {
            surface: AnalyticMatchSurfaceSpec::Plane {
                origin: [0.0, 0.0, 0.0],
                normal: [0.0, 0.0, 1.0],
            },
        }),
        samples: Some(11),
    };
    let val = serde_json::to_value(&obs_inline_ref).expect("to_value");
    validate_record(OBSERVE_SURFACE_CONTINUITY, &val).expect("valid observe body+inline ref");

    // Body mode rejects invalid inline reference, both `face_b` + `reference`, and neither.
    let mut bad_ref = obs_inline_ref.clone();
    bad_ref.reference = Some(MatchReferenceSpec::Analytic {
        surface: AnalyticMatchSurfaceSpec::Plane {
            origin: [0.0, 0.0, 0.0],
            normal: [0.0, 0.0, 0.0],
        },
    });
    assert!(bad_ref.validate().is_err());

    let mut both_ref = obs_inline_ref;
    both_ref.face_b = Some(1);
    assert!(both_ref.validate().is_err());

    let mut neither_ref = obs;
    neither_ref.face_b = None;
    assert!(neither_ref.validate().is_err());
}

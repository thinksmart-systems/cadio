#![allow(clippy::expect_used, reason = "test fixtures")]
use std::collections::BTreeSet;

use cadio_kernel::cellular_partition::{
    SelectiveKeepRule, assemble_non_manifold_complex, partition_mixed_bodies, select_cells,
};
use cadio_kernel::fuse::FuseOptions;
use cadio_kernel::{Limit, extrude_on, mass, profiles, tessellate, validate};
use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Edge, Face, Loop, Plane, Point2, Point3,
    Profile, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

fn make_box(cx: f64, cy: f64, cz: f64, sx: f64, sy: f64, sz: f64) -> Body {
    let profile = Profile::polyline(&[
        Point2::new(cx - 0.5 * sx, cy - 0.5 * sy),
        Point2::new(cx + 0.5 * sx, cy - 0.5 * sy),
        Point2::new(cx + 0.5 * sx, cy + 0.5 * sy),
        Point2::new(cx - 0.5 * sx, cy + 0.5 * sy),
    ])
    .expect("box profile");
    let plane = Plane::new(
        Point3::new(0.0, 0.0, cz),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let _ = profiles::union_profiles;
    extrude_on(
        &profile,
        plane,
        Limit::offset(0.5 * sz),
        Limit::offset(0.5 * sz),
        Tolerance::default(),
    )
    .expect("extruded box")
}

fn make_z_plane_sheet(z: f64, half: f64) -> Body {
    let mut b = Builder::new();
    let v0 = b.id();
    let v1 = b.id();
    let v2 = b.id();
    let v3 = b.id();
    let e0 = b.id();
    let e1 = b.id();
    let e2 = b.id();
    let e3 = b.id();
    let f0 = b.id();
    let bid = b.id();
    let tol = Tolerance::default();
    let p = [
        Point3::new(-half, -half, z),
        Point3::new(half, -half, z),
        Point3::new(half, half, z),
        Point3::new(-half, half, z),
    ];
    let curves = vec![
        CurveDef::line(p[0], p[1]),
        CurveDef::line(p[1], p[2]),
        CurveDef::line(p[2], p[3]),
        CurveDef::line(p[3], p[0]),
    ];
    Body {
        id: bid,
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: f0,
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    coedges: vec![
                        Coedge {
                            edge: e0,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e1,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e2,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e3,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                    ],
                    split: None,
                    internal: false,
                }],
                domain: None,
                tolerance: tol,
            }],
        }],
        surfaces: vec![SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, z),
            normal: Vector3::new(0.0, 0.0, 1.0),
        }],
        curves,
        edges: vec![
            Edge {
                id: e0,
                curve: CurveRef(0),
                vertices: [v0, v1],
                tolerance: tol,
            },
            Edge {
                id: e1,
                curve: CurveRef(1),
                vertices: [v1, v2],
                tolerance: tol,
            },
            Edge {
                id: e2,
                curve: CurveRef(2),
                vertices: [v2, v3],
                tolerance: tol,
            },
            Edge {
                id: e3,
                curve: CurveRef(3),
                vertices: [v3, v0],
                tolerance: tol,
            },
        ],
        vertices: vec![
            Vertex {
                id: v0,
                point: p[0],
                tolerance: tol,
            },
            Vertex {
                id: v1,
                point: p[1],
                tolerance: tol,
            },
            Vertex {
                id: v2,
                point: p[2],
                tolerance: tol,
            },
            Vertex {
                id: v3,
                point: p[3],
                tolerance: tol,
            },
        ],
        tolerance: tol,
    }
}

fn make_line_wire(a: Point3, b_pt: Point3) -> Body {
    let mut b = Builder::new();
    let v0 = b.id();
    let v1 = b.id();
    let eid = b.id();
    let bid = b.id();
    let tol = Tolerance::default();
    Body {
        id: bid,
        kind: BodyKind::Wire,
        sweep: None,
        shells: Vec::new(),
        surfaces: Vec::new(),
        curves: vec![CurveDef::line(a, b_pt)],
        edges: vec![Edge {
            id: eid,
            curve: CurveRef(0),
            vertices: [v0, v1],
            tolerance: tol,
        }],
        vertices: vec![
            Vertex {
                id: v0,
                point: a,
                tolerance: tol,
            },
            Vertex {
                id: v1,
                point: b_pt,
                tolerance: tol,
            },
        ],
        tolerance: tol,
    }
}

#[test]
fn solid_and_sheet_partition_and_selective_keep() {
    let box_a = make_box(0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
    let sheet = make_z_plane_sheet(0.0, 10.0);
    let tol = Tolerance::default();

    let res = partition_mixed_bodies(&[&box_a, &sheet], FuseOptions::default(), tol)
        .expect("solid + sheet partition");
    assert_eq!(res.volumes.len(), 2, "box split into two half volumes");
    assert!(!res.sheets.is_empty(), "dividing sheet recorded");

    let mut total_vol = 0.0;
    for cell in &res.volumes {
        validate::validate(&cell.body).expect("valid half volume");
        let mesh = tessellate::tessellate(&cell.body, tol).expect("mesh");
        assert!(tessellate::is_closed(&mesh), "closed half cell mesh");
        assert!(
            (cell.volume - 500.0).abs() <= 1e-2,
            "expected half volume ~500, got {}",
            cell.volume
        );
        total_vol += cell.volume;
    }
    assert!((total_vol - 1000.0).abs() <= 1e-2);

    let keep_sheets =
        select_cells(&res, &[SelectiveKeepRule::KeepSheets], tol).expect("selective keep sheets");
    assert_eq!(keep_sheets.kind, BodyKind::Sheet);
    validate::validate(&keep_sheets).expect("valid selected sheet");

    let keep_vols = select_cells(&res, &[SelectiveKeepRule::KeepOnlyVolumes], tol)
        .expect("selective keep volumes");
    assert_eq!(keep_vols.kind, BodyKind::Solid);
    validate::validate(&keep_vols).expect("valid fused volumes");
    assert!((mass::volume(&keep_vols) - 1000.0).abs() <= 1e-2);
}

#[test]
fn two_solids_cellular_decomposition_and_selective_boolean() {
    // Two overlapping 10x10x10 boxes: A in [-5..5]^3, B in [0..10] x [-5..5] x [-5..5]
    // Intersection = 500, A\B = 500, B\A = 500, Union = 1500
    let box_a = make_box(0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
    let box_b = make_box(5.0, 0.0, 0.0, 10.0, 10.0, 10.0);
    let tol = Tolerance::default();

    let res = partition_mixed_bodies(&[&box_a, &box_b], FuseOptions::default(), tol)
        .expect("two-solid partition");
    assert_eq!(
        res.volumes.len(),
        3,
        "exact 3-cell overlay (A\\B, A∩B, B\\A)"
    );
    for cell in &res.volumes {
        validate::validate(&cell.body).expect("valid cell volume");
        let mesh = tessellate::tessellate(&cell.body, tol).expect("mesh");
        assert!(tessellate::is_closed(&mesh), "closed cell volume mesh");
        assert!((cell.volume - 500.0).abs() <= 1e-2);
    }

    let both: BTreeSet<usize> = [0, 1].into_iter().collect();
    let inter = select_cells(&res, &[SelectiveKeepRule::KeepOrigins(both)], tol)
        .expect("select intersection");
    assert!((mass::volume(&inter) - 500.0).abs() <= 1e-2);

    let only_a = select_cells(
        &res,
        &[
            SelectiveKeepRule::KeepOrigins([0].into_iter().collect()),
            SelectiveKeepRule::ExcludeOrigins([1].into_iter().collect()),
        ],
        tol,
    )
    .expect("select A \\ B");
    assert!((mass::volume(&only_a) - 500.0).abs() <= 1e-2);

    let union =
        select_cells(&res, &[SelectiveKeepRule::KeepAllVolumes], tol).expect("select union");
    assert!((mass::volume(&union) - 1500.0).abs() <= 1e-2);
}

#[test]
fn solid_and_wire_partition_imprints_and_classifies_segments() {
    let box_a = make_box(0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
    let wire = make_line_wire(Point3::new(-10.0, 0.0, 0.0), Point3::new(10.0, 0.0, 0.0));
    let tol = Tolerance::default();

    let res = partition_mixed_bodies(&[&box_a, &wire], FuseOptions::default(), tol)
        .expect("solid + wire partition");
    assert_eq!(res.volumes.len(), 1);
    assert_eq!(
        res.wires.len(),
        3,
        "outside-left, inside, outside-right wire cells"
    );

    let inside_count = res
        .wires
        .iter()
        .filter(|w| w.inside_solids.contains(&0))
        .count();
    let outside_count = res
        .wires
        .iter()
        .filter(|w| w.inside_solids.is_empty() && w.on_boundary_solids.is_empty())
        .count();
    assert_eq!(inside_count, 1);
    assert_eq!(outside_count, 2);

    let kept_wires =
        select_cells(&res, &[SelectiveKeepRule::KeepWires], tol).expect("select wire segments");
    assert_eq!(kept_wires.kind, BodyKind::Wire);
    validate::validate(&kept_wires).expect("valid selected wire");
    assert_eq!(kept_wires.edges.len(), 3);
}

#[test]
fn partition_determinism_and_error_refusals() {
    let tol = Tolerance::default();
    assert!(partition_mixed_bodies(&[], FuseOptions::default(), tol).is_err());

    let box_a = make_box(0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
    let mut bad_tol = tol;
    bad_tol.linear = 0.0;
    assert!(partition_mixed_bodies(&[&box_a], FuseOptions::default(), bad_tol).is_err());

    let sheet = make_z_plane_sheet(0.0, 10.0);
    let r1 = partition_mixed_bodies(&[&box_a, &sheet], FuseOptions::default(), tol).expect("run 1");
    let r2 = partition_mixed_bodies(&[&box_a, &sheet], FuseOptions::default(), tol).expect("run 2");
    assert_eq!(r1.volumes.len(), r2.volumes.len());
    for (a, b) in r1.volumes.iter().zip(&r2.volumes) {
        assert!((a.volume - b.volume).abs() <= 1e-9);
        assert_eq!(a.origin, b.origin);
    }

    // Rule matching nothing must refuse explicitly.
    let impossible = SelectiveKeepRule::KeepOrigins([99].into_iter().collect());
    assert!(select_cells(&r1, &[impossible], tol).is_err());
}

#[test]
fn assemble_non_manifold_complex_from_solid_and_sheet_shares_internal_faces_and_tessellates() {
    let box_a = make_box(0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
    let sheet = make_z_plane_sheet(0.0, 10.0);
    let tol = Tolerance::default();

    let res = partition_mixed_bodies(&[&box_a, &sheet], FuseOptions::default(), tol)
        .expect("solid + sheet partition");
    let total_individual_faces: usize = res
        .volumes
        .iter()
        .map(|v| v.body.face_count())
        .sum::<usize>()
        + res
            .sheets
            .iter()
            .map(|s| s.body.face_count())
            .sum::<usize>();

    let complex = assemble_non_manifold_complex(&res, tol).expect("assemble non-manifold complex");
    assert_eq!(complex.kind, BodyKind::NonManifold);
    validate::validate(&complex).expect("non-manifold complex validates");
    assert!(
        complex.face_count() < total_individual_faces,
        "internal partition face should be shared rather than duplicated ({} vs {})",
        complex.face_count(),
        total_individual_faces
    );

    // Verify at least one edge is shared by >= 3 faces (T-junction along the split seam).
    let mut edge_uses = std::collections::BTreeMap::<u64, usize>::new();
    for sh in &complex.shells {
        for f in &sh.faces {
            for l in &f.loops {
                for c in &l.coedges {
                    *edge_uses.entry(c.edge.value()).or_default() += 1;
                }
            }
        }
    }
    assert!(
        edge_uses.values().any(|&count| count >= 3),
        "expected T-junction seam edges shared by >= 3 faces, got {edge_uses:?}"
    );

    let mesh = tessellate::tessellate(&complex, tol).expect("non-manifold complex tessellates");
    assert!(!mesh.is_empty());

    // Via SelectiveKeepRule::AssembleNonManifold as well.
    let via_rule = select_cells(&res, &[SelectiveKeepRule::AssembleNonManifold], tol)
        .expect("select_cells AssembleNonManifold");
    assert_eq!(via_rule.kind, BodyKind::NonManifold);
    validate::validate(&via_rule).expect("select_cells non-manifold validates");

    // Partitioning a NonManifold body directly refuses cleanly.
    assert!(partition_mixed_bodies(&[&complex], FuseOptions::default(), tol).is_err());
}

#[test]
fn assemble_non_manifold_complex_from_overlapping_solids() {
    let box_a = make_box(0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
    let box_b = make_box(5.0, 0.0, 0.0, 10.0, 10.0, 10.0);
    let tol = Tolerance::default();

    let res = partition_mixed_bodies(&[&box_a, &box_b], FuseOptions::default(), tol)
        .expect("two-solid partition");
    assert_eq!(res.volumes.len(), 3);

    let complex = assemble_non_manifold_complex(&res, tol).expect("assemble multi-solid complex");
    assert_eq!(complex.kind, BodyKind::NonManifold);
    validate::validate(&complex).expect("multi-solid non-manifold complex validates");

    let mesh = tessellate::tessellate(&complex, tol).expect("multi-solid complex tessellates");
    assert!(!mesh.is_empty());
}

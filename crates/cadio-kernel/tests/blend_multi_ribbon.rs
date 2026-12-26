//! Multi-ribbon variable-radius and chordal-width fillet integration tests.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::blend::{RadiusLaw, fillet_edges, fillet_edges_chordal, fillet_edges_variable};
use cadio_kernel::capability::Limit;
use cadio_kernel::{extrude, mass, tessellate, validate};
use cadio_model::{Body, BodyKind, CurveDef, EntityId, Point2, Point3, Profile, Tolerance};

fn box_body(lx: f64, ly: f64, lz: f64) -> Body {
    let pts = [
        Point2::new(-0.5 * lx, -0.5 * ly),
        Point2::new(0.5 * lx, -0.5 * ly),
        Point2::new(0.5 * lx, 0.5 * ly),
        Point2::new(-0.5 * lx, 0.5 * ly),
    ];
    let mut body = extrude(
        &Profile::polyline(&pts).expect("box profile"),
        Limit::offset(0.5 * lz),
        Limit::offset(0.5 * lz),
        Tolerance::default(),
    )
    .expect("box");
    body.sweep = None;
    body
}

fn split_box() -> Body {
    let corners = [
        (-10.0, -5.0),
        (0.0, -5.0),
        (10.0, -5.0),
        (10.0, 5.0),
        (-10.0, 5.0),
    ]
    .map(|(x, y)| Point2::new(x, y));
    let mut body = extrude(
        &Profile::polyline(&corners).expect("split-sided box"),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("split box");
    body.sweep = None;
    body
}

fn corner(body: &Body, x: f64, y: f64, z: f64) -> EntityId {
    let target = Point3::new(x, y, z);
    body.vertices
        .iter()
        .min_by(|a, b| {
            a.point
                .distance(target)
                .total_cmp(&b.point.distance(target))
        })
        .map(|v| v.id)
        .expect("corner vertex")
}

fn edge_between(body: &Body, a: EntityId, b: EntityId) -> EntityId {
    body.edges
        .iter()
        .find(|e| e.vertices == [a, b] || e.vertices == [b, a])
        .map(|e| e.id)
        .expect("edge between corners")
}

#[test]
fn disjoint_multi_edge_variable_fillets_on_box_and_cylinder_rims() {
    // 1. Disjoint opposite vertical edges on a box (Linear & Smooth)
    let box_b = box_body(10.0, 10.0, 10.0);
    let e_pp = edge_between(
        &box_b,
        corner(&box_b, 5.0, 5.0, -5.0),
        corner(&box_b, 5.0, 5.0, 5.0),
    );
    let e_mm = edge_between(
        &box_b,
        corner(&box_b, -5.0, -5.0, -5.0),
        corner(&box_b, -5.0, -5.0, 5.0),
    );
    let res_lin = fillet_edges_variable(
        &box_b,
        &[e_pp, e_mm],
        RadiusLaw::Linear {
            start: 1.0,
            end: 2.0,
        },
        Tolerance::default(),
    )
    .expect("disjoint linear box fillet");
    validate::validate(&res_lin.body).expect("valid disjoint linear box");
    let mesh_lin = tessellate::tessellate(&res_lin.body, res_lin.body.tolerance).expect("mesh");
    assert!(
        tessellate::is_closed(&mesh_lin),
        "disjoint linear mesh closed"
    );
    assert!(!res_lin.journal.changes().is_empty(), "journal recorded");
    let vol_lin = mass::volume(&res_lin.body);
    let c1 = mass::volume(
        &fillet_edges(&box_b, &[e_pp, e_mm], 1.0, Tolerance::default())
            .unwrap()
            .body,
    );
    let c2 = mass::volume(
        &fillet_edges(&box_b, &[e_pp, e_mm], 2.0, Tolerance::default())
            .unwrap()
            .body,
    );
    assert!(
        vol_lin < c1 && vol_lin > c2,
        "disjoint linear volume {vol_lin} between ({c2}, {c1})"
    );

    let res_sm = fillet_edges_variable(
        &box_b,
        &[e_pp, e_mm],
        RadiusLaw::Smooth {
            start: 1.0,
            end: 2.0,
        },
        Tolerance::default(),
    )
    .expect("disjoint smooth box fillet");
    validate::validate(&res_sm.body).expect("valid disjoint smooth box");
    let mesh_sm = tessellate::tessellate(&res_sm.body, res_sm.body.tolerance).expect("mesh");
    assert!(
        tessellate::is_closed(&mesh_sm),
        "disjoint smooth mesh closed"
    );

    // 2. Two circular rims (top & bottom) on a cylinder with variable RadiusLaw
    let mut cyl = extrude(
        &Profile::circle(10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("cylinder");
    cyl.sweep = None;
    let rims: Vec<EntityId> = cyl
        .edges
        .iter()
        .filter(|e| matches!(cyl.curve(e.curve), Some(CurveDef::Circle { .. })))
        .map(|e| e.id)
        .collect();
    assert_eq!(rims.len(), 2);
    let cyl_var = fillet_edges_variable(
        &cyl,
        &rims,
        RadiusLaw::Table(vec![(0.0, 0.8), (0.5, 1.4), (1.0, 0.8)]),
        Tolerance::default(),
    )
    .expect("dual rim variable fillet");
    validate::validate(&cyl_var.body).expect("valid dual rim variable cylinder");
    let mesh_cyl = tessellate::tessellate(&cyl_var.body, cyl_var.body.tolerance).expect("mesh");
    assert!(tessellate::is_closed(&mesh_cyl), "dual rim mesh closed");
}

#[test]
fn connected_two_edge_chain_variable_fillets_validate_and_close() {
    // 1. Tangent/collinear 2-edge chain on split_box
    let sb = split_box();
    let e_left = edge_between(
        &sb,
        corner(&sb, -10.0, -5.0, -5.0),
        corner(&sb, 0.0, -5.0, -5.0),
    );
    let e_right = edge_between(
        &sb,
        corner(&sb, 0.0, -5.0, -5.0),
        corner(&sb, 10.0, -5.0, -5.0),
    );
    let v_r1 = mass::volume(
        &fillet_edges(&sb, &[e_left, e_right], 1.0, Tolerance::default())
            .unwrap()
            .body,
    );
    let v_r2 = mass::volume(
        &fillet_edges(&sb, &[e_left, e_right], 2.0, Tolerance::default())
            .unwrap()
            .body,
    );

    for law in [
        RadiusLaw::Linear {
            start: 1.0,
            end: 2.0,
        },
        RadiusLaw::Smooth {
            start: 1.0,
            end: 2.0,
        },
        RadiusLaw::Table(vec![(0.0, 1.0), (0.5, 1.8), (1.0, 1.2)]),
    ] {
        let res = fillet_edges_variable(&sb, &[e_left, e_right], law, Tolerance::default())
            .expect("tangent chain variable fillet");
        validate::validate(&res.body).expect("valid tangent chain");
        let mesh = tessellate::tessellate(&res.body, res.body.tolerance).expect("mesh");
        assert!(tessellate::is_closed(&mesh), "tangent chain mesh closed");
        let vol = mass::volume(&res.body);
        assert!(
            vol < v_r1 && vol > v_r2,
            "chain variable volume {vol} must lie strictly between r=2 ({v_r2}) and r=1 ({v_r1})"
        );
    }

    // 2. Sharp 90-degree 2-edge chain meeting at a box corner
    let box_b = box_body(10.0, 10.0, 10.0);
    let vc = corner(&box_b, 5.0, 5.0, 5.0);
    let e_z = edge_between(&box_b, corner(&box_b, 5.0, 5.0, -5.0), vc);
    let e_x = edge_between(&box_b, vc, corner(&box_b, -5.0, 5.0, 5.0));
    let res_miter = fillet_edges_variable(
        &box_b,
        &[e_z, e_x],
        RadiusLaw::Linear {
            start: 1.0,
            end: 2.0,
        },
        Tolerance::default(),
    )
    .expect("sharp 2-edge miter variable fillet");
    validate::validate(&res_miter.body).expect("valid miter chain");
    let body = &res_miter.body;
    // Integrate the two normal-section losses separately. At depth y
    // the overlap is bounded by z = R(x) - sqrt(y*(2*R(x)-y)) and its
    // counterpart with the axes exchanged. Their intersection varies
    // with y even though the radius at the shared vertex is 1.5.
    let expected = 1000. - 20. * (1. - std::f64::consts::PI / 4.) * 7. / 3. + 0.323094694486;
    let measured = mass::try_volume(body).expect("miter volume");
    assert!(
        (measured - expected).abs() < 2e-5,
        "{measured} vs {expected}"
    );
    let strips: Vec<_> = body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter_map(|f| {
            if let Some(cadio_model::SurfaceDef::Nurbs(p)) = body.surface(f.surface) {
                Some((f, p))
            } else {
                None
            }
        })
        .collect();
    assert_eq!(strips.len(), 2);
    let common = strips[0].0.loops[0]
        .coedges
        .iter()
        .find(|c| {
            strips[1].0.loops[0]
                .coedges
                .iter()
                .any(|d| d.edge == c.edge)
        })
        .expect("the two strips share one miter");
    let seam = body.edge(common.edge).expect("seam edge");
    let curve = body.curve(seam.curve).expect("seam curve");
    // The spine is ordered from the first free endpoint. The radius
    // depends on physical distance along that spine, not on surface u.
    let first_z = corner(&box_b, 5., 5., -5.).value() < corner(&box_b, -5., 5., 5.).value();
    let slope = if first_z { 0.05 } else { -0.05 };
    let residual = |p: Point3| {
        let (x, y, z) = (5. - p.x, 5. - p.y, 5. - p.z);
        let rx = 1.5 + slope * x;
        let rz = 1.5 - slope * z;
        [
            ((z - rx).hypot(y - rx) - rx).abs(),
            ((x - rz).hypot(y - rz) - rz).abs(),
        ]
    };
    for (face, patch) in strips {
        let surface = body.surface(face.surface).expect("ribbon surface");
        for coedge in &face.loops[0].coedges {
            let edge = body.edge(coedge.edge).expect("ribbon edge");
            assert!(cadio_kernel::pcurve::agrees(
                surface,
                body.curve(edge.curve).expect("ribbon curve"),
                coedge.pcurve.as_ref().expect("ribbon pcurve"),
                edge.tolerance.linear()
            ));
        }
        let fit = cadio_kernel::nurbs::TrimProjection::new(patch);
        let (gap, _) = fit.curve(curve).expect("seam projection");
        assert!(gap <= seam.tolerance.linear(), "miter gap {gap}");
        for i in 1..10 {
            for j in 1..10 {
                let p =
                    cadio_kernel::nurbs::evaluate(patch, f64::from(i) / 10., f64::from(j) / 10.).0;
                let [a, b] = residual(p);
                assert!(
                    a.min(b) <= seam.tolerance.linear(),
                    "off both rolls at {p:?}: {a}, {b}"
                );
            }
        }
    }
    for i in 0..=64 {
        let p = curve.point_at(f64::from(i) / 64.);
        let [a, b] = residual(p);
        assert!(
            a.max(b) <= seam.tolerance.linear(),
            "off common cut at {p:?}: {a}, {b}"
        );
    }
    let mesh_miter =
        tessellate::tessellate(&res_miter.body, res_miter.body.tolerance).expect("mesh");
    assert!(
        tessellate::is_closed(&mesh_miter),
        "miter chain mesh closed"
    );
}

#[test]
fn multi_edge_chordal_width_fillets_across_disjoint_chain_corner_and_rims() {
    let w = 2.0 * std::f64::consts::SQRT_2; // corresponds to r = 2.0 on 90-degree edges

    // 1. Disjoint box edges
    let box_b = box_body(10.0, 10.0, 10.0);
    let vc = corner(&box_b, 5.0, 5.0, 5.0);
    let e_z = edge_between(&box_b, corner(&box_b, 5.0, 5.0, -5.0), vc);
    let e_opp = edge_between(
        &box_b,
        corner(&box_b, -5.0, -5.0, -5.0),
        corner(&box_b, -5.0, -5.0, 5.0),
    );
    let c_disj = fillet_edges_chordal(&box_b, &[e_z, e_opp], w, Tolerance::default())
        .expect("disjoint chordal box fillet");
    validate::validate(&c_disj.body).expect("valid disjoint chordal");
    let m_disj = tessellate::tessellate(&c_disj.body, c_disj.body.tolerance).expect("mesh");
    assert!(tessellate::is_closed(&m_disj));
    let ref_disj = fillet_edges(&box_b, &[e_z, e_opp], 2.0, Tolerance::default())
        .unwrap()
        .body;
    assert!((mass::volume(&c_disj.body) - mass::volume(&ref_disj)).abs() < 1e-4);

    // 2. 2-edge tangent chain on split_box
    let sb = split_box();
    let sb_l = edge_between(
        &sb,
        corner(&sb, -10.0, -5.0, -5.0),
        corner(&sb, 0.0, -5.0, -5.0),
    );
    let sb_r = edge_between(
        &sb,
        corner(&sb, 0.0, -5.0, -5.0),
        corner(&sb, 10.0, -5.0, -5.0),
    );
    let c_chain = fillet_edges_chordal(&sb, &[sb_l, sb_r], w, Tolerance::default())
        .expect("chain chordal fillet");
    validate::validate(&c_chain.body).expect("valid chain chordal");
    assert!(tessellate::is_closed(
        &tessellate::tessellate(&c_chain.body, c_chain.body.tolerance).unwrap()
    ));

    // 3. 3-edge corner on a box
    let e_x = edge_between(&box_b, vc, corner(&box_b, -5.0, 5.0, 5.0));
    let e_y = edge_between(&box_b, corner(&box_b, 5.0, -5.0, 5.0), vc);
    let c_corner = fillet_edges_chordal(&box_b, &[e_z, e_x, e_y], w, Tolerance::default())
        .expect("3-edge corner chordal fillet");
    validate::validate(&c_corner.body).expect("valid 3-edge corner chordal");
    assert!(tessellate::is_closed(
        &tessellate::tessellate(&c_corner.body, c_corner.body.tolerance).unwrap()
    ));

    // 4. Two cylinder rims
    let mut cyl = extrude(
        &Profile::circle(10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("cylinder");
    cyl.sweep = None;
    let rims: Vec<EntityId> = cyl
        .edges
        .iter()
        .filter(|e| matches!(cyl.curve(e.curve), Some(CurveDef::Circle { .. })))
        .map(|e| e.id)
        .collect();
    let c_rims = fillet_edges_chordal(
        &cyl,
        &rims,
        1.5 * std::f64::consts::SQRT_2,
        Tolerance::default(),
    )
    .expect("dual rim chordal fillet");
    validate::validate(&c_rims.body).expect("valid dual rim chordal");
    assert!(tessellate::is_closed(
        &tessellate::tessellate(&c_rims.body, c_rims.body.tolerance).unwrap()
    ));
}

#[test]
fn three_edge_corner_variable_radius_converging_closes() {
    let box_b = box_body(10.0, 10.0, 10.0);
    let vc = corner(&box_b, 5.0, 5.0, 5.0);
    let e0 = edge_between(&box_b, corner(&box_b, 5.0, 5.0, -5.0), vc);
    let e1 = edge_between(&box_b, vc, corner(&box_b, -5.0, 5.0, 5.0));
    let e2 = edge_between(&box_b, corner(&box_b, 5.0, -5.0, 5.0), vc);

    // Symmetric table gives r = 1.5 at both endpoints (including shared corner `vc`) and
    // varies smoothly to 1.0 along the edge interior -> tests shared-corner agreement & morph.
    let res = fillet_edges_variable(
        &box_b,
        &[e0, e1, e2],
        RadiusLaw::Table(vec![(0.0, 1.5), (0.5, 1.2), (1.0, 1.5)]),
        Tolerance::default(),
    )
    .expect("3-edge corner with common corner radius");
    validate::validate(&res.body).expect("valid 3-edge corner variable fillet");
    let mesh = tessellate::tessellate(&res.body, res.body.tolerance).expect("mesh");
    assert!(tessellate::is_closed(&mesh), "3-edge corner mesh closed");
}

#[test]
fn multi_ribbon_determinism_and_refusals() {
    let box_b = box_body(10.0, 10.0, 10.0);
    let e1 = edge_between(
        &box_b,
        corner(&box_b, 5.0, 5.0, -5.0),
        corner(&box_b, 5.0, 5.0, 5.0),
    );
    let e2 = edge_between(
        &box_b,
        corner(&box_b, -5.0, -5.0, -5.0),
        corner(&box_b, -5.0, -5.0, 5.0),
    );
    let a = fillet_edges_variable(
        &box_b,
        &[e1, e2],
        RadiusLaw::Linear {
            start: 1.0,
            end: 2.0,
        },
        Tolerance::default(),
    )
    .expect("first run");
    let b = fillet_edges_variable(
        &box_b,
        &[e1, e2],
        RadiusLaw::Linear {
            start: 1.0,
            end: 2.0,
        },
        Tolerance::default(),
    )
    .expect("second run");
    assert_eq!(a.body, b.body);
    assert_eq!(a.journal, b.journal);

    // Refusals
    assert!(
        fillet_edges_variable(&box_b, &[], RadiusLaw::Constant(1.0), Tolerance::default()).is_err()
    );
    assert!(fillet_edges_chordal(&box_b, &[e1, e2], -1.0, Tolerance::default()).is_err());
    let mut non_solid = box_b.clone();
    non_solid.kind = BodyKind::Sheet;
    assert!(
        fillet_edges_variable(
            &non_solid,
            &[e1, e2],
            RadiusLaw::Constant(1.0),
            Tolerance::default()
        )
        .is_err()
    );
}

#[test]
fn mixed_analytic_and_nurbs_g1_tangent_chain_propagates_and_fillets() {
    use cadio_kernel::blend::propagate_tangent_chain;
    use cadio_model::{
        Coedge, CurveRef, Domain, Edge, Face, Loop, NurbsCurve, NurbsSurface, Sense, Shell,
        SurfaceDef, SurfaceRef, Vector3, Vertex,
    };

    let tol = Tolerance::default();
    let z0 = -5.0;
    let z1 = 5.0;
    let p_fl = |z| Point3::new(-6.0, -5.0, z);
    let p_fr = |z| Point3::new(6.0, -5.0, z);
    let p_br = |z| Point3::new(6.0, 5.0, z);
    let p_bl = |z| Point3::new(-6.0, 5.0, z);

    // Vertices: 1..4 at z0, 5..8 at z1
    let vertices = vec![
        Vertex {
            id: EntityId::new(1),
            point: p_fl(z0),
            tolerance: tol,
        },
        Vertex {
            id: EntityId::new(2),
            point: p_fr(z0),
            tolerance: tol,
        },
        Vertex {
            id: EntityId::new(3),
            point: p_br(z0),
            tolerance: tol,
        },
        Vertex {
            id: EntityId::new(4),
            point: p_bl(z0),
            tolerance: tol,
        },
        Vertex {
            id: EntityId::new(5),
            point: p_fl(z1),
            tolerance: tol,
        },
        Vertex {
            id: EntityId::new(6),
            point: p_fr(z1),
            tolerance: tol,
        },
        Vertex {
            id: EntityId::new(7),
            point: p_br(z1),
            tolerance: tol,
        },
        Vertex {
            id: EntityId::new(8),
            point: p_bl(z1),
            tolerance: tol,
        },
    ];

    let nurbs_curve_at = |z: f64| {
        NurbsCurve::new(
            3,
            vec![
                Point3::new(-6.0, 5.0, z),
                Point3::new(-11.0, 5.0, z),
                Point3::new(-11.0, -5.0, z),
                Point3::new(-6.0, -5.0, z),
            ],
            vec![1.0; 4],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .expect("cubic nurbs cap")
    };
    let z_axis = Vector3::new(0.0, 0.0, 1.0);
    let curves = vec![
        // Bottom loop (0..3)
        CurveDef::line(p_fl(z0), p_fr(z0)),
        CurveDef::arc_between(
            Point3::new(6.0, 0.0, z0),
            z_axis,
            5.0,
            p_fr(z0),
            p_br(z0),
            true,
        ),
        CurveDef::line(p_br(z0), p_bl(z0)),
        CurveDef::Nurbs(nurbs_curve_at(z0)),
        // Top loop (4..7)
        CurveDef::line(p_fl(z1), p_fr(z1)),
        CurveDef::arc_between(
            Point3::new(6.0, 0.0, z1),
            z_axis,
            5.0,
            p_fr(z1),
            p_br(z1),
            true,
        ),
        CurveDef::line(p_br(z1), p_bl(z1)),
        CurveDef::Nurbs(nurbs_curve_at(z1)),
        // Verticals (8..11)
        CurveDef::line(p_fl(z0), p_fl(z1)),
        CurveDef::line(p_fr(z0), p_fr(z1)),
        CurveDef::line(p_br(z0), p_br(z1)),
        CurveDef::line(p_bl(z0), p_bl(z1)),
    ];
    let edges = vec![
        // Bottom 10..13
        Edge {
            id: EntityId::new(10),
            curve: CurveRef(0),
            vertices: [EntityId::new(1), EntityId::new(2)],
            tolerance: tol,
        },
        Edge {
            id: EntityId::new(11),
            curve: CurveRef(1),
            vertices: [EntityId::new(2), EntityId::new(3)],
            tolerance: tol,
        },
        Edge {
            id: EntityId::new(12),
            curve: CurveRef(2),
            vertices: [EntityId::new(3), EntityId::new(4)],
            tolerance: tol,
        },
        Edge {
            id: EntityId::new(13),
            curve: CurveRef(3),
            vertices: [EntityId::new(4), EntityId::new(1)],
            tolerance: tol,
        },
        // Top 14..17
        Edge {
            id: EntityId::new(14),
            curve: CurveRef(4),
            vertices: [EntityId::new(5), EntityId::new(6)],
            tolerance: tol,
        },
        Edge {
            id: EntityId::new(15),
            curve: CurveRef(5),
            vertices: [EntityId::new(6), EntityId::new(7)],
            tolerance: tol,
        },
        Edge {
            id: EntityId::new(16),
            curve: CurveRef(6),
            vertices: [EntityId::new(7), EntityId::new(8)],
            tolerance: tol,
        },
        Edge {
            id: EntityId::new(17),
            curve: CurveRef(7),
            vertices: [EntityId::new(8), EntityId::new(5)],
            tolerance: tol,
        },
        // Vertical 18..21
        Edge {
            id: EntityId::new(18),
            curve: CurveRef(8),
            vertices: [EntityId::new(1), EntityId::new(5)],
            tolerance: tol,
        },
        Edge {
            id: EntityId::new(19),
            curve: CurveRef(9),
            vertices: [EntityId::new(2), EntityId::new(6)],
            tolerance: tol,
        },
        Edge {
            id: EntityId::new(20),
            curve: CurveRef(10),
            vertices: [EntityId::new(3), EntityId::new(7)],
            tolerance: tol,
        },
        Edge {
            id: EntityId::new(21),
            curve: CurveRef(11),
            vertices: [EntityId::new(4), EntityId::new(8)],
            tolerance: tol,
        },
    ];
    let nurbs_wall = NurbsSurface::new(
        3,
        1,
        vec![
            vec![Point3::new(-6.0, 5.0, z0), Point3::new(-6.0, 5.0, z1)],
            vec![Point3::new(-11.0, 5.0, z0), Point3::new(-11.0, 5.0, z1)],
            vec![Point3::new(-11.0, -5.0, z0), Point3::new(-11.0, -5.0, z1)],
            vec![Point3::new(-6.0, -5.0, z0), Point3::new(-6.0, -5.0, z1)],
        ],
        vec![vec![1.0, 1.0]; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("nurbs wall");
    let surfaces = vec![
        SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, z0),
            normal: Vector3::new(0.0, 0.0, -1.0),
        },
        SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, z1),
            normal: Vector3::new(0.0, 0.0, 1.0),
        },
        SurfaceDef::Plane {
            origin: Point3::new(0.0, -5.0, 0.0),
            normal: Vector3::new(0.0, -1.0, 0.0),
        },
        SurfaceDef::cylinder(Point3::new(6.0, 0.0, 0.0), z_axis, 5.0),
        SurfaceDef::Plane {
            origin: Point3::new(0.0, 5.0, 0.0),
            normal: Vector3::new(0.0, 1.0, 0.0),
        },
        SurfaceDef::Nurbs(Box::new(nurbs_wall)),
    ];
    let co = |e: u64, s: Sense| Coedge {
        edge: EntityId::new(e),
        sense: s,
        pcurve: None,
    };
    let faces = vec![
        Face {
            id: EntityId::new(30),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![Loop {
                coedges: vec![
                    co(10, Sense::Reversed),
                    co(13, Sense::Reversed),
                    co(12, Sense::Reversed),
                    co(11, Sense::Reversed),
                ],
                split: None,
                internal: false,
            }],
            domain: None,
            tolerance: tol,
        },
        Face {
            id: EntityId::new(31),
            surface: SurfaceRef(1),
            sense: Sense::Forward,
            loops: vec![Loop {
                coedges: vec![
                    co(14, Sense::Forward),
                    co(15, Sense::Forward),
                    co(16, Sense::Forward),
                    co(17, Sense::Forward),
                ],
                split: None,
                internal: false,
            }],
            domain: None,
            tolerance: tol,
        },
        Face {
            id: EntityId::new(32),
            surface: SurfaceRef(2),
            sense: Sense::Forward,
            loops: vec![Loop {
                coedges: vec![
                    co(10, Sense::Forward),
                    co(19, Sense::Forward),
                    co(14, Sense::Reversed),
                    co(18, Sense::Reversed),
                ],
                split: None,
                internal: false,
            }],
            domain: None,
            tolerance: tol,
        },
        Face {
            id: EntityId::new(33),
            surface: SurfaceRef(3),
            sense: Sense::Forward,
            loops: vec![Loop {
                coedges: vec![
                    co(11, Sense::Forward),
                    co(20, Sense::Forward),
                    co(15, Sense::Reversed),
                    co(19, Sense::Reversed),
                ],
                split: None,
                internal: false,
            }],
            domain: None,
            tolerance: tol,
        },
        Face {
            id: EntityId::new(34),
            surface: SurfaceRef(4),
            sense: Sense::Forward,
            loops: vec![Loop {
                coedges: vec![
                    co(12, Sense::Forward),
                    co(21, Sense::Forward),
                    co(16, Sense::Reversed),
                    co(20, Sense::Reversed),
                ],
                split: None,
                internal: false,
            }],
            domain: None,
            tolerance: tol,
        },
        Face {
            id: EntityId::new(35),
            surface: SurfaceRef(5),
            sense: Sense::Forward,
            loops: vec![Loop {
                coedges: vec![
                    co(13, Sense::Forward),
                    co(18, Sense::Forward),
                    co(17, Sense::Reversed),
                    co(21, Sense::Reversed),
                ],
                split: None,
                internal: false,
            }],
            domain: Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
            tolerance: tol,
        },
    ];
    let mut body = Body {
        id: EntityId::new(40),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell::new(faces)],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: tol,
    };
    cadio_kernel::pcurve::fill_pcurves(&mut body);
    validate::validate(&body).expect("valid mixed analytic + nurbs body");

    // Propagate G1 tangent chain from the top straight line edge across Line + Circle + Nurbs
    let top_chain = propagate_tangent_chain(&body, EntityId::new(14), 1e-6);
    assert_eq!(
        top_chain,
        vec![
            EntityId::new(14),
            EntityId::new(15),
            EntityId::new(16),
            EntityId::new(17)
        ],
        "G1 propagation must cross mixed Line, Circle, and Nurbs edges"
    );

    // Sharp vertical G0 junction must stop at the single seeded edge
    let sharp_chain = propagate_tangent_chain(&body, EntityId::new(18), 1e-6);
    assert_eq!(sharp_chain, vec![EntityId::new(18)]);

    // Fillet the entire propagated mixed analytic + NURBS chain cleanly
    let blended = fillet_edges(&body, &top_chain, 0.6, tol)
        .expect("fillet mixed analytic + NURBS G1 tangent chain");
    validate::validate(&blended.body).expect("valid mixed tangent-chain blend");
    let mesh = tessellate::tessellate(&blended.body, blended.body.tolerance).expect("mesh");
    assert!(
        tessellate::is_closed(&mesh),
        "mixed analytic + NURBS tangent-chain fillet mesh must be closed"
    );
}

#[test]
fn opposite_blends_consume_one_support_without_reversing_its_boundary() {
    let tol = Tolerance::default();
    let body = box_body(10., 6., 10.);
    let side = |y| edge_between(&body, corner(&body, 5., y, -5.), corner(&body, 5., y, 5.));
    let edges = [side(-3.), side(3.)];
    let support = body.shells[0]
        .faces
        .iter()
        .find(|face| {
            edges
                .iter()
                .all(|id| face.loops[0].coedges.iter().any(|c| c.edge == *id))
        })
        .unwrap();
    for (blend, loss) in [
        (
            fillet_edges as fn(&Body, &[EntityId], f64, Tolerance) -> _,
            1. - std::f64::consts::FRAC_PI_4,
        ),
        (cadio_kernel::blend::chamfer_edges, 0.5),
    ] {
        for order in [edges, [edges[1], edges[0]]] {
            for r in [2.99, 3.] {
                let result = blend(&body, &order, r, tol).expect("fits up to contact");
                validate::validate(&result.body).expect("joined solid");
                let faces = &result.body.shells[0].faces;
                assert_eq!(faces.len(), if r < 3. { 8 } else { 7 });
                let deleted = result.journal.changes().iter().any(|change| {
                    matches!(
                        change, cadio_model::TopologyChange::Deleted { id } if *id == support.id
                    )
                });
                assert_eq!(deleted, r == 3.);
                assert_eq!(faces.iter().any(|face| face.id == support.id), !deleted);
                assert!(cadio_kernel::is_closed(
                    &tessellate(&result.body, tol).unwrap()
                ));
                assert!(
                    (mass::try_volume(&result.body).unwrap() - (600. - 20. * loss * r * r)).abs()
                        < 1e-6
                );
            }
            assert!(blend(&body, &order, 3.01, tol).is_err());
        }
    }
}

#[test]
fn a_miter_preserves_the_full_roll_and_cannot_consume_the_third_edge() {
    for width in [8., 1.] {
        let body = box_body(14., width, 10.);
        let y = width / 2.;
        let joint = corner(&body, 7., y, 5.);
        let a = edge_between(&body, joint, corner(&body, 7., y, -5.));
        let b = edge_between(&body, joint, corner(&body, -7., y, 5.));
        let result = fillet_edges_variable(
            &body,
            &[b, a],
            RadiusLaw::Linear { start: 1., end: 1. },
            Tolerance::default(),
        );
        if width == 1. {
            assert!(result.is_err(), "no contact length remains");
            continue;
        }
        let rounded = result.expect("two straight rolls").body;
        // Two extruded corner losses overlap at the joint. Integrating
        // the square of the removed width gives 5/3 - pi/2 at radius 1.
        let pi = std::f64::consts::PI;
        let expected = 14. * width * 10. - 24. * (1. - pi / 4.) + (5. / 3. - pi / 2.);
        let volume = mass::try_volume(&rounded).expect("miter volume");
        assert!((volume - expected).abs() < 2e-5, "{volume} vs {expected}");
        let mesh = tessellate::tessellate(&rounded, rounded.tolerance).expect("mesh");
        assert!(tessellate::is_closed(&mesh));
        assert!((tessellate::mesh_volume(&mesh) - expected).abs() < 0.01);
    }
}

#[test]
fn sharp_pair_never_extends_a_support_or_substitutes_a_different_profile() {
    use cadio_kernel::blend::{BlendContinuity, fillet_edges_variable_with_continuity};
    let body = box_body(10., 4., 10.);
    let v = corner(&body, 5., 2., 5.);
    let edges = [
        edge_between(&body, v, corner(&body, -5., 2., 5.)),
        edge_between(&body, v, corner(&body, 5., 2., -5.)),
    ];
    for (law, continuity) in [
        (
            RadiusLaw::Linear { start: 1., end: 5. },
            BlendContinuity::G1Circular,
        ),
        (
            RadiusLaw::Linear { start: 1., end: 2. },
            BlendContinuity::G2Curvature,
        ),
        (
            RadiusLaw::Table(vec![(0., 1.), (0.25, 1.), (0.26, 2.), (0.27, 1.), (1., 1.)]),
            BlendContinuity::G1Circular,
        ),
    ] {
        let result = fillet_edges_variable_with_continuity(
            &body,
            &edges,
            law.clone(),
            continuity,
            Tolerance::default(),
        );
        assert!(
            result.is_err(),
            "unexpected acceptance of {law:?} {continuity:?}"
        );
    }
}

#[test]
fn a_miter_must_clear_the_full_depth_of_a_bore() {
    let tol = Tolerance::default();
    // The corner radius grows from R1 at the bottom to R2 at the joint.
    // A bore at (4.55, 4.55) first touches at z = -3.257... mm.
    let touch = 5. - (1.5 - (1.5 - 0.15) / 2_f64.sqrt());
    for (x, y, radius, z0, z1, joint_radius, allowed) in [
        (4.7, 4.7, 0.15, -6., 0., 1., false),
        (4.55, 4.55, 0.15, -6., 0., 1., true),
        (4.55, 4.55, 0.15, -6., -4., 2., true),
        (4.55, 4.55, 0.15, -6., 0., 2., false),
        (4.55, 4.55, 0.15, -4., 0., 2., false),
        (4.3, 4.3, 0.15, -6., 0., 2., true),
        (4.1, 3.75, 0.82, -6., 0., 1., true),
        (3.9, 3.9, 1., -6., 0., 1., true),
        (touch, touch, 0.15, -6., 0., 2., false),
        (touch - 0.001, touch - 0.001, 0.15, -6., 0., 2., true),
    ] {
        let drill = extrude(
            &Profile::circle(radius),
            Limit::offset((z1 - z0) * 0.5),
            Limit::offset((z1 - z0) * 0.5),
            tol,
        )
        .expect("drill")
        .translated([x, y, (z0 + z1) * 0.5]);
        let bored = cadio_kernel::cut(&box_body(10., 10., 10.), &drill).expect("bore");
        let joint = corner(&bored, 5., 5., 5.);
        let a = edge_between(&bored, joint, corner(&bored, 5., 5., -5.));
        let b = edge_between(&bored, joint, corner(&bored, -5., 5., 5.));
        for pair in [[a, b], [b, a]] {
            let law = RadiusLaw::Table(vec![(0., 1.), (0.5, joint_radius), (1., 1.)]);
            let rounded = fillet_edges_variable(&bored, &pair, law, tol);
            assert_eq!(
                rounded.is_ok(),
                allowed,
                "bore at ({x}, {y}) z={z0}..{z1}, R{joint_radius}"
            );
        }
    }
}

#[test]
fn a_miter_cannot_bridge_a_notch_in_its_support() {
    let points = [
        (-10., -5.),
        (-2., -5.),
        (-2., 4.5),
        (0., 4.5),
        (0., -5.),
        (5., -5.),
        (5., 5.),
        (-5., 5.),
        (-5., 3.),
        (-7., 3.),
        (-7., 20.),
        (-10., 20.),
    ]
    .map(|(x, y)| Point2::new(x, y));
    let mut body = extrude(
        &Profile::polyline(&points).expect("notched profile"),
        Limit::offset(5.),
        Limit::offset(5.),
        Tolerance::default(),
    )
    .expect("notched solid");
    body.sweep = None;
    let v = corner(&body, 5., 5., 5.);
    let edges = [
        edge_between(&body, v, corner(&body, -5., 5., 5.)),
        edge_between(&body, v, corner(&body, 5., 5., -5.)),
    ];
    for (r, valid) in [(0.25, true), (1., false)] {
        let result = fillet_edges_variable(
            &body,
            &edges,
            RadiusLaw::Linear { start: r, end: r },
            Tolerance::default(),
        );
        assert_eq!(result.is_ok(), valid, "radius {r}");
    }
}

//! Wave 12 integration tests for `blend.rs`:
//! - Overflow / keep-edge `parting` relimitation (`TrimAtKeepEdge` vs `RollOverKeepEdge`)
//! - General `N >= 4`-edge `G^1` NURBS vertex corner patch
//! - Curved-edge variable-radius (`RadiusLaw`) fillet
//! - Chordal-width (`fillet_edges_chordal`) fillet
//! - Tritangent 3-face (`fillet_tritangent`) fillet
//! - Asymmetric `D1 x D2` and `D x Angle` chamfers

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::blend::{
    OverflowMode, RadiusLaw, chamfer_edges_asymmetric, chamfer_edges_distance_angle, fillet_edges,
    fillet_edges_chordal, fillet_edges_variable, fillet_edges_with_overflow, fillet_tritangent,
};
use cadio_kernel::capability::Limit;
use cadio_kernel::{extrude, mass, tessellate, validate};
use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Point2, Point3,
    Profile, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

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
        .expect("a corner")
}

fn edge_between(body: &Body, a: EntityId, b: EntityId) -> EntityId {
    body.edges
        .iter()
        .find(|e| e.vertices == [a, b] || e.vertices == [b, a])
        .map(|e| e.id)
        .expect("an edge between corners")
}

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

#[test]
fn asymmetric_d1_d2_and_distance_angle_chamfers_produce_exact_volumes() {
    let body = box_body(10.0, 10.0, 10.0);
    let base_vol = mass::volume(&body);
    assert!((base_vol - 1000.0).abs() < 1e-6);

    let v0 = corner(&body, 5.0, 5.0, -5.0);
    let v1 = corner(&body, 5.0, 5.0, 5.0);
    let e = edge_between(&body, v0, v1);

    // Find face at x = 5.0
    let face_x = body.shells[0]
        .faces
        .iter()
        .find(|f| {
            matches!(
                body.surface(f.surface),
                Some(SurfaceDef::Plane { origin, normal })
                    if (origin.x - 5.0).abs() < 1e-6 && normal.x.abs() > 0.9
            )
        })
        .expect("x=5 face")
        .id;

    let res_asym = chamfer_edges_asymmetric(&body, &[e], face_x, 1.0, 2.0, Tolerance::default())
        .expect("asymmetric chamfer");
    validate::validate(&res_asym.body).expect("valid asymmetric chamfer");
    let expected_asym = 1000.0 - 0.5 * 1.0 * 2.0 * 10.0;
    let actual_asym = mass::volume(&res_asym.body);
    assert!(
        (actual_asym - expected_asym).abs() < 1e-5,
        "asymmetric chamfer volume {actual_asym} vs {expected_asym}"
    );
    let mesh_asym = tessellate::tessellate(&res_asym.body, res_asym.body.tolerance).expect("mesh");
    assert!(tessellate::is_closed(&mesh_asym));

    // Distance x Angle: d = 2.0, angle = 30 deg -> d2 = 2.0 * sin(30) / sin(60) = 2 / sqrt(3)
    let angle = std::f64::consts::FRAC_PI_6;
    let res_ang =
        chamfer_edges_distance_angle(&body, &[e], face_x, 2.0, angle, Tolerance::default())
            .expect("distance-angle chamfer");
    validate::validate(&res_ang.body).expect("valid distance-angle chamfer");
    let d2 = 2.0 * angle.sin() / (std::f64::consts::FRAC_PI_2 - angle).sin();
    let expected_ang = 1000.0 - 0.5 * 2.0 * d2 * 10.0;
    let actual_ang = mass::volume(&res_ang.body);
    assert!(
        (actual_ang - expected_ang).abs() < 1e-5,
        "distance-angle chamfer volume {actual_ang} vs {expected_ang}"
    );
    let mesh_ang = tessellate::tessellate(&res_ang.body, res_ang.body.tolerance).expect("mesh");
    assert!(tessellate::is_closed(&mesh_ang));
}

#[test]
fn four_edge_vertex_corner_patch_validates_and_closes() {
    // Build a 4-sided pyramid sitting on z = 0 with apex at (0, 0, 10) where 4 edges meet.
    let tol = Tolerance::default();
    let pts = [
        Point3::new(-5.0, -5.0, 0.0),
        Point3::new(5.0, -5.0, 0.0),
        Point3::new(5.0, 5.0, 0.0),
        Point3::new(-5.0, 5.0, 0.0),
        Point3::new(0.0, 0.0, 10.0),
    ];
    let vertices: Vec<Vertex> = pts
        .iter()
        .enumerate()
        .map(|(i, &point)| Vertex {
            id: EntityId::new((i + 1) as u64),
            point,
            tolerance: tol,
        })
        .collect();
    let mut curves = Vec::new();
    let mut edges = Vec::new();
    let mut add_edge = |id: u64, a: usize, b: usize| {
        let p0 = pts[a];
        let p1 = pts[b];
        let cref = CurveRef(curves.len());
        curves.push(CurveDef::Line {
            origin: p0,
            direction: (p1 - p0).normalized().unwrap(),
            length: p0.distance(p1),
        });
        edges.push(Edge {
            id: EntityId::new(id),
            curve: cref,
            vertices: [EntityId::new((a + 1) as u64), EntityId::new((b + 1) as u64)],
            tolerance: tol,
        });
    };
    // Base edges 10..13, apex edges 14..17
    add_edge(10, 0, 1);
    add_edge(11, 1, 2);
    add_edge(12, 2, 3);
    add_edge(13, 3, 0);
    add_edge(14, 0, 4);
    add_edge(15, 1, 4);
    add_edge(16, 2, 4);
    add_edge(17, 3, 4);

    let mut surfaces = Vec::new();
    let mut faces = Vec::new();
    let mut add_face =
        |id: u64, p0: Point3, p1: Point3, p2: Point3, loop_edges: &[(u64, Sense)]| {
            let n = (p1 - p0).cross(p2 - p0).normalized().unwrap();
            let sref = SurfaceRef(surfaces.len());
            surfaces.push(SurfaceDef::plane(p0, n));
            faces.push(Face {
                id: EntityId::new(id),
                surface: sref,
                sense: Sense::Forward,
                loops: vec![Loop {
                    coedges: loop_edges
                        .iter()
                        .map(|&(eid, sense)| Coedge {
                            edge: EntityId::new(eid),
                            sense,
                            pcurve: None,
                        })
                        .collect(),
                    split: None,
                    internal: false,
                }],
                domain: None,
                tolerance: tol,
            });
        };
    // Base (outward normal -Z)
    add_face(
        20,
        pts[0],
        pts[3],
        pts[2],
        &[
            (13, Sense::Reversed),
            (12, Sense::Reversed),
            (11, Sense::Reversed),
            (10, Sense::Reversed),
        ],
    );
    // 4 side triangles
    add_face(
        21,
        pts[0],
        pts[1],
        pts[4],
        &[
            (10, Sense::Forward),
            (15, Sense::Forward),
            (14, Sense::Reversed),
        ],
    );
    add_face(
        22,
        pts[1],
        pts[2],
        pts[4],
        &[
            (11, Sense::Forward),
            (16, Sense::Forward),
            (15, Sense::Reversed),
        ],
    );
    add_face(
        23,
        pts[2],
        pts[3],
        pts[4],
        &[
            (12, Sense::Forward),
            (17, Sense::Forward),
            (16, Sense::Reversed),
        ],
    );
    add_face(
        24,
        pts[3],
        pts[0],
        pts[4],
        &[
            (13, Sense::Forward),
            (14, Sense::Forward),
            (17, Sense::Reversed),
        ],
    );

    let mut pyramid = Body {
        id: EntityId::new(100),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell::new(faces)],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: tol,
    };
    cadio_kernel::pcurve::fill_pcurves(&mut pyramid);
    validate::validate(&pyramid).expect("valid pyramid");

    let blended = fillet_edges(
        &pyramid,
        &[
            EntityId::new(14),
            EntityId::new(15),
            EntityId::new(16),
            EntityId::new(17),
        ],
        0.8,
        tol,
    )
    .expect("4-edge vertex corner patch fillet");
    validate::validate(&blended.body).expect("valid 4-edge corner body");

    let nurbs_count = blended.body.shells[0]
        .faces
        .iter()
        .filter(|f| matches!(blended.body.surface(f.surface), Some(SurfaceDef::Nurbs(_))))
        .count();
    assert_eq!(
        nurbs_count, 8,
        "4 NURBS strips + 4 G1 quad NURBS patches at 4-edge apex"
    );

    let mesh = tessellate::tessellate(&blended.body, blended.body.tolerance).expect("mesh");
    assert!(tessellate::is_closed(&mesh), "4-edge corner mesh is closed");
    let vol_4 = mass::volume(&blended.body);
    assert!(
        vol_4 > 0.0 && vol_4 < 10.0 * 10.0 * 10.0 / 3.0,
        "4-edge corner volume {vol_4} in (0, 333.33)"
    );

    // Verify G1 normal continuity across the 4 quad NURBS corner patches at central vertex P_c
    use cadio_kernel::surface_eval::SurfaceEval;
    let mut pc_normals = Vec::new();
    for f in &blended.body.shells[0].faces {
        if let Some(SurfaceDef::Nurbs(ns)) = blended.body.surface(f.surface) {
            let ([_, _], [_, _]) = ns.domain();
            // Corner patches have P_c at (u=0, v=1)
            let p_uv = SurfaceDef::Nurbs(ns.clone()).eval(0.0, 1.0);
            if p_uv.point.z > 8.5 {
                let mut n = p_uv.normal.normalized().expect("normal");
                if f.sense == Sense::Reversed {
                    n = n * -1.0;
                }
                pc_normals.push(n);
            }
        }
    }
    if pc_normals.len() >= 2 {
        for w in pc_normals.windows(2) {
            assert!(
                w[0].dot(w[1]) > 0.99,
                "G1 normal agreement at P_c: {} vs {}",
                w[0].dot(w[1]),
                0.99
            );
        }
    }
}

#[test]
fn curved_edge_variable_radius_and_chordal_width_fillets() {
    let mut cyl = extrude(
        &Profile::circle(10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("cylinder");
    cyl.sweep = None;

    let top_rim = cyl
        .edges
        .iter()
        .find(|e| {
            matches!(
                cyl.curve(e.curve),
                Some(CurveDef::Circle { centre, .. }) if (centre.z - 5.0).abs() < 1e-6
            )
        })
        .expect("top rim")
        .id;

    let const_r1 = fillet_edges(&cyl, &[top_rim], 1.0, Tolerance::default()).expect("r=1");
    let const_r2 = fillet_edges(&cyl, &[top_rim], 2.0, Tolerance::default()).expect("r=2");
    let vol_r1 = mass::volume(&const_r1.body);
    let vol_r2 = mass::volume(&const_r2.body);

    let var_res = fillet_edges_variable(
        &cyl,
        &[top_rim],
        RadiusLaw::Table(vec![(0.0, 1.0), (0.5, 2.0), (1.0, 1.0)]),
        Tolerance::default(),
    )
    .expect("variable-radius circular rim fillet");
    validate::validate(&var_res.body).expect("valid variable-radius rim");
    // A watertight ribbon can still cut inside the cylinder between
    // interpolation stations. Check both halves of the shared contact.
    for face in &var_res.body.shells[0].faces {
        let surface = var_res.body.surface(face.surface).expect("surface");
        if !matches!(surface, SurfaceDef::Nurbs(_)) {
            continue;
        }
        for c in face.loops.iter().flat_map(|l| &l.coedges) {
            let edge = var_res.body.edge(c.edge).expect("edge");
            let curve = var_res.body.curve(edge.curve).expect("curve");
            let trim = c.pcurve.as_ref().expect("contact trim");
            for i in 0..=1024 {
                let t = f64::from(i) / 1024.;
                let uv = trim.point_at(t);
                let p =
                    cadio_kernel::pcurve::point_at(surface, (uv.x, uv.y)).expect("surface point");
                let gap = p.distance(curve.point_at(t));
                assert!(gap <= edge.tolerance.linear(), "contact gap {gap}");
            }
        }
    }
    let mesh_var = tessellate::tessellate(&var_res.body, var_res.body.tolerance).expect("mesh");
    assert!(
        tessellate::is_closed(&mesh_var),
        "variable-radius mesh is closed"
    );
    let vol_var = mass::volume(&var_res.body);
    assert!(
        vol_var < vol_r1 && vol_var > vol_r2,
        "variable-radius volume {vol_var} must lie strictly between r=2 ({vol_r2}) and r=1 ({vol_r1})"
    );

    let chord_w = 2.0 * std::f64::consts::SQRT_2;
    let chord_res = fillet_edges_chordal(&cyl, &[top_rim], chord_w, Tolerance::default())
        .expect("chordal-width circular rim fillet");
    validate::validate(&chord_res.body).expect("valid chordal-width rim");
    let mesh_chord =
        tessellate::tessellate(&chord_res.body, chord_res.body.tolerance).expect("mesh");
    assert!(
        tessellate::is_closed(&mesh_chord),
        "chordal-width mesh is closed"
    );
    let var_r2 = fillet_edges_variable(
        &cyl,
        &[top_rim],
        RadiusLaw::Constant(2.0),
        Tolerance::default(),
    )
    .expect("var r=2");
    let vol_var_r2 = mass::volume(&var_r2.body);
    let vol_chord = mass::volume(&chord_res.body);
    assert!(
        (vol_chord - vol_var_r2).abs() < 1e-4,
        "chordal-width volume {vol_chord} vs constant r=2.0 NURBS ({vol_var_r2})"
    );
}

#[test]
fn tritangent_three_face_fillet_removes_middle_face_and_closes() {
    // Narrow box 2.0 x 10.0 x 10.0: tritangent between x=-1, x=+1, removing top face z=+5.
    let body = box_body(2.0, 10.0, 10.0);
    let find_plane = |pred: &dyn Fn(Point3, Vector3) -> bool| -> EntityId {
        body.shells[0]
            .faces
            .iter()
            .find(|f| {
                matches!(
                    body.surface(f.surface),
                    Some(SurfaceDef::Plane { origin, normal }) if pred(*origin, *normal)
                )
            })
            .expect("plane face")
            .id
    };
    let face_left = find_plane(&|o, n| (o.x + 1.0).abs() < 1e-6 && n.x.abs() > 0.9);
    let face_right = find_plane(&|o, n| (o.x - 1.0).abs() < 1e-6 && n.x.abs() > 0.9);
    let face_top = find_plane(&|o, n| (o.z - 5.0).abs() < 1e-6 && n.z.abs() > 0.9);

    let tri = fillet_tritangent(&body, face_left, face_right, face_top, Tolerance::default())
        .expect("tritangent fillet");
    validate::validate(&tri.body).expect("valid tritangent topology");
    assert!(
        tri.body.shells[0].faces.iter().all(|f| f.id != face_top),
        "face_c_remove was deleted"
    );
    let mesh = tessellate::tessellate(&tri.body, tri.body.tolerance).expect("mesh");
    assert!(tessellate::is_closed(&mesh), "tritangent mesh is closed");

    let expected_tri_vol = 180.0 + 5.0 * std::f64::consts::PI;
    let actual_tri_vol = mass::volume(&tri.body);
    assert!(
        (actual_tri_vol - expected_tri_vol).abs() < 2e-2,
        "tritangent volume {actual_tri_vol} vs exact {expected_tri_vol}"
    );
    let max_z = mesh
        .iter()
        .flat_map(|t| [t.a, t.b, t.c])
        .map(|p| p.z)
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        (max_z - 5.0).abs() < 1e-2,
        "tritangent full-round crown must reach z = 5.0, got {max_z}"
    );
}

#[test]
fn overflow_keep_edge_parting_trim_and_roll_over() {
    // Narrow box 2.0 x 10.0 x 10.0: fillet top-right edge (x=+1, z=+5) at radius 2.5 (> 2.0 width),
    // with keep-edge at (x=-1, z=+5).
    let body = box_body(2.0, 10.0, 10.0);
    let v_tr0 = corner(&body, 1.0, -5.0, 5.0);
    let v_tr1 = corner(&body, 1.0, 5.0, 5.0);
    let e_blend = edge_between(&body, v_tr0, v_tr1);

    let v_tl0 = corner(&body, -1.0, -5.0, 5.0);
    let v_tl1 = corner(&body, -1.0, 5.0, 5.0);
    let e_keep = edge_between(&body, v_tl0, v_tl1);

    let res_trim = fillet_edges_with_overflow(
        &body,
        &[e_blend],
        &[e_keep],
        2.5,
        OverflowMode::TrimAtKeepEdge,
        Tolerance::default(),
    )
    .expect("SeasonI TrimAtKeepEdge overflow");
    validate::validate(&res_trim.body).expect("valid SeasonI body");
    let mesh_trim = tessellate::tessellate(&res_trim.body, res_trim.body.tolerance).expect("mesh");
    assert!(tessellate::is_closed(&mesh_trim), "SeasonI mesh is closed");
    // Exact integral: 10 * (15 + [0.5*u*sqrt(6.25-u^2) + 3.125*asin(u/2.5)]_{0.5}^{2.5}) = 186.671079
    let expected_trim_vol = 10.0
        * (15.0 + 3.125 * std::f64::consts::FRAC_PI_2
            - (0.25 * 6.0_f64.sqrt() + 3.125 * (0.2_f64).asin()));
    let actual_trim_vol = mass::volume(&res_trim.body);
    assert!(
        (actual_trim_vol - expected_trim_vol).abs() < 1e-2,
        "SeasonI TrimAtKeepEdge volume {actual_trim_vol} vs {expected_trim_vol}"
    );

    let res_roll = fillet_edges_with_overflow(
        &body,
        &[e_blend],
        &[e_keep],
        2.5,
        OverflowMode::RollOverKeepEdge,
        Tolerance::default(),
    )
    .expect("SeasonII RollOverKeepEdge overflow");
    validate::validate(&res_roll.body).expect("valid SeasonII body");
    let mesh_roll = tessellate::tessellate(&res_roll.body, res_roll.body.tolerance).expect("mesh");
    assert!(tessellate::is_closed(&mesh_roll), "SeasonII mesh is closed");
    let expected_roll_vol = 180.0 + 5.0 * std::f64::consts::PI;
    let actual_roll_vol = mass::volume(&res_roll.body);
    assert!(
        (actual_roll_vol - expected_roll_vol).abs() < 2e-2,
        "SeasonII RollOverKeepEdge volume {actual_roll_vol} vs {expected_roll_vol}"
    );
    assert!(
        (actual_trim_vol - actual_roll_vol).abs() > 1.0,
        "SeasonI ({actual_trim_vol}) and SeasonII ({actual_roll_vol}) must differ"
    );
}

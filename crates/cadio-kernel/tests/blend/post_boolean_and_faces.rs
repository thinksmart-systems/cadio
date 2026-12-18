use super::*;

fn face_with<F: Fn(&Body, &cadio_model::Face) -> bool>(body: &Body, pred: F) -> EntityId {
    body.shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .find(|face| pred(body, face))
        .map(|face| face.id)
        .expect("matching face")
}

#[test]
fn post_boolean_boss_on_box_curved_rim_fillet_and_chamfer() {
    let mut plate = extrude(
        &Profile::rectangle(20.0, 20.0),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a plate")
    .translated([0.0, 0.0, -2.0]);
    plate.sweep = None;

    let mut cyl = extrude(
        &Profile::circle(4.0),
        Limit::offset(4.0),
        Limit::offset(4.0),
        Tolerance::default(),
    )
    .expect("a boss cylinder")
    .translated([0.0, 0.0, 2.0]);
    cyl.sweep = None;

    let fused = general_fuse(&plate, &cyl, BooleanOperation::Union, Tolerance::default())
        .expect("Union(Box, Cylinder)");
    assert!(fused.body.sweep.is_none(), "boolean clears sweep");
    validate::validate(&fused.body).expect("fused solid is valid");

    let plate_vol = 20.0 * 20.0 * 4.0;
    let boss_vol = std::f64::consts::PI * 16.0 * 6.0;
    let base_vol = plate_vol + boss_vol;
    assert!(
        (mass::volume(&fused.body) - base_vol).abs() < 1e-4 * base_vol,
        "fused volume {} against {base_vol}",
        mass::volume(&fused.body)
    );

    let boss_rim = rim(&fused.body, 4.0, 0.0);

    // 1. Fillet the concave boss-on-plate rim.
    let filleted = fillet_edges(&fused.body, &[boss_rim], 1.0, Tolerance::default())
        .expect("fillet post-boolean boss rim");
    let twice =
        fillet_edges(&fused.body, &[boss_rim], 1.0, Tolerance::default()).expect("K0 determinism");
    assert_eq!(filleted.body, twice.body, "K0: identical body");
    assert_eq!(filleted.journal, twice.journal, "K0: identical journal");
    validate::validate(&filleted.body).expect("filleted boss rim is valid");
    edges_reference_live_vertices(&filleted.body);
    assert!(filleted.journal.changes().iter().any(|c| matches!(
        c,
        cadio_model::TopologyChange::Deleted { id } if *id == boss_rim
    )));
    assert!(
        filleted
            .journal
            .changes()
            .iter()
            .any(|c| matches!(c, cadio_model::TopologyChange::Created { .. }))
    );

    let expected_fillet = base_vol + rim_removed(4.0, 1.0, true);
    let measured_fillet = mass::volume(&filleted.body);
    assert!(
        (measured_fillet - expected_fillet).abs() < 1e-4 * expected_fillet,
        "fillet volume {measured_fillet} against {expected_fillet}"
    );
    let mesh = tessellate::tessellate(&filleted.body, filleted.body.tolerance).expect("a mesh");
    assert!(
        (tessellate::mesh_volume(&mesh) - expected_fillet).abs() < 1e-2 * expected_fillet,
        "mesh volume {} against {expected_fillet}",
        tessellate::mesh_volume(&mesh)
    );

    // 2. Chamfer the concave boss-on-plate rim (exact Cone).
    let chamfered = chamfer_edges(&fused.body, &[boss_rim], 1.0, Tolerance::default())
        .expect("chamfer post-boolean boss rim");
    validate::validate(&chamfered.body).expect("chamfered boss rim is valid");
    edges_reference_live_vertices(&chamfered.body);
    let cones = chamfered
        .body
        .surfaces
        .iter()
        .filter(|s| matches!(s, SurfaceDef::Cone { .. }))
        .count();
    assert_eq!(cones, 1, "chamfer on circular rim produces a Cone");
    let chamfer_added = std::f64::consts::TAU * (4.0 + 1.0 / 3.0) * 0.5;
    let expected_chamfer = base_vol + chamfer_added;
    let measured_chamfer = mass::volume(&chamfered.body);
    assert!(
        (measured_chamfer - expected_chamfer).abs() < 1e-4 * expected_chamfer,
        "chamfer volume {measured_chamfer} against {expected_chamfer}"
    );
}

#[test]
fn post_boolean_hole_in_plate_curved_rim_fillet_and_chamfer() {
    let plate = boxed(20.0, 20.0, 10.0);
    let cyl = boss(3.0, 12.0);
    let holed = general_fuse(
        &plate,
        &cyl,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("Removal(Box, Cylinder)");
    assert!(holed.body.sweep.is_none());
    validate::validate(&holed.body).expect("holed plate is valid");

    let base_vol = (400.0 - std::f64::consts::PI * 9.0) * 10.0;
    let top_rim = rim(&holed.body, 3.0, 5.0);

    let filleted =
        fillet_edges(&holed.body, &[top_rim], 1.0, Tolerance::default()).expect("fillet hole rim");
    validate::validate(&filleted.body).expect("filleted hole rim is valid");
    let expected_fillet = base_vol - rim_removed(3.0, 1.0, true);
    let measured = mass::volume(&filleted.body);
    assert!(
        (measured - expected_fillet).abs() < 1e-4 * expected_fillet,
        "hole fillet volume {measured} against {expected_fillet}"
    );

    let chamfered = chamfer_edges(&holed.body, &[top_rim], 1.0, Tolerance::default())
        .expect("chamfer hole rim");
    validate::validate(&chamfered.body).expect("chamfered hole rim is valid");
    let chamfer_removed = std::f64::consts::TAU * (3.0 + 1.0 / 3.0) * 0.5;
    let expected_chamfer = base_vol - chamfer_removed;
    let measured_chamfer = mass::volume(&chamfered.body);
    assert!(
        (measured_chamfer - expected_chamfer).abs() < 1e-4 * expected_chamfer,
        "hole chamfer volume {measured_chamfer} against {expected_chamfer}"
    );
}

#[test]
fn fillet_faces_across_plane_plane_oblique_and_plane_cylinder_rings() {
    // 1. Plane-Plane oblique (60-degree equilateral triangle prism, height 10).
    let s = 10.0;
    let h = s * 3.0_f64.sqrt() * 0.5;
    let tri = [
        cadio_model::Point2::new(0.0, 0.0),
        cadio_model::Point2::new(s, 0.0),
        cadio_model::Point2::new(0.5 * s, h),
    ];
    let mut prism = extrude(
        &Profile::polyline(&tri).expect("triangle"),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("triangular prism");
    prism.sweep = None;
    let prism_vol = 0.5 * s * h * 10.0;

    let face_bottom_wall = face_with(
        &prism,
        |b, f| matches!(b.surface(f.surface), Some(SurfaceDef::Plane { normal, .. }) if normal.y.abs() > 0.9),
    );
    let face_slanted_wall = face_with(
        &prism,
        |b, f| matches!(b.surface(f.surface), Some(SurfaceDef::Plane { normal, .. }) if normal.x > 0.5 && normal.y > 0.2),
    );
    let oblique = fillet_faces(
        &prism,
        face_bottom_wall,
        face_slanted_wall,
        1.0,
        Tolerance::default(),
    )
    .expect("oblique plane-plane fillet_faces");
    validate::validate(&oblique.body).expect("oblique fillet is valid");
    let mesh = tessellate::tessellate(&oblique.body, oblique.body.tolerance).expect("mesh");
    assert!(
        tessellate::is_closed(&mesh),
        "oblique fillet mesh is closed"
    );
    // 60-degree corner: interior angle = PI/3, half-angle = PI/6, setback = r / tan(PI/6) = r*sqrt(3).
    // Removed area = r * setback - r^2 * (PI - PI/3) / 2 = r^2 * (sqrt(3) - PI/3).
    let removed_oblique = 10.0 * (3.0_f64.sqrt() - std::f64::consts::PI / 3.0);
    let expected_oblique = prism_vol - removed_oblique;
    assert!(
        (mass::volume(&oblique.body) - expected_oblique).abs() < 1e-4 * expected_oblique,
        "oblique volume {} against {expected_oblique}",
        mass::volume(&oblique.body)
    );

    // 2. Plane-Cylinder convex boss via fillet_faces.
    let cyl = boss(5.0, 10.0);
    let top_plane = face_with(&cyl, |b, f| {
        matches!(
            b.surface(f.surface),
            Some(SurfaceDef::Plane { origin, normal }) if origin.z > 4.0 && normal.z.abs() > 0.9
        )
    });
    let wall = face_with(&cyl, |b, f| {
        matches!(b.surface(f.surface), Some(SurfaceDef::Cylinder { .. }))
    });
    let convex_ring = fillet_faces(&cyl, top_plane, wall, 1.0, Tolerance::default())
        .expect("Plane-Cylinder convex fillet_faces");
    validate::validate(&convex_ring.body).expect("convex ring is valid");
    let expected_convex = std::f64::consts::PI * 25.0 * 10.0 - rim_removed(5.0, 1.0, false);
    assert!(
        (mass::volume(&convex_ring.body) - expected_convex).abs() < 1e-4 * expected_convex,
        "convex ring volume {} against {expected_convex}",
        mass::volume(&convex_ring.body)
    );

    // 3. Plane-Cylinder concave boss-on-plate via fillet_faces.
    let mut plate = extrude(
        &Profile::rectangle(20.0, 20.0),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("plate")
    .translated([0.0, 0.0, -2.0]);
    plate.sweep = None;
    let mut boss_cyl = extrude(
        &Profile::circle(4.0),
        Limit::offset(4.0),
        Limit::offset(4.0),
        Tolerance::default(),
    )
    .expect("boss")
    .translated([0.0, 0.0, 2.0]);
    boss_cyl.sweep = None;
    let fused = general_fuse(
        &plate,
        &boss_cyl,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect("Union");
    let plate_top = face_with(&fused.body, |b, f| {
        matches!(
            b.surface(f.surface),
            Some(SurfaceDef::Plane { origin, normal }) if origin.z.abs() < 1e-6 && normal.z.abs() > 0.9
        )
    });
    let boss_wall = face_with(&fused.body, |b, f| {
        matches!(b.surface(f.surface), Some(SurfaceDef::Cylinder { .. }))
    });
    let concave_ring = fillet_faces(&fused.body, plate_top, boss_wall, 1.0, Tolerance::default())
        .expect("Plane-Cylinder concave fillet_faces");
    validate::validate(&concave_ring.body).expect("concave ring is valid");
    let expected_concave =
        20.0 * 20.0 * 4.0 + std::f64::consts::PI * 16.0 * 6.0 + rim_removed(4.0, 1.0, true);
    assert!(
        (mass::volume(&concave_ring.body) - expected_concave).abs() < 1e-4 * expected_concave,
        "concave ring volume {} against {expected_concave}",
        mass::volume(&concave_ring.body)
    );

    // 4. Typed refusals for fillet_faces.
    let err_same = fillet_faces(
        &prism,
        face_bottom_wall,
        face_bottom_wall,
        1.0,
        Tolerance::default(),
    )
    .unwrap_err();
    assert!(matches!(
        err_same,
        cadio_kernel::KernelError::Degenerate { .. }
    ));

    let err_missing = fillet_faces(
        &prism,
        face_bottom_wall,
        EntityId::new(999_999),
        1.0,
        Tolerance::default(),
    )
    .unwrap_err();
    assert!(matches!(
        err_missing,
        cadio_kernel::KernelError::Degenerate { .. }
    ));

    let box_body = boxed(10.0, 10.0, 10.0);
    let top = face_with(
        &box_body,
        |b, f| matches!(b.surface(f.surface), Some(SurfaceDef::Plane { origin, normal }) if origin.z > 4.0 && normal.z.abs() > 0.9),
    );
    let bottom = face_with(
        &box_body,
        |b, f| matches!(b.surface(f.surface), Some(SurfaceDef::Plane { origin, normal }) if origin.z < -4.0 && normal.z.abs() > 0.9),
    );
    let err_disjoint = fillet_faces(&box_body, top, bottom, 1.0, Tolerance::default()).unwrap_err();
    assert!(matches!(
        err_disjoint,
        cadio_kernel::KernelError::Unsupported { .. }
    ));
}

#[test]
fn mixed_convex_concave_three_edge_corner_chamfer_closes_cleanly() {
    let body = l_bracket();
    let vertical = edge_between(
        &body,
        corner(&body, 0.0, 0.0, -5.0),
        corner(&body, 0.0, 0.0, 5.0),
    );
    let walls = [
        edge_between(
            &body,
            corner(&body, 0.0, 0.0, 5.0),
            corner(&body, -10.0, 0.0, 5.0),
        ),
        edge_between(
            &body,
            corner(&body, 0.0, 0.0, 5.0),
            corner(&body, 0.0, -10.0, 5.0),
        ),
    ];
    let chamfered = chamfer_edges(
        &body,
        &[vertical, walls[0], walls[1]],
        2.0,
        Tolerance::default(),
    )
    .expect("mixed convex/concave 3-edge corner chamfer closes cleanly");
    let twice = chamfer_edges(
        &body,
        &[vertical, walls[0], walls[1]],
        2.0,
        Tolerance::default(),
    )
    .expect("K0");
    assert_eq!(chamfered.body, twice.body, "K0 determinism");
    assert_eq!(chamfered.journal, twice.journal, "K0 journal");
    validate::validate(&chamfered.body).expect("one closed manifold");
    edges_reference_live_vertices(&chamfered.body);
    let mesh = tessellate::tessellate(&chamfered.body, chamfered.body.tolerance).expect("mesh");
    assert!(tessellate::is_closed(&mesh), "mixed chamfer mesh is closed");
    // Volume check: base 3000 + gained along vertical (10 * 2) - removed along 2 convex walls (2 * 10 * 2) + corner adjustment.
    // Let's verify mass::volume agrees with tessellate::mesh_volume to < 1e-4!
    let vol = mass::volume(&chamfered.body);
    let mesh_vol = tessellate::mesh_volume(&mesh);
    assert!(
        (vol - mesh_vol).abs() < 1e-4 * vol,
        "analytic volume {vol} against mesh volume {mesh_vol}"
    );
}

fn tilted_cap_cylinder(radius: f64, tilt_deg: f64) -> (Body, EntityId) {
    use cadio_model::{
        BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, Face, Loop, Sense, Shell,
        SurfaceRef, Vertex,
    };
    use std::f64::consts::TAU;

    let tol = Tolerance::default();
    let tilt = tilt_deg.to_radians();
    let (sin_t, cos_t) = tilt.sin_cos();
    let plane_normal = cadio_model::Vector3::new(0.0, -sin_t, cos_t);
    let plane_origin = Point3::new(0.0, 0.0, 5.0);
    let z_bottom = -5.0;

    // Ellipse on cylinder x^2 + y^2 = r^2 and plane (P - plane_origin).plane_normal = 0:
    // -y * sin_t + (z - 5) * cos_t = 0 => z = 5 + y * tan_t.
    let major = radius / cos_t;
    let minor = radius;
    let x_axis = cadio_model::Vector3::new(0.0, cos_t, sin_t);

    let mut b = Builder::starting_at(1);
    let v_bot = b.id();
    let v_top = b.id();
    let p_bot = Point3::new(radius, 0.0, z_bottom);
    let p_top = Point3::new(radius, 0.0, 5.0);

    let e_bot = b.id();
    let e_top = b.id();
    let e_seam = b.id();

    let c_bot = CurveDef::Circle {
        centre: Point3::new(0.0, 0.0, z_bottom),
        normal: cadio_model::Vector3::new(0.0, 0.0, 1.0),
        radius,
        start: 0.0,
        span: TAU,
    };
    let c_top = CurveDef::Ellipse {
        centre: plane_origin,
        normal: plane_normal,
        x_axis,
        major,
        minor,
        start: -std::f64::consts::FRAC_PI_2,
        span: TAU,
    };
    let c_seam = CurveDef::line(p_bot, p_top);

    let s_bot = SurfaceDef::plane(
        Point3::new(0.0, 0.0, z_bottom),
        cadio_model::Vector3::new(0.0, 0.0, -1.0),
    );
    let s_wall = SurfaceDef::cylinder(
        Point3::new(0.0, 0.0, 0.0),
        cadio_model::Vector3::new(0.0, 0.0, 1.0),
        radius,
    );
    let s_top = SurfaceDef::plane(plane_origin, plane_normal);

    let f_bot = Face {
        id: b.id(),
        surface: SurfaceRef(0),
        sense: Sense::Forward,
        loops: vec![Loop {
            coedges: vec![Coedge {
                edge: e_bot,
                sense: Sense::Reversed,
                pcurve: None,
            }],
            split: None,
            internal: false,
        }],
        domain: None,
        tolerance: tol,
    };
    let f_wall = Face {
        id: b.id(),
        surface: SurfaceRef(1),
        sense: Sense::Forward,
        loops: vec![Loop {
            coedges: vec![
                Coedge {
                    edge: e_bot,
                    sense: Sense::Forward,
                    pcurve: None,
                },
                Coedge {
                    edge: e_seam,
                    sense: Sense::Forward,
                    pcurve: None,
                },
                Coedge {
                    edge: e_top,
                    sense: Sense::Reversed,
                    pcurve: None,
                },
                Coedge {
                    edge: e_seam,
                    sense: Sense::Reversed,
                    pcurve: None,
                },
            ],
            split: None,
            internal: false,
        }],
        domain: Some(Domain::new(0.0, TAU, z_bottom, 5.0 + radius * tilt.tan())),
        tolerance: tol,
    };
    let f_top = Face {
        id: b.id(),
        surface: SurfaceRef(2),
        sense: Sense::Forward,
        loops: vec![Loop {
            coedges: vec![Coedge {
                edge: e_top,
                sense: Sense::Forward,
                pcurve: None,
            }],
            split: None,
            internal: false,
        }],
        domain: None,
        tolerance: tol,
    };

    let mut body = Body {
        id: b.id(),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell::new(vec![f_bot, f_wall, f_top])],
        edges: vec![
            Edge {
                id: e_bot,
                curve: CurveRef(0),
                vertices: [v_bot, v_bot],
                tolerance: tol,
            },
            Edge {
                id: e_top,
                curve: CurveRef(1),
                vertices: [v_top, v_top],
                tolerance: tol,
            },
            Edge {
                id: e_seam,
                curve: CurveRef(2),
                vertices: [v_bot, v_top],
                tolerance: tol,
            },
        ],
        vertices: vec![
            Vertex {
                id: v_bot,
                point: p_bot,
                tolerance: tol,
            },
            Vertex {
                id: v_top,
                point: p_top,
                tolerance: tol,
            },
        ],
        surfaces: vec![s_bot, s_wall, s_top],
        curves: vec![c_bot, c_top, c_seam],
        tolerance: tol,
    };
    cadio_kernel::pcurve::fill_pcurves(&mut body);
    (body, e_top)
}

#[test]
fn tilted_cap_ellipse_rim_fillet_and_chamfer() {
    let (body, edge) = tilted_cap_cylinder(4.0, 20.0);
    validate::validate(&body).expect("tilted-cap cylinder is valid");

    let filleted =
        fillet_edges(&body, &[edge], 0.8, Tolerance::default()).expect("fillet tilted ellipse rim");
    validate::validate(&filleted.body).expect("filleted ellipse rim is valid");
    let nurbs_surface = filleted
        .body
        .surfaces
        .iter()
        .find_map(|s| match s {
            SurfaceDef::Nurbs(nurbs) => Some(nurbs),
            _ => None,
        })
        .expect("tilted-cap fillet uses NurbsSurface");
    let nurbs_face = filleted
        .body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| matches!(filleted.body.surface(f.surface), Some(SurfaceDef::Nurbs(_))))
        .expect("nurbs face");
    let tilt_rad = 20.0_f64.to_radians();
    let plane_n = cadio_model::Vector3::new(0.0, -tilt_rad.sin(), tilt_rad.cos());
    let sign = if nurbs_face.sense == cadio_model::Sense::Forward {
        1.0
    } else {
        -1.0
    };
    for u in [0.0, 0.25, 0.5, 0.75] {
        // v = 0.0: cylinder contact rail -> G1 tangent to cylinder radial normal & |W - C| == 0.8
        let (p_w, _, _) = cadio_kernel::nurbs::evaluate(nurbs_surface, u, 0.0);
        let n_w = cadio_kernel::nurbs::normal(nurbs_surface, u, 0.0).expect("normal at v=0") * sign;
        let cyl_n = cadio_model::Vector3::new(p_w.x, p_w.y, 0.0)
            .normalized()
            .expect("radial");
        assert!(
            n_w.dot(cyl_n) >= 1.0 - 1e-6,
            "G1 cylinder tangency at u={u}: dot={}",
            n_w.dot(cyl_n)
        );
        // v = 1.0: tilted plane contact rail -> G1 tangent to plane normal & |W - Q| check via ball centre
        let (p_q, _, _) = cadio_kernel::nurbs::evaluate(nurbs_surface, u, 1.0);
        let n_q = cadio_kernel::nurbs::normal(nurbs_surface, u, 1.0).expect("normal at v=1") * sign;
        assert!(
            n_q.dot(plane_n) >= 1.0 - 1e-6,
            "G1 plane tangency at u={u}: dot={}",
            n_q.dot(plane_n)
        );
        let c_from_w = p_w + cyl_n * (-0.8);
        let c_from_q = p_q + plane_n * (-0.8);
        assert!(
            c_from_w.distance(c_from_q) <= 1e-6,
            "rolling ball centre agreement at u={u}: {}",
            c_from_w.distance(c_from_q)
        );
    }
    let chamfered = chamfer_edges(&body, &[edge], 0.8, Tolerance::default())
        .expect("chamfer tilted ellipse rim");
    validate::validate(&chamfered.body).expect("chamfered ellipse rim is valid");
    for part in [&filleted.body, &chamfered.body] {
        let volume = mass::volume(part);
        let mesh = tessellate::tessellate(part, part.tolerance).expect("mesh");
        assert!(cadio_kernel::is_closed(&mesh));
        let measured = tessellate::mesh_volume(&mesh);
        assert!(volume < mass::volume(&body));
        assert!(
            (volume - measured).abs() < 1e-2 * volume,
            "{volume} vs {measured}"
        );
        let moved = part
            .rotated_about(cadio_model::Axis::X, 37.)
            .translated([0., 0., 100.]);
        assert!((mass::volume(&moved) - volume).abs() < 1e-7);
    }
}

#[test]
fn all_concave_three_edge_corner_fillet_closes_cleanly() {
    let outer = boxed(20.0, 20.0, 20.0);
    let notch = boxed(10.0, 10.0, 10.0).translated([5.0, 5.0, 5.0]);
    let body = general_fuse(
        &outer,
        &notch,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("box with 3-concave-edge corner notch")
    .body;
    validate::validate(&body).expect("notch solid is valid");

    let at = corner(&body, 0.0, 0.0, 0.0);
    let edges: Vec<EntityId> = [
        corner(&body, 10.0, 0.0, 0.0),
        corner(&body, 0.0, 10.0, 0.0),
        corner(&body, 0.0, 0.0, 10.0),
    ]
    .into_iter()
    .map(|far| edge_between(&body, at, far))
    .collect();
    let blended = fillet_edges(&body, &edges, 2.0, Tolerance::default())
        .expect("all-3-concave 3-edge corner fillet closes cleanly");
    validate::validate(&blended.body).expect("one closed manifold");
    edges_reference_live_vertices(&blended.body);
    let spheres: Vec<_> = blended
        .body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter(|f| {
            matches!(
                blended.body.surface(f.surface),
                Some(SurfaceDef::Sphere { .. })
            )
        })
        .collect();
    assert_eq!(spheres.len(), 1, "one concave spherical octant patch");
    assert_eq!(spheres[0].sense, cadio_model::Sense::Reversed);

    // Base volume: 8000 - 1000 = 7000.
    // All 3 concave strips add 3 * (10 - 2) * 4 * (1 - PI/4); the corner adds 8 * (1 - PI/6).
    let strips = 3.0 * (10.0 - 2.0) * 4.0 * (1.0 - std::f64::consts::PI / 4.0);
    let corner_piece = 8.0 * (1.0 - std::f64::consts::PI / 6.0);
    let expected = 7000.0 + strips + corner_piece;
    let mesh = tessellate::tessellate(&blended.body, blended.body.tolerance).expect("mesh");
    assert!(
        tessellate::is_closed(&mesh),
        "all-concave corner mesh is closed"
    );
    let mesh_vol = tessellate::mesh_volume(&mesh);
    assert!(
        (mesh_vol - expected).abs() < 1e-3 * expected,
        "all-concave corner mesh volume {mesh_vol} against {expected}"
    );

    // Verify mixed convex/concave 3-edge fillet corner also closes cleanly and validates.
    let l = l_bracket();
    let vertical = edge_between(&l, corner(&l, 0.0, 0.0, -5.0), corner(&l, 0.0, 0.0, 5.0));
    let w0 = edge_between(&l, corner(&l, 0.0, 0.0, 5.0), corner(&l, -10.0, 0.0, 5.0));
    let w1 = edge_between(&l, corner(&l, 0.0, 0.0, 5.0), corner(&l, 0.0, -10.0, 5.0));
    let mixed = fillet_edges(&l, &[vertical, w0, w1], 2.0, Tolerance::default())
        .expect("mixed convex/concave 3-edge corner fillet");
    validate::validate(&mixed.body).expect("mixed 3-edge corner is valid");
}

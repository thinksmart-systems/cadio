use super::*;

#[test]
fn a_thickened_spherical_cap_answers_exact_volume_and_closed_mesh() {
    use cadio_kernel::shell::thicken_sheet;
    use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
    use cadio_model::{
        Body, BodyKind, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Sense, Shell,
        SurfaceDef, SurfaceRef, Vector3, Vertex,
    };

    // Spherical cap sheet: R_in = 10, cut at z = 5 (cap height h = 5), thickened outward by t = 2.
    let (r_in, z_cut, thickness): (f64, f64, f64) = (10.0, 5.0, 2.0);
    let r_out = r_in + thickness;
    let rim_r = (r_in * r_in - z_cut * z_cut).sqrt();
    let v0 = EntityId::new(1);
    let e0 = EntityId::new(2);
    let sheet = Body {
        kind: BodyKind::Sheet,
        id: EntityId::new(3),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(4),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![Coedge {
                        pcurve: None,
                        edge: e0,
                        sense: Sense::Forward,
                    }],
                }],
                domain: None,
                tolerance: Tolerance::default(),
            }],
        }],
        edges: vec![Edge {
            id: e0,
            curve: CurveRef(0),
            vertices: [v0, v0],
            tolerance: Tolerance::default(),
        }],
        vertices: vec![Vertex {
            id: v0,
            point: Point3::new(rim_r, 0.0, z_cut),
            tolerance: Tolerance::default(),
        }],
        surfaces: vec![SurfaceDef::Sphere {
            centre: Point3::new(0.0, 0.0, 0.0),
            radius: r_in,
        }],
        curves: vec![CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, z_cut),
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius: rim_r,
            start: CurveDef::angle_of(
                Point3::new(0.0, 0.0, z_cut),
                Vector3::new(0.0, 0.0, 1.0),
                Point3::new(rim_r, 0.0, z_cut),
            ),
            span: std::f64::consts::TAU,
        }],
        tolerance: Tolerance::default(),
    };

    let solid = thicken_sheet(&sheet, thickness, Tolerance::default()).expect("thickened cap");
    let expected_vol =
        (2.0 * std::f64::consts::PI / 3.0) * (1.0 - z_cut / r_in) * (r_out.powi(3) - r_in.powi(3));
    assert_relative(
        mass::volume(&solid),
        expected_vol,
        "thickened spherical cap volume",
    );

    let mesh = tessellate(&solid, Tolerance::default()).expect("thickened cap mesh");
    assert!(is_closed(&mesh), "thickened spherical cap mesh is closed");
    let meshed_vol = mesh_volume(&mesh);
    assert!(
        (meshed_vol - expected_vol).abs() / expected_vol < 1e-2,
        "thickened spherical cap mesh_volume {meshed_vol} vs {expected_vol}"
    );
}

#[test]
fn a_box_with_a_reversed_spherical_cavity_answers_volume_moments_and_mesh() {
    use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};

    // 20 x 20 x 20 box centered at (0, 0, 0) with an off-center spherical cavity at (2, -1, 1), r = 3.
    let mut box_body = extrude(
        &Profile::rectangle(20.0, 20.0),
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("outer box");
    let cavity_centre = Point3::new(2.0, -1.0, 1.0);
    let cavity_r = 3.0;
    let mut cavity = ball(cavity_centre, cavity_r);

    // Offset IDs so the cavity shell merges cleanly into box_body as a second shell with Reversed faces.
    let surf_offset = box_body.surfaces.len();
    let curve_offset = box_body.curves.len();
    box_body.surfaces.append(&mut cavity.surfaces);
    box_body.curves.append(&mut cavity.curves);
    for v in &mut cavity.vertices {
        v.id = cadio_model::EntityId::new(v.id.value() + 10_000);
    }
    for e in &mut cavity.edges {
        e.id = cadio_model::EntityId::new(e.id.value() + 10_000);
        e.curve = cadio_model::CurveRef(e.curve.0 + curve_offset);
        e.vertices = [
            cadio_model::EntityId::new(e.vertices[0].value() + 10_000),
            cadio_model::EntityId::new(e.vertices[1].value() + 10_000),
        ];
    }
    for face in &mut cavity.shells[0].faces {
        face.id = cadio_model::EntityId::new(face.id.value() + 10_000);
        face.surface = cadio_model::SurfaceRef(face.surface.0 + surf_offset);
        face.sense = cadio_model::Sense::Reversed;
        for loop_ in &mut face.loops {
            for coedge in &mut loop_.coedges {
                coedge.edge = cadio_model::EntityId::new(coedge.edge.value() + 10_000);
                coedge.sense = match coedge.sense {
                    cadio_model::Sense::Forward => cadio_model::Sense::Reversed,
                    cadio_model::Sense::Reversed => cadio_model::Sense::Forward,
                };
            }
        }
    }
    box_body.vertices.extend(cavity.vertices);
    box_body.edges.extend(cavity.edges);
    box_body.shells.push(cavity.shells.remove(0));

    let v_box = 20.0 * 20.0 * 20.0;
    let v_sphere = 4.0 / 3.0 * std::f64::consts::PI * cavity_r.powi(3);
    let expected_vol = v_box - v_sphere;
    assert_relative(
        mass::volume(&box_body),
        expected_vol,
        "Box \\ Sphere volume",
    );

    let moments = mass::moments(&box_body).expect("Box \\ Sphere moments");
    let expected_centroid = Point3::new(
        -v_sphere * cavity_centre.x / expected_vol,
        -v_sphere * cavity_centre.y / expected_vol,
        -v_sphere * cavity_centre.z / expected_vol,
    );
    assert!(
        moments.centroid.distance(expected_centroid) < 1e-3,
        "Box \\ Sphere centroid {:?} vs {:?}",
        moments.centroid,
        expected_centroid
    );
    let i_box_origin = v_box * (20.0 * 20.0 + 20.0 * 20.0) / 12.0;
    let i_sphere_self = 2.0 / 5.0 * v_sphere * cavity_r * cavity_r;
    let expected_ixx_origin = i_box_origin
        - (i_sphere_self + v_sphere * (cavity_centre.y.powi(2) + cavity_centre.z.powi(2)));
    let expected_ixx = expected_ixx_origin
        - expected_vol * (expected_centroid.y.powi(2) + expected_centroid.z.powi(2));
    assert!(
        (moments.inertia[0][0] - expected_ixx).abs() / expected_ixx < 1e-3,
        "Box \\ Sphere Ixx {} vs {expected_ixx}",
        moments.inertia[0][0]
    );

    let mesh = tessellate(&box_body, Tolerance::default()).expect("Box \\ Sphere mesh");
    assert!(is_closed(&mesh), "Box \\ Sphere mesh is closed");
    let meshed_vol = mesh_volume(&mesh);
    assert!(
        (meshed_vol - expected_vol).abs() / expected_vol < 1e-3,
        "Box \\ Sphere mesh volume {meshed_vol} vs {expected_vol}"
    );
}

#[test]
fn partial_torus_and_reversed_toroidal_fillet_match_closed_form() {
    use cadio_kernel::blend;
    use cadio_model::{
        Body, BodyKind, Domain, EntityId, Face, Profile, Sense, Shell, SurfaceDef, SurfaceRef,
        Vector3,
    };

    // 1. Off-origin partial torus patch [u0, u1] x [v0, v1] checked against numerical convergence
    // and exact Pappus / analytical formulas.
    let centre = Point3::new(3.0, -4.0, 7.0);
    let axis = Vector3::new(1.0, -2.0, 2.0).normalized().unwrap();
    let (major, minor) = (6.0, 2.0);
    let (u0, u1) = (0.3, 2.1);
    let (v0, v1) = (-0.4, 1.2);
    let patch_body = Body {
        id: EntityId::new(1),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(2),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![],
                domain: Some(Domain::new(u0, u1, v0, v1)),
                tolerance: Tolerance::default(),
            }],
        }],
        edges: vec![],
        vertices: vec![],
        surfaces: vec![SurfaceDef::torus(centre, axis, major, minor)],
        curves: vec![],
        tolerance: Tolerance::default(),
    };
    let expected_area = (u1 - u0) * minor * (major * (v1 - v0) + minor * (v1.sin() - v0.sin()));
    assert_relative(mass::area(&patch_body), expected_area, "partial torus area");

    // A full-turn partial-v toroidal ring (u in [0, TAU], v in [-PI/2, PI/2]) encloses a closed
    // outer-half-torus region when capped by two discs at R: check volume term via a closed solid
    // cylinder-rim fillet (convex rim) and a reversed toroidal hole-rim fillet (concave rim).
    let mut cyl = extrude(
        &Profile::circle(5.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("cylinder");
    cyl.sweep = None;
    let top_rim = cyl
        .edges
        .iter()
        .find(|edge| {
            matches!(
                cyl.curve(edge.curve),
                Some(cadio_model::CurveDef::Circle { centre, .. }) if centre.z > 0.0
            )
        })
        .map(|edge| edge.id)
        .expect("top rim");
    let filleted = blend::fillet_edges(&cyl, &[top_rim], 2.0, Tolerance::default())
        .expect("convex cylinder rim fillet")
        .body;
    // Exact analytical values for r_cyl=5, h=10, r_fillet=2:
    // V = pi * 5^2 * 10 - [pi * r^2 * (2*5 - 2*r) ... wait: Pappus removes (4 - pi)/2 * r^2 * (2*pi*(5 - r) + ...) ]
    assert_relative(
        mass::volume(&filleted),
        760.8399857094801,
        "fillet-cylinder-rim-r2 volume",
    );
    assert_relative(
        mass::area(&filleted),
        442.4919301438016,
        "fillet-cylinder-rim-r2 area",
    );

    // 2. Reversed toroidal fillet (concave hole rim): plate with r=5 through-hole, fillet top hole rim r=2.
    // Built as a cylinder-wall-inside-plate via boolean cut, then fillet the top circular hole edge.
    let plate = extrude(
        &Profile::rectangle(30.0, 30.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("plate");
    let hole_tool = extrude(
        &Profile::circle(5.0),
        Limit::offset(6.0),
        Limit::offset(6.0),
        Tolerance::default(),
    )
    .expect("hole tool");
    let mut holed = cadio_kernel::boolean::cut(&plate, &hole_tool).expect("plate with hole");
    holed.sweep = None;
    let hole_top_rim = holed
        .edges
        .iter()
        .find(|edge| {
            matches!(
                holed.curve(edge.curve),
                Some(cadio_model::CurveDef::Circle { centre, radius, .. })
                    if (centre.z - 5.0).abs() < 1e-6 && (*radius - 5.0).abs() < 1e-6
            )
        })
        .map(|edge| edge.id)
        .expect("hole top rim");
    let hole_filleted = blend::fillet_edges(&holed, &[hole_top_rim], 2.0, Tolerance::default())
        .expect("concave hole rim fillet")
        .body;
    // Volume of plate (30*30*10 = 9000) minus hole (pi*25*10) MINUS removed torus-quarter material at hole rim:
    // Flaring the hole rim from radius `a` to `a + r` removes `int_0^r pi*((a + r - sqrt(r^2 - y^2))^2 - a^2) dy`.
    let r = 2.0_f64;
    let a = 5.0_f64;
    let pi = std::f64::consts::PI;
    let removed_vol = pi
        * ((2.0 * a * r + r * r) * r - 2.0 * (a + r) * (pi / 4.0 * r * r)
            + (2.0 / 3.0) * r.powi(3));
    let expected_hole_vol = 9000.0 - pi * a * a * 10.0 - removed_vol;
    // Area: top face loses pi*((a+r)^2 - a^2), hole wall loses 2*pi*a*r, torus adds 2*pi*r*((a+r)*pi/2 - r)
    let expected_hole_area = 2.0 * 900.0 + 4.0 * 300.0 - pi * ((a + r).powi(2) + a * a)
        + 2.0 * pi * a * (10.0 - r)
        + 2.0 * pi * r * ((a + r) * pi * 0.5 - r);
    assert_relative(
        mass::volume(&hole_filleted),
        expected_hole_vol,
        "reversed toroidal hole-rim fillet volume",
    );
    assert_relative(
        mass::area(&hole_filleted),
        expected_hole_area,
        "reversed toroidal hole-rim fillet area",
    );
}

#[test]
fn loop_trimmed_torus_with_pcurve_and_hole_matches_closed_form() {
    use cadio_model::{
        Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, PCurve,
        Point2, Sense, Shell, SurfaceDef, SurfaceRef, Vector3, Vertex,
    };

    // A torus patch [0.2, 1.8] x [-0.5, 0.9] with a rectangular outer PCurve loop and an
    // internal circular hole in (u, v) of radius 0.25 centred at (1.0, 0.2).
    // Compare Green's-theorem integration against a 2D Gauss-Legendre reference over the same
    // (u, v) region (area = patch - hole, volume_term = patch - hole).
    let centre = Point3::new(1.5, -2.0, 3.0);
    let axis = Vector3::new(0.0, 1.0, 1.0).normalized().unwrap();
    let (major, minor) = (5.0, 1.5);
    let (u0, u1) = (0.2, 1.8);
    let (v0, v1) = (-0.5, 0.9);
    let (hc_u, hc_v, hr) = (1.0, 0.2, 0.25);

    let outer_pts = [
        Point2::new(u0, v0),
        Point2::new(u1, v0),
        Point2::new(u1, v1),
        Point2::new(u0, v1),
    ];
    let mut edges = Vec::new();
    let mut outer_coedges = Vec::new();
    for i in 0..4 {
        let eid = EntityId::new(10 + i as u64);
        edges.push(Edge {
            id: eid,
            curve: CurveRef(0),
            vertices: [EntityId::new(100), EntityId::new(100)],
            tolerance: Tolerance::default(),
        });
        outer_coedges.push(Coedge {
            edge: eid,
            sense: Sense::Forward,
            pcurve: Some(PCurve::Line2 {
                from: outer_pts[i],
                to: outer_pts[(i + 1) % 4],
            }),
        });
    }
    let hole_eid = EntityId::new(20);
    edges.push(Edge {
        id: hole_eid,
        curve: CurveRef(0),
        vertices: [EntityId::new(100), EntityId::new(100)],
        tolerance: Tolerance::default(),
    });
    let hole_loop = Loop {
        internal: true,
        split: None,
        coedges: vec![Coedge {
            edge: hole_eid,
            sense: Sense::Forward,
            pcurve: Some(PCurve::Circle2 {
                centre: Point2::new(hc_u, hc_v),
                radius: hr,
                start: 0.0,
                span: -std::f64::consts::TAU,
            }),
        }],
    };
    let surface = SurfaceDef::torus(centre, axis, major, minor);
    let body = Body {
        id: EntityId::new(1),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(2),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop::outer(outer_coedges), hole_loop],
                domain: Some(Domain::new(u0, u1, v0, v1)),
                tolerance: Tolerance::default(),
            }],
        }],
        edges,
        vertices: vec![Vertex {
            id: EntityId::new(100),
            point: centre,
            tolerance: Tolerance::default(),
        }],
        surfaces: vec![surface.clone()],
        curves: vec![CurveDef::circle(centre, axis, major + minor)],
        tolerance: Tolerance::default(),
    };

    // Reference: box integral minus polar integral over the disk (hc_u + rho*cos(t), hc_v + rho*sin(t)).
    let box_area = (u1 - u0) * minor * (major * (v1 - v0) + minor * (v1.sin() - v0.sin()));
    // Polar midpoint/Simpson reference for the circular hole in (u, v):
    let mut hole_area = 0.0;
    let nr = 128;
    let nt = 256;
    let dr = hr / nr as f64;
    let dt = std::f64::consts::TAU / nt as f64;
    for ir in 0..nr {
        let rho = (ir as f64 + 0.5) * dr;
        for it in 0..nt {
            let theta = (it as f64 + 0.5) * dt;
            let v = hc_v + rho * theta.sin();
            hole_area += minor * (major + minor * v.cos()) * rho * dr * dt;
        }
    }
    let expected_area = box_area - hole_area;
    let measured_area = mass::area(&body);
    assert!(
        (measured_area - expected_area).abs() / expected_area < 1e-5,
        "loop-trimmed torus area {measured_area} vs {expected_area}"
    );

    // Also test a pure triangular PCurve loop (area = half of the box when diagonal splits it?
    // Not exact half because cos(v) varies, so check that two complementary triangles sum to box_area
    // and box_volume to < 1e-13!).
    let make_tri = |p0: Point2, p1: Point2, p2: Point2| {
        let tri_pts = [p0, p1, p2];
        let mut t_edges = Vec::new();
        let mut t_coedges = Vec::new();
        for i in 0..3 {
            let eid = EntityId::new(30 + i as u64);
            t_edges.push(Edge {
                id: eid,
                curve: CurveRef(0),
                vertices: [EntityId::new(100), EntityId::new(100)],
                tolerance: Tolerance::default(),
            });
            t_coedges.push(Coedge {
                edge: eid,
                sense: Sense::Forward,
                pcurve: Some(PCurve::Line2 {
                    from: tri_pts[i],
                    to: tri_pts[(i + 1) % 3],
                }),
            });
        }
        Body {
            id: EntityId::new(1),
            kind: BodyKind::Sheet,
            sweep: None,
            shells: vec![Shell {
                boundary: None,
                faces: vec![Face {
                    id: EntityId::new(2),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop::outer(t_coedges)],
                    domain: Some(Domain::new(u0, u1, v0, v1)),
                    tolerance: Tolerance::default(),
                }],
            }],
            edges: t_edges,
            vertices: vec![Vertex {
                id: EntityId::new(100),
                point: centre,
                tolerance: Tolerance::default(),
            }],
            surfaces: vec![surface.clone()],
            curves: vec![CurveDef::circle(centre, axis, major + minor)],
            tolerance: Tolerance::default(),
        }
    };
    let tri_a = make_tri(outer_pts[0], outer_pts[1], outer_pts[2]);
    let tri_b = make_tri(outer_pts[0], outer_pts[2], outer_pts[3]);
    let sum_area = mass::area(&tri_a) + mass::area(&tri_b);
    let sum_vol = mass::volume(&tri_a) + mass::volume(&tri_b);
    let box_only = Body {
        id: EntityId::new(1),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(2),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![],
                domain: Some(Domain::new(u0, u1, v0, v1)),
                tolerance: Tolerance::default(),
            }],
        }],
        edges: vec![],
        vertices: vec![],
        surfaces: vec![surface],
        curves: vec![],
        tolerance: Tolerance::default(),
    };
    assert!(
        (sum_area - box_area).abs() / box_area < 1e-13,
        "two complementary torus triangles sum area {sum_area} vs {box_area}"
    );
    let box_vol = mass::volume(&box_only);
    assert!(
        (sum_vol - box_vol).abs() / box_vol.abs() < 1e-13,
        "two complementary torus triangles sum vol {sum_vol} vs {box_vol}"
    );

    // Periodic torus band u in [0, TAU], v in [PI/4, PI/2] with an internal circular hole:
    // Both rims wrap +-TAU in u (and v > 0 on both rims), so periodic outer rim loops must be
    // summed together before orienting, then the internal hole subtracted.
    let band_v0 = std::f64::consts::FRAC_PI_4;
    let band_v1 = std::f64::consts::FRAC_PI_2;
    let band_tau = std::f64::consts::TAU;
    let hole_c_u = 1.2;
    let hole_c_v = 0.5 * (band_v0 + band_v1);
    let hole_r = 0.15;

    let rim0_eid = EntityId::new(40);
    let rim1_eid = EntityId::new(41);
    let band_hole_eid = EntityId::new(42);
    let band_edges = vec![
        Edge {
            id: rim0_eid,
            curve: CurveRef(0),
            vertices: [EntityId::new(100), EntityId::new(100)],
            tolerance: Tolerance::default(),
        },
        Edge {
            id: rim1_eid,
            curve: CurveRef(0),
            vertices: [EntityId::new(100), EntityId::new(100)],
            tolerance: Tolerance::default(),
        },
        Edge {
            id: band_hole_eid,
            curve: CurveRef(0),
            vertices: [EntityId::new(100), EntityId::new(100)],
            tolerance: Tolerance::default(),
        },
    ];
    let band_with_hole = Body {
        id: EntityId::new(1),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(2),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![
                    Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            edge: rim0_eid,
                            sense: Sense::Forward,
                            pcurve: Some(PCurve::Line2 {
                                from: Point2::new(0.0, band_v0),
                                to: Point2::new(band_tau, band_v0),
                            }),
                        }],
                    },
                    Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            edge: rim1_eid,
                            sense: Sense::Forward,
                            pcurve: Some(PCurve::Line2 {
                                from: Point2::new(band_tau, band_v1),
                                to: Point2::new(0.0, band_v1),
                            }),
                        }],
                    },
                    Loop {
                        internal: true,
                        split: None,
                        coedges: vec![Coedge {
                            edge: band_hole_eid,
                            sense: Sense::Forward,
                            pcurve: Some(PCurve::Circle2 {
                                centre: Point2::new(hole_c_u, hole_c_v),
                                radius: hole_r,
                                start: 0.0,
                                span: band_tau,
                            }),
                        }],
                    },
                ],
                domain: Some(Domain::new(0.0, band_tau, band_v0, band_v1)),
                tolerance: Tolerance::default(),
            }],
        }],
        edges: band_edges,
        vertices: vec![Vertex {
            id: EntityId::new(100),
            point: centre,
            tolerance: Tolerance::default(),
        }],
        surfaces: vec![SurfaceDef::torus(centre, axis, major, minor)],
        curves: vec![CurveDef::circle(centre, axis, major + minor)],
        tolerance: Tolerance::default(),
    };
    let band_only = Body {
        id: EntityId::new(1),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(2),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![],
                domain: Some(Domain::new(0.0, band_tau, band_v0, band_v1)),
                tolerance: Tolerance::default(),
            }],
        }],
        edges: vec![],
        vertices: vec![],
        surfaces: vec![SurfaceDef::torus(centre, axis, major, minor)],
        curves: vec![],
        tolerance: Tolerance::default(),
    };
    let disk_only = Body {
        id: EntityId::new(1),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(2),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![Coedge {
                        edge: band_hole_eid,
                        sense: Sense::Forward,
                        pcurve: Some(PCurve::Circle2 {
                            centre: Point2::new(hole_c_u, hole_c_v),
                            radius: hole_r,
                            start: 0.0,
                            span: band_tau,
                        }),
                    }],
                }],
                domain: Some(Domain::new(0.0, band_tau, band_v0, band_v1)),
                tolerance: Tolerance::default(),
            }],
        }],
        edges: vec![Edge {
            id: band_hole_eid,
            curve: CurveRef(0),
            vertices: [EntityId::new(100), EntityId::new(100)],
            tolerance: Tolerance::default(),
        }],
        vertices: vec![Vertex {
            id: EntityId::new(100),
            point: centre,
            tolerance: Tolerance::default(),
        }],
        surfaces: vec![SurfaceDef::torus(centre, axis, major, minor)],
        curves: vec![CurveDef::circle(centre, axis, major + minor)],
        tolerance: Tolerance::default(),
    };
    let expected_band_area = mass::area(&band_only) - mass::area(&disk_only);
    let expected_band_vol = mass::volume(&band_only) - mass::volume(&disk_only);
    assert_relative(
        mass::area(&band_with_hole),
        expected_band_area,
        "periodic torus band with hole area",
    );
    assert_relative(
        mass::volume(&band_with_hole),
        expected_band_vol,
        "periodic torus band with hole volume",
    );
}

//! Synthetic kernel regression tests for the geometric and hot-path invariants hardened during
//! the 100-case open-hardware STEP expansion (`H55`–`H100`).
//!
//! Covers:
//! 1. Exact Green's-theorem `SurfaceDef::Revolution` volume integrals (off-origin partial turn
//!    with parabolic NURBS generator, verified against analytic closed form) + 4-view HLR.
//! 2. Lemon-torus (`major_radius <= 0, major_radius + minor_radius > 0`) polar-cap volume
//!    integration for off-origin half-domes (`(-periodic_c_dot_rho_du) * j1` pole-closure term).
//! 3. `BREP_WITH_VOIDS` outer-shell blend clearance certifying cavities containing partial
//!    circular arcs via exact trigonometric arc AABBs (`curve_conservative_bounds`).
//! 4. Analytic `classify_point` ray parity (`Plane`/`Cylinder`) and `validate::distance_to_curve`
//!    coarse-to-fine accuracy on NURBS curves.
//! 5. Strict 2-manifold flat-`Vec` `tessellate::is_closed` checks (watertight, open, 4-use pinch).

#![allow(clippy::expect_used, reason = "kernel regression test assertions")]

use std::f64::consts::PI;

use cadio_kernel::blend::fillet_edges;
use cadio_kernel::capability::Limit;
use cadio_kernel::classify::{PointLocation, PreparedRayFace, classify_point};
use cadio_kernel::extrude::{extrude, extrude_on};
use cadio_kernel::hlr::{
    ProjectedCurve2D, ProjectedEdgeKind, ProjectionView, orthographic_sheet, project_body,
};
use cadio_kernel::mass;
use cadio_kernel::pcurve;
use cadio_kernel::tessellate::{Triangle, is_closed, tessellate};
use cadio_kernel::validate::{distance_to_curve, validate};
use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, NurbsCurve,
    NurbsSurface, Plane, Point2, Point3, Profile, Segment, Sense, Shell, SolidBoundary, SurfaceDef,
    SurfaceRef, Tolerance, Turn, Vector3, Vertex,
};

fn id(v: u64) -> EntityId {
    EntityId::new(v)
}

fn vertex(v: u64, point: Point3) -> Vertex {
    Vertex {
        id: id(v),
        point,
        tolerance: Tolerance::default(),
    }
}

fn edge(v: u64, curve: usize, endpoints: [u64; 2]) -> Edge {
    Edge {
        id: id(v),
        curve: CurveRef(curve),
        vertices: [id(endpoints[0]), id(endpoints[1])],
        tolerance: Tolerance::default(),
    }
}

/// Build an exact `CurveDef::Circle` arc passing from `start_pt` to `end_pt` with signed sweep
/// `span` around `centre` and `normal`, using `CurveDef::basis(normal)` for the exact start angle.
fn circle_arc(centre: Point3, normal: Vector3, start_pt: Point3, span: f64) -> CurveDef {
    let n = normal.normalized().expect("unit normal");
    let (e1, e2) = CurveDef::basis(n);
    let rel = start_pt - centre;
    let radius = rel.length();
    let start = rel.dot(e2).atan2(rel.dot(e1));
    CurveDef::Circle {
        centre,
        normal: n,
        radius,
        start,
        span,
    }
}

/// Build an off-origin partial-turn (`sweep_angle` in `(0, PI]`) solid bounded on the outside by a
/// `SurfaceDef::Revolution` with a parabolic NURBS generator `r(t) = 4 + 2t - t^2, z(t) = 6t`,
/// inside by a cylinder `r = 2`, capped by bottom/top annular planes and two meridian end planes.
fn make_parabolic_revolution_sector(axis_origin: Point3, sweep_angle: f64) -> Body {
    let r_in = 2.0;
    let r0 = 4.0;
    let r1 = 5.0;
    let h = 6.0;
    let z_dir = Vector3::new(0.0, 0.0, 1.0);
    let (e1, e2) = CurveDef::basis(z_dir);
    let (s, c) = sweep_angle.sin_cos();

    let pt = |r: f64, cos_a: f64, sin_a: f64, z: f64| {
        axis_origin + (e1 * cos_a + e2 * sin_a) * r + z_dir * z
    };
    let gen_at = |cos_a: f64, sin_a: f64| {
        CurveDef::Nurbs(
            NurbsCurve::new(
                2,
                vec![
                    pt(4.0, cos_a, sin_a, 0.0),
                    pt(5.0, cos_a, sin_a, 3.0),
                    pt(5.0, cos_a, sin_a, 6.0),
                ],
                vec![1.0, 1.0, 1.0],
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .expect("valid parabolic generator"),
        )
    };
    let generator_0 = gen_at(1.0, 0.0);
    let generator_1 = gen_at(c, s);

    let v1 = pt(r_in, 1.0, 0.0, 0.0);
    let v2 = pt(r0, 1.0, 0.0, 0.0);
    let v3 = pt(r1, 1.0, 0.0, h);
    let v4 = pt(r_in, 1.0, 0.0, h);
    let v5 = pt(r_in, c, s, 0.0);
    let v6 = pt(r0, c, s, 0.0);
    let v7 = pt(r1, c, s, h);
    let v8 = pt(r_in, c, s, h);
    let vertices = vec![
        vertex(1, v1),
        vertex(2, v2),
        vertex(3, v3),
        vertex(4, v4),
        vertex(5, v5),
        vertex(6, v6),
        vertex(7, v7),
        vertex(8, v8),
    ];

    let curves = vec![
        CurveDef::line(v1, v2),
        generator_0.clone(),
        CurveDef::line(v3, v4),
        CurveDef::line(v4, v1),
        CurveDef::line(v5, v6),
        generator_1,
        CurveDef::line(v7, v8),
        CurveDef::line(v8, v5),
        circle_arc(axis_origin, z_dir, v1, sweep_angle),
        circle_arc(axis_origin, z_dir, v2, sweep_angle),
        circle_arc(axis_origin + z_dir * h, z_dir, v3, sweep_angle),
        circle_arc(axis_origin + z_dir * h, z_dir, v4, sweep_angle),
    ];
    let edges = vec![
        edge(10, 0, [1, 2]),
        edge(11, 1, [2, 3]),
        edge(12, 2, [3, 4]),
        edge(13, 3, [4, 1]),
        edge(14, 4, [5, 6]),
        edge(15, 5, [6, 7]),
        edge(16, 6, [7, 8]),
        edge(17, 7, [8, 5]),
        edge(18, 8, [1, 5]),
        edge(19, 9, [2, 6]),
        edge(20, 10, [3, 7]),
        edge(21, 11, [4, 8]),
    ];
    let start_meridian_n = e2 * -1.0;
    let end_meridian_n = e1 * -s + e2 * c;
    let surfaces = vec![
        SurfaceDef::Revolution {
            axis_origin,
            axis_dir: z_dir,
            generator: Box::new(generator_0),
        },
        SurfaceDef::Cylinder {
            origin: axis_origin,
            axis: z_dir,
            radius: r_in,
        },
        SurfaceDef::Plane {
            origin: axis_origin,
            normal: z_dir * -1.0,
        },
        SurfaceDef::Plane {
            origin: axis_origin + z_dir * h,
            normal: z_dir,
        },
        SurfaceDef::Plane {
            origin: axis_origin,
            normal: start_meridian_n,
        },
        SurfaceDef::Plane {
            origin: axis_origin,
            normal: end_meridian_n,
        },
    ];
    let co = |e, sense| Coedge {
        edge: id(e),
        sense,
        pcurve: None,
    };
    let face = |fid, surf, sense, coedges| Face {
        id: id(fid),
        surface: SurfaceRef(surf),
        sense,
        domain: None,
        loops: vec![Loop {
            internal: false,
            split: None,
            coedges,
        }],
        tolerance: Tolerance::default(),
    };
    let faces = vec![
        // Outer revolution: outward normal points away from axis (`du x dv` = `e_theta x (dr*e_r + dz*e_z)` = `+dz*e_r - dr*e_z`, outward!).
        face(
            30,
            0,
            Sense::Forward,
            vec![
                co(19, Sense::Forward),
                co(15, Sense::Forward),
                co(20, Sense::Reversed),
                co(11, Sense::Reversed),
            ],
        ),
        face(
            31,
            1,
            Sense::Reversed,
            vec![
                co(13, Sense::Reversed),
                co(21, Sense::Forward),
                co(17, Sense::Forward),
                co(18, Sense::Reversed),
            ],
        ),
        face(
            32,
            2,
            Sense::Forward,
            vec![
                co(18, Sense::Forward),
                co(14, Sense::Forward),
                co(19, Sense::Reversed),
                co(10, Sense::Reversed),
            ],
        ),
        face(
            33,
            3,
            Sense::Forward,
            vec![
                co(12, Sense::Reversed),
                co(20, Sense::Forward),
                co(16, Sense::Forward),
                co(21, Sense::Reversed),
            ],
        ),
        face(
            34,
            4,
            Sense::Forward,
            vec![
                co(10, Sense::Forward),
                co(11, Sense::Forward),
                co(12, Sense::Forward),
                co(13, Sense::Forward),
            ],
        ),
        face(
            35,
            5,
            Sense::Forward,
            vec![
                co(17, Sense::Reversed),
                co(16, Sense::Reversed),
                co(15, Sense::Reversed),
                co(14, Sense::Reversed),
            ],
        ),
    ];
    let mut body = Body {
        kind: BodyKind::Solid,
        id: id(200),
        sweep: None,
        shells: vec![Shell::new(faces)],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: Tolerance::default(),
    };
    pcurve::fill_pcurves(&mut body);
    body
}

#[test]
fn revolution_surface_mass_matches_analytic_closed_form_off_origin() {
    // Full-turn volume: PI * ∫_0^1 (4 + 2t - t^2)^2 * 6 dt - PI * 2^2 * 6 = (656/5 - 24) * PI.
    let v_full = (656.0 / 5.0 - 24.0) * PI;
    let sweep = 2.0 * PI / 3.0;
    let expected = v_full / 3.0;

    let at_origin = make_parabolic_revolution_sector(Point3::new(0.0, 0.0, 0.0), sweep);
    let shifted = make_parabolic_revolution_sector(Point3::new(15.0, -20.0, 7.0), sweep);
    validate(&at_origin).expect("origin revolution sector validates");
    validate(&shifted).expect("shifted revolution sector validates");

    let v0 = mass::try_volume(&at_origin).expect("origin revolution volume");
    let v1 = mass::try_volume(&shifted).expect("shifted revolution volume");
    assert!(
        (v0 - expected).abs() / expected <= 1e-6,
        "origin revolution volume {v0} vs exact {expected}"
    );
    assert!(
        (v1 - v0).abs() / v0 <= 1e-10,
        "revolution volume must be translation invariant: origin={v0} vs shifted={v1}"
    );

    let sheet = orthographic_sheet(&[("rev", &shifted)], Tolerance::default());
    assert!(!sheet.front.is_empty() && !sheet.top.is_empty() && !sheet.right.is_empty());
}

/// Build a closed paraboloid dome solid bounded by a singly-bounded `SurfaceDef::Revolution` cap
/// (whose only physical loop is the circular equator rim `z = 0`, closing at the apex pole on the
/// revolution axis) and a flat circular base plane `z = 0`.
///
/// When `pole_at_upper` is `true`, the generator runs from equator (`v = 0`) to pole (`v = 1`)
/// with `Sense::Forward`; when `false`, the generator runs from pole (`v = 0`) to equator (`v = 1`)
/// with `Sense::Reversed`.
fn make_singly_bounded_revolution_dome(
    axis_origin: Point3,
    radius: f64,
    height: f64,
    pole_at_upper: bool,
) -> Body {
    let z_dir = Vector3::new(0.0, 0.0, 1.0);
    let (e1, _) = CurveDef::basis(z_dir);
    let p_eq = axis_origin + e1 * radius;
    let p_pole = axis_origin + z_dir * height;
    // Quadratic Bezier r(s) = R*(1-s), z(s) = H*(1 - (1-s)^2) has exact paraboloid profile
    // z = H*(1 - (r/R)^2) whose enclosed volume is (1/2) * PI * R^2 * H!
    let (ctrl, rev_sense) = if pole_at_upper {
        (
            vec![
                p_eq,
                axis_origin + e1 * (0.5 * radius) + z_dir * height,
                p_pole,
            ],
            Sense::Forward,
        )
    } else {
        (
            vec![
                p_pole,
                axis_origin + e1 * (0.5 * radius) + z_dir * height,
                p_eq,
            ],
            Sense::Reversed,
        )
    };
    let generator = CurveDef::Nurbs(
        NurbsCurve::new(
            2,
            ctrl,
            vec![1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .expect("valid paraboloid generator"),
    );
    let equator = circle_arc(axis_origin, z_dir, p_eq, 2.0 * PI);
    let vertices = vec![vertex(1, p_eq)];
    let curves = vec![equator];
    let edges = vec![edge(10, 0, [1, 1])];
    let surfaces = vec![
        SurfaceDef::Revolution {
            axis_origin,
            axis_dir: z_dir,
            generator: Box::new(generator),
        },
        SurfaceDef::Plane {
            origin: axis_origin,
            normal: z_dir * -1.0,
        },
    ];
    let co = |e, sense| Coedge {
        edge: id(e),
        sense,
        pcurve: None,
    };
    let faces = vec![
        Face {
            id: id(20),
            surface: SurfaceRef(0),
            sense: rev_sense,
            domain: None,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![co(10, Sense::Forward)],
            }],
            tolerance: Tolerance::default(),
        },
        Face {
            id: id(21),
            surface: SurfaceRef(1),
            sense: Sense::Forward,
            domain: None,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![co(10, Sense::Reversed)],
            }],
            tolerance: Tolerance::default(),
        },
    ];
    let mut body = Body {
        kind: BodyKind::Solid,
        id: id(201),
        sweep: None,
        shells: vec![Shell::new(faces)],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: Tolerance::default(),
    };
    pcurve::fill_pcurves(&mut body);
    body
}

#[test]
fn singly_bounded_revolution_dome_pole_cap_volume_and_area_are_exact() {
    // Paraboloid z = H * (1 - (r/R)^2) for R = 6, H = 8:
    //   Exact volume = 0.5 * PI * R^2 * H = 144 * PI
    //   Exact curved area = (PI * R / (6 * H^2)) * ((R^2 + 4*H^2)^(3/2) - R^3)
    //   Base disk area = PI * R^2
    let r = 6.0_f64;
    let h = 8.0_f64;
    let expected_vol = 0.5 * PI * r * r * h;
    let curved_area = (PI * r / (6.0 * h * h)) * ((r * r + 4.0 * h * h).powf(1.5) - r.powi(3));
    let expected_area = curved_area + PI * r * r;

    for pole_at_upper in [true, false] {
        let at_origin =
            make_singly_bounded_revolution_dome(Point3::new(0.0, 0.0, 0.0), r, h, pole_at_upper);
        let shifted = make_singly_bounded_revolution_dome(
            Point3::new(-18.5, 42.2, 11.7),
            r,
            h,
            pole_at_upper,
        );
        validate(&at_origin).expect("origin singly-bounded revolution dome validates");
        validate(&shifted).expect("shifted singly-bounded revolution dome validates");

        let v0 = mass::try_volume(&at_origin).expect("origin dome volume");
        let v1 = mass::try_volume(&shifted).expect("shifted dome volume");
        let a0 = mass::try_area(&at_origin).expect("origin dome area");
        assert!(
            (v0 - expected_vol).abs() / expected_vol <= 1e-6,
            "pole_at_upper={pole_at_upper}: volume {v0} vs exact {expected_vol}"
        );
        assert!(
            (v1 - v0).abs() / v0 <= 1e-10,
            "pole_at_upper={pole_at_upper}: shifted volume {v1} vs origin {v0}"
        );
        assert!(
            (a0 - expected_area).abs() / expected_area <= 1e-6,
            "pole_at_upper={pole_at_upper}: area {a0} vs exact {expected_area}"
        );
    }
}

/// Build a closed half-dome lemon-torus solid (`R < 0, R + r > 0`) cut by its equatorial plane
/// and a meridian plane, shifted to an arbitrary off-origin `centre`. Exercises the
/// `(-periodic_c_dot_rho_du) * j1` pole-closure term.
fn make_lemon_torus_half_dome(centre: Point3, major: f64, minor: f64) -> Body {
    assert!(major <= 0.0 && major + minor > 0.0);
    let r_eq = major + minor;
    let pole_z = (minor * minor - major * major).sqrt();
    let pole_angle = (-major / minor).acos();

    let z_dir = Vector3::new(0.0, 0.0, 1.0);
    let (e1, e2) = CurveDef::basis(z_dir);

    let v_pos = centre + e1 * r_eq;
    let v_neg = centre + e1 * -r_eq;
    let v_pole = centre + z_dir * pole_z;

    let vertices = vec![vertex(1, v_pos), vertex(2, v_neg), vertex(3, v_pole)];
    // Meridian plane normal = -e2: +e1 -> +z is a +CCW rotation around -e2!
    let meridian_n = e2 * -1.0;
    let curves = vec![
        // 0: equator semicircle in +e2 half-plane from v_pos to v_neg (+PI around +z)
        circle_arc(centre, z_dir, v_pos, PI),
        // 1: meridian diameter line from v_neg to v_pos
        CurveDef::line(v_neg, v_pos),
        // 2: +e1 meridian arc from v_pos up to v_pole (centre at centre + e1 * major, +pole_angle around -e2)
        circle_arc(centre + e1 * major, meridian_n, v_pos, pole_angle),
        // 3: -e1 meridian arc from v_pole down to v_neg (centre at centre - e1 * major, +pole_angle around -e2)
        circle_arc(centre + e1 * -major, meridian_n, v_pole, pole_angle),
    ];
    let edges = vec![
        edge(10, 0, [1, 2]),
        edge(11, 1, [2, 1]),
        edge(12, 2, [1, 3]),
        edge(13, 3, [3, 2]),
    ];
    let surfaces = vec![
        SurfaceDef::torus(centre, z_dir, major, minor),
        SurfaceDef::Plane {
            origin: centre,
            normal: z_dir * -1.0,
        },
        SurfaceDef::Plane {
            origin: centre,
            normal: meridian_n,
        },
    ];
    let co = |e, sense| Coedge {
        edge: id(e),
        sense,
        pcurve: None,
    };
    let faces = vec![
        Face {
            id: id(20),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            domain: None,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![
                    co(10, Sense::Forward),
                    co(13, Sense::Reversed),
                    co(12, Sense::Reversed),
                ],
            }],
            tolerance: Tolerance::default(),
        },
        Face {
            id: id(21),
            surface: SurfaceRef(1),
            sense: Sense::Forward,
            domain: None,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![co(10, Sense::Reversed), co(11, Sense::Reversed)],
            }],
            tolerance: Tolerance::default(),
        },
        Face {
            id: id(22),
            surface: SurfaceRef(2),
            sense: Sense::Forward,
            domain: None,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![
                    co(11, Sense::Forward),
                    co(12, Sense::Forward),
                    co(13, Sense::Forward),
                ],
            }],
            tolerance: Tolerance::default(),
        },
    ];
    let mut body = Body {
        kind: BodyKind::Solid,
        id: id(100),
        sweep: None,
        shells: vec![Shell::new(faces)],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: Tolerance::default(),
    };
    pcurve::fill_pcurves(&mut body);
    body
}

#[test]
fn lemon_torus_half_dome_volume_is_translation_invariant() {
    let (major, minor): (f64, f64) = (-5.0, 25.0);
    let v_pole = (-major / minor).acos();
    let n = 4096usize;
    let dv = v_pole / n as f64;
    let mut exact = 0.0;
    for i in 0..n {
        let v = (i as f64 + 0.5) * dv;
        let rad = major + minor * v.cos();
        exact += 0.5 * PI * rad * rad * (minor * v.cos()) * dv;
    }

    let at_origin = make_lemon_torus_half_dome(Point3::new(0.0, 0.0, 0.0), major, minor);
    let shifted = make_lemon_torus_half_dome(Point3::new(37.5, -23.1, 41.2), major, minor);
    validate(&at_origin).expect("origin lemon half-dome validates");
    validate(&shifted).expect("shifted lemon half-dome validates");

    let v0 = mass::try_volume(&at_origin).expect("origin lemon half-dome volume");
    let v1 = mass::try_volume(&shifted).expect("shifted lemon half-dome volume");
    assert!(
        (v0 - exact).abs() / exact <= 1e-5,
        "origin lemon volume {v0} vs exact {exact}"
    );
    assert!(
        (v1 - v0).abs() / v0 <= 1e-10,
        "lemon half-dome volume must be translation invariant: origin={v0} vs shifted={v1}"
    );
}

#[test]
fn brep_with_voids_outer_fillet_clears_partial_arc_cavity() {
    let tol = Tolerance::default();
    // 40x40x40 outer box spanning z in [-20, +20].
    let outer = extrude(
        &Profile::rectangle(40.0, 40.0),
        Limit::offset(20.0),
        Limit::offset(20.0),
        tol,
    )
    .expect("outer box");

    // Thin cavity prism in z in [-3, +3] whose front face is a large-radius partial arc
    // (radius 50 mm, centre at y = -49.84 — full circle would overlap the outer walls, while the
    // exact trigonometric arc AABB sits strictly inside [-4, 4] x [-2, 0.2] x [-3, +3]).
    let r = 50.0_f64;
    let half_chord = 4.0_f64;
    let cy = -(r * r - half_chord * half_chord).sqrt();
    let cavity_profile = Profile::from_segments(vec![
        Segment::Arc {
            centre: Point2::new(0.0, cy),
            radius: r,
            from: Point2::new(half_chord, 0.0),
            to: Point2::new(-half_chord, 0.0),
            turn: Turn::Ccw,
        },
        Segment::Line {
            from: Point2::new(-half_chord, 0.0),
            to: Point2::new(-half_chord, -2.0),
        },
        Segment::Line {
            from: Point2::new(-half_chord, -2.0),
            to: Point2::new(half_chord, -2.0),
        },
        Segment::Line {
            from: Point2::new(half_chord, -2.0),
            to: Point2::new(half_chord, 0.0),
        },
    ]);
    let cavity_plane = Plane::xy();
    let cavity = extrude_on(
        &cavity_profile,
        cavity_plane,
        Limit::offset(3.0),
        Limit::offset(3.0),
        tol,
    )
    .expect("cavity prism");

    let mut combined = outer.clone();
    let outer_id = id(1);
    combined.shells[0].boundary = Some(SolidBoundary::Outer(outer_id));
    let id_off = 1000u64;
    let s_off = combined.surfaces.len();
    let c_off = combined.curves.len();
    combined.surfaces.extend(cavity.surfaces.iter().cloned());
    combined.curves.extend(cavity.curves.iter().cloned());
    for v in &cavity.vertices {
        combined.vertices.push(Vertex {
            id: id(v.id.value() + id_off),
            point: v.point,
            tolerance: v.tolerance,
        });
    }
    for e in &cavity.edges {
        combined.edges.push(Edge {
            id: id(e.id.value() + id_off),
            curve: CurveRef(e.curve.0 + c_off),
            vertices: [
                id(e.vertices[0].value() + id_off),
                id(e.vertices[1].value() + id_off),
            ],
            tolerance: e.tolerance,
        });
    }
    let void_faces = cavity.shells[0]
        .faces
        .iter()
        .map(|f| Face {
            id: id(f.id.value() + id_off),
            surface: SurfaceRef(f.surface.0 + s_off),
            sense: f.sense.flipped(),
            domain: f.domain,
            loops: f
                .loops
                .iter()
                .map(|l| Loop {
                    internal: l.internal,
                    split: l.split,
                    coedges: l
                        .coedges
                        .iter()
                        .rev()
                        .map(|c| Coedge {
                            edge: id(c.edge.value() + id_off),
                            sense: c.sense.flipped(),
                            pcurve: None,
                        })
                        .collect(),
                })
                .collect(),
            tolerance: f.tolerance,
        })
        .collect();
    combined.shells.push(Shell {
        faces: void_faces,
        boundary: Some(SolidBoundary::Void(outer_id)),
    });
    pcurve::fill_pcurves(&mut combined);
    validate(&combined).expect("BREP_WITH_VOIDS body validates");

    // Pick a bottom outer edge at z = -20 (strictly separated from cavity z in [-3, +3]).
    let bottom_edge = combined
        .edges
        .iter()
        .find(|e| {
            e.id.value() < id_off
                && combined
                    .vertex(e.vertices[0])
                    .is_some_and(|v| (v.point.z + 20.0).abs() < 1e-6)
                && combined
                    .vertex(e.vertices[1])
                    .is_some_and(|v| (v.point.z + 20.0).abs() < 1e-6)
        })
        .expect("bottom outer edge")
        .id;
    let filleted = fillet_edges(&combined, &[bottom_edge], 1.0, tol)
        .expect("outer fillet clears partial-arc cavity")
        .body;
    validate(&filleted).expect("filleted BREP_WITH_VOIDS validates");
    let orig_vol = mass::try_volume(&combined).expect("orig void volume");
    let new_vol = mass::try_volume(&filleted).expect("filleted void volume");
    let expected_removed = 40.0 * (1.0 - PI / 4.0);
    assert!(
        ((orig_vol - new_vol) - expected_removed).abs() <= 1e-3,
        "expected removed fillet volume {expected_removed}, got {}",
        orig_vol - new_vol
    );
}

#[test]
fn analytic_classifier_distance_to_curve_and_manifold_is_closed() {
    let tol = Tolerance::default();
    let cyl = extrude(
        &Profile::circle(10.0),
        Limit::offset(10.0),
        Limit::offset(10.0),
        tol,
    )
    .expect("cylinder");
    assert!(matches!(
        classify_point(&cyl, Point3::new(0.0, 0.0, 0.0), tol).expect("inside"),
        PointLocation::Inside
    ));
    assert!(matches!(
        classify_point(&cyl, Point3::new(15.0, 0.0, 0.0), tol).expect("outside"),
        PointLocation::Outside
    ));
    assert!(matches!(
        classify_point(&cyl, Point3::new(10.0, 0.0, 0.0), tol).expect("boundary"),
        PointLocation::OnBoundary { .. }
    ));

    let spline = CurveDef::Nurbs(
        NurbsCurve::new(
            2,
            vec![
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(5.0, 10.0, 0.0),
                Point3::new(10.0, 0.0, 0.0),
            ],
            vec![1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .expect("valid Bezier"),
    );
    assert!(distance_to_curve(&spline, Point3::new(0.0, 0.0, 0.0)) <= 1e-12);
    assert!((distance_to_curve(&spline, Point3::new(5.0, 8.0, 0.0)) - 3.0).abs() <= 1e-4);
    // A point sitting directly on a coarse secant chord of the Bezier must report a clear
    // non-zero distance to the curve, never a false zero chord distance.
    let chord_mid = Point3::new(
        0.5 * (spline.point_at(0.25).x + spline.point_at(0.75).x),
        0.5 * (spline.point_at(0.25).y + spline.point_at(0.75).y),
        0.0,
    );
    assert!(
        distance_to_curve(&spline, chord_mid) > 0.5,
        "chord midpoint must not report zero curve distance"
    );
    // Degree-1 1000 mm straight NURBS queried at an arbitrary interior point must hit exact zero
    // without scale-dependent residual error.
    let straight_1000 = CurveDef::Nurbs(
        NurbsCurve::new(
            1,
            vec![Point3::new(0.0, 0.0, 0.0), Point3::new(1000.0, 0.0, 0.0)],
            vec![1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .expect("valid degree-1 line spline"),
    );
    let d_straight = distance_to_curve(&straight_1000, Point3::new(123.456_789, 0.0, 0.0));
    assert!(
        d_straight.abs() <= 1e-11,
        "1000 mm degree-1 NURBS on-curve query must hit exact zero, got {d_straight:.3e}"
    );
    let curved_1000 = CurveDef::Nurbs(
        NurbsCurve::new(
            2,
            vec![
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(500.0, 400.0, 0.0),
                Point3::new(1000.0, 0.0, 0.0),
            ],
            vec![1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .expect("valid 1000 mm quadratic NURBS"),
    );
    let on_curved = curved_1000.point_at(0.314_159_265);
    let d_curved_on = distance_to_curve(&curved_1000, on_curved);
    assert!(
        d_curved_on <= 1e-11,
        "1000 mm curved NURBS on-curve query must be <= 1e-11, got {d_curved_on:.3e}"
    );
    let d_curved_off = distance_to_curve(&curved_1000, Point3::new(500.0, 200.0 + 3.5, 0.0));
    assert!(
        (d_curved_off - 3.5).abs() <= 1e-3,
        "1000 mm curved NURBS off-curve distance must stay within chord sagitta of 3.5, got {d_curved_off}"
    );

    let box_body = extrude(
        &Profile::rectangle(10.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("box");
    let tris = tessellate(&box_body, tol).expect("tessellate box");
    assert!(is_closed(&tris), "watertight box must be closed");
    assert!(
        !is_closed(&tris[1..]),
        "missing triangle must not be closed"
    );
    let mut doubled = tris.clone();
    for t in &tris {
        doubled.push(Triangle {
            a: t.a + Vector3::new(10.0, 0.0, 0.0),
            b: t.b + Vector3::new(10.0, 0.0, 0.0),
            c: t.c + Vector3::new(10.0, 0.0, 0.0),
        });
    }
    assert!(
        !is_closed(&doubled),
        "4-use shared edge between touching solids must be rejected by strict 2-manifold is_closed"
    );
}

#[test]
fn nurbs_silhouette_preserves_sub_coarse_normal_reversals_and_hodograph_cull() {
    // One-span regular cubic patch `S(u, v) = (u, v, z(u))` on `[0, 1] x [0, 1]` with
    // `z'(u) = 100000 * ((u - 1/24)^2 - (1/60)^2)` viewed along `+X` (`ProjectionView::Left`).
    // Every coarse station at multiples of `1/12` has positive `z'(u)` and nearly parallel
    // normals, yet `z'(u)` reverses sign around `u = 2/48` with two genuine silhouette generators
    // at `u1 = 1/24 - 1/60 = 0.025` and `u2 = 1/24 + 1/60 = 7/120`.
    let a = 100_000.0_f64;
    let u0 = 1.0 / 24.0;
    let r = 1.0 / 60.0;
    let c1 = a * (u0 * u0 - r * r);
    let c2 = -a * u0;
    let c3 = a / 3.0;
    // Exact power-to-cubic-Bernstein conversion of `z(u) = c1*u + c2*u^2 + c3*u^3` on `[0, 1]`.
    let bz = [0.0, c1 / 3.0, (2.0 * c1 + c2) / 3.0, c1 + c2 + c3];
    let control: Vec<Vec<Point3>> = (0..4)
        .map(|k| {
            let x = (k as f64) / 3.0;
            vec![Point3::new(x, 0.0, bz[k]), Point3::new(x, 1.0, bz[k])]
        })
        .collect();
    let patch = NurbsSurface::new(
        3,
        1,
        control,
        vec![vec![1.0, 1.0]; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("valid cubic counterexample NURBS");
    let body = Body {
        id: id(300),
        kind: BodyKind::Sheet,
        sweep: None,
        vertices: Vec::new(),
        edges: Vec::new(),
        curves: Vec::new(),
        surfaces: vec![SurfaceDef::Nurbs(Box::new(patch))],
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: id(301),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: Vec::new(),
                domain: Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
                tolerance: Tolerance::default(),
            }],
        }],
        tolerance: Tolerance::default(),
    };

    // Viewed along +X (`ProjectionView::Left`: view_forward = +X, right = -Y, up = +Z).
    let left = project_body(
        &body,
        "cubic_wave",
        ProjectionView::Left,
        Tolerance::default(),
    );
    let z_at = |u: f64| c1 * u + c2 * u * u + c3 * u * u * u;
    let z1 = z_at(u0 - r);
    let z2 = z_at(u0 + r);
    let has_generator_at = |target_z: f64| {
        left.segments.iter().any(|seg| {
            matches!(
                seg.kind,
                ProjectedEdgeKind::Silhouette | ProjectedEdgeKind::Hidden
            ) && match seg.curve {
                ProjectedCurve2D::Line { start, end } => {
                    (start[1] - target_z).abs() <= 1e-3 && (end[1] - target_z).abs() <= 1e-3
                }
                _ => false,
            }
        })
    };
    assert!(
        has_generator_at(z1),
        "expected silhouette generator at z(u1)={z1:.6}, got segments: {:?}",
        left.segments
    );
    assert!(
        has_generator_at(z2),
        "expected silhouette generator at z(u2)={z2:.6}, got segments: {:?}",
        left.segments
    );

    // Viewed along -Z (`ProjectionView::Top`), `S_u x S_v = (-z'(u), 0, 1)` has constant `+1` Z
    // component everywhere, so the hodograph normal-cone test certifies zero silhouettes.
    let top = project_body(
        &body,
        "cubic_wave",
        ProjectionView::Top,
        Tolerance::default(),
    );
    assert!(
        top.segments.is_empty(),
        "top view of single-valued z(u) graph must emit zero silhouettes, got {:?}",
        top.segments
    );

    // Rational curved NURBS patch (exact 90-degree cylinder quadrant extruded in Z) must emit
    // zero silhouettes from `Top` (hodograph normal-cone cull on rational weights) and detect its
    // silhouette from an oblique direction spanning its normal arc.
    let w_mid = std::f64::consts::FRAC_1_SQRT_2;
    let rational_arc = NurbsSurface::new(
        2,
        1,
        vec![
            vec![Point3::new(10.0, 0.0, 0.0), Point3::new(10.0, 0.0, 8.0)],
            vec![Point3::new(10.0, 10.0, 0.0), Point3::new(10.0, 10.0, 8.0)],
            vec![Point3::new(0.0, 10.0, 0.0), Point3::new(0.0, 10.0, 8.0)],
        ],
        vec![vec![1.0, 1.0], vec![w_mid, w_mid], vec![1.0, 1.0]],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("valid rational quadrant cylinder NURBS");
    let rational_body = Body {
        id: id(302),
        kind: BodyKind::Sheet,
        sweep: None,
        vertices: Vec::new(),
        edges: Vec::new(),
        curves: Vec::new(),
        surfaces: vec![SurfaceDef::Nurbs(Box::new(rational_arc))],
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: id(303),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: Vec::new(),
                domain: Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
                tolerance: Tolerance::default(),
            }],
        }],
        tolerance: Tolerance::default(),
    };
    let rational_iso = project_body(
        &rational_body,
        "rational_arc",
        ProjectionView::Custom {
            direction: [1.0, -1.0, 0.0],
            up: [0.0, 0.0, 1.0],
        },
        Tolerance::default(),
    );
    assert!(
        rational_iso
            .segments
            .iter()
            .any(|s| s.kind == ProjectedEdgeKind::Silhouette),
        "rational quarter-cylinder viewed along (1, -1, 0) must emit a silhouette generator"
    );
    let rational_diag = project_body(
        &rational_body,
        "rational_arc",
        ProjectionView::Custom {
            direction: [1.0, 1.0, 0.0],
            up: [0.0, 0.0, 1.0],
        },
        Tolerance::default(),
    );
    assert!(
        rational_diag.segments.is_empty(),
        "rational quarter-cylinder viewed along its outward bisector (1, 1, 0) has strictly positive n·forward and must emit zero silhouettes"
    );
}

#[test]
fn distant_ray_origin_analytic_sphere_cylinder_and_cone_hits_are_exact() {
    let tol = Tolerance::default();
    let far_origin = Point3::new(1e8, 0.0, 0.0);
    let neg_x = Vector3::new(-1.0, 0.0, 0.0);

    // 1. Unit sphere at the origin hit from `(1e8, 0, 0)` along `(-1, 0, 0)`.
    let sphere_body = Body {
        id: id(400),
        kind: BodyKind::Solid,
        sweep: None,
        vertices: Vec::new(),
        edges: Vec::new(),
        curves: Vec::new(),
        surfaces: vec![SurfaceDef::Sphere {
            centre: Point3::new(0.0, 0.0, 0.0),
            radius: 1.0,
        }],
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: id(401),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: Vec::new(),
                domain: Some(Domain::new(
                    0.0,
                    std::f64::consts::TAU,
                    -std::f64::consts::FRAC_PI_2,
                    std::f64::consts::FRAC_PI_2,
                )),
                tolerance: tol,
            }],
        }],
        tolerance: tol,
    };
    let prep_sphere =
        PreparedRayFace::new(&sphere_body, &sphere_body.shells[0].faces[0], tol).expect("prep");
    let sphere_hits = prep_sphere.hits(far_origin, neg_x);
    assert_eq!(
        sphere_hits.len(),
        2,
        "unit sphere hit from x=1e8 must return both entry and exit roots, got {sphere_hits:?}"
    );
    assert!(
        (sphere_hits[0].t - (1e8 - 1.0)).abs() <= 1e-6
            && sphere_hits[0].point.distance(Point3::new(1.0, 0.0, 0.0)) <= 1e-7,
        "unexpected entry sphere hit: {:?}",
        sphere_hits[0]
    );
    assert!(
        (sphere_hits[1].t - (1e8 + 1.0)).abs() <= 1e-6
            && sphere_hits[1].point.distance(Point3::new(-1.0, 0.0, 0.0)) <= 1e-7,
        "unexpected exit sphere hit: {:?}",
        sphere_hits[1]
    );
    assert!(
        prep_sphere.any_hit_before(far_origin, neg_x, 1e8, |_| true),
        "any_hit_before(max_t=1e8) must detect the sphere obstruction at t=1e8-1"
    );

    // 2. Unit cylinder at the origin hit from `(1e8, 0, 0)` along `(-1, 0, 0)`.
    let cyl_body = extrude(
        &Profile::circle(1.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("unit cylinder");
    let cyl_face = cyl_body.shells[0]
        .faces
        .iter()
        .find(|f| {
            matches!(
                cyl_body.surface(f.surface),
                Some(SurfaceDef::Cylinder { .. })
            )
        })
        .expect("cylindrical wall face");
    let prep_cyl = PreparedRayFace::new(&cyl_body, cyl_face, tol).expect("prep cyl");
    let cyl_hits = prep_cyl.hits(far_origin, neg_x);
    assert_eq!(
        cyl_hits.len(),
        2,
        "unit cylinder hit from x=1e8 must return both hits, got {cyl_hits:?}"
    );
    assert!(
        cyl_hits[0].point.distance(Point3::new(1.0, 0.0, 0.0)) <= 1e-7
            && cyl_hits[1].point.distance(Point3::new(-1.0, 0.0, 0.0)) <= 1e-7,
        "unexpected cylinder hits: {cyl_hits:?}"
    );
    assert!(prep_cyl.any_hit_before(far_origin, neg_x, 1e8, |_| true));

    // 3. Cone (`apex=(0,0,0), axis=+Z, slope=0.5, z in [2, 8]`) hit from `(1e8, 0, 5)`.
    let cone_body = Body {
        id: id(402),
        kind: BodyKind::Sheet,
        sweep: None,
        vertices: Vec::new(),
        edges: Vec::new(),
        curves: Vec::new(),
        surfaces: vec![SurfaceDef::Cone {
            apex: Point3::new(0.0, 0.0, 0.0),
            axis: Vector3::new(0.0, 0.0, 1.0),
            slope: 0.5,
        }],
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: id(403),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: Vec::new(),
                domain: Some(Domain::new(0.0, std::f64::consts::TAU, 2.0, 8.0)),
                tolerance: tol,
            }],
        }],
        tolerance: tol,
    };
    let prep_cone =
        PreparedRayFace::new(&cone_body, &cone_body.shells[0].faces[0], tol).expect("prep cone");
    let cone_hits = prep_cone.hits(Point3::new(1e8, 0.0, 5.0), neg_x);
    assert_eq!(
        cone_hits.len(),
        2,
        "cone hit from x=1e8 must return both hits, got {cone_hits:?}"
    );
    assert!(
        cone_hits[0].point.distance(Point3::new(2.5, 0.0, 5.0)) <= 1e-7
            && cone_hits[1].point.distance(Point3::new(-2.5, 0.0, 5.0)) <= 1e-7,
        "unexpected cone hits: {cone_hits:?}"
    );
    assert!(prep_cone.any_hit_before(Point3::new(1e8, 0.0, 5.0), neg_x, 1e8, |_| true));
}

/// Build a closed lemon-torus cap solid bounded solely by a single latitude rim circle at `v_rim`
/// (with `face.domain = None`) and a flat planar closing disk.
///
/// When `closes_lower_pole` is `true`, the retained cap spans `[-v_pole, v_rim]` with rim oriented
/// along `-u` (even if `v_rim > 0`, placing the rim above the equator!) and top closing disk `+Z`.
/// When `false`, the retained cap spans `[v_rim, +v_pole]` with rim oriented along `+u` (even if
/// `v_rim < 0`, placing the rim below the equator!) and bottom closing disk `-Z`.
fn make_lemon_torus_latitude_cap(
    centre: Point3,
    major: f64,
    minor: f64,
    v_rim: f64,
    closes_lower_pole: bool,
) -> Body {
    let z_dir = Vector3::new(0.0, 0.0, 1.0);
    let (e1, _) = CurveDef::basis(z_dir);
    let r_rim = major + minor * v_rim.cos();
    let z_rim = minor * v_rim.sin();
    let disk_centre = centre + z_dir * z_rim;
    let p_rim = disk_centre + e1 * r_rim;

    let rim_curve = circle_arc(disk_centre, z_dir, p_rim, std::f64::consts::TAU);
    let (torus_rim_sense, plane_normal, plane_rim_sense) = if closes_lower_pole {
        (Sense::Reversed, z_dir, Sense::Forward)
    } else {
        (Sense::Forward, z_dir * -1.0, Sense::Reversed)
    };
    let co = |e, sense| Coedge {
        edge: id(e),
        sense,
        pcurve: None,
    };
    let faces = vec![
        Face {
            id: id(20),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            domain: None,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![co(10, torus_rim_sense)],
            }],
            tolerance: Tolerance::default(),
        },
        Face {
            id: id(21),
            surface: SurfaceRef(1),
            sense: Sense::Forward,
            domain: None,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![co(10, plane_rim_sense)],
            }],
            tolerance: Tolerance::default(),
        },
    ];
    let mut body = Body {
        kind: BodyKind::Solid,
        id: id(410),
        sweep: None,
        shells: vec![Shell::new(faces)],
        edges: vec![edge(10, 0, [1, 1])],
        vertices: vec![vertex(1, p_rim)],
        surfaces: vec![
            SurfaceDef::torus(centre, z_dir, major, minor),
            SurfaceDef::Plane {
                origin: disk_centre,
                normal: plane_normal,
            },
        ],
        curves: vec![rim_curve],
        tolerance: Tolerance::default(),
    };
    pcurve::fill_pcurves(&mut body);
    body
}

#[test]
fn lemon_torus_cap_selects_closing_pole_by_orientation_not_rim_height() {
    // Major = -1, minor = 2 -> apex poles at v = ±pi/3.
    // Lower cap spanning `[-pi/3, +0.3]` has its latitude rim at POSITIVE height `v = +0.3`,
    // while upper cap spanning `[-0.3, +pi/3]` has its latitude rim at NEGATIVE height `v = -0.3`.
    // Both have identical exact curved area `~12.26344` (not the complementary `~4.949`) and
    // identical enclosed volume.
    let (major, minor): (f64, f64) = (-1.0, 2.0);
    let v_pole = (-major / minor).acos();
    let v_low = -v_pole;
    let v_hi = 0.3_f64;
    let expected_curved_area = std::f64::consts::TAU
        * minor
        * (major * (v_hi - v_low) + minor * (v_hi.sin() - v_low.sin()));
    let n = 4096usize;
    let dv = (v_hi - v_low) / n as f64;
    let mut expected_vol = 0.0;
    for i in 0..n {
        let v = v_low + (i as f64 + 0.5) * dv;
        let rad = major + minor * v.cos();
        expected_vol += PI * rad * rad * (minor * v.cos()) * dv;
    }

    for (v_rim, closes_lower_pole) in [(0.3, true), (-0.3, false)] {
        let at_origin = make_lemon_torus_latitude_cap(
            Point3::new(0.0, 0.0, 0.0),
            major,
            minor,
            v_rim,
            closes_lower_pole,
        );
        let shifted = make_lemon_torus_latitude_cap(
            Point3::new(-12.5, 27.3, -8.9),
            major,
            minor,
            v_rim,
            closes_lower_pole,
        );
        validate(&at_origin).expect("origin lemon cap validates");
        validate(&shifted).expect("shifted lemon cap validates");

        let curved_area =
            mass::face_area(&at_origin, &at_origin.shells[0].faces[0]).expect("curved face area");
        assert!(
            (curved_area - expected_curved_area).abs() / expected_curved_area <= 1e-8,
            "v_rim={v_rim}, closes_lower_pole={closes_lower_pole}: curved area {curved_area} vs exact {expected_curved_area}"
        );
        let v0 = mass::try_volume(&at_origin).expect("origin lemon cap volume");
        let v1 = mass::try_volume(&shifted).expect("shifted lemon cap volume");
        assert!(
            (v0 - expected_vol).abs() / expected_vol <= 1e-5,
            "v_rim={v_rim}, closes_lower_pole={closes_lower_pole}: volume {v0} vs exact {expected_vol}"
        );
        assert!(
            (v1 - v0).abs() / v0 <= 1e-10,
            "v_rim={v_rim}, closes_lower_pole={closes_lower_pole}: translation invariance origin={v0} vs shifted={v1}"
        );
    }
}

#[test]
fn ray_any_hit_before_and_hits_do_not_skip_corner_seeds_on_multi_crossing_nurbs() {
    // Regular one-span cubic NURBS graph `S(u, v) = (u, v, 100000*(u-0.01)*(u-0.03)*(u-0.05))`
    // over `[0, 1]^2`. A +X ray from `(-1, 0.47, 0)` crosses the first 1/8 subpatch three times
    // at `u = 0.01 (t = 1.01)`, `u = 0.03 (t = 1.03)`, and `u = 0.05 (t = 1.05)`. Even if the
    // center tangent-plane seed converges to `u = 0.05` (`t = 1.05 > max_t = 1.04`),
    // `any_hit_before` must still explore the corner seeds and find the earlier crossing.
    let a = 100_000.0_f64;
    let c0 = a * (-0.01 * 0.03 * 0.05);
    let c1 = a * (0.01 * 0.03 + 0.01 * 0.05 + 0.03 * 0.05);
    let c2 = a * -(0.01 + 0.03 + 0.05);
    let c3 = a;
    let bz = [
        c0,
        c0 + c1 / 3.0,
        c0 + (2.0 * c1 + c2) / 3.0,
        c0 + c1 + c2 + c3,
    ];
    let control: Vec<Vec<Point3>> = (0..4)
        .map(|k| {
            let x = (k as f64) / 3.0;
            vec![Point3::new(x, 0.0, bz[k]), Point3::new(x, 1.0, bz[k])]
        })
        .collect();
    let patch = NurbsSurface::new(
        3,
        1,
        control,
        vec![vec![1.0, 1.0]; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("valid multi-crossing cubic NURBS");
    let tol = Tolerance::default();
    let body = Body {
        id: id(420),
        kind: BodyKind::Sheet,
        sweep: None,
        vertices: Vec::new(),
        edges: Vec::new(),
        curves: Vec::new(),
        surfaces: vec![SurfaceDef::Nurbs(Box::new(patch))],
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: id(421),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: Vec::new(),
                domain: Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
                tolerance: tol,
            }],
        }],
        tolerance: tol,
    };
    let prep = PreparedRayFace::new(&body, &body.shells[0].faces[0], tol).expect("prep");
    let origin = Point3::new(-1.0, 0.47, 0.0);
    let dir = Vector3::new(1.0, 0.0, 0.0);
    assert!(
        prep.any_hit_before(origin, dir, 1.04, |_| true),
        "any_hit_before(max_t=1.04) must detect the earlier crossing at t=1.03"
    );
    let all_hits = prep.hits(origin, dir);
    assert!(
        all_hits.iter().any(|h| (h.t - 1.03).abs() <= 1e-4),
        "hits() must include the u=0.03 crossing at t=1.03, got {all_hits:?}"
    );
}

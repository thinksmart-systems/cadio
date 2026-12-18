//! Falsifiable tests for pure analytic B-Rep HLR splitting and SurfaceEval occlusion.

#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use std::collections::BTreeSet;

use cadio_kernel::classify::point_in_face_uv;
use cadio_kernel::hlr::{
    ProjectedCurve2D, ProjectedEdgeKind, ProjectedSegment, ProjectionView, project_body,
    project_scene,
};
use cadio_kernel::surface_eval::SurfaceEval;
use cadio_kernel::{Limit, extrude_on};
use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, NurbsCurve,
    NurbsSurface, Plane, Point3, Profile, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3,
    Vertex,
};

fn make_cylinder_at(cx: f64, cy: f64, cz: f64, radius: f64, height: f64) -> Body {
    let plane = Plane::new(
        Point3::new(cx, cy, cz),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    extrude_on(
        &Profile::circle(radius),
        plane,
        Limit::offset(height * 0.5),
        Limit::offset(height * 0.5),
        Tolerance::default(),
    )
    .expect("cylinder body")
}

fn make_box_at(cx: f64, cy: f64, cz: f64, width: f64, depth: f64, height: f64) -> Body {
    let plane = Plane::new(
        Point3::new(cx, cy, cz),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    extrude_on(
        &Profile::rectangle(width, depth),
        plane,
        Limit::offset(height * 0.5),
        Limit::offset(height * 0.5),
        Tolerance::default(),
    )
    .expect("box body")
}

fn make_sphere_at(centre: Point3, radius: f64, tol: Tolerance) -> Body {
    let quarter = std::f64::consts::FRAC_PI_2;
    let curves: Vec<CurveDef> = (0..4usize)
        .map(|step| CurveDef::Circle {
            centre,
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius,
            start: step as f64 * quarter,
            span: quarter,
        })
        .collect();
    let edges: Vec<Edge> = (0..4usize)
        .map(|step| Edge {
            id: EntityId::new(20 + step as u64),
            curve: CurveRef(step),
            vertices: [
                EntityId::new(10 + step as u64),
                EntityId::new(10 + ((step + 1) % 4) as u64),
            ],
            tolerance: tol,
        })
        .collect();
    let vertices: Vec<Vertex> = (0..4usize)
        .map(|step| Vertex {
            id: EntityId::new(10 + step as u64),
            point: Point3::new(
                centre.x + radius * (step as f64 * quarter).cos(),
                centre.y + radius * (step as f64 * quarter).sin(),
                centre.z,
            ),
            tolerance: tol,
        })
        .collect();
    let walk = |sense: Sense| Loop {
        internal: false,
        split: None,
        coedges: (0..4)
            .map(|step| Coedge {
                pcurve: None,
                edge: EntityId::new(20 + step as u64),
                sense,
            })
            .collect(),
    };
    Body {
        id: EntityId::new(1),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    domain: None,
                    id: EntityId::new(2),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![walk(Sense::Forward)],
                    tolerance: tol,
                },
                Face {
                    domain: None,
                    id: EntityId::new(3),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![walk(Sense::Reversed)],
                    tolerance: tol,
                },
            ],
        }],
        edges,
        vertices,
        surfaces: vec![SurfaceDef::sphere(centre, radius)],
        curves,
        tolerance: tol,
    }
}

fn make_torus_body(major: f64, minor: f64) -> Body {
    let tol = Tolerance::default();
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
                loops: Vec::new(),
                tolerance: tol,
                domain: Some(cadio_model::Domain::new(
                    0.0,
                    std::f64::consts::TAU,
                    0.0,
                    std::f64::consts::TAU,
                )),
            }],
        }],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![SurfaceDef::torus(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            major,
            minor,
        )],
        curves: Vec::new(),
        tolerance: tol,
    }
}

fn arc_endpoints(seg: &ProjectedSegment) -> Option<([f64; 2], [f64; 2])> {
    match seg.curve {
        ProjectedCurve2D::Arc {
            center,
            radius,
            start_angle,
            end_angle,
            ..
        } => Some((
            [
                center[0] + radius * start_angle.cos(),
                center[1] + radius * start_angle.sin(),
            ],
            [
                center[0] + radius * end_angle.cos(),
                center[1] + radius * end_angle.sin(),
            ],
        )),
        _ => None,
    }
}

#[test]
fn exact_circle_circle_split_at_overlapping_cylinders() {
    let tol = Tolerance::default();
    // Back cylinder at (0, 0) r=5, z in [-10, 0].
    // Front cylinder at (6, 0) r=5, z in [5, 15].
    // Analytic intersection in Top view: x = 3.0, y = +-4.0.
    let back = make_cylinder_at(0.0, 0.0, -5.0, 5.0, 10.0);
    let front = make_cylinder_at(6.0, 0.0, 10.0, 5.0, 10.0);

    let proj = project_scene(
        &[("front", &front), ("back", &back)],
        ProjectionView::Top,
        tol,
    );

    let back_arcs: Vec<_> = proj
        .segments
        .iter()
        .filter(|s| s.source_body == "back")
        .collect();

    let visible_arcs: Vec<_> = back_arcs
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Visible)
        .collect();
    let hidden_arcs: Vec<_> = back_arcs
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Hidden)
        .collect();

    assert!(
        !visible_arcs.is_empty() && !hidden_arcs.is_empty(),
        "back cylinder must be split into visible and hidden arcs, got {:?}",
        back_arcs
    );

    // The unoccluded outer arc of the back cylinder's top face is Visible,
    // with endpoints at exact analytic (3.0, +-4.0).
    assert_eq!(
        visible_arcs.len(),
        1,
        "expected 1 visible arc on back cylinder"
    );
    let (p0, p1) = arc_endpoints(visible_arcs[0]).expect("visible segment is an Arc");
    assert!(
        (p0[0] - 3.0).abs() <= 1e-6 && (p0[1].abs() - 4.0).abs() <= 1e-6,
        "visible arc start {p0:?} must match exact analytic (3, +-4)"
    );
    assert!(
        (p1[0] - 3.0).abs() <= 1e-6 && (p1[1].abs() - 4.0).abs() <= 1e-6,
        "visible arc end {p1:?} must match exact analytic (3, +-4)"
    );
}

#[test]
fn exact_line_circle_split_at_cylinder_and_bar() {
    let tol = Tolerance::default();
    let front_cyl = make_cylinder_at(0.0, 0.0, 0.0, 5.0, 10.0);
    let back_bar = make_box_at(0.0, 0.0, -15.0, 20.0, 2.0, 4.0);

    let proj = project_scene(
        &[("cyl", &front_cyl), ("bar", &back_bar)],
        ProjectionView::Top,
        tol,
    );

    let x_exact = 24.0_f64.sqrt();
    let bar_visible_horiz: Vec<_> = proj
        .segments
        .iter()
        .filter(|s| s.source_body == "bar" && s.kind == ProjectedEdgeKind::Visible)
        .filter_map(|s| match s.curve {
            ProjectedCurve2D::Line { start, end } if (start[1] - end[1]).abs() < 1e-6 => {
                Some((start, end))
            }
            _ => None,
        })
        .collect();

    assert_eq!(
        bar_visible_horiz.len(),
        4,
        "top and bottom bar edges must each split into 2 visible wings, got {:?}",
        bar_visible_horiz
    );
    for (s, e) in bar_visible_horiz {
        let lo = s[0].min(e[0]);
        let hi = s[0].max(e[0]);
        let matches_left = (lo + 10.0).abs() <= 1e-6 && (hi + x_exact).abs() <= 1e-6;
        let matches_right = (lo - x_exact).abs() <= 1e-6 && (hi - 10.0).abs() <= 1e-6;
        assert!(
            matches_left || matches_right,
            "visible wing [{lo}, {hi}] must match [-10, -{x_exact}] or [{x_exact}, 10]"
        );
    }
}

#[test]
fn sphere_silhouette_and_overlapping_cylinder_analytic_split() {
    let tol = Tolerance::default();
    let sphere = make_sphere_at(Point3::new(0.0, 0.0, 10.0), 5.0, tol);
    let back_cyl = make_cylinder_at(4.0, 0.0, -5.0, 5.0, 10.0);

    let proj = project_scene(
        &[("sphere", &sphere), ("cyl", &back_cyl)],
        ProjectionView::Top,
        tol,
    );

    let sphere_sil: Vec<_> = proj
        .segments
        .iter()
        .filter(|s| s.source_body == "sphere" && s.kind == ProjectedEdgeKind::Silhouette)
        .collect();
    assert_eq!(
        sphere_sil.len(),
        1,
        "unoccluded front sphere must emit 1 full Silhouette circle"
    );

    // Cylinder center (4,0) r=5 and sphere center (0,0) r=5 intersect at x = 2.0, y = +-sqrt(21).
    let y_exact = 21.0_f64.sqrt();
    let cyl_visible: Vec<_> = proj
        .segments
        .iter()
        .filter(|s| s.source_body == "cyl" && s.kind == ProjectedEdgeKind::Visible)
        .collect();
    assert_eq!(
        cyl_visible.len(),
        1,
        "back cylinder must have 1 visible arc outside sphere"
    );
    let (p0, p1) = arc_endpoints(cyl_visible[0]).expect("visible cylinder segment is an Arc");
    assert!(
        (p0[0] - 2.0).abs() <= 1e-6 && (p0[1].abs() - y_exact).abs() <= 1e-6,
        "cylinder visible start {p0:?} must match exact analytic (2, +-{y_exact})"
    );
    assert!(
        (p1[0] - 2.0).abs() <= 1e-6 && (p1[1].abs() - y_exact).abs() <= 1e-6,
        "cylinder visible end {p1:?} must match exact analytic (2, +-{y_exact})"
    );
}

#[test]
fn torus_silhouettes_have_zero_visibility_flicker_and_determinism() {
    let tol = Tolerance::default();
    let torus = make_torus_body(10.0, 3.0);

    let front_a = project_body(&torus, "torus", ProjectionView::Front, tol);
    let front_b = project_body(&torus, "torus", ProjectionView::Front, tol);
    assert_eq!(
        serde_json::to_vec(&front_a).unwrap(),
        serde_json::to_vec(&front_b).unwrap(),
        "torus projection must be deterministic"
    );

    let front_sil_count = front_a
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Silhouette)
        .count();
    assert!(
        front_sil_count > 0,
        "torus front view must emit silhouettes"
    );
    assert!(
        front_a
            .segments
            .iter()
            .all(|s| s.kind != ProjectedEdgeKind::Hidden),
        "unoccluded torus front view must have zero Hidden visibility flicker, got {:?}",
        front_a.segments
    );

    let iso = project_body(&torus, "torus", ProjectionView::Iso, tol);
    let iso_sil_count = iso
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Silhouette)
        .count();
    assert!(iso_sil_count > 0, "torus iso view must emit silhouettes");
}

#[test]
fn torus_rim_occludes_rear_bar_without_bvh_miss() {
    let tol = Tolerance::default();
    let torus = make_torus_body(10.0, 3.0);
    // Rear bar at y = 12.85, z = -10.0 (solidly behind the torus outer rim r = 13.0).
    let rear_bar = make_box_at(0.0, 12.85, -10.0, 30.0, 0.2, 2.0);

    let proj = project_scene(
        &[("torus", &torus), ("bar", &rear_bar)],
        ProjectionView::Top,
        tol,
    );

    let bar_visible_top_wings: Vec<_> = proj
        .segments
        .iter()
        .filter(|s| s.source_body == "bar" && s.kind == ProjectedEdgeKind::Visible)
        .filter_map(|s| match s.curve {
            ProjectedCurve2D::Line { start, end }
                if (start[1] - 12.85).abs() <= 0.11 && (start[1] - end[1]).abs() < 1e-6 =>
            {
                Some((start[0].min(end[0]), start[0].max(end[0])))
            }
            _ => None,
        })
        .collect();

    assert!(
        bar_visible_top_wings.len() >= 2,
        "rear bar at y=12.85 must be split by torus rim into outer visible wings, got {:?}",
        bar_visible_top_wings
    );

    // Also verify there is at least one Hidden segment on the rear bar behind the torus.
    let bar_hidden_count = proj
        .segments
        .iter()
        .filter(|s| s.source_body == "bar" && s.kind == ProjectedEdgeKind::Hidden)
        .count();
    assert!(
        bar_hidden_count > 0,
        "rear bar behind torus rim must have Hidden segments"
    );
}

fn single_face_body(surface: SurfaceDef, domain: Option<Domain>) -> Body {
    let tol = Tolerance::default();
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
                loops: Vec::new(),
                tolerance: tol,
                domain,
            }],
        }],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![surface],
        curves: Vec::new(),
        tolerance: tol,
    }
}

fn make_revolution_body() -> Body {
    let control = vec![
        Point3::new(2.0, 0.0, 0.0),
        Point3::new(4.0, 0.0, 1.2),
        Point3::new(0.8, 0.0, 2.4),
        Point3::new(2.2, 0.0, 3.6),
    ];
    let generator = NurbsCurve::new(
        3,
        control,
        vec![1.0; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .expect("cubic revolution generator");
    single_face_body(
        SurfaceDef::revolution(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            CurveDef::Nurbs(generator),
        ),
        Some(Domain::new(0.0, std::f64::consts::TAU, 0.0, 1.0)),
    )
}

fn make_nurbs_paraboloid_body() -> Body {
    let axis = [-4.0, 0.0, 4.0];
    let height = [2.0, -2.0, 2.0];
    let control: Vec<Vec<Point3>> = (0..3)
        .map(|i| {
            (0..3)
                .map(|j| Point3::new(axis[i], axis[j], height[i] + height[j]))
                .collect()
        })
        .collect();
    let weights = vec![vec![1.0; 3]; 3];
    let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    let nurbs =
        NurbsSurface::new(2, 2, control, weights, knots.clone(), knots).expect("paraboloid nurbs");
    single_face_body(
        SurfaceDef::Nurbs(Box::new(nurbs)),
        Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
    )
}

fn front_camera_basis() -> (Vector3, Vector3, Vector3) {
    (
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(0.0, -1.0, 0.0),
    )
}

fn silhouette_seeds(
    surface: &SurfaceDef,
    right: Vector3,
    up: Vector3,
    forward: Vector3,
    domain: Domain,
) -> Vec<((f64, f64), [f64; 2])> {
    const STEPS: usize = 96;
    let mut seeds = Vec::new();
    for i in 0..=STEPS {
        let u = domain.u0 + (domain.u1 - domain.u0) * i as f64 / STEPS as f64;
        for j in 0..=STEPS {
            let v = domain.v0 + (domain.v1 - domain.v0) * j as f64 / STEPS as f64;
            let sample = surface.eval(u, v);
            if sample.normal.dot(forward).abs() > 0.5 {
                continue;
            }
            let p = Vector3::from(sample.point);
            seeds.push(((u, v), [p.dot(right), p.dot(up)]));
        }
    }
    seeds
}

#[allow(clippy::too_many_arguments)]
fn lift_silhouette_point(
    surface: &SurfaceDef,
    right: Vector3,
    up: Vector3,
    forward: Vector3,
    domain: Domain,
    period_u: Option<f64>,
    period_v: Option<f64>,
    seeds: &[((f64, f64), [f64; 2])],
    q: [f64; 2],
) -> Option<(f64, f64)> {
    let distance_sq = |p: [f64; 2]| (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2);
    let periodic_u = period_u
        .is_some_and(|p| p > 0.0 && ((domain.u1 - domain.u0) - p).abs() <= 1e-6 * p.abs().max(1.0));
    let periodic_v = period_v
        .is_some_and(|p| p > 0.0 && ((domain.v1 - domain.v0) - p).abs() <= 1e-6 * p.abs().max(1.0));
    let span_u = (domain.u1 - domain.u0).abs().max(1e-9);
    let span_v = (domain.v1 - domain.v0).abs().max(1e-9);
    let residual = |u: f64, v: f64| -> [f64; 3] {
        let sample = surface.eval(u, v);
        let p = Vector3::from(sample.point);
        [
            p.dot(right) - q[0],
            p.dot(up) - q[1],
            sample.normal.dot(forward),
        ]
    };
    let dot3 = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let sub3 = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let norm_sq = |a: [f64; 3]| dot3(a, a);

    let refine = |mut u: f64, mut v: f64| -> Option<(f64, f64)> {
        for _ in 0..24 {
            let r = residual(u, v);
            let current = norm_sq(r);
            if current <= 1e-24 {
                break;
            }
            let hu = span_u * 1e-6;
            let hv = span_v * 1e-6;
            let column = |along_u: bool, h: f64| -> [f64; 3] {
                let (can_plus, can_minus) = if along_u {
                    (
                        periodic_u || u + h <= domain.u1,
                        periodic_u || u - h >= domain.u0,
                    )
                } else {
                    (
                        periodic_v || v + h <= domain.v1,
                        periodic_v || v - h >= domain.v0,
                    )
                };
                let (diff, denom) = match (can_plus, can_minus) {
                    (true, true) => {
                        let plus = if along_u {
                            residual(u + h, v)
                        } else {
                            residual(u, v + h)
                        };
                        let minus = if along_u {
                            residual(u - h, v)
                        } else {
                            residual(u, v - h)
                        };
                        (sub3(plus, minus), 2.0 * h)
                    }
                    (true, false) => {
                        let plus = if along_u {
                            residual(u + h, v)
                        } else {
                            residual(u, v + h)
                        };
                        (sub3(plus, r), h)
                    }
                    (false, true) => {
                        let minus = if along_u {
                            residual(u - h, v)
                        } else {
                            residual(u, v - h)
                        };
                        (sub3(r, minus), h)
                    }
                    (false, false) => ([0.0; 3], 1.0),
                };
                [diff[0] / denom, diff[1] / denom, diff[2] / denom]
            };
            let ju = column(true, hu);
            let jv = column(false, hv);
            let a = dot3(ju, ju);
            let b = dot3(ju, jv);
            let c = dot3(jv, jv);
            let g0 = dot3(ju, r);
            let g1 = dot3(jv, r);
            let det = a * c - b * b;
            if !det.is_finite() || det.abs() <= 1e-24 * (a * c).max(1.0) {
                break;
            }
            let mut du = (-c * g0 + b * g1) / det;
            let mut dv = (b * g0 - a * g1) / det;
            let step_ratio = (du.abs() / span_u).max(dv.abs() / span_v);
            if step_ratio > 0.1 {
                du *= 0.1 / step_ratio;
                dv *= 0.1 / step_ratio;
            }
            let mut alpha = 1.0;
            let mut accepted = false;
            for _ in 0..10 {
                let cand_u = u + alpha * du;
                let cand_v = v + alpha * dv;
                if norm_sq(residual(cand_u, cand_v)) < current {
                    u = cand_u;
                    v = cand_v;
                    accepted = true;
                    break;
                }
                alpha *= 0.5;
            }
            if !accepted {
                break;
            }
        }
        let wrap_or_clamp = |value: f64, low: f64, high: f64, periodic: bool| -> f64 {
            if periodic {
                low + (value - low).rem_euclid(high - low)
            } else {
                value.clamp(low, high)
            }
        };
        let uv = (
            wrap_or_clamp(u, domain.u0, domain.u1, periodic_u),
            wrap_or_clamp(v, domain.v0, domain.v1, periodic_v),
        );
        let r = residual(uv.0, uv.1);
        (norm_sq(r) <= 1e-14).then_some(uv)
    };

    let mut candidates: Vec<(f64, f64, f64)> = seeds
        .iter()
        .map(|&((u, v), p)| (distance_sq(p), u, v))
        .collect();
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
    for &(_, u, v) in candidates.iter().take(24) {
        if let Some(uv) = refine(u, v) {
            return Some(uv);
        }
    }
    None
}

fn assert_curved_silhouettes_lie_on_surface(body: &Body, view: ProjectionView) {
    let tol = Tolerance::default();
    let proj = project_body(body, "curved", view, tol);
    let silhouettes: Vec<_> = proj
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Silhouette)
        .collect();
    assert!(
        !silhouettes.is_empty(),
        "curved body must emit visible Silhouette curves, got {:?}",
        proj.segments
    );
    let face = &body.shells[0].faces[0];
    let surface = body.surface(face.surface).expect("face surface");
    let domain = face.domain.expect("test face states a domain");
    let (right, up, forward) = match view {
        ProjectionView::Front => front_camera_basis(),
        _ => panic!("test expects Front view"),
    };
    let (period_u, period_v) = surface.period();
    let seeds = silhouette_seeds(surface, right, up, forward, domain);
    assert!(!seeds.is_empty(), "surface must expose silhouette seeds");

    let mut points: BTreeSet<(u64, u64)> = BTreeSet::new();
    for seg in &silhouettes {
        match seg.curve {
            ProjectedCurve2D::Line { start, end } => {
                points.insert((start[0].to_bits(), start[1].to_bits()));
                points.insert((end[0].to_bits(), end[1].to_bits()));
            }
            other => panic!("curved silhouette must be a polyline of lines, got {other:?}"),
        }
    }
    assert!(!points.is_empty(), "silhouettes must carry sampled points");

    for (xb, yb) in points {
        let q = [f64::from_bits(xb), f64::from_bits(yb)];
        let uv = lift_silhouette_point(
            surface, right, up, forward, domain, period_u, period_v, &seeds, q,
        )
        .unwrap_or_else(|| panic!("emitted silhouette point {q:?} must lift onto the surface"));
        let sample = surface.eval(uv.0, uv.1);
        let p = Vector3::from(sample.point);
        let projected = [p.dot(right) - q[0], p.dot(up) - q[1]];
        let proj_err = (projected[0].powi(2) + projected[1].powi(2)).sqrt();
        assert!(
            proj_err < 1e-3,
            "lifted surface point must project back to {q:?}, error={proj_err} at uv={uv:?}"
        );
        let normal_dot = sample.normal.dot(forward).abs();
        assert!(
            normal_dot < 1e-3,
            "silhouette sample at uv={uv:?} must satisfy |n·v_view| < 1e-3, got {normal_dot}"
        );
        assert!(
            point_in_face_uv(body, face, uv, tol),
            "silhouette sample uv={uv:?} must lie within the face trim"
        );
    }
}

#[test]
fn torus_silhouette_points_lie_on_surface_within_trim() {
    let body = make_torus_body(10.0, 3.0);
    assert!(matches!(body.surfaces[0], SurfaceDef::Torus { .. }));
    assert_curved_silhouettes_lie_on_surface(&body, ProjectionView::Front);
}

#[test]
fn revolution_silhouette_points_lie_on_surface_within_trim() {
    let body = make_revolution_body();
    assert!(matches!(body.surfaces[0], SurfaceDef::Revolution { .. }));
    assert_curved_silhouettes_lie_on_surface(&body, ProjectionView::Front);
}

#[test]
fn nurbs_silhouette_points_lie_on_surface_within_trim() {
    let body = make_nurbs_paraboloid_body();
    assert!(matches!(body.surfaces[0], SurfaceDef::Nurbs(_)));
    assert_curved_silhouettes_lie_on_surface(&body, ProjectionView::Front);
}

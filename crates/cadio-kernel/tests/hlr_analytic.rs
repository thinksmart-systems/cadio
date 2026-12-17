//! Falsifiable tests for pure analytic B-Rep HLR splitting and SurfaceEval occlusion.

#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use cadio_kernel::hlr::{
    ProjectedCurve2D, ProjectedEdgeKind, ProjectedSegment, ProjectionView, project_body,
    project_scene,
};
use cadio_kernel::{Limit, extrude_on};
use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Plane, Point3, Profile,
    Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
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

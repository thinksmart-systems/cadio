//! Integration tests for deterministic B-Rep Hidden-Line Removal (HLR).

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::boolean::{Hole, combine_cylinder, cut_through_hole};
use cadio_kernel::capability::BooleanOperation;
use cadio_kernel::hlr::{
    DrawingDimension, EngineeringDrawing, OrthographicSheet, ProjectedCurve2D, ProjectedEdgeKind,
    ProjectedSegment, ProjectionView, SectionPlane, TitleBlock, auto_annotate_projection,
    build_engineering_drawing, orthographic_sheet, project_body, project_scene,
    project_section_view,
};
use cadio_kernel::revolve::{plane_for, revolve, ring_profile};
use cadio_kernel::{KernelError, Limit, extrude, extrude_on};
use cadio_model::{
    Axis, Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop,
    NurbsCurve, NurbsSurface, Plane, Point3, Profile, Sense, Shell, SurfaceDef, SurfaceRef,
    Tolerance, Vector3, Vertex,
};

fn approx(a: f64, b: f64, eps: f64) {
    assert!(
        (a - b).abs() <= eps,
        "expected {a} to equal {b} within {eps} (diff {})",
        (a - b).abs()
    );
}

fn make_box(width: f64, depth: f64, height: f64) -> Body {
    extrude(
        &Profile::rectangle(width, depth),
        Limit::offset(height * 0.5),
        Limit::offset(height * 0.5),
        Tolerance::default(),
    )
    .expect("box body")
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
    .expect("positioned box")
}

fn make_cylinder(radius: f64, height: f64) -> Body {
    extrude(
        &Profile::circle(radius),
        Limit::offset(height * 0.5),
        Limit::offset(height * 0.5),
        Tolerance::default(),
    )
    .expect("cylinder body")
}

#[test]
fn axis_aligned_box_ortho_and_iso_projections() {
    let box_body = make_box(20.0, 10.0, 6.0);
    let tol = Tolerance::default();

    let front = project_body(&box_body, "box", ProjectionView::Front, tol);
    assert!(!front.is_empty());
    approx(front.bounds_min[0], -10.0, 1e-6);
    approx(front.bounds_max[0], 10.0, 1e-6);
    approx(front.bounds_min[1], -3.0, 1e-6);
    approx(front.bounds_max[1], 3.0, 1e-6);
    approx(front.bounds_size()[0], 20.0, 1e-6);
    approx(front.bounds_size()[1], 6.0, 1e-6);
    assert_eq!(front.segments.len(), 4, "front view has exact 4 edges");
    assert!(
        front
            .segments
            .iter()
            .all(|s| s.kind == ProjectedEdgeKind::Visible
                && matches!(s.curve, ProjectedCurve2D::Line { .. })),
        "front view has only visible lines, got {:?}",
        front.segments
    );

    let top = project_body(&box_body, "box", ProjectionView::Top, tol);
    approx(top.bounds_min[0], -10.0, 1e-6);
    approx(top.bounds_max[0], 10.0, 1e-6);
    approx(top.bounds_min[1], -5.0, 1e-6);
    approx(top.bounds_max[1], 5.0, 1e-6);
    assert_eq!(top.segments.len(), 4, "top view has exact 4 edges");
    assert!(
        top.segments
            .iter()
            .all(|s| s.kind == ProjectedEdgeKind::Visible),
        "top view has zero hidden diagonals"
    );

    let right = project_body(&box_body, "box", ProjectionView::Right, tol);
    approx(right.bounds_min[0], -5.0, 1e-6);
    approx(right.bounds_max[0], 5.0, 1e-6);
    approx(right.bounds_min[1], -3.0, 1e-6);
    approx(right.bounds_max[1], 3.0, 1e-6);
    assert_eq!(right.segments.len(), 4, "right view has exact 4 edges");
    assert!(
        right
            .segments
            .iter()
            .all(|s| s.kind == ProjectedEdgeKind::Visible),
        "right view has zero hidden diagonals"
    );

    let iso = project_body(&box_body, "box", ProjectionView::Iso, tol);
    let visible_count = iso
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Visible)
        .count();
    let hidden_count = iso
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Hidden)
        .count();
    assert_eq!(visible_count, 9, "iso box has 9 visible edges");
    assert_eq!(hidden_count, 3, "iso box has 3 hidden back-corner edges");
    assert_eq!(iso.segments.len(), 12, "iso box has no spurious diagonals");
}

#[test]
fn cylinder_silhouettes_and_end_caps() {
    let cyl = make_cylinder(5.0, 12.0);
    let tol = Tolerance::default();

    // Front view: top/bottom lines + 2 lateral Silhouette generators.
    let front = project_body(&cyl, "cyl", ProjectionView::Front, tol);
    approx(front.bounds_min[0], -5.0, 1e-6);
    approx(front.bounds_max[0], 5.0, 1e-6);
    approx(front.bounds_min[1], -6.0, 1e-6);
    approx(front.bounds_max[1], 6.0, 1e-6);

    let silhouettes: Vec<_> = front
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Silhouette)
        .collect();
    assert_eq!(
        silhouettes.len(),
        2,
        "cylinder front view has 2 lateral silhouettes, got {:?}",
        front.segments
    );
    let visible_lines: Vec<_> = front
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Visible)
        .collect();
    assert_eq!(
        visible_lines.len(),
        2,
        "cylinder front view has 2 visible end-cap lines"
    );
    assert!(
        front
            .segments
            .iter()
            .all(|s| s.kind != ProjectedEdgeKind::Hidden),
        "cylinder front view should have no hidden clutter"
    );

    // Top view: exact Circle end-cap, no lateral silhouettes.
    let top = project_body(&cyl, "cyl", ProjectionView::Top, tol);
    assert_eq!(top.segments.len(), 1, "top view collapses to 1 circle");
    assert_eq!(top.segments[0].kind, ProjectedEdgeKind::Visible);
    match top.segments[0].curve {
        ProjectedCurve2D::Circle { center, radius } => {
            approx(center[0], 0.0, 1e-9);
            approx(center[1], 0.0, 1e-9);
            approx(radius, 5.0, 1e-9);
        }
        other => panic!("expected exact Circle in top view, got {other:?}"),
    }

    // Iso view: foreshortened circles become polyline chords, plus 2 Silhouette generators.
    let iso = project_body(&cyl, "cyl", ProjectionView::Iso, tol);
    let iso_silhouettes = iso
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Silhouette)
        .count();
    assert_eq!(
        iso_silhouettes, 2,
        "cylinder iso view has 2 lateral silhouettes"
    );
    assert!(
        iso.segments
            .iter()
            .all(|s| matches!(s.curve, ProjectedCurve2D::Line { .. })),
        "foreshortened circular caps in iso are tessellated into Line chords"
    );
    assert!(
        iso.segments
            .iter()
            .any(|s| s.kind == ProjectedEdgeKind::Hidden),
        "rear half of bottom rim in iso must be Hidden"
    );
}

#[test]
fn box_with_through_and_blind_circular_bore() {
    let plate = make_box(20.0, 20.0, 6.0);
    let tol = Tolerance::default();

    // Through circular bore at origin with radius 4.
    let through_bore = cut_through_hole(&plate, Hole::at(0.0, 0.0, 4.0)).expect("through bore");
    let through_front = project_body(&through_bore, "plate_through", ProjectionView::Front, tol);
    let through_hidden: Vec<_> = through_front
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Hidden)
        .collect();
    assert_eq!(
        through_hidden.len(),
        2,
        "through bore side view has 2 hidden vertical bore walls, got {through_hidden:?}"
    );
    for seg in &through_hidden {
        match seg.curve {
            ProjectedCurve2D::Line { start, end } => {
                approx(start[0], end[0], 1e-6);
                assert!(
                    (start[0].abs() - 4.0).abs() <= 1e-5,
                    "bore wall at x = ±4, got {start:?}"
                );
                approx(start[1].min(end[1]), -3.0, 1e-5);
                approx(start[1].max(end[1]), 3.0, 1e-5);
            }
            other => panic!("expected Line for hidden bore wall, got {other:?}"),
        }
    }

    let through_top = project_body(&through_bore, "plate_through", ProjectionView::Top, tol);
    assert!(
        through_top.segments.iter().any(|s| {
            s.kind == ProjectedEdgeKind::Visible
                && matches!(
                    s.curve,
                    ProjectedCurve2D::Circle { center, radius }
                        if center[0].abs() <= 1e-9 && center[1].abs() <= 1e-9 && (radius - 4.0).abs() <= 1e-9
                )
        }),
        "top view shows Visible Circle for bore, got {:?}",
        through_top.segments
    );

    // Blind circular bore (pocket) from z = 3 down to z = 0.
    let tool = extrude_on(
        &Profile::circle(4.0),
        Plane::new(
            Point3::new(0.0, 0.0, 2.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(2.0),
        Limit::offset(2.0),
        tol,
    )
    .expect("pocket tool");
    let blind_bore = combine_cylinder(&plate, &tool, BooleanOperation::Removal, tol)
        .expect("blind circular bore");
    let blind_front = project_body(&blind_bore, "plate_blind", ProjectionView::Front, tol);
    let blind_hidden: Vec<_> = blind_front
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Hidden)
        .collect();
    assert_eq!(
        blind_hidden.len(),
        3,
        "blind bore side view has 2 vertical hidden walls + 1 hidden floor rim, got {blind_hidden:?}"
    );
    let blind_top = project_body(&blind_bore, "plate_blind", ProjectionView::Top, tol);
    assert!(
        blind_top.segments.iter().any(|s| {
            s.kind == ProjectedEdgeKind::Visible
                && matches!(s.curve, ProjectedCurve2D::Circle { radius, .. } if (radius - 4.0).abs() <= 1e-9)
        }),
        "blind bore top view shows Visible Circle"
    );
}

#[test]
fn two_body_partial_occlusion_splits_rear_bar() {
    let tol = Tolerance::default();
    // Front view looks along -Y (u=+X, v=+Z).
    // Near plate: x in [-4, 4], y in [8, 10], z in [-5, 5].
    let plate = make_box_at(0.0, 9.0, 0.0, 8.0, 2.0, 10.0);
    // Rear bar: x in [-10, 10], y in [0, 2], z in [-1, 1].
    let bar = make_box_at(0.0, 1.0, 0.0, 20.0, 2.0, 2.0);

    let proj = project_scene(
        &[("plate", &plate), ("bar", &bar)],
        ProjectionView::Front,
        tol,
    );

    let bar_visible: Vec<_> = proj
        .segments
        .iter()
        .filter(|s| s.source_body == "bar" && s.kind == ProjectedEdgeKind::Visible)
        .collect();
    let bar_hidden: Vec<_> = proj
        .segments
        .iter()
        .filter(|s| s.source_body == "bar" && s.kind == ProjectedEdgeKind::Hidden)
        .collect();

    assert!(
        !bar_visible.is_empty(),
        "rear bar must remain Visible outside the plate"
    );
    assert!(
        !bar_hidden.is_empty(),
        "rear bar must have Hidden segments behind the plate"
    );

    // Verify top/bottom horizontal edges of bar (z = ±1) split cleanly at x = -4 and x = +4.
    let top_visible_count = bar_visible
        .iter()
        .filter(|s| {
            matches!(
                s.curve,
                ProjectedCurve2D::Line { start, end }
                    if (start[1] - 1.0).abs() <= 1e-6 && (end[1] - 1.0).abs() <= 1e-6
            )
        })
        .count();
    let top_hidden_count = bar_hidden
        .iter()
        .filter(|s| {
            matches!(
                s.curve,
                ProjectedCurve2D::Line { start, end }
                    if (start[1] - 1.0).abs() <= 1e-6 && (end[1] - 1.0).abs() <= 1e-6
            )
        })
        .count();
    assert_eq!(
        top_visible_count, 2,
        "bar top edge splits into 2 Visible outer segments ([-10,-4] and [4,10])"
    );
    assert_eq!(
        top_hidden_count, 1,
        "bar top edge has 1 Hidden segment behind plate ([-4,4])"
    );
}

#[test]
fn cone_and_sphere_silhouettes_and_orthographic_sheet() {
    let tol = Tolerance::default();

    // Conical frustum revolved about Z: inner=0.5..outer=4 at z=0 tapering to top=2 at z=6.
    let frustum = revolve(
        &ring_profile(0.5, 4.0, 2.0, 6.0),
        plane_for(Axis::Z),
        Axis::Z,
        tol,
    )
    .expect("conical frustum");
    let sheet: OrthographicSheet = orthographic_sheet(&[("cone", &frustum)], tol);
    let cone_silhouettes = sheet
        .front
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Silhouette)
        .count();
    assert!(
        cone_silhouettes >= 2,
        "conical frustum front view has lateral Silhouette generators, got {:?}",
        sheet.front.segments
    );
    assert!(
        sheet
            .top
            .segments
            .iter()
            .any(|s| s.kind == ProjectedEdgeKind::Visible
                && matches!(s.curve, ProjectedCurve2D::Circle { .. })),
        "frustum top view has Visible Circle rims"
    );

    // Sphere built from two hemispheres sharing the equator.
    let radius = 5.0;
    let quarter = std::f64::consts::FRAC_PI_2;
    let curves: Vec<CurveDef> = (0..4usize)
        .map(|step| CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, 0.0),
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
                radius * (step as f64 * quarter).cos(),
                radius * (step as f64 * quarter).sin(),
                0.0,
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
    let ball = Body {
        id: EntityId::new(1),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    domain: None,
                    id: EntityId::new(2),
                    surface: cadio_model::SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![walk(Sense::Forward)],
                    tolerance: tol,
                },
                Face {
                    domain: None,
                    id: EntityId::new(3),
                    surface: cadio_model::SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![walk(Sense::Reversed)],
                    tolerance: tol,
                },
            ],
        }],
        edges,
        vertices,
        surfaces: vec![SurfaceDef::sphere(Point3::new(0.0, 0.0, 0.0), radius)],
        curves,
        tolerance: tol,
    };
    let ball_front = project_body(&ball, "ball", ProjectionView::Front, tol);
    assert_eq!(ball_front.segments.len(), 1);
    assert_eq!(ball_front.segments[0].kind, ProjectedEdgeKind::Silhouette);
    assert!(matches!(
        ball_front.segments[0].curve,
        ProjectedCurve2D::Circle { center, radius: r }
            if center[0].abs() <= 1e-9 && center[1].abs() <= 1e-9 && (r - 5.0).abs() <= 1e-9
    ));
}

#[test]
fn deterministic_byte_for_byte_projection() {
    let tol = Tolerance::default();
    let plate = make_box_at(0.0, 9.0, 0.0, 8.0, 2.0, 10.0);
    let cyl = make_cylinder(4.0, 12.0);
    let scene = [("plate", &plate), ("cyl", &cyl)];

    let first = orthographic_sheet(&scene, tol);
    let second = orthographic_sheet(&scene, tol);
    assert_eq!(first, second);

    let first_json = serde_json::to_vec(&first).expect("serialize first");
    let second_json = serde_json::to_vec(&second).expect("serialize second");
    assert_eq!(first_json, second_json, "HLR output must be byte-identical");
}

#[test]
fn section_plane_constructors_and_validation() {
    let err = SectionPlane::new([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]).unwrap_err();
    assert!(matches!(err, KernelError::Degenerate { .. }));

    let non_finite = SectionPlane::new([f64::NAN, 0.0, 0.0], [0.0, 0.0, 1.0]).unwrap_err();
    assert!(matches!(non_finite, KernelError::Degenerate { .. }));

    let custom = SectionPlane::new([1.0, 2.0, 3.0], [0.0, 3.0, 4.0]).expect("valid plane");
    approx(custom.origin[0], 1.0, 1e-12);
    approx(custom.normal[0], 0.0, 1e-12);
    approx(custom.normal[1], 0.6, 1e-12);
    approx(custom.normal[2], 0.8, 1e-12);

    let xy = SectionPlane::xy(2.5);
    assert_eq!(xy.origin, [0.0, 0.0, 2.5]);
    assert_eq!(xy.normal, [0.0, 0.0, 1.0]);

    let xz = SectionPlane::xz(-1.5);
    assert_eq!(xz.origin, [0.0, -1.5, 0.0]);
    assert_eq!(xz.normal, [0.0, 1.0, 0.0]);

    let yz = SectionPlane::yz(3.0);
    assert_eq!(yz.origin, [3.0, 0.0, 0.0]);
    assert_eq!(yz.normal, [1.0, 0.0, 0.0]);
}

#[test]
fn section_view_bored_plate_and_cylinder_assembly() {
    let tol = Tolerance::default();
    let plate = make_box(20.0, 20.0, 6.0);
    let bored = cut_through_hole(&plate, Hole::at(0.0, 0.0, 4.0)).expect("bored plate");
    let pin = make_cylinder(2.0, 10.0);
    let scene = [("plate", &bored), ("pin", &pin)];

    let section_front =
        project_section_view(&scene, SectionPlane::xz(0.0), ProjectionView::Front, tol);
    assert!(!section_front.is_empty());

    let plate_hatches: Vec<_> = section_front
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Hatch && s.source_body == "plate")
        .collect();
    let pin_hatches: Vec<_> = section_front
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Hatch && s.source_body == "pin")
        .collect();
    assert!(
        !plate_hatches.is_empty(),
        "bored plate cut region must emit 45-degree hatch segments"
    );
    assert!(
        !pin_hatches.is_empty(),
        "cylinder pin cut region must emit 45-degree hatch segments"
    );

    for seg in section_front
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Hatch)
    {
        match seg.curve {
            ProjectedCurve2D::Line { start, end } => {
                let dx = end[0] - start[0];
                let dy = end[1] - start[1];
                assert!(dx > 0.0 && dy > 0.0, "hatch must advance along +45 deg");
                approx(dx, dy, 1e-8);
                // Plate material is |x| in [4, 10]; pin material is |x| in [0, 2].
                // Neither should enter the annular clearance gap |x| in (2.05, 3.95).
                if seg.source_body == "plate" {
                    assert!(
                        (start[0] >= 4.0 - 1e-4 && end[0] <= 10.0 + 1e-4)
                            || (start[0] >= -10.0 - 1e-4 && end[0] <= -4.0 + 1e-4),
                        "plate hatch must stay outside bore, got {start:?} -> {end:?}"
                    );
                } else if seg.source_body == "pin" {
                    assert!(
                        start[0] >= -2.0 - 1e-4 && end[0] <= 2.0 + 1e-4,
                        "pin hatch must stay inside pin width, got {start:?} -> {end:?}"
                    );
                }
            }
            other => panic!("expected Line for Hatch, got {other:?}"),
        }
    }

    // Horizontal section cut through bored plate reveals circular cut hole + 45-deg hatch.
    let section_top = project_section_view(
        &[("plate", &bored)],
        SectionPlane::xy(0.0),
        ProjectionView::Top,
        tol,
    );
    assert!(
        section_top.segments.iter().any(|s| {
            s.kind == ProjectedEdgeKind::Visible
                && matches!(
                    s.curve,
                    ProjectedCurve2D::Circle { center, radius }
                        if center[0].abs() <= 1e-6 && center[1].abs() <= 1e-6 && (radius - 4.0).abs() <= 1e-4
                )
        }),
        "horizontal section cut must preserve circular bore boundary"
    );
    for seg in section_top
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Hatch)
    {
        if let ProjectedCurve2D::Line { start, end } = seg.curve {
            let mid = [0.5 * (start[0] + end[0]), 0.5 * (start[1] + end[1])];
            let r_mid = mid[0].hypot(mid[1]);
            assert!(
                r_mid >= 4.0 - 1e-2,
                "hatch midpoint must lie outside circular bore, got r={r_mid}"
            );
        }
    }

    // Byte-for-byte determinism check.
    let again = project_section_view(&scene, SectionPlane::xz(0.0), ProjectionView::Front, tol);
    assert_eq!(
        serde_json::to_vec(&section_front).expect("serialize 1"),
        serde_json::to_vec(&again).expect("serialize 2")
    );

    // Section plane completely behind the retained half-space produces an empty projection.
    let empty_cut =
        project_section_view(&scene, SectionPlane::xz(-50.0), ProjectionView::Front, tol);
    assert!(empty_cut.is_empty());
}

#[test]
fn auto_annotate_projection_dimensions_and_circular_features() {
    let tol = Tolerance::default();
    let plate = make_box(20.0, 12.0, 6.0);
    let bored = cut_through_hole(&plate, Hole::at(2.0, -1.0, 3.0)).expect("off-center bore");
    let top = project_body(&bored, "plate", ProjectionView::Top, tol);

    let ann = auto_annotate_projection(&top);
    let linear: Vec<_> = ann
        .dimensions
        .iter()
        .filter_map(|d| match d {
            DrawingDimension::Linear { value, label, .. } => Some((*value, label.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(linear.len(), 2, "expected overall width and height");
    approx(linear[0].0, 20.0, 1e-6);
    assert_eq!(linear[0].1, "20.00");
    approx(linear[1].0, 12.0, 1e-6);
    assert_eq!(linear[1].1, "12.00");

    let diameters: Vec<_> = ann
        .dimensions
        .iter()
        .filter_map(|d| match d {
            DrawingDimension::Diameter {
                center,
                radius,
                value,
                label,
                ..
            } => Some((*center, *radius, *value, label.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(diameters.len(), 1, "expected 1 bore diameter callout");
    approx(diameters[0].0[0], 2.0, 1e-6);
    approx(diameters[0].0[1], -1.0, 1e-6);
    approx(diameters[0].1, 3.0, 1e-6);
    approx(diameters[0].2, 6.0, 1e-6);
    assert_eq!(diameters[0].3, "Ø6.00");

    let centerlines: Vec<_> = ann
        .dimensions
        .iter()
        .filter_map(|d| match d {
            DrawingDimension::Centerline { start, end } => Some((*start, *end)),
            _ => None,
        })
        .collect();
    assert_eq!(centerlines.len(), 2, "expected orthogonal centerline pair");
    // Horizontal centerline at y = -1.0, vertical centerline at x = 2.0.
    approx(centerlines[0].0[1], -1.0, 1e-6);
    approx(centerlines[0].1[1], -1.0, 1e-6);
    assert!(centerlines[0].1[0] > centerlines[0].0[0]);
    approx(centerlines[1].0[0], 2.0, 1e-6);
    approx(centerlines[1].1[0], 2.0, 1e-6);
    assert!(centerlines[1].1[1] > centerlines[1].0[1]);

    // Deduplicate identical (center, radius) circles and share orthogonal centerlines across
    // concentric radii (including paired semicircle arcs).
    let synthetic = cadio_kernel::hlr::DrawingProjection {
        view: ProjectionView::Top,
        bounds_min: [-10.0, -10.0],
        bounds_max: [10.0, 10.0],
        segments: vec![
            ProjectedSegment {
                curve: ProjectedCurve2D::Circle {
                    center: [0.0, 0.0],
                    radius: 4.0,
                },
                kind: ProjectedEdgeKind::Visible,
                source_body: "b".to_owned(),
                source_edge: None,
            },
            ProjectedSegment {
                curve: ProjectedCurve2D::Circle {
                    center: [0.0, 0.0],
                    radius: 4.0,
                },
                kind: ProjectedEdgeKind::Hidden,
                source_body: "b".to_owned(),
                source_edge: None,
            },
            ProjectedSegment {
                curve: ProjectedCurve2D::Arc {
                    center: [0.0, 0.0],
                    radius: 8.0,
                    start_angle: 0.0,
                    end_angle: std::f64::consts::PI,
                    ccw: true,
                },
                kind: ProjectedEdgeKind::Visible,
                source_body: "b".to_owned(),
                source_edge: None,
            },
            ProjectedSegment {
                curve: ProjectedCurve2D::Arc {
                    center: [0.0, 0.0],
                    radius: 8.0,
                    start_angle: std::f64::consts::PI,
                    end_angle: std::f64::consts::TAU,
                    ccw: true,
                },
                kind: ProjectedEdgeKind::Hidden,
                source_body: "b".to_owned(),
                source_edge: None,
            },
        ],
    };
    let syn_ann = auto_annotate_projection(&synthetic);
    let syn_diameters: Vec<_> = syn_ann
        .dimensions
        .iter()
        .filter(|d| matches!(d, DrawingDimension::Diameter { .. }))
        .collect();
    let syn_centerlines: Vec<_> = syn_ann
        .dimensions
        .iter()
        .filter(|d| matches!(d, DrawingDimension::Centerline { .. }))
        .collect();
    assert_eq!(
        syn_diameters.len(),
        2,
        "deduplicate duplicate r=4, keep r=4 and r=8"
    );
    assert_eq!(
        syn_centerlines.len(),
        2,
        "concentric circles share one orthogonal centerline pair"
    );
}

#[test]
fn build_engineering_drawing_with_and_without_section() {
    let tol = Tolerance::default();
    let plate = make_box(20.0, 16.0, 6.0);
    let bored = cut_through_hole(&plate, Hole::at(0.0, 0.0, 4.0)).expect("bored plate");

    let defaults = TitleBlock::default();
    assert_eq!(defaults.unit_label, "mm");
    assert_eq!(defaults.scale_label, "1:1");

    let tb = TitleBlock {
        title: "Mounting Plate".to_owned(),
        part_number: "MP-22".to_owned(),
        author: "Cadio".to_owned(),
        revision: "B".to_owned(),
        unit_label: "mm".to_owned(),
        scale_label: "1:1".to_owned(),
    };

    let no_sec: EngineeringDrawing =
        build_engineering_drawing(&[("plate", &bored)], tb.clone(), None, tol);
    assert_eq!(no_sec.title_block, tb);
    assert!(no_sec.section.is_none());
    assert!(no_sec.section_annotations.is_none());
    assert!(!no_sec.front_annotations.dimensions.is_empty());
    assert!(
        no_sec
            .top_annotations
            .dimensions
            .iter()
            .any(|d| matches!(d, DrawingDimension::Diameter { label, .. } if label == "Ø8.00"))
    );
    assert!(!no_sec.right_annotations.dimensions.is_empty());

    let with_sec = build_engineering_drawing(
        &[("plate", &bored)],
        tb,
        Some((SectionPlane::xz(0.0), ProjectionView::Front)),
        tol,
    );
    let sec_proj = with_sec.section.expect("section projection present");
    assert!(
        sec_proj
            .segments
            .iter()
            .any(|s| s.kind == ProjectedEdgeKind::Hatch)
    );
    let sec_ann = with_sec
        .section_annotations
        .expect("section annotations present");
    assert!(
        sec_ann
            .dimensions
            .iter()
            .any(|d| matches!(d, DrawingDimension::Linear { .. }))
    );
}

fn single_face_body(surface: SurfaceDef, domain: Option<Domain>) -> Body {
    Body {
        id: EntityId::new(1),
        kind: BodyKind::Solid,
        sweep: None,
        vertices: Vec::new(),
        edges: Vec::new(),
        curves: Vec::new(),
        surfaces: vec![surface],
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(2),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: Vec::new(),
                domain,
                tolerance: Tolerance::default(),
            }],
        }],
        tolerance: Tolerance::default(),
    }
}

fn make_torus_body(major: f64, minor: f64) -> Body {
    single_face_body(
        SurfaceDef::torus(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            major,
            minor,
        ),
        Some(Domain::new(
            0.0,
            std::f64::consts::TAU,
            0.0,
            std::f64::consts::TAU,
        )),
    )
}

fn make_vase_revolution_body() -> Body {
    let control = vec![
        Point3::new(2.0, 0.0, 0.0),
        Point3::new(4.0, 0.0, 1.2),
        Point3::new(0.8, 0.0, 2.4),
        Point3::new(2.2, 0.0, 3.6),
    ];
    let curve = NurbsCurve::new(
        3,
        control,
        vec![1.0; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .expect("cubic generator");
    single_face_body(
        SurfaceDef::revolution(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            CurveDef::Nurbs(curve),
        ),
        Some(Domain::new(0.0, std::f64::consts::TAU, 0.0, 1.0)),
    )
}

fn make_curved_extrusion_body() -> Body {
    let generator = CurveDef::Ellipse {
        centre: Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
        x_axis: Vector3::new(1.0, 0.0, 0.0),
        major: 5.0,
        minor: 3.0,
        start: 0.0,
        span: std::f64::consts::TAU,
    };
    single_face_body(
        SurfaceDef::Extrusion {
            generator: Box::new(generator),
            direction: Vector3::new(0.0, 0.0, 1.0),
        },
        Some(Domain::new(0.0, 1.0, 0.0, 6.0)),
    )
}

fn make_paraboloid_nurbs_body() -> Body {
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

#[test]
fn torus_silhouettes_front_top_and_iso_views() {
    let torus = make_torus_body(10.0, 3.0);
    let tol = Tolerance::default();

    let front = project_body(&torus, "torus", ProjectionView::Front, tol);
    let front_sil: Vec<_> = front
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Silhouette)
        .collect();
    assert!(
        !front_sil.is_empty(),
        "torus front view must emit silhouettes"
    );
    approx(front.bounds_min[0], -13.0, 0.15);
    approx(front.bounds_max[0], 13.0, 0.15);
    approx(front.bounds_min[1], -3.0, 0.15);
    approx(front.bounds_max[1], 3.0, 0.15);

    let top = project_body(&torus, "torus", ProjectionView::Top, tol);
    let top_sil: Vec<_> = top
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Silhouette)
        .collect();
    assert!(!top_sil.is_empty(), "torus top view must emit silhouettes");
    approx(top.bounds_min[0], -13.0, 0.15);
    approx(top.bounds_max[0], 13.0, 0.15);
    approx(top.bounds_min[1], -13.0, 0.15);
    approx(top.bounds_max[1], 13.0, 0.15);
    let mut has_inner_hole = false;
    let mut has_outer_ring = false;
    for seg in &top_sil {
        if let ProjectedCurve2D::Line { start, end } = seg.curve {
            let len = ((end[0] - start[0]).powi(2) + (end[1] - start[1]).powi(2)).sqrt();
            assert!(len < 2.0, "no spurious chord spikes in top view: len={len}");
            let r = (start[0].powi(2) + start[1].powi(2)).sqrt();
            if (r - 7.0).abs() < 0.25 {
                has_inner_hole = true;
            }
            if (r - 13.0).abs() < 0.25 {
                has_outer_ring = true;
            }
        }
    }
    assert!(has_inner_hole, "torus top view must capture inner hole r=7");
    assert!(
        has_outer_ring,
        "torus top view must capture outer ring r=13"
    );

    let iso = project_body(&torus, "torus", ProjectionView::Iso, tol);
    let iso_sil: Vec<_> = iso
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Silhouette)
        .collect();
    assert!(!iso_sil.is_empty(), "torus iso view must emit silhouettes");
    for seg in &iso_sil {
        if let ProjectedCurve2D::Line { start, end } = seg.curve {
            let len = ((end[0] - start[0]).powi(2) + (end[1] - start[1]).powi(2)).sqrt();
            assert!(len < 2.0, "no spurious chord spikes in iso view: len={len}");
        }
    }
}

#[test]
fn revolution_vase_curved_silhouette_profile() {
    let vase = make_vase_revolution_body();
    let tol = Tolerance::default();
    let front = project_body(&vase, "vase", ProjectionView::Front, tol);
    let sil: Vec<_> = front
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Silhouette)
        .collect();
    assert!(!sil.is_empty(), "revolution vase must emit silhouettes");
    approx(front.bounds_min[1], 0.0, 0.1);
    approx(front.bounds_max[1], 3.6, 0.1);
    // Curved waist/belly profile: outer radius exceeds 2.2 at the belly and dips below 2.0 at the waist.
    let mut min_abs_x = f64::INFINITY;
    let mut max_abs_x = 0.0_f64;
    for seg in &sil {
        if let ProjectedCurve2D::Line { start, end } = seg.curve {
            min_abs_x = min_abs_x.min(start[0].abs()).min(end[0].abs());
            max_abs_x = max_abs_x.max(start[0].abs()).max(end[0].abs());
        }
    }
    assert!(
        min_abs_x < 1.9,
        "vase waist must dip below r=1.9 (start=2.0), got {min_abs_x}"
    );
    assert!(
        max_abs_x > 2.6,
        "vase belly must bulge past r=2.6 (end=2.2), got {max_abs_x}"
    );
}

#[test]
fn extrusion_and_nurbs_curved_silhouettes() {
    let tol = Tolerance::default();

    let ext = make_curved_extrusion_body();
    let ext_front = project_body(&ext, "elliptical_extrusion", ProjectionView::Front, tol);
    let ext_sil: Vec<_> = ext_front
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Silhouette)
        .collect();
    assert!(
        !ext_sil.is_empty(),
        "curved extrusion must emit silhouettes"
    );
    approx(ext_front.bounds_min[0], -5.0, 0.15);
    approx(ext_front.bounds_max[0], 5.0, 0.15);
    approx(ext_front.bounds_min[1], 0.0, 0.15);
    approx(ext_front.bounds_max[1], 6.0, 0.15);

    let patch = make_paraboloid_nurbs_body();
    let patch_front = project_body(&patch, "paraboloid", ProjectionView::Front, tol);
    let patch_sil: Vec<_> = patch_front
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Silhouette)
        .collect();
    assert!(
        !patch_sil.is_empty(),
        "nurbs paraboloid must emit silhouettes"
    );
    approx(patch_front.bounds_min[0], -4.0, 0.25);
    approx(patch_front.bounds_max[0], 4.0, 0.25);
}

#[test]
fn torus_silhouette_occlusion_by_front_plate() {
    let tol = Tolerance::default();
    let torus = make_torus_body(10.0, 3.0);
    // Front view looks along -Y (depth = -y), so y = +20 is in front of y = 0.
    let plate = make_box_at(0.0, 20.0, 0.0, 14.0, 2.0, 12.0);
    let proj = project_scene(
        &[("plate", &plate), ("torus", &torus)],
        ProjectionView::Front,
        tol,
    );

    let torus_sil = proj
        .segments
        .iter()
        .filter(|s| s.source_body == "torus" && s.kind == ProjectedEdgeKind::Silhouette)
        .count();
    let torus_hidden = proj
        .segments
        .iter()
        .filter(|s| s.source_body == "torus" && s.kind == ProjectedEdgeKind::Hidden)
        .count();
    assert!(
        torus_sil > 0,
        "unoccluded outer torus wings remain Silhouette"
    );
    assert!(
        torus_hidden > 0,
        "plate-occluded torus silhouettes become Hidden"
    );
}

#[test]
fn curved_silhouette_projections_are_k0_deterministic() {
    let tol = Tolerance::default();
    for (name, body) in [
        ("torus", make_torus_body(10.0, 3.0)),
        ("vase", make_vase_revolution_body()),
        ("extrusion", make_curved_extrusion_body()),
        ("nurbs", make_paraboloid_nurbs_body()),
    ] {
        for view in [ProjectionView::Front, ProjectionView::Iso] {
            let a = project_body(&body, name, view, tol);
            let b = project_body(&body, name, view, tol);
            assert_eq!(a, b, "K0 determinism failed for {name} in {view:?}");
        }
    }
}

fn make_trimmed_half_torus_body(major: f64, minor: f64) -> Body {
    let centre = Point3::new(0.0, 0.0, 0.0);
    let axis = Vector3::new(0.0, 0.0, 1.0);
    let outer_r = major + minor;
    let inner_r = major - minor;
    let outer_pt = Point3::new(outer_r, 0.0, 0.0);
    let inner_pt = Point3::new(inner_r, 0.0, 0.0);
    let outer_curve = CurveDef::circle(centre, axis, outer_r);
    let inner_curve = CurveDef::circle(centre, axis, inner_r);
    Body {
        id: EntityId::new(10),
        kind: BodyKind::Sheet,
        sweep: None,
        vertices: vec![
            Vertex {
                id: EntityId::new(11),
                point: outer_pt,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: EntityId::new(12),
                point: inner_pt,
                tolerance: Tolerance::default(),
            },
        ],
        edges: vec![
            Edge {
                id: EntityId::new(13),
                curve: CurveRef(0),
                vertices: [EntityId::new(11), EntityId::new(11)],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: EntityId::new(14),
                curve: CurveRef(1),
                vertices: [EntityId::new(12), EntityId::new(12)],
                tolerance: Tolerance::default(),
            },
        ],
        curves: vec![outer_curve, inner_curve],
        surfaces: vec![SurfaceDef::torus(centre, axis, major, minor)],
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(15),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![
                    Loop {
                        coedges: vec![Coedge {
                            edge: EntityId::new(13),
                            sense: Sense::Forward,
                            pcurve: None,
                        }],
                        split: None,
                        internal: false,
                    },
                    Loop {
                        coedges: vec![Coedge {
                            edge: EntityId::new(14),
                            sense: Sense::Reversed,
                            pcurve: None,
                        }],
                        split: None,
                        internal: false,
                    },
                ],
                domain: Some(Domain::new(
                    0.0,
                    std::f64::consts::TAU,
                    std::f64::consts::PI,
                    std::f64::consts::TAU,
                )),
                tolerance: Tolerance::default(),
            }],
        }],
        tolerance: Tolerance::default(),
    }
}

#[test]
fn trimmed_torus_seam_crossing_and_visible_edge_dedup() {
    let tol = Tolerance::default();
    let half_torus = make_trimmed_half_torus_body(10.0, 3.0);

    // Top view: the two Visible B-Rep boundary circles (r=13 and r=7) coincide with the
    // torus silhouettes at v=0 and v=pi; Visible must subsume all coincident Silhouette chords.
    let top = project_body(&half_torus, "half_torus", ProjectionView::Top, tol);
    let top_visible_circles: Vec<f64> = top
        .segments
        .iter()
        .filter_map(|s| match (s.kind, &s.curve) {
            (ProjectedEdgeKind::Visible, ProjectedCurve2D::Circle { radius, .. }) => Some(*radius),
            _ => None,
        })
        .collect();
    assert_eq!(top_visible_circles.len(), 2, "must keep both rim circles");
    let top_sil = top
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Silhouette)
        .count();
    assert_eq!(
        top_sil, 0,
        "Visible rim circles must subsume coincident Silhouette chords"
    );

    // Front view: trimmed to z <= 0 (v in [pi, TAU]) with !face.loops.is_empty().
    let front = project_body(&half_torus, "half_torus", ProjectionView::Front, tol);
    let front_sil: Vec<_> = front
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Silhouette)
        .collect();
    assert!(
        !front_sil.is_empty(),
        "trimmed half-torus front view must emit silhouettes"
    );
    approx(front.bounds_min[1], -3.0, 0.15);
    approx(front.bounds_max[1], 0.0, 0.05);
    for seg in &front_sil {
        if let ProjectedCurve2D::Line { start, end } = seg.curve {
            assert!(
                start[1] <= 0.05 && end[1] <= 0.05,
                "silhouette must stay inside trimmed z <= 0 region: {start:?} -> {end:?}"
            );
        }
    }

    // Iso view: curved silhouette crosses u = 0 / TAU under trim with zero seam-wrap chord spikes.
    let iso = project_body(&half_torus, "half_torus", ProjectionView::Iso, tol);
    let iso_sil: Vec<_> = iso
        .segments
        .iter()
        .filter(|s| s.kind == ProjectedEdgeKind::Silhouette)
        .collect();
    assert!(
        !iso_sil.is_empty(),
        "trimmed half-torus iso view must emit silhouettes"
    );
    for seg in &iso_sil {
        if let ProjectedCurve2D::Line { start, end } = seg.curve {
            let len = ((end[0] - start[0]).powi(2) + (end[1] - start[1]).powi(2)).sqrt();
            assert!(
                len < 2.0,
                "trimmed half-torus iso must have zero seam-wrap chord spikes: len={len}"
            );
        }
    }
}

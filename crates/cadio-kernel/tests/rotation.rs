//! Turning a body: the same shape, facing another way.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::mass::volume;
use cadio_kernel::{Limit, extrude};
use cadio_model::{Body, Profile, SurfaceDef, Tolerance};

fn plate(width: f64, depth: f64) -> Body {
    extrude(
        &Profile::rectangle(width, depth),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a plate")
}

fn bounds(body: &Body) -> (f64, f64, f64, f64) {
    let mut x0 = f64::INFINITY;
    let mut x1 = f64::NEG_INFINITY;
    let mut y0 = f64::INFINITY;
    let mut y1 = f64::NEG_INFINITY;
    for vertex in &body.vertices {
        x0 = x0.min(vertex.point.x);
        x1 = x1.max(vertex.point.x);
        y0 = y0.min(vertex.point.y);
        y1 = y1.max(vertex.point.y);
    }
    (x0, x1, y0, y1)
}

#[test]
fn a_turned_body_keeps_its_volume_faces_and_edges() {
    let plate = plate(20.0, 10.0);
    let turned = plate.rotated(90.0);
    assert!((volume(&turned) - volume(&plate)).abs() < 1e-9);
    assert_eq!(turned.face_count(), plate.face_count());
    assert_eq!(turned.edges.len(), plate.edges.len());
    for (before, after) in plate.vertices.iter().zip(&turned.vertices) {
        assert_eq!(before.id, after.id, "identity does not turn");
    }
}

#[test]
fn a_quarter_turn_swaps_the_bounding_box() {
    let plate = plate(20.0, 10.0);
    let (x0, x1, y0, y1) = bounds(&plate);
    let turned = bounds(&plate.rotated(90.0));
    assert!((turned.0 - y0).abs() < 1e-9 && (turned.1 - y1).abs() < 1e-9);
    assert!((turned.2 + x1).abs() < 1e-9 && (turned.3 + x0).abs() < 1e-9);
}

#[test]
fn a_turned_cylinder_keeps_its_axis_turned() {
    let cylinder = extrude(
        &Profile::circle(5.0),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a cylinder");
    let turned = cylinder.rotated(30.0);
    let axis = |body: &Body| {
        body.surfaces
            .iter()
            .find_map(|surface| match surface {
                SurfaceDef::Cylinder { axis, .. } => Some(*axis),
                _ => None,
            })
            .expect("a cylindrical wall")
    };
    let before = axis(&cylinder);
    let after = axis(&turned);
    let expect = cadio_model::Vector3::new(
        before.x * 30.0_f64.to_radians().cos() - before.y * 30.0_f64.to_radians().sin(),
        before.x * 30.0_f64.to_radians().sin() + before.y * 30.0_f64.to_radians().cos(),
        before.z,
    );
    assert!((after.x - expect.x).abs() < 1e-12);
    assert!((after.y - expect.y).abs() < 1e-12);
    assert!((after.z - expect.z).abs() < 1e-12);
    assert!((volume(&turned) - volume(&cylinder)).abs() < 1e-9);
}

/// A partial arc is not a whole one: a circle's parametrisation is read off its normal's basis,
/// so turning the normal changes where the arc's own start angle points. A rigid turn has to
/// land every sample where the turn puts it, which is what the curve's start is recomputed from.
#[test]
fn a_partial_arc_lands_where_a_rigid_turn_puts_it() {
    use cadio_model::{CurveDef, Point3, Vector3};

    let arc = CurveDef::Circle {
        centre: Point3::new(10.0, 0.0, 3.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
        radius: 5.0,
        start: 0.4,
        span: 1.2,
    };
    let degrees = 90.0;
    let turned = arc.rotated(degrees);
    let (cos, sin) = (degrees.to_radians().cos(), degrees.to_radians().sin());
    for step in 0..=10 {
        let t = step as f64 / 10.0;
        let before = arc.point_at(t);
        let after = turned.point_at(t);
        let expect = Point3::new(
            before.x * cos - before.y * sin,
            before.x * sin + before.y * cos,
            before.z,
        );
        assert!(
            after.distance(expect) < 1e-9,
            "at {t}: {after:?} against {expect:?}"
        );
    }
    // And a whole circle stays the same circle, whichever way its parametrisation runs.
    let circle = CurveDef::circle(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0), 4.0);
    let turned = circle.rotated(45.0);
    for step in 0..12 {
        let point = turned.point_at(step as f64 / 12.0);
        assert!((point.distance(circle.point_at(0.0)) - 0.0).abs() > 0.0);
        assert!((point.x.hypot(point.y) - 4.0).abs() < 1e-9);
    }
}

/// A turn about x stands a plate on its edge: its height becomes its depth, and its volume is
/// untouched.
#[test]
fn a_turn_about_x_stands_a_plate_on_its_edge() {
    use cadio_model::Axis;
    let plate = plate(40.0, 20.0);
    let (x0, x1, y0, y1) = bounds(&plate);
    let stood = bounds(&plate.rotated_about(Axis::X, 90.0));
    // The plate's depth becomes its height, so x is untouched and the y span goes to z.
    // x is untouched; the plate's depth becomes its height, and its thickness becomes its depth.
    assert!((stood.0 - x0).abs() < 1e-9 && (stood.1 - x1).abs() < 1e-9);
    assert!(
        (stood.2 + 2.0).abs() < 1e-9 && (stood.3 - 2.0).abs() < 1e-9,
        "{stood:?}"
    );
    let thickness = y1 - y0;
    assert!(thickness > 0.0);
    assert!((volume(&plate.rotated_about(Axis::X, 90.0)) - volume(&plate)).abs() < 1e-9);
    let mesh = cadio_kernel::tessellate::tessellate(
        &plate.rotated_about(Axis::X, 90.0),
        Tolerance::default(),
    )
    .expect("a mesh");
    assert!(cadio_kernel::tessellate::is_closed(&mesh));
}

/// A turn about y turns a plate's length into its height.
#[test]
fn a_turn_about_y_turns_length_into_height() {
    use cadio_model::Axis;
    let plate = plate(40.0, 20.0);
    let turned = plate.rotated_about(Axis::Y, 90.0);
    assert!((volume(&turned) - volume(&plate)).abs() < 1e-9);
    assert_eq!(turned.face_count(), plate.face_count());
    let mesh = cadio_kernel::tessellate::tessellate(&turned, Tolerance::default()).expect("a mesh");
    assert!(cadio_kernel::tessellate::is_closed(&mesh));
}

/// A partial arc lands where a rigid turn puts it, about each axis.
#[test]
fn a_partial_arc_lands_where_a_turn_about_any_axis_puts_it() {
    use cadio_model::{Axis, CurveDef, Point3, Vector3};
    let arc = CurveDef::Circle {
        centre: Point3::new(10.0, 0.0, 3.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
        radius: 5.0,
        start: 0.4,
        span: 1.2,
    };
    for (axis, degrees) in [
        (Axis::X, 90.0),
        (Axis::Y, 90.0),
        (Axis::Z, 45.0),
        (Axis::X, -30.0),
    ] {
        let turned = arc.rotated_about(axis, degrees);
        let radians = degrees.to_radians();
        let (sin, cos) = radians.sin_cos();
        for step in 0..=6 {
            let t = step as f64 / 6.0;
            let before = arc.point_at(t);
            let after = turned.point_at(t);
            let expect = match axis {
                Axis::X => Point3::new(
                    before.x,
                    before.y * cos - before.z * sin,
                    before.y * sin + before.z * cos,
                ),
                Axis::Y => Point3::new(
                    before.x * cos + before.z * sin,
                    before.y,
                    -before.x * sin + before.z * cos,
                ),
                Axis::Z => Point3::new(
                    before.x * cos - before.y * sin,
                    before.x * sin + before.y * cos,
                    before.z,
                ),
            };
            assert!(
                after.distance(expect) < 1e-9,
                "{axis:?} {degrees} at {t}: {after:?} against {expect:?}"
            );
        }
    }
}

/// Everything a body is described by turns with it: the plane a sweep was made on, the origin of a
/// cylindrical wall, and the control net of a free-form patch.
#[test]
fn a_turn_moves_the_sweep_the_surfaces_and_the_control_net() {
    use cadio_model::{Axis, NurbsSurface, Point3, SurfaceDef};

    // A plate carries the plane it was swept on.
    let plate = plate(40.0, 20.0);
    let swept = plate.sweep.expect("a swept body");
    let turned = plate.rotated_about(Axis::X, 90.0);
    let sweep = turned.sweep.expect("the sweep turns with the body");
    // About x by a quarter: (y, z) becomes (-z, y), so the plane's normal goes from +z to -y.
    assert!(
        (sweep.plane.normal.y + 1.0).abs() < 1e-12,
        "{:?}",
        sweep.plane
    );
    assert!(sweep.plane.normal.z.abs() < 1e-12);
    assert!((sweep.plane.origin.z + swept.plane.origin.y).abs() < 1e-12);

    // A cylindrical wall's origin is a point, so it turns about the axis like any other.
    let cylinder = {
        let plane = cadio_model::Plane::new(
            Point3::new(5.0, 0.0, 0.0),
            cadio_model::Vector3::new(0.0, 0.0, 1.0),
            cadio_model::Vector3::new(1.0, 0.0, 0.0),
        );
        cadio_kernel::extrude_on(
            &Profile::circle(3.0),
            plane,
            Limit::offset(2.0),
            Limit::offset(2.0),
            Tolerance::default(),
        )
        .expect("a cylinder off the origin")
    };
    let wall_origin = |body: &Body| {
        body.surfaces
            .iter()
            .find_map(|surface| match surface {
                SurfaceDef::Cylinder { origin, .. } => Some(*origin),
                _ => None,
            })
            .expect("a cylindrical wall")
    };
    let before = wall_origin(&cylinder);
    let after = wall_origin(&cylinder.rotated_about(Axis::Z, 90.0));
    assert!((before.x - 5.0).abs() < 1e-12);
    assert!(
        (after.x).abs() < 1e-9 && (after.y - 5.0).abs() < 1e-9,
        "{after:?}"
    );

    // A free-form patch is a control net, and every point of it turns.
    let patch = NurbsSurface {
        degree_u: 1,
        degree_v: 1,
        control: vec![
            vec![Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 4.0, 0.0)],
            vec![Point3::new(6.0, 0.0, 2.0), Point3::new(6.0, 4.0, 2.0)],
        ],
        weights: vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        knots_u: vec![0.0, 0.0, 1.0, 1.0],
        knots_v: vec![0.0, 0.0, 1.0, 1.0],
    };
    let turned = patch.rotated_about(Axis::Z, 90.0);
    for (row, turned_row) in patch.control.iter().zip(&turned.control) {
        for (point, moved) in row.iter().zip(turned_row) {
            assert!(
                (moved.x + point.y).abs() < 1e-12,
                "{moved:?} from {point:?}"
            );
            assert!(
                (moved.y - point.x).abs() < 1e-12,
                "{moved:?} from {point:?}"
            );
            assert!((moved.z - point.z).abs() < 1e-12);
        }
    }
}

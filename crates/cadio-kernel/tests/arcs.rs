//! Bodies whose caps are bounded by part of a circle, and whose walls are part of a cylinder.
//!
//! A slot, a rounded rectangle and a slot turned a quarter: each has a planar cap bounded by arcs
//! and a wall that is a strip of a cylinder. The cap's ring and the wall's band sample each arc at
//! the same points and stop at the same seams, or the mesh has edges used once and no file
//! written from it is a solid.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
use cadio_kernel::{Limit, extrude};
use cadio_model::{Body, Profile, Tolerance};

fn prism(profile: &Profile) -> Body {
    extrude(
        profile,
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a prism")
}

fn assert_closed(body: &Body, what: &str) {
    let mesh = tessellate(body, Tolerance::default()).expect("a mesh");
    assert!(is_closed(&mesh), "{what} tessellates closed");
    let volume = cadio_kernel::mass::volume(body);
    let meshed = mesh_volume(&mesh);
    assert!(
        (meshed - volume).abs() < volume.abs() * 1e-2,
        "{what}: mesh volume {meshed} against {volume}"
    );
}

/// The segments of a loop, run the other way round: a hole is written clockwise.
fn reversed(segments: &[cadio_model::Segment]) -> Vec<cadio_model::Segment> {
    use cadio_model::{Segment, Turn};
    segments
        .iter()
        .rev()
        .map(|segment| match segment {
            Segment::Line { from, to } => Segment::Line {
                from: *to,
                to: *from,
            },
            Segment::Arc {
                centre,
                radius,
                from,
                to,
                turn,
            } => Segment::Arc {
                centre: *centre,
                radius: *radius,
                from: *to,
                to: *from,
                turn: if *turn == Turn::Ccw {
                    Turn::Cw
                } else {
                    Turn::Ccw
                },
            },
        })
        .collect()
}

#[test]
fn a_slot_tessellates_closed() {
    assert_closed(&prism(&Profile::slot(40.0, 10.0)), "a slot");
}

#[test]
fn a_slot_turned_a_quarter_still_tessellates_closed() {
    let body = prism(&Profile::slot(40.0, 10.0)).rotated(90.0);
    assert_closed(&body, "a slot turned a quarter");
}

#[test]
fn a_rounded_rectangle_tessellates_closed() {
    use cadio_model::{Point2, Segment};
    // A 40 x 20 rectangle whose four corners are arcs of radius 5.
    let r = 5.0;
    let (x, y) = (20.0, 10.0);
    let (inner_x, inner_y) = (x - r, y - r);
    let corner = 1.0 - std::f64::consts::FRAC_1_SQRT_2;
    let segments = vec![
        Segment::Line {
            from: Point2::new(-inner_x, -y),
            to: Point2::new(inner_x, -y),
        },
        Segment::arc_through(
            Point2::new(inner_x, -y),
            Point2::new(x - r * corner, -y + r * corner),
            Point2::new(x, -inner_y),
        )
        .expect("a corner arc"),
        Segment::Line {
            from: Point2::new(x, -inner_y),
            to: Point2::new(x, inner_y),
        },
        Segment::arc_through(
            Point2::new(x, inner_y),
            Point2::new(x - r * corner, y - r * corner),
            Point2::new(inner_x, y),
        )
        .expect("a corner arc"),
        Segment::Line {
            from: Point2::new(inner_x, y),
            to: Point2::new(-inner_x, y),
        },
        Segment::arc_through(
            Point2::new(-inner_x, y),
            Point2::new(-x + r * corner, y - r * corner),
            Point2::new(-x, inner_y),
        )
        .expect("a corner arc"),
        Segment::Line {
            from: Point2::new(-x, inner_y),
            to: Point2::new(-x, -inner_y),
        },
        Segment::arc_through(
            Point2::new(-x, -inner_y),
            Point2::new(-x + r * corner, -y + r * corner),
            Point2::new(-inner_x, -y),
        )
        .expect("a corner arc"),
    ];
    let profile = Profile::from_segments(segments);
    assert_closed(&prism(&profile), "a rounded rectangle");
    assert_closed(
        &prism(&profile).rotated(90.0),
        "a rounded rectangle turned a quarter",
    );
}

/// A plate with a slot through it: the hole's boundary is arcs and lines, so its walls are strips
/// of a cylinder between two arcs. The mesh closes, unrotated and turned a quarter.
#[test]
fn a_plate_with_a_slot_through_it_closes() {
    let hole = Profile::slot(20.0, 6.0);
    let loop_ = reversed(&hole.loops()[0]);
    let profile = Profile::rectangle(60.0, 40.0).with_holes(vec![loop_]);
    let body = prism(&profile);
    for (body, what) in [
        (body.clone(), "a plate with a slot through it"),
        (body.rotated(90.0), "the same plate turned a quarter"),
    ] {
        let mesh = tessellate(&body, Tolerance::default()).expect("a mesh");
        assert!(is_closed(&mesh), "{what} tessellates closed");
    }
}

/// A hole whose boundary is lines only closes too, which is the case the arcs are compared to.
#[test]
fn a_plate_with_a_rectangular_hole_tessellates_closed() {
    let hole = Profile::rectangle(20.0, 6.0);
    let loop_ = reversed(&hole.loops()[0]);
    let profile = Profile::rectangle(60.0, 40.0).with_holes(vec![loop_]);
    assert_closed(&prism(&profile), "a plate with a rectangular hole");
}

/// A wall between two circle rims: each rim is read from its own curve, and two curves of one
/// circle may start at different angles. Pairing them by index without lining the starts up makes
/// a band that still closes and encloses the wrong volume, which a volume measured against the
/// analytic one catches and a closure check does not.
#[test]
fn a_wall_between_two_rims_is_not_twisted() {
    use cadio_kernel::boolean::combine_cylinder;
    use cadio_kernel::capability::BooleanOperation;
    use cadio_kernel::{Limit, extrude_on};
    use cadio_model::{Plane, Point3, Vector3};

    let plate = extrude(
        &Profile::rectangle(60.0, 40.0),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a plate");

    /// A cylinder of `radius` about the vertical line through (`x`, `y`), from `z0` to `z1`.
    fn cylinder_at(x: f64, y: f64, radius: f64, z0: f64, z1: f64) -> Body {
        let plane = Plane::new(
            Point3::new(x, y, (z0 + z1) / 2.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        );
        extrude_on(
            &Profile::circle(radius),
            plane,
            Limit::offset((z1 - z0) / 2.0),
            Limit::offset((z1 - z0) / 2.0),
            Tolerance::default(),
        )
        .expect("a cylinder")
    }

    let boss = combine_cylinder(
        &plate,
        &cylinder_at(20.0, 0.0, 5.0, 1.0, 5.0),
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect("a boss");
    let body = combine_cylinder(
        &boss,
        &cylinder_at(-20.0, 0.0, 4.0, -3.0, 3.0),
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a hole through the plate and the boss's side of it");

    let mesh = tessellate(&body, Tolerance::default()).expect("a mesh");
    assert!(is_closed(&mesh), "the mesh closes");
    let analytic = cadio_kernel::mass::volume(&body);
    let meshed = mesh_volume(&mesh);
    assert!(
        (meshed - analytic).abs() < analytic * 1e-4,
        "the mesh is the body: {meshed} against {analytic}"
    );
}

/// The same plate's mesh is the closed form, not 4.1% above it.
///
/// An arc of a hole ran the other way round the axis, so the band's winding was flipped twice:
/// once by the way the hole's loop is written and once by the face's sense. The mass properties
/// were exact and the mesh was not, which is what made an exported slot-hole body a solid that was
/// too big. The volume is the sum of the faces' contributions, so the two arc walls being added
/// instead of subtracted showed up as their own contribution, twice each.
#[test]
fn a_plate_with_a_slot_through_it_has_the_closed_form_volume() {
    let hole = Profile::slot(20.0, 6.0);
    let loop_ = reversed(&hole.loops()[0]);
    let profile = Profile::rectangle(60.0, 40.0).with_holes(vec![loop_]);
    let body = prism(&profile);
    assert!((cadio_kernel::mass::volume(&body) - 9_150.902_664_470_766).abs() < 1e-6);
    let mesh = tessellate(&body, Tolerance::default()).expect("a mesh");
    let meshed = mesh_volume(&mesh);
    // The chord tolerance is what is left: the mesh is the closed form to a millionth of it, not
    // to within a cubic millimetre.
    let closed_form = 9_150.902_664_470_766;
    assert!(
        (meshed - closed_form).abs() <= closed_form * 1e-6,
        "the mesh is the closed form: {meshed} against {closed_form}"
    );
}

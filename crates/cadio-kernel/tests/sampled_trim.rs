//! A planar face with a sampled loop cutting a hole in it: the trim a free-form intersection implies.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::tessellate::trim_face_with_loop;
use cadio_kernel::{Limit, extrude};
use cadio_model::{Point3, Profile, SurfaceDef, Tolerance};

fn plate() -> cadio_model::Body {
    extrude(
        &Profile::rectangle(20.0, 20.0),
        Limit::offset(4.0),
        Limit::offset(4.0),
        Tolerance::default(),
    )
    .expect("a plate")
}

/// A 64-point circle of radius 6 on the plate's top face: the trimmed face's triangles cover the
/// square less the circle, and the hole's boundary is the loop's own points.
#[test]
fn a_planar_face_trimmed_by_a_sampled_loop_is_the_face_less_the_loop() {
    let body = plate();
    let top = body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .find(|face| {
            matches!(body.surface(face.surface), Some(SurfaceDef::Plane { normal, .. })
                if normal.z.abs() > 0.9)
                && face.sense == cadio_model::Sense::Forward
                && body
                    .surface(face.surface)
                    .is_some_and(|surface| match surface {
                        SurfaceDef::Plane { origin, .. } => origin.z > 0.0,
                        _ => false,
                    })
        })
        .expect("the top face");
    let mut cut = Vec::new();
    for step in 0..64 {
        let angle = step as f64 / 64.0 * std::f64::consts::TAU;
        cut.push(Point3::new(6.0 * angle.cos(), 6.0 * angle.sin(), 4.0));
    }
    let triangles =
        trim_face_with_loop(&body, top, &cut, Tolerance::default()).expect("the face is trimmed");
    let area: f64 = triangles
        .iter()
        .map(|triangle| {
            let a = [triangle.a.x, triangle.a.y, triangle.a.z];
            let b = [triangle.b.x, triangle.b.y, triangle.b.z];
            let c = [triangle.c.x, triangle.c.y, triangle.c.z];
            let one = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let two = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let cross = [
                one[1] * two[2] - one[2] * two[1],
                one[2] * two[0] - one[0] * two[2],
                one[0] * two[1] - one[1] * two[0],
            ];
            0.5 * (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt()
        })
        .sum();
    let expected = 400.0 - std::f64::consts::PI * 36.0;
    assert!(
        (area - expected).abs() <= expected * 5e-3,
        "the trimmed face reads {area} against {expected}"
    );
}

/// A loop that is not on the face's plane is refused, because a trim is a hole and a hole that is not
/// in the face is not one.
#[test]
fn a_loop_off_the_face_is_refused_by_name() {
    let body = plate();
    let top = body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .next()
        .expect("a face");
    let cut = vec![
        Point3::new(0.0, 0.0, 40.0),
        Point3::new(1.0, 0.0, 40.0),
        Point3::new(0.0, 1.0, 40.0),
    ];
    match trim_face_with_loop(&body, top, &cut, Tolerance::default()) {
        Err(cadio_kernel::KernelError::Unsupported { reason, .. }) => {
            assert!(reason.contains("plane"), "{reason}");
        }
        other => panic!("expected the plane refusal, got {other:?}"),
    }
}

/// A sampled loop carried through a plate as a prism tool: the loop becomes a polygon, the polygon a
/// prism, and the boolean the kernel already has cuts it — so a curve the marching produced leaves a
/// **closed** solid behind, with the plate's volume less the loop's own `area × height`.
///
/// The wall is planar here because the loop is a polygon through the plate. A loop that runs over a
/// free-form wall needs the assembly, which is the part of the month that is not built.
#[test]
fn a_sampled_loop_through_a_plate_leaves_a_closed_solid() {
    use cadio_kernel::capability::BooleanOperation;
    use cadio_kernel::solid_boolean::combine_bodies;
    use cadio_kernel::tessellate::is_closed;
    use cadio_model::Point2;

    let tolerance = Tolerance::default();
    let body = plate();
    let before = cadio_kernel::mass::volume(&body);
    // The loop the march would give for a cylinder of radius 6: 64 points on a circle at z = 4,
    // carried through as a polygon of the same points in the plane.
    let mut ring = Vec::new();
    for step in 0..64 {
        let angle = step as f64 / 64.0 * std::f64::consts::TAU;
        ring.push(Point2::new(6.0 * angle.cos(), 6.0 * angle.sin()));
    }
    let tool = extrude(
        &Profile::polyline(&ring).expect("a polygon"),
        Limit::offset(10.0),
        Limit::offset(10.0),
        tolerance,
    )
    .expect("a prism tool");
    let cut = combine_bodies(&body, &tool, BooleanOperation::Removal, tolerance)
        .expect("the polygon cuts the plate");
    let after = cadio_kernel::mass::volume(&cut);
    // The polygon's own area, not the circle's: 64 chords a side of a radius-6 circle.
    let area: f64 = (0..64)
        .map(|step| {
            let (one, two) = (
                step as f64 / 64.0 * std::f64::consts::TAU,
                (step + 1) as f64 / 64.0 * std::f64::consts::TAU,
            );
            0.5 * 36.0 * (two - one).sin()
        })
        .sum();
    let expected = before - area * 8.0;
    assert!(
        (after - expected).abs() <= before * 1e-2,
        "the cut reads {after} against {expected}"
    );
    assert!(
        (after - (before - std::f64::consts::PI * 36.0 * 8.0)).abs() <= before * 1e-2,
        "and the circle's closed form is within one per cent too: {after}"
    );
    let mesh = cadio_kernel::tessellate::tessellate(&cut, tolerance).expect("a mesh");
    assert!(is_closed(&mesh), "the cut body closes");
}

/// The decision a boolean makes per cell: a loop inside the face holds material, one that is not is
/// outside it.
#[test]
fn a_loop_inside_the_face_holds_material_and_one_outside_does_not() {
    use cadio_kernel::trim::loop_holds_material;
    let body = plate();
    let top = body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .find(|face| {
            face.sense == cadio_model::Sense::Forward
                && matches!(body.surface(face.surface), Some(SurfaceDef::Plane { origin, .. }) if origin.z > 0.0)
        })
        .expect("the top face")
        .id;
    let ring = |centre: (f64, f64), radius: f64| {
        (0..32)
            .map(|step| {
                let angle = step as f64 / 32.0 * std::f64::consts::TAU;
                Point3::new(
                    centre.0 + radius * angle.cos(),
                    centre.1 + radius * angle.sin(),
                    4.0,
                )
            })
            .collect::<Vec<_>>()
    };
    assert!(
        loop_holds_material(&body, top, &ring((0.0, 0.0), 6.0), Tolerance::default())
            .expect("a loop in the face"),
        "a ring well inside the face is material"
    );
    assert!(
        !loop_holds_material(&body, top, &ring((40.0, 0.0), 6.0), Tolerance::default())
            .expect("a loop off the face"),
        "a ring off the face is not"
    );
}

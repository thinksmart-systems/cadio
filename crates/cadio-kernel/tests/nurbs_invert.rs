//! A point in space, put back on the surface it came from.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::nurbs::{evaluate, invert};
use cadio_model::nurbs::NurbsSurface;
use cadio_model::{Point3, Vector3};

/// A patch over the unit square whose middle control point rises, so the surface is curved and the
/// parameterisation is not affine in the coordinates.
fn pillow_patch(half: f64, rise: f64) -> NurbsSurface {
    let mut control = Vec::new();
    for i in 0..3 {
        let mut row = Vec::new();
        for j in 0..3 {
            let x = match i {
                0 => -half,
                2 => half,
                _ => 0.0,
            };
            let y = match j {
                0 => -half,
                2 => half,
                _ => 0.0,
            };
            let bulge = if i == 1 && j == 1 { rise } else { 0.0 };
            row.push(Point3::new(x, y, bulge));
        }
        control.push(row);
    }
    NurbsSurface::new(
        2,
        2,
        control,
        vec![vec![1.0; 3]; 3],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("a patch")
}

/// Every point the surface evaluates to inverts back to the parameter it came from, and the point of
/// that parameter is the point asked about — a round trip, not a nearest guess.
#[test]
fn a_point_inverts_to_the_parameter_it_came_from() {
    let surface = pillow_patch(20.0, 6.0);
    let mut checked = 0;
    for i in 0..=10 {
        for j in 0..=10 {
            let (u, v) = (i as f64 / 10.0, j as f64 / 10.0);
            let (point, _, _) = evaluate(&surface, u, v);
            let (back_u, back_v) =
                invert(&surface, point, 1e-9).unwrap_or_else(|| panic!("{u} {v} inverted"));
            assert!(
                (back_u - u).abs() < 1e-9 && (back_v - v).abs() < 1e-9,
                "({u}, {v}) came back as ({back_u}, {back_v})"
            );
            let (again, _, _) = evaluate(&surface, back_u, back_v);
            assert!(
                (Vector3::from(again) - Vector3::from(point)).length() < 1e-9,
                "the parameter's own point is the point asked about"
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 121);
}

/// A point off the surface is not given a parameter: an answer that is not within the stated
/// distance would put a point on a surface it is not on.
#[test]
fn a_point_off_the_surface_has_no_parameter() {
    let surface = pillow_patch(20.0, 6.0);
    let (point, normal) = {
        let (point, along_u, along_v) = evaluate(&surface, 0.5, 0.5);
        let normal = along_u.cross(along_v).normalized().expect("a normal");
        (point, normal)
    };
    let off = Point3::new(
        point.x + normal.x * 0.5,
        point.y + normal.y * 0.5,
        point.z + normal.z * 0.5,
    );
    assert!(
        invert(&surface, off, 1e-6).is_none(),
        "half a millimetre off the surface is not on it"
    );
}

/// The search is bounded by the surface's own limits, so a point beyond the patch answers with the
/// edge when the edge is near enough, and with nothing when it is not.
#[test]
fn a_point_past_the_edge_is_answered_by_the_edge_or_not_at_all() {
    let surface = pillow_patch(20.0, 6.0);
    let (corner, along_u, _along_v) = evaluate(&surface, 0.0, 0.0);
    // One tenth of a millimetre outside the u = 0 edge, along the surface's own tangent there, so
    // the nearest point of the surface is that edge and the distance is known.
    let tangent = along_u.normalized().expect("a direction");
    let outside = Point3::new(
        corner.x - tangent.x * 0.1,
        corner.y - tangent.y * 0.1,
        corner.z - tangent.z * 0.1,
    );
    assert!(
        invert(&surface, outside, 1e-6).is_none(),
        "a point 0.1 outside the patch is not on it"
    );
    let (u, v) = invert(&surface, outside, 0.2).expect("within 0.2 of the edge");
    assert!(u.abs() < 1e-9, "the answer is on the u = 0 edge: {u}");
    assert!((0.0..=1.0).contains(&v), "and inside the v range: {v}");
}

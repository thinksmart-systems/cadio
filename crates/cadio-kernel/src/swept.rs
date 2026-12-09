//! A swept wall's mesh: the generator sampled across the sweep (ADR 0036, step 3).
//!
//! Kept as a free function on purpose. It answers a question about a *face* — given a generator and a
//! direction, which triangles bound the region between two trims — and answering it needs no new
//! `SurfaceDef` variant, so the mesh can be written, tested and trusted before the model grows a surface
//! type that only this function knows how to draw.

use cadio_model::{CurveDef, Point3, Vector3};

use crate::tessellate::Triangle;

/// Points along the generator, closed when it comes back to where it started.
///
/// A closed generator — a circle, a whole ellipse — repeats its first point at the end, which is what makes
/// the last quad of the wall meet the first.
pub fn along(generator: &CurveDef, steps: usize) -> Vec<Point3> {
    let steps = steps.max(3);
    (0..=steps)
        .map(|index| generator.point_at(index as f64 / steps as f64))
        .collect()
}

/// Whether a loop of points closes: the last point is the first, to tolerance.
pub fn closes(points: &[Point3], tolerance: f64) -> bool {
    match (points.first(), points.last()) {
        (Some(first), Some(last)) => first.distance(*last) <= tolerance,
        _ => false,
    }
}

/// The wall's triangles: each pair of neighbouring generator points is joined to the same pair carried
/// `length` along `direction`, so the region between them is two triangles.
///
/// The triangles are not oriented here. Which way is "out" is the face's `sense` and the body's own side,
/// and a function that guessed would be the place a body's normals quietly turn inside out.
pub fn wall(generator: &CurveDef, direction: Vector3, length: f64, steps: usize) -> Vec<Triangle> {
    // A direction of no length carries the generator nowhere, and a wall of nothing is the honest answer
    // rather than a division by zero further along.
    let Some(unit) = direction.normalized() else {
        return Vec::new();
    };
    let carried = unit * length;
    let points = along(generator, steps);
    let mut triangles = Vec::with_capacity(points.len().saturating_sub(1) * 2);
    for pair in points.windows(2) {
        let (low, high) = (pair[0], pair[1]);
        let (low_far, high_far) = (low + carried, high + carried);
        triangles.push(Triangle {
            a: low,
            b: high,
            c: high_far,
        });
        triangles.push(Triangle {
            a: low,
            b: high_far,
            c: low_far,
        });
    }
    triangles
}

/// The same wall, every triangle facing away from `axis_point` as the body's outside would.
///
/// `wall` deliberately does not orient, so this is the one place a winding is decided: a triangle whose
/// normal points at the axis is reversed. The test is the geometry itself — a normal that disagrees with the
/// outward direction is what a renderer draws as a hole.
///
/// shortcut: "away from `axis_point`" is tested as a centroid against that point, which is right for a
/// **convex** generator and can pick the wrong side for a concave one — an L-shaped profile's inner corner
/// lies on the far side of its own centroid. It is safe today because the only closed generator the model
/// can state is a circle or a whole ellipse; upgrade to the loop's own winding (Newell's normal of the
/// sampled ring, which knows inside from outside whatever the shape) when a polyline or composite generator
/// joins `CurveDef`, and test it on an L before trusting it on one.
pub fn wall_facing(
    generator: &CurveDef,
    direction: Vector3,
    length: f64,
    steps: usize,
    axis_point: Point3,
) -> Vec<Triangle> {
    wall(generator, direction, length, steps)
        .into_iter()
        .map(|triangle| {
            let middle = Point3::new(
                (triangle.a.x + triangle.b.x + triangle.c.x) / 3.0,
                (triangle.a.y + triangle.b.y + triangle.c.y) / 3.0,
                (triangle.a.z + triangle.b.z + triangle.c.z) / 3.0,
            );
            let outward = middle - axis_point;
            let normal = (triangle.b - triangle.a).cross(triangle.c - triangle.a);
            if normal.dot(outward) >= 0.0 {
                triangle
            } else {
                Triangle {
                    a: triangle.a,
                    b: triangle.c,
                    c: triangle.b,
                }
            }
        })
        .collect()
}

/// The wall over a ring of points the *cap* also uses, closed by wrapping the last point to the first.
///
/// This is the piece that makes a prism's mesh close: the cap's ring and the wall's chords must be the same
/// points, not two samplings that happen to have the same count — a chord that starts half a step late leaves
/// an edge with no neighbour, and `is_closed` says so.
pub fn wall_around(points: &[Point3], direction: Vector3, length: f64) -> Vec<Triangle> {
    // A sampler that includes both ends of a closed curve repeats the first point at the end. The ring is
    // deduped here, so the wrap below joins the *last distinct* point to the first and no degenerate quad is
    // produced at the seam — the seam is where a prism's mesh stops closing when this is forgotten.
    let ring = match (points.first(), points.last()) {
        (Some(first), Some(last))
            if points.len() > 3 && first.distance(*last) <= first.distance(*first) + 1e-9 =>
        {
            &points[..points.len() - 1]
        }
        _ => points,
    };
    let points = ring;
    if points.len() < 3 {
        return Vec::new();
    }
    let Some(unit) = direction.normalized() else {
        return Vec::new();
    };
    let carried = unit * length;
    let mut triangles = Vec::with_capacity(points.len() * 2);
    for index in 0..points.len() {
        let low = points[index];
        let high = points[(index + 1) % points.len()];
        if low.distance(high) <= 0.0 {
            continue;
        }
        let (low_far, high_far) = (low + carried, high + carried);
        triangles.push(Triangle {
            a: low,
            b: high,
            c: high_far,
        });
        triangles.push(Triangle {
            a: low,
            b: high_far,
            c: low_far,
        });
    }
    triangles
}

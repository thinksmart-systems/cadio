//! A box with all four top edges rounded: the volume it keeps.
//!
//! Rounding the four sides of the top face gives a solid whose cross-section at a height `z'`
//! above the blend's start is the inset rectangle with its four corners rounded by the corner
//! spheres. Integrating that cross-section over `z'` is exact, and it is one line of algebra:
//!
//! - below the blends the area is the whole `w d`;
//! - above it, with `a(z') = sqrt(r² - z'²)`, the section is `(w - 2r + 2a)(d - 2r + 2a)`, and
//!   its corners stay **sharp**: the two fillets that meet there each pull their own side in by
//!   `r - a`, and the corner of the section is simply where both have pulled, so there is no arc
//!   and no term to subtract for one. (Subtracting `(4 - π) a²` for rounded corners is the
//!   mistake this file made first: it removed 8r³/3 - 2πr³/3 too much, and made a 20 x 10 x 10
//!   box look like it lost 53.015 mm³ instead of 48.44.)
//! - and `∫ a dz' = πr²/4`, `∫ a² dz' = 2r³/3` over a quarter turn.
//!
//! The result is `w d (h - r) + W0 D0 r + (W0 + D0) πr²/2 + 8r³/3`. For 20 x 10 x 10 at r = 2
//! that is 1951.56, so the rounding removes 48.44 mm³ — the number the objective's hand
//! computation gives, `p r² (1 - π/4) - 4r³ (5/3 - π/2)`, which is the same expression.

/// How many angles round the first cylinder the seam is sampled at. The curve's parameter is
/// that angle, so this is the seam's resolution and nothing else.
const SEAM_SAMPLES: usize = 512;

/// The volume of a `width` x `depth` x `height` box whose four top edges are rounded at
/// `radius`.
///
/// Exact: it is an integral of the cross-section, and every term of it is closed form.
pub fn four_top_edges_volume(width: f64, depth: f64, height: f64, radius: f64) -> f64 {
    let (w, d, h, r) = (width, depth, height, radius);
    let inner_w = w - 2.0 * r;
    let inner_d = d - 2.0 * r;
    w * d * (h - r)
        + inner_w * inner_d * r
        + (inner_w + inner_d) * std::f64::consts::PI * r * r / 2.0
        // The corner term: `∫ 4a² dz' = 8r³/3`, with the section's corners sharp.
        + 8.0 * r * r * r / 3.0
}

/// What the rounding removes: the sharp box's volume less what is left.
pub fn four_top_edges_removed(width: f64, depth: f64, height: f64, radius: f64) -> f64 {
    width * depth * height - four_top_edges_volume(width, depth, height, radius)
}

/// The seam between the two cylindrical blends at one corner, as the points of the quartic that
/// lie in that corner's octant.
///
/// The corner of this fillet is not a sphere patch: at a height above the blends the section is
/// a rectangle whose corner is where two fillets have both pulled in, so the surface there is
/// one piece of each cylinder, meeting along the quartic two equal-radius perpendicular
/// cylinders share. `crate::intersect` already computes that quartic; this picks the branch
/// that runs through the corner and hands back its points in order.
///
/// `corner` is which corner, as `(0.0 or 1.0, 0.0 or 1.0)`: 0 for the low side of `x`, 1 for
/// the high side.
pub fn corner_seam(
    width: f64,
    depth: f64,
    height: f64,
    radius: f64,
    corner: (f64, f64),
) -> Vec<cadio_model::Point3> {
    corner_seam_sampled(width, depth, height, radius, corner, SEAM_SAMPLES)
}

/// The same seam at a chosen resolution, so a test can watch the chord sum converge.
pub fn corner_seam_sampled(
    width: f64,
    depth: f64,
    height: f64,
    radius: f64,
    corner: (f64, f64),
    samples: usize,
) -> Vec<cadio_model::Point3> {
    use cadio_model::{SurfaceDef, Vector3};

    let (w, d, r) = (width, depth, radius);
    let wall = height - r;
    // The two blend axes run along `x` and along `y`, `r` inside the corner's two walls.
    let x_axis = if corner.0 == 0.0 { r } else { w - r };
    let y_axis = if corner.1 == 0.0 { r } else { d - r };
    let along_x = SurfaceDef::cylinder(
        cadio_model::Point3::new(0.0, y_axis, wall),
        Vector3::new(1.0, 0.0, 0.0),
        r,
    );
    let along_y = SurfaceDef::cylinder(
        cadio_model::Point3::new(x_axis, 0.0, wall),
        Vector3::new(0.0, 1.0, 0.0),
        r,
    );
    let (first, second) = match (along_x, along_y) {
        (
            SurfaceDef::Cylinder {
                origin,
                axis,
                radius: _,
            },
            SurfaceDef::Cylinder {
                origin: o2,
                axis: a2,
                radius: _,
            },
        ) => ((origin, axis), (o2, a2)),
        _ => return Vec::new(),
    };
    let on_the_corner = |point: &cadio_model::Point3| {
        let low_x = corner.0 == 0.0;
        let low_y = corner.1 == 0.0;
        let inside_x = if low_x {
            point.x <= r
        } else {
            point.x >= w - r
        };
        let inside_y = if low_y {
            point.y <= r
        } else {
            point.y >= d - r
        };
        inside_x && inside_y && point.z >= wall - 1e-9
    };
    // The quartic's parameter *is* the angle round the first cylinder, so sampling at
    // `SEAM_SAMPLES` angles is sampling the seam: refine the count and the seam refines.
    let mut points = Vec::new();
    let samples = samples.max(8);
    for index in 0..=samples {
        let angle = std::f64::consts::TAU * index as f64 / samples as f64;
        for branch in [false, true] {
            let Some(point) = crate::intersect::seam_point(
                first.0, first.1, second.0, second.1, r, angle, branch,
            ) else {
                continue;
            };
            if on_the_corner(&point) && !points.contains(&point) {
                points.push(point);
            }
        }
    }
    points
}

/// The length of a corner's seam, by walking its points.
///
/// This is the one number in the corner's area that has no closed form here: the seam is a
/// quartic, and its arc length is an elliptic integral. The chord sum converges from below as
/// the sample refines, and `tests/corner_seam.rs` checks that it does.
pub fn corner_seam_length(
    width: f64,
    depth: f64,
    height: f64,
    radius: f64,
    corner: (f64, f64),
) -> f64 {
    let points = corner_seam(width, depth, height, radius, corner);
    chord_length(&points)
}

/// The length of a polyline, which is what a sampled seam's length is.
pub fn chord_length(points: &[cadio_model::Point3]) -> f64 {
    points
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).length())
        .sum()
}

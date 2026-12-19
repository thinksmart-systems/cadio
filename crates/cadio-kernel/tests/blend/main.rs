//! General B-Rep edge blends: chamfers and fillets on the body's own topology.
//!
//! Every body these tests blend has `sweep` cleared first: a blend that leaned on the profile a
//! body was swept from would refuse every solid a boolean rebuilt, and the measurements below would
//! then be measurements of the sweep rather than of the boundary the blend was given.
#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::blend::{
    BlendContinuity, OverflowMode, chamfer_edges, fillet_edges, fillet_edges_with_continuity,
    fillet_edges_with_overflow, fillet_faces, propagate_tangent_chain,
};
use cadio_kernel::capability::{BooleanOperation, Limit};
use cadio_kernel::fuse::general_fuse;
use cadio_kernel::{extrude, mass, tessellate, validate};
use cadio_model::{Body, EntityId, Point3, Profile, SurfaceDef, Tolerance};

fn boxed(width: f64, depth: f64, height: f64) -> Body {
    let mut body = extrude(
        &Profile::rectangle(width, depth),
        Limit::offset(height * 0.5),
        Limit::offset(height * 0.5),
        Tolerance::default(),
    )
    .expect("a box");
    body.sweep = None;
    body
}

fn corner(body: &Body, x: f64, y: f64, z: f64) -> Point3 {
    let want = Point3::new(x, y, z);
    body.vertices
        .iter()
        .find(|vertex| vertex.point.distance(want) < 1e-9)
        .map(|vertex| vertex.point)
        .unwrap_or_else(|| panic!("no corner at {want:?}"))
}

fn edge_between(body: &Body, from: Point3, to: Point3) -> EntityId {
    body.edges
        .iter()
        .find(|edge| {
            let a = body.vertex(edge.vertices[0]).map(|v| v.point);
            let b = body.vertex(edge.vertices[1]).map(|v| v.point);
            matches!((a, b), (Some(a), Some(b))
                if (a.distance(from) < 1e-9 && b.distance(to) < 1e-9)
                    || (a.distance(to) < 1e-9 && b.distance(from) < 1e-9))
        })
        .map(|edge| edge.id)
        .expect("an edge between the two corners")
}

/// An L-shaped prism: the box `[-10, 10]^2` with the third quadrant cut out, `10` deep.
fn l_bracket() -> Body {
    let corners = [
        (-10.0, 0.0),
        (0.0, 0.0),
        (0.0, -10.0),
        (10.0, -10.0),
        (10.0, 10.0),
        (-10.0, 10.0),
    ]
    .map(|(x, y)| cadio_model::Point2::new(x, y));
    let mut body = extrude(
        &Profile::polyline(&corners).expect("an L"),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("an L-bracket");
    body.sweep = None;
    body
}

/// A cylinder of `radius` standing `height` tall about the z axis.
fn boss(radius: f64, height: f64) -> Body {
    let mut body = extrude(
        &Profile::circle(radius),
        Limit::offset(height * 0.5),
        Limit::offset(height * 0.5),
        Tolerance::default(),
    )
    .expect("a cylinder");
    body.sweep = None;
    body
}

/// The whole circle of `radius` at `height` about the z axis.
fn rim(body: &Body, radius: f64, height: f64) -> EntityId {
    body.edges
        .iter()
        .find(|edge| {
            matches!(
                body.curve(edge.curve),
                Some(cadio_model::CurveDef::Circle { centre, radius: found, .. })
                    if (*found - radius).abs() < 1e-5
                        && (centre.x).abs() < 1e-5
                        && (centre.y).abs() < 1e-5
                        && (centre.z - height).abs() < 1e-5
            )
        })
        .map(|edge| edge.id)
        .expect("a rim at that height")
}

/// What a rolling ball of `radius` sweeps off a right-angled rim, by Pappus: the corner region's
/// own area, carried round the circle through its own centroid.
///
/// `material_outside` says which side of the wall the material is: a boss keeps its material inside
/// the wall, so the corner it loses stands inside the rim; a hole keeps it outside, so the corner
/// stands outside the rim and further from the axis.
fn rim_removed(rim_radius: f64, radius: f64, material_outside: bool) -> f64 {
    let quarter = std::f64::consts::PI / 4.0;
    let area = radius * radius * (1.0 - quarter);
    // The corner square's centroid and the quarter disc's, each times its own area.
    let centroid = (radius * radius * (radius * 0.5)
        - (std::f64::consts::PI * radius * radius / 4.0)
            * (radius - 4.0 * radius / (3.0 * std::f64::consts::PI)))
        / area;
    let reach = if material_outside {
        rim_radius + centroid
    } else {
        rim_radius - centroid
    };
    std::f64::consts::TAU * reach * area
}

/// Every edge a body states ends at corners the body still has. A blend retires corners; an edge
/// that kept naming one would be a record of a point that is no longer there.
fn edges_reference_live_vertices(body: &Body) {
    for edge in &body.edges {
        for vertex in edge.vertices {
            assert!(
                body.vertex(vertex).is_some(),
                "edge {} names the retired corner {vertex}",
                edge.id
            );
        }
    }
}

/// A square plate of side `width` pierced by a hole of `hole` radius, `thickness` thick about z.
fn holed_plate(hole: f64, width: f64, thickness: f64) -> Body {
    let start = cadio_model::Point2::new(hole, 0.0);
    let outer = Profile::rectangle(width, width);
    let profile = outer.with_holes(vec![vec![cadio_model::Segment::Arc {
        centre: cadio_model::Point2::new(0.0, 0.0),
        radius: hole,
        from: start,
        to: start,
        // A hole runs the way round its own material does not.
        turn: cadio_model::Turn::Cw,
    }]]);
    let mut body = extrude(
        &profile,
        Limit::offset(thickness * 0.5),
        Limit::offset(thickness * 0.5),
        Tolerance::default(),
    )
    .expect("a plate with a hole");
    body.sweep = None;
    body
}

mod chains_and_trims;
mod edges_and_corners;
mod post_boolean_and_faces;

mod conic_overflow_chamfer;

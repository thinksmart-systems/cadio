//! Where a body balances, and how it resists being turned — measured, never guessed.
#![allow(clippy::expect_used, reason = "test fixtures")]
use std::collections::BTreeMap;

use cadio_kernel::capability::Limit;
use cadio_kernel::{extrude, mass};
use cadio_model::{Point2, Point3, Profile, Segment, Tolerance};

fn block(width: f64, height: f64, depth: f64) -> cadio_model::Body {
    extrude(
        &Profile::rectangle(width, height),
        Limit::offset(depth),
        Limit::offset(depth),
        Tolerance::default(),
    )
    .expect("a rectangle extrudes")
}

/// A box of sides `first x second` about its own centroid: `m(d1^2 + d2^2) / 12` on that axis.
fn box_inertia_axis(mass: f64, first: f64, second: f64) -> f64 {
    mass * (first * first + second * second) / 12.0
}

/// A ball as this kernel can state one: two hemispheres over one sphere, joined at a great circle.
fn ball(centre: Point3, r: f64) -> cadio_model::Body {
    use cadio_model::{
        Body, Coedge, CurveRef, Edge, EntityId, Face, Loop, Sense, Shell, SurfaceDef, SurfaceRef,
        Vertex,
    };
    let mut body = Body {
        kind: cadio_model::BodyKind::Solid,
        id: EntityId::new(1),
        sweep: None,
        shells: vec![Shell::default()],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![SurfaceDef::Sphere { centre, radius: r }],
        curves: Vec::new(),
        tolerance: Tolerance::default(),
    };
    let vertex = EntityId::new(2);
    body.vertices.push(Vertex {
        id: vertex,
        point: Point3::new(centre.x + r, centre.y, centre.z),
        tolerance: Tolerance::default(),
    });
    body.curves.push(cadio_model::CurveDef::Circle {
        centre,
        normal: cadio_model::Vector3::new(0.0, 0.0, 1.0),
        radius: r,
        start: 0.0,
        span: std::f64::consts::TAU,
    });
    let edge = EntityId::new(3);
    body.edges.push(Edge {
        id: edge,
        curve: CurveRef(0),
        vertices: [vertex, vertex],
        tolerance: Tolerance::default(),
    });
    for (index, sense) in [Sense::Forward, Sense::Reversed].into_iter().enumerate() {
        body.shells[0].faces.push(Face {
            id: EntityId::new(10 + index as u64),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![Loop::outer(vec![Coedge {
                pcurve: None,
                edge,
                sense,
            }])],
            domain: None,
            tolerance: Tolerance::default(),
        });
    }
    body
}

// ---------------------------------------------------------------------------------------------
// Curved bodies whose moments are their own geometry, not their chords
// ---------------------------------------------------------------------------------------------

/// Relative closeness, which is the only statement a curved closed form can be held to.
fn assert_relative(measured: f64, expected: f64, what: &str) {
    let off = (measured - expected).abs() / expected.abs().max(f64::MIN_POSITIVE);
    assert!(
        off <= 1e-9,
        "{what}: {measured:e} against the closed form {expected:e}, {off:e} relative"
    );
}

/// A whole torus as one face: the ring ADR 0039 parameterises, with both seams closed by one curve.
fn torus_body(
    centre: Point3,
    axis: cadio_model::Vector3,
    major: f64,
    minor: f64,
) -> cadio_model::Body {
    use cadio_model::{
        Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, Sense,
        Shell, SurfaceDef, SurfaceRef, Vertex,
    };
    let seam_radius = major + minor;
    let surface = SurfaceDef::torus(centre, axis, major, minor);
    let tolerance = Tolerance::for_scale(major + minor);
    Body {
        id: EntityId::new(1),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(2),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                domain: Some(Domain::new(
                    0.0,
                    std::f64::consts::TAU,
                    0.0,
                    std::f64::consts::TAU,
                )),
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![
                        Coedge {
                            edge: EntityId::new(3),
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: EntityId::new(3),
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                }],
                tolerance,
            }],
        }],
        edges: vec![Edge {
            id: EntityId::new(3),
            curve: CurveRef(0),
            vertices: [EntityId::new(4), EntityId::new(4)],
            tolerance,
        }],
        vertices: vec![Vertex {
            id: EntityId::new(4),
            point: centre + axis.normalized().expect("an axis") * seam_radius,
            tolerance,
        }],
        surfaces: vec![surface],
        curves: vec![CurveDef::circle(centre, axis, seam_radius)],
        tolerance,
    }
}

/// Two spheres meeting at one rim, each face stating the piece of its sphere it is.
///
/// `intersection` asks for the material **inside both** — a lens, which is what a bore leaves — and its
/// negation for the material inside either, a union. The two are the same surfaces and the same rim: only
/// the piece each face states can tell them apart, so the domains here are the statement the answer is
/// read from.
fn spheres_body(
    first: (Point3, f64),
    second: (Point3, f64),
    intersection: bool,
) -> Option<cadio_model::Body> {
    use cadio_model::{
        Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, Sense,
        Shell, SurfaceDef, SurfaceRef, Vertex,
    };
    let apart = second.0 - first.0;
    let along = apart.normalized()?;
    // The plane the two spheres meet in, and the circle they meet along.
    let gap = apart.length();
    let reach = (gap * gap + first.1 * first.1 - second.1 * second.1) / (2.0 * gap);
    let rim_radius = (first.1 * first.1 - reach * reach).sqrt();
    if !(rim_radius.is_finite() && rim_radius > 0.0) {
        return None;
    }
    let middle = first.0 + along * reach;
    // Each cap is a latitude band of its own sphere: the pole toward the other centre, down to the rim.
    let band = |radius: f64, reach: f64, pole: f64| {
        let rim = (reach / radius).clamp(-1.0, 1.0).asin();
        if pole > 0.0 {
            (rim, std::f64::consts::FRAC_PI_2)
        } else {
            (-std::f64::consts::FRAC_PI_2, -rim)
        }
    };
    // The line of centres runs along world z in these bodies, so the latitude is the band's own.
    if along.z.abs() < 1.0 - 1e-9 {
        return None;
    }
    let pole = along.z.signum();
    let one = band(first.1, reach, pole);
    let two = band(second.1, gap - reach, -pole);
    let domain = |band: (f64, f64)| {
        let half = std::f64::consts::FRAC_PI_2;
        // The material inside both is the band itself; the material inside either is its complement.
        let (low, high) = if intersection {
            band
        } else if band.1 >= half {
            (-half, band.0)
        } else {
            (band.1, half)
        };
        Domain::new(0.0, std::f64::consts::TAU, low, high)
    };
    let tolerance = Tolerance::for_scale(first.1.max(second.1));
    let mut body = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(1),
        sweep: None,
        shells: vec![Shell::default()],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![
            SurfaceDef::Sphere {
                centre: first.0,
                radius: first.1,
            },
            SurfaceDef::Sphere {
                centre: second.0,
                radius: second.1,
            },
        ],
        curves: Vec::new(),
        tolerance,
    };
    let (right, _) = CurveDef::basis(along);
    let vertex = EntityId::new(2);
    body.vertices.push(Vertex {
        id: vertex,
        point: middle + right * rim_radius,
        tolerance,
    });
    body.curves
        .push(CurveDef::circle(middle, along, rim_radius));
    let edge = EntityId::new(3);
    body.edges.push(Edge {
        id: edge,
        curve: CurveRef(0),
        vertices: [vertex, vertex],
        tolerance,
    });
    for (index, sense) in [Sense::Forward, Sense::Reversed].into_iter().enumerate() {
        body.shells[0].faces.push(Face {
            id: EntityId::new(10 + index as u64),
            surface: SurfaceRef(index),
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![Coedge {
                    pcurve: None,
                    edge,
                    sense,
                }],
            }],
            domain: Some(domain(if index == 0 { one } else { two })),
            tolerance,
        });
    }
    Some(body)
}

// ---------------------------------------------------------------------------------------------
// Solids of revolution whose profile reaches the axis, and caps taller than their own radius
// ---------------------------------------------------------------------------------------------

/// A solid of revolution about z, built face by face from the profile it is a turning of.
///
/// `revolve` refuses a profile that touches the axis, so a solid cone frustum, a pointed cone and a
/// snowman are bodies this kernel can only be handed — and their moments are exactly what a profile
/// states. Each straight segment of the profile becomes one face: a plane where it runs across the axis,
/// a cylinder where it runs along it, and a cone where it slants. A vertex on the axis is a point, not a
/// circle, so the faces either side of it are bounded by one rim instead of two, which is the statement
/// this test exists to check.
fn revolved_solid(profile: &[(f64, f64)]) -> cadio_model::Body {
    use cadio_model::{
        Body, BodyKind, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Sense, Shell,
        SurfaceDef, SurfaceRef, Vector3, Vertex,
    };
    let z_axis = Vector3::new(0.0, 0.0, 1.0);
    let radius = profile.iter().map(|point| point.0).fold(0.0, f64::max);
    let tolerance = Tolerance::for_scale(radius.max(1.0));
    let mut body = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(1),
        sweep: None,
        shells: vec![Shell::default()],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: Vec::new(),
        curves: Vec::new(),
        tolerance,
    };
    // One circle per profile vertex that stands off the axis, and one edge on it.
    let mut rims: BTreeMap<usize, (EntityId, usize)> = BTreeMap::new();
    for (index, (r, z)) in profile.iter().enumerate() {
        if *r <= 0.0 {
            continue;
        }
        let curve = CurveRef(body.curves.len());
        body.curves
            .push(CurveDef::circle(Point3::new(0.0, 0.0, *z), z_axis, *r));
        let vertex = EntityId::new(100 + index as u64);
        body.vertices.push(Vertex {
            id: vertex,
            point: Point3::new(*r, 0.0, *z),
            tolerance,
        });
        let edge = EntityId::new(200 + index as u64);
        body.edges.push(Edge {
            id: edge,
            curve,
            vertices: [vertex, vertex],
            tolerance,
        });
        rims.insert(index, (edge, body.surfaces.len()));
    }
    let mut uses: BTreeMap<u64, usize> = BTreeMap::new();
    for index in 0..profile.len() {
        let next = (index + 1) % profile.len();
        let ((r0, z0), (r1, z1)) = (profile[index], profile[next]);
        if r0 <= 0.0 && r1 <= 0.0 {
            // The axis itself closes the profile; it is no face.
            continue;
        }
        let (dr, dz) = (r1 - r0, z1 - z0);
        let outward = (dz, -dr);
        let surface = if dz.abs() <= 1e-12 {
            // A plane across the axis, with its normal out of the material.
            SurfaceDef::plane(Point3::new(0.0, 0.0, z0), z_axis * outward.1.signum())
        } else if dr.abs() <= 1e-12 {
            SurfaceDef::cylinder(Point3::new(0.0, 0.0, 0.0), z_axis, r0)
        } else {
            let apex = z0 - r0 * (z1 - z0) / (r1 - r0);
            SurfaceDef::cone(Point3::new(0.0, 0.0, apex), z_axis, (r1 - r0) / (z1 - z0))
        };
        let sense = match surface {
            SurfaceDef::Plane { normal, .. } => {
                if normal.dot(z_axis * outward.1.signum()) >= 0.0 {
                    Sense::Forward
                } else {
                    Sense::Reversed
                }
            }
            _ => {
                if outward.0 >= 0.0 {
                    Sense::Forward
                } else {
                    Sense::Reversed
                }
            }
        };
        let surface_ref = SurfaceRef(body.surfaces.len());
        body.surfaces.push(surface);
        let mut coedges = Vec::new();
        for end in [index, next] {
            let Some((edge, _)) = rims.get(&end) else {
                continue;
            };
            let used = uses.entry(edge.value()).or_default();
            let coedge_sense = if *used == 0 {
                Sense::Forward
            } else {
                Sense::Reversed
            };
            *used += 1;
            coedges.push(Coedge {
                pcurve: None,
                edge: *edge,
                sense: coedge_sense,
            });
        }
        body.shells[0].faces.push(Face {
            id: EntityId::new(10 + index as u64),
            surface: surface_ref,
            sense,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges,
            }],
            domain: None,
            tolerance,
        });
    }
    body
}

/// A spherical cap closed by one plane disc, with the piece of the sphere it is stated as its domain.
fn dome(radius: f64, plane: f64) -> cadio_model::Body {
    use cadio_model::{
        Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, Sense,
        Shell, SurfaceDef, SurfaceRef, Vector3, Vertex,
    };
    let centre = Point3::new(0.0, 0.0, 0.0);
    let z_axis = Vector3::new(0.0, 0.0, 1.0);
    let rim_radius = (radius * radius - plane * plane).sqrt();
    let tolerance = Tolerance::for_scale(radius);
    let vertex = EntityId::new(2);
    let mut body = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(1),
        sweep: None,
        shells: vec![Shell::default()],
        edges: Vec::new(),
        vertices: vec![Vertex {
            id: vertex,
            point: Point3::new(rim_radius, 0.0, plane),
            tolerance,
        }],
        surfaces: vec![
            SurfaceDef::Sphere { centre, radius },
            // The flat face's normal points away from the material, which stands above the plane.
            SurfaceDef::plane(Point3::new(0.0, 0.0, plane), z_axis * -1.0),
        ],
        curves: vec![CurveDef::circle(
            Point3::new(0.0, 0.0, plane),
            z_axis,
            rim_radius,
        )],
        tolerance,
    };
    let edge = EntityId::new(3);
    body.edges.push(Edge {
        id: edge,
        curve: CurveRef(0),
        vertices: [vertex, vertex],
        tolerance,
    });
    let domain = Domain::new(
        0.0,
        std::f64::consts::TAU,
        (plane / radius).clamp(-1.0, 1.0).asin(),
        std::f64::consts::FRAC_PI_2,
    );
    for (index, sense) in [Sense::Forward, Sense::Reversed].into_iter().enumerate() {
        body.shells[0].faces.push(Face {
            id: EntityId::new(10 + index as u64),
            surface: SurfaceRef(index),
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![Coedge {
                    pcurve: None,
                    edge,
                    sense,
                }],
            }],
            domain: if index == 0 { Some(domain) } else { None },
            tolerance,
        });
    }
    body
}

mod cavities_and_torus;
mod primitives_and_curved;
mod revolved_and_caps;
mod swept;

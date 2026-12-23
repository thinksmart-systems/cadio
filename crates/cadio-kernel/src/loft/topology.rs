//! B-Rep body, ring, wall, and cap topology assembly for sweep and loft.

use super::*;

// ---------------------------------------------------------------------------------------------
// The body
// ---------------------------------------------------------------------------------------------

pub(super) fn empty_body(builder: &mut Builder, tolerance: Tolerance) -> Body {
    Body {
        kind: BodyKind::Solid,
        id: builder.id(),
        // One sweep of a profile along a turning spine has no single plane to state, and a loft is
        // not one sweep at all: a fillet that asked would have to be told, not guess.
        sweep: None,
        shells: Vec::new(),
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: Vec::new(),
        curves: Vec::new(),
        tolerance,
    }
}

/// A ring of topology over one window of the profile: a corner vertex and one edge per piece.
pub(super) struct Ring {
    pub(super) columns: Vec<Point3>,
    pub(super) vertices: Vec<EntityId>,
    pub(super) edges: Vec<EntityId>,
}

pub(super) fn add_ring(
    builder: &mut Builder,
    body: &mut Body,
    net: &Net,
    columns: &[Point3],
    window: Window,
) -> Result<Ring, KernelError> {
    let pieces = window.pieces();
    // A window that is the whole profile closes, so its last corner is its first.
    let closes = window.pieces() == net.pieces;
    let corners = if closes { pieces } else { pieces + 1 };
    let mut vertices = Vec::with_capacity(corners);
    for index in 0..corners {
        let id = builder.id();
        body.vertices.push(Vertex {
            id,
            point: columns[2 * window.from + 2 * index],
            tolerance: body.tolerance,
        });
        vertices.push(id);
    }
    let mut edges = Vec::with_capacity(pieces);
    for index in 0..pieces {
        let end = if index + 1 == pieces {
            if closes {
                vertices[0]
            } else {
                vertices[pieces]
            }
        } else {
            vertices[index + 1]
        };
        // The piece's own curve, which is also the patch restricted to that piece: the ring and
        // the surface state one run, so a pcurve states it without a tolerance to hide behind.
        let curve = NurbsCurve::new(
            2,
            vec![
                columns[2 * window.from + 2 * index],
                columns[2 * window.from + 2 * index + 1],
                columns[2 * window.from + 2 * index + 2],
            ],
            vec![
                net.weights[2 * window.from + 2 * index],
                net.weights[2 * window.from + 2 * index + 1],
                net.weights[2 * window.from + 2 * index + 2],
            ],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .map_err(|_| KernelError::Degenerate {
            what: "a ring's own curve is not a well-formed rational B-spline curve",
        })?;
        let edge = add_edge(
            builder,
            body,
            CurveDef::Nurbs(curve),
            [vertices[index], end],
        );
        edges.push(edge);
    }
    Ok(Ring {
        columns: columns[2 * window.from..=2 * window.to].to_vec(),
        vertices,
        edges,
    })
}

pub(super) fn add_edge(
    builder: &mut Builder,
    body: &mut Body,
    curve: CurveDef,
    vertices: [EntityId; 2],
) -> EntityId {
    let id = builder.id();
    let reference = CurveRef(body.curves.len());
    body.curves.push(curve);
    body.edges.push(Edge {
        id,
        curve: reference,
        vertices,
        tolerance: body.tolerance,
    });
    id
}

/// One face over one patch, trimmed by one loop of coedges that each state their pcurve.
fn add_face(
    builder: &mut Builder,
    body: &mut Body,
    surface: cadio_model::NurbsSurface,
    window: Window,
    sense: Sense,
    coedges: Vec<(EntityId, Sense, PCurve)>,
) -> Result<(), KernelError> {
    add_face_in_shell(builder, body, 0, surface, window, sense, coedges)
}

fn add_face_in_shell(
    builder: &mut Builder,
    body: &mut Body,
    shell_index: usize,
    surface: cadio_model::NurbsSurface,
    window: Window,
    sense: Sense,
    coedges: Vec<(EntityId, Sense, PCurve)>,
) -> Result<(), KernelError> {
    let id = builder.id();
    let reference = SurfaceRef(body.surfaces.len());
    body.surfaces.push(SurfaceDef::Nurbs(Box::new(surface)));
    let face = Face {
        id,
        surface: reference,
        sense,
        loops: vec![Loop {
            internal: false,
            split: None,
            coedges: coedges
                .into_iter()
                .map(|(edge, sense, pcurve)| Coedge {
                    pcurve: Some(pcurve),
                    edge,
                    sense,
                })
                .collect(),
        }],
        domain: Some(Domain::new(0.0, window.pieces() as f64, 0.0, 1.0)),
        tolerance: body.tolerance,
    };
    while body.shells.len() <= shell_index {
        body.shells.push(Shell::new(Vec::new()));
    }
    body.shells[shell_index].faces.push(face);
    Ok(())
}

/// A ring's coedges as the loop walks it: each piece, in the way round it is read.
/// A ring's coedges over the pieces `from..to` of the ring's own edges, in the face's own `u`.
///
/// A ring stated for the whole profile is read a window at a time and its edges wrap; a ring stated
/// for one window of the profile starts at zero. The `from` a caller passes is which of those it
/// holds, and the pcurves are numbered from it so a face's parameters start at zero either way.
pub(super) fn ring_coedges(
    ring: &Ring,
    from: usize,
    to: usize,
    sense: Sense,
    v: f64,
) -> Vec<(EntityId, Sense, PCurve)> {
    let corners = ring.edges.len();
    let order: Vec<usize> = match sense {
        Sense::Forward => (from..to).collect(),
        Sense::Reversed => (from..to).rev().collect(),
    };
    order
        .into_iter()
        .map(|index| {
            (
                ring.edges[index % corners],
                sense,
                PCurve::Line2 {
                    from: Point2::new((index - from) as f64, v),
                    to: Point2::new((index - from) as f64 + 1.0, v),
                },
            )
        })
        .collect()
}

/// The wall face: the whole parameter rectangle, walked as the low rim, one meridian, the high rim
/// back, and the meridian back.
pub(super) struct Trim<'a> {
    pub(super) panel: &'a Panel,
    pub(super) window: Window,
    /// Where this window starts in the *ring's* own pieces: zero when the ring was stated for the
    /// window, and the window's own start when the ring is the whole profile's.
    pub(super) ring_from: usize,
    pub(super) low: &'a Ring,
    pub(super) high: &'a Ring,
    /// The meridian at the window's first corner, and the one at its last: one edge when the
    /// patch spans the whole profile, because the surface closes there.
    pub(super) first: EntityId,
    pub(super) last: EntityId,
    pub(super) sense: Sense,
}

pub(super) fn add_wall(
    builder: &mut Builder,
    body: &mut Body,
    trim: Trim,
) -> Result<(), KernelError> {
    add_wall_in_shell(builder, body, 0, trim, false)
}

pub(super) fn add_wall_in_shell(
    builder: &mut Builder,
    body: &mut Body,
    shell_index: usize,
    trim: Trim,
    reversed_loop: bool,
) -> Result<(), KernelError> {
    let Trim {
        panel,
        window,
        ring_from,
        low,
        high,
        first,
        last,
        sense,
    } = trim;
    let width = window.pieces();
    let coedges = if !reversed_loop {
        let mut coedges = ring_coedges(low, ring_from, ring_from + width, Sense::Forward, 0.0);
        coedges.push((
            last,
            Sense::Forward,
            PCurve::Line2 {
                from: Point2::new(width as f64, 0.0),
                to: Point2::new(width as f64, 1.0),
            },
        ));
        coedges.extend(ring_coedges(
            high,
            ring_from,
            ring_from + width,
            Sense::Reversed,
            1.0,
        ));
        coedges.push((
            first,
            Sense::Reversed,
            PCurve::Line2 {
                from: Point2::new(0.0, 0.0),
                to: Point2::new(0.0, 1.0),
            },
        ));
        coedges
    } else {
        let mut coedges = ring_coedges(low, ring_from, ring_from + width, Sense::Reversed, 0.0);
        coedges.push((
            first,
            Sense::Forward,
            PCurve::Line2 {
                from: Point2::new(0.0, 0.0),
                to: Point2::new(0.0, 1.0),
            },
        ));
        coedges.extend(ring_coedges(
            high,
            ring_from,
            ring_from + width,
            Sense::Forward,
            1.0,
        ));
        coedges.push((
            last,
            Sense::Reversed,
            PCurve::Line2 {
                from: Point2::new(width as f64, 0.0),
                to: Point2::new(width as f64, 1.0),
            },
        ));
        coedges
    };
    add_face_in_shell(
        builder,
        body,
        shell_index,
        panel.surface.clone(),
        window,
        sense,
        coedges,
    )
}

/// The curve along `v` between two rings at one corner of the profile: the patch's own meridian.
pub(super) fn add_meridian(
    builder: &mut Builder,
    body: &mut Body,
    panel: &Panel,
    column: usize,
    vertices: [EntityId; 2],
) -> Result<EntityId, KernelError> {
    let curve = NurbsCurve::new(
        panel.surface.degree_v,
        panel.surface.control[column].clone(),
        panel.surface.weights[column].clone(),
        panel.surface.knots_v.clone(),
    )
    .map_err(|_| KernelError::Degenerate {
        what: "the wall's own meridian is not a well-formed rational B-spline curve",
    })?;
    Ok(add_edge(builder, body, CurveDef::Nurbs(curve), vertices))
}

/// A cap's trim: which rim it closes, where its apex stands, and how it walks.
pub(super) struct Cap<'a> {
    pub(super) ring: &'a Ring,
    pub(super) window: Window,
    /// The rim's own centre, which the disc fans to.
    pub(super) apex: Point3,
    /// The radial seams at the window's first and last corners, in its own `u`. They are one edge
    /// when the window is the whole profile, because both sides of it are the same line.
    pub(super) seams: [EntityId; 2],
    /// The side the material is *not* on: away from the solid, which is against the loft's own
    /// advance at the near cap and along it at the far one.
    pub(super) outward: Vector3,
    /// How the cap walks its rim, which is always against the wall's: each rim edge is then used
    /// once in each sense, and that is the whole edge-use contract for a cap.
    pub(super) rim: Sense,
}

/// A cap: the rim, and its radial seams read both ways so the disc's loop closes without an edge of
/// its own.
pub(super) fn add_cap(
    builder: &mut Builder,
    body: &mut Body,
    net: &Net,
    cap: Cap,
) -> Result<(), KernelError> {
    let Cap {
        ring,
        window,
        apex,
        seams,
        outward,
        rim,
    } = cap;
    // The apex is the rim's own centre, not the plane's origin: a profile drawn away from its
    // plane's origin — a circle about `(3, 0)`, a rectangle between `2` and `4` — would otherwise
    // fan from a point *outside* itself, which folds the disc through its own rim.
    let surface = cap_surface(
        net,
        &ring.columns[2 * window.from..=2 * window.to],
        window,
        apex,
    )?;
    // The material side is the surface's own normal against the way out of the solid. A cap whose
    // row runs from the rim to the apex faces along the ring's normal, and a loft whose sections
    // advance against their planes' normals needs the *reverse*: the same face would otherwise
    // point into the solid at both ends, and the shell would enclose nothing.
    let face = match crate::nurbs::normal(&surface, 0.5, 0.5) {
        Some(normal) if normal.dot(outward) < 0.0 => Sense::Reversed,
        _ => Sense::Forward,
    };
    let width = window.pieces() as f64;
    let mut coedges = ring_coedges(ring, window.from, window.to, rim, 0.0);
    // The loop walks its seams from where the rim left it: a rim walked backwards leaves at `u = 0`
    // and one walked forwards at `u = width`. Stating them the other way round would jump the trim
    // across the whole patch and back — a polygon that still closes but says the wrong thing.
    let (first, first_at, second, second_at) = match rim {
        Sense::Forward => (seams[1], width, seams[0], 0.0),
        Sense::Reversed => (seams[0], 0.0, seams[1], width),
    };
    for (seam, sense, at) in [
        (first, Sense::Forward, first_at),
        (second, Sense::Reversed, second_at),
    ] {
        coedges.push((
            seam,
            sense,
            PCurve::Line2 {
                from: Point2::new(at, 0.0),
                to: Point2::new(at, 1.0),
            },
        ));
    }
    add_face(builder, body, surface, window, face, coedges)
}

/// An annular cap's trim: joining an outer rim (`v = 0`) to an inner rim (`v = 1`).
pub(super) struct AnnularCap<'a> {
    pub(super) outer: &'a Ring,
    pub(super) inner: &'a Ring,
    pub(super) window: Window,
    /// Radial seam edges from outer corner to inner corner at `[window.from, window.to]`.
    pub(super) seams: [EntityId; 2],
    /// Outward normal direction of this end cap.
    pub(super) outward: Vector3,
    /// How the cap walks the outer rim (`Reversed` at near cap, `Forward` at far cap).
    pub(super) outer_rim: Sense,
}

/// One annular cap patch closing the ring between `outer` and `inner`.
pub(super) fn add_annular_cap(
    builder: &mut Builder,
    body: &mut Body,
    net: &Net,
    cap: AnnularCap,
) -> Result<(), KernelError> {
    let AnnularCap {
        outer,
        inner,
        window,
        seams,
        outward,
        outer_rim,
    } = cap;
    let surface = annular_cap_surface(
        net,
        &outer.columns[2 * window.from..=2 * window.to],
        &inner.columns[2 * window.from..=2 * window.to],
        window,
    )?;
    let face = match crate::nurbs::normal(&surface, 0.5, 0.5) {
        Some(normal) if normal.dot(outward) < 0.0 => Sense::Reversed,
        _ => Sense::Forward,
    };
    let width = window.pieces() as f64;
    let mut coedges = ring_coedges(outer, window.from, window.to, outer_rim, 0.0);
    match outer_rim {
        Sense::Reversed => {
            coedges.push((
                seams[0],
                Sense::Forward,
                PCurve::Line2 {
                    from: Point2::new(0.0, 0.0),
                    to: Point2::new(0.0, 1.0),
                },
            ));
            coedges.extend(ring_coedges(
                inner,
                window.from,
                window.to,
                Sense::Forward,
                1.0,
            ));
            coedges.push((
                seams[1],
                Sense::Reversed,
                PCurve::Line2 {
                    from: Point2::new(width, 0.0),
                    to: Point2::new(width, 1.0),
                },
            ));
        }
        Sense::Forward => {
            coedges.push((
                seams[1],
                Sense::Forward,
                PCurve::Line2 {
                    from: Point2::new(width, 0.0),
                    to: Point2::new(width, 1.0),
                },
            ));
            coedges.extend(ring_coedges(
                inner,
                window.from,
                window.to,
                Sense::Reversed,
                1.0,
            ));
            coedges.push((
                seams[0],
                Sense::Reversed,
                PCurve::Line2 {
                    from: Point2::new(0.0, 0.0),
                    to: Point2::new(0.0, 1.0),
                },
            ));
        }
    }
    add_face(builder, body, surface, window, face, coedges)
}

/// Which side of a wall patch the material is on: the profile runs counter-clockwise, so the
/// outward direction at a piece is its tangent turned a quarter turn away from the material.
pub(super) fn wall_sense(
    surface: &cadio_model::NurbsSurface,
    row: &[Point3],
    window: Window,
    station: &Station,
    v: f64,
) -> Sense {
    let start = 2 * window.from;
    let chord = Vector3::from(row[start + 2]) - Vector3::from(row[start]);
    let tangent = chord.normalized().unwrap_or(station.x);
    let outward = tangent.cross(station.normal());
    // The probe sits in the middle of the window's first piece, at the parameter the station whose
    // frame `outward` came from actually stands at — not at a hardcoded half, which would compare
    // one station's frame with another station's surface.
    let normal = crate::nurbs::normal(surface, 0.5, v);
    match normal {
        Some(normal) if normal.dot(outward) < 0.0 => Sense::Reversed,
        _ => Sense::Forward,
    }
}

/// State every pcurve this build can, check the tolerances are in order, and hand the body back
/// only if it is a body.
pub(super) fn finish(mut body: Body) -> Result<Body, KernelError> {
    crate::pcurve::fill_pcurves(&mut body);
    crate::validate::validate(&body).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(body)
}

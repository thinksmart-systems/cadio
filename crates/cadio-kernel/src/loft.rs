//! Sweep and loft: a profile carried along a spine, or interpolated between sections.
//!
//! One construction serves both calls. The profile becomes a closed rational quadratic `u`
//! direction — a straight segment is a rational quadratic of weight one, an arc one of weight
//! `cos θ/2`, so lines and arcs are the same machinery and a profile that mixes them keeps its
//! exact shape. The stations become the `v` direction: a sweep carries the profile in a
//! rotation-minimizing frame (Wang and Jüttler's double reflection, which has no Frenet normal to
//! turn over where the curvature passes through zero), and a loft interpolates the sections' own
//! control polygons — ruled from two sections, a cubic through interior knots from four on.
//!
//! Every face is trimmed by **one** loop whose pcurves state the whole patch in the face's own
//! parameters: the mass properties then integrate the patch itself rather than a mesh of its rim,
//! and the mesher grids the patch instead of a trim (docs/adr/0037). A wall's loop is the whole
//! parameter rectangle — the low rim, one meridian, the high rim back, the meridian back — so
//! each rim is used once by the wall and once by the cap beyond it, and each meridian once in
//! each sense. When the patch spans the whole profile its two meridians are one curve, and one
//! edge states both sides of the loop.
//!
//! How the wall is cut into patches is decided by what the two kinds of spine need:
//!
//! * An open spine (and every loft) ends in caps, and its wall is cut in half along the profile
//!   when its two ends carry the same ring. Both sides of a cut are the same rings, so the cut's
//!   own sampling meets the caps' rims at the same parameters and every seam is one seam — and no
//!   panel's normal turns more than half a turn, which is what the mesher needs. A wall whose ends
//!   carry rings of different sizes cannot be cut that way without leaving a gap at a cap, so it
//!   stays one panel whose profile direction **closes**: that is the one sampling both caps share.
//! * A spine that closes on itself has no caps to end on, and a patch whose normal turns all the
//!   way round cannot be oriented by a mesher that holds one normal per patch. Its wall is
//!   therefore cut into half the profile by half the spine. The cut is placed so that two patches
//!   across a seam share *both* of their bounding meridians (or both rings), which is what makes
//!   the two sample that seam at the same parameters.
//!
//! Two limits this build does not hide:
//!
//! * A **sharp** corner of the profile makes the wall's normal jump a quarter turn, and a mesher
//!   that samples a patch in eight steps reads that jump as a fold once the sweep also twists or
//!   tapers the wall. Arcs are cut into eighth-turn pieces for that reason; a twisted sweep of a
//!   sharp-cornered profile is meshed only while the sample between two corners still agrees in
//!   sign, which is why the tests round the corners they twist.
//! * A wall that is **not** cut — one whose two ends carry rings of different sizes — is drawn on
//!   one closed-`u` patch so its profile sampling matches the caps' rims without gaps. The mesher
//!   places C0 interior knots on grid vertices and orients each cell by its local surface normal,
//!   so a wrapped wall stays watertight and outward-wound regardless of its position.
//!
//! A cap is a free-form patch here, and flat by construction: its `v` rows run from the rim to the
//! ring's own centre, so the piece between them is the disc exactly. A planar `SurfaceDef::Plane`
//! cap would be meshed from its rim's own samples while the wall is meshed on its patch's grid,
//! and the two would not meet; the patch also states the surface, so the two faces draw one ring.

use std::f64::consts::{FRAC_PI_4, TAU};

use cadio_model::nurbs::NurbsCurve;
use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop,
    PCurve, Plane, Point2, Point3, Profile, Segment, Sense, Shell, SurfaceDef, SurfaceRef,
    Tolerance, Vector3, Vertex,
};

use crate::capability::Capability;
use crate::error::KernelError;

/// What a sweep may add to the frame it carries the profile in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SweepOptions {
    /// How far the profile turns about the spine from its start to its end, in radians.
    pub twist_radians: f64,
    /// How much the profile is scaled at the spine's end; `1.0` keeps its size.
    pub end_scale: f64,
}

impl Default for SweepOptions {
    fn default() -> Self {
        Self {
            twist_radians: 0.0,
            end_scale: 1.0,
        }
    }
}

/// One section of a loft: a profile and the plane it is drawn on.
#[derive(Debug, Clone, PartialEq)]
pub struct LoftSection {
    pub profile: Profile,
    pub plane: Plane,
}

impl LoftSection {
    pub fn new(profile: Profile, plane: Plane) -> Self {
        Self { profile, plane }
    }
}

/// Options for tangent-constrained lofting between sections.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoftOptions {
    /// Optional tangent direction at the start section (`v = 0`).
    pub start_tangent: Option<Vector3>,
    /// Optional tangent direction at the end section (`v = 1`).
    pub end_tangent: Option<Vector3>,
    /// Magnitude multiplier `m_0` for `start_tangent`.
    pub start_magnitude: f64,
    /// Magnitude multiplier `m_1` for `end_tangent`.
    pub end_magnitude: f64,
}

impl Default for LoftOptions {
    fn default() -> Self {
        Self {
            start_tangent: None,
            end_tangent: None,
            start_magnitude: 1.0,
            end_magnitude: 1.0,
        }
    }
}

/// The frame the profile is carried in at one station of a sweep.
///
/// `normal` and `binormal` span the profile's plane, which `tangent` crosses; the profile's own
/// `x` runs along `normal` and its `y` along `binormal`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SweepFrame {
    pub point: Point3,
    pub tangent: Vector3,
    pub normal: Vector3,
    pub binormal: Vector3,
}

/// How many stations one run of the spine is sampled at.
///
/// The `v` direction interpolates them, so this is the resolution the *surface* follows a turning
/// spine at: a cubic through twelve equal spans of a half turn is within a few parts in a million
/// of the turn itself, which is far inside the tolerance a body states.
const STATIONS: usize = 13;

/// The frame the profile is carried in, at `count` stations along `spine`.
///
/// This is the raw rotation-minimizing frame — no twist, no scale, and no closing correction — so
/// a caller can judge it: two consecutive frames' normals are a small rotation apart however the
/// curvature behaves, and at an inflection the Frenet normal turns over while this one does not.
pub fn sweep_frames(spine: &CurveDef, count: usize) -> Result<Vec<SweepFrame>, KernelError> {
    if count < 2 {
        return Err(KernelError::Degenerate {
            what: "a frame needs two stations to be a frame",
        });
    }
    let frames = raw_frames(spine, count)?;
    Ok(frames
        .into_iter()
        .map(|frame| SweepFrame {
            point: frame.point,
            tangent: frame.tangent,
            normal: frame.normal,
            binormal: frame.tangent.cross(frame.normal),
        })
        .collect())
}

/// Sweep `profile` along `spine`, carrying it in a rotation-minimizing frame.
///
/// An open spine is capped at both ends; a closed one closes into a ring with no caps, which
/// needs a twist that is a whole number of turns and an `end_scale` of one, or the two ends would
/// not meet.
pub fn sweep_along_curve(
    profile: &Profile,
    spine: &CurveDef,
    options: SweepOptions,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let net = profile_net(profile)?;
    check_options(options)?;
    let closed = spine.is_closed();
    if closed {
        let turns = options.twist_radians / TAU;
        if (turns - turns.round()).abs() > 1e-9 {
            return Err(KernelError::unsupported(
                Capability::Sweep,
                "a closed spine closes only if the profile's twist is a whole number of turns, or \
                 the two ends of the sweep would meet at different angles",
            ));
        }
        if (options.end_scale - 1.0).abs() > 1e-12 {
            return Err(KernelError::unsupported(
                Capability::Sweep,
                "a closed spine closes only at an end scale of one, or the two ends of the sweep \
                 would meet at different sizes",
            ));
        }
    }
    let stations = sweep_stations(spine, closed, options)?;
    let rows: Vec<Vec<Point3>> = stations.iter().map(|station| ring(&net, station)).collect();
    let mut builder = Builder::new();
    let mut body = empty_body(&mut builder, tolerance);
    if closed {
        closed_wall(&mut builder, &mut body, &net, &stations, &rows)?;
    } else {
        open_wall(&mut builder, &mut body, &net, &stations, &rows)?;
    }
    finish(body)
}

/// Loft through `sections`, in the order they are given.
///
/// Two sections are joined by a ruled patch; three or more are interpolated in `v` with a cubic
/// through interior knots, so the wall is smooth across the sections instead of creased at them.
/// Every section has to be the same profile — the same count of lines and arcs, and the same
/// sweeps — because one patch carries all of them, and a section that is a different shape would
/// need a surface this build cannot state.
pub fn loft_sections(sections: &[LoftSection], tolerance: Tolerance) -> Result<Body, KernelError> {
    loft_sections_with_options(sections, LoftOptions::default(), tolerance)
}

/// Loft through `sections` with optional start and end tangent constraints.
///
/// When either `start_tangent` or `end_tangent` is `Some`, solves the `(K + 2) × (K + 2)`
/// clamped-end cubic B-spline interpolation in `v` with `S_v(u, 0) = m_0 * T_start` and
/// `S_v(u, 1) = m_1 * T_end`.
pub fn loft_sections_with_options(
    sections: &[LoftSection],
    options: LoftOptions,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    if sections.len() < 2 {
        return Err(KernelError::unsupported(
            Capability::Sweep,
            "a loft needs at least two sections: one is a profile, not a solid",
        ));
    }
    if !options.start_magnitude.is_finite()
        || options.start_magnitude <= 0.0
        || !options.end_magnitude.is_finite()
        || options.end_magnitude <= 0.0
    {
        return Err(KernelError::Degenerate {
            what: "loft tangent magnitude must be positive and finite",
        });
    }
    if let Some(t) = options.start_tangent
        && (!t.x.is_finite() || !t.y.is_finite() || !t.z.is_finite() || t.length() <= 1e-12)
    {
        return Err(KernelError::Degenerate {
            what: "loft start tangent is non-finite or has zero length",
        });
    }
    if let Some(t) = options.end_tangent
        && (!t.x.is_finite() || !t.y.is_finite() || !t.z.is_finite() || t.length() <= 1e-12)
    {
        return Err(KernelError::Degenerate {
            what: "loft end tangent is non-finite or has zero length",
        });
    }
    let mut nets = Vec::with_capacity(sections.len());
    for section in sections {
        nets.push(profile_net(&section.profile)?);
    }
    for net in &nets[1..] {
        if net.weights.len() != nets[0].weights.len()
            || net
                .weights
                .iter()
                .zip(&nets[0].weights)
                .any(|(one, other)| (one - other).abs() > 1e-12)
        {
            return Err(KernelError::unsupported(
                Capability::Sweep,
                "the sections are not the same profile: a loft needs matching segments, so every \
                 section has the same count of lines and arcs and the same sweeps as the first",
            ));
        }
    }
    let stations = section_stations(sections, tolerance)?;
    let net = &nets[0];
    let rows: Vec<Vec<Point3>> = sections
        .iter()
        .zip(&nets)
        .map(|(section, net)| {
            net.points
                .iter()
                .map(|point| section.plane.point_at(point.x, point.y, 0.0))
                .collect()
        })
        .collect();
    let mut builder = Builder::new();
    let mut body = empty_body(&mut builder, tolerance);
    open_wall_with_options(&mut builder, &mut body, net, &stations, &rows, options)?;
    finish(body)
}

/// Skin a profile through precomputed `stations` (used by `sweep::sweep_with_guides`).
pub(crate) fn skin_stations(
    profile: &Profile,
    stations: &[Station],
    closed: bool,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let net = profile_net(profile)?;
    let rows: Vec<Vec<Point3>> = stations.iter().map(|station| ring(&net, station)).collect();
    let mut builder = Builder::new();
    let mut body = empty_body(&mut builder, tolerance);
    if closed {
        closed_wall(&mut builder, &mut body, &net, stations, &rows)?;
    } else {
        open_wall(&mut builder, &mut body, &net, stations, &rows)?;
    }
    finish(body)
}

// ---------------------------------------------------------------------------------------------
// The two walls
// ---------------------------------------------------------------------------------------------

/// An open spine's wall: one patch over the whole profile, capped at both ends.
///
/// The profile is the patch's **closed** direction, so the mesher samples every ring uniformly at
/// the same parameters on both sides of each seam, and a cap's rim — the same ring — is the same
/// points.
fn open_wall(
    builder: &mut Builder,
    body: &mut Body,
    net: &Net,
    stations: &[Station],
    rows: &[Vec<Point3>],
) -> Result<(), KernelError> {
    open_wall_with_options(builder, body, net, stations, rows, LoftOptions::default())
}

fn open_wall_with_options(
    builder: &mut Builder,
    body: &mut Body,
    net: &Net,
    stations: &[Station],
    rows: &[Vec<Point3>],
    options: LoftOptions,
) -> Result<(), KernelError> {
    let last = rows.len() - 1;
    // The profile is cut in two when the wall's two ends carry the same ring: the cut's own
    // sampling then meets the caps' rims at the same parameters, so every seam is one seam.
    let windows = if same_shape(&rows[0], &rows[last]) {
        let corner = net.pieces / 2;
        vec![
            Window {
                from: 0,
                to: corner,
            },
            Window {
                from: corner,
                to: net.pieces,
            },
        ]
    } else {
        vec![Window {
            from: 0,
            to: net.pieces,
        }]
    };
    // One ring of topology per end, stated for the whole profile and read a window at a time: the
    // panels either side of a cut then share that cut's corners, which is what lets one meridian
    // and one radial seam be stated once and read from both.
    let whole = Window {
        from: 0,
        to: net.pieces,
    };
    let low = add_ring(builder, body, net, &rows[0], whole)?;
    let high = add_ring(builder, body, net, &rows[last], whole)?;
    let middle = rows.len() / 2;
    let panels: Vec<Panel> = windows
        .iter()
        .map(|window| panel_with_options(net, rows, *window, options))
        .collect::<Result<_, KernelError>>()?;
    // One meridian per corner the panels are cut at, stated once and read from both sides: two
    // panels either side of a cut then use one edge, once in each sense.
    let mut meridians: Vec<(usize, EntityId)> = Vec::new();
    for (index, window) in windows.iter().enumerate() {
        let stated = &panels[index];
        for (corner, column) in [
            (window.from, 0usize),
            (corner_index(window.to, net), 2 * window.pieces()),
        ] {
            if meridians.iter().any(|(at, _)| *at == corner) {
                continue;
            }
            let meridian = add_meridian(
                builder,
                body,
                stated,
                column,
                [low.vertices[corner], high.vertices[corner]],
            )?;
            meridians.push((corner, meridian));
        }
    }
    let meridian_at = |corner: usize| -> Result<EntityId, KernelError> {
        meridians
            .iter()
            .find(|(at, _)| *at == corner)
            .map(|(_, meridian)| *meridian)
            .ok_or(KernelError::Degenerate {
                what: "a wall's meridian is missing from the wall it bounds",
            })
    };
    for (index, window) in windows.iter().enumerate() {
        let panel = &panels[index];
        add_wall(
            builder,
            body,
            Trim {
                panel,
                window: *window,
                ring_from: window.from,
                low: &low,
                high: &high,
                first: meridian_at(window.from)?,
                last: meridian_at(corner_index(window.to, net))?,
                sense: wall_sense(
                    &panel.surface,
                    net,
                    *window,
                    &stations[middle],
                    panel.params[middle],
                ),
            },
        )?;
    }
    // The way out of the solid at each cap is the step along the loft, taken against it at the near
    // cap and with it at the far one, so both caps face outward whichever way the sections advance.
    let advance = |from: Point3, to: Point3| -> Result<Vector3, KernelError> {
        (Vector3::from(to) - Vector3::from(from))
            .normalized()
            .ok_or(KernelError::Degenerate {
                what: "two stations stand in one place, so the sweep has no side to cap",
            })
    };
    for (ring, from, to, rim, way) in [
        (&low, 0usize, 1usize, Sense::Reversed, -1.0),
        (&high, last - 1, last, Sense::Forward, 1.0),
    ] {
        let apex_at = row_centre(&ring.columns);
        let apex = add_vertex(builder, body, apex_at);
        let outward = advance(stations[from].centre, stations[to].centre)? * way;
        // One radial seam per corner the panels are cut at: the caps either side of a cut meet along
        // it, so each is stated once and read from both sides.
        let mut seams: Vec<(usize, EntityId)> = Vec::new();
        for window in &windows {
            for corner in [window.from, corner_index(window.to, net)] {
                if seams.iter().any(|(at, _)| *at == corner) {
                    continue;
                }
                let seam = add_edge(
                    builder,
                    body,
                    CurveDef::line(ring.columns[2 * corner], apex_at),
                    [ring.vertices[corner], apex],
                );
                seams.push((corner, seam));
            }
        }
        for window in &windows {
            let seam_at = |corner: usize| -> Result<EntityId, KernelError> {
                seams
                    .iter()
                    .find(|(at, _)| *at == corner)
                    .map(|(_, seam)| *seam)
                    .ok_or(KernelError::Degenerate {
                        what: "a cap's radial seam is missing from the cap it closes",
                    })
            };
            let close = corner_index(window.to, net);
            add_cap(
                builder,
                body,
                net,
                Cap {
                    ring,
                    window: *window,
                    apex: apex_at,
                    seams: [seam_at(window.from)?, seam_at(close)?],
                    outward,
                    rim,
                },
            )?;
        }
    }
    Ok(())
}

/// A corner of the profile as an index into a ring stated for the whole profile: the closing corner
/// is the first one.
fn corner_index(corner: usize, net: &Net) -> usize {
    corner % net.pieces
}

/// Whether two rings are the same shape: the same distances from each of their own centres, in the
/// same order. A ring turned or moved is the same shape; a ring scaled is not.
fn same_shape(first: &[Point3], last: &[Point3]) -> bool {
    if first.len() != last.len() || first.len() < 3 {
        return false;
    }
    let (one, two) = (row_centre(first), row_centre(last));
    let size = first
        .iter()
        .map(|point| point.distance(one))
        .fold(0.0f64, f64::max);
    if size <= 0.0 {
        return false;
    }
    first
        .iter()
        .zip(last)
        .all(|(a, b)| (a.distance(one) - b.distance(two)).abs() <= 1e-9 * size)
}

fn add_vertex(builder: &mut Builder, body: &mut Body, point: Point3) -> EntityId {
    let id = builder.id();
    body.vertices.push(Vertex {
        id,
        point,
        tolerance: body.tolerance,
    });
    id
}

/// A closed spine's wall: half the profile by half the spine, with no caps.
///
/// Two patches across a seam share both of their bounding meridians — the pair of cuts is the
/// same pair for both — and two patches across the half-way ring share both of their bounding
/// rings. Sharing both boundaries is what makes the mesher's own sampling of the seam agree, so
/// the ring closes without a cap, and no patch's normal turns more than a half turn.
fn closed_wall(
    builder: &mut Builder,
    body: &mut Body,
    net: &Net,
    stations: &[Station],
    rows: &[Vec<Point3>],
) -> Result<(), KernelError> {
    let last = stations.len() - 1;
    let middle = last / 2;
    let corner = net.pieces / 2;
    let windows = [
        Window {
            from: 0,
            to: corner,
        },
        Window {
            from: corner,
            to: net.pieces,
        },
    ];
    let runs = [(0usize, middle), (middle, last)];
    // The rings at the two stands the runs meet at. The last stand is the first — the spine
    // closes — so it shares that ring rather than stating one twice.
    let whole = Window {
        from: 0,
        to: net.pieces,
    };
    let mut rings: Vec<Ring> = Vec::new();
    for stand in [0usize, middle] {
        rings.push(add_ring(builder, body, net, &rows[stand], whole)?);
    }
    for (index, (from, to)) in runs.iter().enumerate() {
        let panels = [
            panel(net, &rows[*from..=*to], windows[0])?,
            panel(net, &rows[*from..=*to], windows[1])?,
        ];
        let low = &rings[index];
        let high = if index + 1 < runs.len() {
            &rings[index + 1]
        } else {
            &rings[0]
        };
        // One meridian per cut of the profile, shared by the two patches either side of it: the
        // two are cut at the same pair of corners, which is what makes their sampling agree.
        let at_corner = add_meridian(
            builder,
            body,
            &panels[0],
            0,
            [low.vertices[0], high.vertices[0]],
        )?;
        let at_middle = add_meridian(
            builder,
            body,
            &panels[0],
            2 * corner,
            [low.vertices[corner], high.vertices[corner]],
        )?;
        let middle = (*to - *from) / 2;
        let seam_station = &stations[*from + middle];
        for (half, window) in windows.iter().enumerate() {
            let panel = &panels[half];
            let sense = wall_sense(
                &panel.surface,
                net,
                *window,
                seam_station,
                panel.params[middle],
            );
            let (first, last) = if half == 0 {
                (at_corner, at_middle)
            } else {
                (at_middle, at_corner)
            };
            add_wall(
                builder,
                body,
                Trim {
                    panel,
                    window: *window,
                    ring_from: window.from,
                    low,
                    high,
                    first,
                    last,
                    sense,
                },
            )?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The profile as a `u` direction
// ---------------------------------------------------------------------------------------------

/// The profile as one closed rational quadratic curve: its control points, their weights, and how
/// many quadratic pieces it is made of.
///
/// The `u` domain is `[0, pieces]`, one unit per piece. A straight segment's middle control point
/// is its own midpoint at weight one, which is the segment exactly; an arc's is the meeting of its
/// end tangents at weight `cos θ/2`, which is the arc exactly, and an arc is cut into eighth-turn
/// pieces so that the wall's own normal turns slowly enough for a reader that samples the patch in
/// eight steps to see it turning rather than jumping.
struct Net {
    points: Vec<Point2>,
    weights: Vec<f64>,
    pieces: usize,
}

impl Net {
    /// The unit tangent of a piece, in the profile's own plane.
    fn outgoing(&self, piece: usize) -> Point2 {
        let start = self.points[2 * piece];
        let end = self.points[(2 * piece + 2) % (self.points.len() - 1)];
        let d = Point2::new(end.x - start.x, end.y - start.y);
        let length = d.x.hypot(d.y);
        if length <= f64::MIN_POSITIVE {
            Point2::new(1.0, 0.0)
        } else {
            Point2::new(d.x / length, d.y / length)
        }
    }
}

/// Which pieces of the profile one patch covers, `from..to` in piece indices.
#[derive(Debug, Clone, Copy)]
struct Window {
    from: usize,
    to: usize,
}

impl Window {
    fn pieces(self) -> usize {
        self.to - self.from
    }
}

/// The `u` knot vector of a window: the same clamped, corner-touching vector as the whole net's,
/// over the pieces the window holds.
fn window_knots(pieces: usize) -> Vec<f64> {
    let mut knots = vec![0.0; 3];
    for index in 1..pieces {
        knots.extend([index as f64, index as f64]);
    }
    knots.extend([pieces as f64; 3]);
    knots
}

/// The profile's own points as the `u` net, refusing what this construction cannot carry.
fn profile_net(profile: &Profile) -> Result<Net, KernelError> {
    if let Err(problem) = profile.check() {
        return Err(KernelError::Degenerate {
            what: problem.words(),
        });
    }
    if !profile.holes().is_empty() {
        return Err(KernelError::unsupported(
            Capability::Sweep,
            "a profile with holes would carry several loops through the sweep, which is a face \
             with a hole in its side rather than a wall; that is not this closure",
        ));
    }
    let segments = profile.segments();
    let mut points: Vec<Point2> = Vec::new();
    let mut weights: Vec<f64> = Vec::new();
    let mut pieces = 0usize;
    for segment in segments {
        match *segment {
            Segment::Line { from, to } => {
                points.push(from);
                weights.push(1.0);
                points.push(from.midpoint(to));
                weights.push(1.0);
                pieces += 1;
            }
            Segment::Arc {
                centre,
                radius,
                from,
                ..
            } => {
                // `sweep` is signed — negative for a clockwise arc — so the walk through the pieces
                // and the tangent reach both carry the direction already. Applying the direction a
                // second time as a separate sign would put a clockwise piece's middle control point
                // on the *opposite* tangent, which is a fillet bulging the wrong way.
                let sweep = segment.sweep();
                let count = ((sweep.abs() / FRAC_PI_4).ceil() as usize).max(1);
                let step = sweep / count as f64;
                let start = (from.y - centre.y).atan2(from.x - centre.x);
                for index in 0..count {
                    let angle = start + step * index as f64;
                    let (sin, cos) = angle.sin_cos();
                    // The point at the piece's start, and the meeting of its tangent with the next
                    // piece's: a reach of `radius * tan(step/2)` along the tangent at `at`, which is
                    // the quadratic that carries the piece's weight `cos(step/2)`.
                    let at = Point2::new(centre.x + radius * cos, centre.y + radius * sin);
                    let reach = radius * (step * 0.5).tan();
                    let middle = Point2::new(at.x - reach * sin, at.y + reach * cos);
                    points.push(at);
                    weights.push(1.0);
                    points.push(middle);
                    weights.push((step * 0.5).cos());
                    pieces += 1;
                }
            }
        }
    }
    let first = points[0];
    points.push(first);
    weights.push(1.0);
    Ok(Net {
        points,
        weights,
        pieces,
    })
}

// ---------------------------------------------------------------------------------------------
// Stations: where the profile is carried to
// ---------------------------------------------------------------------------------------------

/// The profile's own frame at one station: its centre, its two in-plane directions, and its scale.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Station {
    pub(crate) centre: Point3,
    pub(crate) x: Vector3,
    pub(crate) y: Vector3,
    pub(crate) scale: f64,
}

impl Station {
    /// A point of the profile, carried to this station.
    fn lift(&self, point: Point2) -> Point3 {
        self.centre + (self.x * point.x + self.y * point.y) * self.scale
    }

    /// The ring's own normal: the direction its `x` and `y` cross along.
    fn normal(&self) -> Vector3 {
        self.x.cross(self.y)
    }
}

/// The whole profile as the ring's control points at one station.
fn ring(net: &Net, station: &Station) -> Vec<Point3> {
    net.points
        .iter()
        .map(|point| station.lift(*point))
        .collect()
}

fn sweep_stations(
    spine: &CurveDef,
    closed: bool,
    options: SweepOptions,
) -> Result<Vec<Station>, KernelError> {
    let count = if closed { 2 * STATIONS - 1 } else { STATIONS };
    let frames = raw_frames(spine, count)?;
    let mut span = 0.0f64;
    for pair in frames.windows(2) {
        span += pair[0].point.distance(pair[1].point);
    }
    if !span.is_finite() || span <= 0.0 {
        return Err(KernelError::Degenerate {
            what: "the spine has no length, so there is nothing to carry the profile along",
        });
    }
    // A frame that comes back turned has to be turned back by the amount it drifted, spread along
    // the spine, or the seam would take the whole correction in one step.
    let correction = if closed { -closing_angle(&frames) } else { 0.0 };
    let mut stations = Vec::with_capacity(count);
    for (index, frame) in frames.iter().enumerate() {
        let share = index as f64 / (count - 1) as f64;
        let angle = options.twist_radians * share + correction * share;
        let (sin, cos) = angle.sin_cos();
        let x = frame.normal * cos + frame.binormal * sin;
        let y = frame.tangent.cross(x);
        stations.push(Station {
            centre: frame.point,
            x,
            y,
            scale: 1.0 + (options.end_scale - 1.0) * share,
        });
    }
    if closed {
        // The last station *is* the first: the surface's two ends share one ring, and a ring that
        // differed in its last bits would be two rings the mesher could not join.
        stations[count - 1] = stations[0];
    }
    Ok(stations)
}

fn check_options(options: SweepOptions) -> Result<(), KernelError> {
    if !options.twist_radians.is_finite() {
        return Err(KernelError::Degenerate {
            what: "the twist is not a finite angle",
        });
    }
    if !(options.end_scale.is_finite() && options.end_scale > 0.0) {
        return Err(KernelError::Degenerate {
            what: "the end scale must be a positive, finite factor",
        });
    }
    Ok(())
}

/// The sections' frames, in the order they are given, refusing a set a single surface cannot join.
fn section_stations(
    sections: &[LoftSection],
    tolerance: Tolerance,
) -> Result<Vec<Station>, KernelError> {
    let stations: Vec<Station> = sections
        .iter()
        .map(|section| Station {
            centre: section.plane.origin,
            x: section.plane.x_axis,
            y: section.plane.y_axis(),
            scale: 1.0,
        })
        .collect();
    // Every section is checked against the step to the *next* section rather than against one
    // direction for the whole loft. A loft whose sections stay on parallel planes but step
    // sideways, or whose planes turn smoothly with a bent path, is a wall like any other; what a
    // section may not do is stand where the one before it stands, face away from the step it makes
    // — which would carry the wall through its own far side — or fold the loft back on itself.
    let mut previous: Option<Vector3> = None;
    let mut facing = 0.0f64;
    for pair in stations.windows(2) {
        let chord = Vector3::from(pair[1].centre) - Vector3::from(pair[0].centre);
        let length = chord.length();
        if !length.is_finite() || length <= tolerance.linear.max(f64::MIN_POSITIVE) {
            return Err(KernelError::Degenerate {
                what: "two sections stand in the same place, so the loft has a step of no length",
            });
        }
        let forward = chord * (1.0 / length);
        for station in [&pair[0], &pair[1]] {
            let side = station.normal().dot(forward);
            if !side.abs().is_finite() || side.abs() <= 1e-9 {
                return Err(KernelError::Unsupported {
                    capability: Capability::Sweep,
                    reason: "a section's plane stands edge-on to the step between it and its \
                             neighbour, so the wall between them would have no width"
                        .into(),
                });
            }
            // A section may face along the step or against it — a loft that closes against its own
            // planes is still a solid, and the wall and both caps read their side from the
            // geometry — but one section may not disagree with its neighbours about which it is.
            if facing == 0.0 {
                facing = side.signum();
            } else if side.signum() != facing {
                return Err(KernelError::unsupported(
                    Capability::Sweep,
                    "two sections are drawn on planes that face opposite ways, which would turn \
                     the loft inside out between them",
                ));
            }
        }
        if let Some(previous) = previous
            && previous.dot(forward) < 0.0
        {
            return Err(KernelError::unsupported(
                Capability::Sweep,
                "the loft turns back on itself between two steps: a section stands behind the one \
                 before it, which is a wall that folds through the sections it joins",
            ));
        }
        previous = Some(forward);
    }
    Ok(stations)
}

// ---------------------------------------------------------------------------------------------
// Rotation-minimizing frame
// ---------------------------------------------------------------------------------------------

struct RawFrame {
    point: Point3,
    tangent: Vector3,
    normal: Vector3,
    binormal: Vector3,
}

/// The points and tangents of `count` stations, and the rotation-minimizing normal each carries.
fn raw_frames(spine: &CurveDef, count: usize) -> Result<Vec<RawFrame>, KernelError> {
    let mut points = Vec::with_capacity(count);
    let mut tangents = Vec::with_capacity(count);
    for index in 0..count {
        let share = index as f64 / (count - 1) as f64;
        points.push(spine.point_at(share));
        tangents.push(tangent_at(spine, share));
    }
    for pair in tangents.windows(2) {
        if pair[0].dot(pair[1]) <= 0.0 {
            return Err(KernelError::Unsupported {
                capability: Capability::Sweep,
                reason: "the spine doubles back on itself: a frame cannot be carried through a \
                         turn of a half circle between two stations"
                    .into(),
            });
        }
    }
    // Wang and Jüttler's double reflection: reflect the previous normal in the plane that takes
    // one station to the next, then reflect that in the plane that takes the previous tangent to
    // the next one. Neither plane mentions curvature, so there is nothing here to turn over where
    // the curvature passes through zero.
    let mut normals = Vec::with_capacity(count);
    normals.push(seed_normal(tangents[0]));
    for index in 1..count {
        let step = Vector3::from(points[index]) - Vector3::from(points[index - 1]);
        let square = step.dot(step);
        let mut normal = normals[index - 1];
        if square > f64::MIN_POSITIVE {
            let factor = 2.0 / square;
            let across = normal - step * (factor * step.dot(normal));
            let turned = tangents[index - 1] - step * (factor * step.dot(tangents[index - 1]));
            let second = tangents[index] - turned;
            let width = second.dot(second);
            normal = if width > f64::MIN_POSITIVE {
                across - second * (2.0 / width * second.dot(across))
            } else {
                across
            };
        }
        normals.push(orthogonal(normal, tangents[index]));
    }
    Ok((0..count)
        .map(|index| RawFrame {
            point: points[index],
            tangent: tangents[index],
            normal: normals[index],
            binormal: tangents[index].cross(normals[index]),
        })
        .collect())
}

/// How far the frame has drifted after one whole turn of a closed spine, in the tangent's own
/// sense of rotation.
fn closing_angle(frames: &[RawFrame]) -> f64 {
    let (Some(first), Some(last)) = (frames.first(), frames.last()) else {
        return 0.0;
    };
    let cos = first.normal.dot(last.normal);
    let sin = first.normal.cross(last.normal).dot(first.tangent);
    sin.atan2(cos)
}

/// The unit tangent of the spine at a share of it.
fn tangent_at(spine: &CurveDef, share: f64) -> Vector3 {
    if let CurveDef::Nurbs(curve) = spine {
        let [low, high] = curve.domain();
        let derivative = crate::nurbs_ops::evaluate_curve_d2(curve, low + (high - low) * share).d1;
        if let Some(unit) = derivative.normalized() {
            return unit;
        }
    }
    // A symmetric difference, one-sided at the ends so it never reads outside the curve's own
    // stated run: this build has one place that turns a spine into a direction and it reads every
    // variant of the model's curve through it.
    let step = 1e-5;
    let low = (share - step).max(0.0);
    let high = (share + step).min(1.0);
    let (from, to) = (spine.point_at(low), spine.point_at(high));
    (Vector3::from(to) - Vector3::from(from))
        .normalized()
        .unwrap_or_else(|| CurveDef::basis(Vector3::new(0.0, 0.0, 1.0)).0)
}

/// A unit direction across the tangent, to start the frame.
fn seed_normal(tangent: Vector3) -> Vector3 {
    orthogonal(CurveDef::basis(tangent).0, tangent)
}

/// `direction` with its component along `axis` removed, normalized.
fn orthogonal(direction: Vector3, axis: Vector3) -> Vector3 {
    let across = direction - axis * direction.dot(axis);
    across
        .normalized()
        .or_else(|| CurveDef::basis(axis).0.normalized())
        .unwrap_or(Vector3::new(1.0, 0.0, 0.0))
}

// ---------------------------------------------------------------------------------------------
// The patch: one window of the profile, one run of the stations
// ---------------------------------------------------------------------------------------------

/// One wall patch, and where along `v` its rows stand.
struct Panel {
    surface: cadio_model::NurbsSurface,
    params: Vec<f64>,
}

/// The patch carrying a window of the profile through `rows`, interpolated in `v`.
///
/// The columns are interpolated rather than the surface, because one station's ring is one
/// control polygon: an interpolant that passes through every section's own polygon passes through
/// every section's own ring, which is the property a loft is stated in.
fn panel(net: &Net, rows: &[Vec<Point3>], window: Window) -> Result<Panel, KernelError> {
    panel_with_options(net, rows, window, LoftOptions::default())
}

fn panel_with_options(
    net: &Net,
    rows: &[Vec<Point3>],
    window: Window,
    options: LoftOptions,
) -> Result<Panel, KernelError> {
    if options.start_tangent.is_none() && options.end_tangent.is_none() {
        let (degree, knots, params) = v_layout(rows);
        let columns = 2 * window.pieces() + 1;
        let mut control: Vec<Vec<Point3>> = Vec::with_capacity(columns);
        let mut weights: Vec<Vec<f64>> = Vec::with_capacity(columns);
        for column in 0..columns {
            let at = 2 * window.from + column;
            let values: Vec<Point3> = rows.iter().map(|row| row[at]).collect();
            let fitted =
                interpolate(&values, degree, &knots, &params).ok_or(KernelError::Degenerate {
                    what: "the sections do not determine a smooth wall between them",
                })?;
            control.push(fitted);
            weights.push(vec![net.weights[at]; rows.len()]);
        }
        let surface = cadio_model::NurbsSurface::new(
            2,
            degree,
            control,
            weights,
            window_knots(window.pieces()),
            knots,
        )
        .map_err(|_| KernelError::Degenerate {
            what: "the sweep's own surface is not a well-formed rational B-spline surface",
        })?;
        return Ok(Panel { surface, params });
    }

    let k = rows.len();
    let params = chord_params(rows);
    let degree = 3usize;
    let n_ctrl = k + 2;
    let mut knots = vec![0.0; 4];
    for &p in &params[1..(k - 1)] {
        knots.push(p);
    }
    knots.extend(std::iter::repeat_n(1.0, 4));

    let columns = 2 * window.pieces() + 1;
    let mut control: Vec<Vec<Point3>> = Vec::with_capacity(columns);
    let mut weights: Vec<Vec<f64>> = Vec::with_capacity(columns);
    for column in 0..columns {
        let at = 2 * window.from + column;
        let values: Vec<Point3> = rows.iter().map(|row| row[at]).collect();
        let d_start = match options.start_tangent {
            Some(t) => t * options.start_magnitude,
            None => {
                let dt = (params[1] - params[0]).max(1e-12);
                (Vector3::from(values[1]) - Vector3::from(values[0])) * (1.0 / dt)
            }
        };
        let d_end = match options.end_tangent {
            Some(t) => t * options.end_magnitude,
            None => {
                let dt = (params[k - 1] - params[k - 2]).max(1e-12);
                (Vector3::from(values[k - 1]) - Vector3::from(values[k - 2])) * (1.0 / dt)
            }
        };
        let fitted = interpolate_with_tangents(&values, &knots, &params, d_start, d_end).ok_or(
            KernelError::Degenerate {
                what: "the tangent-constrained sections do not determine a smooth wall",
            },
        )?;
        control.push(fitted);
        weights.push(vec![net.weights[at]; n_ctrl]);
    }
    let surface = cadio_model::NurbsSurface::new(
        2,
        degree,
        control,
        weights,
        window_knots(window.pieces()),
        knots,
    )
    .map_err(|_| KernelError::Degenerate {
        what: "the tangent-constrained loft surface is not a well-formed NURBS surface",
    })?;
    Ok(Panel { surface, params })
}

/// The flat disc that closes a ring: `v` runs from the rim to the ring's own centre.
fn cap_surface(
    net: &Net,
    rim: &[Point3],
    window: Window,
    centre: Point3,
) -> Result<cadio_model::NurbsSurface, KernelError> {
    // The centre is stated as a ring `NUB` across rather than as one point repeated: a row whose
    // points are all equal leaves the patch's normal there to the rounding of a cancellation, and
    // a normal that is noise reads as a fold. A ring this small states the normal the disc has
    // everywhere, and the mesher treats a ring below its own point identity as the point it is, so
    // the cap still closes as a fan to that point.
    const NUB: f64 = 1e-10;
    let reach = rim
        .iter()
        .map(|point| point.distance(centre))
        .fold(0.0f64, f64::max);
    let shrink = if reach > 0.0 { NUB / reach } else { 0.0 };
    let offset = |point: Point3| Vector3::from(point) - Vector3::from(centre);
    let control: Vec<Vec<Point3>> = rim
        .iter()
        .map(|point| vec![*point, centre + offset(*point) * shrink])
        .collect();
    let weights: Vec<Vec<f64>> = net.weights[2 * window.from..=2 * window.to]
        .iter()
        .map(|weight| vec![*weight, *weight])
        .collect();
    cadio_model::NurbsSurface::new(
        2,
        1,
        control,
        weights,
        window_knots(window.pieces()),
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .map_err(|_| KernelError::Degenerate {
        what: "the cap's own surface is not a well-formed rational B-spline surface",
    })
}

/// The degree, knots and station parameters of a `v` direction through `rows` stations.
///
/// The stations are spaced by the distance between them, not by their index. A loft whose sections
/// stand at `z = 0`, `0.5` and `2.5` is not a loft whose middle section is half way along `v`:
/// spacing the parameters by index fits `z(v) = 3v² - 0.5v` through them, whose slope at the start
/// is negative — the wall leaves the start cap *backwards*, crosses it, and passes through itself.
/// Chord-length parameters put the middle section at `v = 0.2`, where the interpolant through three
/// collinear-in-`z` stations is the straight line they describe. The knots are then Piegl and
/// Tiller's averages of those parameters, which keeps the collocation matrix solvable.
///
/// The parameters are already the share of the way along `v` each row stands at, so a caller that
/// wants to probe the patch *at* a station has the number it needs.
fn v_layout(rows: &[Vec<Point3>]) -> (usize, Vec<f64>, Vec<f64>) {
    let count = rows.len();
    let degree = 3.min(count - 1).max(1);
    let params = chord_params(rows);
    let mut knots = vec![0.0; degree + 1];
    for index in 1..=(count - degree - 1) {
        let sum: f64 = params[index..index + degree].iter().sum();
        knots.push(sum / degree as f64);
    }
    knots.extend(std::iter::repeat_n(1.0, degree + 1));
    (degree, knots, params)
}

/// How far along `v` each row stands, by the chord length between the rows' own centres.
///
/// Rows that all stand in one place have no chord to measure: they state uniform parameters rather
/// than dividing by zero. The callers have already refused a loft of no length, so this is the
/// fallback of a surface that is degenerate anyway, not a case a caller can reach.
fn chord_params(rows: &[Vec<Point3>]) -> Vec<f64> {
    let centres: Vec<Point3> = rows.iter().map(|row| row_centre(row)).collect();
    let steps: Vec<f64> = centres
        .windows(2)
        .map(|pair| pair[0].distance(pair[1]))
        .collect();
    let total: f64 = steps.iter().sum();
    let uniform = |count: usize| -> Vec<f64> {
        (0..count)
            .map(|index| index as f64 / (count - 1) as f64)
            .collect()
    };
    if !total.is_finite() || total <= 0.0 || steps.iter().any(|step| *step <= 0.0) {
        return uniform(rows.len());
    }
    let mut walked = 0.0;
    let mut params = Vec::with_capacity(rows.len());
    params.push(0.0);
    for step in steps {
        walked += step;
        params.push(walked / total);
    }
    params
}

/// The centre of a ring's own control polygon: the point the ring stands about.
///
/// A closed ring repeats its first corner at the end, so the closing point is not counted twice.
fn row_centre(row: &[Point3]) -> Point3 {
    let closes = row.len() > 2 && row[0] == row[row.len() - 1];
    let count = if closes { row.len() - 1 } else { row.len() };
    let sum = row[..count]
        .iter()
        .fold(Vector3::ZERO, |sum, point| sum + Vector3::from(*point));
    let mean = sum * (1.0 / count as f64);
    Point3::new(mean.x, mean.y, mean.z)
}

/// Solve the `(K + 2) × (K + 2)` clamped-end cubic B-spline interpolation system with end
/// derivative equations `S_v(u, 0) = d_start` and `S_v(u, 1) = d_end`.
fn interpolate_with_tangents(
    values: &[Point3],
    knots: &[f64],
    params: &[f64],
    d_start: Vector3,
    d_end: Vector3,
) -> Option<Vec<Point3>> {
    let k = values.len();
    let count = k + 2;
    let degree = 3usize;
    if knots.len() != count + degree + 1 || params.len() != k || k < 2 {
        return None;
    }
    let mut matrix = vec![vec![0.0; count]; count];
    let mut rhs = vec![Vector3::ZERO; count];

    matrix[0][0] = 1.0;
    rhs[0] = Vector3::from(values[0]);

    matrix[1][0] = -1.0;
    matrix[1][1] = 1.0;
    rhs[1] = d_start * (knots[4] / 3.0);

    for i in 1..(k - 1) {
        let span = find_span(knots, degree, count, params[i]);
        let basis = basis_values(knots, degree, span, params[i]);
        matrix[i + 1][span - degree..=span].copy_from_slice(&basis);
        rhs[i + 1] = Vector3::from(values[i]);
    }

    matrix[k][k] = -1.0;
    matrix[k][k + 1] = 1.0;
    rhs[k] = d_end * ((1.0 - knots[k + 1]) / 3.0);

    matrix[k + 1][k + 1] = 1.0;
    rhs[k + 1] = Vector3::from(values[k - 1]);

    solve_linear_points(matrix, rhs)
}

/// The control points of the degree-`degree` spline whose curve passes through `values` at
/// `params`, on `knots`.
///
/// A clamped spline through `n` parameters is `n` linear conditions, so the net is one solve of a
/// square system: Gaussian elimination with partial pivoting, which is what a knot vector this
/// small and this well conditioned needs.
fn interpolate(
    values: &[Point3],
    degree: usize,
    knots: &[f64],
    params: &[f64],
) -> Option<Vec<Point3>> {
    let count = values.len();
    if knots.len() != count + degree + 1 || params.len() != count {
        return None;
    }
    let mut matrix: Vec<Vec<f64>> = Vec::with_capacity(count);
    for parameter in params {
        let span = find_span(knots, degree, count, *parameter);
        let basis = basis_values(knots, degree, span, *parameter);
        let mut row = vec![0.0; count];
        row[span - degree..=span].copy_from_slice(&basis);
        matrix.push(row);
    }
    let rhs: Vec<Vector3> = values.iter().map(|point| Vector3::from(*point)).collect();
    solve_linear_points(matrix, rhs)
}

fn solve_linear_points(mut matrix: Vec<Vec<f64>>, mut rhs: Vec<Vector3>) -> Option<Vec<Point3>> {
    let count = rhs.len();
    if matrix.len() != count || count == 0 {
        return None;
    }
    for column in 0..count {
        let mut pivot = column;
        for row in column + 1..count {
            if matrix[row][column].abs() > matrix[pivot][column].abs() {
                pivot = row;
            }
        }
        if matrix[pivot][column].abs() <= 1e-12 {
            return None;
        }
        matrix.swap(column, pivot);
        rhs.swap(column, pivot);
        let head = matrix[column][column];
        for row in column + 1..count {
            let factor = matrix[row][column] / head;
            if factor == 0.0 {
                continue;
            }
            let (head, tail) = matrix.split_at_mut(row);
            let source = &head[column][column..];
            let target = &mut tail[0][column..];
            for (slot, value) in target.iter_mut().zip(source) {
                *slot -= factor * value;
            }
            rhs[row] = rhs[row] - rhs[column] * factor;
        }
    }
    for column in (0..count).rev() {
        let mut point = rhs[column];
        for at in (column + 1)..count {
            let factor = matrix[column][at];
            if factor != 0.0 {
                point = point - rhs[at] * factor;
            }
        }
        rhs[column] = point * (1.0 / matrix[column][column]);
    }
    Some(
        rhs.into_iter()
            .map(|point| Point3::new(point.x, point.y, point.z))
            .collect(),
    )
}

/// The knot span `k` with `knots[k] <= t < knots[k + 1]`, in `[degree, count - 1]`.
fn find_span(knots: &[f64], degree: usize, count: usize, t: f64) -> usize {
    if t >= knots[count] {
        return count - 1;
    }
    let mut span = degree;
    while span + 1 < count && knots[span + 1] <= t {
        span += 1;
    }
    span
}

/// The `degree + 1` basis functions that are not zero at `t`, in knot order.
fn basis_values(knots: &[f64], degree: usize, span: usize, t: f64) -> Vec<f64> {
    let mut values = vec![0.0; degree + 1];
    let mut left = vec![0.0; degree + 1];
    let mut right = vec![0.0; degree + 1];
    values[0] = 1.0;
    for level in 1..=degree {
        left[level] = t - knots[span + 1 - level];
        right[level] = knots[span + level] - t;
        let mut saved = 0.0;
        for index in 0..level {
            let denominator = right[index + 1] + left[level - index];
            let share = if denominator == 0.0 {
                0.0
            } else {
                values[index] / denominator
            };
            values[index] = saved + right[index + 1] * share;
            saved = left[level - index] * share;
        }
        values[level] = saved;
    }
    values
}

// ---------------------------------------------------------------------------------------------
// The body
// ---------------------------------------------------------------------------------------------

fn empty_body(builder: &mut Builder, tolerance: Tolerance) -> Body {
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
struct Ring {
    columns: Vec<Point3>,
    vertices: Vec<EntityId>,
    edges: Vec<EntityId>,
}

fn add_ring(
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

fn add_edge(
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
    // One shell: the faces bound one solid between them, and a shell each would be a solid each.
    match body.shells.first_mut() {
        Some(shell) => shell.faces.push(face),
        None => body.shells.push(Shell { faces: vec![face] }),
    }
    Ok(())
}

/// A ring's coedges as the loop walks it: each piece, in the way round it is read.
/// A ring's coedges over the pieces `from..to` of the ring's own edges, in the face's own `u`.
///
/// A ring stated for the whole profile is read a window at a time and its edges wrap; a ring stated
/// for one window of the profile starts at zero. The `from` a caller passes is which of those it
/// holds, and the pcurves are numbered from it so a face's parameters start at zero either way.
fn ring_coedges(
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
struct Trim<'a> {
    panel: &'a Panel,
    window: Window,
    /// Where this window starts in the *ring's* own pieces: zero when the ring was stated for the
    /// window, and the window's own start when the ring is the whole profile's.
    ring_from: usize,
    low: &'a Ring,
    high: &'a Ring,
    /// The meridian at the window's first corner, and the one at its last: one edge when the
    /// patch spans the whole profile, because the surface closes there.
    first: EntityId,
    last: EntityId,
    sense: Sense,
}

fn add_wall(builder: &mut Builder, body: &mut Body, trim: Trim) -> Result<(), KernelError> {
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
    add_face(builder, body, panel.surface.clone(), window, sense, coedges)
}

/// The curve along `v` between two rings at one corner of the profile: the patch's own meridian.
fn add_meridian(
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
struct Cap<'a> {
    ring: &'a Ring,
    window: Window,
    /// The rim's own centre, which the disc fans to.
    apex: Point3,
    /// The radial seams at the window's first and last corners, in its own `u`. They are one edge
    /// when the window is the whole profile, because both sides of it are the same line.
    seams: [EntityId; 2],
    /// The side the material is *not* on: away from the solid, which is against the loft's own
    /// advance at the near cap and along it at the far one.
    outward: Vector3,
    /// How the cap walks its rim, which is always against the wall's: each rim edge is then used
    /// once in each sense, and that is the whole edge-use contract for a cap.
    rim: Sense,
}

/// A cap: the rim, and its radial seams read both ways so the disc's loop closes without an edge of
/// its own.
fn add_cap(builder: &mut Builder, body: &mut Body, net: &Net, cap: Cap) -> Result<(), KernelError> {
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

/// Which side of a wall patch the material is on: the profile runs counter-clockwise, so the
/// outward direction at a piece is its tangent turned a quarter turn away from the material.
fn wall_sense(
    surface: &cadio_model::NurbsSurface,
    net: &Net,
    window: Window,
    station: &Station,
    v: f64,
) -> Sense {
    let tangent = net.outgoing(window.from);
    let outward = station.x * tangent.y + station.y * -tangent.x;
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
fn finish(mut body: Body) -> Result<Body, KernelError> {
    crate::pcurve::fill_pcurves(&mut body);
    crate::validate::validate(&body).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(body)
}

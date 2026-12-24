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
//! A wall panel has one loop in its own parameters (docs/adr/0037).
//! Each meridian joins two neighbouring panels. At a periodic seam one
//! edge states both sides of the same panel.
//!
//! * An open spine or loft has a panel boundary at every profile crease.
//!   The planar ends span the whole ring so these edges end at the rim.
//!   A smooth profile keeps its periodic chart, split across matching
//!   rings to share the cap and wall samples.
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
    PCurve, Plane, Point2, Point3, Profile, Segment, Sense, Shell, SolidBoundary, SurfaceDef,
    SurfaceRef, Tolerance, Vector3, Vertex,
};

use crate::capability::Capability;
use crate::error::KernelError;

mod compatible;
mod guides;
mod surface;
mod topology;

use surface::{Panel, annular_cap_surface, cap_surface, panel, panel_with_options, row_centre};
use topology::{
    AnnularCap, Cap, Ring, Trim, add_annular_cap, add_cap, add_edge, add_meridian, add_ring,
    add_wall, add_wall_in_shell, empty_body, finish, ring_coedges, wall_sense,
};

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

/// Options for lofting between sections.
#[derive(Debug, Clone, PartialEq)]
pub struct LoftOptions {
    /// Optional tangent direction at the start section (`v = 0`).
    pub start_tangent: Option<Vector3>,
    /// Optional tangent direction at the end section (`v = 1`).
    pub end_tangent: Option<Vector3>,
    /// Magnitude multiplier `m_0` for `start_tangent`.
    pub start_magnitude: f64,
    /// Magnitude multiplier `m_1` for `end_tangent`.
    pub end_magnitude: f64,
    /// Optional 3D rails that intermediate cross-sections track.
    pub guides: Vec<CurveDef>,
}

impl Default for LoftOptions {
    fn default() -> Self {
        Self {
            start_tangent: None,
            end_tangent: None,
            start_magnitude: 1.0,
            end_magnitude: 1.0,
            guides: Vec::new(),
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
    check_options(options)?;
    if let CurveDef::Line {
        origin,
        direction,
        length,
    } = *spine
        && options.twist_radians == 0.0
        && (options.end_scale - 1.0).abs() <= 1e-12
        && !profile.holes().is_empty()
        && length > tolerance.linear()
        && let Some(dir) = direction.normalized()
    {
        let (u_axis, _) = CurveDef::basis(dir);
        let mid_v = Vector3::from(origin) + dir * (0.5 * length);
        let mid = Point3::new(mid_v.x, mid_v.y, mid_v.z);
        let ext_plane = cadio_model::Plane::new(mid, dir, u_axis);
        return crate::extrude::extrude_on(
            profile,
            ext_plane,
            crate::Limit::offset(0.5 * length),
            crate::Limit::offset(0.5 * length),
            tolerance,
        );
    }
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
    skin_stations(profile, &stations, closed, tolerance)
}

/// Sweep a hollow circular tube (outer radius `outer_radius`, inner bore radius `inner_radius`)
/// along `spine`, carrying both concentric profiles in a rotation-minimizing frame.
///
/// An open spine produces a single watertight manifold genus-1 solid: outward-facing outer wall,
/// inward-facing inner bore wall, and annular end caps at `t = 0` and `t = 1`. A closed spine
/// produces a two-shell hollow ring solid (outer shell + inward-facing inner cavity shell).
pub fn sweep_hollow_tube(
    outer_radius: f64,
    inner_radius: f64,
    spine: &CurveDef,
    options: SweepOptions,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    if !(tolerance.linear().is_finite()
        && tolerance.linear() > 0.0
        && tolerance.angular().is_finite()
        && tolerance.angular() > 0.0)
    {
        return Err(KernelError::Degenerate {
            what: "tolerance must be positive and finite",
        });
    }
    if !outer_radius.is_finite()
        || !inner_radius.is_finite()
        || outer_radius <= 0.0
        || inner_radius <= 0.0
    {
        return Err(KernelError::Degenerate {
            what: "a hollow swept tube needs positive, finite outer and inner radii",
        });
    }
    if inner_radius >= outer_radius {
        return Err(KernelError::Degenerate {
            what: "a hollow swept tube needs an inner radius strictly smaller than its outer radius",
        });
    }
    check_options(options)?;
    if let CurveDef::Line {
        origin,
        direction,
        length,
    } = *spine
        && options.twist_radians == 0.0
        && (options.end_scale - 1.0).abs() <= 1e-12
        && length > tolerance.linear()
        && let Some(dir) = direction.normalized()
    {
        let (u_axis, _) = CurveDef::basis(dir);
        let mid_v = Vector3::from(origin) + dir * (0.5 * length);
        let mid = Point3::new(mid_v.x, mid_v.y, mid_v.z);
        let ext_plane = cadio_model::Plane::new(mid, dir, u_axis);
        let inner_pts = [
            Point2::new(inner_radius, 0.0),
            Point2::new(0.0, -inner_radius),
            Point2::new(-inner_radius, 0.0),
            Point2::new(0.0, inner_radius),
        ];
        let d = inner_radius * std::f64::consts::FRAC_1_SQRT_2;
        let inner_mids = [
            Point2::new(d, -d),
            Point2::new(-d, -d),
            Point2::new(-d, d),
            Point2::new(d, d),
        ];
        let mut hole = Vec::with_capacity(4);
        for i in 0..4 {
            let seg = Segment::arc_through(inner_pts[i], inner_mids[i], inner_pts[(i + 1) % 4])
                .map_err(|e| KernelError::Degenerate { what: e.words() })?;
            hole.push(seg);
        }
        let hollow_profile = Profile::circle(outer_radius).with_holes(vec![hole]);
        return crate::extrude::extrude_on(
            &hollow_profile,
            ext_plane,
            crate::Limit::offset(0.5 * length),
            crate::Limit::offset(0.5 * length),
            tolerance,
        );
    }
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
    let outer_net = profile_net(&Profile::circle(outer_radius))?;
    let inner_net = profile_net(&Profile::circle(inner_radius))?;
    let outer_rows: Vec<Vec<Point3>> = stations
        .iter()
        .map(|station| ring(&outer_net, station))
        .collect();
    let inner_rows: Vec<Vec<Point3>> = stations
        .iter()
        .map(|station| ring(&inner_net, station))
        .collect();
    let mut builder = Builder::new();
    let mut body = empty_body(&mut builder, tolerance);
    if closed {
        closed_wall_in_shell(
            &mut builder,
            &mut body,
            0,
            &outer_net,
            &stations,
            &outer_rows,
            false,
        )?;
        closed_wall_in_shell(
            &mut builder,
            &mut body,
            1,
            &inner_net,
            &stations,
            &inner_rows,
            true,
        )?;
        let owner = builder.id();
        body.shells[0].boundary = Some(SolidBoundary::Outer(owner));
        body.shells[1].boundary = Some(SolidBoundary::Void(owner));
    } else {
        open_hollow_wall(
            &mut builder,
            &mut body,
            &outer_net,
            &inner_net,
            &stations,
            &outer_rows,
            &inner_rows,
        )?;
    }
    finish(body)
}

/// Return the radius if `profile` is a single closed circular loop centred at the profile origin
/// (e.g. from `Profile::circle` or an origin-centred 4-arc circular outline), otherwise `None`.
///
/// Non-origin-centred circular profiles return `None` because `sweep_hollow_tube` sweeps
/// concentric circles centred on the spine curve; discarding a nonzero offset would silently shift
/// the outer wall.
pub fn circular_profile_radius(profile: &Profile) -> Option<f64> {
    if !profile.holes().is_empty() {
        return None;
    }
    let segments = profile.segments();
    if segments.is_empty() {
        return None;
    }
    let mut found: Option<(Point2, f64)> = None;
    let mut total_sweep = 0.0;
    for segment in segments {
        let Segment::Arc { centre, radius, .. } = *segment else {
            return None;
        };
        if !radius.is_finite() || radius <= 0.0 {
            return None;
        }
        match found {
            Some((c0, r0)) => {
                if (centre.x - c0.x).hypot(centre.y - c0.y) > r0 * 1e-6
                    || (radius - r0).abs() > r0 * 1e-6
                {
                    return None;
                }
            }
            None => found = Some((centre, radius)),
        }
        total_sweep += segment.sweep().abs();
    }
    if (total_sweep - TAU).abs() > 1e-5 {
        return None;
    }
    let (centre, radius) = found?;
    if centre.x.hypot(centre.y) > radius * 1e-6 {
        return None;
    }
    Some(radius)
}

fn flip_sense(sense: Sense) -> Sense {
    match sense {
        Sense::Forward => Sense::Reversed,
        Sense::Reversed => Sense::Forward,
    }
}

/// Build an open hollow tube: outer swept skin + reversed inner bore skin + annular end caps.
fn open_hollow_wall(
    builder: &mut Builder,
    body: &mut Body,
    outer_net: &Net,
    inner_net: &Net,
    stations: &[Station],
    outer_rows: &[Vec<Point3>],
    inner_rows: &[Vec<Point3>],
) -> Result<(), KernelError> {
    let last = outer_rows.len() - 1;
    let half = outer_net.pieces / 2;
    let windows = [
        Window { from: 0, to: half },
        Window {
            from: half,
            to: outer_net.pieces,
        },
    ];
    let whole = Window {
        from: 0,
        to: outer_net.pieces,
    };
    let outer_low = add_ring(builder, body, outer_net, &outer_rows[0], whole)?;
    let outer_high = add_ring(builder, body, outer_net, &outer_rows[last], whole)?;
    let inner_low = add_ring(builder, body, inner_net, &inner_rows[0], whole)?;
    let inner_high = add_ring(builder, body, inner_net, &inner_rows[last], whole)?;

    let outer_weights: Vec<&[f64]> = outer_rows
        .iter()
        .map(|_| outer_net.weights.as_slice())
        .collect();
    let inner_weights: Vec<&[f64]> = inner_rows
        .iter()
        .map(|_| inner_net.weights.as_slice())
        .collect();
    let options = LoftOptions::default();
    let middle = outer_rows.len() / 2;

    // Outer wall panels (outward-facing).
    let outer_panels: Vec<Panel> = windows
        .iter()
        .map(|window| panel_with_options(outer_rows, &outer_weights, *window, &options))
        .collect::<Result<_, KernelError>>()?;
    let mut outer_meridians = Vec::with_capacity(windows.len());
    for (window, panel) in windows.iter().zip(&outer_panels) {
        let corner = window.from;
        outer_meridians.push(add_meridian(
            builder,
            body,
            panel,
            0,
            [outer_low.vertices[corner], outer_high.vertices[corner]],
        )?);
    }
    for (index, window) in windows.iter().enumerate() {
        let panel = &outer_panels[index];
        add_wall_in_shell(
            builder,
            body,
            0,
            Trim {
                panel,
                window: *window,
                ring_from: window.from,
                low: &outer_low,
                high: &outer_high,
                first: outer_meridians[index],
                last: outer_meridians[(index + 1) % windows.len()],
                sense: wall_sense(
                    &panel.surface,
                    &outer_rows[middle],
                    *window,
                    &stations[middle],
                    panel.params[middle],
                ),
            },
            false,
        )?;
    }

    // Inner bore wall panels (inward-facing, reversed loop so end caps connect cleanly).
    let inner_panels: Vec<Panel> = windows
        .iter()
        .map(|window| panel_with_options(inner_rows, &inner_weights, *window, &options))
        .collect::<Result<_, KernelError>>()?;
    let mut inner_meridians = Vec::with_capacity(windows.len());
    for (window, panel) in windows.iter().zip(&inner_panels) {
        let corner = window.from;
        inner_meridians.push(add_meridian(
            builder,
            body,
            panel,
            0,
            [inner_low.vertices[corner], inner_high.vertices[corner]],
        )?);
    }
    for (index, window) in windows.iter().enumerate() {
        let panel = &inner_panels[index];
        let outward = wall_sense(
            &panel.surface,
            &inner_rows[middle],
            *window,
            &stations[middle],
            panel.params[middle],
        );
        add_wall_in_shell(
            builder,
            body,
            0,
            Trim {
                panel,
                window: *window,
                ring_from: window.from,
                low: &inner_low,
                high: &inner_high,
                first: inner_meridians[index],
                last: inner_meridians[(index + 1) % windows.len()],
                sense: flip_sense(outward),
            },
            true,
        )?;
    }

    // Annular end caps at t=0 and t=1.
    let advance = |from: Point3, to: Point3| -> Result<Vector3, KernelError> {
        (Vector3::from(to) - Vector3::from(from))
            .normalized()
            .ok_or(KernelError::Degenerate {
                what: "two stations stand in one place, so the sweep has no side to cap",
            })
    };
    for (outer_ring, inner_ring, from, to, outer_rim, way) in [
        (
            &outer_low,
            &inner_low,
            0usize,
            1usize,
            Sense::Reversed,
            -1.0,
        ),
        (
            &outer_high,
            &inner_high,
            last - 1,
            last,
            Sense::Forward,
            1.0,
        ),
    ] {
        let outward = advance(stations[from].centre, stations[to].centre)? * way;
        let seams: Vec<_> = windows
            .iter()
            .map(|window| {
                let corner = window.from;
                add_edge(
                    builder,
                    body,
                    CurveDef::line(
                        outer_ring.columns[2 * corner],
                        inner_ring.columns[2 * corner],
                    ),
                    [outer_ring.vertices[corner], inner_ring.vertices[corner]],
                )
            })
            .collect();
        for (index, window) in windows.iter().enumerate() {
            add_annular_cap(
                builder,
                body,
                outer_net,
                AnnularCap {
                    outer: outer_ring,
                    inner: inner_ring,
                    window: *window,
                    seams: [seams[index], seams[(index + 1) % windows.len()]],
                    outward,
                    outer_rim,
                },
            )?;
        }
    }
    Ok(())
}

/// Loft through `sections`, in the order they are given.
///
/// Two sections are joined by a ruled patch; three or more are interpolated in `v` with a cubic
/// through interior knots, so the wall is smooth across the sections instead of creased at them.
/// Sections may have different profiles: their quadratic nets are subdivided to a common piece
/// count and their seams are aligned before the wall carries them.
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
    compatible::harmonize_nets(&mut nets, sections)?;
    let section_stations = section_stations(sections, tolerance)?;
    let (stations, rows, row_weights) = if options.guides.is_empty() {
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
        let row_weights: Vec<Vec<f64>> = nets.iter().map(|net| net.weights.clone()).collect();
        (section_stations, rows, row_weights)
    } else {
        let guided = guides::guided_rows(
            sections,
            &nets,
            &section_stations,
            &options.guides,
            tolerance,
        )?;
        (guided.stations, guided.rows, guided.weights)
    };
    let weight_refs: Vec<&[f64]> = row_weights.iter().map(Vec::as_slice).collect();
    let mut builder = Builder::new();
    let mut body = empty_body(&mut builder, tolerance);
    open_wall(
        &mut builder,
        &mut body,
        &nets,
        &stations,
        &rows,
        &weight_refs,
        &options,
    )?;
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
        let weight_refs: Vec<&[f64]> = rows.iter().map(|_| net.weights.as_slice()).collect();
        let options = LoftOptions::default();
        open_wall(
            &mut builder,
            &mut body,
            std::slice::from_ref(&net),
            stations,
            &rows,
            &weight_refs,
            &options,
        )?;
    }
    finish(body)
}

// ---------------------------------------------------------------------------------------------
// The two walls
// ---------------------------------------------------------------------------------------------

/// Cap the open spine and join the profile panels at their shared meridians.
fn open_wall(
    builder: &mut Builder,
    body: &mut Body,
    nets: &[Net],
    stations: &[Station],
    rows: &[Vec<Point3>],
    row_weights: &[&[f64]],
    options: &LoftOptions,
) -> Result<(), KernelError> {
    let first_net = &nets[0];
    let last_net = &nets[nets.len() - 1];
    let last = rows.len() - 1;
    // A normal jump is an edge. A single patch fitted through a crease
    // would smooth it away when the wall is offset.
    let mut windows = Vec::new();
    let mut from = 0;
    for to in 1..first_net.pieces {
        let i = 2 * to;
        if rows.iter().any(|row| {
            let (a, b) = (row[i] - row[i - 1], row[i + 1] - row[i]);
            let ang = body.tolerance.angular();
            a.dot(b) <= 0. || a.cross(b).length() > ang * a.length() * b.length()
        }) {
            windows.push(Window { from, to });
            from = to;
        }
    }
    let creased = !windows.is_empty();
    if !creased && same_shape(&rows[0], &rows[last]) {
        from = first_net.pieces / 2;
        windows.push(Window { from: 0, to: from });
    }
    windows.push(Window {
        from,
        to: first_net.pieces,
    });
    // One ring of topology per end, stated for the whole profile and read a window at a time: the
    // panels either side of a cut then share that cut's corners, which is what lets one meridian
    // and one radial seam be stated once and read from both.
    let whole = Window {
        from: 0,
        to: first_net.pieces,
    };
    let low = add_ring(builder, body, first_net, &rows[0], whole)?;
    let high = add_ring(builder, body, last_net, &rows[last], whole)?;
    let middle = rows.len() / 2;
    let panels: Vec<Panel> = windows
        .iter()
        .map(|window| panel_with_options(rows, row_weights, *window, options))
        .collect::<Result<_, KernelError>>()?;
    // One meridian per corner the panels are cut at, stated once and read from both sides: two
    // panels either side of a cut then use one edge, once in each sense.
    let mut meridians = Vec::with_capacity(windows.len());
    for (window, panel) in windows.iter().zip(&panels) {
        let corner = window.from;
        meridians.push(add_meridian(
            builder,
            body,
            panel,
            0,
            [low.vertices[corner], high.vertices[corner]],
        )?);
    }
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
                first: meridians[index],
                last: meridians[(index + 1) % windows.len()],
                sense: wall_sense(
                    &panel.surface,
                    &rows[middle],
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
    for (ring, net, from, to, rim, way) in [
        (&low, first_net, 0usize, 1usize, Sense::Reversed, -1.0),
        (&high, last_net, last - 1, last, Sense::Forward, 1.0),
    ] {
        let outward = advance(stations[from].centre, stations[to].centre)? * way;
        // A crease stops at its ring. Extending it to the centre would split
        // one planar end into artificial sectors and create false blend stops.
        if creased {
            let index = if rim == Sense::Forward { last } else { 0 };
            let normal = stations[index].normal();
            let reference = SurfaceRef(body.surfaces.len());
            body.surfaces
                .push(SurfaceDef::plane(stations[index].centre, normal));
            let coedges = ring_coedges(ring, 0, first_net.pieces, rim, 0.)
                .into_iter()
                .map(|(edge, sense, _)| Coedge {
                    edge,
                    sense,
                    pcurve: None,
                })
                .collect();
            body.shells[0].faces.push(Face {
                id: builder.id(),
                surface: reference,
                sense: if normal.dot(outward) < 0. {
                    Sense::Reversed
                } else {
                    Sense::Forward
                },
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges,
                }],
                domain: None,
                tolerance: body.tolerance,
            });
            continue;
        }
        let apex_at = row_centre(&ring.columns);
        let apex = add_vertex(builder, body, apex_at);
        // One radial seam per corner the panels are cut at: the caps either side of a cut meet along
        // it, so each is stated once and read from both sides.
        let seams: Vec<_> = windows
            .iter()
            .map(|window| {
                let corner = window.from;
                add_edge(
                    builder,
                    body,
                    CurveDef::line(ring.columns[2 * corner], apex_at),
                    [ring.vertices[corner], apex],
                )
            })
            .collect();
        for (index, window) in windows.iter().enumerate() {
            add_cap(
                builder,
                body,
                net,
                Cap {
                    ring,
                    window: *window,
                    apex: apex_at,
                    seams: [seams[index], seams[(index + 1) % windows.len()]],
                    outward,
                    rim,
                },
            )?;
        }
    }
    Ok(())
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
    closed_wall_in_shell(builder, body, 0, net, stations, rows, false)
}

fn closed_wall_in_shell(
    builder: &mut Builder,
    body: &mut Body,
    shell_index: usize,
    net: &Net,
    stations: &[Station],
    rows: &[Vec<Point3>],
    invert_sense: bool,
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
    let weight_refs: Vec<&[f64]> = rows.iter().map(|_| net.weights.as_slice()).collect();
    for (index, (from, to)) in runs.iter().enumerate() {
        let run_rows = &rows[*from..=*to];
        let run_weights = &weight_refs[*from..=*to];
        let panels = [
            panel(run_rows, run_weights, windows[0])?,
            panel(run_rows, run_weights, windows[1])?,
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
            let mut sense = wall_sense(
                &panel.surface,
                &rows[*from + middle],
                *window,
                seam_station,
                panel.params[middle],
            );
            if invert_sense {
                sense = flip_sense(sense);
            }
            let (first, last) = if half == 0 {
                (at_corner, at_middle)
            } else {
                (at_middle, at_corner)
            };
            add_wall_in_shell(
                builder,
                body,
                shell_index,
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
                false,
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
        if !length.is_finite() || length <= tolerance.linear().max(f64::MIN_POSITIVE) {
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

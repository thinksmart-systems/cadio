//! Scale-invariant surface–surface intersection.
//!
//! One entry point answers what two bounded patches are to each other, and every answer carries
//! its own measure of trust:
//!
//! * [`overlap::classify_surfaces`](crate::overlap::classify_surfaces) decides the relation first.
//!   A miss, a coincidence and a tangency are *stated*, not searched for, so a tangency never
//!   becomes a sliver of intersection curve and a miss never becomes a numeric accident.
//! * Transverse planes are clipped in both charts. Other transverse pairs are marched. Both
//!   surfaces are traversed by their own parameters, so the step length comes from the model's
//!   scale and the local curvature rather than from any absolute length: the same pair scaled by a
//!   thousand traces the same branch in the same number of steps.
//! * Each branch is fitted once, in 3D and in both parameter planes, on one shared normalized
//!   chord-length parameter, so `curve_3d(t)`, `pcurve_a(t)` and `pcurve_b(t)` name the same point
//!   of the branch. [`SsiBranch::max_error`] states how closely they agree, measured densely
//!   rather than asserted.
//!
//! Everything here is ordered by value, never by hash: branches sort by their start point, seeds
//! sort by their parameters and de-duplicate in that order, and a patch pair is visited in the
//! order the spatial index reports it.

use cadio_model::{
    CurveDef, Domain, NurbsCurve, NurbsCurve2, PCurve, Point2, Point3, SurfaceDef, Tolerance,
    Vector3,
};

mod circle;
mod fit;
mod line;
pub(crate) use line::line_interval;
mod march;
mod nurbs_pair;
mod tangency;
#[cfg(test)]
mod tests;

use fit::{branch_error, fit_branch, on_patch};
use march::{intersection_tangent, trace_branch};
use tangency::{
    TangencyKind, classify_tangent_point, disambiguate_crossing_tangent, parabolic_line_trace,
    tangent_loop_center,
};

use crate::overlap::{SurfaceRelation, classify_surfaces};
use crate::spatial::{Aabb3, Bvh};
use crate::surface_eval::{SurfaceEval, SurfaceSample, angular_periods};

/// Why an intersection could not be stated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SsiError {
    /// The tolerance is not a positive finite distance in its linear or angular part.
    InvalidTolerance,
    /// A parameter domain is not a positive finite rectangle.
    InvalidDomain,
    /// A surface does not describe one: a zero radius, axis, slope or normal, or a degenerate patch.
    DegenerateSurface(&'static str),
    /// An incomplete trail cannot serve as a trim.
    TraceLimit,
    /// A branch was traced, but no cubic could represent it within the fitting budget.
    Fitting(&'static str),
}

impl std::fmt::Display for SsiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SsiError::InvalidTolerance => {
                write!(f, "the tolerance is not a positive finite distance")
            }
            SsiError::InvalidDomain => {
                write!(f, "the parameter domain is not a positive finite rectangle")
            }
            SsiError::DegenerateSurface(what) => write!(f, "degenerate surface: {what}"),
            SsiError::TraceLimit => write!(f, "surface intersection exceeded the tracing budget"),
            SsiError::Fitting(what) => write!(f, "fitting failed: {what}"),
        }
    }
}

impl std::error::Error for SsiError {}

/// One connected intersection curve, as a curve in space and as the same curve in each surface's
/// own parameter plane.
///
/// The three curves share the parameter `t in [0, 1]` by normalized chord length, so a point of the
/// branch is `curve_3d.point_at(t)`, `pcurve_a.point_at(t)` and `pcurve_b.point_at(t)` at once. A
/// closed branch has no repeated end point: `point_at(1)` joins `point_at(0)`, which is what
/// [`closed`](Self::closed) means.
#[derive(Debug, Clone, PartialEq)]
pub struct SsiBranch {
    pub curve_3d: NurbsCurve,
    pub pcurve_a: PCurve,
    pub pcurve_b: PCurve,
    pub closed: bool,
    /// The worst distance, over a dense sample of `t`, between the branch and either surface's
    /// point at the same `t`. It reports agreement; it is not a budget the code rounded down.
    pub max_error: f64,
}

/// What two bounded patches are to each other.
#[derive(Debug, Clone, PartialEq)]
pub enum SsiOutcome {
    /// They share no point.
    Disjoint,
    /// They are the same surface where the two patches meet, with the same or opposed normals.
    Coincident { same_sense: bool },
    /// They touch at one point of both patches, sharing a normal there.
    TangentPoint { point: Point3, normal: Vector3 },
    /// They touch along one straight line that both patches carry.
    TangentLine { origin: Point3, direction: Vector3 },
    /// The arcs where both patches carry a circular tangency.
    TangentCircle { arcs: Vec<CurveDef> },
    /// They cross: one branch per connected curve, sorted by start point.
    Transverse { branches: Vec<SsiBranch> },
}

/// The intersection of two bounded patches, or the relation that says there is no curve to walk.
pub fn intersect_surfaces(
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
    tolerance: Tolerance,
) -> Result<SsiOutcome, SsiError> {
    if !tolerance.linear().is_finite()
        || tolerance.linear() <= 0.0
        || !tolerance.angular().is_finite()
        || tolerance.angular() <= 0.0
    {
        return Err(SsiError::InvalidTolerance);
    }
    checked_surface(a)?;
    checked_surface(b)?;
    checked_domain(domain_a)?;
    checked_domain(domain_b)?;

    if let (SurfaceDef::Nurbs(patch_a), SurfaceDef::Nurbs(patch_b)) = (a, b) {
        return nurbs_pair::intersect_nurbs_pair(
            a, patch_a, domain_a, b, patch_b, domain_b, tolerance,
        );
    }

    match classify_surfaces(a, b, tolerance) {
        Some(SurfaceRelation::Disjoint) => Ok(SsiOutcome::Disjoint),
        Some(SurfaceRelation::Coincident { same_sense }) => {
            // Two faces of one surface only share the piece both of them carry: coplanar faces that
            // sit side by side state the same surface and share nothing.
            if patches_overlap(a, domain_a, b, domain_b, tolerance) {
                Ok(SsiOutcome::Coincident { same_sense })
            } else {
                Ok(SsiOutcome::Disjoint)
            }
        }
        Some(SurfaceRelation::TangentPoint { point, normal }) => {
            // A tangency of the unbounded surfaces is an intersection only where both patches
            // carry the touching point.
            if on_patch(a, domain_a, point, tolerance.linear())
                && on_patch(b, domain_b, point, tolerance.linear())
            {
                Ok(SsiOutcome::TangentPoint { point, normal })
            } else {
                Ok(SsiOutcome::Disjoint)
            }
        }
        Some(SurfaceRelation::TangentCircle {
            centre,
            axis,
            radius,
        }) => Ok(circle::contact(
            [(a, domain_a), (b, domain_b)],
            centre,
            axis,
            radius,
            tolerance,
        )),
        Some(SurfaceRelation::TangentLine { origin, direction }) => {
            if line::line_reaches_both(a, domain_a, b, domain_b, origin, direction, tolerance) {
                Ok(SsiOutcome::TangentLine { origin, direction })
            } else {
                Ok(SsiOutcome::Disjoint)
            }
        }
        Some(SurfaceRelation::Transverse)
            if matches!(a, SurfaceDef::Plane { .. }) && matches!(b, SurfaceDef::Plane { .. }) =>
        {
            line::plane_section(a, domain_a, b, domain_b, tolerance)
        }
        Some(SurfaceRelation::Transverse) | None => {
            let (branches, fallback_tangency) =
                transverse_or_tangent(a, domain_a, b, domain_b, tolerance)?;
            if branches.is_empty() {
                if let Some(outcome) = fallback_tangency {
                    return Ok(outcome);
                }
                // Two surfaces that cross somewhere can still miss on both faces: a crossing whose
                // curves fall outside the trims is a miss, and an empty list of branches would claim
                // a crossing with no curve.
                return Ok(SsiOutcome::Disjoint);
            }
            Ok(SsiOutcome::Transverse { branches })
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Input checks
// ---------------------------------------------------------------------------------------------

fn refused(what: &'static str) -> SsiError {
    SsiError::DegenerateSurface(what)
}

/// The distance the march itself solves to: two orders below the stated tolerance, so the samples
/// a fit interpolates are far more accurate than the agreement the caller asked for.
fn precision(tolerance: Tolerance) -> f64 {
    tolerance.linear() * 0.01
}

fn checked_surface(surface: &SurfaceDef) -> Result<(), SsiError> {
    match surface {
        SurfaceDef::Plane { normal, origin } => {
            if normal.normalized().is_none() || !finite_point(*origin) {
                return Err(refused("a plane with no normal at a finite origin"));
            }
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            if axis.normalized().is_none()
                || !radius.is_finite()
                || *radius <= 0.0
                || !finite_point(*origin)
            {
                return Err(refused("a cylinder without a positive radius and an axis"));
            }
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            if axis.normalized().is_none()
                || !slope.is_finite()
                || *slope == 0.0
                || !finite_point(*apex)
            {
                return Err(refused("a cone without a slope and an axis"));
            }
        }
        SurfaceDef::Sphere { centre, radius } => {
            if !radius.is_finite() || *radius <= 0.0 || !finite_point(*centre) {
                return Err(refused("a sphere without a positive radius"));
            }
        }
        SurfaceDef::Extrusion {
            generator,
            direction,
        } => {
            if direction.normalized().is_none() || !finite_point(generator.point_at(0.0)) {
                return Err(refused(
                    "a swept surface without a direction and a finite generator",
                ));
            }
        }
        SurfaceDef::Nurbs(surface) => {
            if surface.validate().is_err() {
                return Err(refused(
                    "a patch that is not a well-formed rational B-spline",
                ));
            }
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            if axis.normalized().is_none()
                || !major_radius.is_finite()
                || *major_radius <= 0.0
                || !minor_radius.is_finite()
                || *minor_radius <= 0.0
                || !finite_point(*centre)
            {
                return Err(refused("a torus without two positive radii and an axis"));
            }
        }
        SurfaceDef::Revolution {
            axis_origin,
            axis_dir,
            generator,
        } => {
            if axis_dir.normalized().is_none()
                || !finite_point(*axis_origin)
                || !finite_point(generator.point_at(0.0))
            {
                return Err(refused(
                    "a surface of revolution without an axis and a finite generator",
                ));
            }
        }
        SurfaceDef::Offset { base, distance } => {
            if !distance.is_finite() {
                return Err(refused("an offset surface with a non-finite distance"));
            }
            checked_surface(base)?;
        }
    }
    Ok(())
}

fn checked_domain(domain: Domain) -> Result<(), SsiError> {
    let finite = [domain.u0, domain.u1, domain.v0, domain.v1];
    if !finite.iter().all(|value| value.is_finite()) {
        return Err(SsiError::InvalidDomain);
    }
    if domain.u1 <= domain.u0 || domain.v1 <= domain.v0 {
        return Err(SsiError::InvalidDomain);
    }
    Ok(())
}

fn finite_point(point: Point3) -> bool {
    point.x.is_finite() && point.y.is_finite() && point.z.is_finite()
}

// ---------------------------------------------------------------------------------------------
// Marched branches
// ---------------------------------------------------------------------------------------------

/// The scale the step length is measured against: the diagonal of the box holding both patches.
fn model_scale(
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
) -> Result<f64, SsiError> {
    let mut union: Option<Aabb3> = None;
    for (surface, domain) in [(a, domain_a), (b, domain_b)] {
        let Some(bounds) = patch_bounds(surface, domain) else {
            return Err(refused("a patch with no finite bounds"));
        };
        union = Some(match union {
            Some(box_) => box_.union(bounds),
            None => bounds,
        });
    }
    let scale = union.map_or(0.0, |box_| box_.diagonal());
    if !scale.is_finite() || scale <= 0.0 {
        return Err(refused("a patch with no extent"));
    }
    Ok(scale)
}

fn transverse_or_tangent(
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
    tolerance: Tolerance,
) -> Result<(Vec<SsiBranch>, Option<SsiOutcome>), SsiError> {
    let scale = model_scale(a, domain_a, b, domain_b)?;
    let spans = chart_spans(domain_a, domain_b);
    let seeds = find_seeds(a, domain_a, b, domain_b, tolerance);
    let mut used = vec![false; seeds.len()];
    let mut branches = Vec::new();
    let mut tangent_outcome: Option<SsiOutcome> = None;
    for (index, seed) in seeds.iter().enumerate() {
        if used[index] {
            continue;
        }
        used[index] = true;
        let initial_directions: Vec<Option<Vector3>> =
            if intersection_tangent(a, b, *seed, tolerance).is_some() {
                vec![None]
            } else {
                match classify_tangent_point(a, b, *seed, tolerance) {
                    Some(TangencyKind::Hyperbolic {
                        directions: [v_plus, v_minus],
                    }) => {
                        vec![Some(v_plus), Some(v_minus)]
                    }
                    Some(TangencyKind::Elliptic { point, normal }) => {
                        if tangent_outcome.is_none()
                            && on_patch(a, domain_a, point, tolerance.linear())
                            && on_patch(b, domain_b, point, tolerance.linear())
                        {
                            tangent_outcome = Some(SsiOutcome::TangentPoint { point, normal });
                        }
                        Vec::new()
                    }
                    Some(TangencyKind::Parabolic { point, direction }) => {
                        if tangent_outcome.is_none()
                            && on_patch(a, domain_a, point, tolerance.linear())
                            && on_patch(b, domain_b, point, tolerance.linear())
                        {
                            tangent_outcome = Some(SsiOutcome::TangentLine {
                                origin: point,
                                direction,
                            });
                        }
                        vec![Some(direction)]
                    }
                    None => vec![None],
                }
            };
        for initial in initial_directions {
            let trace = trace_branch(a, domain_a, b, domain_b, *seed, initial, tolerance, scale)?;
            if trace.samples.len() < 2
                || (trace.samples.len() == 2
                    && (trace.closed
                        || trace.samples[0].point.distance(trace.samples[1].point)
                            <= tolerance.linear()))
            {
                continue;
            }
            if trace.closed
                && let Some(kind) = tangent_loop_center(a, b, &trace, tolerance)
            {
                if tangent_outcome.is_none() {
                    match kind {
                        TangencyKind::Elliptic { point, normal } => {
                            if on_patch(a, domain_a, point, tolerance.linear())
                                && on_patch(b, domain_b, point, tolerance.linear())
                            {
                                tangent_outcome = Some(SsiOutcome::TangentPoint { point, normal });
                            }
                        }
                        TangencyKind::Parabolic { point, direction } => {
                            if on_patch(a, domain_a, point, tolerance.linear())
                                && on_patch(b, domain_b, point, tolerance.linear())
                            {
                                tangent_outcome = Some(SsiOutcome::TangentLine {
                                    origin: point,
                                    direction,
                                });
                            }
                        }
                        TangencyKind::Hyperbolic { .. } => {}
                    }
                }
                for (other, candidate) in seeds.iter().enumerate() {
                    if !used[other] && on_trail(&trace, *candidate, a, b, spans, tolerance, scale) {
                        used[other] = true;
                    }
                }
                continue;
            }
            if !trace.closed
                && let Some(TangencyKind::Parabolic { point, direction }) =
                    parabolic_line_trace(a, b, &trace, tolerance)
            {
                if tangent_outcome.is_none()
                    && on_patch(a, domain_a, point, tolerance.linear())
                    && on_patch(b, domain_b, point, tolerance.linear())
                {
                    tangent_outcome = Some(SsiOutcome::TangentLine {
                        origin: point,
                        direction,
                    });
                }
                for (other, candidate) in seeds.iter().enumerate() {
                    if !used[other] && on_trail(&trace, *candidate, a, b, spans, tolerance, scale) {
                        used[other] = true;
                    }
                }
                continue;
            }
            // Any other seed that this trail already walks would walk the same branch again. A seed
            // near the trail but heading another way belongs to a branch that only crosses this one.
            for (other, candidate) in seeds.iter().enumerate() {
                if used[other] {
                    continue;
                }
                if on_trail(&trace, *candidate, a, b, spans, tolerance, scale) {
                    used[other] = true;
                }
            }
            branches.push(fit_branch(&trace, a, domain_a, b, domain_b, tolerance)?);
        }
    }
    branches.sort_by(|left, right| {
        compare_points(left.curve_3d.point_at(0.0), right.curve_3d.point_at(0.0))
    });
    Ok((branches, tangent_outcome))
}

fn compare_points(left: Point3, right: Point3) -> std::cmp::Ordering {
    left.x
        .total_cmp(&right.x)
        .then(left.y.total_cmp(&right.y))
        .then(left.z.total_cmp(&right.z))
}

/// How far a point stands from the trail's own chords, and which way the closest one runs.
///
/// The distance is to the chord rather than to the nearest station: the stations of a fast branch
/// are a whole sampling step apart, and a ball around one of them would cover the gap between two
/// branches of a crossing — a plane along a tube's generator cuts two lines a chord apart.
fn trail_distance(trace: &Trace, point: Point3) -> (f64, Option<Vector3>) {
    let count = trace.samples.len();
    let mut best = (f64::INFINITY, None);
    for index in 0..count {
        let next = if index + 1 < count {
            index + 1
        } else if trace.closed && count > 1 {
            // A closed trail's last chord runs back into its first station.
            0
        } else {
            continue;
        };
        let from = trace.samples[index].point;
        let along = trace.samples[next].point - from;
        let squared = along.dot(along);
        let offset = point - from;
        let at = if squared > 0.0 {
            (offset.dot(along) / squared).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let distance = (from + along * at).distance(point);
        if distance < best.0 {
            best = (distance, along.normalized());
        }
    }
    best
}

/// Whether a seed already lies on the trail, heading the way the trail heads there.
///
/// Both halves matter. The distance alone would suppress a branch whose seed merely stands near
/// another one — the two lines a plane cuts from a tube are a chord apart, and the two ellipses of
/// two equal tubes meet at their crossings — and the direction alone would suppress a seed on a
/// branch that runs alongside. A seed is suppressed only when the trail already walks its branch.
fn on_trail(
    trace: &Trace,
    seed: Params,
    a: &SurfaceDef,
    b: &SurfaceDef,
    spans: [f64; 4],
    tolerance: Tolerance,
    scale: f64,
) -> bool {
    let reach = (tolerance.linear() * 16.0).max(scale * 1e-5);
    let point = a.eval(seed.get(U_A), seed.get(V_A)).point;
    let (distance, along_trail) = trail_distance(trace, point);
    if distance > reach {
        return false;
    }
    // At a collapsed boundary several chart coordinates denote the same
    // endpoint. Normalizing a vanishing partial gives an arbitrary heading
    // and can send the march back over a completed arc.
    let limit = precision(tolerance);
    if distance <= limit && !trace.closed {
        let (_, axes, _, _) = agreement(a, b, seed);
        if axes
            .iter()
            .zip(spans)
            .any(|(axis, span)| axis.length() * span <= limit)
        {
            for end in [trace.samples.first(), trace.samples.last()]
                .into_iter()
                .flatten()
            {
                if end.point.distance(point) <= limit
                    && axes.iter().enumerate().all(|(i, axis)| {
                        axis.length() * (seed.get(i) - end.params().get(i)).abs() <= limit
                    })
                {
                    return true;
                }
            }
        }
    }
    match (along_trail, intersection_tangent(a, b, seed, tolerance)) {
        (Some(along), Some(here)) => along.dot(here).abs() >= 0.7,
        _ => true,
    }
}

/// One point of a branch, with the parameters it sits at on each surface.
#[derive(Clone, Copy, Debug)]
struct Sample {
    point: Point3,
    ua: f64,
    va: f64,
    ub: f64,
    vb: f64,
}

impl Sample {
    fn new(point: Point3, params: Params) -> Self {
        let [ua, va, ub, vb] = params.0;
        Self {
            point,
            ua,
            va,
            ub,
            vb,
        }
    }

    fn params(&self) -> Params {
        Params([self.ua, self.va, self.ub, self.vb])
    }
}

struct Trace {
    samples: Vec<Sample>,
    closed: bool,
}

// ---------------------------------------------------------------------------------------------
// Broad phase and seeds
// ---------------------------------------------------------------------------------------------

/// How many patches each domain is cut into, per direction.
const PATCH_GRID: usize = 8;
/// How many samples across a patch its own box is taken from, per direction.
const PATCH_SAMPLES: usize = 5;

struct Patch {
    domain: Domain,
    bounds: Aabb3,
}

fn lerp(low: f64, high: f64, step: usize, count: usize) -> f64 {
    low + (high - low) * (step as f64 / count as f64)
}

/// A patch's box, from its own samples: a curve through a patch is inside the box its sample grid
/// spans, grown by a margin the caller adds.
fn patch_bounds(surface: &SurfaceDef, domain: Domain) -> Option<Aabb3> {
    let mut points = Vec::with_capacity((PATCH_SAMPLES + 1) * (PATCH_SAMPLES + 1));
    for row in 0..=PATCH_SAMPLES {
        let u = lerp(domain.u0, domain.u1, row, PATCH_SAMPLES);
        for column in 0..=PATCH_SAMPLES {
            let v = lerp(domain.v0, domain.v1, column, PATCH_SAMPLES);
            let point = surface.eval(u, v).point;
            if !finite_point(point) {
                return None;
            }
            points.push(point);
        }
    }
    Aabb3::from_points(points)
}

/// Whether two bounded patches carry any point in common, patch pair by patch pair.
///
/// The broad phase's own boxes say which pairs could meet, and a sample of the first patch then says
/// whether one does: boxes of two coplanar faces arranged in an L overlap where the faces do not, so
/// the answer is not a box test alone.
fn patches_overlap(
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
    tolerance: Tolerance,
) -> bool {
    let patches_a = patches(a, domain_a, tolerance);
    let patches_b = patches(b, domain_b, tolerance);
    if patches_a.is_empty() || patches_b.is_empty() {
        return false;
    }
    let items_b: Vec<(usize, Aabb3)> = patches_b
        .iter()
        .enumerate()
        .map(|(index, patch)| (index, patch.bounds))
        .collect();
    let tree_b = Bvh::build(&items_b);
    for patch_a in &patches_a {
        for index_b in tree_b.query_aabb(patch_a.bounds) {
            let patch_b = &patches_b[index_b];
            if !patch_a.bounds.intersects(&patch_b.bounds) {
                continue;
            }
            for row in 0..=PATCH_SAMPLES {
                let u = lerp(patch_a.domain.u0, patch_a.domain.u1, row, PATCH_SAMPLES);
                for column in 0..=PATCH_SAMPLES {
                    let v = lerp(patch_a.domain.v0, patch_a.domain.v1, column, PATCH_SAMPLES);
                    if on_patch(b, patch_b.domain, a.eval(u, v).point, tolerance.linear()) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn patches(surface: &SurfaceDef, domain: Domain, tolerance: Tolerance) -> Vec<Patch> {
    let mut patches = Vec::with_capacity(PATCH_GRID * PATCH_GRID);
    for row in 0..PATCH_GRID {
        for column in 0..PATCH_GRID {
            let patch_domain = Domain::new(
                lerp(domain.u0, domain.u1, row, PATCH_GRID),
                lerp(domain.u0, domain.u1, row + 1, PATCH_GRID),
                lerp(domain.v0, domain.v1, column, PATCH_GRID),
                lerp(domain.v0, domain.v1, column + 1, PATCH_GRID),
            );
            let Some(bounds) = patch_bounds(surface, patch_domain) else {
                continue;
            };
            // A patch's samples do not reach its corner of a curved patch, and a branch crossing
            // near a patch edge must still be found: the margin is the caller's tolerance plus a
            // fraction of the patch's own size.
            let margin = tolerance.linear() * 4.0 + 0.05 * bounds.diagonal();
            patches.push(Patch {
                domain: patch_domain,
                bounds: bounds.expanded(margin),
            });
        }
    }
    patches
}

/// Every seed the broad phase finds, de-duplicated in parameter order.
fn find_seeds(
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
    tolerance: Tolerance,
) -> Vec<Params> {
    let patches_a = patches(a, domain_a, tolerance);
    let patches_b = patches(b, domain_b, tolerance);
    if patches_a.is_empty() || patches_b.is_empty() {
        return Vec::new();
    }
    let items_a: Vec<(usize, Aabb3)> = patches_a
        .iter()
        .enumerate()
        .map(|(index, patch)| (index, patch.bounds))
        .collect();
    let items_b: Vec<(usize, Aabb3)> = patches_b
        .iter()
        .enumerate()
        .map(|(index, patch)| (index, patch.bounds))
        .collect();
    let tree_a = Bvh::build(&items_a);
    let tree_b = Bvh::build(&items_b);

    let mut seeds = Vec::new();
    for (index_a, index_b) in tree_a.overlap_pairs(&tree_b) {
        let start = center_of(patches_a[index_a].domain, patches_b[index_b].domain);
        if let Some(seed) = refine_seed(a, b, start, domain_a, domain_b, tolerance) {
            seeds.push(seed);
        }
    }
    seeds.sort_by(|left, right| compare_params(*left, *right));
    seeds.dedup_by(|left, right| near_params(*left, *right, a, b, domain_a, domain_b));
    // At a tangent trim a tiny surface residual can still mean a large
    // displacement along the boundary. Trace from interior seeds first,
    // retaining boundary seeds for sections with no interior start.
    seeds.sort_by_key(|seed| on_trim(*seed, a, domain_a, b, domain_b));
    seeds
}

fn on_trim(p: Params, a: &SurfaceDef, da: Domain, b: &SurfaceDef, db: Domain) -> bool {
    (0..4).any(|i| {
        let bound = limits(i, a, da, b, db);
        !wraps(bound)
            && (p.get(i) <= bound.low + slack(bound) || p.get(i) >= bound.high - slack(bound))
    })
}

fn compare_params(left: Params, right: Params) -> std::cmp::Ordering {
    (0..4)
        .map(|index| left.get(index).total_cmp(&right.get(index)))
        .find(|order| order.is_ne())
        .unwrap_or(std::cmp::Ordering::Equal)
}

/// Two seeds that landed on the same point, with the periodic wrap accounted for. The reach is
/// deliberately smaller than a patch: a seed a patch away is a different point, and the trail
/// check removes the ones a branch already covers.
fn near_params(
    left: Params,
    right: Params,
    a: &SurfaceDef,
    b: &SurfaceDef,
    domain_a: Domain,
    domain_b: Domain,
) -> bool {
    (0..4).all(|index| {
        let limits = limits(index, a, domain_a, b, domain_b);
        let extent = (limits.high - limits.low).max(f64::MIN_POSITIVE);
        let distance = wrap_delta(left.get(index) - right.get(index), limits.period).abs();
        distance <= 1e-9 * extent
    })
}

// ---------------------------------------------------------------------------------------------
// Four parameters, one point of the branch
// ---------------------------------------------------------------------------------------------

const U_A: usize = 0;
const V_A: usize = 1;
const U_B: usize = 2;
const V_B: usize = 3;

/// A branch point in both surfaces' parameters: `[u_a, v_a, u_b, v_b]`.
#[derive(Clone, Copy, Debug)]
struct Params([f64; 4]);

impl Params {
    fn get(&self, index: usize) -> f64 {
        self.0[index]
    }

    fn set(&mut self, index: usize, value: f64) {
        self.0[index] = value;
    }
}

fn center_of(domain_a: Domain, domain_b: Domain) -> Params {
    Params([
        domain_a.u0 + (domain_a.u1 - domain_a.u0) * 0.5,
        domain_a.v0 + (domain_a.v1 - domain_a.v0) * 0.5,
        domain_b.u0 + (domain_b.u1 - domain_b.u0) * 0.5,
        domain_b.v0 + (domain_b.v1 - domain_b.v0) * 0.5,
    ])
}

/// The range and the wrapping of one of the four parameters.
#[derive(Clone, Copy)]
struct Limits {
    low: f64,
    high: f64,
    period: Option<f64>,
}

fn limits(
    index: usize,
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
) -> Limits {
    let (domain, surface, axis) = match index {
        U_A => (domain_a, a, 0),
        V_A => (domain_a, a, 1),
        U_B => (domain_b, b, 0),
        _ => (domain_b, b, 1),
    };
    let (low, high) = if axis == 0 {
        (domain.u0, domain.u1)
    } else {
        (domain.v0, domain.v1)
    };
    // Closure of a control net does not extend its knot domain. Only
    // angular coordinates can be evaluated on the next turn.
    let periods = angular_periods(surface);
    let period = if axis == 0 { periods.0 } else { periods.1 };
    Limits { low, high, period }
}

/// The signed difference between two parameters of one wrapping direction, taken the short way.
fn wrap_delta(delta: f64, period: Option<f64>) -> f64 {
    match period {
        Some(period) => delta - period * (delta / period).round(),
        None => delta,
    }
}

/// A parameter brought back into `[low, high]` when its direction wraps; otherwise unchanged.
///
/// A value already inside is left exactly as stated, so a branch that runs the whole way round a
/// closing direction keeps the upper bound rather than folding it onto the lower one. A value
/// outside is folded to the representative closest to the *middle* of the stated range, which is
/// the one the face's own parameter means: counting whole turns down from `low` would send a value
/// just below a partial arc's lower trim to just below its upper trim, and a walk leaving through
/// `u0` would then be stopped at `u1`.
fn fold(value: f64, limits: Limits) -> f64 {
    if value >= limits.low && value <= limits.high {
        return value;
    }
    match limits.period {
        Some(period) => {
            let middle = 0.5 * (limits.low + limits.high);
            let folded = middle + wrap_delta(value - middle, Some(period));
            // A range of one whole turn has the seam at both ends, so the representative one period
            // out is the same parameter and belongs inside the stated range.
            if wraps(limits) && (folded < limits.low || folded > limits.high) {
                return if folded < limits.low {
                    folded + period
                } else {
                    folded - period
                };
            }
            folded
        }
        None => value,
    }
}

/// Whether a parameter's domain is one whole turn: its two ends are the same seam, not two trims.
fn wraps(limits: Limits) -> bool {
    limits.period.is_some_and(|period| {
        let range = limits.high - limits.low;
        (range - period).abs() <= 1e-9 * period.abs().max(range.abs())
    })
}

fn slack(limits: Limits) -> f64 {
    (limits.high - limits.low).abs() * 1e-12
}

fn inside(value: f64, limits: Limits) -> bool {
    let folded = fold(value, limits);
    folded >= limits.low - slack(limits) && folded <= limits.high + slack(limits)
}

fn clamp_into(
    params: Params,
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
) -> Params {
    let mut clamped = params;
    for index in [U_A, V_A, U_B, V_B] {
        let bounds = limits(index, a, domain_a, b, domain_b);
        clamped.set(
            index,
            fold(clamped.get(index), bounds).clamp(bounds.low, bounds.high),
        );
    }
    clamped
}

fn chart_spans(a: Domain, b: Domain) -> [f64; 4] {
    [a.u1 - a.u0, a.v1 - a.v0, b.u1 - b.u0, b.v1 - b.v0]
}

/// Spatial neighbors can sit on opposite sides of a bounded chart.
/// Only angles can take the shorter path across a seam.
fn across_chart(
    a: &SurfaceDef,
    da: Domain,
    b: &SurfaceDef,
    db: Domain,
    p: Params,
    q: Params,
) -> bool {
    (0..4).any(|i| {
        let range = limits(i, a, da, b, db);
        range.period.is_none() && (p.get(i) - q.get(i)).abs() > (range.high - range.low) * 0.5
    })
}

/// A step of one parameter, unwrapped against the value it came from, so a branch crossing a
/// closing direction stays continuous in its parameters.
fn unwrap_against(value: Params, previous: Params, a: &SurfaceDef, b: &SurfaceDef) -> Params {
    let (periods_a, periods_b) = (angular_periods(a), angular_periods(b));
    let periods = [periods_a.0, periods_a.1, periods_b.0, periods_b.1];
    let mut unwrapped = value;
    for index in [U_A, V_A, U_B, V_B] {
        let period = periods[index];
        let previous = previous.get(index);
        unwrapped.set(
            index,
            previous + wrap_delta(value.get(index) - previous, period),
        );
    }
    unwrapped
}

// ---------------------------------------------------------------------------------------------
// The two surfaces at one pair of parameters
// ---------------------------------------------------------------------------------------------

fn agreement(
    a: &SurfaceDef,
    b: &SurfaceDef,
    params: Params,
) -> (Vector3, [Vector3; 4], SurfaceSample, SurfaceSample) {
    let frame_a = a.eval(params.get(U_A), params.get(V_A));
    let frame_b = b.eval(params.get(U_B), params.get(V_B));
    let columns = [frame_a.du, frame_a.dv, frame_b.du * -1.0, frame_b.dv * -1.0];
    (frame_a.point - frame_b.point, columns, frame_a, frame_b)
}

fn component(vector: Vector3, index: usize) -> f64 {
    match index {
        0 => vector.x,
        1 => vector.y,
        _ => vector.z,
    }
}

// ---------------------------------------------------------------------------------------------
// Linear solves
// ---------------------------------------------------------------------------------------------

/// Gaussian elimination with partial pivoting, so the same input always yields the same step.
fn solve(mut matrix: Vec<Vec<f64>>, mut rhs: Vec<f64>) -> Option<Vec<f64>> {
    let size = matrix.len();
    if size == 0 || rhs.len() != size || matrix.iter().any(|row| row.len() != size) {
        return None;
    }
    for column in 0..size {
        let mut pivot = column;
        for row in column + 1..size {
            if matrix[row][column].abs() > matrix[pivot][column].abs() {
                pivot = row;
            }
        }
        if matrix[pivot][column].abs() <= f64::MIN_POSITIVE {
            return None;
        }
        matrix.swap(column, pivot);
        rhs.swap(column, pivot);
        let divisor = matrix[column][column];
        for row in column + 1..size {
            let factor = matrix[row][column] / divisor;
            if factor == 0.0 {
                continue;
            }
            let (head, tail) = matrix.split_at_mut(row);
            for (index, entry) in tail[0].iter_mut().enumerate().skip(column) {
                *entry -= factor * head[column][index];
            }
            rhs[row] -= factor * rhs[column];
        }
    }
    let mut solution = vec![0.0; size];
    for row in (0..size).rev() {
        let mut sum = rhs[row];
        for index in row + 1..size {
            sum -= matrix[row][index] * solution[index];
        }
        let value = sum / matrix[row][row];
        if !value.is_finite() {
            return None;
        }
        solution[row] = value;
    }
    Some(solution)
}

// ---------------------------------------------------------------------------------------------
// Seed refinement
// ---------------------------------------------------------------------------------------------

const SEED_ATTEMPTS: usize = 24;

/// The nearest point of both surfaces to a patch pair's centre, by damped Gauss–Newton on
/// `S_a(u, v) = S_b(s, t)`.
///
/// The system is one equation short (four unknowns, three residuals), because the intersection is
/// a curve: damping holds the walk on the nearest branch instead of letting it run along it, and
/// the seed it lands on is then a point of the branch, not a direction.
fn refine_seed(
    a: &SurfaceDef,
    b: &SurfaceDef,
    start: Params,
    domain_a: Domain,
    domain_b: Domain,
    tolerance: Tolerance,
) -> Option<Params> {
    let target = precision(tolerance);
    let mut params = clamp_into(start, a, domain_a, b, domain_b);
    let mut damping = 1e-6;
    let mut best = params;
    let mut best_residual = f64::INFINITY;
    let mut pinned = [false; 4];
    for _ in 0..SEED_ATTEMPTS {
        let (residual, mut columns, _, _) = agreement(a, b, params);
        let length = residual.length();
        if length < best_residual {
            best_residual = length;
            best = params;
        }
        if length <= target {
            break;
        }
        // When a coupled step tried to leave a trim, let the free
        // parameters take its remaining correction on the next solve.
        for (col, blocked) in columns.iter_mut().zip(pinned) {
            if blocked {
                *col = Vector3::ZERO;
            }
        }
        let mut matrix = vec![vec![0.0; 4]; 4];
        let mut gradient = [0.0; 4];
        for (row, entries) in matrix.iter_mut().enumerate() {
            for (column, entry) in entries.iter_mut().enumerate() {
                *entry = columns[row].dot(columns[column]);
            }
            gradient[row] = columns[row].dot(residual);
        }
        let size = (0..4)
            .map(|index| matrix[index][index].abs())
            .fold(0.0, f64::max)
            .max(f64::MIN_POSITIVE);
        for (index, entries) in matrix.iter_mut().enumerate() {
            entries[index] += damping * size;
        }
        let step = solve(
            matrix,
            vec![-gradient[0], -gradient[1], -gradient[2], -gradient[3]],
        )?;
        if step.iter().any(|value| !value.is_finite()) {
            return None;
        }
        let mut next = params;
        for (index, value) in step.iter().enumerate() {
            next.set(index, params.get(index) + value);
        }
        let trial = next;
        let next = clamp_into(trial, a, domain_a, b, domain_b);
        pinned = std::array::from_fn(|i| {
            let bound = limits(i, a, domain_a, b, domain_b);
            !wraps(bound) && next.get(i) == params.get(i) && trial.get(i) != next.get(i)
        });
        let next_residual = agreement(a, b, next).0.length();
        if next_residual < length {
            params = next;
            damping = (damping * 0.3).max(1e-12);
        } else {
            damping = (damping * 10.0).min(1e12);
        }
    }
    // A nearby point is enough for the march to correct an interior seed.
    // At a trim, first check which side of the rim the section lies on.
    let close = best_residual <= target * 4.;
    if on_trim(best, a, domain_a, b, domain_b) {
        march::trim_seed(a, domain_a, b, domain_b, best, tolerance, close)
    } else {
        close.then_some(best)
    }
}

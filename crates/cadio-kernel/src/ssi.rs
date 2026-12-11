//! Scale-invariant surface–surface intersection.
//!
//! One entry point answers what two bounded patches are to each other, and every answer carries
//! its own measure of trust:
//!
//! * [`overlap::classify_surfaces`](crate::overlap::classify_surfaces) decides the relation first.
//!   A miss, a coincidence and a tangency are *stated*, not searched for, so a tangency never
//!   becomes a sliver of intersection curve and a miss never becomes a numeric accident.
//! * A transverse pair is found by a broad phase over subdivided patches and then marched. Both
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

use crate::overlap::{SurfaceRelation, classify_surfaces};
use crate::spatial::{Aabb3, Bvh};
use crate::surface_eval::{SurfaceEval, SurfaceSample};

/// Why an intersection could not be stated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SsiError {
    /// The tolerance is not a positive finite distance in its linear or angular part.
    InvalidTolerance,
    /// A parameter domain is not a positive finite rectangle.
    InvalidDomain,
    /// A surface does not describe one: a zero radius, axis, slope or normal, or a degenerate patch.
    DegenerateSurface(&'static str),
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
    if !tolerance.linear.is_finite()
        || tolerance.linear <= 0.0
        || !tolerance.angular.is_finite()
        || tolerance.angular <= 0.0
    {
        return Err(SsiError::InvalidTolerance);
    }
    checked_surface(a)?;
    checked_surface(b)?;
    checked_domain(domain_a)?;
    checked_domain(domain_b)?;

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
            if on_patch(a, domain_a, point, tolerance.linear)
                && on_patch(b, domain_b, point, tolerance.linear)
            {
                Ok(SsiOutcome::TangentPoint { point, normal })
            } else {
                Ok(SsiOutcome::Disjoint)
            }
        }
        Some(SurfaceRelation::TangentLine { origin, direction }) => {
            if line_reaches_both(a, domain_a, b, domain_b, origin, direction, tolerance) {
                Ok(SsiOutcome::TangentLine { origin, direction })
            } else {
                Ok(SsiOutcome::Disjoint)
            }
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
    tolerance.linear * 0.01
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
                            && on_patch(a, domain_a, point, tolerance.linear)
                            && on_patch(b, domain_b, point, tolerance.linear)
                        {
                            tangent_outcome = Some(SsiOutcome::TangentPoint { point, normal });
                        }
                        Vec::new()
                    }
                    Some(TangencyKind::Parabolic { point, direction }) => {
                        if tangent_outcome.is_none()
                            && on_patch(a, domain_a, point, tolerance.linear)
                            && on_patch(b, domain_b, point, tolerance.linear)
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
            let Some(trace) =
                trace_branch(a, domain_a, b, domain_b, *seed, initial, tolerance, scale)
            else {
                continue;
            };
            if trace.samples.len() < 3 {
                continue;
            }
            if trace.closed
                && let Some(kind) = tangent_loop_center(a, b, &trace, tolerance)
            {
                if tangent_outcome.is_none() {
                    match kind {
                        TangencyKind::Elliptic { point, normal } => {
                            if on_patch(a, domain_a, point, tolerance.linear)
                                && on_patch(b, domain_b, point, tolerance.linear)
                            {
                                tangent_outcome = Some(SsiOutcome::TangentPoint { point, normal });
                            }
                        }
                        TangencyKind::Parabolic { point, direction } => {
                            if on_patch(a, domain_a, point, tolerance.linear)
                                && on_patch(b, domain_b, point, tolerance.linear)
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
                    if !used[other] && on_trail(&trace, *candidate, a, b, tolerance, scale) {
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
                    && on_patch(a, domain_a, point, tolerance.linear)
                    && on_patch(b, domain_b, point, tolerance.linear)
                {
                    tangent_outcome = Some(SsiOutcome::TangentLine {
                        origin: point,
                        direction,
                    });
                }
                for (other, candidate) in seeds.iter().enumerate() {
                    if !used[other] && on_trail(&trace, *candidate, a, b, tolerance, scale) {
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
                if on_trail(&trace, *candidate, a, b, tolerance, scale) {
                    used[other] = true;
                }
            }
            branches.push(fit_branch(&trace, a, b, tolerance)?);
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
    tolerance: Tolerance,
    scale: f64,
) -> bool {
    let reach = (tolerance.linear * 16.0).max(scale * 1e-5);
    let point = a.eval(seed.get(U_A), seed.get(V_A)).point;
    let (distance, along_trail) = trail_distance(trace, point);
    if distance > reach {
        return false;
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
                    if on_patch(b, patch_b.domain, a.eval(u, v).point, tolerance.linear) {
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
            let margin = tolerance.linear * 4.0 + 0.05 * bounds.diagonal();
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
    seeds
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
    let periods = surface.period();
    let period = if axis == 0 { periods.0 } else { periods.1 }
        .filter(|period| period.is_finite() && *period > 0.0);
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
    match limits.period {
        Some(period) => {
            let range = limits.high - limits.low;
            (range - period).abs() <= 1e-9 * period.abs().max(range.abs())
        }
        None => false,
    }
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

/// A step of one parameter, unwrapped against the value it came from, so a branch crossing a
/// closing direction stays continuous in its parameters.
fn unwrap_against(value: Params, previous: Params, a: &SurfaceDef, b: &SurfaceDef) -> Params {
    let (periods_a, periods_b) = (a.period(), b.period());
    let periods = [periods_a.0, periods_a.1, periods_b.0, periods_b.1];
    let mut unwrapped = value;
    for index in [U_A, V_A, U_B, V_B] {
        let period = periods[index].filter(|period| period.is_finite() && *period > 0.0);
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
    for _ in 0..SEED_ATTEMPTS {
        let (residual, columns, _, _) = agreement(a, b, params);
        let length = residual.length();
        if length < best_residual {
            best_residual = length;
            best = params;
        }
        if length <= target {
            return Some(params);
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
        let next = clamp_into(next, a, domain_a, b, domain_b);
        let next_residual = agreement(a, b, next).0.length();
        if next_residual < length {
            params = next;
            damping = (damping * 0.3).max(1e-12);
        } else {
            damping = (damping * 10.0).min(1e12);
        }
    }
    // A seed that is only within a few tolerances is still a seed: the march's own corrector lands
    // it exactly, and dropping it would lose a branch the broad phase already found.
    (best_residual <= target * 4.0).then_some(best)
}

// ---------------------------------------------------------------------------------------------
// Marching
// ---------------------------------------------------------------------------------------------

const CORRECTION_ATTEMPTS: usize = 10;
const MAX_STEPS: usize = 20_000;

fn sample_at(a: &SurfaceDef, b: &SurfaceDef, params: Params) -> Sample {
    let frame_a = a.eval(params.get(U_A), params.get(V_A));
    let frame_b = b.eval(params.get(U_B), params.get(V_B));
    let _ = frame_b;
    Sample {
        point: frame_a.point,
        ua: params.get(U_A),
        va: params.get(V_A),
        ub: params.get(U_B),
        vb: params.get(V_B),
    }
}

/// The branch through a seed, walked both ways from it.
#[allow(clippy::too_many_arguments)]
fn trace_branch(
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
    seed: Params,
    initial_tangent: Option<Vector3>,
    tolerance: Tolerance,
    scale: f64,
) -> Option<Trace> {
    let seed = clamp_into(seed, a, domain_a, b, domain_b);
    let start = sample_at(a, b, seed);
    let (forward, closed) = walk(
        a,
        domain_a,
        b,
        domain_b,
        seed,
        &start,
        1.0,
        initial_tangent,
        tolerance,
        scale,
    );
    if closed {
        let mut samples = Vec::with_capacity(forward.len() + 1);
        samples.push(start);
        samples.extend(forward);
        return Some(Trace {
            samples,
            closed: true,
        });
    }
    let (mut backward, _) = walk(
        a,
        domain_a,
        b,
        domain_b,
        seed,
        &start,
        -1.0,
        initial_tangent,
        tolerance,
        scale,
    );
    backward.reverse();
    backward.push(start);
    backward.extend(forward);
    let min_sep = (scale * 1e-6).max(tolerance.linear * 1e-2);
    let mut deduped: Vec<Sample> = Vec::with_capacity(backward.len());
    for (idx, sample) in backward.iter().enumerate() {
        let is_last = idx + 1 == backward.len();
        if let Some(prev) = deduped.last()
            && prev.point.distance(sample.point) <= min_sep
        {
            if is_last && deduped.len() > 1 {
                *deduped.last_mut().expect("non-empty") = *sample;
            }
            continue;
        }
        deduped.push(*sample);
    }
    Some(Trace {
        samples: deduped,
        closed: false,
    })
}

/// One walk from the seed in the given sense, excluding the seed itself.
///
/// shortcut: the walk is bounded at [`MAX_STEPS`] steps and never samples finer than one two
/// thousandth of the model scale (its fold floor is 256 times finer again), so a branch longer than
/// that budget is reported as far as it got rather than as far as it goes. Upgrade when a branch of
/// a thousand turns is a case anyone draws.
#[allow(clippy::too_many_arguments)]
fn walk(
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
    seed: Params,
    start: &Sample,
    sense: f64,
    initial_tangent: Option<Vector3>,
    tolerance: Tolerance,
    scale: f64,
) -> (Vec<Sample>, bool) {
    // The step a branch is *sampled* at, and the smallest it may fall back to: a branch that turns
    // folds back on itself, and the step that crosses a fold is as short as the fold is sharp, so
    // the floor is far below the sampling step rather than equal to it.
    let base_step = scale / 2048.0;
    let floor = base_step / 256.0;
    let max_step = scale / 24.0;
    let mut step = curvature_step(a, b, seed, tolerance).clamp(base_step, max_step);
    let mut params = seed;
    let mut point = start.point;
    let mut samples = Vec::new();
    let mut traveled = 0.0;
    let mut closed = false;
    let mut last_tangent: Option<Vector3> = None;
    let mut start_tangent: Option<Vector3> = initial_tangent;
    let mut history: Option<(Params, f64)> = None;

    while samples.len() < MAX_STEPS {
        // Where two branches cross, the two normals coincide and their cross product has no
        // direction: the branch does not stop there, it continues along the tangent it arrived
        // with (or the asymptotic direction closest to it), and the corrector then lands on the
        // same side of the crossing it was heading for.
        let tangent = match intersection_tangent(a, b, params, tolerance) {
            Some(tangent) => {
                last_tangent = Some(tangent);
                tangent
            }
            None => {
                if samples.is_empty()
                    && let Some(t0) = initial_tangent
                {
                    last_tangent = Some(t0);
                    t0
                } else if let Some(lt) = last_tangent {
                    disambiguate_crossing_tangent(a, b, params, lt, tolerance).unwrap_or(lt)
                } else {
                    break;
                }
            }
        };
        if start_tangent.is_none() {
            start_tangent = Some(tangent);
        }
        let tangent = tangent * sense;
        let limit = curvature_step(a, b, params, tolerance).clamp(floor, max_step);
        let reach = step.min(limit).max(floor);
        match advance(
            a, domain_a, b, domain_b, params, point, tangent, reach, history, tolerance,
        ) {
            Some(Advanced::Inside(next)) => {
                let next_sample = sample_at(a, b, next);
                let step_length = next_sample.point.distance(point);
                traveled += step_length;
                history = Some((params, step_length));
                params = next;
                point = next_sample.point;
                samples.push(next_sample);
                step = (reach * 1.5).min(max_step);
                // A branch closes when it comes back to where it started *travelling the same
                // way*: two branches that merely cross share a point but not a tangent, and a
                // walk that closes on a crossing would report half of each.
                let heading = intersection_tangent(a, b, params, tolerance).or(last_tangent);
                let aligns = match (heading, start_tangent) {
                    (Some(here), Some(there)) => here.dot(there) >= 0.9,
                    _ => false,
                };
                if traveled > 8.0 * reach && aligns && point.distance(start.point) <= 1.5 * reach {
                    if samples.len() > 1 && overshot(start.point, point, heading, sense, reach) {
                        samples.pop();
                    }
                    closed = true;
                    break;
                }
            }
            Some(Advanced::Boundary(next)) => {
                let next_sample = sample_at(a, b, next);
                let min_sep = (scale * 1e-6).max(tolerance.linear * 1e-2);
                if next_sample.point.distance(point) > min_sep || samples.is_empty() {
                    samples.push(next_sample);
                } else if let Some(last) = samples.last_mut() {
                    *last = next_sample;
                }
                break;
            }
            None => {
                let halved = reach * 0.5;
                if halved < floor {
                    break;
                }
                step = halved;
                history = None;
            }
        }
    }
    (samples, closed)
}

/// Whether a closing sample already stands past where the branch started.
///
/// A step can carry the walk over the start in one go. Keeping that sample would leave a chord from
/// it back to the first station — a hairpin the branch never makes, and one the fitted curve has to
/// double back on at `t = 1`. The sample is dropped instead, so the loop closes where it was.
fn overshot(
    start: Point3,
    point: Point3,
    heading: Option<Vector3>,
    sense: f64,
    reach: f64,
) -> bool {
    let past = match heading {
        Some(here) => (start - point).dot(here * sense) <= 0.0,
        None => false,
    };
    past || point.distance(start) <= 0.1 * reach
}

enum Advanced {
    /// The next point of the branch, inside both patches.
    Inside(Params),
    /// The last point, where the branch leaves a patch through its boundary.
    Boundary(Params),
}

/// One step along the branch: predict the parameter the branch moves fastest in, hold it, and
/// solve the remaining three parameters against the two surfaces meeting.
///
/// Four unknowns and three agreement equations leave the solution one curve wide, so one parameter
/// must be stated rather than solved. Holding the *fastest* one is what keeps the three-by-three
/// system well conditioned: the branch tangent is, to first order, that parameter's own direction.
#[allow(clippy::too_many_arguments)]
fn advance(
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
    params: Params,
    point: Point3,
    tangent: Vector3,
    reach: f64,
    history: Option<(Params, f64)>,
    tolerance: Tolerance,
) -> Option<Advanced> {
    let (_, _, frame_a, frame_b) = agreement(a, b, params);
    let rates = parameter_rates(&frame_a, &frame_b, tangent);
    let lengths = [
        frame_a.du.length(),
        frame_a.dv.length(),
        frame_b.du.length(),
        frame_b.dv.length(),
    ];
    let held = fastest(&rates, lengths);
    // Where two branches cross, the nearest point of the intersection is ambiguous: both branches
    // pass through it. The step that got here is the only evidence of which one the walk is on, so
    // the first prediction follows *that* step in parameter space and the corrector then lands on
    // the same branch. Where the branch turns, that step points past the turn and states no point
    // of either surface, so the tangent here — which is always the branch's own — is the second
    // prediction to try.
    let carried = match history {
        Some((previous, length)) if length > 0.0 => {
            let ratio = (reach / length).clamp(0.25, 4.0);
            let mut predicted = params;
            for index in [U_A, V_A, U_B, V_B] {
                let step = params.get(index) - previous.get(index);
                predicted.set(index, params.get(index) + step * ratio);
            }
            Some(unwrap_against(predicted, params, a, b))
        }
        _ => None,
    };
    let mut along_tangent = params;
    if frame_a.normal.cross(frame_b.normal).length() <= tolerance.angular.max(1e-12) {
        for index in [U_A, V_A, U_B, V_B] {
            along_tangent.set(index, params.get(index) + rates[index] * reach);
        }
    } else {
        along_tangent.set(held, params.get(held) + rates[held] * reach);
    }
    let along_tangent = unwrap_against(along_tangent, params, a, b);

    for predicted in carried.into_iter().chain(std::iter::once(along_tangent)) {
        if let Some(next) = correct_holding(a, b, predicted, held, tolerance) {
            let next = unwrap_against(next, params, a, b);
            let outside = outside_indices(next, a, domain_a, b, domain_b);
            if outside.is_empty() {
                return Some(Advanced::Inside(next));
            }
            if let Some(end) = closest_boundary_hit(
                a, b, next, point, reach, tolerance, domain_a, domain_b, &outside,
            ) {
                return Some(Advanced::Boundary(end));
            }
        }
    }
    // The corrector refused, which is what a patch leaving through its own boundary looks like: a
    // clamped patch has no point past the trim to land on, so the walk stops on the trim itself.
    // A refusal while every parameter is still a whole step from its bound is not a trim at all,
    // and pinning one there would end the branch in the middle of a patch.
    let near: Vec<usize> = boundary_order(params, a, domain_a, b, domain_b)
        .into_iter()
        .filter(|index| {
            let bounds = limits(*index, a, domain_a, b, domain_b);
            let value = fold(params.get(*index), bounds);
            let gap = if value < bounds.low || value > bounds.high {
                0.0
            } else {
                (value - bounds.low).min(bounds.high - value)
            };
            gap * lengths[*index] <= 2.0 * reach
        })
        .collect();
    closest_boundary_hit(
        a, b, params, point, reach, tolerance, domain_a, domain_b, &near,
    )
    .map(Advanced::Boundary)
}

fn sample_distance(a: &SurfaceDef, b: &SurfaceDef, params: Params, point: Point3) -> f64 {
    sample_at(a, b, params).point.distance(point)
}

/// The branch direction: the two normals' cross product, which is what both tangent planes share.
fn intersection_tangent(
    a: &SurfaceDef,
    b: &SurfaceDef,
    params: Params,
    tolerance: Tolerance,
) -> Option<Vector3> {
    let frame_a = a.eval(params.get(U_A), params.get(V_A));
    let frame_b = b.eval(params.get(U_B), params.get(V_B));
    let cross = frame_a.normal.cross(frame_b.normal);
    let length = cross.length();
    if !length.is_finite() || length <= tolerance.angular.max(1e-12) {
        return None;
    }
    cross.normalized()
}

/// The step at which the tighter of the two surfaces turns by a chord error worth the tolerance.
fn curvature_step(a: &SurfaceDef, b: &SurfaceDef, params: Params, tolerance: Tolerance) -> f64 {
    let mut curvature: f64 = 0.0;
    for (surface, u, v) in [
        (a, params.get(U_A), params.get(V_A)),
        (b, params.get(U_B), params.get(V_B)),
    ] {
        for principal in surface.curvature(u, v).principal {
            if principal.is_finite() {
                curvature = curvature.max(principal.abs());
            }
        }
    }
    if curvature > 0.0 {
        (8.0 * tolerance.linear / curvature).sqrt()
    } else {
        f64::INFINITY
    }
}

/// How fast each of the four parameters moves per unit of arc length along the branch.
///
/// The branch tangent lies in both tangent planes, so it is a combination of each surface's own
/// partials; the coefficients of that combination are the rates.
fn parameter_rates(frame_a: &SurfaceSample, frame_b: &SurfaceSample, tangent: Vector3) -> [f64; 4] {
    let (alpha, beta) = surface_rates(frame_a.du, frame_a.dv, tangent);
    let (gamma, delta) = surface_rates(frame_b.du, frame_b.dv, tangent);
    [alpha, beta, gamma, delta]
}

fn surface_rates(du: Vector3, dv: Vector3, tangent: Vector3) -> (f64, f64) {
    let first = du.dot(du);
    let cross = du.dot(dv);
    let second = dv.dot(dv);
    let right = tangent.dot(du);
    let left = tangent.dot(dv);
    let determinant = first * second - cross * cross;
    if determinant.abs() <= f64::MIN_POSITIVE {
        return (0.0, 0.0);
    }
    (
        (right * second - left * cross) / determinant,
        (left * first - right * cross) / determinant,
    )
}

/// The parameter the branch moves fastest in, the first on a tie.
///
/// The rates are per unit of arc length but they are stated in each parameter's own units, and a
/// radian and a millimetre cannot be compared by their numbers alone. Multiplying by the surface's
/// own `|∂S/∂p|` turns each into a length per unit of arc — the component of the branch direction
/// along that parameter — which is what decides the three-by-three system's conditioning.
fn fastest(rates: &[f64; 4], lengths: [f64; 4]) -> usize {
    let mut chosen = 0;
    let mut best = rates[0].abs() * lengths[0];
    for index in 1..4 {
        let speed = rates[index].abs() * lengths[index];
        if speed > best {
            best = speed;
            chosen = index;
        }
    }
    chosen
}

/// Newton on the three agreement equations with one parameter held as stated: exactly determined,
/// and the only well-posed form, because agreement alone is one equation short of a point.
fn correct_holding(
    a: &SurfaceDef,
    b: &SurfaceDef,
    start: Params,
    held: usize,
    tolerance: Tolerance,
) -> Option<Params> {
    correct_holding_to(a, b, start, held, precision(tolerance))
}

fn correct_holding_to(
    a: &SurfaceDef,
    b: &SurfaceDef,
    start: Params,
    held: usize,
    target: f64,
) -> Option<Params> {
    let free: Vec<usize> = (0..4).filter(|index| *index != held).collect();
    let mut params = start;
    for _ in 0..CORRECTION_ATTEMPTS {
        let (residual, columns, _, _) = agreement(a, b, params);
        if residual.length() <= target {
            return Some(params);
        }
        let mut matrix = vec![vec![0.0; free.len()]; free.len()];
        for (row, entries) in matrix.iter_mut().enumerate() {
            for (column, index) in free.iter().enumerate() {
                entries[column] = component(columns[*index], row);
            }
        }
        let step = solve(matrix, vec![-residual.x, -residual.y, -residual.z])?;
        let mut next = params;
        for (column, index) in free.iter().enumerate() {
            next.set(*index, params.get(*index) + step[column]);
        }
        params = unwrap_against(next, params, a, b);
        params.set(held, start.get(held));
    }
    (agreement(a, b, params).0.length() <= target).then_some(params)
}

/// Newton with one parameter held on a domain boundary, so the endpoint lands on the trim rather
/// than past it, and only when the free parameters stayed inside their own patches.
#[allow(clippy::too_many_arguments)]
fn correct_on_boundary(
    a: &SurfaceDef,
    b: &SurfaceDef,
    start: Params,
    fixed: usize,
    value: f64,
    tolerance: Tolerance,
    domain_a: Domain,
    domain_b: Domain,
) -> Option<Params> {
    let mut pinned = start;
    pinned.set(fixed, value);
    // Solve boundary endpoints to near machine precision so adjacent seam-patched faces meet at
    // the exact same point regardless of which side the march approached the seam from.
    let tight = (tolerance.linear * 1e-6).max(1e-13);
    let end = correct_holding_to(a, b, pinned, fixed, tight)
        .or_else(|| correct_holding(a, b, pinned, fixed, tolerance))?;
    for index in (0..4).filter(|index| *index != fixed) {
        let bounds = limits(index, a, domain_a, b, domain_b);
        if !inside(end.get(index), bounds) {
            return None;
        }
    }
    Some(end)
}

/// The parameters standing outside their own domains, in index order.
fn outside_indices(
    params: Params,
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
) -> Vec<usize> {
    [U_A, V_A, U_B, V_B]
        .into_iter()
        .filter(|index| {
            let bounds = limits(*index, a, domain_a, b, domain_b);
            !inside(params.get(*index), bounds)
        })
        .collect()
}

/// Where the branch leaves a trim, given which parameters ran outside: each one is pinned to its
/// own bound in turn and the rest solved, and the nearest of those endpoints to `point` is the stop.
///
/// One parameter is the usual case; two at once is a branch leaving through the corner of a patch,
/// where pinning only the first found would state an endpoint that is not the closest one.
#[allow(clippy::too_many_arguments)]
fn closest_boundary_hit(
    a: &SurfaceDef,
    b: &SurfaceDef,
    params: Params,
    point: Point3,
    reach: f64,
    tolerance: Tolerance,
    domain_a: Domain,
    domain_b: Domain,
    indices: &[usize],
) -> Option<Params> {
    let mut best: Option<(f64, Params)> = None;
    for &index in indices {
        let bounds = limits(index, a, domain_a, b, domain_b);
        if wraps(bounds) {
            // The end of a whole turn is the seam the branch crosses, not a place it can stop.
            continue;
        }
        let value = fold(params.get(index), bounds).clamp(bounds.low, bounds.high);
        let Some(end) =
            correct_on_boundary(a, b, params, index, value, tolerance, domain_a, domain_b)
        else {
            continue;
        };
        let distance = sample_distance(a, b, end, point);
        if distance <= 8.0 * reach && best.as_ref().is_none_or(|(closest, _)| distance < *closest) {
            best = Some((distance, end));
        }
    }
    best.map(|(_, end)| end)
}

/// The four boundaries, the one the walk is closest to leaving through first: a fraction of each
/// parameter's own range, so a wide parameter and a narrow one are compared on the same footing.
fn boundary_order(
    params: Params,
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
) -> [usize; 4] {
    let mut indices = [U_A, V_A, U_B, V_B];
    let distance = |index: usize| {
        let bounds = limits(index, a, domain_a, b, domain_b);
        let extent = (bounds.high - bounds.low).max(f64::MIN_POSITIVE);
        let value = fold(params.get(index), bounds);
        (value - bounds.low).min(bounds.high - value).abs() / extent
    };
    indices.sort_by(|left, right| {
        distance(*left)
            .total_cmp(&distance(*right))
            .then(left.cmp(right))
    });
    indices
}

// ---------------------------------------------------------------------------------------------
// Fitting the branch
// ---------------------------------------------------------------------------------------------

/// The anchor counts a fit may try, coarsest first: a branch is fitted on the fewest anchors whose
/// curve stays inside the caller's tolerance, so the resolution follows the geometry rather than a
/// guess.
///
/// The count is high because a cubic cannot do better: interpolating a circle of radius `R` with
/// `n` spans leaves about `(5/384)·h⁴·|f⁗|` with `h = 2πR/n`, which is `1e-7·R` only from a few
/// hundred spans up. A looser tolerance stops at the first budget that passes, so a plane's line
/// costs one span and a free-form branch costs what it costs.
const ANCHOR_BUDGET: [usize; 10] = [24, 48, 96, 192, 384, 768, 1536, 3072, 6144, 12288];
/// How many places the reported agreement is measured at.
const ERROR_SAMPLES: usize = 101;
/// How many trace samples one anchor-count check visits.
const CHECK_SAMPLES: usize = 2048;

fn point_of(value: [f64; 3]) -> Point3 {
    Point3::new(value[0], value[1], value[2])
}

/// The trace's own chord-length parameters: the one parameterization all three fitted curves share.
fn chord_params(samples: &[Sample]) -> Vec<f64> {
    let mut ts = vec![0.0];
    for window in samples.windows(2) {
        let last = ts.last().copied().unwrap_or(0.0);
        ts.push(last + window[0].point.distance(window[1].point));
    }
    let total = ts.last().copied().unwrap_or(0.0);
    if total.is_finite() && total > 0.0 {
        for t in ts.iter_mut() {
            *t /= total;
        }
    } else {
        let count = samples.len();
        ts = (0..count)
            .map(|index| index as f64 / (count.saturating_sub(1)).max(1) as f64)
            .collect();
    }
    ts
}

/// The anchor stations of one budget: the branch in space, in each parameter plane, and the shared
/// parameters they are stated at.
struct Stations {
    curve: Vec<[f64; 3]>,
    plane_a: Vec<[f64; 3]>,
    plane_b: Vec<[f64; 3]>,
    ts: Vec<f64>,
}

fn stations(samples: &[Sample], ts: &[f64], budget: usize) -> Stations {
    let count = samples.len();
    let budget = budget.clamp(2, count);
    let mut stations = Stations {
        curve: Vec::with_capacity(budget),
        plane_a: Vec::with_capacity(budget),
        plane_b: Vec::with_capacity(budget),
        ts: Vec::with_capacity(budget),
    };
    for step in 0..budget {
        let index = step * (count - 1) / (budget - 1);
        let sample = samples[index];
        stations
            .curve
            .push([sample.point.x, sample.point.y, sample.point.z]);
        stations.plane_a.push([sample.ua, sample.va, 0.0]);
        stations.plane_b.push([sample.ub, sample.vb, 0.0]);
        stations.ts.push(ts[index]);
    }
    stations
}

/// A cubic B-spline that *is* the twice-differentiable spline through the stations.
///
/// The spline's second derivatives are solved once, and each span's cubic Bézier then follows from
/// its two end values and those second derivatives. The B-spline states that chain with triple
/// interior knots, which is exactly the knot vector whose spans are their own Bézier segments — so
/// no control net has to be recovered by a solve, and the curve is the spline, not an approximation
/// of it. That matters here because the same spline is read in 3D and in both parameter planes: a
/// curve fitted to a curve would leave the three disagreeing between stations.
fn spline_curve(values: &[[f64; 3]], ts: &[f64], closed: bool) -> Option<NurbsCurve> {
    let count = values.len();
    if count < 2 || ts.len() != count {
        return None;
    }
    let second = spline_second(values, ts, closed)?;
    let spans = count - 1;
    let mut control = Vec::with_capacity(3 * spans + 1);
    for span in 0..spans {
        let width = ts[span + 1] - ts[span];
        if width <= 0.0 {
            return None;
        }
        let start = values[span];
        let end = values[span + 1];
        let mut first = [0.0; 3];
        let mut last = [0.0; 3];
        for axis in 0..3 {
            let secant = (end[axis] - start[axis]) / width;
            let slope_start =
                secant - width * (2.0 * second[span][axis] + second[span + 1][axis]) / 6.0;
            let slope_end =
                secant + width * (second[span][axis] + 2.0 * second[span + 1][axis]) / 6.0;
            first[axis] = start[axis] + slope_start * width / 3.0;
            last[axis] = end[axis] - slope_end * width / 3.0;
        }
        control.push(point_of(start));
        control.push(point_of(first));
        control.push(point_of(last));
    }
    control.push(point_of(values[spans]));

    let mut knots = vec![ts[0]; 4];
    for value in ts.iter().take(spans).skip(1) {
        knots.extend([*value; 3]);
    }
    knots.extend([ts[spans]; 4]);
    NurbsCurve::new(3, control, vec![1.0; 3 * spans + 1], knots).ok()
}

/// The second derivative of the interpolating spline at every station.
///
/// A branch that closes is solved with the seam's own continuity conditions — the second derivative
/// and the tangent both continue across it — so the curve has no seam defect to hide: the closing
/// point's parameters are one period from the opening point's, and only their derivatives meet.
fn spline_second(values: &[[f64; 3]], ts: &[f64], closed: bool) -> Option<Vec<[f64; 3]>> {
    let count = values.len();
    if count < 2 || ts.len() != count || !ts.windows(2).all(|pair| pair[1] > pair[0]) {
        return None;
    }
    let spans = count - 1;
    if spans < 2 {
        return Some(vec![[0.0; 3]; count]);
    }
    let mut lower = vec![0.0; count];
    let mut diagonal = vec![0.0; count];
    let mut upper = vec![0.0; count];
    let mut rhs = vec![[0.0; 3]; count];

    if closed {
        // The seam's span runs from the last distinct station to the closing station, which states
        // its values one drift away from the opening one.
        let drift: [f64; 3] = std::array::from_fn(|axis| values[spans][axis] - values[0][axis]);
        let seam_span = ts[spans] - ts[spans - 1];
        let seam_value: [f64; 3] =
            std::array::from_fn(|axis| values[spans - 1][axis] - drift[axis]);
        for row in 0..spans {
            let (before, previous) = if row == 0 {
                (seam_span, seam_value)
            } else {
                (ts[row] - ts[row - 1], values[row - 1])
            };
            let after = ts[row + 1] - ts[row];
            lower[row] = before;
            diagonal[row] = 2.0 * (before + after);
            upper[row] = after;
            for axis in 0..3 {
                let ahead = (values[row + 1][axis] - values[row][axis]) / after;
                let behind = (values[row][axis] - previous[axis]) / before;
                rhs[row][axis] = 6.0 * (ahead - behind);
            }
        }
        let solved = solve_cyclic(
            &lower[..spans],
            &diagonal[..spans],
            &upper[..spans],
            rhs[..spans].to_vec(),
        )?;
        let mut second = solved;
        second.push(second[0]);
        return Some(second);
    }

    // An open branch is held at zero curvature at both ends: a fitted branch ends where a trim cuts
    // it, and nothing about the trim states a curvature there.
    for row in 1..spans {
        let before = ts[row] - ts[row - 1];
        let after = ts[row + 1] - ts[row];
        lower[row] = before;
        diagonal[row] = 2.0 * (before + after);
        upper[row] = after;
        for axis in 0..3 {
            let ahead = (values[row + 1][axis] - values[row][axis]) / after;
            let behind = (values[row][axis] - values[row - 1][axis]) / before;
            rhs[row][axis] = 6.0 * (ahead - behind);
        }
    }
    diagonal[0] = 1.0;
    diagonal[spans] = 1.0;
    solve_tridiagonal(&lower, &diagonal, &upper, rhs)
}

/// The Thomas algorithm, one right-hand side per axis.
fn solve_tridiagonal(
    lower: &[f64],
    diagonal: &[f64],
    upper: &[f64],
    rhs: Vec<[f64; 3]>,
) -> Option<Vec<[f64; 3]>> {
    let size = diagonal.len();
    if size == 0 || rhs.len() != size || lower.len() != size || upper.len() != size {
        return None;
    }
    let mut diagonal = diagonal.to_vec();
    let mut rhs = rhs;
    for row in 1..size {
        let pivot = diagonal[row - 1];
        if pivot.abs() <= f64::MIN_POSITIVE {
            return None;
        }
        let factor = lower[row] / pivot;
        diagonal[row] -= factor * upper[row - 1];
        let previous = rhs[row - 1];
        for (entry, value) in rhs[row].iter_mut().zip(previous) {
            *entry -= factor * value;
        }
    }
    let mut solution = vec![[0.0; 3]; size];
    for row in (0..size).rev() {
        let pivot = diagonal[row];
        if pivot.abs() <= f64::MIN_POSITIVE {
            return None;
        }
        let mut value = rhs[row];
        if row + 1 < size {
            let ahead = solution[row + 1];
            for (entry, offset) in value.iter_mut().zip(ahead) {
                *entry -= upper[row] * offset;
            }
        }
        for (entry, offset) in solution[row].iter_mut().zip(value) {
            *entry = offset / pivot;
        }
    }
    Some(solution)
}

/// The same solve for a system whose first and last unknowns also meet, as a closing branch's do.
///
/// Sherman–Morrison turns the cyclic system into one tridiagonal solve and one correction of it,
/// which keeps the cost linear in the number of stations.
fn solve_cyclic(
    lower: &[f64],
    diagonal: &[f64],
    upper: &[f64],
    rhs: Vec<[f64; 3]>,
) -> Option<Vec<[f64; 3]>> {
    let size = diagonal.len();
    if size == 0 || rhs.len() != size || lower.len() != size || upper.len() != size {
        return None;
    }
    if size == 1 {
        return Some(rhs);
    }
    let gamma = -diagonal[0];
    let bottom = lower[0];
    let top = upper[size - 1];
    let mut cut_diagonal = diagonal.to_vec();
    // The rank-one update adds `gamma` at the first unknown and `top·bottom/gamma` at the last
    // one, so both diagonal entries give that back before the tridiagonal solve.
    cut_diagonal[0] = diagonal[0] - gamma;
    cut_diagonal[size - 1] = diagonal[size - 1] - top * bottom / gamma;
    let mut cut_lower = lower.to_vec();
    cut_lower[0] = 0.0;
    let mut cut_upper = upper.to_vec();
    cut_upper[size - 1] = 0.0;

    let plain = solve_tridiagonal(&cut_lower, &cut_diagonal, &cut_upper, rhs)?;
    let mut correction_rhs = vec![[0.0; 3]; size];
    correction_rhs[0] = [gamma; 3];
    correction_rhs[size - 1] = [top; 3];
    let correction = solve_tridiagonal(&cut_lower, &cut_diagonal, &cut_upper, correction_rhs)?;

    let mut solution = vec![[0.0; 3]; size];
    for axis in 0..3 {
        let weight = (bottom / gamma) * correction[size - 1][axis] + correction[0][axis];
        let denominator = 1.0 + weight;
        if denominator.abs() <= f64::MIN_POSITIVE {
            return None;
        }
        let numerator = (bottom / gamma) * plain[size - 1][axis] + plain[0][axis];
        let factor = numerator / denominator;
        for index in 0..size {
            solution[index][axis] = plain[index][axis] - factor * correction[index][axis];
        }
    }
    Some(solution)
}

fn to_plane(curve: &NurbsCurve) -> Option<NurbsCurve2> {
    let control = curve
        .control
        .iter()
        .map(|point| Point2::new(point.x, point.y))
        .collect();
    NurbsCurve2::new(
        curve.degree,
        control,
        curve.weights.clone(),
        curve.knots.clone(),
    )
    .ok()
}

/// How far the fitted 3D curve, the first surface's point and the second surface's point stand
/// apart at one parameter.
fn disagreement(
    curve_3d: &NurbsCurve,
    pcurve_a: &PCurve,
    pcurve_b: &PCurve,
    a: &SurfaceDef,
    b: &SurfaceDef,
    t: f64,
) -> f64 {
    let point = curve_3d.point_at(t);
    let left = pcurve_a.point_at(t);
    let right = pcurve_b.point_at(t);
    let on_a = a.eval(left.x, left.y).point;
    let on_b = b.eval(right.x, right.y).point;
    point
        .distance(on_a)
        .max(point.distance(on_b))
        .max(on_a.distance(on_b))
}

/// The worst disagreement over the whole trace, at the trace's own parameters: the check an anchor
/// budget has to pass before its curve is reported.
fn trace_disagreement(
    curve_3d: &NurbsCurve,
    pcurve_a: &PCurve,
    pcurve_b: &PCurve,
    samples: &[Sample],
    ts: &[f64],
    a: &SurfaceDef,
    b: &SurfaceDef,
) -> f64 {
    let stride = (samples.len() / CHECK_SAMPLES).max(1);
    let mut worst: f64 = 0.0;
    for index in (0..samples.len()).step_by(stride) {
        worst = worst.max(disagreement(curve_3d, pcurve_a, pcurve_b, a, b, ts[index]));
        worst = worst.max(samples[index].point.distance(curve_3d.point_at(ts[index])));
    }
    worst.max(
        samples[samples.len() - 1]
            .point
            .distance(curve_3d.point_at(ts[samples.len() - 1])),
    )
}

/// The reported agreement, on the curve's own parameter range.
fn branch_error(
    curve_3d: &NurbsCurve,
    pcurve_a: &PCurve,
    pcurve_b: &PCurve,
    a: &SurfaceDef,
    b: &SurfaceDef,
) -> f64 {
    let mut worst: f64 = 0.0;
    for step in 0..ERROR_SAMPLES {
        let t = step as f64 / (ERROR_SAMPLES - 1) as f64;
        worst = worst.max(disagreement(curve_3d, pcurve_a, pcurve_b, a, b, t));
    }
    if worst.is_finite() {
        worst
    } else {
        f64::INFINITY
    }
}

fn fit_branch(
    trace: &Trace,
    a: &SurfaceDef,
    b: &SurfaceDef,
    tolerance: Tolerance,
) -> Result<SsiBranch, SsiError> {
    let mut points = trace.samples.clone();
    if trace.closed {
        // A closed branch is one curve: its last span runs back into its first point. The closing
        // station keeps the *parameters* the trail arrived at, not the ones it started from — on a
        // closing direction those differ by one period, and a parameter curve that jumped back
        // would tear the very seam the branch closes across.
        let first = trace.samples[0];
        let last = trace.samples[trace.samples.len() - 1];
        let closing = unwrap_against(first.params(), last.params(), a, b);
        points.push(Sample {
            point: first.point,
            ua: closing.get(U_A),
            va: closing.get(V_A),
            ub: closing.get(U_B),
            vb: closing.get(V_B),
        });
    }
    if !trace.closed && points.len() >= 3 {
        let total: f64 = points
            .windows(2)
            .map(|w| w[0].point.distance(w[1].point))
            .sum();
        let min_gap = total * 1e-7;
        if min_gap > 0.0 {
            let last = points[points.len() - 1];
            let mut filtered = Vec::with_capacity(points.len());
            filtered.push(points[0]);
            for &sample in &points[1..points.len() - 1] {
                if sample.point.distance(filtered[filtered.len() - 1].point) > min_gap {
                    filtered.push(sample);
                }
            }
            while filtered.len() > 1
                && last.point.distance(filtered[filtered.len() - 1].point) <= min_gap
            {
                filtered.pop();
            }
            filtered.push(last);
            if filtered.len() >= 3 {
                points = filtered;
            }
        }
    }
    if points.len() < 3 {
        return Err(SsiError::Fitting("a branch of fewer than three samples"));
    }
    let ts = chord_params(&points);
    let target = tolerance.linear;
    let mut fallback: Option<SsiBranch> = None;
    let mut previous = 0;
    for budget in ANCHOR_BUDGET {
        let selected = budget.clamp(2, points.len());
        if selected == previous {
            break;
        }
        previous = selected;
        let stations = stations(&points, &ts, selected);
        let Some(curve_3d) = spline_curve(&stations.curve, &stations.ts, trace.closed) else {
            continue;
        };
        let (Some(plane_a), Some(plane_b)) = (
            spline_curve(&stations.plane_a, &stations.ts, trace.closed),
            spline_curve(&stations.plane_b, &stations.ts, trace.closed),
        ) else {
            continue;
        };
        let (Some(pcurve_a), Some(pcurve_b)) = (to_plane(&plane_a), to_plane(&plane_b)) else {
            continue;
        };
        let pcurve_a = PCurve::Nurbs2(pcurve_a);
        let pcurve_b = PCurve::Nurbs2(pcurve_b);
        let measured = trace_disagreement(&curve_3d, &pcurve_a, &pcurve_b, &points, &ts, a, b)
            .max(branch_error(&curve_3d, &pcurve_a, &pcurve_b, a, b));
        let branch = SsiBranch {
            curve_3d,
            pcurve_a,
            pcurve_b,
            closed: trace.closed,
            max_error: measured,
        };
        if measured <= target {
            return Ok(branch);
        }
        fallback = Some(branch);
    }
    // A budget the geometry outran is reported with the error it has rather than dropped: the
    // caller reads `max_error` and decides, and a missing branch would be a lie about topology.
    fallback.ok_or(SsiError::Fitting(
        "a branch no cubic spline could represent",
    ))
}

// ---------------------------------------------------------------------------------------------
// A point on a bounded patch
// ---------------------------------------------------------------------------------------------

fn on_patch(surface: &SurfaceDef, domain: Domain, point: Point3, tolerance: f64) -> bool {
    surface
        .closest_point(point, Some(domain), tolerance)
        .is_some_and(|projection| projection.distance <= tolerance)
}

/// The stretch of a line inside a box, as a parameter interval, or `None` when it misses the box.
fn clip_to_box(origin: Point3, direction: Vector3, bounds: Aabb3) -> Option<(f64, f64)> {
    let mut low = f64::NEG_INFINITY;
    let mut high = f64::INFINITY;
    for axis in 0..3 {
        let start = component(Vector3::from(origin), axis);
        let along = component(direction, axis);
        let lower = component(Vector3::from(bounds.min), axis);
        let upper = component(Vector3::from(bounds.max), axis);
        if along.abs() <= f64::EPSILON {
            if start < lower || start > upper {
                return None;
            }
            continue;
        }
        let first = (lower - start) / along;
        let second = (upper - start) / along;
        low = low.max(first.min(second));
        high = high.min(first.max(second));
    }
    (low <= high && low.is_finite() && high.is_finite()).then_some((low, high))
}

/// The stretch of a line that lies inside both patches' boxes, as a parameter interval.
///
/// Each patch is clipped on its own and the two intervals are intersected. Clipping the one box that
/// holds both patches instead would name a stretch of line that neither patch carries: two faces a
/// long way apart along the line still share that one box, and the stretch between them is on
/// neither of them.
///
/// A box sampled from a curved patch misses its own extremes — the widest `x` of a quarter of a tube
/// is a vertex the grid steps over — so each is grown by the caller's margin and a fraction of its
/// own size before it is allowed to reject a line. The box only prunes; `on_patch` is the answer.
fn shared_clip(
    origin: Point3,
    direction: Vector3,
    bounds_a: Aabb3,
    bounds_b: Aabb3,
    margin: f64,
) -> Option<(f64, f64)> {
    let grown = |bounds: Aabb3| bounds.expanded(margin + 0.05 * bounds.diagonal());
    let (low_a, high_a) = clip_to_box(origin, direction, grown(bounds_a))?;
    let (low_b, high_b) = clip_to_box(origin, direction, grown(bounds_b))?;
    let low = low_a.max(low_b);
    let high = high_a.min(high_b);
    (low <= high).then_some((low, high))
}

/// Whether the tangency line carries a point of both patches.
///
/// The line is clipped to each patch's own box first and the two intervals are intersected: a line
/// that runs through the box holding *both* patches may still pass each patch by, and a touch
/// outside a patch is not an intersection. The shared stretch is then sampled on both surfaces,
/// because a box is coarser than a trim.
fn line_reaches_both(
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
    origin: Point3,
    direction: Vector3,
    tolerance: Tolerance,
) -> bool {
    let (Some(normalised), Some(bounds_a), Some(bounds_b)) = (
        direction.normalized(),
        patch_bounds(a, domain_a),
        patch_bounds(b, domain_b),
    ) else {
        return false;
    };
    let Some((low, high)) = shared_clip(origin, normalised, bounds_a, bounds_b, tolerance.linear)
    else {
        return false;
    };
    // A box is coarser than a trim, so the shared stretch is walked and the patches asked directly.
    for step in 0..=16 {
        let t = low + (high - low) * (step as f64 / 16.0);
        let point = origin + normalised * t;
        if on_patch(a, domain_a, point, tolerance.linear)
            && on_patch(b, domain_b, point, tolerance.linear)
        {
            return true;
        }
    }
    false
}

// ---------------------------------------------------------------------------------------------
// Singular tangency disambiguation (second fundamental form H = II_a - II_b)
// ---------------------------------------------------------------------------------------------

struct SurfaceD2 {
    point: Point3,
    du: Vector3,
    dv: Vector3,
    duu: Vector3,
    duv: Vector3,
    dvv: Vector3,
    normal: Vector3,
}

fn evaluate_d2(surface: &SurfaceDef, u: f64, v: f64) -> SurfaceD2 {
    match surface {
        SurfaceDef::Nurbs(nurbs) => {
            let d2 = crate::nurbs_ops::evaluate_surface_d2(nurbs, u, v);
            SurfaceD2 {
                point: d2.point,
                du: d2.du,
                dv: d2.dv,
                duu: d2.duu,
                duv: d2.duv,
                dvv: d2.dvv,
                normal: d2.normal,
            }
        }
        SurfaceDef::Plane { origin, normal } => {
            let (right, up) = CurveDef::basis(*normal);
            SurfaceD2 {
                point: *origin + right * u + up * v,
                du: right,
                dv: up,
                duu: Vector3::ZERO,
                duv: Vector3::ZERO,
                dvv: Vector3::ZERO,
                normal: normal.normalized().unwrap_or(Vector3::ZERO),
            }
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let axis = axis.normalized().unwrap_or(Vector3::ZERO);
            let (right, up) = CurveDef::basis(axis);
            let (sin, cos) = u.sin_cos();
            let radial = right * cos + up * sin;
            let du = (up * cos - right * sin) * *radius;
            let dv = axis;
            SurfaceD2 {
                point: *origin + radial * *radius + axis * v,
                du,
                dv,
                duu: radial * (-*radius),
                duv: Vector3::ZERO,
                dvv: Vector3::ZERO,
                normal: du.cross(dv).normalized().unwrap_or(Vector3::ZERO),
            }
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let axis = axis.normalized().unwrap_or(Vector3::ZERO);
            let (right, up) = CurveDef::basis(axis);
            let (sin, cos) = u.sin_cos();
            let radial = right * cos + up * sin;
            let tangent = up * cos - right * sin;
            let du = tangent * (*slope * v);
            let dv = axis + radial * *slope;
            SurfaceD2 {
                point: *apex + axis * v + radial * (*slope * v),
                du,
                dv,
                duu: radial * (-*slope * v),
                duv: tangent * *slope,
                dvv: Vector3::ZERO,
                normal: du.cross(dv).normalized().unwrap_or(Vector3::ZERO),
            }
        }
        SurfaceDef::Sphere { centre, radius } => {
            let (sin_u, cos_u) = u.sin_cos();
            let (sin_v, cos_v) = v.sin_cos();
            let radial = Vector3::new(cos_v * cos_u, cos_v * sin_u, sin_v);
            let du = Vector3::new(-sin_u, cos_u, 0.0) * (*radius * cos_v);
            let dv = Vector3::new(-sin_v * cos_u, -sin_v * sin_u, cos_v) * *radius;
            SurfaceD2 {
                point: *centre + radial * *radius,
                du,
                dv,
                duu: Vector3::new(-cos_u, -sin_u, 0.0) * (*radius * cos_v),
                duv: Vector3::new(sin_u * sin_v, -cos_u * sin_v, 0.0) * *radius,
                dvv: radial * (-*radius),
                normal: du.cross(dv).normalized().unwrap_or(Vector3::ZERO),
            }
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            let axis = axis.normalized().unwrap_or(Vector3::ZERO);
            let (right, up) = CurveDef::basis(axis);
            let (sin_u, cos_u) = u.sin_cos();
            let (sin_v, cos_v) = v.sin_cos();
            let radial = right * cos_u + up * sin_u;
            let tangent = up * cos_u - right * sin_u;
            let ring = *major_radius + *minor_radius * cos_v;
            let du = tangent * ring;
            let dv = (axis * cos_v - radial * sin_v) * *minor_radius;
            SurfaceD2 {
                point: *centre + radial * ring + axis * (*minor_radius * sin_v),
                du,
                dv,
                duu: radial * (-ring),
                duv: tangent * (-*minor_radius * sin_v),
                dvv: (axis * sin_v + radial * cos_v) * (-*minor_radius),
                normal: du.cross(dv).normalized().unwrap_or(Vector3::ZERO),
            }
        }
        SurfaceDef::Extrusion { .. }
        | SurfaceDef::Revolution { .. }
        | SurfaceDef::Offset { .. } => {
            let h = 1e-5;
            let c = surface.eval(u, v);
            let up = surface.eval(u + h, v);
            let um = surface.eval(u - h, v);
            let vp = surface.eval(u, v + h);
            let vm = surface.eval(u, v - h);
            let inv2h = 0.5 / h;
            SurfaceD2 {
                point: c.point,
                du: c.du,
                dv: c.dv,
                duu: (up.du - um.du) * inv2h,
                duv: (up.dv - um.dv) * inv2h,
                dvv: (vp.dv - vm.dv) * inv2h,
                normal: c.normal,
            }
        }
    }
}

enum TangencyKind {
    Elliptic { point: Point3, normal: Vector3 },
    Hyperbolic { directions: [Vector3; 2] },
    Parabolic { point: Point3, direction: Vector3 },
}

/// Second fundamental form of `d2` expressed in the orthonormal tangent basis `(e1, e2)` with
/// respect to the shared reference normal `ref_normal`.
fn second_fundamental_in_basis(
    d2: &SurfaceD2,
    e1: Vector3,
    e2: Vector3,
    ref_normal: Vector3,
) -> [[f64; 2]; 2] {
    let l = d2.duu.dot(ref_normal);
    let m = d2.duv.dot(ref_normal);
    let n = d2.dvv.dot(ref_normal);
    let (a1, b1) = surface_rates(d2.du, d2.dv, e1);
    let (a2, b2) = surface_rates(d2.du, d2.dv, e2);
    let h11 = l * a1 * a1 + 2.0 * m * a1 * b1 + n * b1 * b1;
    let h22 = l * a2 * a2 + 2.0 * m * a2 * b2 + n * b2 * b2;
    let h12 = l * a1 * a2 + m * (a1 * b2 + a2 * b1) + n * b1 * b2;
    [[h11, h12], [h12, h22]]
}

fn classify_tangent_point(
    a: &SurfaceDef,
    b: &SurfaceDef,
    params: Params,
    tolerance: Tolerance,
) -> Option<TangencyKind> {
    classify_tangent_point_with_ang(a, b, params, tolerance.angular.max(1e-5))
}

fn classify_tangent_point_with_ang(
    a: &SurfaceDef,
    b: &SurfaceDef,
    params: Params,
    ang_tol: f64,
) -> Option<TangencyKind> {
    let da = evaluate_d2(a, params.get(U_A), params.get(V_A));
    let db = evaluate_d2(b, params.get(U_B), params.get(V_B));
    let na = da.normal.normalized()?;
    let nb = db.normal.normalized()?;
    if na.cross(nb).length() > ang_tol {
        return None;
    }
    let (e1, e2) = CurveDef::basis(na);
    let ii_a = second_fundamental_in_basis(&da, e1, e2, na);
    let ii_b = second_fundamental_in_basis(&db, e1, e2, na);
    let h11 = ii_a[0][0] - ii_b[0][0];
    let h12 = ii_a[0][1] - ii_b[0][1];
    let h22 = ii_a[1][1] - ii_b[1][1];

    let norm_a = ii_a[0][0].abs() + ii_a[1][1].abs() + 2.0 * ii_a[0][1].abs();
    let norm_b = ii_b[0][0].abs() + ii_b[1][1].abs() + 2.0 * ii_b[0][1].abs();
    let eps = 1e-8 * (norm_a + norm_b + 1.0);

    let trace = h11 + h22;
    let diff = h11 - h22;
    let disc = (diff * diff + 4.0 * h12 * h12).max(0.0).sqrt();
    let l1 = 0.5 * (trace + disc);
    let l2 = 0.5 * (trace - disc);

    // Eigenvector for l1:
    let (ux, uy) = if h12.abs() > 1e-15 * (diff.abs() + 1.0) {
        let (vx, vy) = if h11 >= h22 {
            (l1 - h22, h12)
        } else {
            (h12, l1 - h11)
        };
        let len = vx.hypot(vy);
        (vx / len, vy / len)
    } else if h11 >= h22 {
        (1.0, 0.0)
    } else {
        (0.0, 1.0)
    };
    let u1 = (e1 * ux + e2 * uy).normalized()?;
    let u2 = (e1 * (-uy) + e2 * ux).normalized()?;

    if l1 * l2 < -(eps * eps) {
        // Hyperbolic X-junction: l1 > 0 > l2, solve l1*c1^2 + l2*c2^2 = 0.
        let c1 = (-l2).max(0.0).sqrt();
        let c2 = l1.max(0.0).sqrt();
        let v_plus = (u1 * c1 + u2 * c2).normalized()?;
        let v_minus = (u1 * c1 - u2 * c2).normalized()?;
        Some(TangencyKind::Hyperbolic {
            directions: [v_plus, v_minus],
        })
    } else if l1 * l2 > eps * eps {
        Some(TangencyKind::Elliptic {
            point: da.point,
            normal: na,
        })
    } else {
        // Parabolic: direction along the near-zero eigenvalue.
        let dir = if l1.abs() <= l2.abs() { u1 } else { u2 };
        Some(TangencyKind::Parabolic {
            point: da.point,
            direction: dir,
        })
    }
}

fn disambiguate_crossing_tangent(
    a: &SurfaceDef,
    b: &SurfaceDef,
    params: Params,
    last_tangent: Vector3,
    tolerance: Tolerance,
) -> Option<Vector3> {
    let TangencyKind::Hyperbolic {
        directions: [v_plus, v_minus],
    } = classify_tangent_point(a, b, params, tolerance)?
    else {
        return None;
    };
    let candidates = [v_plus, v_plus * -1.0, v_minus, v_minus * -1.0];
    candidates
        .into_iter()
        .max_by(|left, right| left.dot(last_tangent).total_cmp(&right.dot(last_tangent)))
}

fn tangent_loop_center(
    a: &SurfaceDef,
    b: &SurfaceDef,
    trace: &Trace,
    tolerance: Tolerance,
) -> Option<TangencyKind> {
    let ang_tol = tolerance.angular.max(1e-3);
    let dist_tol = tolerance.linear * 10.0;
    for s in [&trace.samples[0], &trace.samples[trace.samples.len() / 2]] {
        let da = evaluate_d2(a, s.ua, s.va);
        let db = evaluate_d2(b, s.ub, s.vb);
        if da.point.distance(db.point) > dist_tol {
            return None;
        }
        let na = da.normal.normalized()?;
        let nb = db.normal.normalized()?;
        if na.cross(nb).length() > ang_tol {
            return None;
        }
    }
    let n = trace.samples.len() as f64;
    let mut sum = [0.0; 4];
    for s in &trace.samples {
        sum[0] += s.ua;
        sum[1] += s.va;
        sum[2] += s.ub;
        sum[3] += s.vb;
    }
    let center = Params([sum[0] / n, sum[1] / n, sum[2] / n, sum[3] / n]);
    let da = evaluate_d2(a, center.get(U_A), center.get(V_A));
    let db = evaluate_d2(b, center.get(U_B), center.get(V_B));
    if da.point.distance(db.point) > tolerance.linear * 100.0 {
        return None;
    }
    match classify_tangent_point_with_ang(a, b, center, ang_tol) {
        Some(kind @ (TangencyKind::Elliptic { .. } | TangencyKind::Parabolic { .. })) => Some(kind),
        _ => None,
    }
}

fn parabolic_line_trace(
    a: &SurfaceDef,
    b: &SurfaceDef,
    trace: &Trace,
    tolerance: Tolerance,
) -> Option<TangencyKind> {
    let ang_tol = tolerance.angular.max(1e-3);
    let dist_tol = tolerance.linear * 10.0;
    for s in [
        &trace.samples[0],
        &trace.samples[trace.samples.len() / 2],
        &trace.samples[trace.samples.len() - 1],
    ] {
        let da = evaluate_d2(a, s.ua, s.va);
        let db = evaluate_d2(b, s.ub, s.vb);
        if da.point.distance(db.point) > dist_tol {
            return None;
        }
        let na = da.normal.normalized()?;
        let nb = db.normal.normalized()?;
        if na.cross(nb).length() > ang_tol {
            return None;
        }
    }
    let mid = trace.samples[trace.samples.len() / 2];
    let params = mid.params();
    match classify_tangent_point_with_ang(a, b, params, ang_tol) {
        Some(kind @ TangencyKind::Parabolic { .. }) => Some(kind),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn tube(scale: f64) -> SurfaceDef {
        SurfaceDef::Cylinder {
            origin: Point3::new(0.0, 0.0, 0.0),
            axis: Vector3::new(0.0, 0.0, 1.0),
            radius: scale,
        }
    }

    fn cross_section(_scale: f64) -> SurfaceDef {
        SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 0.0, 1.0),
        }
    }

    #[test]
    fn a_plane_crossing_a_tube_is_one_closed_branch_at_every_scale() {
        for scale in [1.0, 1.0e3] {
            let tolerance = Tolerance::for_scale(scale);
            let tube_domain = Domain::new(0.0, TAU, -2.0 * scale, 2.0 * scale);
            let plane_domain = Domain::new(-2.0 * scale, 2.0 * scale, -2.0 * scale, 2.0 * scale);
            let outcome = intersect_surfaces(
                &tube(scale),
                tube_domain,
                &cross_section(scale),
                plane_domain,
                tolerance,
            )
            .expect("the pair is well formed");
            let SsiOutcome::Transverse { branches } = outcome else {
                panic!("a crossing pair is transverse, got {outcome:?}");
            };
            assert_eq!(branches.len(), 1, "one branch at scale {scale}");
            let branch = &branches[0];
            assert!(branch.closed, "a plane round a tube closes");
            for step in 0..=32 {
                let t = step as f64 / 32.0;
                let point = branch.curve_3d.point_at(t);
                let on_a = tube(scale)
                    .eval(branch.pcurve_a.point_at(t).x, branch.pcurve_a.point_at(t).y)
                    .point;
                let on_b = cross_section(scale)
                    .eval(branch.pcurve_b.point_at(t).x, branch.pcurve_b.point_at(t).y)
                    .point;
                assert!(
                    on_a.distance(point) <= 1e-6 * scale,
                    "on the tube: {:e}",
                    on_a.distance(point)
                );
                assert!(
                    on_b.distance(point) <= 1e-6 * scale,
                    "on the plane: {:e}",
                    on_b.distance(point)
                );
                assert!(
                    on_a.distance(on_b) <= tolerance.linear,
                    "the parameter curves agree: {:e}",
                    on_a.distance(on_b)
                );
                assert!(point.z.abs() <= 1e-6 * scale, "on the plane's origin");
            }
        }
    }

    #[test]
    fn two_crossing_planes_meet_in_one_segment_that_ends_on_both_trims() {
        let horizontal = cross_section(1.0);
        let vertical = SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(1.0, 0.0, 0.0),
        };
        let domain = Domain::new(-1.0, 1.0, -1.0, 1.0);
        let outcome = intersect_surfaces(
            &horizontal,
            domain,
            &vertical,
            domain,
            Tolerance::for_scale(1.0),
        )
        .expect("the pair is well formed");
        let SsiOutcome::Transverse { branches } = outcome else {
            panic!("two crossing planes are transverse, got {outcome:?}");
        };
        assert_eq!(branches.len(), 1, "one segment");

        let branch = &branches[0];
        assert!(!branch.closed);
        let start = branch.curve_3d.point_at(0.0);
        let end = branch.curve_3d.point_at(1.0);
        for point in [start, end] {
            assert!(point.x.abs() <= 1e-6, "on both planes: {point:?}");
            assert!(point.z.abs() <= 1e-6, "on both planes: {point:?}");
            assert!(
                (point.y.abs() - 1.0).abs() <= 1e-6,
                "the segment reaches the trim: {point:?}"
            );
        }
        assert!(start.y * end.y < 0.0, "the ends are opposite");
        assert!(
            branch.max_error <= 1e-4,
            "the fit reports its own error: {:e}",
            branch.max_error
        );
    }

    /// The pieces of the march whose rule is a statement about numbers rather than about a surface:
    /// each has a case that passes and a case that fails, so the check is the rule and not the call.
    #[test]
    fn the_rules_a_march_is_built_from_hold_and_refuse() {
        // `fastest` compares how far each parameter carries the point, not how large the number is.
        // A radian of a unit tube moves a millimetre; a millimetre of it moves a millimetre. Without
        // the scale, `v` wins by a thousandfold and holds a parameter that barely moves.
        let rates = [1.0e-3, 1.0, 1.0e-3, 1.0];
        assert_eq!(fastest(&rates, [1000.0, 1.0, 1000.0, 1.0]), U_A);
        assert_eq!(fastest(&rates, [1.0, 1000.0, 1.0, 1000.0]), V_A);

        // A fold puts a wrapping parameter at its stated representative nearest the middle, so a
        // value just below a partial arc's lower trim stays just below it.
        let arc = Limits {
            low: 0.5,
            high: 2.0,
            period: Some(TAU),
        };
        assert!((fold(0.5, arc) - 0.5).abs() <= f64::EPSILON);
        assert!((fold(2.0, arc) - 2.0).abs() <= f64::EPSILON);
        // A near miss stays the near miss it is, by less than half a period from the middle, so
        // clamping it afterwards lands on the trim the walk actually crossed.
        assert!((fold(0.4, arc) - 0.4).abs() <= f64::EPSILON);
        assert!((fold(2.1, arc) - 2.1).abs() <= f64::EPSILON);
        assert!(fold(0.4, arc).clamp(0.5, 2.0) == 0.5);
        // A value more than half a period away belongs to another turn, and folds back into the
        // range: `0.5 - 5` is `1.783`, which is on the arc.
        let far = fold(0.5 - 5.0, arc);
        assert!(far > 0.5 && far < 2.0, "folded to {far}");
        assert!((far - (0.5 - 5.0 + TAU)).abs() <= 1e-12);
        // A whole turn keeps both of its ends: the seam is the same parameter either way.
        let whole = Limits {
            low: 0.0,
            high: TAU,
            period: Some(TAU),
        };
        assert!((fold(0.0, whole) - 0.0).abs() <= f64::EPSILON);
        assert!((fold(TAU, whole) - TAU).abs() <= f64::EPSILON);

        // A line is clipped to each box on its own, so two boxes far apart along it share nothing.
        let origin = Point3::new(1.0, 0.0, 0.0);
        let along = Vector3::new(0.0, 0.0, 1.0);
        let near = Aabb3::new(Point3::new(0.0, -1.0, -2.0), Point3::new(2.0, 1.0, 2.0));
        let far = Aabb3::new(Point3::new(0.0, -1.0, 10.0), Point3::new(2.0, 1.0, 14.0));
        // Each box is grown by a fraction of its own size, so the stretch brackets the box's own
        // extent and never reaches a box that starts a whole box away.
        let Some((low, high)) = shared_clip(origin, along, near, near, 0.0) else {
            panic!("a line through both boxes is inside both");
        };
        assert!((-3.0..=-2.0).contains(&low), "low {low}");
        assert!((2.0..=3.0).contains(&high), "high {high}");
        assert_eq!(shared_clip(origin, along, near, far, 0.0), None);
        assert_eq!(shared_clip(origin, along, near, far, 1.0), None);

        // The gate that decides a boundary stop measures the gap in *space*, not in parameter
        // units: a radian of a unit tube is a millimetre, and a tube's `v` may be a millimetre too.
        // These are `advance`'s own two numbers: `gap * |∂S/∂p|` against twice the step.
        let gap_reaches = |gap: f64, length: f64, reach: f64| gap * length <= 2.0 * reach;
        assert!(gap_reaches(0.001, 1.0, 0.01));
        assert!(!gap_reaches(1.0, 1.0, 0.01));
        assert!(!gap_reaches(0.001, 1000.0, 0.01));

        // A closing sample that has stepped over the start is not kept, and one that has not is.
        let start = Point3::new(0.0, 0.0, 0.0);
        let heading = Some(Vector3::new(1.0, 0.0, 0.0));
        assert!(overshot(
            start,
            Point3::new(0.2, 0.0, 0.0),
            heading,
            1.0,
            0.5
        ));
        assert!(!overshot(
            start,
            Point3::new(-0.4, 0.0, 0.0),
            heading,
            1.0,
            0.05
        ));
        assert!(overshot(
            start,
            Point3::new(-0.04, 0.0, 0.0),
            heading,
            1.0,
            0.5
        ));
        // Walking the other way, the same two samples swap over.
        assert!(!overshot(
            start,
            Point3::new(0.2, 0.0, 0.0),
            heading,
            -1.0,
            0.05
        ));
    }

    #[test]
    fn the_analytic_relation_answers_before_any_march() {
        let tolerance = Tolerance::for_scale(1.0);
        let wide = Domain::new(0.0, TAU, -2.0, 2.0);
        let plane_wide = Domain::new(-2.0, 2.0, -2.0, 2.0);

        let parallel = intersect_surfaces(
            &cross_section(1.0),
            plane_wide,
            &SurfaceDef::Plane {
                origin: Point3::new(0.0, 0.0, 1.0),
                normal: Vector3::new(0.0, 0.0, 1.0),
            },
            plane_wide,
            tolerance,
        )
        .expect("a well-formed pair");
        assert_eq!(parallel, SsiOutcome::Disjoint);

        let same = intersect_surfaces(
            &cross_section(1.0),
            plane_wide,
            &cross_section(1.0),
            plane_wide,
            tolerance,
        )
        .expect("a well-formed pair");
        assert_eq!(same, SsiOutcome::Coincident { same_sense: true });

        let touching = SurfaceDef::Plane {
            origin: Point3::new(1.0, 0.0, 0.0),
            normal: Vector3::new(1.0, 0.0, 0.0),
        };
        let outcome =
            intersect_surfaces(&tube(1.0), wide, &touching, plane_wide, tolerance).expect("pair");
        let SsiOutcome::TangentLine { direction, .. } = outcome else {
            panic!("a plane along a tube's generator is a tangency line, got {outcome:?}");
        };
        assert!(direction.normalized().is_some());

        // The same tangency, with the tube's patch nowhere near the touching generator.
        let elsewhere = Domain::new(0.0, TAU, 10.0, 12.0);
        let outcome = intersect_surfaces(&tube(1.0), elsewhere, &touching, plane_wide, tolerance)
            .expect("pair");
        assert_eq!(outcome, SsiOutcome::Disjoint);
    }

    #[test]
    fn a_bad_tolerance_or_domain_is_refused_by_name() {
        let plane = cross_section(1.0);
        let domain = Domain::new(-1.0, 1.0, -1.0, 1.0);
        let mut tolerance = Tolerance::for_scale(1.0);
        tolerance.linear = 0.0;
        assert_eq!(
            intersect_surfaces(&plane, domain, &plane, domain, tolerance),
            Err(SsiError::InvalidTolerance)
        );
        assert_eq!(
            intersect_surfaces(
                &plane,
                Domain::new(1.0, -1.0, -1.0, 1.0),
                &plane,
                domain,
                Tolerance::for_scale(1.0)
            ),
            Err(SsiError::InvalidDomain)
        );
    }
}

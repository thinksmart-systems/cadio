//! Whether two bodies occupy the same space, and how much of it.
//!
//! [`exact_interference`] runs a three-stage exact B-Rep pipeline:
//! 1. Broad-phase: per-face [`Aabb3`] + [`Bvh`] and [`crate::gap::bodies_gap`] (`distance > tol.linear()`
//!    means no interference).
//! 2. Exact boolean: [`crate::fuse::general_fuse`] with [`BooleanOperation::Intersection`] and
//!    analytic [`crate::mass::try_volume`] (touching-only `vol <= tol.linear()^3` returns `None`).
//! 3. Fallback: if `general_fuse` refuses a degenerate/singular pair and interior point sampling
//!    via [`crate::classify::classify_point`] detects genuine overlap, fall back to high-resolution
//!    ray-grid estimation (`fallback_used: true`). Refuse if the grid misses a witnessed overlap.

use cadio_model::{Body, BodyKind, Point3, Tolerance};

use crate::capability::{BooleanOperation, Capability};
use crate::classify::{PointClassifier, PointLocation, sample_interior_point};
use crate::error::KernelError;
use crate::fuse::general_fuse;
use crate::gap::bodies_within_tolerance_indexed;
use crate::mass::try_volume;
#[allow(unused_imports)]
use crate::spatial::{Aabb3, Bvh};

mod broad_phase;
mod mesh_index;
mod sampled;

pub(crate) use broad_phase::IndexedBody;
use broad_phase::{aabb_contains, broad_phase_all_pairs, warm_body_bounds};
#[cfg(test)]
use mesh_index::crosses;
#[allow(unused_imports)]
pub(crate) use mesh_index::{RayGrid, TriangleBvh};
pub use sampled::{Prepared, interference_between, interference_with};

/// Exact B-Rep interference result, or a stated ray-grid fallback when the boolean refuses.
#[derive(Clone, Debug, PartialEq)]
pub struct ExactHit {
    /// Shared volume in the document's unit cubed.
    pub overlap_volume: f64,
    /// The exact intersection solid when produced by [`general_fuse`], or `None` on fallback.
    pub shared_body: Option<Body>,
    /// `true` when [`general_fuse`] refused and the ray-grid fallback produced the estimate.
    pub fallback_used: bool,
    /// Grid spacing used when `fallback_used` is `true`, otherwise `None`.
    pub resolution: Option<f64>,
}

/// How much of the overlap a pair shares, and the resolution it was measured at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// An estimate of the shared volume, in the document's unit cubed.
    pub overlap: f64,
    /// The grid spacing the estimate came from: the measurement's resolution.
    pub resolution: f64,
    /// Points of the sample that lie inside both bodies.
    pub samples: usize,
}

/// Resolution used for Stage 3 ray-grid fallback when `general_fuse` refuses a singular pair.
const FALLBACK_STEPS: usize = 64;

/// Grid samples per axis used in Stage 3 to detect genuine interior overlap.
const OVERLAP_PROBE_STEPS: usize = 8;

/// Exact B-Rep interference between two bodies.
///
/// Runs AABB/BVH + [`crate::gap::bodies_gap`] broad-phase, exact [`general_fuse`] intersection +
/// [`try_volume`], and falls back to 64³ ray-grid estimation only when `general_fuse`
/// refuses a singular pair that [`crate::classify::classify_point`] confirms has genuine interior overlap.
pub fn exact_interference(
    a: &Body,
    b: &Body,
    tolerance: Tolerance,
) -> Result<Option<ExactHit>, KernelError> {
    Ok(
        exact_interference_inner(&IndexedBody::new(a), &IndexedBody::new(b), tolerance)?
            .map(|(exact, _)| exact),
    )
}

/// Measure each unordered pair in input order using a body-level BVH broad-phase and parallel
/// narrow-phase evaluation. A refusal belongs to its pair.
pub fn exact_interferences<'a>(
    bodies: impl IntoIterator<Item = &'a Body>,
    tolerance: Tolerance,
) -> impl Iterator<Item = (usize, usize, Result<Option<ExactHit>, KernelError>)> + 'a {
    let bodies: Vec<_> = bodies.into_iter().map(IndexedBody::new).collect();
    let count = bodies.len();
    let candidates = broad_phase_all_pairs(&bodies, tolerance);
    let mut evaluated: std::collections::BTreeMap<
        (usize, usize),
        Result<Option<ExactHit>, KernelError>,
    > = eval_candidate_pairs(&bodies, &candidates, tolerance)
        .into_iter()
        .map(|(i, j, res)| ((i, j), res))
        .collect();
    (0..count)
        .flat_map(move |i| (i + 1..count).map(move |j| (i, j)))
        .map(move |(i, j)| {
            let hit = evaluated.remove(&(i, j)).unwrap_or(Ok(None));
            (i, j, hit)
        })
}

/// Evaluate all unordered pairs of `bodies` using a body-level [`Bvh`] broad-phase and parallel
/// narrow-phase, returning only candidate pairs that produced a hit or error, in deterministic
/// ascending `(i, j)` order.
pub fn exact_interference_all_pairs<'a>(
    bodies: impl IntoIterator<Item = &'a Body>,
    tolerance: Tolerance,
) -> Vec<(usize, usize, Result<ExactHit, KernelError>)> {
    let bodies: Vec<_> = bodies.into_iter().map(IndexedBody::new).collect();
    if bodies.len() < 2 {
        return Vec::new();
    }
    let candidates = broad_phase_all_pairs(&bodies, tolerance);
    eval_candidate_pairs(&bodies, &candidates, tolerance)
        .into_iter()
        .filter_map(|(i, j, res)| match res {
            Ok(Some(hit)) => Some((i, j, Ok(hit))),
            Ok(None) => None,
            Err(err) => Some((i, j, Err(err))),
        })
        .collect()
}

/// Measure an explicit list of `(i, j)` index pairs into `bodies`, reusing each body's
/// face BVH and separating-plane hull across all pairs.
///
/// Pre-filters pairs with body-level AABB broad-phase, evaluates surviving pairs in parallel
/// across available CPU cores, and restores the original pair order for deterministic output.
pub fn exact_interference_selected_pairs<'a>(
    bodies: impl IntoIterator<Item = &'a Body>,
    pairs: Vec<(usize, usize)>,
    tolerance: Tolerance,
) -> impl Iterator<Item = (usize, usize, Result<Option<ExactHit>, KernelError>)> + 'a {
    let bodies: Vec<_> = bodies.into_iter().map(IndexedBody::new).collect();
    if pairs.len() <= 1 {
        let results: Vec<_> = pairs
            .into_iter()
            .map(|(i, j)| {
                let hit = exact_interference_inner(&bodies[i], &bodies[j], tolerance);
                (i, j, hit.map(|hit| hit.map(|(exact, _)| exact)))
            })
            .collect();
        return results.into_iter();
    }

    let referenced: Vec<usize> = {
        let mut seen = vec![false; bodies.len()];
        let mut out = Vec::new();
        for &(i, j) in &pairs {
            if let Some(slot) = seen.get_mut(i)
                && !*slot
            {
                *slot = true;
                out.push(i);
            }
            if let Some(slot) = seen.get_mut(j)
                && !*slot
            {
                *slot = true;
                out.push(j);
            }
        }
        out
    };
    warm_body_bounds(&bodies, &referenced, tolerance);

    let tol = tolerance.linear();
    let valid_tol = tol.is_finite()
        && tol > 0.0
        && tolerance.angular().is_finite()
        && tolerance.angular() > 0.0;

    let mut active_indices = Vec::new();
    let mut active_pairs = Vec::new();
    for (idx, &(i, j)) in pairs.iter().enumerate() {
        let keep = !valid_tol
            || match (bodies[i].bounds(tolerance), bodies[j].bounds(tolerance)) {
                (Some((box_a, _)), Some((box_b, _))) => box_a.expanded(tol).intersects(box_b),
                _ => true,
            };
        if keep {
            active_indices.push(idx);
            active_pairs.push((i, j));
        }
    }

    let evaluated = eval_candidate_pairs(&bodies, &active_pairs, tolerance);
    let mut results: Vec<(usize, usize, Result<Option<ExactHit>, KernelError>)> =
        pairs.into_iter().map(|(i, j)| (i, j, Ok(None))).collect();
    for (orig_idx, (_, _, hit)) in active_indices.into_iter().zip(evaluated) {
        results[orig_idx].2 = hit;
    }
    results.into_iter()
}

fn eval_candidate_pairs(
    bodies: &[IndexedBody<'_>],
    pairs: &[(usize, usize)],
    tolerance: Tolerance,
) -> Vec<(usize, usize, Result<Option<ExactHit>, KernelError>)> {
    if pairs.is_empty() {
        return Vec::new();
    }
    #[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
    {
        let worker_count = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(pairs.len());
        if worker_count > 1 {
            let cursor = std::sync::atomic::AtomicUsize::new(0);
            let cursor_ref = &cursor;
            let mut indexed_results = Vec::with_capacity(pairs.len());
            std::thread::scope(|s| {
                let mut handles = Vec::with_capacity(worker_count);
                for _ in 0..worker_count {
                    handles.push(s.spawn(move || {
                        let mut local = Vec::new();
                        loop {
                            let idx = cursor_ref.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            if idx >= pairs.len() {
                                break;
                            }
                            let (i, j) = pairs[idx];
                            let hit = exact_interference_inner(&bodies[i], &bodies[j], tolerance)
                                .map(|hit| hit.map(|(exact, _)| exact));
                            local.push((idx, i, j, hit));
                        }
                        local
                    }));
                }
                for handle in handles {
                    if let Ok(local) = handle.join() {
                        indexed_results.extend(local);
                    }
                }
            });
            indexed_results.sort_unstable_by_key(|(idx, _, _, _)| *idx);
            return indexed_results
                .into_iter()
                .map(|(_, i, j, hit)| (i, j, hit))
                .collect();
        }
    }
    pairs
        .iter()
        .map(|&(i, j)| {
            let hit = exact_interference_inner(&bodies[i], &bodies[j], tolerance)
                .map(|hit| hit.map(|(exact, _)| exact));
            (i, j, hit)
        })
        .collect()
}

pub(crate) fn exact_interference_indexed(
    a: &IndexedBody<'_>,
    b: &IndexedBody<'_>,
    tolerance: Tolerance,
) -> Result<Option<ExactHit>, KernelError> {
    Ok(exact_interference_inner(a, b, tolerance)?.map(|(exact, _)| exact))
}

fn exact_interference_inner(
    a: &IndexedBody<'_>,
    b: &IndexedBody<'_>,
    tolerance: Tolerance,
) -> Result<Option<(ExactHit, Option<Hit>)>, KernelError> {
    if !(tolerance.linear().is_finite()
        && tolerance.linear() > 0.0
        && tolerance.angular().is_finite()
        && tolerance.angular() > 0.0)
    {
        return Err(KernelError::unsupported(
            Capability::Boolean(BooleanOperation::Intersection),
            "the tolerance is not a positive finite distance",
        ));
    }

    // Stage 1: AABB + BVH broad-phase + exact surface gap.
    let (Some((box_a, bvh_a)), Some((box_b, bvh_b))) = (a.bounds(tolerance), b.bounds(tolerance))
    else {
        return Err(KernelError::Degenerate {
            what: "a body with no faces has no interference with another",
        });
    };

    let (indexed_a, indexed_b) = (a, b);
    let (a, b) = (indexed_a.body, indexed_b.body);
    if !box_a.expanded(tolerance.linear()).intersects(box_b) {
        return Ok(None);
    }
    if bvh_a.overlap_pairs(bvh_b).is_empty()
        && !aabb_contains(box_a, box_b, tolerance.linear())
        && !aabb_contains(box_b, box_a, tolerance.linear())
    {
        return Ok(None);
    }
    // Tight separating-plane broad-phase: eliminates tilted non-overlapping pairs and flush
    // mating faces (zero 3D overlap volume) in microseconds without running exact surface gap
    // or full B-Rep boolean intersection.
    if let (Some(hull_a), Some(hull_b)) = (indexed_a.hull(), indexed_b.hull())
        && hull_a.separated_from(hull_b, tolerance.linear())
    {
        return Ok(None);
    }

    if !bodies_within_tolerance_indexed(
        indexed_a.gap_faces(tolerance),
        indexed_b.gap_faces(tolerance),
        tolerance,
    )? {
        return Ok(None);
    }

    // Stage 2: Exact B-Rep intersection and analytic volume.
    let vol_threshold = tolerance.linear().powi(3);
    match general_fuse(a, b, BooleanOperation::Intersection, tolerance) {
        Ok(res) => {
            if res.body.shells.is_empty() || res.body.shells.iter().all(|s| s.faces.is_empty()) {
                return Ok(None);
            }
            let vol = try_volume(&res.body)?;
            if !vol.is_finite() || vol < 0.0 {
                return Err(KernelError::unsupported(
                    Capability::Boolean(BooleanOperation::Intersection),
                    "the intersection has no valid volume",
                ));
            }
            if vol > vol_threshold {
                Ok(Some((
                    ExactHit {
                        overlap_volume: vol,
                        shared_body: Some(res.body),
                        fallback_used: false,
                        resolution: None,
                    },
                    None,
                )))
            } else {
                Ok(None)
            }
        }
        Err(_) => {
            // Stage 3: Only fall back when interior point sampling detects genuine overlap.
            if !has_interior_overlap(a, b, *box_a, *box_b, tolerance) {
                return Ok(None);
            }
            // A grid can miss a thin region. Its estimate cannot undo an interior witness.
            let hit = interference_with(a, b, tolerance, FALLBACK_STEPS)?
                .filter(|hit| hit.overlap.is_finite() && hit.overlap > vol_threshold)
                .ok_or_else(|| {
                    KernelError::unsupported(
                        Capability::Boolean(BooleanOperation::Intersection),
                        "interior overlap detected but its volume could not be measured",
                    )
                })?;
            Ok(Some((
                ExactHit {
                    overlap_volume: hit.overlap,
                    shared_body: None,
                    fallback_used: true,
                    resolution: Some(hit.resolution),
                },
                Some(hit),
            )))
        }
    }
}

fn has_interior_overlap(
    a: &Body,
    b: &Body,
    box_a: Aabb3,
    box_b: Aabb3,
    tolerance: Tolerance,
) -> bool {
    if a.kind != BodyKind::Solid || b.kind != BodyKind::Solid {
        return false;
    }

    let left = PointClassifier::new(a, tolerance);
    let right = PointClassifier::new(b, tolerance);
    // Any face interior point of one solid strictly inside the other proves shared interior.
    for (body, other) in [(a, &right), (b, &left)] {
        for face in body.shells.iter().flat_map(|s| &s.faces) {
            if let Some((point, _)) = sample_interior_point(body, face, tolerance)
                && matches!(other.classify(point), Ok(PointLocation::Inside))
            {
                return true;
            }
        }
    }

    // Probe the shared bounding box in case faces are coincident/crossing without face centers inside.
    let low = [
        box_a.min.x.max(box_b.min.x),
        box_a.min.y.max(box_b.min.y),
        box_a.min.z.max(box_b.min.z),
    ];
    let high = [
        box_a.max.x.min(box_b.max.x),
        box_a.max.y.min(box_b.max.y),
        box_a.max.z.min(box_b.max.z),
    ];
    if (0..3).any(|axis| low[axis] >= high[axis]) {
        return false;
    }

    let steps = OVERLAP_PROBE_STEPS;
    for i in 0..steps {
        let x = low[0] + (i as f64 + 0.5) * (high[0] - low[0]) / steps as f64;
        for j in 0..steps {
            let y = low[1] + (j as f64 + 0.5) * (high[1] - low[1]) / steps as f64;
            for k in 0..steps {
                let z = low[2] + (k as f64 + 0.5) * (high[2] - low[2]) / steps as f64;
                let point = Point3::new(x, y, z);
                if matches!(left.classify(point), Ok(PointLocation::Inside))
                    && matches!(right.classify(point), Ok(PointLocation::Inside))
                {
                    return true;
                }
            }
        }
    }
    false
}

/// The shared volume of two bodies, or `None` when they keep their own space.
///
/// Routes through [`exact_interference`] (B-Rep intersection + analytic volume), falling back to
/// the ray-grid estimate only when `general_fuse` refuses a singular pair with genuine overlap.
pub fn interference(a: &Body, b: &Body, tolerance: Tolerance) -> Result<Option<Hit>, KernelError> {
    Ok(
        exact_interference_inner(&IndexedBody::new(a), &IndexedBody::new(b), tolerance)?.map(
            |(exact, fallback_hit)| {
                if let Some(hit) = fallback_hit {
                    hit
                } else {
                    Hit {
                        overlap: exact.overlap_volume,
                        resolution: tolerance.linear(),
                        samples: 1,
                    }
                }
            },
        ),
    )
}

#[cfg(test)]
mod tests;

//! How much material two versions of a body gained and lost.
//!
//! The exact answer is a pair of boolean differences. Where fusion cannot establish
//! one of the two regions, the unknown volume is estimated by sampling:
//! the box both bodies live in is cut into cells, each cell's centre is classified against both
//! meshes, and the cells only one of them holds are counted. The resolution is part of the answer,
//! and it is what the caller states.

use cadio_model::{Body, Tolerance};

use crate::capability::BooleanOperation;
use crate::error::KernelError;
use crate::interference::Prepared;
use crate::tessellate::tessellate;

/// What a change added and removed, and the resolution it was measured at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VolumeChange {
    /// Material the later body has and the earlier one did not.
    pub added: f64,
    /// Material the earlier body had and the later one does not.
    pub removed: f64,
    /// The grid spacing the sampled numbers came from; zero when both came from the boolean.
    pub resolution: f64,
    /// How many cells were classified.
    pub samples: usize,
    /// How far a second, coarser sample put the same change from this one: the estimate of the
    /// error, so a caller can say "66 plus or minus 5" rather than trusting a number a grid
    /// happened to give. Zero when the answer is exact or when the caller chose the resolution.
    pub uncertainty: f64,
    /// One cell's volume: the smallest change this sample can distinguish, and the reason an
    /// answer smaller than this is refused instead of reported as a measurement.
    pub cell: f64,
}

/// Samples per axis of the shared box, when the caller does not say.
pub const STEPS: usize = 128;

/// The material `after` gained and lost against `before`.
///
/// A sample is an estimate, so this answer is checked against a coarser one: a pair whose estimate
/// moves between two resolutions, or whose change no cell can see at all, is refused by name rather
/// than answered with a number that would be a guess. Use [`difference_volumes_at`] when a stated
/// resolution is the point — showing that a sample converges, for instance.
pub fn difference_volumes(
    before: &Body,
    after: &Body,
    tolerance: Tolerance,
) -> Result<VolumeChange, KernelError> {
    let fine = difference_volumes_at(before, after, tolerance, STEPS)?;
    if fine.resolution == 0.0 {
        return Ok(fine);
    }
    let coarse = difference_volumes_at(before, after, tolerance, STEPS / 2)?;
    settled(fine, coarse)
}

fn settled(fine: VolumeChange, coarse: VolumeChange) -> Result<VolumeChange, KernelError> {
    // A sample's error is measured rather than assumed: the same change at half the resolution
    // moves it by roughly its own error, so the distance between the two is what the answer is
    // worth. An answer the movement swallows is not an answer.
    if fine.added + fine.removed < fine.cell {
        return Err(KernelError::unsupported(
            crate::capability::Capability::MassProperties,
            format!(
                "the change is smaller than one sampling cell: {:.6} mm³ against a cell of \
                 {:.6} mm³ at {} steps, so the number would be the grid's noise and not a \
                 measurement",
                fine.added + fine.removed,
                fine.cell,
                STEPS
            ),
        ));
    }
    let uncertainty = (fine.added - coarse.added).abs() + (fine.removed - coarse.removed).abs();
    if uncertainty >= fine.added + fine.removed {
        return Err(KernelError::unsupported(
            crate::capability::Capability::MassProperties,
            format!(
                "the change is not settled at this resolution: {:.4} mm³ at {} steps against \
                 {:.4} at {}, so the pair is refused rather than answered with either number",
                fine.added + fine.removed,
                STEPS,
                coarse.added + coarse.removed,
                STEPS / 2
            ),
        ));
    }
    Ok(VolumeChange {
        uncertainty,
        ..fine
    })
}

/// The same measurement at a stated sample count, so a caller can show that it converges.
pub fn difference_volumes_at(
    before: &Body,
    after: &Body,
    tolerance: Tolerance,
    steps: usize,
) -> Result<VolumeChange, KernelError> {
    let steps = steps.clamp(8, 256);
    // A sampled cell has to be classified against a mesh that closes, or the parity ray answers
    // nonsense: the pair is refused by name instead of reported as zero.
    for (body, which) in [(before, "the earlier body"), (after, "the later body")] {
        let mesh = tessellate(body, tolerance)?;
        if !crate::tessellate::is_closed(&mesh) {
            return Err(KernelError::unsupported(
                crate::capability::Capability::MassProperties,
                format!("{which} does not close, so it has no inside to sample"),
            ));
        }
    }
    // Where the boolean closure applies it is exact, and only the side it cannot build is sampled.
    let exact = |one: &Body, other: &Body| -> Option<f64> {
        match crate::fuse::fuse_region(
            one,
            other,
            crate::fuse::Selection::Set(BooleanOperation::Removal),
            Default::default(),
            tolerance,
        )
        .ok()?
        {
            Some(result) => crate::mass::try_volume(&result.body).ok(),
            None => Some(0.),
        }
    };
    let (added_exact, removed_exact) = (exact(after, before), exact(before, after));
    if let (Some(added), Some(removed)) = (added_exact, removed_exact)
        && (added > 0. || removed > 0. || before == after)
    {
        return Ok(VolumeChange {
            added,
            removed,
            uncertainty: 0.,
            cell: 0.,
            resolution: 0.,
            samples: 0,
        });
    }
    // Empty selections alone cannot distinguish equal bodies from a change
    // below the predicate margin. Keep the sampling refusal for that case.
    let added_exact = added_exact.filter(|v| *v > 0.);
    let removed_exact = removed_exact.filter(|v| *v > 0.);
    sampled(before, after, tolerance, steps, added_exact, removed_exact)
}

fn sampled(
    before: &Body,
    after: &Body,
    tolerance: Tolerance,
    steps: usize,
    added_exact: Option<f64>,
    removed_exact: Option<f64>,
) -> Result<VolumeChange, KernelError> {
    let older = Prepared::of(before, tolerance)?;
    let newer = Prepared::of(after, tolerance)?;
    // The box is the one the meshes fill, not the one their vertices name: a cylinder's vertices
    // stand on its seam alone, so a box read from vertices would be a sliver and every sample of
    // it would miss the body.
    let (low, high) = shared_box(&older, &newer).ok_or_else(|| {
        KernelError::unsupported(
            crate::capability::Capability::MassProperties,
            "neither body has a triangle, so there is no box to sample",
        )
    })?;
    // The sample sits a fixed fraction of a cell off the corner, not half of one: a half-cell on a
    // box whose faces are round numbers lands every sample on a boundary plane whenever the
    // resolution divides the box evenly, and the count then stops changing with the resolution.
    let phase = [0.37f64, 0.41, 0.43];
    let sample = |steps: usize| {
        let spacing = [
            ((high[0] - low[0]) / steps as f64).max(tolerance.linear()),
            ((high[1] - low[1]) / steps as f64).max(tolerance.linear()),
            ((high[2] - low[2]) / steps as f64).max(tolerance.linear()),
        ];
        let (mut added, mut removed) = (0usize, 0usize);
        for i in 0..steps {
            for j in 0..steps {
                for k in 0..steps {
                    let point = [
                        low[0] + (i as f64 + phase[0]) * spacing[0],
                        low[1] + (j as f64 + phase[1]) * spacing[1],
                        low[2] + (k as f64 + phase[2]) * spacing[2],
                    ];
                    let was = older.contains(point);
                    let is = newer.contains(point);
                    match (was, is) {
                        (false, true) => added += 1,
                        (true, false) => removed += 1,
                        _ => {}
                    }
                }
            }
        }
        let cell = spacing[0] * spacing[1] * spacing[2];
        let resolution = spacing[0].max(spacing[1]).max(spacing[2]);
        ((added, removed), cell, resolution)
    };
    let ((added, removed), cell, resolution) = sample(steps);
    let counted_nothing = added == 0 && removed == 0;
    let identical = same_mesh(&older, &newer);
    let told_apart_by_boolean = added_exact.is_some() || removed_exact.is_some();
    if counted_nothing && !told_apart_by_boolean && !identical {
        // Nothing was counted, which is either a pair that really is unchanged or a change finer
        // than a cell. The meshes are not the same, so the second is possible: refused by name.
        return Err(KernelError::unsupported(
            crate::capability::Capability::MassProperties,
            format!(
                "the change is finer than the sampling can see: no cell of {cell:.4} mm³ at \
                 {steps} steps held material one body has and the other does not, and the two \
                 bodies are not the same mesh, so a difference of zero would be a guess"
            ),
        ));
    }
    Ok(VolumeChange {
        added: added_exact.unwrap_or(cell * added as f64),
        removed: removed_exact.unwrap_or(cell * removed as f64),
        uncertainty: 0.0,
        cell,
        resolution: if identical { 0. } else { resolution },
        samples: steps * steps * steps,
    })
}

/// Whether two prepared meshes are the same triangles in the same order: the one case where a
/// sample of nothing is the whole answer.
fn same_mesh(one: &Prepared, other: &Prepared) -> bool {
    one.triangles.len() == other.triangles.len()
        && one.triangles.iter().zip(&other.triangles).all(|(a, b)| {
            let same = |x: cadio_model::Point3, y: cadio_model::Point3| {
                (x.x - y.x).abs() < 1e-9 && (x.y - y.y).abs() < 1e-9 && (x.z - y.z).abs() < 1e-9
            };
            same(a.a, b.a) && same(a.b, b.b) && same(a.c, b.c)
        })
}

/// The box both meshes live in, which is where a difference of them can be.
fn shared_box(one: &Prepared, other: &Prepared) -> Option<([f64; 3], [f64; 3])> {
    let (a, b) = (one.bounds?, other.bounds?);
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for (corner_low, corner_high) in [a, b] {
        for axis in 0..3 {
            low[axis] = low[axis].min(corner_low[axis]);
            high[axis] = high[axis].max(corner_high[axis]);
        }
    }
    Some((low, high))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Limit, extrude};
    use cadio_model::Profile;

    // Exercise the sampler directly even when both boolean differences
    // succeed. These are the original exhaustive point-in-mesh results.
    #[test]
    fn indexed_counts_and_uncertainty_match_exhaustive_sampling() {
        let tol = Tolerance::default();
        let cylinder = |r| {
            extrude(
                &Profile::circle(r),
                Limit::offset(5.),
                Limit::offset(5.),
                tol,
            )
            .expect("cylinder")
        };
        let before = cylinder(10.);
        let after = cylinder(10.2);
        let [_, coarse, fine] = [
            (32usize, 125.98593749999998),
            (64, 135.13007812499998),
            (128, 127.50996093749998),
        ]
        .map(|(steps, added)| {
            let change = sampled(&before, &after, tol, steps, None, None).expect("a difference");
            assert_eq!(change.added, added, "added at {steps} steps");
            assert_eq!(change.removed, 0.);
            assert_eq!(change.samples, steps.pow(3));
            assert!(change.resolution > 0.);
            change
        });
        let measured = settled(fine, coarse).expect("settled difference");
        let growth = crate::mass::volume(&after) - crate::mass::volume(&before);
        assert_eq!(measured.uncertainty, (fine.added - coarse.added).abs());
        assert!(measured.uncertainty > 0. && measured.uncertainty < growth * 0.2);
        assert!((measured.added - growth).abs() <= measured.uncertainty + growth * 0.01);
    }
}

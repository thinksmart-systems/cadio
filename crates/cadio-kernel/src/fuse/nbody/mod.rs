//! Simultaneous N-body cellular partitioning (`N >= 2`).
//!
//! Unlike pairwise chained reductions (which evaluate intermediate booleans in an arbitrary tree
//! order and can accumulate sliver drift or order-dependent failures at multi-body intersections),
//! this module performs one global cellular decomposition across all `N` solid operands:
//!
//! 1. **Global BVH broad-phase & all-pairs SSI (`imprint`)**: index every `(operand_k, face_f)` in
//!    one `Bvh`, intersect every cross-operand face pair `(k1 < k2)` in canonical geometric order,
//!    and record coincident overlaps, transverse cuts, and tangent contacts.
//! 2. **Shared triple-intersection vertex clustering (`imprint`)**: cluster multi-surface curve
//!    intersections across all `N` operands, refine each transverse triple intersection onto all
//!    three surfaces via 3×3 Newton, and split/snap incident cuts at the shared canonical vertex
//!    before per-face UV splitting.
//! 3. **Single-pass multi-operand UV face splitting (`imprint`)**: split each operand face once
//!    against the union of imprints contributed by all `j != k`.
//! 4. **Deterministic N-bit two-sided classification (`classify`)**: classify each elementary
//!    sub-face cell against every other operand `j != k` into `(in_mask, on_same_mask, on_opp_mask)`.
//! 5. **Symmetric selection & assembly (`select`)**: evaluate the boolean predicate on
//!    `(minus_side, plus_side)` with canonical `min(coincident_group)` deduplication, verify
//!    all-vertex manifoldness and pinch freedom, assemble the solid or `BodyKind::NonManifold`
//!    complex, and emit composed `TopologyJournal` + `CellTracker` lineage.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Point3, Sense,
    Shell, SurfaceDef, SurfaceRef, Tolerance, TopologyChange, TopologyJournal, Vector3, Vertex,
};

use super::*;
use crate::cell_tracker::CellTracker;
use crate::classify::PointClassifier;

mod classify;
mod imprint;
mod select;

/// Deterministic arbitrary-N bitset indexing operands `0..n_operands`.
///
/// Backed by `Vec<u64>` (zero hash collections) so arbitrary operand counts work with identical
/// ordering and bit semantics across platforms.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct OperandMask {
    words: Vec<u64>,
    len: usize,
}

impl OperandMask {
    /// Empty mask sized for `n_operands`.
    pub fn new(n_operands: usize) -> Self {
        let word_count = n_operands.div_ceil(64);
        Self {
            words: vec![0u64; word_count],
            len: n_operands,
        }
    }

    /// Mask containing only operand `k`.
    pub fn single(n_operands: usize, k: usize) -> Self {
        let mut mask = Self::new(n_operands);
        mask.insert(k);
        mask
    }

    /// Set bit `k`.
    pub fn insert(&mut self, k: usize) {
        if k >= self.len {
            let needed = (k + 1).div_ceil(64);
            if needed > self.words.len() {
                self.words.resize(needed, 0);
            }
            self.len = k + 1;
        }
        self.words[k / 64] |= 1u64 << (k % 64);
    }

    /// Whether bit `k` is set.
    pub fn contains(&self, k: usize) -> bool {
        if k >= self.len {
            return false;
        }
        (self.words[k / 64] & (1u64 << (k % 64))) != 0
    }

    /// Whether no bits are set.
    pub fn is_empty(&self) -> bool {
        self.words.iter().all(|&w| w == 0)
    }

    /// Number of set bits.
    pub fn count(&self) -> usize {
        self.words.iter().map(|w| w.count_ones() as usize).sum()
    }

    /// Lowest operand index present in this mask, if any.
    pub fn min_member(&self) -> Option<usize> {
        for (wi, &word) in self.words.iter().enumerate() {
            if word != 0 {
                return Some(wi * 64 + word.trailing_zeros() as usize);
            }
        }
        None
    }

    /// Bitwise union of two masks.
    pub fn union(&self, other: &Self) -> Self {
        let len = self.len.max(other.len);
        let word_count = self.words.len().max(other.words.len());
        let mut words = vec![0u64; word_count];
        for (idx, slot) in words.iter_mut().enumerate() {
            let a = self.words.get(idx).copied().unwrap_or(0);
            let b = other.words.get(idx).copied().unwrap_or(0);
            *slot = a | b;
        }
        Self { words, len }
    }

    /// Ordered vector of operand indices present in this mask.
    pub fn operands(&self) -> Vec<usize> {
        let mut out = Vec::new();
        for (wi, &word) in self.words.iter().enumerate() {
            let mut rem = word;
            while rem != 0 {
                let tz = rem.trailing_zeros() as usize;
                out.push(wi * 64 + tz);
                rem &= rem - 1;
            }
        }
        out
    }

    /// Deterministic `BTreeSet` view of operand indices present in this mask.
    pub fn to_set(&self) -> BTreeSet<usize> {
        self.operands().into_iter().collect()
    }
}

/// Selection policy over the simultaneous N-body cellular arrangement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NBodySelection {
    /// Union of all operands: `P(S) = !S.is_empty()`.
    Union,
    /// Common intersection of all operands: `P(S) = (|S| == N)`.
    Intersection,
    /// Multi-tool removal `bodies[0] \ union(bodies[1..])`: `P(S) = (S == {0})`.
    Removal,
    /// Retain every unique split boundary and internal partition cell in a validated
    /// [`BodyKind::NonManifold`] complex with full multi-operand provenance.
    AssembleNonManifold,
}

impl From<BooleanOperation> for NBodySelection {
    fn from(op: BooleanOperation) -> Self {
        match op {
            BooleanOperation::Union => Self::Union,
            BooleanOperation::Intersection => Self::Intersection,
            BooleanOperation::Removal => Self::Removal,
        }
    }
}

/// Multi-operand occupancy and origin provenance for one cell in an N-body cellular partition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NBodyCellProvenance {
    /// Face identity in the assembled non-manifold partition body.
    pub face_id: EntityId,
    /// Canonical operand index whose split face owns this partition cell.
    pub owner_operand: usize,
    /// Original face identity in `bodies[owner_operand]`.
    pub origin_face: EntityId,
    /// Operands occupying the inward (minus-normal) side of this cell.
    pub minus_operands: OperandMask,
    /// Operands occupying the outward (plus-normal) side of this cell.
    pub plus_operands: OperandMask,
    /// All operands sharing this coincident surface cell (including `owner_operand`).
    pub coincident_operands: OperandMask,
}

/// Result of simultaneous N-body `AssembleNonManifold` cellular partitioning.
#[derive(Debug, Clone)]
pub struct NBodyPartitionResult {
    /// Validated `BodyKind::NonManifold` cellular complex sharing T-junction edges.
    pub body: Body,
    /// Per-face multi-operand provenance for every face in `body`.
    pub cells: Vec<NBodyCellProvenance>,
    /// Cell lineage tracker populated with the partition journal and body signatures.
    pub tracker: CellTracker,
    /// Composed topology journal mapping input face identities into partition face identities.
    pub journal: TopologyJournal,
}

/// Simultaneous N-body solid boolean (`Union`, `Intersection`, or `Removal`) on `N >= 2` solids.
pub(super) fn general_fuse_nbody(
    bodies: &[&Body],
    operation: BooleanOperation,
    options: FuseOptions,
    tolerance: Tolerance,
) -> Result<FuseResult, KernelError> {
    let refuse = |reason: String| KernelError::unsupported(Capability::Boolean(operation), reason);
    validate_nbody_inputs(bodies, operation, tolerance)?;

    let (aligned_storage, effective_options) = apply_fuzzy_alignment(bodies, options, tolerance);
    let working: Vec<&Body> = match &aligned_storage {
        Some(list) => list.iter().collect(),
        None => bodies.to_vec(),
    };

    let imprinted = imprint::imprint_nbody(&working, operation, tolerance)?;
    let classified = classify::classify_nbody(&imprinted, operation, tolerance)?;
    let mut result = select::select_and_assemble_solid(
        &imprinted,
        &classified,
        operation,
        effective_options,
        tolerance,
    )?
    .ok_or_else(|| {
        refuse(format!(
            "the {operation:?} leaves no boundary: the {} solids do not meet in the way asked for",
            bodies.len()
        ))
    })?;

    // Preserve verified sweep metadata only when all operands share a parallel sweep plane.
    if let Some(first_sweep) = bodies[0].sweep
        && bodies[1..].iter().all(|body| {
            body.sweep.is_some_and(|sw| {
                (first_sweep.plane.normal - sw.plane.normal).length() <= tolerance.angular()
            })
        })
    {
        result.body.sweep = crate::fillet::verified_sweep_profile(&result.body, Some(first_sweep))
            .ok()
            .map(|(_, sweep)| sweep);
    }

    Ok(result)
}

/// Simultaneous N-body cellular partition assembling all unique outer and internal boundary cells
/// into a validated [`BodyKind::NonManifold`] complex with multi-operand provenance in [`CellTracker`].
#[tracing::instrument(level = "debug", skip_all)]
pub fn cellular_partition_nbody(
    bodies: &[&Body],
    options: FuseOptions,
    tolerance: Tolerance,
) -> Result<NBodyPartitionResult, KernelError> {
    validate_nbody_inputs(bodies, BooleanOperation::Union, tolerance)?;

    let (aligned_storage, effective_options) = apply_fuzzy_alignment(bodies, options, tolerance);
    let working: Vec<&Body> = match &aligned_storage {
        Some(list) => list.iter().collect(),
        None => bodies.to_vec(),
    };

    let imprinted = imprint::imprint_nbody(&working, BooleanOperation::Union, tolerance)?;
    let classified = classify::classify_nbody(&imprinted, BooleanOperation::Union, tolerance)?;
    select::assemble_non_manifold(
        bodies,
        &imprinted,
        &classified,
        effective_options,
        tolerance,
    )
}

fn validate_nbody_inputs(
    bodies: &[&Body],
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<(), KernelError> {
    let refuse = |reason: String| KernelError::unsupported(Capability::Boolean(operation), reason);
    if !(tolerance.linear().is_finite()
        && tolerance.linear() > 0.0
        && tolerance.angular().is_finite()
        && tolerance.angular() > 0.0)
    {
        return Err(refuse(
            "the tolerance is not a positive finite distance".to_owned(),
        ));
    }
    if bodies.len() < 2 {
        return Err(refuse(
            "simultaneous N-body partitioning requires at least two solid operands".to_owned(),
        ));
    }
    for (idx, body) in bodies.iter().enumerate() {
        if body.kind != BodyKind::Solid {
            return Err(refuse(format!(
                "simultaneous N-body boolean requires all solid operands, got {} at operand {idx}",
                body_kind_name(body.kind),
            )));
        }
    }
    check_operands(bodies, operation)?;
    Ok(())
}

fn apply_fuzzy_alignment(
    bodies: &[&Body],
    options: FuseOptions,
    tolerance: Tolerance,
) -> (Option<Vec<Body>>, FuseOptions) {
    let Some(ft) = options
        .fuzzy_tolerance
        .filter(|ft| ft.is_finite() && *ft > tolerance.linear())
    else {
        return (None, options);
    };
    let mut aligned: Vec<Body> = bodies.iter().map(|&b| b.clone()).collect();
    let n = aligned.len();
    for i in 0..n {
        let (left_slice, right_slice) = aligned.split_at_mut(i + 1);
        let anchor = &mut left_slice[i];
        for other in right_slice {
            fuzzy_align_bodies(anchor, other, ft, tolerance);
        }
    }
    let mut eff = options;
    eff.micro_edge_tol = Some(options.micro_edge_tol.unwrap_or(ft).max(ft));
    (Some(aligned), eff)
}

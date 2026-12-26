//! Stage 4 of simultaneous N-body partitioning: deterministic N-bit cell classification.
//!
//! Each elementary sub-face cell owned by operand `k` is probed once at an interior point and
//! classified against a pre-built [`PointClassifier`] for every other operand `j != k`, producing
//! exact `(in_mask, on_same_mask, on_opp_mask)` bitsets.

use super::imprint::ImprintedNBody;
use super::*;

/// Complete N-way classification of one elementary split sub-face cell.
#[derive(Debug, Clone)]
pub(super) struct ClassifiedCell {
    pub(super) owner: usize,
    pub(super) origin: usize,
    pub(super) sheet: Option<usize>,
    pub(super) face: EntityId,
    pub(super) probe: Point3,
    pub(super) in_mask: OperandMask,
    pub(super) on_same_mask: OperandMask,
    pub(super) on_opp_mask: OperandMask,
}

impl ClassifiedCell {
    /// Operands occupying the inward (minus-normal) half-space of this cell.
    pub(super) fn minus_side(&self, n: usize) -> OperandMask {
        let mut mask = OperandMask::single(n, self.owner);
        mask = mask.union(&self.in_mask);
        mask.union(&self.on_same_mask)
    }

    /// Operands occupying the outward (plus-normal) half-space of this cell.
    pub(super) fn plus_side(&self) -> OperandMask {
        self.in_mask.union(&self.on_opp_mask)
    }

    /// All operands sharing this coincident surface cell (including `self.owner`).
    pub(super) fn coincident_group(&self, n: usize) -> OperandMask {
        let mut mask = OperandMask::single(n, self.owner);
        mask = mask.union(&self.on_same_mask);
        mask.union(&self.on_opp_mask)
    }
}

pub(super) fn classify_nbody(
    imprinted: &ImprintedNBody,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<Vec<ClassifiedCell>, KernelError> {
    let refuse = |reason: String| KernelError::unsupported(Capability::Boolean(operation), reason);
    let n = imprinted.prepared.len();
    let classifiers: Vec<PointClassifier<'_>> = imprinted
        .prepared
        .iter()
        .map(|prep| PointClassifier::new(&prep.body, tolerance))
        .collect();

    let mut out = Vec::new();
    for owner in 0..n {
        let owner_coincident = &imprinted.coincident[owner];
        for item in &imprinted.work[owner] {
            let body = match item.sheet {
                Some(index) => &imprinted.sheets[index],
                None => &imprinted.prepared[owner].body,
            };
            let Some(face) = body
                .shells
                .iter()
                .flat_map(|shell| &shell.faces)
                .find(|face| face.id == item.face)
            else {
                continue;
            };
            let probe = item
                .probe
                .or_else(|| sample_interior_point(body, face, tolerance).map(|(pt, _)| pt))
                .ok_or_else(|| {
                    refuse("cannot classify an N-body cell without a point inside its trim".into())
                })?;

            let mut in_mask = OperandMask::new(n);
            let mut on_same_mask = OperandMask::new(n);
            let mut on_opp_mask = OperandMask::new(n);

            for (other_k, classifier) in classifiers.iter().enumerate() {
                if other_k == owner {
                    continue;
                }
                let other_body = &imprinted.prepared[other_k].body;
                let other_faces = &imprinted.prepared[other_k].faces;
                let mut location = classifier.classify(probe)?;
                let mut stated = if matches!(location, PointLocation::OnBoundary { .. }) {
                    let candidates: Vec<(usize, bool)> = owner_coincident
                        .get(&item.origin)
                        .map(|list| {
                            list.iter()
                                .filter(|&&(pk, _, _)| pk == other_k)
                                .map(|&(_, pf, same)| (pf, same))
                                .collect()
                        })
                        .unwrap_or_default();
                    let slice = (!candidates.is_empty()).then_some(candidates.as_slice());
                    coincident_sense_at_subface(
                        other_body,
                        other_faces,
                        slice,
                        body,
                        face,
                        probe,
                        tolerance,
                    )
                } else {
                    None
                };
                if stated.is_none()
                    && let PointLocation::OnBoundary {
                        face: partner_id, ..
                    } = location
                    && let Some((refined_loc, refined_stated)) = refine_tangent_boundary_cell(
                        body, face, other_body, partner_id, probe, tolerance,
                    )
                {
                    location = refined_loc;
                    stated = refined_stated;
                }
                if stated.is_none()
                    && let PointLocation::OnBoundary {
                        face: partner_id, ..
                    } = location
                {
                    stated = normal_sense_at_boundary(
                        body, face, other_body, partner_id, probe, tolerance,
                    );
                }

                match location {
                    PointLocation::Inside => in_mask.insert(other_k),
                    PointLocation::Outside => {}
                    PointLocation::OnBoundary { .. } => match stated {
                        Some(true) => on_same_mask.insert(other_k),
                        Some(false) => on_opp_mask.insert(other_k),
                        None => {
                            // Unresolved grazing contact: nudge along face normal to decide inside/outside.
                            if let Some(inside) =
                                fallback_side_vote(body, face, classifier, probe, tolerance)
                            {
                                if inside {
                                    in_mask.insert(other_k);
                                }
                            } else {
                                on_same_mask.insert(other_k);
                            }
                        }
                    },
                }
            }

            out.push(ClassifiedCell {
                owner,
                origin: item.origin,
                sheet: item.sheet,
                face: item.face,
                probe,
                in_mask,
                on_same_mask,
                on_opp_mask,
            });
        }
    }
    Ok(out)
}

fn normal_sense_at_boundary(
    body: &Body,
    face: &Face,
    other: &Body,
    partner_id: EntityId,
    probe: Point3,
    tolerance: Tolerance,
) -> Option<bool> {
    let surf = body.surface(face.surface)?;
    let partner = other
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| f.id == partner_id)?;
    let partner_surf = other.surface(partner.surface)?;
    let pa = surf.closest_point(probe, face.domain, tolerance.linear().max(1e-9))?;
    let pb = partner_surf.closest_point(probe, partner.domain, tolerance.linear().max(1e-9))?;
    let na = (surf.eval(pa.u, pa.v).normal * face.sense.sign()).normalized()?;
    let nb = (partner_surf.eval(pb.u, pb.v).normal * partner.sense.sign()).normalized()?;
    let dot = na.dot(nb);
    if dot.abs() >= 1.0 - tolerance.angular().max(1e-4) {
        Some(dot > 0.0)
    } else {
        None
    }
}

fn fallback_side_vote(
    body: &Body,
    face: &Face,
    classifier: &PointClassifier<'_>,
    probe: Point3,
    tolerance: Tolerance,
) -> Option<bool> {
    let surf = body.surface(face.surface)?;
    let proj = surf.closest_point(probe, face.domain, tolerance.linear().max(1e-9))?;
    let n = (surf.eval(proj.u, proj.v).normal * face.sense.sign()).normalized()?;
    let eps = (tolerance.linear() * 16.0).max(1e-6);
    match classifier.classify(probe + n * (-eps)).ok()? {
        PointLocation::Inside => Some(true),
        PointLocation::Outside => Some(false),
        PointLocation::OnBoundary { .. } => None,
    }
}

//! Session-level cellular partition (`doc.partition`) over mixed solid, sheet, and wire bodies.

use std::collections::BTreeSet;

use cadio_kernel::cellular_partition::{
    CellOrigin, CellularPartitionResult, SelectiveKeepRule, partition_mixed_bodies, select_cells,
};
use cadio_kernel::fuse::FuseOptions;
use cadio_model::commands::{PARTITION, PartitionKeepMode, PartitionParams, validate_record};
use cadio_model::{Body, Tolerance};

use super::{Feature, Placement, Recipe, Session};

/// Result of [`Session::partition_bodies`]: created feature(s) and suppressed source IDs.
#[derive(Clone, Debug)]
pub struct PartitionOutcome {
    /// Features created by the cellular partition (one merged feature when `split_cells` is
    /// `false`, or one per surviving cell when `split_cells` is `true`).
    pub features: Vec<Feature>,
    /// Input feature IDs that were suppressed by the partition.
    pub suppressed_ids: Vec<String>,
    /// Number of solid volume cells produced before selective filtering.
    pub volume_cells: usize,
    /// Number of sheet cells produced before selective filtering.
    pub sheet_cells: usize,
    /// Number of wire cells produced before selective filtering.
    pub wire_cells: usize,
}

fn keep_mode_to_rule(keep: &PartitionKeepMode) -> SelectiveKeepRule {
    match keep {
        PartitionKeepMode::AllVolumes => SelectiveKeepRule::KeepAllVolumes,
        PartitionKeepMode::OnlyVolumes => SelectiveKeepRule::KeepOnlyVolumes,
        PartitionKeepMode::Sheets => SelectiveKeepRule::KeepSheets,
        PartitionKeepMode::Wires => SelectiveKeepRule::KeepWires,
        PartitionKeepMode::KeepOrigins { indices } => {
            SelectiveKeepRule::KeepOrigins(indices.iter().copied().collect())
        }
        PartitionKeepMode::ExcludeOrigins { indices } => {
            SelectiveKeepRule::ExcludeOrigins(indices.iter().copied().collect())
        }
    }
}

fn origin_matches_mode(origin: &CellOrigin, keep: &PartitionKeepMode) -> bool {
    match keep {
        PartitionKeepMode::KeepOrigins { indices } => {
            indices.iter().all(|idx| origin.body_indices.contains(idx))
        }
        PartitionKeepMode::ExcludeOrigins { indices } => {
            let set: BTreeSet<usize> = indices.iter().copied().collect();
            origin.body_indices.is_disjoint(&set)
        }
        PartitionKeepMode::AllVolumes
        | PartitionKeepMode::OnlyVolumes
        | PartitionKeepMode::Sheets
        | PartitionKeepMode::Wires => true,
    }
}

fn collect_split_cells(
    partition: &CellularPartitionResult,
    keep: &PartitionKeepMode,
) -> Result<Vec<Body>, String> {
    let keep_volumes = matches!(
        keep,
        PartitionKeepMode::AllVolumes
            | PartitionKeepMode::OnlyVolumes
            | PartitionKeepMode::KeepOrigins { .. }
            | PartitionKeepMode::ExcludeOrigins { .. }
    );
    let keep_sheets = matches!(
        keep,
        PartitionKeepMode::Sheets | PartitionKeepMode::KeepOrigins { .. }
    );
    let keep_wires = matches!(
        keep,
        PartitionKeepMode::Wires | PartitionKeepMode::KeepOrigins { .. }
    );

    let mut bodies = Vec::new();
    if keep_volumes {
        for cell in &partition.volumes {
            if origin_matches_mode(&cell.origin, keep) {
                bodies.push(cell.body.clone());
            }
        }
    }
    if keep_sheets {
        for cell in &partition.sheets {
            if origin_matches_mode(&cell.origin, keep) {
                bodies.push(cell.body.clone());
            }
        }
    }
    if keep_wires {
        for cell in &partition.wires {
            if origin_matches_mode(&cell.origin, keep) {
                bodies.push(cell.body.clone());
            }
        }
    }
    if bodies.is_empty() {
        return Err("partition matched zero cells".to_owned());
    }
    Ok(bodies)
}

impl Session {
    /// Decompose one or more feature bodies into disjoint cellular regions, suppress the inputs,
    /// and record the retained cell(s) as new feature(s) in one undoable step.
    pub fn partition_bodies(
        &mut self,
        params: &PartitionParams,
    ) -> Result<PartitionOutcome, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(PARTITION, &params_value)?;

        let mut source_indices = Vec::with_capacity(params.bodies.len());
        let mut placed_bodies = Vec::with_capacity(params.bodies.len());
        let mut suppressed_ids = Vec::with_capacity(params.bodies.len());

        for id in &params.bodies {
            let (index, raw_body) = self.feature_body_index(id, "partition")?;
            let feature = &self.document.features[index];
            let placed = feature.placement.apply_body(&raw_body).into_owned();
            suppressed_ids.push(feature.id.clone());
            source_indices.push(index);
            placed_bodies.push(placed);
        }

        let body_refs: Vec<&Body> = placed_bodies.iter().collect();
        let tol = Tolerance::default();
        let opts = FuseOptions {
            fuzzy_tolerance: params.fuzzy_tolerance,
            ..FuseOptions::default()
        };
        let res = partition_mixed_bodies(&body_refs, opts, tol).map_err(|e| e.to_string())?;

        let result_bodies = if params.split_cells {
            collect_split_cells(&res, &params.keep)?
        } else {
            let rule = keep_mode_to_rule(&params.keep);
            let merged = select_cells(&res, &[rule], tol).map_err(|e| e.to_string())?;
            vec![merged]
        };

        self.checkpoint();
        for index in source_indices {
            self.document.features[index].suppressed = true;
        }

        let label_base = suppressed_ids.join(" + ");
        let multi = result_bodies.len() > 1;
        let first_source = &placed_bodies[0];
        let mut created_features = Vec::with_capacity(result_bodies.len());

        for (cell_idx, result_body) in result_bodies.into_iter().enumerate() {
            let feature_name = if multi {
                format!("Partition ({label_base}) #{}", cell_idx + 1)
            } else {
                format!("Partition ({label_base})")
            };
            let recipe = Recipe::new(PARTITION, params_value.clone());
            let fid = self.push_feature(recipe, result_body.clone(), Some(feature_name));
            if let Some(feature) = self.document.features.iter_mut().find(|f| f.id == fid) {
                // Input bodies were already transformed into world coordinates via `apply_body`.
                feature.placement = Placement::default();
                created_features.push(feature.clone());
            }
            self.brep_scope.seed_body(&fid, &result_body);
            self.brep_scope
                .record_transition(&fid, first_source, &result_body, Some(&res.journal));
        }

        self.refresh_occurrences();
        self.invalidate_caches();

        Ok(PartitionOutcome {
            features: created_features,
            suppressed_ids,
            volume_cells: res.volumes.len(),
            sheet_cells: res.sheets.len(),
            wire_cells: res.wires.len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partition_bodies_merges_and_splits_overlapping_boxes() {
        let mut session = Session::new();
        let a_id = session
            .create_body(10.0, 10.0, 5.0, 5.0, None, Some("A".to_owned()))
            .expect("create A")
            .id
            .clone();
        let b_id = session
            .create_body(10.0, 10.0, 5.0, 5.0, None, Some("B".to_owned()))
            .expect("create B")
            .id
            .clone();

        let outcome = session
            .partition_bodies(&PartitionParams {
                bodies: vec![a_id.clone(), b_id.clone()],
                keep: PartitionKeepMode::AllVolumes,
                fuzzy_tolerance: None,
                split_cells: true,
            })
            .expect("partition split_cells");

        assert!(!outcome.features.is_empty());
        assert_eq!(outcome.suppressed_ids, vec![a_id.clone(), b_id.clone()]);
        assert!(
            session
                .document
                .features
                .iter()
                .filter(|f| f.id == a_id || f.id == b_id)
                .all(|f| f.suppressed)
        );
    }

    #[test]
    fn partition_bodies_refuses_unknown_feature_and_invalid_params() {
        let mut session = Session::new();
        let err = session
            .partition_bodies(&PartitionParams {
                bodies: vec!["missing".to_owned()],
                keep: PartitionKeepMode::AllVolumes,
                fuzzy_tolerance: None,
                split_cells: false,
            })
            .expect_err("unknown feature");
        assert!(err.contains("missing"), "{err}");

        let empty_err = session
            .partition_bodies(&PartitionParams {
                bodies: vec![],
                keep: PartitionKeepMode::AllVolumes,
                fuzzy_tolerance: None,
                split_cells: false,
            })
            .expect_err("empty bodies");
        assert!(empty_err.contains("at least one body"), "{empty_err}");
    }
}

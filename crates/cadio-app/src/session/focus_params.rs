//! Focus-mode parameter live preview, single-step undo commit, and `.rs` literal write-back.

use super::{Registry, Session, program};

impl Session {
    /// Declared `#[param]` / `#[param(range = ...)]` constants from the active Rust DSL source.
    pub fn declared_params(&self) -> &[cadio_design::DeclaredParam] {
        &self.document.declared_params
    }

    /// Lightweight live-drag preview for a Focus parameter slider.
    ///
    /// Attempts `try_set_motion_parameter` without pushing an undo checkpoint while preserving
    /// `authored_rust_source`, `ast_bindings`, and `declared_params` so release can write back
    /// the `.rs` literal and commit a single atomic undo step.
    ///
    /// Returns `Ok(false)` immediately for integer `#[param]` constants (which can control loops
    /// or structural counts) so they always commit via full DSL replay.
    pub fn try_set_focus_parameter_preview(
        &mut self,
        name: &str,
        value: f64,
    ) -> Result<bool, String> {
        if self
            .document
            .declared_params
            .iter()
            .any(|p| p.name == name && p.is_integer)
        {
            return Ok(false);
        }
        let saved_redo = std::mem::take(&mut self.redo);
        let saved_dirty = self.dirty;
        let saved_source = self.document.authored_rust_source.clone();
        let saved_bindings = self.document.ast_bindings.clone();
        let saved_declared = self.document.declared_params.clone();
        let applied = match self.try_set_motion_parameter(name, value) {
            Ok(applied) => applied,
            Err(err) => {
                self.redo = saved_redo;
                self.dirty = saved_dirty;
                return Err(err);
            }
        };
        self.redo = saved_redo;
        self.dirty = saved_dirty;
        if applied {
            self.document.authored_rust_source = saved_source;
            self.document.ast_bindings = saved_bindings;
            self.document.declared_params = saved_declared;
        }
        Ok(applied)
    }

    /// Commit a completed Focus parameter slider drag as **one atomic undo step**, rewriting the
    /// owning `#[param]` numeric literal in `.rs` source when present and writable.
    pub fn commit_focus_parameter(
        &mut self,
        registry: &Registry,
        name: &str,
        start_value: f64,
        final_value: f64,
        used_fast_path: bool,
    ) -> Result<(), String> {
        if !final_value.is_finite() {
            return Err(format!("non-finite value for `{name}`"));
        }
        if (final_value - start_value).abs() < 1e-9 {
            if used_fast_path {
                let _ = self.try_set_focus_parameter_preview(name, start_value);
            }
            return Ok(());
        }

        let declared_param = self
            .document
            .declared_params
            .iter()
            .find(|p| p.name == name)
            .cloned();

        if let Some(source) = self.document.authored_rust_source.clone()
            && let Some(param) = declared_param
        {
            let rewritten = match cadio_design::rewrite_param_literal(&source, name, final_value) {
                Ok(edited) => edited,
                Err(err) => {
                    if used_fast_path {
                        let _ = self.try_set_focus_parameter_preview(name, start_value);
                    }
                    return Err(err.to_string());
                }
            };

            if !param.is_integer {
                let evaluated = match cadio_design::eval_rust_dsl(&rewritten) {
                    Ok(eval) => eval,
                    Err(err) => {
                        if used_fast_path {
                            let _ = self.try_set_focus_parameter_preview(name, start_value);
                        }
                        return Err(err.to_string());
                    }
                };
                if used_fast_path {
                    if self.try_commit_previewed_rust_dsl(
                        &rewritten,
                        &evaluated,
                        name,
                        start_value,
                    )? {
                        return Ok(());
                    }
                    // Preview program did not match re-evaluated DSL: restore pre-drag pose before
                    // falling through to incremental commit or full DSL replay.
                    let _ = self.try_set_focus_parameter_preview(name, start_value)?;
                }
                if self.try_commit_rust_dsl_incremental(&rewritten, &evaluated)? {
                    return Ok(());
                }
            } else if used_fast_path {
                let _ = self.try_set_focus_parameter_preview(name, start_value);
            }
            let (document, ownership, declared_params) = program::rust_edit(self, &rewritten)?;
            let mut replayed =
                program::replay_editable(registry, &document, program::ReplayLocation::of(self))
                    .map_err(|err| err.to_string())?;
            replayed.set_rust_dsl_state(Some(rewritten), Some(ownership), declared_params);
            self.replace_with(replayed);
            return Ok(());
        }

        if used_fast_path {
            let final_doc = self.document.clone();
            let final_program = self.program.clone();
            let final_scope = self.brep_scope.clone();
            let final_report = self.last_dirty_body_rebuild.clone();
            let _ = self.try_set_motion_parameter(name, start_value)?;
            self.checkpoint();
            self.document = final_doc;
            self.program = final_program;
            self.brep_scope = final_scope;
            self.last_dirty_body_rebuild = final_report;
            self.pending = None;
            self.invalidate_caches();
            return Ok(());
        }

        self.set_parameter(registry, name, &format!("{final_value:.4}"))
            .map(|_| ())
    }

    /// Commit an already-previewed Focus slider drag as **one atomic undo step** WITHOUT
    /// rebuilding any B-Rep bodies on release. Preserves every `Arc<Body>` pointer (including
    /// any dirty-body spring rebuilt during the drag) so `RtScene::structure_signature()` stays
    /// invariant across release and Studio RT never flashes back.
    fn try_commit_previewed_rust_dsl(
        &mut self,
        rewritten: &str,
        evaluated: &cadio_design::EvaluatedDesign,
        name: &str,
        start_value: f64,
    ) -> Result<bool, String> {
        let next_doc = &evaluated.document;
        if !self.rust_dsl_metadata_matches(next_doc)
            || !self.preview_program_matches_evaluated(&next_doc.program)
        {
            return Ok(false);
        }

        let mut eval_doc = next_doc.clone();
        let eval_params = eval_doc
            .evaluate_parameters()
            .map_err(|err| err.to_string())?;
        let eval_bindings = eval_doc.resolve_bindings().map_err(|err| err.to_string())?;

        // Snapshot the already-built final preview state (cheap Arc<Body> refcount bumps).
        let final_doc = self.document.clone();
        let final_program = self.program.clone();
        let final_scope = self.brep_scope.clone();
        let final_report = self.last_dirty_body_rebuild.clone();

        // Restore pre-drag state so the single atomic undo checkpoint records the start pose and
        // original `.rs` source.
        if !self.try_set_focus_parameter_preview(name, start_value)? {
            self.document = final_doc;
            self.program = final_program;
            self.brep_scope = final_scope;
            self.last_dirty_body_rebuild = final_report;
            return Ok(false);
        }
        self.checkpoint_preserving_authored_source();

        // Reinstall the final preview state with every Arc<Body> intact + updated `.rs` metadata.
        self.document = final_doc;
        self.program = final_program;
        self.brep_scope = final_scope;
        self.last_dirty_body_rebuild = final_report;
        let _ = self.sync_preview_program_with_evaluated(&next_doc.program);
        self.document.parameters = next_doc.parameters.clone();
        self.document.evaluated_parameters = eval_params;
        self.document.evaluated_bindings = eval_bindings;
        self.set_rust_dsl_state(
            Some(rewritten.to_owned()),
            Some(evaluated.bindings.clone()),
            evaluated.declared_params.clone(),
        );
        self.pending = None;
        self.invalidate_caches();
        Ok(true)
    }

    /// Returns `true` when every record in `self.program` matches `next` record-for-record,
    /// allowing mated `doc.occurrence` records whose baked world placements already equal the
    /// session's live mate-solved feature placements in SE(3).
    pub(super) fn preview_program_matches_evaluated(&self, next: &[cadio_model::Record]) -> bool {
        self.collect_preview_occurrence_syncs(next).is_some()
    }

    /// Validate that `self.program` matches `next` (up to mate-solved `doc.occurrence` world
    /// placements) and synchronize those occurrence records/recipes in-place without rebuilding
    /// any B-Rep body or changing any `Arc<Body>` pointer.
    pub(super) fn sync_preview_program_with_evaluated(
        &mut self,
        next: &[cadio_model::Record],
    ) -> bool {
        let Some(syncs) = self.collect_preview_occurrence_syncs(next) else {
            return false;
        };
        for (idx, feat_id, world, new_params, def_raw) in syncs {
            let resolved_def = self.resolve_feature_alias(&def_raw).to_owned();
            let recipe_params = occurrence_recipe_params(&new_params, &resolved_def);
            self.program[idx].params = new_params;
            self.document.base_placements.insert(feat_id.clone(), world);
            if let Some(feature) = self.document.features.iter_mut().find(|f| f.id == feat_id) {
                feature.recipe = Some(super::Recipe::new(
                    cadio_model::commands::OCCURRENCE,
                    recipe_params,
                ));
            }
        }
        true
    }

    #[allow(clippy::type_complexity)]
    fn collect_preview_occurrence_syncs(
        &self,
        next: &[cadio_model::Record],
    ) -> Option<
        Vec<(
            usize,
            String,
            cadio_model::OccurrencePlacement,
            serde_json::Value,
            String,
        )>,
    > {
        use cadio_model::commands::{OCCURRENCE, OccurrenceParams};

        if self.program.len() != next.len() {
            return None;
        }
        let mut syncs = Vec::new();
        for (idx, (old, new)) in self.program.iter().zip(next.iter()).enumerate() {
            if old.id != new.id || old.command != new.command {
                return None;
            }
            if old.params == new.params {
                continue;
            }
            if old.command != OCCURRENCE {
                return None;
            }
            let old_p: OccurrenceParams = serde_json::from_value(old.params.clone()).ok()?;
            let new_p: OccurrenceParams = serde_json::from_value(new.params.clone()).ok()?;
            if !occurrence_params_fast_updatable(&old_p, &new_p) {
                return None;
            }
            let world = new_p.world_placement();
            if !world.is_finite() {
                return None;
            }
            let feat_id = match old.resolved.get("created") {
                Some(created) if created.len() == 1 => created[0].clone(),
                None if old.at.is_some() => old.id.clone(),
                _ => return None,
            };
            let live_feature = self
                .document
                .features
                .iter()
                .find(|f| f.id == feat_id && !f.suppressed)?;
            let expected = super::Placement::from_degrees(
                world.x, world.y, world.z, world.spin, world.tilt, world.roll,
            );
            if !placements_match_se3(live_feature.placement, expected) {
                return None;
            }
            syncs.push((idx, feat_id, world, new.params.clone(), new_p.definition));
        }
        Some(syncs)
    }

    fn rust_dsl_metadata_matches(&self, next_doc: &cadio_model::Document) -> bool {
        self.rollback == self.document.features.len()
            && next_doc.units == self.unit()
            && next_doc.name == self.name()
            && self.document.active_configuration.is_none()
            && next_doc.active_configuration.is_none()
            && next_doc.configurations.is_empty()
            && next_doc.bindings == self.document.bindings
            && next_doc.entity_materials == self.document.entity_materials
            && next_doc.links.is_empty()
            && next_doc.custom_features.is_empty()
            && next_doc.anchors.is_empty()
            && next_doc.program.len() == self.program.len()
    }

    /// Attempt to commit a re-evaluated Rust DSL parameter change using either the placement-only
    /// fast path or the dirty-body incremental rebuild tier (recording one atomic undo step and
    /// updating `.rs` source metadata). Returns `Ok(false)` whenever unsupported geometry,
    /// bindings, materials, configurations, or program structure changed.
    fn try_commit_rust_dsl_incremental(
        &mut self,
        rewritten: &str,
        evaluated: &cadio_design::EvaluatedDesign,
    ) -> Result<bool, String> {
        let next_doc = &evaluated.document;
        if !self.rust_dsl_metadata_matches(next_doc) {
            return Ok(false);
        }

        let mut changed_records: Vec<(usize, cadio_model::Record)> = Vec::new();
        let mut has_dirty_body = false;
        for (idx, (old, new)) in self.program.iter().zip(next_doc.program.iter()).enumerate() {
            if old.id != new.id || old.command != new.command {
                return Ok(false);
            }
            if old.params != new.params {
                let cmd = old.command.as_str();
                if !super::incremental_rebuild::is_fast_or_dirty_body_command(cmd) {
                    return Ok(false);
                }
                if super::incremental_rebuild::is_dirty_body_creation_command(cmd)
                    || cmd == cadio_model::commands::recipe::SET_PARAMS
                {
                    has_dirty_body = true;
                }
                let mut updated = new.clone();
                updated.resolved = old.resolved.clone();
                changed_records.push((idx, updated));
            }
        }

        let mut eval_doc = next_doc.clone();
        let eval_params = eval_doc
            .evaluate_parameters()
            .map_err(|err| err.to_string())?;
        let eval_bindings = eval_doc.resolve_bindings().map_err(|err| err.to_string())?;

        if changed_records.is_empty() {
            self.checkpoint_preserving_authored_source();
            self.document.parameters = next_doc.parameters.clone();
            self.document.evaluated_parameters = eval_params;
            self.document.evaluated_bindings = eval_bindings;
            self.set_rust_dsl_state(
                Some(rewritten.to_owned()),
                Some(evaluated.bindings.clone()),
                evaluated.declared_params.clone(),
            );
            return Ok(true);
        }

        let applied = if has_dirty_body {
            self.try_dirty_body_incremental_rebuild(
                changed_records,
                next_doc.parameters.clone(),
                self.document.bindings.clone(),
                self.document.configurations.clone(),
                self.document.active_configuration.clone(),
                &eval_params,
                &eval_bindings,
                true,
                true,
            )?
        } else {
            self.apply_fast_record_updates(
                changed_records,
                next_doc.parameters.clone(),
                self.document.bindings.clone(),
                self.document.configurations.clone(),
                self.document.active_configuration.clone(),
                &eval_params,
                &eval_bindings,
                true,
            )?
        };
        if applied {
            self.set_rust_dsl_state(
                Some(rewritten.to_owned()),
                Some(evaluated.bindings.clone()),
                evaluated.declared_params.clone(),
            );
        }
        Ok(applied)
    }
}

/// Returns `true` when an occurrence record delta changes only local/parent placements
/// without altering definition, quantity, unit, grounding, or assembly hierarchy structure.
pub(super) fn occurrence_params_fast_updatable(
    old: &cadio_model::commands::OccurrenceParams,
    new: &cadio_model::commands::OccurrenceParams,
) -> bool {
    old.definition == new.definition
        && old.quantity == new.quantity
        && old.unit == new.unit
        && old.grounded == new.grounded
        && old.flexible == new.flexible
        && new.unit.is_none()
        && assembly_path_structure_matches(&old.assembly_path, &new.assembly_path)
        && new.validate_path().is_ok()
}

/// Clone occurrence record params for `Feature.recipe`, replacing any raw feature alias in
/// `definition` with its resolved canonical feature ID so BOM/report/STEP lookups stay valid.
pub(super) fn occurrence_recipe_params(
    raw_params: &serde_json::Value,
    resolved_definition: &str,
) -> serde_json::Value {
    let mut params = raw_params.clone();
    if let Some(obj) = params.as_object_mut() {
        obj.insert(
            "definition".to_owned(),
            serde_json::Value::String(resolved_definition.to_owned()),
        );
    }
    params
}

/// Returns `true` when two occurrence assembly paths share the same hierarchy and quantities,
/// differing at most in parent frame placements.
fn assembly_path_structure_matches(
    old: &[cadio_model::AssemblyFrame],
    new: &[cadio_model::AssemblyFrame],
) -> bool {
    old.len() == new.len()
        && old.iter().zip(new.iter()).all(|(a, b)| {
            a.product == b.product
                && a.name == b.name
                && a.usage == b.usage
                && a.quantity == b.quantity
        })
}

/// Exact SE(3) rigid-frame comparison immune to Euler gimbal-lock ambiguity (e.g. `tilt = ±90°`).
fn placements_match_se3(a: super::Placement, b: super::Placement) -> bool {
    let basis = [
        cadio_model::Point3::new(0.0, 0.0, 0.0),
        cadio_model::Point3::new(1.0, 0.0, 0.0),
        cadio_model::Point3::new(0.0, 1.0, 0.0),
        cadio_model::Point3::new(0.0, 0.0, 1.0),
    ];
    basis
        .into_iter()
        .all(|p| a.apply(p).distance(b.apply(p)) <= 1e-4)
}

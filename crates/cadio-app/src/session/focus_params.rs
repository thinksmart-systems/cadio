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
                    // Restore pre-drag pose in-place so the single atomic undo checkpoint captures
                    // both the pre-drag pose and the original `.rs` source.
                    let _ = self.try_set_focus_parameter_preview(name, start_value)?;
                }
                if self.try_commit_rust_dsl_fast_placement(&rewritten, &evaluated)? {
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
            let _ = self.try_set_motion_parameter(name, start_value)?;
            self.checkpoint();
            self.try_set_motion_parameter(name, final_value)?;
            return Ok(());
        }

        self.set_parameter(registry, name, &format!("{final_value:.4}"))
            .map(|_| ())
    }

    /// Attempt to commit a re-evaluated Rust DSL parameter change using the placement-only /
    /// kinematic fast path (recording one atomic undo step and updating `.rs` source metadata)
    /// without rebuilding any B-Rep bodies. Returns `Ok(false)` whenever geometry, bindings,
    /// materials, configurations, or program structure changed.
    fn try_commit_rust_dsl_fast_placement(
        &mut self,
        rewritten: &str,
        evaluated: &cadio_design::EvaluatedDesign,
    ) -> Result<bool, String> {
        use cadio_model::commands::{MATE, OCCURRENCE, SET_MATE_VALUE};

        let next_doc = &evaluated.document;
        if self.rollback != self.document.features.len()
            || next_doc.units != self.unit()
            || next_doc.name != self.name()
            || self.document.active_configuration.is_some()
            || next_doc.active_configuration.is_some()
            || !next_doc.configurations.is_empty()
            || next_doc.bindings != self.document.bindings
            || next_doc.entity_materials != self.document.entity_materials
            || !next_doc.links.is_empty()
            || !next_doc.custom_features.is_empty()
            || !next_doc.anchors.is_empty()
            || next_doc.program.len() != self.program.len()
        {
            return Ok(false);
        }

        let mut changed_records: Vec<(usize, cadio_model::Record)> = Vec::new();
        for (idx, (old, new)) in self.program.iter().zip(next_doc.program.iter()).enumerate() {
            if old.id != new.id || old.command != new.command {
                return Ok(false);
            }
            if old.params != new.params {
                if !matches!(old.command.as_str(), MATE | SET_MATE_VALUE | OCCURRENCE) {
                    return Ok(false);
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

        let applied = self.apply_fast_record_updates(
            changed_records,
            next_doc.parameters.clone(),
            self.document.bindings.clone(),
            self.document.configurations.clone(),
            self.document.active_configuration.clone(),
            &eval_params,
            &eval_bindings,
            true,
        )?;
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

/// Returns `true` only when the re-evaluated DSL program matches the live previewed program
/// record-for-record (`id`, `command`, and `params`). Any structural or unbound placement delta
/// falls back to full DSL replay.
pub(super) fn program_matches_preview(
    current: &[cadio_model::Record],
    next: &[cadio_model::Record],
) -> bool {
    current.len() == next.len()
        && current.iter().zip(next.iter()).all(|(old, new)| {
            old.id == new.id && old.command == new.command && old.params == new.params
        })
}

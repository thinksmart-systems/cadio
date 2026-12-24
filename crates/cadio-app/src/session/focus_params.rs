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

            if used_fast_path && !param.is_integer {
                let evaluated = match cadio_design::eval_rust_dsl(&rewritten) {
                    Ok(eval) => eval,
                    Err(err) => {
                        let _ = self.try_set_focus_parameter_preview(name, start_value);
                        return Err(err.to_string());
                    }
                };
                if program_matches_preview(&self.program, &evaluated.document.program) {
                    // Restore pre-drag pose in-place, record exactly one undo checkpoint capturing
                    // both pre-drag pose and original `.rs` source, then re-apply final pose +
                    // updated `.rs` metadata without triggering a B-Rep rebuild.
                    let _ = self.try_set_focus_parameter_preview(name, start_value)?;
                    self.checkpoint_preserving_authored_source();
                    self.try_set_focus_parameter_preview(name, final_value)?;
                    self.set_rust_dsl_state(
                        Some(rewritten),
                        Some(evaluated.bindings),
                        evaluated.declared_params,
                    );
                    return Ok(());
                }
            }

            if used_fast_path {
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

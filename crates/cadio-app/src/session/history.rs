//! Only a document replacement changes where a subsequent Save or link reload goes.
//! Ordinary edit history must keep the latest Save As destination.

use super::program::ReplayLocation;
use super::{Document, Session, brep_scope::BRepScope};

pub(super) struct Checkpoint {
    document: Document,
    program: Vec<cadio_model::Record>,
    scope: BRepScope,
    location: Option<Location>,
}

struct Location {
    path: Option<String>,
    links: ReplayLocation,
}

impl Session {
    pub(super) fn checkpoint(&mut self) {
        self.checkpoint_with_authored_source(true);
    }

    pub(super) fn checkpoint_preserving_authored_source(&mut self) {
        self.checkpoint_with_authored_source(false);
    }

    /// Mark a lightweight motion-playback edit without cloning an undo snapshot.
    /// Clears `authored_rust_source` by default so callers that cannot rewrite `.rs` source
    /// never save a stale source buffer; parameter-backed motion edits resync it explicitly.
    pub(super) fn mark_motion_edited(&mut self) {
        self.redo.clear();
        self.document.authored_rust_source = None;
        self.document.ast_bindings = None;
        self.document.declared_params.clear();
        if self.editing {
            self.edit_dirty = true;
        } else {
            self.dirty = true;
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// Capture the active Rust DSL metadata before a fast-path parameter motion update.
    pub(super) fn snapshot_rust_dsl_state(
        &self,
    ) -> Option<(
        String,
        Option<cadio_design::AstBindingMap>,
        Vec<cadio_design::DeclaredParam>,
    )> {
        self.document.authored_rust_source.clone().map(|src| {
            (
                src,
                self.document.ast_bindings.clone(),
                self.document.declared_params.clone(),
            )
        })
    }

    /// Rewrite and restore `.rs` metadata after a parameter-backed motion fast-path update.
    /// Leaves `authored_rust_source` cleared if the parameter literal cannot be rewritten,
    /// and defers full AST byte-span refresh until `end_edit` while a live drag is active.
    pub(super) fn resync_motion_param_source(
        &mut self,
        name: &str,
        value: f64,
        saved: Option<(
            String,
            Option<cadio_design::AstBindingMap>,
            Vec<cadio_design::DeclaredParam>,
        )>,
    ) {
        let Some((src, _old_bindings, old_declared)) = saved else {
            return;
        };
        let Ok(rewritten) = cadio_design::rewrite_param_literal(&src, name, value) else {
            return;
        };
        if self.editing {
            self.document.authored_rust_source = Some(rewritten);
            self.document.ast_bindings = None;
            self.document.declared_params = old_declared;
            return;
        }
        self.refresh_authored_rust_metadata(rewritten);
    }

    /// Recompute `ast_bindings` and `declared_params` from rewritten `.rs` source so
    /// byte offsets never go stale after literal length changes (e.g. `30.0` -> `120.0`).
    pub(super) fn refresh_authored_rust_metadata(&mut self, source: String) {
        match cadio_design::eval_rust_dsl(&source) {
            Ok(evaluated) => {
                self.document.authored_rust_source = Some(source);
                self.document.ast_bindings = Some(evaluated.bindings);
                self.document.declared_params = evaluated.declared_params;
            }
            Err(_) => {
                self.document.authored_rust_source = None;
                self.document.ast_bindings = None;
                self.document.declared_params.clear();
            }
        }
    }

    /// Capture one pre-drag undo checkpoint inside an active edit group without marking
    /// the group dirty or clearing redo yet. Motion fast-path updates clear redo once an
    /// update succeeds, and [`Session::end_edit`] retains this single step only if a
    /// subsequent fast-path motion update mutates the document.
    pub fn capture_motion_drag_checkpoint(&mut self) {
        if self.recording && self.editing && !self.edit_snapshot {
            self.undo.push(Checkpoint {
                document: self.document.clone(),
                program: self.program.clone(),
                scope: self.brep_scope.clone(),
                location: None,
            });
            self.edit_snapshot = true;
        }
    }

    fn checkpoint_with_authored_source(&mut self, clear_authored_source: bool) {
        // Replay has no matching program prefix to restore. A live drag
        // records the state before its first change only.
        if self.recording {
            if !self.editing || !self.edit_snapshot {
                self.undo.push(Checkpoint {
                    document: self.document.clone(),
                    program: self.program.clone(),
                    scope: self.brep_scope.clone(),
                    location: None,
                });
                self.edit_snapshot = self.editing;
            }
            self.redo.clear();
        }
        if clear_authored_source {
            self.document.authored_rust_source = None;
            self.document.ast_bindings = None;
            self.document.declared_params.clear();
        }
        if self.editing {
            self.edit_dirty = true;
        } else {
            self.dirty = true;
            self.revision += 1;
        }
    }

    /// Adopt a reviewed document and its location as one undoable edit.
    pub fn replace_with_patch(&mut self, other: Session, path: String) {
        let mut links = other.location.clone();
        links.base = None;
        self.replace_with(other);
        let location = Location {
            path: self.path.replace(path),
            links: std::mem::replace(&mut self.location, links),
        };
        if self.recording
            && let Some(step) = self.undo.last_mut()
        {
            step.location.get_or_insert(location);
        }
        self.dirty = false;
    }

    pub fn undo(&mut self) -> bool {
        let Some(mut step) = self.undo.pop() else {
            return false;
        };
        self.exchange(&mut step);
        self.redo.push(step);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(mut step) = self.redo.pop() else {
            return false;
        };
        self.exchange(&mut step);
        self.undo.push(step);
        true
    }

    fn exchange(&mut self, step: &mut Checkpoint) {
        use std::mem::swap;
        let at_end = self.rollback() == self.document.features.len();
        swap(&mut self.document, &mut step.document);
        swap(&mut self.program, &mut step.program);
        swap(&mut self.brep_scope, &mut step.scope);
        if let Some(location) = &mut step.location {
            swap(&mut self.path, &mut location.path);
            swap(&mut self.location, &mut location.links);
        }
        self.rollback = if at_end {
            self.document.features.len()
        } else {
            self.rollback.min(self.document.features.len())
        };
        self.prune_stale_view_refs();
        self.invalidate_caches();
        self.dirty = true;
        self.revision += 1;
    }
}

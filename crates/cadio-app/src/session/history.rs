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

    pub(super) fn retain_declared_params_into(&self, target: &mut Session) {
        target.document.declared_params = self
            .document
            .declared_params
            .iter()
            .filter(|p| target.document.parameters.contains_key(&p.name))
            .cloned()
            .collect();
    }

    /// Mark a lightweight motion-playback edit without cloning an undo snapshot.
    /// During an active edit group (e.g. 60fps joint drag), keeps `authored_rust_source`
    /// and `declared_params` intact while clearing `ast_bindings` (avoiding per-frame DSL
    /// evals or stale spans); callers sync or invalidate `.rs` source once on edit completion.
    /// Outside an edit group, clears `.rs` metadata immediately so `doc.save` never writes stale
    /// source.
    pub(super) fn mark_motion_edited(&mut self) {
        self.redo.clear();
        self.document.ast_bindings = None;
        if self.editing {
            self.edit_dirty = true;
        } else {
            self.document.authored_rust_source = None;
            self.dirty = true;
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// Synchronize `authored_rust_source`, `ast_bindings`, and `declared_params` once after
    /// a completed joint drag so `.rs` saves stay exact with zero per-frame DSL eval overhead.
    pub fn sync_motion_param_to_authored_source(&mut self, name: Option<&str>, value: f64) {
        if let Some(param) = name
            && let Some(src) = self.document.authored_rust_source.clone()
            && let Ok(rewritten) = cadio_design::rewrite_param_literal(&src, param, value)
            && let Ok(evaluated) = cadio_design::eval_rust_dsl(&rewritten)
            && super::focus_params::program_matches_preview(
                &self.program,
                &evaluated.document.program,
            )
        {
            self.document.authored_rust_source = Some(rewritten);
            self.document.ast_bindings = Some(evaluated.bindings);
            self.document.declared_params = evaluated.declared_params;
        } else {
            self.document.authored_rust_source = None;
            self.document.ast_bindings = None;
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

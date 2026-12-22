use super::Workbench;
use crate::session::program;
use std::path::{Path, PathBuf};

pub(super) struct Recovery {
    directory: PathBuf,
    offered: bool,
    writer: Option<u64>,
}

impl Workbench {
    /// An actual window owns recovery. Headless workbench tests can attach an isolated data directory.
    pub fn enable_recovery(&mut self) {
        let directory = program::data_dir();
        let offered = Path::new(&program::autosave_path_in(&directory)).is_file();
        self.recovery = Some(Recovery {
            directory,
            offered,
            writer: None,
        });
    }

    pub(super) fn clear_saved_recovery(&mut self, tab: u64) {
        if let Some(recovery) = &mut self.recovery
            && recovery.writer == Some(tab)
        {
            let _ = std::fs::remove_file(program::autosave_path_in(&recovery.directory));
            recovery.writer = None;
        }
    }

    pub fn recovery_offered(&self) -> bool {
        self.recovery.as_ref().is_some_and(|r| r.offered)
    }

    pub(super) fn save_recovery(&mut self, index: usize) {
        let Some(recovery) = &mut self.recovery else {
            return;
        };
        let tab = &self.tabs[index];
        if recovery.offered || !tab.session.is_dirty() {
            return;
        }
        match program::autosave_at(&recovery.directory, &tab.session) {
            Ok(_) => recovery.writer = Some(tab.id),
            Err(error) => self.status = format!("Could not save recovery file: {error}"),
        }
    }

    /// Persist a recovery snapshot for the active tab if it has unsaved edits.
    pub(in crate::shell_nsh) fn save_active_recovery(&mut self) {
        self.save_recovery(self.active);
    }

    /// Mirror `Workbench::call_with_policy`'s preview cleanup and optional recovery save
    /// after a successful fast-path motion edit.
    pub(in crate::shell_nsh) fn finish_fast_motion_edit(&mut self, save_recovery: bool) {
        self.end_task_preview();
        self.clear_sweep();
        if self.mate_preview.take().is_some() {
            self.clear_task_scene();
        }
        self.cancel_gizmo();
        self.cancel_source_scrub();
        if save_recovery {
            self.save_active_recovery();
        }
    }

    pub(super) fn after_edit(&mut self, id: &str, before: (u64, u64)) {
        let tab = &self.tabs[self.active];
        let Some(recovery) = &mut self.recovery else {
            return;
        };
        match id {
            "doc.discard_recovery" => {
                recovery.offered = false;
                recovery.writer = None;
            }
            "doc.recover" => {
                recovery.offered = false;
                recovery.writer = Some(tab.id);
            }
            "doc.save" if recovery.writer == Some(tab.id) => {
                self.clear_saved_recovery(tab.id);
            }
            _ if before.0 == tab.id && before.1 != tab.session.revision() => {
                self.save_recovery(self.active);
            }
            _ => {}
        }
    }
}

//! Patch review, document comparison, and rollback preview state.
use crate::review::PendingPatchReview;
use serde_json::Value;

pub(super) struct RollbackPreview {
    pub sequence: u64,
    pub scene: Vec<cadio_viewer::SceneEntity>,
    pub bore: Option<PreviewBore>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct PreviewBore {
    pub face: usize,
    pub origin: cadio_viewer::Vec3,
    pub diameter: f32,
}

#[derive(Default)]
pub(super) struct ReviewPanel {
    pub(super) open: bool,
    pub(super) pending: Option<PendingPatchReview>,
    pub(super) comparison: Option<Value>,
    pub(super) rollback_preview: Option<RollbackPreview>,
    pub(super) generation: u64,
    pub(super) comparison_generation: u64,
}

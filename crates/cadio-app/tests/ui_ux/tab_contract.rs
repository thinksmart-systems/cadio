//! An existing path, undo stack, geometry, selection and camera have the same
//! observable tab semantics across window and command entry points.
use cadio_app::session::Session;
use serde_json::{Value, json};

pub(super) fn reopened_existing(response: &Value) {
    assert_eq!(response["count"], json!(2));
    assert_eq!(response["active"], json!(0));
    assert_eq!(response["created"], json!(false));
    assert_eq!(response["switched"], json!(true));
}
pub(super) fn restored(
    session: &Session,
    features: usize,
    undo: usize,
    selected: &[String],
    yaw: f32,
) {
    assert_eq!(session.features().len(), features);
    assert_eq!(session.undo_depth(), undo);
    assert_eq!(session.selected_feature_ids(), selected);
    assert!((session.view().camera().yaw() - yaw).abs() < 1e-4);
}

pub(super) struct TempDirGuard(pub(super) std::path::PathBuf);

impl TempDirGuard {
    pub(super) fn new(prefix: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "cadio-w28-tabs-{prefix}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

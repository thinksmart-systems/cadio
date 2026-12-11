use cadio_app::{session::program, shell_nsh::state::Workbench};
use serde_json::json;
use std::path::Path;

#[test]
fn dirty_model_survives_restart_and_saving_the_recovered_tab_clears_its_offer() {
    let dir = std::env::temp_dir().join(format!("cadio-native-recovery-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    program::with_data_dir(&dir, || {
        let path = program::autosave_path();
        let mut first = Workbench::new();
        first.enable_recovery();
        first.call("doc.create_cylinder", json!({})).unwrap();
        assert!(Path::new(&path).is_file());
        drop(first);

        let mut next = Workbench::new();
        next.enable_recovery();
        assert!(next.recovery_offered());
        next.call("doc.recover", json!({})).unwrap();
        assert!(!next.recovery_offered());
        assert_eq!(next.session().features().len(), 1);
        next.call("doc.save", json!({"path":dir.join("part.cadio")}))
            .unwrap();
        assert!(!Path::new(&path).exists());
        assert!(dir.join("part.cadio").is_file());
    });
    std::fs::remove_dir_all(dir).unwrap();
}

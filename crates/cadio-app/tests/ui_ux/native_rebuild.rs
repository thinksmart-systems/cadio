use cadio_app::shell_nsh::state::Workbench;
use serde_json::json;

#[test]
fn cancel_or_edit_during_rebuild_keeps_the_live_document() {
    let mut w = Workbench::new();
    w.call("doc.create_body", json!({})).unwrap();
    let generation = w
        .call("ui.rebuild_async", json!({"delay_ms":100}))
        .unwrap()
        .result["generation"]
        .clone();
    assert!(generation.as_u64().unwrap() > 0);
    assert_eq!(
        w.call("ui.rebuild_cancel", json!({})).unwrap().result["generation"],
        generation
    );
    w.call("ui.rebuild_async", json!({"delay_ms":100})).unwrap();
    w.call("doc.create_cylinder", json!({})).unwrap();
    w.pump_rebuilds();
    assert_eq!(
        w.call("observe.ui", json!({})).unwrap().result["rebuild"]["phase"],
        "cancelled"
    );
    assert_eq!(w.session().features().len(), 2);
}

#[test]
fn background_completion_belongs_to_the_submitting_tab() {
    let mut w = Workbench::new();
    w.call("doc.create_body", json!({})).unwrap();
    w.call("ui.rebuild_async", json!({"delay_ms":20})).unwrap();
    w.call("ui.new_tab", json!({})).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !w.pump_rebuilds() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(w.session().features().is_empty());
    w.call("ui.switch_tab", json!({"index":0})).unwrap();
    while w.call("observe.ui", json!({})).unwrap().result["rebuild"]["phase"] != "completed" {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
        w.pump_rebuilds();
    }
    assert_eq!(w.session().features().len(), 1);
}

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
    w.call("doc.create_body", json!({"above":10.})).unwrap();
    let line = cadio_app::session::program::save(w.session())
        .to_text()
        .lines()
        .position(|s| s.contains("doc.create_body"))
        .unwrap()
        + 1;
    w.call("ui.source_mode", json!({"mode":"program"})).unwrap();
    w.call("ui.source_scrub", json!({"line":line,"nth":0,"value":30.}))
        .unwrap();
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
    assert_eq!(
        w.call("ui.source_scrub_cancel", json!({})).unwrap().result["cancelled"],
        false
    );
}

#[test]
fn a_background_rebuild_resolves_links_beside_the_submitting_document() {
    let dir = super::tab_contract::TempDirGuard::new("linked-rebuild");
    let mut part = Workbench::new();
    part.call(
        "doc.create_body",
        json!({"width":10,"height":10,"below":2,"above":2}),
    )
    .unwrap();
    part.call("doc.save", json!({"path":dir.0.join("motor.cadio")}))
        .unwrap();
    let mut w = Workbench::new();
    w.call("doc.save", json!({"path":dir.0.join("assembly.cadio")}))
        .unwrap();
    w.call(
        "doc.link_component",
        json!({"path":"motor.cadio","definition":"motor","place":true,"x":80}),
    )
    .unwrap();
    finish(&mut w, json!({}));
    let motor = w
        .session()
        .features()
        .iter()
        .find(|f| f.occurrence().is_some())
        .unwrap();
    assert_eq!(motor.placement.x, 80.);
    assert!((motor.volume().unwrap() - 400.).abs() < 1e-7);
    let undo = w.session().undo_depth();
    let mut changed = Workbench::new();
    changed
        .call(
            "doc.create_body",
            json!({"width":20,"height":10,"below":2,"above":2}),
        )
        .unwrap();
    changed
        .call("doc.save", json!({"path":dir.0.join("motor.cadio")}))
        .unwrap();
    finish(&mut w, json!({}));
    let volume = |w: &Workbench| {
        w.session()
            .features()
            .iter()
            .find(|f| f.occurrence().is_some())
            .unwrap()
            .volume()
            .unwrap()
    };
    assert_eq!(w.session().undo_depth(), undo + 1);
    assert!((volume(&w) - 800.).abs() < 1e-7);
    w.call("doc.undo", json!({})).unwrap();
    assert!((volume(&w) - 400.).abs() < 1e-7);
}

fn finish(w: &mut Workbench, params: serde_json::Value) {
    w.call("ui.rebuild_async", params).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        w.pump_rebuilds();
        let progress = w.call("observe.ui", json!({})).unwrap().result["rebuild"].clone();
        if progress["phase"] == "completed" {
            break;
        }
        assert!(
            progress["phase"] != "failed" && std::time::Instant::now() < deadline,
            "{progress}"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn rebuilding_the_saved_model_preserves_source_and_redo_but_an_edit_is_undoable() {
    let dir = super::tab_contract::TempDirGuard::new("refresh");
    let mut w = Workbench::new();
    let source = "use cadio_design::Part;
pub fn plate() -> Part { let span = 60.0; Part::new(\"plate\").box_(\"blank\",span,36.0,4.0,4.0) }";
    w.call("doc.apply_rust_dsl", json!({"source":source}))
        .unwrap();
    w.call("doc.create_body", json!({})).unwrap();
    w.call("doc.undo", json!({})).unwrap();
    let path = dir.0.join("plate.cadio");
    w.call("doc.save", json!({"path":path})).unwrap();
    let state = |w: &Workbench| {
        (
            w.session().revision(),
            w.session().undo_depth(),
            w.session().redo_depth(),
            w.session().is_dirty(),
        )
    };
    let before = state(&w);
    assert_eq!(before.2, 1);
    assert!(!before.3);
    assert_eq!(w.session().authored_rust_source(), Some(source));
    finish(&mut w, json!({}));
    assert_eq!(state(&w), before);
    assert_eq!(w.session().authored_rust_source(), Some(source));
    assert!(w.session().ast_bindings().is_some());
    w.call("doc.open", json!({"path":path})).unwrap();
    let opened = state(&w);
    let text = std::fs::read_to_string(path).unwrap();
    finish(&mut w, json!({"text":text}));
    assert_eq!(state(&w), opened);
    let edit = text.replace("span = 60.0", "span = 62.0");
    assert_ne!(text, edit);
    finish(&mut w, json!({"text":edit}));
    assert_eq!(state(&w), (opened.0 + 1, opened.1 + 1, 0, true));
    assert_eq!(w.session().evaluated_parameters()["span"], 62.);
    w.call("doc.undo", json!({})).unwrap();
    assert_eq!(w.session().evaluated_parameters()["span"], 60.);
}

#[test]
fn variant_descriptions_survive_save_open_and_background_evaluation() {
    let dir = super::tab_contract::TempDirGuard::new("configuration-rebuild");
    let path = dir.0.join("mount.cadio");
    let mut w = Workbench::new();
    let text = "宽板  | 机座 \"L\" = 70\n右装";
    for (cmd, params) in [
        (
            "doc.create_body",
            json!({"width":60,"height":36,"below":4,"above":4}),
        ),
        ("doc.set_parameter", json!({"name":"span","expr":"60"})),
        (
            "doc.bind_parameter",
            json!({"target":"h1.width","expr":"span"}),
        ),
        (
            "doc.set_configuration",
            json!({"name":"wide","parameters":{"span":68},"description":text}),
        ),
        ("doc.activate_configuration", json!({"name":"wide"})),
        (
            "doc.set_configuration",
            json!({"name":"wide","parameters":{"span":70}}),
        ),
        ("doc.save", json!({"path":path})),
    ] {
        w.call(cmd, params).unwrap();
    }
    let mut w = Workbench::new();
    w.call("doc.open", json!({"path":path})).unwrap();
    finish(&mut w, json!({}));
    let table = w.call("observe.configurations", json!({})).unwrap().result;
    assert_eq!(table["active"], "wide");
    assert_eq!(table["configurations"][0]["description"], text);
    assert_eq!(
        w.call("observe.report", json!({})).unwrap().result["volume"],
        20160.
    );
}

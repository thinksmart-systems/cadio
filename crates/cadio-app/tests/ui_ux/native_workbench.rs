use cadio_app::shell_nsh::state::Workbench;
use serde_json::json;

#[test]
fn switching_documents_preserves_independent_undo_and_dirty_close_protection() {
    let mut bench = Workbench::new();
    bench.call("doc.create_body", json!({})).unwrap();
    bench.call("ui.new_tab", json!({})).unwrap();
    assert!(bench.session().features().is_empty());
    assert_eq!(bench.session().undo_depth(), 0);

    bench.call("ui.switch_tab", json!({"index": 0})).unwrap();
    assert_eq!(bench.session().features().len(), 1);
    assert!(bench.call("ui.close_tab", json!({"index": 0})).is_err());
    bench.call("doc.undo", json!({})).unwrap();
    assert!(bench.session().features().is_empty());
    bench.call("doc.redo", json!({})).unwrap();
    assert_eq!(bench.session().features().len(), 1);
}

#[test]
fn task_drafts_cancel_cleanly_and_commit_a_single_undoable_body() {
    let mut bench = Workbench::new();
    let begin =
        json!({"command": "doc.create_cylinder", "params": {"radius": 4.0, "height": 10.0}});
    bench.call("ui.task", begin.clone()).unwrap();
    assert!(bench.session().features().is_empty());
    assert!(bench.session().pending().unwrap().body.is_some());
    assert_eq!(bench.session().scene().len(), 1);
    bench.call("ui.task_cancel", json!({})).unwrap();
    assert_eq!(bench.session().undo_depth(), 0);
    assert!(bench.session().scene().is_empty());

    bench.call("ui.task", begin).unwrap();
    bench
        .call("ui.task_param", json!({"key":"height","value":"5"}))
        .unwrap();
    bench.call("ui.task_commit", json!({})).unwrap();
    let volume = bench.session().features()[0].volume().unwrap();
    assert!((volume - 80.0 * std::f64::consts::PI).abs() < 1e-6);
    assert_eq!(bench.session().undo_depth(), 1);
}

#[test]
fn only_the_owner_publishes_pending_body_controls() {
    use super::native_gestures::Mounted;
    let mut app = Mounted::new(Workbench::new());
    app.call("doc.begin_body", json!({})).unwrap();
    assert!(app.handles().iter().any(|h| h.name == "panel:commit"));
    app.press("panel:cancel").unwrap();
    app.call("ui.task", json!({"command":"doc.create_cylinder"}))
        .unwrap();
    let handles = app.handles();
    assert!(handles.iter().any(|h| h.name == "task:commit"));
    assert!(
        !handles
            .iter()
            .any(|h| h.name == "panel:commit" || h.name == "panel:cancel")
    );
    app.press("task:commit").unwrap();
    assert!(!app.handles().iter().any(|h| h.name == "task:commit"));
}

#[test]
fn a_new_task_replaces_the_standalone_body_preview() {
    let mut bench = Workbench::new();
    for (command, params, pending_command, cancel) in [
        (
            "ui.task",
            json!({"command":"doc.create_body"}),
            Some("doc.create_body"),
            "ui.task_cancel",
        ),
        (
            "ui.task",
            json!({"command":"doc.create_cylinder"}),
            Some("doc.create_cylinder"),
            "ui.task_cancel",
        ),
        (
            "ui.task",
            json!({"command":"doc.create_slot"}),
            None,
            "ui.task_cancel",
        ),
        ("ui.begin_mirror", json!({}), None, "ui.begin_mirror"),
    ] {
        bench.call("doc.begin_body", json!({})).unwrap();
        assert!(bench.session().pending().is_some());
        assert!(bench.call("ui.task", json!({"command":"ui.task"})).is_err());
        assert!(bench.session().pending().is_some());

        bench.call(command, params).unwrap();
        assert_eq!(
            bench.session().pending().map(|p| p.label()),
            pending_command
        );
        let params = if cancel == "ui.task_cancel" {
            json!({})
        } else {
            json!({"cancel":true})
        };
        bench.call(cancel, params).unwrap();
        assert!(bench.session().pending().is_none());
        assert!(bench.session().features().is_empty());
        assert_eq!(bench.session().undo_depth(), 0);
    }
}

#[test]
fn direct_pending_body_commands_release_the_owning_task() {
    let mut bench = Workbench::new();
    for command in ["doc.commit_body", "doc.cancel_body"] {
        bench
            .call("ui.task", json!({"command":"doc.create_cylinder"}))
            .unwrap();
        if command == "doc.commit_body" {
            assert!(
                bench
                    .call("ui.task_param", json!({"key":"radius","value":"-"}))
                    .is_err()
            );
            assert!(bench.call("doc.commit_body", json!({})).is_err());
            bench
                .call("ui.task_param", json!({"key":"radius","value":4.}))
                .unwrap();
        }
        bench.call(command, json!({})).unwrap();
        assert!(
            bench
                .call("ui.task_preview", json!({"enabled":false}))
                .is_err()
        );
    }
    assert_eq!(bench.session().features().len(), 1);
    bench
        .call(
            "ui.begin_mirror",
            json!({"id":"f1","offset":12.,"plane":"yz"}),
        )
        .unwrap();
    assert!(bench.task_preview_scene().is_some());
    bench.call("doc.begin_body", json!({})).unwrap();
    assert!(bench.task_preview_scene().is_none());
    assert_eq!(
        bench.session().pending().unwrap().recipe.command,
        "doc.create_body"
    );
}

#[test]
fn failed_open_preserves_dirty_tab_and_reopening_focuses_existing_document() {
    let tmp = super::tab_contract::TempDirGuard::new("native-open");
    cadio_app::session::program::with_data_dir(&tmp.0, || {
        use std::path::Path;
        let gallery = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/gallery");
        let file = gallery.join("l_bracket.cadio");
        let mut bench = Workbench::new();
        bench.call("doc.create_body", json!({})).unwrap();
        assert!(
            bench
                .open_path(Path::new("/no/such/cadio-nsh-fixture.cadio"))
                .is_err()
        );
        assert!(bench.session().is_dirty());
        assert_eq!(
            bench.call("observe.tabs", json!({})).unwrap().result["count"],
            1
        );
        bench.open_path(&file).unwrap();
        assert_eq!(
            bench.call("observe.tabs", json!({})).unwrap().result["count"],
            2
        );
        bench.call("ui.switch_tab", json!({"index":0})).unwrap();
        let tab = bench.open_path(&file).unwrap().result;
        assert_eq!(
            (tab["active"].as_u64(), tab["count"].as_u64()),
            (Some(1), Some(2))
        );
    });
}

#[test]
fn opening_a_file_preserves_the_sketch_in_an_untitled_tab() {
    let tmp = super::tab_contract::TempDirGuard::new("open-during-sketch");
    cadio_app::session::program::with_data_dir(&tmp.0, || {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/gallery/l_bracket.cadio");
        let mut bench = Workbench::new();
        let original_view = *bench.session().view().camera();
        bench
            .call("sketch.begin", json!({"plane":"xy","tool":"line"}))
            .unwrap();
        bench.call("sketch.input", json!({"value":"0,0"})).unwrap();

        let opened = bench.open_path(&file).unwrap().result;
        assert_eq!(opened["count"], 2);
        assert_eq!(opened["active"], 1);
        assert!(bench.call("observe.sketch", json!({})).unwrap().result["point_count"].is_null());

        bench.call("ui.switch_tab", json!({"index":0})).unwrap();
        assert!(bench.session().path().is_none());
        for xy in ["10,0", "10,5", "0,5"] {
            bench.call("sketch.input", json!({"value":xy})).unwrap();
        }
        bench.call("sketch.close", json!({})).unwrap();
        assert_eq!(bench.session().features().len(), 1);
        assert_eq!(*bench.session().view().camera(), original_view);
    });
}

#[test]
fn replacing_a_document_clears_its_draft_and_cancels_its_rebuild() {
    let mut bench = Workbench::new();
    bench
        .call("sketch.begin", json!({"plane":"xy","tool":"line"}))
        .unwrap();
    bench.call("sketch.input", json!({"value":"0,0"})).unwrap();
    assert!(
        bench
            .call(
                "doc.open",
                json!({"path":"/no/such/cadio-nsh-fixture.cadio"})
            )
            .is_err()
    );
    assert_eq!(
        bench.call("observe.sketch", json!({})).unwrap().result["point_count"],
        1
    );

    bench
        .call("ui.rebuild_async", json!({"delay_ms":100}))
        .unwrap();
    bench.call("doc.new", json!({})).unwrap();
    assert!(bench.call("observe.sketch", json!({})).unwrap().result["point_count"].is_null());
    assert_eq!(
        bench.call("observe.ui", json!({})).unwrap().result["rebuild"]["phase"],
        "cancelled"
    );
}

#[test]
fn mounted_ribbon_uses_published_controls_and_the_same_cylinder_command_as_the_registry() {
    use nsh_core::prelude::*;
    use nsh_ui_sdk::{AgentCoreHarness, AgentStep};
    let (mut harness, state) =
        AgentCoreHarness::mount_with_tokens(Some(cadio_app::theme::nsh::default_tokens()), || {
            let state = std::rc::Rc::new(std::cell::RefCell::new(Workbench::pro()));
            (
                cadio_app::shell_nsh::workbench(state.clone(), signal(0_u64), view()),
                state,
            )
        });
    let press = |harness: &mut AgentCoreHarness, id: &str| {
        let reply = harness.act(&[AgentStep::new(id, "press")]);
        assert!(reply[0].ok, "{id} {reply:?}");
    };
    let mounted = |harness: &mut AgentCoreHarness, id: &str| {
        // Agent snapshots use transient cN refs. Resolve the published id without mutating it.
        harness.act(&[AgentStep::new(id, "probe-existence")])[0].error
            != Some(nsh_ui_sdk::AgentErrorCode::NotFound)
    };
    press(&mut harness, "cadio.workspace:ribbon");
    press(&mut harness, "cadio.toolbar:dropdown:boolean");
    assert!(mounted(&mut harness, "cadio.toolbar:doc.combine_union"));
    press(&mut harness, "cadio.toolbar:dropdown:boolean");
    assert!(!mounted(&mut harness, "cadio.toolbar:doc.combine_union"));
    press(&mut harness, "cadio.ribbon:tab:Inspect");
    press(&mut harness, "cadio.toolbar:ui.toggle_measure");
    press(&mut harness, "cadio.ribbon:tab:Model");
    press(&mut harness, "cadio.toolbar:doc.create_cylinder");
    assert_eq!(state.borrow().session().features().len(), 1);
    let tmp = super::tab_contract::TempDirGuard::new("native-ribbon-export");
    let doc = tmp.0.join("cylinder.cadio");
    cadio_app::session::program::with_data_dir(&tmp.0, || {
        state
            .borrow_mut()
            .call("doc.save", json!({"path":doc}))
            .unwrap();
        press(&mut harness, "cadio.appbar:switcher");
        press(&mut harness, "cadio.appbar:export");
        press(&mut harness, "cadio.toolbar:doc.export_step");
        assert!(
            std::fs::read_to_string(doc.with_extension("step"))
                .unwrap()
                .starts_with("ISO-10303-21")
        );
    });
    assert!(!mounted(&mut harness, "cadio.toolbar:doc.export_step"));
    press(&mut harness, "cadio.appbar:undo");
    assert!(state.borrow().session().features().is_empty());
    press(&mut harness, "cadio.appbar:palette");
    assert!(mounted(&mut harness, "cadio.palette:view.fit"));
}

#[test]
fn opening_a_second_gallery_preserves_the_original_document_selection_and_camera() {
    let tmp = super::tab_contract::TempDirGuard::new("native-open");
    cadio_app::session::program::with_data_dir(&tmp.0, || {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/gallery");
        let mut bench = Workbench::new();
        bench.open_path(&dir.join("l_bracket.cadio")).unwrap();
        let before = bench.session().features().len();
        let depth = bench.session().undo_depth();
        bench.call("doc.create_cylinder", json!({})).unwrap();
        bench.call("select.entity", json!({"entity":"f1"})).unwrap();
        bench.call("view.named", json!({"name":"front"})).unwrap();
        let yaw = bench.session().view().camera().yaw();
        bench.open_path(&dir.join("bolted_flange.cadio")).unwrap();
        bench.call("view.named", json!({"name":"top"})).unwrap();
        let reopened = bench
            .open_path(&dir.join("../gallery/l_bracket.cadio"))
            .unwrap();
        super::tab_contract::reopened_existing(&reopened.result);
        super::tab_contract::restored(bench.session(), before + 1, depth + 1, &["f1".into()], yaw);
    });
}

#[test]
fn source_draft_survives_switch_and_invalid_replay_preserves_the_document() {
    let mut bench = Workbench::new();
    bench.call("doc.create_cylinder", json!({})).unwrap();
    let before = bench.session().revision();
    bench
        .call("ui.set_text", json!({"text":"this is not a document"}))
        .unwrap();
    bench.call("ui.new_tab", json!({})).unwrap();
    bench.call("ui.switch_tab", json!({"index":0})).unwrap();
    assert!(bench.call("doc.load_text", json!({})).is_err());
    assert_eq!(bench.session().revision(), before);
    assert_eq!(bench.session().features().len(), 1);
    assert!(bench.call("ui.close_tab", json!({"index":0})).is_err());
}

#[test]
fn closing_a_native_xy_outline_builds_exact_geometry_and_one_undo_frame() {
    let mut workbench = Workbench::new();
    workbench
        .call("sketch.begin", json!({"plane":"xy","tool":"line"}))
        .unwrap();
    workbench
        .call("sketch.set_depth", json!({"depth":3.0}))
        .unwrap();
    for xy in ["0,0", "10,0", "10,5", "0,5"] {
        workbench.call("sketch.input", json!({"value":xy})).unwrap();
    }
    assert!(workbench.session().features().is_empty());
    workbench.call("sketch.close", json!({})).unwrap();
    assert!((workbench.session().features()[0].volume().unwrap() - 150.).abs() < 1e-8);
    assert_eq!(workbench.session().undo_depth(), 1);
    workbench.call("doc.undo", json!({})).unwrap();
    assert!(workbench.session().features().is_empty());
}

#[test]
fn closing_the_palette_preserves_selection_for_the_next_edit() {
    let mut w = Workbench::new();
    w.call("doc.create_body", json!({})).unwrap();
    w.call("select.entity", json!({"entity":"f1"})).unwrap();
    w.call("ui.palette", json!({})).unwrap();
    assert_eq!(
        w.call("ui.escape", json!({})).unwrap().result["escaped"],
        "palette"
    );
    assert_eq!(w.session().selected_feature_ids(), vec![String::from("f1")]);
}

#[test]
fn a_rectangle_on_the_top_face_commits_a_flush_boss_and_restores_the_original_view() {
    let mut w = Workbench::new();
    assert!(w.call("sketch.begin", json!({"on_face":true})).is_err());
    w.call(
        "doc.create_body",
        json!({"width":20.,"height":10.,"below":5.,"above":5.}),
    )
    .unwrap();
    let before = *w.session().view().camera();
    let body = w.session().features()[0].body.as_ref().unwrap();
    let top=body.shells[0].faces.iter().position(|f|matches!(body.surface(f.surface),Some(cadio_model::SurfaceDef::Plane{normal,origin}) if normal.z.abs()>0.9 && origin.z>0.)).unwrap();
    w.call("select.face", json!({"entity":"f1","index":top}))
        .unwrap();
    let opened = w
        .call("sketch.begin", json!({"on_face":true,"tool":"rect"}))
        .unwrap();
    assert_eq!(opened.result["at"], 5.);
    w.call("sketch.input", json!({"value":"-4,-2"})).unwrap();
    let boss = w.call("sketch.input", json!({"value":"8x4"})).unwrap();
    assert_eq!(boss.result["id"], "f2");
    super::sketch_contract::assert_flush_boss(w.session(), "f2");
    assert_eq!(*w.session().view().camera(), before);
}

#[test]
fn save_then_reopen_replays_the_same_body_and_leaves_the_new_tab_clean() {
    let tmp = super::tab_contract::TempDirGuard::new("native-save");
    cadio_app::session::program::with_data_dir(&tmp.0, || {
        let path = tmp.0.join("part.cadio");
        let mut w = Workbench::new();
        w.call("doc.create_cylinder", json!({"radius":3.,"height":7.}))
            .unwrap();
        w.call("doc.save", json!({"path":path})).unwrap();
        assert!(path.is_file());
        assert!(!w.session().is_dirty());
        w.call("ui.close_tab", json!({})).unwrap();
        w.open_path(&path).unwrap();
        assert!(!w.session().is_dirty());
        assert!(
            (w.session().features()[0].volume().unwrap() - 63. * std::f64::consts::PI).abs() < 1e-6
        );
    });
}

#[test]
fn closing_a_dirty_tab_through_a_mounted_control_requires_an_explicit_choice() {
    use nsh_core::prelude::*;
    use nsh_ui_sdk::{AgentCoreHarness, AgentStep};
    let (mut harness, state) =
        AgentCoreHarness::mount_with_tokens(Some(cadio_app::theme::nsh::default_tokens()), || {
            let state = std::rc::Rc::new(std::cell::RefCell::new(Workbench::pro()));
            state
                .borrow_mut()
                .call("doc.create_body", json!({}))
                .unwrap();
            (
                cadio_app::shell_nsh::workbench(state.clone(), signal(0), view()),
                state,
            )
        });
    let mut press = |name: &str| {
        let r = harness.act(&[AgentStep::new(format!("cadio.{name}"), "press")]);
        assert!(r[0].ok, "{r:?}");
    };
    press("appbar:switcher");
    press("appbar:tab:close:0");
    press("confirm:cancel");
    assert_eq!(state.borrow().session().features().len(), 1);
    press("appbar:switcher");
    press("appbar:tab:close:0");
    press("confirm:close");
    assert!(state.borrow().session().features().is_empty());
}

#[test]
fn an_invalid_numeric_draft_never_commits_a_default_or_previous_value() {
    let mut w = Workbench::new();
    w.call("ui.task", json!({"command":"doc.create_cylinder"}))
        .unwrap();
    assert!(
        w.call("ui.task_param", json!({"key":"radius","value":"-"}))
            .is_err()
    );
    assert!(w.call("ui.task_commit", json!({})).is_err());
    assert!(w.session().features().is_empty());
    w.call("ui.task_param", json!({"key":"radius","value":"3.5"}))
        .unwrap();
    w.call("ui.task_commit", json!({})).unwrap();
    assert_eq!(
        w.session().features()[0].recipe.as_ref().unwrap().params["radius"],
        3.5
    );
}

#[test]
fn a_slot_task_previews_without_editing_and_can_be_hidden_or_cancelled() {
    let mut w = Workbench::new();
    w.call(
        "ui.task",
        json!({"command":"doc.create_slot","params":{"length":15.,"width":4.,"height":3.}}),
    )
    .unwrap();
    assert_eq!(w.session().undo_depth(), 0);
    assert!(w.session().features().is_empty());
    assert_eq!(w.task_preview_scene().unwrap().len(), 1);
    w.call("ui.task_preview", json!({"enabled":false})).unwrap();
    assert!(w.task_preview_scene().is_none());
    w.call("ui.task_preview", json!({"enabled":true})).unwrap();
    assert_eq!(w.task_preview_scene().unwrap().len(), 1);
    w.call("ui.task_cancel", json!({})).unwrap();
    assert!(w.task_preview_scene().is_none());
    assert!(w.session().features().is_empty());
}

#[test]
fn variable_fillet_opens_with_the_selected_body_edge_and_default_radii() {
    use cadio_viewer::{EntityId, Pick, PickKind};

    for overrides in [json!({}), json!({"edge":0})] {
        let mut bench = Workbench::new();
        bench
            .call(
                "doc.create_body",
                json!({"width":24.,"height":18.,"above":4.,"below":4.}),
            )
            .unwrap();
        bench.session_mut().view_mut().selection_mut().apply_box(
            vec![Pick {
                entity: EntityId::new("f1"),
                kind: PickKind::Edge,
                index: 0,
                depth: 0.,
            }],
            false,
        );
        assert_eq!(bench.session().selected_body_edges("f1"), vec![0]);
        assert!(bench.session().selected_vertical_edges("f1").is_none());
        let undo = bench.session().undo_depth();

        bench
            .call(
                "ui.task",
                json!({"command":"doc.fillet_variable","params":overrides}),
            )
            .unwrap();
        assert!(bench.task_preview_scene().is_some());
        bench.call("ui.task_commit", json!({})).unwrap();

        let outcome = bench.session().program().last().unwrap();
        assert_eq!(outcome.command, "doc.fillet_variable");
        if overrides.get("edge").is_some() {
            assert_eq!(outcome.params["edge"], 0);
            assert!(outcome.params["edges"].is_null());
        } else {
            assert_eq!(outcome.params["edges"], json!([0]));
        }
        assert_eq!(outcome.params["r0"], 1.);
        assert_eq!(outcome.params["r1"], 2.);
        assert_eq!(bench.session().undo_depth(), undo + 1);
    }
}

#[test]
fn variable_fillet_can_pick_a_body_edge_after_opening_the_task() {
    use cadio_viewer::SceneCurve;
    let mut bench = Workbench::new();
    bench
        .call(
            "doc.create_body",
            json!({"width":24.,"height":18.,"above":4.,"below":4.}),
        )
        .unwrap();
    bench.session_mut().view_mut().set_viewport(800., 600.);
    bench.call("view.fit", json!({})).unwrap();
    bench.call("select.entity", json!({"entity":"f1"})).unwrap();
    bench
        .call("ui.task", json!({"command":"doc.fillet_variable"}))
        .unwrap();
    bench
        .call("select.filter", json!({"filter":"edges"}))
        .unwrap();
    let session = bench.session();
    let view = session.view();
    let (point, index) = session.scene()[0]
        .edges
        .iter()
        .find_map(|edge| {
            let SceneCurve::Line { from, to } = *edge else {
                return None;
            };
            let point = view
                .camera()
                .project((from + to) * 0.5, view.viewport())?
                .screen;
            let picked = session.pick_at(point.x, point.y)?;
            Some((point, picked.index))
        })
        .expect("visible box edge");

    bench
        .call(
            "select.at",
            json!({"x":point.x,"y":point.y,"additive":false}),
        )
        .unwrap();
    assert!(bench.task_preview_scene().is_some());
    bench.call("ui.task_commit", json!({})).unwrap();
    let outcome = bench.session().program().last().unwrap();
    assert_eq!(outcome.params["edges"], json!([index]));
}

#[test]
fn ordinary_fillet_uses_the_latest_vertical_edge_and_drops_it_when_retargeted() {
    use cadio_viewer::{EntityId, Pick, PickKind, SceneCurve};

    for retarget_body in [false, true] {
        let mut bench = Workbench::new();
        bench.call("doc.create_body", json!({})).unwrap();
        bench.session_mut().view_mut().set_viewport(800., 600.);
        bench.call("view.fit", json!({})).unwrap();
        bench
            .call("select.filter", json!({"filter":"edges"}))
            .unwrap();
        let session = bench.session();
        let view = session.view();
        let body = session.features()[0].body.as_ref().unwrap();
        let vertical = cadio_kernel::fillet::vertical_edges(body);
        let first_index = body.edges.iter().position(|e| e.id == vertical[0]).unwrap();
        let (point, vertical_index) = session.scene()[0]
            .edges
            .iter()
            .find_map(|edge| {
                let SceneCurve::Line { from, to } = *edge else {
                    return None;
                };
                let point = view
                    .camera()
                    .project((from + to) * 0.5, view.viewport())?
                    .screen;
                let picked = session.pick_at(point.x, point.y)?;
                let id = body.edges.get(picked.index)?.id;
                let index = vertical.iter().position(|&edge| edge == id)?;
                (index != 0).then_some((point, index))
            })
            .expect("a visible vertical edge other than the initial edge");
        bench.session_mut().view_mut().selection_mut().apply_box(
            vec![Pick {
                entity: EntityId::new("f1"),
                kind: PickKind::Edge,
                index: first_index,
                depth: 0.,
            }],
            false,
        );
        assert_eq!(bench.session().selected_vertical_edges("f1"), Some(vec![0]));
        bench
            .call(
                "ui.task",
                json!({"command":"doc.fillet","params":{"radius":1.}}),
            )
            .unwrap();
        if retarget_body {
            bench.call("doc.create_body", json!({"width":22.})).unwrap();
            bench
                .call("select.filter", json!({"filter":"both"}))
                .unwrap();
            bench.call("select.entity", json!({"entity":"f2"})).unwrap();
        } else {
            bench
                .call(
                    "select.at",
                    json!({"x":point.x,"y":point.y,"additive":false}),
                )
                .unwrap();
            assert_eq!(
                bench.session().selected_vertical_edges("f1"),
                Some(vec![vertical_index])
            );
        }
        assert!(bench.task_preview_scene().is_some());
        bench.call("ui.task_commit", json!({})).unwrap();
        let params = &bench.session().program().last().unwrap().params;
        if retarget_body {
            assert_eq!(params["id"], "f2");
            assert!(params["edges"].is_null());
        } else {
            assert_eq!(params["id"], "f1");
            assert_eq!(params["edges"], json!([vertical_index]));
        }
    }
}

#[test]
fn the_selected_plane_and_offset_are_real_edits_with_reversible_sketch_steps() {
    let mut w = Workbench::new();
    w.call("sketch.begin", json!({})).unwrap();
    w.call("sketch.plane", json!({"plane":"xz"})).unwrap();
    w.call("sketch.set_depth", json!({"depth":1.})).unwrap();
    for p in ["0,0", "4,0", "4,4", "0,4"] {
        w.call("sketch.input", json!({"value":p})).unwrap();
    }
    assert!(w.call("sketch.plane", json!({"plane":"yz"})).is_err());
    w.call("sketch.move_vertex", json!({"index":2,"x":8.,"y":4.}))
        .unwrap();
    assert_eq!(
        w.call("sketch.undo_point", json!({})).unwrap().result["undone"],
        true
    );
    w.call("sketch.offset", json!({"distance":1.})).unwrap();
    w.call("sketch.close", json!({})).unwrap();
    assert_eq!(w.session().undo_depth(), 1);
    assert!((w.session().features()[0].volume().unwrap() - 36.).abs() < 1e-8);
}

#[test]
fn typed_mirror_keeps_the_preview_uncommitted_and_commits_the_chosen_plane_once() {
    let mut w = Workbench::new();
    w.call("doc.create_body", json!({})).unwrap();
    let open = w
        .call(
            "ui.begin_mirror",
            json!({"id":"f1","offset":12.,"plane":"yz"}),
        )
        .unwrap();
    assert_eq!(open.result["active"], true);
    assert_eq!(open.result["offset"], 12.);
    assert_eq!(w.session().features().len(), 1);
    assert!(w.task_preview_scene().is_some());
    let out = w.call("ui.begin_mirror", json!({"commit":true})).unwrap();
    assert_eq!(out.result["committed"], true);
    assert_eq!(w.session().features().len(), 2);
    assert_eq!(w.session().undo_depth(), 2);
    w.call("doc.undo", json!({})).unwrap();
    assert_eq!(w.session().features().len(), 1);
}

#[test]
fn typed_task_preview_tracks_model_changes() {
    let mut bench = Workbench::new();
    bench.call("doc.create_body", json!({})).unwrap();
    bench
        .call(
            "ui.begin_mirror",
            json!({"id":"f1","offset":12.,"plane":"yz"}),
        )
        .unwrap();
    assert_eq!(bench.task_preview_scene().unwrap().len(), 2);
    bench.call("doc.create_cylinder", json!({})).unwrap();
    assert_eq!(bench.task_preview_scene().unwrap().len(), 3);
    assert_eq!(bench.session().features().len(), 2);
}

#[test]
fn starting_a_sketch_dismisses_the_previous_editing_task() {
    let mut bench = Workbench::new();
    bench.call("doc.create_body", json!({})).unwrap();
    bench
        .call(
            "ui.begin_mirror",
            json!({"id":"f1","offset":12.,"plane":"yz"}),
        )
        .unwrap();
    assert!(bench.task_preview_scene().is_some());
    assert!(
        bench
            .call("sketch.begin", json!({"plane":"invalid"}))
            .is_err()
    );
    assert!(bench.task_preview_scene().is_some());

    bench.call("sketch.begin", json!({"plane":"xy"})).unwrap();
    assert!(bench.task_preview_scene().is_none());
    for p in ["0,0", "4,0", "4,4", "0,4"] {
        bench.call("sketch.input", json!({"value":p})).unwrap();
    }
    bench.call("sketch.close", json!({})).unwrap();
    assert!(bench.task_preview_scene().is_none());
    assert_eq!(bench.session().features().len(), 2);

    bench
        .call("ui.task", json!({"command":"doc.create_cylinder"}))
        .unwrap();
    assert!(bench.session().pending().is_some());
    bench.call("sketch.rounded", json!({"plane":"xy"})).unwrap();
    assert!(bench.session().pending().is_none());
    assert!(bench.call("ui.task_commit", json!({})).is_err());
}

#[test]
fn the_two_pick_wizard_builds_a_real_mate_and_scalar_preview_is_one_undoable_edit() {
    let mut w = Workbench::new();
    for _ in 0..2 {
        w.call("doc.create_body", json!({})).unwrap();
    }
    let face = |w: &Workbench, body: usize, positive: bool| {
        let body = w.session().features()[body].body.as_ref().unwrap();
        body.shells[0].faces.iter().position(|f|matches!(body.surface(f.surface),Some(cadio_model::SurfaceDef::Plane{normal,..}) if if positive{normal.z>0.9}else{normal.z< -0.9})).unwrap()
    };
    let top = face(&w, 0, true);
    let bottom = face(&w, 1, false);
    let kind = serde_json::to_value(cadio_model::mate::MateKind::Slider { offset: 0. }).unwrap();
    w.call("ui.mate_wizard", json!({"id":"joint","kind":kind}))
        .unwrap();
    w.call("select.face", json!({"entity":"f1","index":top}))
        .unwrap();
    w.call("select.face", json!({"entity":"f2","index":bottom}))
        .unwrap();
    assert_eq!(
        w.call("ui.mate_wizard", json!({})).unwrap().result["step"],
        3
    );
    w.call("ui.mate_wizard", json!({"commit":true})).unwrap();
    let undo = w.session().undo_depth();
    w.call("ui.mate_preview", json!({"id":"joint","value":8.}))
        .unwrap();
    w.call("ui.isolate", json!({"id":"f2"})).unwrap();
    assert!(!w.task_preview_scene().unwrap()[0].visible);
    w.call("ui.unisolate", json!({})).unwrap();
    assert!(w.task_preview_scene().unwrap()[0].visible);
    assert_eq!(w.session().mates()[0].kind.scalar_value(), Some(0.));
    assert_eq!(w.session().undo_depth(), undo);
    w.call(
        "ui.mate_preview",
        json!({"id":"joint","commit":true,"value":8.}),
    )
    .unwrap();
    assert_eq!(w.session().undo_depth(), undo + 1);
    assert_eq!(w.session().mates()[0].kind.scalar_value(), Some(8.));
    w.call("doc.undo", json!({})).unwrap();
    assert_eq!(w.session().mates()[0].kind.scalar_value(), Some(0.));

    w.call("ui.mate_preview", json!({"id":"joint","value":6.}))
        .unwrap();
    assert!(w.task_preview_scene().is_some());
    w.call("doc.remove_mate", json!({"id":"joint"})).unwrap();
    assert!(w.session().mates().is_empty());
    assert!(w.task_preview_scene().is_none());
}

#[test]
fn switching_from_the_mate_wizard_restores_the_selection_before_starting_loft() {
    use cadio_viewer::PickFilter;
    let mut bench = Workbench::new();
    for _ in 0..2 {
        bench.call("doc.create_body", json!({})).unwrap();
    }
    bench.call("select.entity", json!({"entity":"f1"})).unwrap();
    let saved = bench.session().view().selection().picks().to_vec();
    assert_eq!(saved.len(), 1);
    bench.call("ui.mate_wizard", json!({})).unwrap();
    assert_eq!(
        bench.session().view().selection().filter(),
        PickFilter::Faces
    );

    let loft = bench.call("ui.begin_loft", json!({})).unwrap().result;
    assert_eq!(loft["sections"], json!(["f1"]));
    bench.call("ui.begin_loft", json!({"cancel":true})).unwrap();
    let selection = bench.session().view().selection();
    assert_eq!(selection.filter(), PickFilter::Both);
    assert_eq!(selection.picks(), saved);
}

#[test]
fn opening_a_document_during_the_mate_wizard_keeps_its_own_selection() {
    let tmp = super::tab_contract::TempDirGuard::new("open-during-mate");
    cadio_app::session::program::with_data_dir(&tmp.0, || {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/gallery/l_bracket.cadio");
        let mut bench = Workbench::new();
        bench.call("doc.create_body", json!({})).unwrap();
        bench.call("select.entity", json!({"entity":"f1"})).unwrap();
        bench.call("ui.mate_wizard", json!({})).unwrap();
        bench
            .call("doc.open", json!({"path":fixture,"discard":true}))
            .unwrap();

        assert!(bench.session().view().selection().picks().is_empty());

        let mut untitled = Workbench::new();
        untitled
            .call("select.filter", json!({"filter":"edges"}))
            .unwrap();
        untitled.call("ui.mate_wizard", json!({})).unwrap();
        let opened = untitled.open_path(&fixture).unwrap();
        assert_eq!(opened.result["count"], 1);
        assert_eq!(
            untitled.session().view().selection().filter(),
            cadio_viewer::PickFilter::Both
        );
    });
}

#[test]
fn specialized_cards_merge_options_stay_open_after_refusal_and_cancel_without_model_changes() {
    let mut w = Workbench::new();
    w.call(
        "doc.create_body",
        json!({"width":20.,"height":14.,"below":6.,"above":6.}),
    )
    .unwrap();
    w.call("select.entity", json!({"entity":"f1"})).unwrap();
    let before = w.session().undo_depth();
    for id in [
        "ui.begin_pattern",
        "ui.begin_chamfer",
        "ui.begin_draft",
        "ui.begin_loft",
        "ui.begin_push_pull",
    ] {
        assert_eq!(w.call(id, json!({})).unwrap().result["active"], true);
        assert_eq!(
            w.call(id, json!({"cancel":true})).unwrap().result["active"],
            false
        );
        assert_eq!(w.session().undo_depth(), before);
    }
    w.call(
        "ui.begin_draft",
        json!({"id":"f1","faces":[2],"neutral_plane":"xy","pull_direction":"z","angle_degrees":4.}),
    )
    .unwrap();
    assert!(w.task_preview_scene().is_some());
    assert_eq!(
        w.call("ui.begin_draft", json!({"commit":true}))
            .unwrap()
            .result["committed"],
        true
    );
    assert_eq!(w.session().undo_depth(), before + 1);
    w.call("doc.undo", json!({})).unwrap();
    w.call("ui.config_draft", json!({"name":"Assembly"}))
        .unwrap();
    assert_eq!(
        w.call("ui.config_draft", json!({"commit":true}))
            .unwrap()
            .result["committed"],
        true
    );
}

#[test]
fn picking_faces_after_opening_push_pull_or_draft_retargets_the_preview_and_apply() {
    for command in ["ui.begin_push_pull", "ui.begin_draft"] {
        let mut bench = Workbench::new();
        for width in [20., 30.] {
            bench
                .call(
                    "doc.create_body",
                    json!({"width":width,"height":14.,"below":6.,"above":6.}),
                )
                .unwrap();
        }
        bench.call("select.clear", json!({})).unwrap();
        let before = bench.session().undo_depth();
        bench.call(command, json!({})).unwrap();
        assert!(bench.task_preview_scene().is_none());

        bench
            .call("select.face", json!({"entity":"f1","index":2}))
            .unwrap();
        assert!(bench.task_preview_scene().is_some(), "{command}");
        bench.call("select.next", json!({})).unwrap();
        assert_eq!(bench.session().selected_feature_id(), Some("f2"));
        let retargeted = bench.call(command, json!({})).unwrap().result;
        assert_eq!(retargeted["id"], "f2");
        assert!(retargeted.get("faces").is_none());
        assert!(bench.task_preview_scene().is_none());
        bench
            .call("select.face", json!({"entity":"f2","index":3}))
            .unwrap();
        let preview = bench.task_preview_scene().expect(command).to_vec();
        assert_eq!(bench.session().undo_depth(), before);

        let result = bench.call(command, json!({"commit":true})).unwrap().result;
        assert_eq!(result["id"], "f2");
        assert_eq!(result["faces"], json!([3]));
        assert_eq!(bench.session().undo_depth(), before + 1);
        let scene = bench.session().scene();
        assert_eq!(preview.len(), scene.len());
        for (preview, committed) in preview.iter().zip(scene) {
            assert_eq!(preview.id, committed.id);
            assert_eq!(preview.faces, committed.faces);
        }
    }
}

#[test]
fn picking_an_edge_on_a_second_body_retargets_chamfer_and_replaces_its_seed() {
    use cadio_viewer::SceneCurve;

    let mut bench = Workbench::new();
    for width in [20., 30.] {
        bench
            .call(
                "doc.create_body",
                json!({"width":width,"height":14.,"below":6.,"above":6.}),
            )
            .unwrap();
    }
    bench.session_mut().view_mut().set_viewport(800., 600.);
    bench.call("view.fit", json!({})).unwrap();
    bench
        .call(
            "ui.begin_chamfer",
            json!({"id":"f1","edges":[0],"seed_edge":0,"face_a":0,"distance":1.}),
        )
        .unwrap();
    bench
        .call("select.filter", json!({"filter":"edges"}))
        .unwrap();
    let session = bench.session();
    let view = session.view();
    let (point, index) = session.scene()[1]
        .edges
        .iter()
        .find_map(|edge| {
            let SceneCurve::Line { from, to } = *edge else {
                return None;
            };
            let point = view
                .camera()
                .project((from + to) * 0.5, view.viewport())?
                .screen;
            let picked = session.pick_at(point.x, point.y)?;
            (picked.entity.to_string() == "f2").then_some((point, picked.index))
        })
        .expect("visible edge belonging to the second body");
    let before = bench.session().undo_depth();

    bench
        .call(
            "select.at",
            json!({"x":point.x,"y":point.y,"additive":false}),
        )
        .unwrap();
    assert!(bench.task_preview_scene().is_some());
    assert_eq!(bench.session().undo_depth(), before);
    let result = bench
        .call("ui.begin_chamfer", json!({"commit":true}))
        .unwrap()
        .result;
    assert_eq!(result["id"], "f2");
    assert_eq!(result["edges"], json!([index]));
    assert_eq!(result["seed_edge"], index);
    assert!(result["face_a"].is_null());
    assert_eq!(bench.session().undo_depth(), before + 1);
}

#[test]
fn edited_profiles_keep_identity_attachment_and_asymmetric_depth_with_persistent_constraints() {
    let mut w = Workbench::new();
    w.call(
        "doc.create_profile",
        json!({"points":[[0,0],[10,0],[10,6],[0,6]],"at":12.,"plane":"xy","below":2.,"above":4.}),
    )
    .unwrap();
    let before = w.session().undo_depth();
    w.call("sketch.edit", json!({"id":"f1"})).unwrap();
    w.call("sketch.constrain", json!({"kind":"horizontal","segment":0}))
        .unwrap();
    w.call("sketch.move_vertex", json!({"index":2,"x":12.,"y":6.}))
        .unwrap();
    let solved = w.call("sketch.solve", json!({})).unwrap().result;
    assert!(solved["dof"].is_number());
    w.call("sketch.close", json!({})).unwrap();
    assert_eq!(w.session().features().len(), 1);
    assert_eq!(w.session().undo_depth(), before + 1);
    let recipe = &w.session().features()[0].recipe.as_ref().unwrap().params;
    assert_eq!(
        (
            recipe["at"].as_f64(),
            recipe["below"].as_f64(),
            recipe["above"].as_f64()
        ),
        (Some(12.), Some(2.), Some(4.))
    );
    assert_eq!(w.session().sketch_constraints("f1").len(), 1);
    w.call("doc.undo", json!({})).unwrap();
    assert!(w.session().sketch_constraints("f1").is_empty());
}

#[test]
fn projecting_real_planar_edges_and_circular_faces_does_not_change_the_model() {
    let mut w = Workbench::new();
    w.call("doc.create_cylinder", json!({"radius":4.,"height":5.}))
        .unwrap();
    let body = w.session().features()[0].body.as_ref().unwrap();
    let face = body.shells[0]
        .faces
        .iter()
        .position(|f| {
            matches!(
                body.surface(f.surface),
                Some(cadio_model::SurfaceDef::Plane { .. })
            )
        })
        .unwrap();
    let revision = w.session().revision();
    w.call("sketch.begin", json!({"plane":"xy"})).unwrap();
    let p = w
        .call("sketch.project_picked", json!({"entity":"f1","face":face}))
        .unwrap()
        .result;
    assert!(p["circles"].as_u64().unwrap() > 0, "{p}");
    assert!(p["projected"].as_u64().unwrap() > 0, "{p}");
    w.call("sketch.cancel", json!({})).unwrap();
    assert_eq!(w.session().revision(), revision);
}

#[test]
fn freeform_drafts_display_splines_and_construction_and_commit_an_exact_arc() {
    let mut w = Workbench::new();
    w.call("sketch.rounded", json!({})).unwrap();
    w.call("sketch.set_depth", json!({"depth":2.})).unwrap();
    for v in ["10,0", "5,5", "0,0", "0,-2", "10,-2"] {
        w.call("sketch.input", json!({"value":v})).unwrap();
    }
    w.call(
        "sketch.add_spline",
        json!({"control_points":[[0.,4.],[3.,7.],[6.,4.]],"degree":2}),
    )
    .unwrap();
    w.call("sketch.construction", json!({"enabled":true}))
        .unwrap();
    for v in ["0,8", "5,8"] {
        w.call("sketch.input", json!({"value":v})).unwrap();
    }
    let info = w.call("observe.sketch", json!({})).unwrap().result;
    assert_eq!(info["splines"], 1);
    assert_eq!(info["construction"], 1);
    w.call("sketch.construction", json!({"enabled":false}))
        .unwrap();
    w.call("sketch.close", json!({})).unwrap();
    let volume = w.session().features()[0].volume().unwrap();
    assert!(
        (volume - (25. * std::f64::consts::PI + 40.)).abs() < 1e-7,
        "{volume}"
    );
}

#[test]
fn contour_edits_and_patterns_preserve_arc_geometry_and_commit_all_copies_as_one_edit() {
    let mut w = Workbench::new();
    w.call("sketch.begin", json!({"tool":"rect"})).unwrap();
    w.call("sketch.set_depth", json!({"depth":2.})).unwrap();
    for v in ["0,0", "10x8"] {
        w.call("sketch.input", json!({"value":v})).unwrap();
    }
    let original = w.session().features()[0].volume().unwrap();
    w.call("sketch.edit", json!({"id":"f1"})).unwrap();
    let rounded = w
        .call(
            "sketch.fillet",
            json!({"segment":0,"other_segment":1,"radius":2.}),
        )
        .unwrap()
        .result;
    assert_eq!(rounded["points"], 5);
    let pattern = w
        .call(
            "sketch.pattern_linear",
            json!({"direction":[1.,0.],"count":3,"spacing":20.}),
        )
        .unwrap()
        .result;
    assert_eq!(pattern["total_contours"], 2);
    w.call("sketch.close", json!({})).unwrap();
    assert_eq!(w.session().features().len(), 3);
    let vol = w.session().features()[0].volume().unwrap();
    assert!(vol < original);
    for f in w.session().features() {
        assert!((f.volume().unwrap() - vol).abs() < 1e-6);
    }
    w.call("edit.undo", json!({})).unwrap();
    assert_eq!(w.session().features().len(), 1);
    assert!((w.session().features()[0].volume().unwrap() - original).abs() < 1e-7);
}

#[test]
fn slot_geometry_stays_editable_until_finished_and_extrudes_two_exact_rounds() {
    let mut w = Workbench::new();
    w.call("sketch.begin", json!({"tool":"slot"})).unwrap();
    w.call("sketch.set_depth", json!({"depth":3.})).unwrap();
    w.call("sketch.input", json!({"value":"0,0"})).unwrap();
    w.call("sketch.input", json!({"value":"10x4"})).unwrap();
    assert!(w.session().features().is_empty());
    let info = w.call("observe.sketch", json!({})).unwrap().result;
    assert_eq!(info["tool"], "line");
    w.call("sketch.close", json!({})).unwrap();
    assert!(
        (w.session().features()[0].volume().unwrap() - 3. * (40. + 4. * std::f64::consts::PI))
            .abs()
            < 1e-7
    );
}

#[test]
fn a_sketch_circle_formula_is_saved_rebuilt_and_undoable_as_one_user_edit() {
    let mut w = Workbench::new();
    w.call("doc.set_parameter", json!({"name":"plate_w","expr":"20"}))
        .unwrap();
    let base = w.session().undo_depth();
    w.call("sketch.begin", json!({"tool":"circle"})).unwrap();
    w.call("sketch.input", json!({"value":"0,0"})).unwrap();
    for bad in ["=unknown", "=0", "=-5"] {
        assert!(w.call("sketch.input", json!({"value":bad})).is_err());
    }
    w.call(
        "sketch.input",
        json!({"value":"=plate_w / 2","commit":false}),
    )
    .unwrap();
    let id = w
        .call("sketch.input", json!({"value":"=plate_w / 2"}))
        .unwrap()
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(w.session().undo_depth(), base + 1);
    let measure = |w: &Workbench| w.session().document_feature(&id).unwrap().volume().unwrap();
    assert!((measure(&w) - 1000. * std::f64::consts::PI).abs() < 1e-6);
    let saved = cadio_app::session::program::save(w.session()).to_text();
    assert!(saved.contains("! bind ") && saved.contains("plate_w / 2"));
    w.call("doc.set_parameter", json!({"name":"plate_w","expr":"30"}))
        .unwrap();
    // The 2D solver iterates to the same 0.1 mm³ volume tolerance as the original circle-binding contract.
    let value = measure(&w);
    assert!(
        (value - 2250. * std::f64::consts::PI).abs() < 0.1,
        "recomputed volume {value}"
    );
    w.call("edit.undo", json!({})).unwrap();
    w.call("edit.undo", json!({})).unwrap();
    assert!(w.session().features().is_empty());
    assert!(w.session().bindings().is_empty());
}

#[test]
fn projected_sketch_endpoints_stay_fixed_during_native_edit_and_replay() {
    use cadio_model::Point2;

    let mut w = Workbench::new();
    w.call(
        "doc.create_body",
        json!({"width":20.,"height":10.,"below":1.,"above":1.}),
    )
    .unwrap();
    w.call("sketch.begin", json!({"plane":"xy"})).unwrap();
    let (link, [a, b]) = (0..12)
        .find_map(|edge| {
            let out = w
                .call("sketch.project_edge", json!({"entity":"f1","edge":edge}))
                .ok()?
                .result;
            let link = out["link"].clone();
            let endpoints: [Point2; 2] = serde_json::from_value(link["points"].clone()).ok()?;
            ((endpoints[0].distance(endpoints[1]) - 20.).abs() < 1e-9).then_some((link, endpoints))
        })
        .expect("a projected 20 mm edge");
    for point in [a, b, Point2::new(b.x, b.y + 4.)] {
        w.call(
            "sketch.input",
            json!({"value":format!("{},{}", point.x, point.y)}),
        )
        .unwrap();
    }
    w.call("sketch.close", json!({})).unwrap();
    let projection = |w: &Workbench| {
        w.session().features()[1].recipe.as_ref().unwrap().params["projections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|value| value["edge"] == link["edge"])
            .unwrap()
            .clone()
    };
    let saved = projection(&w);
    assert_eq!(saved["vertices"], json!([0, 1]));

    w.call("sketch.edit", json!({"id":"f2"})).unwrap();
    w.call(
        "sketch.constrain",
        json!({"kind":"distance","points":[1,2],"value":7.}),
    )
    .unwrap();
    let state = w.call("observe.sketch", json!({})).unwrap().result;
    let points: Vec<[f64; 2]> = serde_json::from_value(state["vertices"].clone()).unwrap();
    let [x, y] = points[2];
    assert_eq!(points[0], [a.x, a.y]);
    assert_eq!(points[1], [b.x, b.y]);
    assert!((Point2::new(x, y).distance(b) - 7.).abs() < 1e-6);
    assert!(
        w.call("sketch.move_vertex", json!({"index":1,"x":b.x,"y":b.y+2.}))
            .is_err()
    );
    let before = w.session().undo_depth();
    w.call("sketch.close", json!({})).unwrap();
    assert_eq!(w.session().undo_depth(), before + 1);
    assert_eq!(projection(&w), saved);
    let saved_text = cadio_app::session::program::save(w.session()).to_text();
    w.call("doc.load_text", json!({"text":saved_text})).unwrap();
    assert_eq!(projection(&w), saved);
    assert_eq!(w.session().sketch_constraints("f2").len(), 1);

    w.call("sketch.edit", json!({"id":"f2"})).unwrap();
    w.call(
        "sketch.chamfer",
        json!({"segment":1,"other_segment":2,"distance1":0.5}),
    )
    .unwrap();
    let expected: Vec<[f64; 2]> = serde_json::from_value(
        w.call("observe.sketch", json!({})).unwrap().result["vertices"].clone(),
    )
    .unwrap();
    w.call("sketch.close", json!({})).unwrap();
    assert!(w.session().sketch_constraints("f2").is_empty());
    let text = cadio_app::session::program::save(w.session()).to_text();
    w.call("doc.load_text", json!({"text":text})).unwrap();
    let points = w.session().sketch_edit_data("f2").unwrap().points;
    assert_eq!(points.len(), expected.len());
    for ([x, y], [u, v]) in points.into_iter().zip(expected) {
        assert!((x - u).hypot(y - v) < 1e-8);
    }
}

#[test]
fn mounted_constraint_badges_update_the_selected_dimension_and_projection_badges_identify_their_source()
 {
    use nsh_core::prelude::*;
    use nsh_ui_sdk::{AgentCoreHarness, AgentStep};
    let (mut app, state) =
        AgentCoreHarness::mount_with_tokens(Some(cadio_app::theme::nsh::default_tokens()), || {
            let mut w = Workbench::pro();
            w.session_mut().view_mut().set_viewport(750., 500.);
            w.call("doc.create_body", json!({})).unwrap();
            w.call(
                "sketch.begin",
                json!({"tool":"center_rect","on_face":false}),
            )
            .unwrap();
            for v in ["0,0", "8x6"] {
                w.call("sketch.input", json!({"value":v})).unwrap();
            }
            w.call(
                "sketch.constrain",
                json!({"kind":"distance","points":[0,1],"value":8.}),
            )
            .unwrap();
            w.call("sketch.project_edge", json!({"entity":"f1","edge":0}))
                .unwrap();
            let state = std::rc::Rc::new(std::cell::RefCell::new(w));
            let changed = signal(0u64);
            (
                cadio_app::shell_nsh::workbench(state.clone(), changed, view()),
                state,
            )
        });
    let press = |app: &mut AgentCoreHarness, name: &str| {
        let reply = app.act(&[AgentStep::new(format!("cadio.{name}"), "press")]);
        assert!(reply[0].ok, "{reply:?}");
    };
    press(&mut app, "sketch:auto_constrain");
    assert_eq!(
        state
            .borrow_mut()
            .call("observe.sketch", json!({}))
            .unwrap()
            .result["auto_constrain"],
        false
    );
    press(&mut app, "sketch:projection:0");
    let observed = state
        .borrow_mut()
        .call("observe.sketch", json!({}))
        .unwrap()
        .result;
    assert_eq!(observed["selected_projection"], 0);
    assert_eq!(observed["projected_edge_links"][0]["entity"], "f1");
    press(&mut app, "sketch:constraint:0");
    assert_eq!(
        state
            .borrow_mut()
            .call("observe.sketch", json!({}))
            .unwrap()
            .result["editing_dimension"],
        0
    );
    state
        .borrow_mut()
        .call("sketch.input", json!({"value":"12"}))
        .unwrap();
    assert_eq!(
        state
            .borrow_mut()
            .call("observe.sketch", json!({}))
            .unwrap()
            .result["constraints"][0]["label"],
        "12.0"
    );
    state
        .borrow_mut()
        .call("sketch.undo_point", json!({}))
        .unwrap();
    assert_eq!(
        state
            .borrow_mut()
            .call("observe.sketch", json!({}))
            .unwrap()
            .result["constraints"][0]["label"],
        "8.0"
    );
    state.borrow_mut().call("sketch.cancel", json!({})).unwrap();
    assert_eq!(state.borrow().session().features().len(), 1);
}

#[test]
fn a_native_closed_contour_click_selects_the_actual_segment_for_a_dimension() {
    let mut w = Workbench::new();
    w.session_mut().view_mut().set_viewport(800., 600.);
    w.call("sketch.begin", json!({"tool":"center_rect","plane":"xy"}))
        .unwrap();
    for v in ["0,0", "2x2"] {
        w.call("sketch.input", json!({"value":v})).unwrap();
    }
    let v = w.session().view();
    let p = v
        .camera()
        .project(cadio_viewer::Vec3::new(0., -1., 0.), v.viewport())
        .unwrap()
        .screen;
    let out = w
        .call("sketch.add", json!({"x":p.x,"y":p.y}))
        .unwrap()
        .result;
    assert_eq!(out["selected_segments"], json!([0]));
    w.call("sketch.constrain", json!({"kind":"distance","value":2.}))
        .unwrap();
    assert_eq!(
        w.call("observe.sketch", json!({})).unwrap().result["constraints"][0]["kind"],
        "distance"
    );
    w.call("sketch.close", json!({})).unwrap();
    assert_eq!(w.session().features().len(), 1);
}

#[test]
fn construction_rectangles_and_circles_do_not_replace_or_extrude_an_existing_contour() {
    let mut w = Workbench::new();
    w.call("sketch.begin", json!({"tool":"center_rect"}))
        .unwrap();
    for v in ["0,0", "2x3"] {
        w.call("sketch.input", json!({"value":v})).unwrap();
    }
    w.call("sketch.construction", json!({"enabled":true}))
        .unwrap();
    for (tool, dim) in [("rect", "7x4"), ("circle", "2")] {
        w.call("sketch.tool", json!({"tool":tool})).unwrap();
        for v in ["10,10", dim] {
            w.call("sketch.input", json!({"value":v})).unwrap();
        }
    }
    assert!(w.session().features().is_empty());
    w.call("sketch.close", json!({})).unwrap();
    assert!((w.session().features()[0].volume().unwrap() - 60.).abs() < 1e-6);
}

#[test]
fn switching_sketch_tools_discards_an_unfinished_arc() {
    use super::native_gestures::Mounted;

    for through in [None, Some("4,3")] {
        let mut app = Mounted::new(Workbench::new());
        app.call("sketch.begin", json!({"plane":"xy","tool":"line"}))
            .unwrap();
        app.call("sketch.input", json!({"value":"0,0"})).unwrap();
        app.press("sketch:arc").unwrap();
        if let Some(through) = through {
            app.call("sketch.input", json!({"value":through})).unwrap();
        }

        app.press("sketch:tool:line").unwrap();
        app.call("sketch.input", json!({"value":"10,0"})).unwrap();
        let draft = app.call("observe.sketch", json!({})).unwrap();
        assert_eq!(draft["vertices"], json!([[0., 0.], [10., 0.]]));
        assert_eq!(draft["arcs"], json!([]));

        app.press("sketch:arc").unwrap();
        app.call("sketch.input", json!({"value":"12,2"})).unwrap();
        app.call("sketch.input", json!({"value":"10,4"})).unwrap();
        let draft = app.call("observe.sketch", json!({})).unwrap();
        assert_eq!(draft["arcs"], json!([{"segment":1,"through":[12.,2.]}]));
    }
}

#[test]
fn construction_mode_discards_an_unfinished_arc() {
    let mut bench = Workbench::new();
    bench.call("sketch.begin", json!({"plane":"xy"})).unwrap();
    bench.call("sketch.input", json!({"value":"0,0"})).unwrap();
    bench.call("sketch.arc", json!({})).unwrap();
    bench.call("sketch.input", json!({"value":"4,3"})).unwrap();
    for enabled in [true, false] {
        bench
            .call("sketch.construction", json!({"enabled":enabled}))
            .unwrap();
    }
    bench.call("sketch.input", json!({"value":"10,0"})).unwrap();
    let draft = bench.call("observe.sketch", json!({})).unwrap().result;
    assert_eq!(draft["vertices"], json!([[0., 0.], [10., 0.]]));
    assert_eq!(draft["arcs"], json!([]));
}

#[test]
fn quick_shapes_offer_depth_before_auto_finish() {
    for (tool, size) in [("circle", "3"), ("rect", "8x4")] {
        let mut a = super::native_gestures::Mounted::new(Workbench::new());
        a.call("sketch.begin", json!({"tool":tool})).unwrap();
        a.call("sketch.input", json!({"value":"0,0"})).unwrap();
        let before = a.handle("sketch:depth").params;
        a.click("sketch:depth");
        assert_ne!(a.handle("sketch:depth").params, before);
        a.call("sketch.input", json!({"value":size})).unwrap();
        assert!(!a.has("sketch:depth"));
    }
}

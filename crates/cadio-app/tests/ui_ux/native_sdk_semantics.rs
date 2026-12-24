//! Headless `AgentCoreHarness` verification for `nsh-ui-sdk` semantics:
//! `use_input_parts`, `use_tabs_parts`, and `AgentScope` region grouping.

use cadio_app::shell_nsh::state::Workbench;
use nsh_core::prelude::*;
use nsh_ui_sdk::{AgentComponent, AgentCoreHarness, AgentSnapshotOptions, AgentStep};
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;

fn mount_workbench(
    setup: impl FnOnce(&mut Workbench) + 'static,
) -> (AgentCoreHarness, Rc<RefCell<Workbench>>) {
    AgentCoreHarness::mount_with_tokens(Some(cadio_app::theme::nsh::default_tokens()), move || {
        let mut wb = Workbench::new();
        wb.set_focus_mode(false);
        setup(&mut wb);
        let state = Rc::new(RefCell::new(wb));
        (
            cadio_app::shell_nsh::workbench(state.clone(), signal(0u64), view()),
            state,
        )
    })
}

fn full_snapshot(h: &mut AgentCoreHarness) -> Vec<AgentComponent> {
    h.snapshot(AgentSnapshotOptions {
        limit: Some(500),
        ..Default::default()
    })
}

fn find_control<'a>(
    snap: &'a [AgentComponent],
    component: &str,
    label: &str,
) -> Option<&'a AgentComponent> {
    snap.iter()
        .find(|c| c.component == component && c.label.as_deref() == Some(label))
}

#[test]
fn sdk_input_parts_discover_and_set_values_across_workbench_inputs() {
    let (mut h, state) = mount_workbench(|wb| {
        wb.call("doc.set_parameter", json!({"name": "w", "expr": "20"}))
            .unwrap();
        wb.call(
            "doc.create_body",
            json!({"width": 40, "height": 30, "above": 10, "below": 4}),
        )
        .unwrap();
        let id = wb.session().features()[0].id.clone();
        wb.call("select.entity", json!({"entity": id})).unwrap();
    });

    // 1. Named document parameter input (`controls/document_metadata.rs`).
    let snap = full_snapshot(&mut h);
    let doc_param = find_control(&snap, "input", "w")
        .expect("document parameter input registered via use_input_parts");
    assert_eq!(doc_param.section.as_deref(), Some("inspector"));
    assert_eq!(doc_param.state.get("value"), Some(&json!("20")));

    let res =
        h.act(
            &[AgentStep::new("cadio.inspector:param:w:input", "setValue")
                .with_args(vec![json!("32")])],
        );
    assert!(res[0].ok, "{res:?}");
    assert_eq!(
        state
            .borrow()
            .session()
            .parameters()
            .get("w")
            .map(String::as_str),
        Some("32")
    );

    // 2. Editable feature parameter input (`parameters.rs`).
    let snap = full_snapshot(&mut h);
    let feat_param = find_control(&snap, "input", "Width input")
        .expect("feature parameter input registered via use_input_parts");
    assert_eq!(feat_param.section.as_deref(), Some("inspector"));
    let res = h
        .act(&[AgentStep::new("cadio.param:width:input", "setValue").with_args(vec![json!("55")])]);
    assert!(res[0].ok, "{res:?}");
    let snap = full_snapshot(&mut h);
    let updated_param = find_control(&snap, "input", "Width input").unwrap();
    assert_eq!(updated_param.state.get("value"), Some(&json!("55.00")));

    // 3. Command palette search input (`controls/palette.rs`).
    let res = h.act(&[AgentStep::new("cadio.appbar:palette", "press")]);
    assert!(res[0].ok, "{res:?}");
    let snap = full_snapshot(&mut h);
    let search = find_control(&snap, "search-field", "Command palette search")
        .expect("palette search input registered via use_input_parts");
    assert_eq!(search.state.get("query"), Some(&json!("")));
    let res = h.act(&[
        AgentStep::new("cadio.palette:query", "setQuery").with_args(vec![json!("cylinder")])
    ]);
    assert!(res[0].ok, "{res:?}");
    let snap = full_snapshot(&mut h);
    let search = find_control(&snap, "search-field", "Command palette search").unwrap();
    assert_eq!(search.state.get("query"), Some(&json!("cylinder")));
    let res = h.act(&[AgentStep::new("cadio.palette:query", "clear")]);
    assert!(res[0].ok, "{res:?}");
    let snap = full_snapshot(&mut h);
    let search = find_control(&snap, "search-field", "Command palette search").unwrap();
    assert_eq!(search.state.get("query"), Some(&json!("")));

    // 4. Task numeric field (`controls/ui.rs::task_number_field`).
    let (mut h_task, _state_task) = mount_workbench(|wb| {
        wb.call("ui.task", json!({"command": "doc.create_body"}))
            .unwrap();
    });
    let snap = h_task.snapshot(AgentSnapshotOptions::default());
    let above = find_control(&snap, "input", "Above")
        .expect("task number field registered via use_input_parts");
    assert_eq!(above.section.as_deref(), Some("inspector"));
    let res = h_task
        .act(&[AgentStep::new("cadio.task:field:above", "setValue").with_args(vec![json!("18")])]);
    assert!(res[0].ok, "{res:?}");
    let snap = h_task.snapshot(AgentSnapshotOptions::default());
    let above = find_control(&snap, "input", "Above").unwrap();
    assert_eq!(above.state.get("value"), Some(&json!("18")));

    // 5. Pending body parameter input (`controls/pending.rs`).
    let (mut h_pending, _state_pending) = mount_workbench(|wb| {
        wb.call("doc.begin_body", json!({})).unwrap();
    });
    let snap = h_pending.snapshot(AgentSnapshotOptions::default());
    let pending_width = find_control(&snap, "input", "Width")
        .expect("pending body input registered via use_input_parts");
    assert_eq!(pending_width.section.as_deref(), Some("inspector"));
    let res =
        h_pending
            .act(&[AgentStep::new("cadio.pending:width:input", "setValue")
                .with_args(vec![json!("48")])]);
    assert!(res[0].ok, "{res:?}");
    let snap = h_pending.snapshot(AgentSnapshotOptions::default());
    let pending_width = find_control(&snap, "input", "Width").unwrap();
    assert_eq!(pending_width.state.get("value"), Some(&json!("48")));
}

#[test]
fn sdk_tabs_parts_drive_dock_switcher_and_journal_filters() {
    // 1. Journal filter tabs (`journal.rs`).
    let (mut h, _state) = mount_workbench(|_| {});
    let res = h.act(&[AgentStep::new("cadio.workspace:review", "press")]);
    assert!(res[0].ok, "{res:?}");
    let snap = h.snapshot(AgentSnapshotOptions::default());
    let filter_tabs = find_control(&snap, "tabs", "Agent journal filter")
        .expect("journal filter strip registered via use_tabs_parts");
    assert_eq!(filter_tabs.state.get("value"), Some(&json!("mutations")));
    assert_eq!(
        filter_tabs.items.as_ref().map(Vec::len),
        Some(3),
        "expected All, Edits, Failures tabs"
    );

    let res =
        h.act(&[AgentStep::new("cadio.agent:filter", "setValue").with_args(vec![json!("all")])]);
    assert!(res[0].ok, "{res:?}");
    let snap = h.snapshot(AgentSnapshotOptions::default());
    let filter_tabs = find_control(&snap, "tabs", "Agent journal filter").unwrap();
    assert_eq!(filter_tabs.state.get("value"), Some(&json!("all")));

    // Legacy individual button IDs remain intact.
    let res = h.act(&[AgentStep::new("cadio.agent:filter:refused", "press")]);
    assert!(res[0].ok, "{res:?}");
    let snap = h.snapshot(AgentSnapshotOptions::default());
    let filter_tabs = find_control(&snap, "tabs", "Agent journal filter").unwrap();
    assert_eq!(filter_tabs.state.get("value"), Some(&json!("refused")));

    // 2. Right-dock panel switcher (`controls/dock.rs`).
    let (mut h_dock, _state_dock) = mount_workbench(|wb| {
        wb.call("ui.toggle_diff", json!({})).unwrap();
        wb.call("ui.toggle_agent", json!({})).unwrap();
    });
    let snap = h_dock.snapshot(AgentSnapshotOptions::default());
    let dock_tabs = find_control(&snap, "tabs", "Dock panels")
        .expect("dock switcher registered via use_tabs_parts");
    let keys: Vec<&str> = dock_tabs
        .items
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|i| i.value.as_str())
        .collect();
    assert!(keys.contains(&"diff"), "expected diff tab in {keys:?}");
    assert!(keys.contains(&"agent"), "expected agent tab in {keys:?}");
    assert!(
        keys.contains(&"inspector"),
        "expected inspector tab in {keys:?}"
    );

    // Switching dock tabs updates the mounted region cleanly.
    let res = h_dock
        .act(&[AgentStep::new("cadio.dock:tabs", "setValue").with_args(vec![json!("inspector")])]);
    assert!(res[0].ok, "{res:?}");
    let snap = h_dock.snapshot(AgentSnapshotOptions::default());
    assert!(
        snap.iter()
            .any(|c| c.section.as_deref() == Some("inspector")),
        "switching dock to inspector mounts inspector-scoped controls"
    );

    let res = h_dock
        .act(&[AgentStep::new("cadio.dock:tabs", "setValue").with_args(vec![json!("agent")])]);
    assert!(res[0].ok, "{res:?}");
    let snap = h_dock.snapshot(AgentSnapshotOptions::default());
    assert!(
        snap.iter()
            .any(|c| c.section.as_deref() == Some("agent:journal")),
        "switching dock to agent mounts agent:journal-scoped controls"
    );
}

#[test]
fn sdk_agent_scopes_group_major_workbench_regions() {
    let (mut h, _state) = mount_workbench(|wb| {
        wb.call(
            "doc.create_body",
            json!({"width": 20, "height": 20, "above": 10, "below": 4}),
        )
        .unwrap();
    });
    let snap = full_snapshot(&mut h);
    let has_section = |snap: &[AgentComponent], name: &str| {
        snap.iter().any(|c| c.section.as_deref() == Some(name))
    };
    assert!(has_section(&snap, "ribbon"), "ribbon scope present");
    assert!(has_section(&snap, "inspector"), "inspector scope present");
    if !has_section(&snap, "browser") {
        let res = h.act(&[AgentStep::new("cadio.workspace:browser", "press")]);
        assert!(res[0].ok, "{res:?}");
    }
    let snap = full_snapshot(&mut h);
    assert!(has_section(&snap, "browser"), "browser scope present");

    // Diff panel scope.
    let (mut h_diff, _) = mount_workbench(|wb| {
        wb.call("ui.toggle_diff", json!({})).unwrap();
    });
    let snap_diff = h_diff.snapshot(AgentSnapshotOptions::default());
    assert!(
        has_section(&snap_diff, "diff:panel"),
        "diff:panel scope present"
    );

    // Source panel scope.
    let (mut h_src, _) = mount_workbench(|_| {});
    let res = h_src.act(&[AgentStep::new("cadio.workspace:code", "press")]);
    assert!(res[0].ok, "{res:?}");
    let snap_src = h_src.snapshot(AgentSnapshotOptions::default());
    assert!(has_section(&snap_src, "source"), "source scope present");
}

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
    let (mut h, _state) = mount_workbench(|wb| {
        wb.call(
            "doc.create_body",
            json!({"width": 40, "height": 30, "above": 10, "below": 4}),
        )
        .unwrap();
    });

    // 1. Command palette search input (`controls/palette.rs`).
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

    // 2. Task numeric field (`controls/ui.rs::task_number_field`).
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

    // 3. Pending body parameter input (`controls/pending.rs`).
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
    // 1. Focus History -> Agent journal filter buttons.
    let (mut h, _state) = mount_workbench(|_| {});
    let res = h.act(&[AgentStep::new("cadio.workspace:history_panel", "press")]);
    assert!(res[0].ok, "{res:?}");
    let res = h.act(&[AgentStep::new("cadio.focus:history:tab:agent", "press")]);
    assert!(res[0].ok, "{res:?}");
    let res = h.act(&[AgentStep::new("cadio.agent:filter:all", "press")]);
    assert!(res[0].ok, "{res:?}");
    let res = h.act(&[AgentStep::new("cadio.agent:filter:refused", "press")]);
    assert!(res[0].ok, "{res:?}");
    let snap = h.snapshot(AgentSnapshotOptions::default());
    assert!(
        snap.iter()
            .any(|c| c.section.as_deref() == Some("agent:journal")),
        "History/Agent tab mounts agent:journal-scoped controls"
    );
}

#[test]
fn sdk_agent_scopes_group_major_workbench_regions() {
    let has_section = |snap: &[AgentComponent], name: &str| {
        snap.iter().any(|c| c.section.as_deref() == Some(name))
    };

    // Inspector scope via Focus Task card.
    let (mut h_task, _) = mount_workbench(|wb| {
        wb.call("ui.task", json!({"command": "doc.create_body"}))
            .unwrap();
    });
    let snap_task = full_snapshot(&mut h_task);
    assert!(
        has_section(&snap_task, "inspector"),
        "inspector scope present in Focus Task card"
    );

    // Agent journal scope via Focus History -> Agent.
    let (mut h_agent, _) = mount_workbench(|wb| {
        wb.call("ui.toggle_agent", json!({})).unwrap();
    });
    let snap_agent = h_agent.snapshot(AgentSnapshotOptions::default());
    assert!(
        has_section(&snap_agent, "agent:journal"),
        "agent:journal scope present"
    );

    // Source drawer scope via Focus Code toggle.
    let (mut h_src, _) = mount_workbench(|_| {});
    let res = h_src.act(&[AgentStep::new("cadio.focus:code_trigger", "press")]);
    assert!(res[0].ok, "{res:?}");
    let snap_src = h_src.snapshot(AgentSnapshotOptions::default());
    assert!(has_section(&snap_src, "source"), "source scope present");
}

use crate::shell_nsh::state::Workbench;
use nsh_core::{
    ApproxTextEngine, Core, EventKind, EventPayload, MountItem, NodeId, PayloadValue, ROOT_ID,
    element::{Environment, Root},
    keymap::{KeyMatch, Keymap, Keystroke},
    platform::Os,
    prelude::*,
};
use serde_json::json;
use std::{cell::RefCell, collections::BTreeMap, rc::Rc, sync::Arc};
thread_local! {static WORK:RefCell<Option<Rc<RefCell<Workbench>>>>=const{RefCell::new(None)};}
#[component]
fn KeyboardRoot() -> impl IntoElement {
    let _agent = nsh_ui_sdk::use_agent_root();
    let w = WORK.with(|s| s.borrow().as_ref().unwrap().clone());
    let changed = signal(0);
    let camera_rev = signal(0);
    let scene = crate::shell_nsh::viewport::viewport(w.clone(), changed, camera_rev);
    crate::shell_nsh::controls::workbench_with_camera(w, changed, camera_rev, scene)
}
struct Keyboard {
    core: Core<ApproxTextEngine>,
    table: Arc<Keymap>,
    ids: BTreeMap<String, NodeId>,
    labels: BTreeMap<NodeId, String>,
    work: Rc<RefCell<Workbench>>,
}
impl Keyboard {
    fn mounted(w: Workbench) -> Self {
        Self::on_os(w, Os::Linux)
    }
    fn on_os(w: Workbench, os: Os) -> Self {
        let work = Rc::new(RefCell::new(w));
        WORK.with(|s| *s.borrow_mut() = Some(work.clone()));
        let mut core = Core::new(ApproxTextEngine, size(px(1000.), px(700.)));
        core.set_environment(Environment {
            os,
            window: size(px(1000.), px(700.)),
            ..Default::default()
        });
        core.set_tokens(crate::theme::nsh::default_tokens());
        core.mount_root(
            &Root::new::<KeyboardRoot>(|| ()).tokens(crate::theme::nsh::default_tokens()),
        );
        let mut this = Self {
            core,
            work,
            table: Arc::new(Keymap::new(vec![])),
            ids: BTreeMap::new(),
            labels: BTreeMap::new(),
        };
        this.commit();
        this
    }
    fn commit(&mut self) {
        if let Some(b) = self.core.commit() {
            for i in b.items {
                match i {
                    MountItem::Keymap(k) => self.table = k,
                    MountItem::ViewProps { id, props } => {
                        if let Some(label) = &props.accessibility.label {
                            self.labels.insert(id, label.to_string());
                        }
                        if let Some(name) = &props.test_id {
                            self.ids.insert(name.to_string(), id);
                        }
                    }
                    MountItem::Delete { id } => {
                        self.ids.retain(|_, n| *n != id);
                        self.labels.remove(&id);
                    }
                    _ => {}
                }
            }
        }
    }
    fn hit(&mut self, chord: &str, editing: bool) -> bool {
        let typed = Keystroke::parse_with(chord, false).unwrap();
        let (KeyMatch::Fire(id) | KeyMatch::Notify(id)) =
            self.table.find_at(ROOT_ID, typed, editing, false, false)
        else {
            return false;
        };
        let fired = self.core.component_event(
            ROOT_ID,
            EventKind::KeyCommand,
            &EventPayload::Value(PayloadValue::Number(id as f64)),
        );
        self.commit();
        fired
    }
}
impl Drop for Keyboard {
    fn drop(&mut self) {
        WORK.with(|s| s.borrow_mut().take());
    }
}
#[test]
fn registry_delete_only_reaches_the_selected_model_outside_an_input() {
    let mut wb = Workbench::new();
    for _ in 0..3 {
        wb.call("doc.create_body", json!({})).unwrap();
    }
    wb.call("select.entity", json!({"entity":"f1"})).unwrap();
    wb.call("select.entity", json!({"entity":"f3","additive":true}))
        .unwrap();
    let undo = wb.session().undo_depth();
    let mut keys = Keyboard::mounted(wb);
    assert!(!keys.hit("shift+delete", true));
    assert_eq!(keys.work.borrow().session().features().len(), 3);
    assert!(keys.hit("shift+delete", false));
    {
        let w = keys.work.borrow();
        assert_eq!(
            w.session()
                .features()
                .iter()
                .map(|f| f.id.as_str())
                .collect::<Vec<_>>(),
            ["f2"]
        );
        assert_eq!(w.session().undo_depth(), undo + 1);
    }
    assert!(keys.hit("ctrl+z", false));
    assert_eq!(keys.work.borrow().session().features().len(), 3);
}
#[test]
fn enter_commits_a_task_once_and_escape_dismisses_a_new_task_without_a_model_edit() {
    let mut wb = Workbench::new();
    wb.call("ui.task", json!({"command":"doc.create_body"}))
        .unwrap();
    let mut keys = Keyboard::mounted(wb);
    assert!(!keys.hit("enter", true), "a focused field owns its submit");
    assert!(keys.hit("enter", false));
    assert!(keys.work.borrow().task.is_none());
    assert_eq!(keys.work.borrow().session().features().len(), 1);
    let undo = keys.work.borrow().session().undo_depth();
    keys.work
        .borrow_mut()
        .call("ui.task", json!({"command":"doc.create_body"}))
        .unwrap();
    assert!(keys.hit("escape", true));
    assert!(keys.work.borrow().task.is_none());
    assert_eq!(keys.work.borrow().session().undo_depth(), undo);
}

#[test]
fn each_registry_chord_is_mounted_once_with_the_platform_primary_modifier() {
    for os in [Os::MacOs, Os::Linux] {
        let mut wb = Workbench::pro();
        wb.call("ui.source_mode", json!({"mode":"program"}))
            .unwrap();
        let keys = Keyboard::on_os(wb, os);
        let w = keys.work.borrow();
        for c in w.registry.commands() {
            if let Some(declared) = c.shortcut {
                let chord = super::chord(declared);
                let expected = Keystroke::parse_with(&chord, os == Os::MacOs).unwrap();
                assert_eq!(
                    1,
                    keys.table
                        .bindings()
                        .iter()
                        .filter(|b| b.keystroke == expected)
                        .count(),
                    "{os:?} {declared} ({})",
                    c.id
                );
            }
        }
        let primary = if os == Os::MacOs { "cmd" } else { "ctrl" };
        assert_eq!(
            Keystroke::parse_with("mod+shift+z", os == Os::MacOs),
            Keystroke::parse_with(&format!("{primary}+shift+z"), false)
        );
    }
}

#[test]
fn sketch_keystrokes_use_its_own_history_without_editing_the_document() {
    let mut w = Workbench::new();
    w.call("sketch.begin", json!({"plane":"xy","tool":"line"}))
        .unwrap();
    for xy in ["0,0", "8,0", "8,4", "0,4"] {
        w.call("sketch.input", json!({"value":xy})).unwrap();
    }
    let mut keys = Keyboard::mounted(w);
    assert!(keys.hit("b", false));
    assert!(keys.work.borrow().session().features().is_empty());
    assert!(keys.hit("ctrl+z", false));
    assert_eq!(
        keys.work
            .borrow_mut()
            .call("observe.sketch", json!({}))
            .unwrap()
            .result["point_count"],
        3
    );
    assert_eq!(keys.work.borrow().session().undo_depth(), 0);
    assert!(keys.hit("enter", false));
    assert!(!keys.work.borrow().sketch_open());
    assert_eq!(keys.work.borrow().session().undo_depth(), 1);
    assert!(keys.hit("s", false));
    assert!(keys.work.borrow().sketch_open());
    assert!(keys.hit("escape", false));
    assert!(!keys.work.borrow().sketch_open());
    assert_eq!(keys.work.borrow().session().undo_depth(), 1);
}

#[test]
fn source_applies_its_visible_draft_with_the_primary_modifier_and_releases_its_binding_on_close() {
    const DSL: &str = "use cadio_design::Part;\npub fn plate() -> Part {\n    Part::new(\"plate\").box_(\"base\", 11.0, 8.0, 2.0, 3.0)\n}";
    for (os, key) in [(Os::MacOs, "cmd+enter"), (Os::Linux, "ctrl+enter")] {
        let mut w = Workbench::pro();
        w.call("ui.rust_edit", json!({"active":true,"text":DSL}))
            .unwrap();
        let mut keys = Keyboard::on_os(w, os);
        assert!(!keys.hit("b", true));
        assert!(keys.hit(key, true));
        assert_eq!(
            keys.work.borrow().session().authored_rust_source(),
            Some(DSL)
        );
        assert_eq!(keys.work.borrow().session().undo_depth(), 1);
        let toggle = if os == Os::MacOs { "cmd+e" } else { "ctrl+e" };
        assert!(keys.hit(toggle, false));
        assert!(!keys.work.borrow().panels().source);
        assert!(!keys.hit(key, true));
    }
}

#[test]
fn context_menus_own_escape_and_tab_preserves_native_focus_traversal() {
    let mut w = Workbench::new();
    w.call("doc.create_body", json!({})).unwrap();
    w.call("select.entity", json!({"entity":"f1"})).unwrap();
    w.call("ui.tree_menu", json!({"id":"f1"})).unwrap();
    let mut keys = Keyboard::mounted(w);
    assert!(keys.hit("shift+delete", false));
    assert!(keys.hit("escape", true));
    assert!(keys.work.borrow().menu.is_none());
    assert_eq!(keys.work.borrow().session().selected_feature_ids(), ["f1"]);
    let tab = Keystroke::parse_with("tab", false).unwrap();
    assert!(matches!(
        keys.table.find_at(ROOT_ID, tab, false, false, false),
        KeyMatch::Notify(_)
    ));
    assert_eq!(
        keys.table.find_at(ROOT_ID, tab, true, false, false),
        KeyMatch::None
    );
}

#[test]
fn canvas_can_type_shortcut_letters_in_expressions_and_the_native_field_receives_them_once() {
    let mut w = Workbench::pro();
    w.call("sketch.begin", json!({"plane":"xy","tool":"line"}))
        .unwrap();
    let mut keys = Keyboard::mounted(w);
    let canvas = keys.ids["viewport"];
    assert!(keys.core.key_interest(canvas));
    for ch in ["=", "f", "x"] {
        let k = Keystroke::parse_with(ch, false).unwrap();
        assert!(
            !keys
                .table
                .find_at(ROOT_ID, k, false, false, false)
                .consumed()
        );
        keys.hit(ch, false);
        let mut raw = nsh_core::KeyEvent::default();
        raw.key = ch.into();
        assert!(
            keys.core
                .component_event(canvas, EventKind::KeyDown, &EventPayload::Key(raw))
        );
        keys.commit();
    }
    assert_eq!(keys.work.borrow().sketch_buffer(), "=fx");
    assert!(keys.hit("escape", true));
    assert!(keys.work.borrow().sketch_open());
    assert!(keys.work.borrow().sketch_buffer().is_empty());
    for name in [
        "sketch:dof",
        "sketch:constraint_state",
        "sketch:readout",
        "sketch:typed",
        "inspector:sketch:dof",
    ] {
        assert!(
            keys.ids.contains_key(name),
            "missing native sketch control {name}"
        );
    }
    let field = keys.ids["profile:typed:input"];
    assert!(
        !keys.core.key_interest(field),
        "the canvas must not receive a focused input's raw keys"
    );
    assert!(!keys.hit("f", true));
    assert!(keys.core.component_event(
        field,
        EventKind::ChangeText,
        &EventPayload::Text {
            text: "=f".into(),
            count: 1
        }
    ));
    keys.commit();
    assert_eq!(keys.work.borrow().sketch_buffer(), "=f");
}

#[test]
fn command_palette_renders_the_chord_the_current_platform_accepts() {
    for (os, expected) in [(Os::MacOs, "⌘N"), (Os::Linux, "Ctrl+N")] {
        let mut w = Workbench::new();
        w.call("ui.picker_query", json!({"query":"ui.new_tab"}))
            .unwrap();
        let keys = Keyboard::on_os(w, os);
        assert!(
            keys.labels
                .values()
                .any(|name| name.contains("Open a new blank document tab")
                    && name.ends_with(expected)),
            "missing {expected} in palette"
        );
    }
}

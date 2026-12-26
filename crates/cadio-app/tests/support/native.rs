//! Mount the product viewport and workspace in NSH Core. Commit the engine's
//! layout events and user tasks just as the desktop driver would. Pixel and
//! compositor assertions belong to the separate real-window gates.
#![allow(dead_code)] // Each integration-test crate uses a different subset.
use cadio_app::session::HandleInfo;
use cadio_app::shell_nsh::state::Workbench;
use nsh_core::{
    ApproxTextEngine, Core, EventKind, EventPayload, MountItem, NodeId, PointerType, ROOT_ID,
    TouchEvent, TouchPhase, TouchPoint, element::Root, prelude::*,
};
use nsh_core::{
    PayloadValue,
    element::JsEvent,
    keymap::{KeyMatch, Keymap, Keystroke},
};
use serde_json::{Value, json};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};
thread_local! {
    static INSTANCE: RefCell<Option<Rc<RefCell<Workbench>>>> = const { RefCell::new(None) };
    static SDK_EXCHANGE: RefCell<Option<(cadio_app::agent::Request, Option<cadio_app::agent::Response>)>> =
        const { RefCell::new(None) };
}
#[component]
fn GestureRoot() -> impl IntoElement {
    let _registry = nsh_ui_sdk::use_agent_root();
    let w = INSTANCE.with(|s| s.borrow().as_ref().unwrap().clone());
    let changed = signal(0);
    on_host_event("test.refresh", move |_| changed.update(|n| *n += 1));
    let sdk_w = w.clone();
    on_host_event("test.sdk", move |_| {
        let req = SDK_EXCHANGE.with(|slot| slot.borrow_mut().as_mut().map(|(r, _)| r.clone()));
        if let Some(req) = req {
            let bridge = sdk_w.borrow().sdk_bridge();
            let mut core = cadio_app::agent::AgentCore::new();
            let resp = cadio_app::shell_nsh::state::answer_agent_with_sdk(
                &sdk_w,
                &mut core,
                bridge.as_ref(),
                req,
            );
            SDK_EXCHANGE.with(|slot| {
                if let Some((_, out)) = slot.borrow_mut().as_mut() {
                    *out = Some(resp);
                }
            });
            changed.update(|n| *n += 1);
        }
    });
    cadio_app::shell_nsh::native_workbench(w, changed)
}
pub(crate) type ScrollReportEntry = (NodeId, String, Bounds<Points>, Size<Points>, f32, f32);

pub(crate) struct Mounted {
    pub(crate) state: Rc<RefCell<Workbench>>,
    core: Core<ApproxTextEngine>,
    environment: nsh_core::element::Environment,
    names: BTreeMap<NodeId, String>,
    live_nodes: std::collections::BTreeSet<NodeId>,
    pub(crate) last_focus: Option<NodeId>,
    texts: BTreeMap<NodeId, String>,
    input_values: BTreeMap<NodeId, String>,
    children: BTreeMap<NodeId, Vec<NodeId>>,
    parents: BTreeMap<NodeId, NodeId>,
    scroll_nodes: std::collections::BTreeSet<NodeId>,
    scroll_contents: BTreeMap<NodeId, Size<Points>>,
    frames: BTreeMap<NodeId, Bounds<Points>>,

    pub(crate) clipboard: std::sync::Arc<nsh_core::clipboard::MemoryClipboard>,
    ids: BTreeMap<String, NodeId>,
    time: f64,
    keys: std::sync::Arc<Keymap>,
}
impl Mounted {
    pub(crate) fn new(w: Workbench) -> Self {
        Self::sized(w, 1100., 700.)
    }
    pub(crate) fn sized(w: Workbench, width: f32, height: f32) -> Self {
        Self::scaled(w, width, height, 1.)
    }
    pub(crate) fn sized_focus(w: Workbench, width: f32, height: f32) -> Self {
        Self::mount_inner(w, width, height, 1.)
    }
    pub(crate) fn scaled(mut w: Workbench, width: f32, height: f32, scale: f32) -> Self {
        // Legacy Pro-mode workbench suites construct `Mounted::new/sized/scaled(Workbench::new())`
        // expecting Pro docks/ribbon; Focus-mode tests use `sized_focus` or click `workspace:focus`.
        w.set_focus_mode(false);
        Self::mount_inner(w, width, height, scale)
    }
    fn mount_inner(w: Workbench, width: f32, height: f32, scale: f32) -> Self {
        assert!(scale > 0. && scale.is_finite());
        let state = Rc::new(RefCell::new(w));
        INSTANCE.with(|v| *v.borrow_mut() = Some(state.clone()));
        let mut core = Core::new(ApproxTextEngine, size(px(width), px(height)));
        let env = nsh_core::element::Environment {
            window: size(px(width), px(height)),
            os: if cfg!(target_os = "macos") {
                nsh_core::platform::Os::MacOs
            } else if cfg!(target_os = "windows") {
                nsh_core::platform::Os::Windows
            } else {
                nsh_core::platform::Os::Linux
            },
            idiom: nsh_core::platform::Idiom::Desktop,
            pixel_ratio: scale,
            apple_keyboard: cfg!(target_os = "macos"),
            ctrl_for_command: !cfg!(target_os = "macos"),
            ..Default::default()
        };
        core.set_environment(env);
        let clipboard = std::sync::Arc::new(nsh_core::clipboard::MemoryClipboard::new(None));
        core.set_clipboard(Some(clipboard.clone()));
        core.set_tokens(cadio_app::theme::nsh::default_tokens());
        core.mount_root(
            &Root::new::<GestureRoot>(|| ()).tokens(cadio_app::theme::nsh::default_tokens()),
        );
        let mut me = Self {
            core,
            environment: env,
            names: Default::default(),
            live_nodes: Default::default(),
            last_focus: None,
            texts: Default::default(),
            input_values: Default::default(),
            children: Default::default(),
            parents: Default::default(),
            scroll_nodes: Default::default(),
            scroll_contents: Default::default(),
            frames: Default::default(),
            clipboard,
            state,
            ids: Default::default(),
            time: 0.,
            keys: Default::default(),
        };
        me.commit();
        me
    }
    pub(crate) fn horizontal_scroll_ranges(&self, area: &HandleInfo) -> Vec<(f32, f32)> {
        self.live_nodes
            .iter()
            .filter_map(|&node| {
                let (_, content, size, _) = self.core.scroll_listener(node)?;
                let pos = self.core.measure(node)?.page;
                (pos.x.0 >= area.x - 1.
                    && pos.y.0 >= area.y - 1.
                    && pos.x.0 + size.width.0 <= area.x + area.width + 1.
                    && pos.y.0 <= area.y + area.height
                    && size.width.0 > 0.
                    && content.width > size.width)
                    .then_some((content.width.0, size.width.0))
            })
            .collect()
    }
    pub(crate) fn core_mut(&mut self) -> &mut Core<ApproxTextEngine> {
        &mut self.core
    }
    pub(crate) fn scroll_report(&self) -> Vec<ScrollReportEntry> {
        self.scroll_nodes
            .iter()
            .filter_map(|&id| {
                let frame = self.frames.get(&id).copied()?;
                let content = self.scroll_contents.get(&id).copied().unwrap_or_default();
                let mut cur = id;
                let mut label = String::new();
                for _ in 0..6 {
                    if let Some(name) = self.names.get(&cur) {
                        label = name.clone();
                        break;
                    }
                    if let Some(&p) = self.parents.get(&cur) {
                        cur = p;
                    } else {
                        break;
                    }
                }
                let mut max_child_w = 0.0_f32;
                let mut max_child_h = 0.0_f32;
                if let Some(kids) = self.children.get(&id) {
                    // Built-in overlay scrollbars are inserted as the last child at viewport size;
                    // measure only content children (first child when a decoration overlay is appended).
                    let content_kids = if kids.len() >= 2
                        && kids
                            .last()
                            .and_then(|k| self.frames.get(k))
                            .is_some_and(|kf| {
                                (kf.size.width.0 - frame.size.width.0).abs() <= 0.5
                                    && (kf.size.height.0 - frame.size.height.0).abs() <= 0.5
                            }) {
                        &kids[..kids.len() - 1]
                    } else {
                        kids.as_slice()
                    };
                    for &kid in content_kids {
                        if let Some(kf) = self.frames.get(&kid) {
                            max_child_w = max_child_w.max(kf.origin.x.0 + kf.size.width.0);
                            max_child_h = max_child_h.max(kf.origin.y.0 + kf.size.height.0);
                        }
                    }
                }
                Some((id, label, frame, content, max_child_w, max_child_h))
            })
            .collect()
    }
    pub(crate) fn commit(&mut self) {
        // A layout event may start an element_ref.measure() task. Its answer
        // is returned on the next commit and resumed by the following turn.
        for _ in 0..8 {
            self.core.run_component_tasks();
            if let Some(batch) = self.core.commit() {
                for item in &batch.items {
                    match item {
                        MountItem::Create { id, kind } => {
                            self.live_nodes.insert(*id);
                            if *kind == nsh_core::ViewKind::Scroll {
                                self.scroll_nodes.insert(*id);
                            }
                        }
                        MountItem::Frame { id, frame } => {
                            self.frames.insert(*id, *frame);
                        }
                        MountItem::ScrollContent { id, size } => {
                            self.scroll_contents.insert(*id, *size);
                        }
                        MountItem::Insert { parent, child, .. } => {
                            if let Some(old_parent) = self.parents.insert(*child, *parent)
                                && let Some(list) = self.children.get_mut(&old_parent)
                            {
                                list.retain(|n| n != child);
                            }
                            let list = self.children.entry(*parent).or_default();
                            if !list.contains(child) {
                                list.push(*child);
                            }
                        }
                        MountItem::Remove { id } => {
                            if let Some(parent) = self.parents.remove(id)
                                && let Some(list) = self.children.get_mut(&parent)
                            {
                                list.retain(|n| n != id);
                            }
                        }
                        MountItem::Command {
                            id,
                            command: nsh_core::Command::Focus,
                        } => self.last_focus = Some(*id),
                        // Match the host acknowledgement for non-animated scroll commands.
                        MountItem::Command {
                            id,
                            command:
                                nsh_core::Command::ScrollTo {
                                    x,
                                    y,
                                    animated: false,
                                },
                        } => {
                            if let Some((_, content, size, _)) = self.core.scroll_listener(*id) {
                                let offset = point(
                                    px(x.0.clamp(0., (content.width.0 - size.width.0).max(0.))),
                                    px(y.0.clamp(0., (content.height.0 - size.height.0).max(0.))),
                                );
                                self.core.set_scroll_offset(*id, offset, 0);
                                self.core.component_event(
                                    *id,
                                    EventKind::Scroll,
                                    &EventPayload::Scroll(offset),
                                );
                            }
                        }
                        MountItem::ViewProps { id, props } => {
                            if let Some(old) = self.names.remove(id)
                                && self.ids.get(&old) == Some(id)
                            {
                                self.ids.remove(&old);
                            }
                            if let Some(name) = &props.test_id {
                                self.ids.insert(name.to_string(), *id);
                                self.names.insert(*id, name.to_string());
                            }
                        }
                        MountItem::Text { id, text, .. } => {
                            self.texts.insert(*id, text.text.clone());
                        }
                        MountItem::InputValue { id, text, .. } => {
                            self.input_values.insert(*id, text.clone());
                        }
                        MountItem::Keymap(keys) => self.keys = keys.clone(),
                        MountItem::Delete { id } => {
                            self.live_nodes.remove(id);
                            self.scroll_nodes.remove(id);
                            self.scroll_contents.remove(id);
                            self.frames.remove(id);
                            self.texts.remove(id);
                            self.input_values.remove(id);
                            if let Some(parent) = self.parents.remove(id)
                                && let Some(list) = self.children.get_mut(&parent)
                            {
                                list.retain(|n| n != id);
                            }
                            self.children.remove(id);
                            if let Some(old) = self.names.remove(id)
                                && self.ids.get(&old) == Some(id)
                            {
                                self.ids.remove(&old);
                            }
                        }
                        _ => {}
                    }
                }
            }
            let mut events = Vec::new();
            self.core.take_events(&mut events);
            for e in events {
                match e {
                    JsEvent::Event(id, k, data) => {
                        self.core.component_event(id, k, &data);
                    }
                    JsEvent::LayoutListener {
                        host,
                        id,
                        listener,
                        frame,
                    } => self.core.component_layout(host, id, &listener, frame),
                    _ => {}
                }
            }
        }
    }
    pub(crate) fn frame(&mut self) {
        self.core.host_event("test.refresh", &Value::Null);
        self.commit();
    }
    pub(crate) fn lifecycle(&mut self, phase: nsh_core::platform::Lifecycle) {
        self.environment.lifecycle = phase;
        self.core.set_environment(self.environment);
        self.commit();
    }
    pub(crate) fn text_count(&self, fragment: &str) -> usize {
        self.texts.values().filter(|t| t.contains(fragment)).count()
    }
    fn input_node(&self, name: &str) -> NodeId {
        let root = self.node(name);
        if self.input_values.contains_key(&root) {
            return root;
        }
        let mut queue = std::collections::VecDeque::from([root]);
        while let Some(node) = queue.pop_front() {
            if let Some(kids) = self.children.get(&node) {
                for &kid in kids {
                    if self.input_values.contains_key(&kid) {
                        return kid;
                    }
                    queue.push_back(kid);
                }
            }
        }
        root
    }
    pub(crate) fn input_value(&self, name: &str) -> &str {
        &self.input_values[&self.input_node(name)]
    }
    pub(crate) fn resize(&mut self, width: f32, height: f32) {
        self.environment.window = size(px(width), px(height));
        self.core.set_environment(self.environment);
        self.core.set_viewport(self.environment.window);
        self.commit();
    }
    pub(crate) fn call(&mut self, id: &str, p: Value) -> Result<Value, Value> {
        let result = self
            .state
            .borrow_mut()
            .call(id, p)
            .map(|o| o.result)
            .map_err(|e| e.to_json());
        self.core
            .host_event("test.refresh", &serde_json::Value::Null);
        self.commit();
        result
    }
    /// Dispatch `ui.sdk_snapshot` or `ui.sdk_act` via the borrow-safe window agent path
    /// inside the NSH engine reactive runtime (matching `agent.sock`).
    pub(crate) fn sdk_call(&mut self, id: &str, p: Value) -> Result<Value, Value> {
        let req = cadio_app::agent::Request {
            id: id.to_owned(),
            params: p,
            token: String::new(),
            if_revision: None,
            allow_paths: Vec::new(),
        };
        SDK_EXCHANGE.with(|slot| *slot.borrow_mut() = Some((req, None)));
        self.core.host_event("test.sdk", &serde_json::Value::Null);
        let resp = SDK_EXCHANGE
            .with(|slot| slot.borrow_mut().take().and_then(|(_, out)| out))
            .expect("test.sdk handler populated response");
        self.core
            .host_event("test.refresh", &serde_json::Value::Null);
        self.commit();
        if resp.ok {
            Ok(resp.result.unwrap_or(Value::Null))
        } else {
            Err(resp.error.unwrap_or(Value::Null))
        }
    }
    pub(crate) fn handles(&mut self) -> Vec<HandleInfo> {
        self.commit();
        self.state.borrow().snapshot().handles
    }
    pub(crate) fn handle(&mut self, name: &str) -> HandleInfo {
        self.handles()
            .into_iter()
            .find(|h| h.name == name)
            .unwrap_or_else(|| panic!("missing measured {name}"))
    }
    pub(crate) fn has(&self, name: &str) -> bool {
        self.ids.contains_key(name)
    }
    pub(crate) fn press(&mut self, name: &str) -> Result<Value, Value> {
        self.call("system.press", json!({"name":name}))
    }
    pub(crate) fn click(&mut self, name: &str) {
        let h = self.handle(name);
        let node = self.node(name);
        let (x, y) = (h.x + h.width / 2., h.y + h.height / 2.);
        self.touch(node, TouchPhase::Start, x, y);
        self.touch(node, TouchPhase::End, x, y);
        let pres = nsh_core::PressEvent {
            position: point(px(h.width / 2.), px(h.height / 2.)),
            page_position: point(px(x), px(y)),
            clicks: 1,
            ..Default::default()
        };
        self.core
            .component_event(node, EventKind::Press, &EventPayload::Press(pres));
        self.commit();
    }
    pub(crate) fn keyboard_chord(&mut self, chord: &str) -> bool {
        self.keyboard_chord_with_editing(chord, false)
    }
    pub(crate) fn keyboard_chord_editing(&mut self, chord: &str) -> bool {
        self.keyboard_chord_with_editing(chord, true)
    }
    fn keyboard_chord_with_editing(&mut self, chord: &str, editing: bool) -> bool {
        let chord = Keystroke::parse_with(chord, cfg!(target_os = "macos")).unwrap();
        match self.keys.find(chord, editing, false) {
            KeyMatch::Fire(id) | KeyMatch::Notify(id) => {
                self.core.component_event(
                    ROOT_ID,
                    EventKind::KeyCommand,
                    &EventPayload::Value(PayloadValue::Number(id.into())),
                );
                self.commit();
                true
            }
            _ => false,
        }
    }
    pub(crate) fn node(&self, name: &str) -> NodeId {
        *self
            .ids
            .get(name)
            .unwrap_or_else(|| panic!("missing mounted handle {name}"))
    }
    pub(crate) fn touch(&mut self, node: NodeId, phase: TouchPhase, x: f32, y: f32) {
        let start = phase == TouchPhase::Start;
        let m = self
            .core
            .measure(node)
            .expect("mounted pointer target must have a frame");
        let local = point(px(x - m.page.x.0), px(y - m.page.y.0));
        let press = nsh_core::PressEvent {
            position: local,
            page_position: point(px(x), px(y)),
            clicks: 1,
            ..Default::default()
        };
        if start {
            self.core
                .component_event(node, EventKind::PressDown, &EventPayload::Press(press));
        }
        self.time += 16.;
        let event = TouchEvent {
            phase,
            timestamp: self.time,
            modifiers: Default::default(),
            activated: None,
            points: vec![TouchPoint {
                id: 1,
                target: node,
                path: if start { vec![node] } else { vec![] },
                page: point(px(x), px(y)),
                location: local,
                changed: true,
                pointer_type: PointerType::Mouse,
                pressure: 0.5,
                tilt_x: 0.,
                tilt_y: 0.,
                coalesced: vec![],
                eraser: false,
                barrel: false,
            }],
        };
        self.core.component_event(
            ROOT_ID,
            EventKind::Touch,
            &EventPayload::Touch(Box::new(event)),
        );
        if phase == TouchPhase::End {
            self.core
                .component_event(node, EventKind::PressUp, &EventPayload::Press(press));
        }
        self.commit();
    }
    /// Positions are in logical coordinates relative to the viewport.
    pub(crate) fn viewport_touch(&mut self, phase: TouchPhase, x: f32, y: f32) {
        let n = self.node("viewport");
        let m = self.core.measure(n).unwrap();
        self.touch(n, phase, x + m.page.x.0, y + m.page.y.0);
    }
    pub(crate) fn viewport_mouse_move(
        &mut self,
        x: f32,
        y: f32,
        pressed_button: Option<nsh_core::MouseButton>,
    ) {
        self.mouse_move("viewport", x, y, pressed_button);
    }
    pub(crate) fn mouse_move(
        &mut self,
        name: &str,
        x: f32,
        y: f32,
        pressed_button: Option<nsh_core::MouseButton>,
    ) {
        let n = self.node(name);
        let p = point(px(x), px(y));
        let m = self.core.measure(n).unwrap();
        let event = nsh_core::MouseEvent::new(
            p,
            point(px(m.page.x.0 + x), px(m.page.y.0 + y)),
            Default::default(),
            pressed_button,
        );
        self.core
            .component_event(n, EventKind::MouseMove, &EventPayload::Mouse(event));
        self.commit();
    }
    pub(crate) fn viewport_hover(&mut self, x: f32, y: f32) {
        self.viewport_mouse_move(x, y, None);
    }
    pub(crate) fn key_down(&mut self, name: &str, key: &str) {
        let n = self.node(name);
        let mut e = nsh_core::KeyEvent::default();
        e.key = key.to_owned().into();
        e.timestamp = self.time;
        self.core
            .component_event(n, EventKind::KeyDown, &EventPayload::Key(e));
        self.commit();
    }
    pub(crate) fn submit(&mut self, name: &str, text: &str) {
        self.input_event(name, text, EventKind::SubmitEditing);
    }
    pub(crate) fn change_text(&mut self, name: &str, text: &str) {
        self.input_event(name, text, EventKind::ChangeText);
    }
    fn input_event(&mut self, name: &str, text: &str, event: EventKind) {
        self.core.component_event(
            self.input_node(name),
            event,
            &EventPayload::Text {
                text: text.into(),
                count: 1,
            },
        );
        self.commit();
    }
}
impl Drop for Mounted {
    fn drop(&mut self) {
        INSTANCE.with(|s| s.borrow_mut().take());
    }
}

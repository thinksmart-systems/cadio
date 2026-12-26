//! Native workbench chrome. Buttons expose the same command and arguments to NSH
//! accessibility, to pointer input and to Cadio's existing control protocol.
pub(super) mod context;
pub(super) use chrome::display_document_name;
mod custom_features;
mod dock;
mod document_metadata;
mod hover_warmup;
mod inspection;
mod kinematics;
mod materials;
mod pending;
mod start;
pub(super) mod ui;
mod workspace;
use super::{Shared, state::Workbench};
use crate::session::HandleInfo;
use nsh_core::element::input;
use nsh_core::prelude::*;
use nsh_ui_sdk::{
    AgentScope, ButtonPartsConfig, InputPartsConfig, provide_agent_scope, use_button_parts,
    use_input_parts,
};
use serde_json::{Value, json};

type LayoutKey = (
    [bool; 8],
    Option<super::focus_dock::FocusDrawer>,
    crate::workspace::Workspace,
    f32,
    f32,
    cadio_viewer::Viewport,
);

#[derive(Clone, Copy)]
pub(super) struct Window {
    pub(super) feature_edit: Stored<super::parameters::FeatureEdit>,
    state: Stored<Shared>,
    pub(super) changed: Signal<u64>,
    pub(super) camera_rev: Signal<u64>,
    pub(super) command_context: Memo<CommandContext>,
    pub(super) sketch_context: Memo<Option<super::state::SketchContext>>,
    catalog: Memo<catalog::Catalog>,
    layout: Memo<LayoutKey>,
}

/// Inputs that affect command availability and the inspector. Orbit and hover keep these unchanged.
#[derive(Clone, PartialEq)]
pub(super) struct CommandContext {
    tab: u64,
    revision: u64,
    rollback: usize,
    undo: usize,
    sketch_undo: Option<bool>,
    redo: usize,
    pending: bool,
    file_undo: bool,
    review: u64,
    picks: std::sync::Arc<[cadio_viewer::Pick]>,
}

impl Window {
    pub(super) fn read<T>(self, f: impl FnOnce(&Workbench) -> T) -> T {
        // Do not retain NSH Stored's exclusive guard while rendering nested controls.
        let state = self.state.with(|s| s.clone());
        f(&state.borrow())
    }
    pub(super) fn run(self, id: &str, params: Value) -> Result<(), String> {
        let (menu, result) = self.state.with(|s| {
            let mut s = s.borrow_mut();
            (s.ribbon_menu.is_some(), s.press_control(id, params, None))
        });
        if matches!(id, "view.orbit" | "view.pan" | "view.zoom") && !menu && result.is_ok() {
            self.camera_rev.update(|n| *n = n.wrapping_add(1));
        } else {
            self.changed.update(|n| *n = n.wrapping_add(1));
        }
        result.map(|_| ()).map_err(|e| e.to_string())
    }
    fn notify(self) {
        self.changed.update(|n| *n = n.wrapping_add(1));
    }
    pub(super) fn workbench_event(
        self,
        action: impl FnOnce(&mut Workbench) -> Result<(), crate::session::CommandError>,
    ) {
        self.state.with(|s| {
            let mut s = s.borrow_mut();
            if let Err(error) = action(&mut s) {
                s.status = error.to_string();
            }
        });
        self.notify();
    }
    pub(super) fn viewport_event(
        self,
        action: impl FnOnce(&mut Workbench) -> Result<(), crate::session::CommandError>,
    ) -> bool {
        let ok = self.state.with(|s| {
            let mut s = s.borrow_mut();
            action(&mut s).map_err(|e| s.status = e.to_string()).is_ok()
        });
        if ok {
            self.camera_rev.update(|n| *n = n.wrapping_add(1));
        } else {
            self.notify();
        }
        ok
    }
    pub(super) fn edit_rust_buffer(self, text: &str) {
        self.state.with(|s| s.borrow_mut().edit_rust_buffer(text));
        self.notify();
    }
    pub(super) fn clear_source_jump(self) {
        self.state.with(|s| s.borrow_mut().clear_source_jump());
    }
    pub(super) fn drawing_markup(self) -> Option<std::sync::Arc<str>> {
        self.state.with(|s| s.borrow_mut().drawing_markup())
    }
    pub(super) fn colors(self) -> crate::theme::Tokens {
        self.read(|s| crate::theme::tokens(s.dark))
    }
}

fn row() -> View {
    view().flex().flex_row().items_center()
}
fn col() -> View {
    view().flex().flex_col()
}

pub(super) fn tooltip_text(t: crate::theme::Tokens, hint: String) -> View {
    view()
        .px(px(6.))
        .py(px(3.))
        .rounded(px(t.radius_control))
        .bg(crate::theme::nsh::muted)
        .child(
            text(hint)
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::foreground),
        )
}

pub(super) fn button(
    w: Window,
    name: impl Into<String>,
    label: impl Into<String>,
    command: &str,
    params: Value,
) -> View {
    command_button(w, name, label, command, params, false)
}

fn command_button(
    w: Window,
    name: impl Into<String>,
    label: impl Into<String>,
    command: &str,
    params: Value,
    icon_only: bool,
) -> View {
    let name = name.into();
    let label = label.into();
    let id = command.to_owned();
    let allowed = computed({
        let id = id.clone();
        let params = params.clone();
        move || {
            w.command_context.get();
            w.read(|s| s.control_available(&id, Some(&params)))
        }
    });
    let parts = use_button_parts(
        ButtonPartsConfig::new(format!("cadio.{name}"), label.clone(), {
            let id = id.clone();
            let params = params.clone();
            move || {
                if !allowed.get_untracked() {
                    return Err("command is unavailable".into());
                }
                w.run(&id, params.clone())
            }
        })
        .disabled_fn(move || !allowed.get()),
    );
    let t = w.colors();
    let appbar = name.starts_with("appbar:");
    let compact = w.read(|s| s.window_width < 1050.);
    let appbar_history = matches!(name.as_str(), "appbar:undo" | "appbar:redo");
    let close_tab = name.starts_with("appbar:tab:close:");
    let nav = name.starts_with("nav:");
    let history = name.starts_with("history:");
    let status_filter = name == "status:filter";
    let visibility = name.starts_with("tree:vis:");
    let icon = if name == "appbar:theme" && !w.read(|s| s.dark) {
        Some(crate::icons::CadioIcon::Moon)
    } else {
        ribbon::button_icon(&name, &id, &params)
    };
    let switcher = name == "appbar:switcher" && w.read(|s| s.tabs().tabs.len() == 1);
    let quick = !switcher
        && (icon_only || appbar || nav || visibility || history || name == "tool:style")
        && (name != "appbar:palette" || compact)
        && icon.is_some();
    let detail = name.starts_with("tree:detail:");
    let mut body = row()
        .h(px(t.control_height))
        .px(px(8.))
        .rounded(px(t.radius_control))
        .bg(move || {
            if appbar || history {
                crate::theme::nsh::card()
            } else {
                crate::theme::nsh::secondary()
            }
        })
        .hover(move |v| v.bg(crate::theme::nsh::secondary))
        .active(move |v| v.bg(crate::theme::nsh::pressed));
    if !detail {
        body = body.flex_shrink_0();
    }
    if let Some(icon) = icon {
        let size = if close_tab {
            12.
        } else if name == "appbar:new_tab" || nav || history || status_filter {
            13.
        } else {
            15.
        };
        body = body.gap(px(4.));
        if appbar_history {
            body = body.child(dynamic(move || {
                let ink = if allowed.get() {
                    t.app_bar_ink
                } else {
                    t.app_bar_dim
                };
                ribbon::glyph(&crate::theme::Tokens { ink, ..t }, icon, false, size)
            }));
        } else {
            body = body.child(ribbon::glyph(&t, icon, false, size).opacity(if appbar {
                0.68
            } else {
                1.
            }));
        }
    }
    if quick {
        let shortcut = w
            .read(|s| s.registry.get(&id).and_then(|c| c.shortcut))
            .map(super::shortcuts::label);
        let hint = shortcut.map_or_else(|| label.clone(), |k| format!("{label}  {k}"));
        let size = if close_tab {
            16.
        } else if appbar {
            24.
        } else {
            20.
        };
        let tool = appbar_history || name == "tool:style";
        body = hover_warmup::attach_tooltip(
            body.w(px(if tool { 29. } else { size }))
                .h(px(if tool { 25. } else { size }))
                .opacity(move || if allowed.get() { 1_f32 } else { 0.45 })
                .px(px(0.))
                .justify_center(),
            t,
            hint,
        );
    } else if name == "appbar:palette" {
        body = body
            .w(px(134.))
            .h(px(24.))
            .gap(px(6.))
            .rounded(px(t.radius_control))
            .bg(crate::theme::nsh::muted)
            .hover(move |v| v.bg(crate::theme::nsh::secondary))
            .justify_between()
            .child(
                text(label)
                    .text_size(px(t.text_caption))
                    .text_color(crate::theme::nsh::dim),
            )
            .child(
                text(super::shortcuts::label("ctrl-k"))
                    .text_size(px(t.text_micro))
                    .text_color(crate::theme::nsh::dim)
                    .bg(crate::theme::nsh::secondary)
                    .rounded(px(t.radius_chip))
                    .px(px(5.)),
            );
    } else {
        let primary = name == "panel:add_body";
        let compact_caption =
            detail || nav || name.starts_with("compass:") || name == "inspector:config:add";
        let inverse = match name.as_str() {
            "sketch:close" => true,
            "source:mode:rust" => {
                w.read(|s| s.source().mode == crate::session::builtin::SourceMode::Rust)
            }
            "source:mode:program" => {
                w.read(|s| s.source().mode == crate::session::builtin::SourceMode::Program)
            }
            _ => false,
        };
        let standard_text = ui::is_standard_text_button(
            &name,
            appbar || history || nav || status_filter || detail || primary || inverse,
        );
        if standard_text {
            body = ui::style_standard_text_button(t, body, allowed);
        }
        let mut caption = text(label.clone())
            .text_color(move || {
                if inverse {
                    crate::theme::nsh::card()
                } else if primary {
                    crate::theme::nsh::accent_foreground()
                } else if standard_text {
                    crate::theme::nsh::foreground()
                } else if allowed.get() {
                    crate::theme::nsh::secondary_foreground()
                } else {
                    crate::theme::nsh::muted_foreground()
                }
            })
            .text_size(px(if name.starts_with("start:") {
                t.text_lead
            } else if compact_caption {
                t.text_micro
            } else if status_filter || name == "dimension:try" {
                t.text_caption
            } else {
                t.text_ui
            }));
        if standard_text {
            caption = caption.font_weight(FontWeight::MEDIUM);
        }
        if name == "dimension:try" {
            caption = caption.font_weight(FontWeight::SEMIBOLD).underline();
        }
        if name == "bore:source" {
            body = body
                .child(inspection::mark(t.ink, inspection::LINK))
                .child(view().flex_1());
            caption = caption
                .font_family("monospace")
                .text_size(px(t.text_caption))
                .truncate();
        }
        if detail {
            caption = caption.truncate().flex_1().min_w(px(0.));
            body = body.overflow_hidden().tooltip(tooltip_text(t, label));
        }
        body = body.child(caption);
        if name == "bore:source" {
            body = body
                .child(view().flex_1())
                .child(inspection::mark(t.ink, inspection::JUMP));
        }
    }
    if detail {
        body = body
            .w_full()
            .min_w(px(0.))
            .h(px(t.row_height - 2.))
            .pl(px(21.))
            .pr(px(8.))
            .bg(crate::theme::nsh::card)
            .overflow_hidden();
    }
    if name == "panel:add_body" {
        body = body
            .bg(crate::theme::nsh::accent)
            .hover(move |v| v.bg(crate::theme::nsh::pressed));
    }
    let control = parts.bind_trigger(body);
    named(w, name, Some(id), Some(params), control)
}

pub(super) fn local_button(
    w: Window,
    id: &str,
    title: &str,
    act: impl Fn() + Send + Sync + 'static,
) -> View {
    pane(
        w,
        id,
        ui::action_button(
            w,
            format!("cadio.{id}"),
            title,
            ui::ButtonVariant::Outline,
            move || {
                act();
                Ok(())
            },
        ),
    )
}

pub(super) fn pane(w: Window, name: impl Into<String>, content: View) -> View {
    named(w, name.into(), None, None, content)
}

pub(super) fn named(
    w: Window,
    name: String,
    id: Option<String>,
    params: Option<Value>,
    content: View,
) -> View {
    let element = element_ref();
    nsh_ui_sdk::bind_presence_element(format!("cadio.{name}"), element);
    let scroller = use_context::<ribbon::ScrollGeometry>();
    let scroll_cleanup = scroller.clone();
    let live = std::rc::Rc::new(std::cell::Cell::new(true));
    let cleanup_name = name.clone();
    let mounted = live.clone();
    cleanup(move || {
        mounted.set(false);
        if let Some(scroller) = scroll_cleanup {
            scroller.remove(&cleanup_name);
        }
        w.state.try_with(|s| {
            s.borrow_mut().handles.remove(&cleanup_name);
        });
    });
    // NSH on_layout is parent-relative. Cadio's existing handles and pointer
    // commands use logical window coordinates, including on Retina displays.
    let test_id = name.clone();
    let measure = std::rc::Rc::new(move || {
        let b = element;
        let name = name.clone();
        let id = id.clone();
        let params = params.clone();
        let live = live.clone();
        let scroller = scroller.clone();
        spawn(async move {
            let offset = scroller.as_ref().map_or(0., |s| s.offset());
            if let Some(m) = b.measure().await
                && live.get()
            {
                w.state.try_with(|s| {
                    let mut s = s.borrow_mut();
                    let enabled = id
                        .as_ref()
                        .is_some_and(|id| s.control_available(id, params.as_ref()));
                    let x = scroller.as_ref().map_or(m.page.x.0, |scroll| {
                        scroll.measure(&name, m.page.x.0, offset)
                    });
                    s.handles.insert(
                        name.clone(),
                        HandleInfo {
                            name,
                            x,
                            y: m.page.y.0,
                            width: m.frame.size.width.0,
                            height: m.frame.size.height.0,
                            command: id,
                            params,
                            enabled,
                        },
                    );
                });
            }
        });
    });
    // A sibling can move the parent without changing this child's parent-relative
    // frame. Refresh the window-relative snapshot on workspace layout transitions.
    let layout_measure = measure.clone();
    effect(move || {
        w.layout.get();
        layout_measure();
    });
    content
        .test_id(&test_id)
        .element_ref(&element)
        .on_layout(move |_: &Bounds<Points>| measure())
}

mod chrome;
use chrome::app_bar;
mod assembly_browser;
mod catalog;
mod divider;
pub(super) mod metrics;
mod palette;
pub(super) mod ribbon;
mod status;

pub(super) fn bom_panel(w: Window) -> View {
    assembly_browser::bill(w)
}

pub(super) fn drawing_inspector_panel(w: Window) -> View {
    provide_agent_scope(AgentScope::section("inspector"));
    super::drawing::inspector(w, catalog::panel(w, "inspector"))
}

pub(super) fn properties(w: Window) -> View {
    provide_agent_scope(AgentScope::section("inspector"));
    let details = computed(move || {
        w.changed.get();
        w.read(|s| s.panels().details)
    });
    let focus = computed(move || {
        w.changed.get();
        w.read(|s| {
            let doc = s.session();
            let bore = s.bore_selected() && s.motor_available();
            let step = inspection::inspect_step(s);
            (bore || step)
                && s.task.is_none()
                && s.typed.active().is_none()
                && doc.pending().is_none()
                && s.refusal_card().is_none()
                && doc.configurations().is_empty()
                && doc.mates().is_empty()
                && !s.sketch_open()
                && s.sweep_view().is_none_or(|p| p.count == 0)
        })
    });
    let t = w.colors();
    let sketching = computed(move || {
        w.changed.get();
        w.read(Workbench::sketch_open)
    });
    let report = computed(move || {
        w.changed.get();
        w.read(|s| {
            // The primary result already appears in the measurement section.
            if s.panels().measure && metrics::centroid_distance(s).is_some() {
                let m = s.session().measure_selection();
                format!("{}   {}", m.primary_label, m.formatted)
            } else {
                String::new()
            }
        })
    });
    let task = computed(move || {
        w.changed.get();
        w.read(|s| {
            s.task.as_ref().map(|t| {
                (
                    t.command.clone(),
                    t.params
                        .as_object()
                        .map(|p| p.keys().cloned().collect::<Vec<_>>())
                        .unwrap_or_default(),
                )
            })
        })
    });
    // Let section rules reach the dock edges without widening the fields.
    let body = scroll().flex_1().min_h(px(0.)).mx(px(-t.card_padding));
    col()
        .h_full()
        .min_h(px(0.))
        .overflow_hidden()
        .p(px(t.card_padding))
        .bg(crate::theme::nsh::card)
        .child(dynamic(move || {
            if w.read(Workbench::focus_mode) {
                return view();
            }
            row()
                .gap(px(3.))
                .mx(px(-t.card_padding))
                .px(px(t.card_padding))
                .h(px(24.))
                .border_b(px(1.))
                .border_color(crate::theme::nsh::border)
                .child(
                    text(move || {
                        w.changed.get();
                        w.read(|s| {
                            if let Some(d) = s.sketch_draft() {
                                format!("Sketch · {}", d.plane_label())
                            } else if s.imported_workspace() {
                                "Inspect STEP".to_owned()
                            } else {
                                "Inspector".to_owned()
                            }
                        })
                    })
                    .text_size(px(crate::theme::type_scale::PANEL_TITLE))
                    .letter_spacing(px(-0.3))
                    .font_weight(FontWeight::BOLD)
                    .text_color(crate::theme::nsh::foreground)
                    .pb(px(4.))
                    .px(px(4.)),
                )
                .child(view().flex_1())
                .child(dynamic(move || {
                    if !focus.get() {
                        return view();
                    }
                    let hint = if details.get() {
                        "Hide document details"
                    } else {
                        "Show document details"
                    };
                    inspection::press(
                        w,
                        "inspector:details",
                        hint,
                        row()
                            .w(px(26.))
                            .h(px(23.))
                            .justify_center()
                            .bg(move || {
                                if details.get() {
                                    crate::theme::nsh::muted()
                                } else {
                                    crate::theme::nsh::card()
                                }
                            })
                            .child(
                                text("•••")
                                    .text_size(px(t.text_micro))
                                    .text_color(crate::theme::nsh::dim),
                            ),
                    )
                }))
        }))
        .child(body.child(dynamic(move || {
            let in_focus = w.read(Workbench::focus_mode);
            let focus_task_only =
                in_focus && (task.get().is_some() || w.read(|s| s.typed.active().is_some()));
            let compact = !in_focus && focus.get() && !details.get();
            let mut panel = col()
                .px(px(t.card_padding))
                .pt(px(if compact || focus_task_only { 4. } else { 0. }))
                .gap(px(if compact { 1. } else { 4. }))
                .child(sketch::inspection(w));
            if !focus_task_only {
                panel = panel
                    .child(custom_features::inspector_panel(w))
                    .child(materials::inspector_panel(w))
                    .child(inspection::panel(w))
                    .child(dynamic(move || {
                        let value = report.get();
                        if compact || value.is_empty() {
                            view()
                        } else {
                            view().px(px(5.)).py(px(6.)).child(
                                text(value)
                                    .text_color(crate::theme::nsh::dim)
                                    .text_size(px(t.text_caption)),
                            )
                        }
                    }));
            }
            panel = panel.child(pending::panel(w)).child(typed::panel(w));
            if !focus_task_only {
                panel = panel.child(catalog::panel(w, "inspector"));
            }
            if let Some((id, _)) = task.get() {
                let (label, fields) = w.read(|s| {
                    let label = match id.as_str() {
                        "doc.boolean" => "Combine".to_owned(),
                        "doc.fillet_variable" => "Variable fillet".to_owned(),
                        "doc.fillet" => "Fillet".to_owned(),
                        _ => s
                            .registry
                            .get(&id)
                            .map_or(id.as_str(), |c| c.label)
                            .to_owned(),
                    };
                    let fields = s
                        .task
                        .as_ref()
                        .map(|task| {
                            crate::session::params::task_fields(&s.registry, &id, &task.params)
                        })
                        .unwrap_or_default();
                    (label, fields)
                });
                if !in_focus {
                    panel = panel.child(
                        text(label)
                            .text_color(crate::theme::nsh::foreground)
                            .text_size(px(t.text_lead)),
                    );
                }
                let has_preview = w.read(|s| {
                    s.task.as_ref().is_some_and(|task| {
                        crate::typed_tasks::preview_tone(&task.command, &task.params).is_some()
                    })
                });
                if !in_focus {
                    if has_preview {
                        panel = panel.child(button(
                            w,
                            "task:preview",
                            "Toggle preview",
                            "ui.task_preview",
                            json!({}),
                        ));
                    }
                    if id == "doc.fillet" {
                        panel = panel.child(super::focus::fillet_mode_buttons(w));
                    }
                }
                let mut secondary_fields = Vec::new();
                for f in fields {
                    let key = f.key;
                    if matches!(
                        f.kind,
                        crate::session::params::TaskFieldKind::Entity { .. }
                            | crate::session::params::TaskFieldKind::EntityList
                    ) {
                        let current = key.clone();
                        let caption = match (id.as_str(), key.as_str()) {
                            ("doc.boolean", "a") => "Target",
                            ("doc.boolean", "b") => "Tool",
                            (_, "id") => "Body",
                            _ => &f.label,
                        }
                        .to_owned();
                        let slot_label = caption.clone();
                        panel = panel
                            .child(
                                text(move || {
                                    w.changed.get();
                                    w.read(|s| {
                                        let task = s.task.as_ref()?;
                                        let value = task.params.get(&current).map_or_else(
                                            || "—".into(),
                                            |v| {
                                                v.as_str()
                                                    .map_or_else(|| v.to_string(), str::to_owned)
                                            },
                                        );
                                        Some(format!(
                                            "{}{}   {value}",
                                            if task.active_slot.as_deref() == Some(current.as_str())
                                            {
                                                "• "
                                            } else {
                                                ""
                                            },
                                            caption
                                        ))
                                    })
                                    .unwrap_or_default()
                                })
                                .text_color(crate::theme::nsh::foreground),
                            )
                            .child(
                                row()
                                    .child(button(
                                        w,
                                        format!("task:slot:{key}"),
                                        format!("Pick {}", slot_label),
                                        "ui.task_slot",
                                        json!({"key":key}),
                                    ))
                                    .child(button(
                                        w,
                                        format!("task:slot_clear:{key}"),
                                        "Clear",
                                        "ui.task_slot",
                                        json!({"key":key,"clear":true}),
                                    )),
                            );
                        continue;
                    }
                    if let crate::session::params::TaskFieldKind::Number { integer, row } = f.kind {
                        panel = panel.child(ui::task_number_field(w, key, f.label, integer, row));
                        continue;
                    }
                    if in_focus {
                        secondary_fields.push((key, f.label));
                    } else {
                        panel = panel.child(ui::task_text_field(w, key, f.label));
                    }
                }
                if in_focus && (has_preview || id == "doc.fillet" || !secondary_fields.is_empty()) {
                    let show_options = signal(false);
                    let is_fillet = id == "doc.fillet";
                    panel = panel.child(dynamic(move || {
                        let open = show_options.get();
                        let mut box_col = col().gap(px(4.)).child(
                            local_button(
                                w,
                                "focus:task:options",
                                if open { "▾ Options" } else { "▸ Options" },
                                move || show_options.set(!open),
                            )
                            .bg(AdaptiveColor::TRANSPARENT),
                        );
                        if open {
                            if has_preview {
                                box_col = box_col.child(button(
                                    w,
                                    "task:preview",
                                    "Toggle preview",
                                    "ui.task_preview",
                                    json!({}),
                                ));
                            }
                            if is_fillet {
                                box_col = box_col.child(super::focus::fillet_mode_buttons(w));
                            }
                            for (key, label) in &secondary_fields {
                                box_col = box_col.child(ui::task_text_field(
                                    w,
                                    key.clone(),
                                    label.clone(),
                                ));
                            }
                        }
                        box_col
                    }));
                }
                panel = panel.child(ui::task_feedback_slot(w, id)).child(
                    row()
                        .gap(px(6.))
                        .child(ui::command_button(
                            w,
                            "task:commit",
                            "Apply",
                            "ui.task_commit",
                            json!({}),
                            ui::ButtonVariant::Accent,
                        ))
                        .child(ui::command_button(
                            w,
                            "task:cancel",
                            "Cancel",
                            "ui.task_cancel",
                            json!({}),
                            ui::ButtonVariant::Outline,
                        )),
                );
            }
            if sketching.get() || focus_task_only {
                return panel;
            }
            panel = panel.child(super::inspector::advanced::assembly_check(w));
            if !compact || !w.read(inspection::inspect_step) {
                panel = panel.child(metrics::card(w, compact));
            }
            panel = panel.child(assembly_browser::bill(w));
            if compact {
                return panel;
            }
            panel
                .child(document_metadata::panel(w))
                .child(kinematics::panel(w))
                .child(super::parameters::panel(w))
                .child(metrics::body_card(w))
                .child(super::inspector::header(w))
                .child(document_metadata::provenance(w))
                .child(super::inspector::advanced::panel(w))
        })))
        .child(pending::ready(w))
}

fn palette(w: Window) -> View {
    palette::render(w)
}

/// Builds the desktop workbench around its embedded presentation surface. The same
/// root can be mounted in an NSH Core for keyboard and semantic-control tests.
pub fn workbench(
    state: Shared,
    changed: Signal<u64>,
    viewport: impl IntoElement,
) -> impl IntoElement {
    workbench_with_camera(state, changed, signal(0_u64), viewport)
}

pub(super) fn workbench_with_camera(
    state: Shared,
    changed: Signal<u64>,
    camera_rev: Signal<u64>,
    viewport: impl IntoElement,
) -> impl IntoElement {
    let state = stored(state);
    let last_picks = std::cell::RefCell::new(std::sync::Arc::<[cadio_viewer::Pick]>::from([]));
    let command_context = computed(move || {
        changed.get();
        state.with(|state| {
            let wb = state.borrow();
            let doc = wb.session();
            let cur = doc.view().selection().picks();
            let picks = {
                let mut cached = last_picks.borrow_mut();
                if cached.as_ref() != cur {
                    *cached = std::sync::Arc::from(cur);
                }
                cached.clone()
            };
            CommandContext {
                tab: wb.active_tab_id(),
                revision: doc.revision(),
                rollback: doc.rollback(),
                undo: doc.undo_depth(),
                sketch_undo: wb.sketch_draft().map(|d| d.undo_depth() > 0),
                redo: doc.redo_depth(),
                pending: doc.pending().is_some(),
                file_undo: doc.has_design_undo(),
                review: wb.review().generation,
                picks,
            }
        })
    });
    let layout = computed(move || {
        changed.get();
        state.with(|s| {
            let s = s.borrow();
            (
                [
                    s.sketch_open(),
                    s.drawing().is_open(),
                    s.panels().source,
                    s.panels().measure,
                    s.agent_open,
                    s.dock_split,
                    s.refusal_card().is_some(),
                    s.imported_workspace(),
                ],
                s.active_focus_drawer(),
                s.workspace,
                s.window_width,
                nsh_core::element::window().height.0,
                s.session().view().viewport(),
            )
        })
    });
    let catalog = catalog::watch(state, command_context);
    let sketch_context = computed(move || {
        changed.get();
        state.with(|state| state.borrow().sketch_draft().map(|d| d.context()))
    });
    let w = Window {
        sketch_context,
        feature_edit: stored(super::parameters::FeatureEdit::default()),
        layout,
        catalog,
        state,
        changed,
        camera_rev,
        command_context,
    };
    effect(move || {
        let width = nsh_core::element::window().width.0;
        let dark = nsh_core::element::dark();
        w.workbench_event(|s| {
            s.window_width = width;
            if s.follow_system {
                s.system_dark = dark;
                s.dark = dark;
            }
            Ok(())
        })
    });
    let appearance = computed(move || {
        changed.get();
        w.read(|s| (s.follow_system, s.dark))
    });
    effect(move || {
        let (follow_system, is_dark) = appearance.get();
        crate::theme::nsh::sync_appearance(follow_system, is_dark);
    });
    let t = w.colors();
    let updater = super::updates::Updater::new();
    #[cfg(target_os = "macos")]
    desktop_menu::install(w, updater);
    effect(move || {
        changed.get();
        let target = w.state.with(|s| s.borrow_mut().save_picker.take());
        if let Some(target) = target {
            if let Err(reason) = super::native_panel::guard_save_panel() {
                w.state.with(|s| s.borrow_mut().status = reason);
                w.notify();
                return;
            }
            spawn(async move {
                use nsh_core::file_dialog::{FileFilter, SaveDialog};
                match super::native_panel::save_path(
                    SaveDialog::new()
                        .file_name("Untitled.cadio")
                        .filter(FileFilter::new("Cadio document", ["cadio"])),
                )
                .await
                {
                    Ok(Some(path)) => w.state.with(|s| {
                        let mut s = s.borrow_mut();
                        if let Err(e) = s.save_at(target, &path) {
                            s.status = e.to_string();
                        }
                    }),
                    Err(e) => w.state.with(|s| s.borrow_mut().status = e),
                    Ok(None) => {}
                }
                w.notify();
            });
        }
    });
    // Keys bound with on_key_with belong to their scope. Unmount that scope
    // while the platform owns an alert, including its Escape/Return bindings.
    let quit_dialog = computed(move || {
        changed.get();
        w.read(|s| s.quit_dialog)
    });
    let bindings = dynamic(move || {
        if !quit_dialog.get() {
            super::shortcuts::install(w);
        }
        view().hidden()
    });
    effect(move || {
        changed.get();
        let pending = w.state.with(|s| std::mem::take(&mut s.borrow_mut().picker));
        if pending {
            if let Err(reason) = super::native_panel::guard_open_panel() {
                w.state.with(|s| s.borrow_mut().status = reason);
                w.notify();
                return;
            }
            spawn(async move {
                match super::native_panel::open_paths(nsh_core::file_dialog::OpenDialog::files())
                    .await
                {
                    Ok(Some(paths)) => batch(|| {
                        for path in paths {
                            let _ = w.run("ui.open_tab", json!({"path":path}));
                        }
                    }),
                    Ok(None) => {}
                    Err(e) => {
                        w.state.with(|s| s.borrow_mut().status = e);
                        w.notify();
                    }
                }
            });
        }
    });
    fn watch_state<T: PartialEq + Clone + 'static>(w: Window, f: fn(&Workbench) -> T) -> Memo<T> {
        let changed = w.changed;
        computed(move || {
            changed.get();
            w.read(f)
        })
    }
    let watch = move |f: fn(&Workbench) -> bool| watch_state(w, f);
    let dark = watch(|s| s.dark);
    let dock = workspace::layout(w);
    let left_width = computed(move || dock.get().left_width.unwrap_or(208.));
    let right_width = computed(move || dock.get().right_width);
    let focus_mode = watch(Workbench::focus_mode);
    let focus_drawer = watch_state(w, Workbench::active_focus_drawer);
    let focus_dock_width = signal(None::<f32>);
    effect(move || {
        focus_drawer.get();
        focus_dock_width.set(None);
    });
    let focus_parameters_open = watch(Workbench::focus_parameters_open);
    let focus_parts_open = watch(Workbench::focus_parts_open);
    let focus_history_open = watch(Workbench::focus_history_open);
    let browser_open = computed(move || !focus_mode.get() && dock.get().browser);
    let side_open = computed(move || !focus_mode.get() && dock.get().side);
    let history_open = computed(move || !focus_mode.get() && dock.get().history);
    let bar_state = watch_state(w, |s| {
        (
            s.mode(),
            s.focus_mode(),
            s.window_width,
            s.follow_system,
            s.start,
            s.tabs().tabs.len(),
        )
    });
    let drawing_open = watch(|s| s.drawing().is_open());
    let split = watch(|s| s.dock_split);
    let selected_ribbon = watch_state(w, |s| {
        (
            s.ribbon.clone(),
            s.sketch_open(),
            s.drawing().is_open(),
            s.workspace.expanded,
        )
    });
    let design_open = watch(|s| s.session().design().is_some());
    let source_open = watch_state(w, |s| (s.panels().source, s.active_tab_id()));
    let sketch_open = watch(Workbench::sketch_open);
    let sketch_paint_key = computed(move || {
        let tick = changed.get();
        w.read(|s| s.sketch_open().then(|| (tick, camera_rev.get(), s.dark)))
    });
    let recovery_open = watch(|s| s.recovery_offered());
    let start = watch(|s| s.start && !s.recovery_offered());
    let palette_open = watch(|s| s.palette);
    let review_mode = watch(|s| s.mode() == crate::workspace::Mode::Review);
    let agent_open = watch(|s| s.agent_open);
    let diff_state = watch_state(w, |s| {
        (
            s.review().open,
            s.review().pending.is_some(),
            s.review().generation,
        )
    });
    let diff_open = computed(move || diff_state.get().0);
    let patch_pending = computed(move || diff_state.get().1);
    let task_open = watch(workspace::has_task);
    let prop_focus = computed(move || drawing_open.get() || task_open.get());
    let source_side = computed(move || source_open.get().0 && !split.get());
    let dock_override = signal(None::<dock::Side>);
    dock::install_auto_focus(
        diff_state,
        agent_open,
        source_side,
        design_open,
        prop_focus,
        dock_override,
    );
    let side = computed(move || {
        if focus_mode.get() {
            return dock::Side::Closed;
        }
        dock::resolve_side(dock::DockInputs {
            side_open: side_open.get(),
            diff_open: diff_open.get(),
            agent_open: agent_open.get(),
            drawing_open: drawing_open.get(),
            task_open: task_open.get(),
            source_side: source_side.get(),
            design_open: design_open.get(),
            override_tab: dock_override.get(),
        })
    });
    let showing_side_diff = computed(move || side.get() == dock::Side::Diff || focus_mode.get());
    let inspector = computed(move || side.get() == dock::Side::Properties);
    let status = computed(move || {
        changed.get();
        w.read(|s| {
            if s.status.is_empty() {
                "ready".into()
            } else {
                s.status.clone()
            }
        })
    });
    let focus_task_open = computed(move || {
        changed.get();
        w.read(|s| {
            s.focus_mode()
                && !s.start
                && !s.sketch_open()
                && !s.drawing().is_open()
                && (s.task.is_some()
                    || s.typed.active().is_some()
                    || s.session().pending().is_some()
                    || s.panels().measure)
        })
    });
    let side_width = move || {
        let win_w = bar_state.get().2;
        if let Some(fd) = focus_drawer.get() {
            focus_dock_width
                .get()
                .map(|w| super::focus_dock::clamp_width(w, win_w))
                .unwrap_or_else(|| super::focus_dock::default_width(fd, win_w))
        } else {
            right_width
                .get()
                .unwrap_or_else(|| dock::default_width(side.get(), win_w, review_mode.get()))
        }
    };
    let has_right_dock =
        computed(move || side.get() != dock::Side::Closed || focus_drawer.get().is_some());
    col()
        .w_full()
        .h_full()
        .bg(crate::theme::nsh::background)
        .child(dynamic(move || {
            dark.get();
            bar_state.get();
            let _ = nsh_core::element::desktop::title_bar();
            nsh_core::element::untracked(|| app_bar(w))
        }))
        .child(documents::panels(w))
        .child(dynamic(move || {
            if recovery_open.get() {
                row()
                    .w_full()
                    .items_center()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(5.))
                    .bg(crate::theme::nsh::secondary)
                    .border_b(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .child(ui::status_badge(w, "Recovery", ui::BadgeVariant::Ink))
                    .child(
                        text("Unsaved work is available for recovery")
                            .flex_1()
                            .text_size(px(t.text_caption))
                            .text_color(crate::theme::nsh::foreground),
                    )
                    .child(ui::command_button(
                        w,
                        "recovery:recover",
                        "Recover",
                        "doc.recover",
                        json!({}),
                        ui::ButtonVariant::Accent,
                    ))
                    .child(ui::command_button(
                        w,
                        "recovery:discard",
                        "Discard recovery",
                        "doc.discard_recovery",
                        json!({}),
                        ui::ButtonVariant::Outline,
                    ))
            } else {
                view()
            }
        }))
        .child(dynamic(move || {
            dark.get();
            if start.get() || focus_mode.get() {
                return view();
            }
            selected_ribbon.get();
            ribbon::render(w, inspector)
        }))
        .child(dynamic(move || {
            if focus_mode.get()
                || !sketch_open.get()
                || (selected_ribbon.get().0 == "Sketch" && !selected_ribbon.get().3)
            {
                return view();
            }
            sketch::bar(w, inspector)
        }))
        .child(dynamic(move || {
            dark.get();
            if start.get() {
                bar_state.get();
                start::page(w)
            } else {
                view()
            }
        }))
        .child(
            row()
                .style_when(move || start.get(), |v| v.hidden())
                .w_full()
                .flex_1()
                .min_h(px(0.))
                .child(dynamic(move || {
                    dark.get();
                    if !browser_open.get() {
                        return view();
                    }
                    pane(
                        w,
                        "card:browser",
                        view()
                            .w(move || px(left_width.get()))
                            .h_full()
                            .flex_shrink_0()
                            .child(pane(w, "browser", assembly_browser::panel(w).w_full())),
                    )
                }))
                .child(
                    divider::handle(
                        w,
                        "browser",
                        1.,
                        move || left_width.get_untracked(),
                        move |v| {
                            w.workbench_event(|s| {
                                let mode = s.mode();
                                s.workspace.layout_mut(mode).left_width = Some(v);
                                Ok(())
                            })
                        },
                    )
                    .style_when(move || !browser_open.get(), |v| v.hidden()),
                )
                .child(
                    col()
                        .relative()
                        .h_full()
                        .flex_1()
                        .min_w(px(0.))
                        .child(
                            view()
                                .w_full()
                                .flex_1()
                                .min_h(px(0.))
                                .style_when(move || drawing_open.get(), |v| v.hidden())
                                .relative()
                                .child(viewport)
                                .child(
                                    canvas(move || {
                                        if sketch_paint_key.get().is_some() {
                                            sketch::paint(w)
                                        } else {
                                            Painter::new()
                                        }
                                    })
                                    .absolute()
                                    .top(px(0.))
                                    .left(px(0.))
                                    .w_full()
                                    .h_full()
                                    .pointer_events(nsh_core::PointerEvents::None),
                                )
                                .child(sketch::overlay(w))
                                .child(super::gizmo::overlay(w))
                                .child(super::hud::compass(w))
                                .child(super::adaptive_rail::rail(w))
                                .child(super::adaptive_rail::measurement_strip(w))
                                .child(super::focus_create::empty_doc_starter(w))
                                .child(super::motion_bar::overlay(w))
                                .child(super::print_preview::overlay(w))
                                .child(super::stress_heatmap::overlay(w))
                                .child(super::review::viewport_banner(
                                    w,
                                    showing_side_diff,
                                    move || {
                                        if !w.read(|s| s.review().open) {
                                            let _ = w.run("ui.toggle_diff", json!({}));
                                        }
                                        dock_override.set(Some(dock::Side::Diff));
                                    },
                                ))
                                .child(super::agent_bar::overlay(w))
                                .child(inspection::annotation(w))
                                .child(super::inspector::context(w))
                                .on_context_menu(move |e: &nsh_core::ContextMenuEvent| {
                                    let _ = w.run(
                                        "ui.viewport_menu",
                                        json!({"x":e.position.x.0,"y":e.position.y.0}),
                                    );
                                }),
                        )
                        .child(dynamic(move || {
                            if drawing_open.get() {
                                super::drawing::panel(w)
                            } else {
                                view()
                            }
                        }))
                        .child(dynamic(move || {
                            if !start.get() && history_open.get() {
                                view().child(super::inspector::history(w))
                            } else {
                                view()
                            }
                        }))
                        .child(dynamic(move || {
                            dark.get();
                            if focus_task_open.get() {
                                super::focus::task_card(w)
                            } else if focus_parts_open.get() {
                                super::focus_panels::parts_card(w)
                            } else if focus_history_open.get() {
                                super::focus_panels::history_card(w)
                            } else if focus_parameters_open.get() {
                                super::focus::parameters_drawer(w)
                            } else {
                                view()
                            }
                        })),
                )
                .child(
                    divider::handle(w, "properties", -1., side_width, move |v| {
                        if w.read(Workbench::focus_mode) {
                            focus_dock_width.set(Some(v));
                        } else {
                            w.workbench_event(|s| {
                                let mode = s.mode();
                                s.workspace.layout_mut(mode).right_width = Some(v);
                                Ok(())
                            });
                        }
                    })
                    .style_when(move || !has_right_dock.get(), |v| v.hidden()),
                )
                .child(dynamic(move || {
                    dark.get();
                    if focus_mode.get() {
                        return match focus_drawer.get() {
                            Some(active) => super::focus_dock::drawer(w, active, side_width),
                            None => view(),
                        };
                    }
                    let active = side.get();
                    if active == dock::Side::Closed {
                        return view();
                    }
                    let p_focus = prop_focus.get();
                    dock::pro_panel(
                        w,
                        dock::TabBarProps {
                            active,
                            diff_open: diff_open.get(),
                            patch_pending: patch_pending.get(),
                            source_side: source_side.get() && !p_focus,
                            design_open: design_open.get() && !p_focus,
                            agent_open: agent_open.get(),
                            dock_override,
                        },
                        drawing_open.get(),
                        task_open.get(),
                        side_width,
                    )
                })),
        )
        .child(dynamic(move || {
            dark.get();
            if side_open.get() && source_open.get().0 && split.get() {
                super::source::panel(w)
            } else {
                view()
            }
        }))
        .child(dynamic(move || {
            if focus_mode.get() {
                view()
            } else {
                view().child(super::inspector::refusal_card(w))
            }
        }))
        .child(
            status::strip(
                w,
                dark,
                status,
                updater.control(crate::theme::nsh::dim, t.text_caption, focus_mode),
            )
            .style_when(move || start.get(), |v| v.hidden()),
        )
        .child(bindings)
        .child(dynamic(move || {
            if !focus_mode.get() {
                return view().hidden();
            }
            w.changed.get();
            if w.read(|s| s.refusal_card().is_some()) {
                view()
                    .absolute()
                    .left(px(0.))
                    .right(px(0.))
                    .bottom(px(74.))
                    .z_index(28)
                    .flex()
                    .flex_row()
                    .justify_center()
                    .pointer_events(nsh_core::PointerEvents::BoxNone)
                    .child(
                        view()
                            .max_w(px(560.))
                            .pointer_events(nsh_core::PointerEvents::Auto)
                            .child(super::inspector::refusal_card(w)),
                    )
            } else {
                view().hidden()
            }
        }))
        .child(documents::switcher_overlay(w))
        .child(dynamic(move || {
            if palette_open.get() {
                palette(w)
            } else {
                view()
            }
        }))
        .child(ribbon::menu_overlay(w))
        .child(super::share::popover_overlay(w))
        .child(super::focus_create::popover_overlay(w))
        .child(super::focus_dock::inspect_popover_overlay(w))
}

mod documents;
mod typed;

#[cfg(target_os = "macos")]
mod desktop_menu;
pub(super) mod sketch;

//! Native workbench chrome. Buttons expose the same command and arguments to NSH
//! accessibility, to pointer input and to Cadio's existing control protocol.
mod document_metadata;
mod kinematics;
mod pending;
mod workspace;
use super::{Shared, state::Workbench};
use crate::session::HandleInfo;
use nsh_core::element::input;
use nsh_core::prelude::*;
use nsh_ui_sdk::{ButtonPartsConfig, use_button_parts};
use serde_json::{Value, json};

#[derive(Clone, Copy)]
pub(super) struct Window {
    pub(super) feature_edit: Stored<super::parameters::FeatureEdit>,
    state: Stored<Shared>,
    pub(super) changed: Signal<u64>,
    pub(super) command_context: Memo<CommandContext>,
    catalog: Memo<catalog::Catalog>,
    layout: Memo<(bool, bool, bool, bool, bool, bool, bool)>,
}

/// Inputs that affect command availability and the inspector. Orbit and hover keep these unchanged.
#[derive(Clone, PartialEq)]
pub(super) struct CommandContext {
    tab: u64,
    revision: u64,
    rollback: usize,
    undo: usize,
    redo: usize,
    pending: bool,
    file_undo: bool,
    review: u64,
    picks: Vec<cadio_viewer::Pick>,
}

impl Window {
    pub(super) fn read<T>(self, f: impl FnOnce(&Workbench) -> T) -> T {
        // Do not retain NSH Stored's exclusive guard while rendering nested controls.
        let state = self.state.with(|s| s.clone());
        f(&state.borrow())
    }
    pub(super) fn run(self, id: &str, params: Value) -> Result<(), String> {
        let result = self
            .state
            .with(|s| s.borrow_mut().press_control(id, params, None));
        self.changed.update(|n| *n = n.wrapping_add(1));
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
    pub(super) fn edit_rust_buffer(self, text: &str) {
        self.state.with(|s| s.borrow_mut().edit_rust_buffer(text));
        self.notify();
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
        .bg(color!(t, card_header))
        .child(
            text(hint)
                .text_size(px(t.text_caption))
                .text_color(color!(t, ink)),
        )
}

pub(super) fn button(
    w: Window,
    name: impl Into<String>,
    label: impl Into<String>,
    command: &str,
    params: Value,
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
    let quick =
        (appbar || nav || visibility || history) && name != "appbar:palette" && icon.is_some();
    let mut body = row()
        .flex_shrink_0()
        .h(px(t.control_height))
        .px(px(8.))
        .rounded(px(t.radius_control))
        .bg(if appbar {
            color!(t, app_bar)
        } else if history {
            color!(t, card)
        } else {
            color!(t, chip)
        })
        .hover(move |v| {
            v.bg(if appbar {
                color!(t, app_bar_alt)
            } else {
                color!(t, hover)
            })
        });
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
        body = body
            .w(px(size))
            .h(px(size))
            .opacity(move || {
                if appbar_history || allowed.get() {
                    1_f32
                } else {
                    0.45
                }
            })
            .px(px(0.))
            .justify_center()
            .tooltip(tooltip_text(t, hint));
    } else if name == "appbar:palette" {
        body = body
            .w(px(180.))
            .h(px(24.))
            .gap(px(6.))
            .rounded(px(12.))
            .border(px(1.))
            .border_color(color!(t, card_border))
            .bg(color!(t, app_bar_alt))
            .child(
                text(label)
                    .text_size(px(t.text_caption))
                    .text_color(color!(t, app_bar_dim)),
            )
            .child(
                text(super::shortcuts::label("ctrl-k"))
                    .text_size(px(t.text_micro))
                    .text_color(color!(t, app_bar_dim))
                    .bg(color!(t, app_bar))
                    .border(px(1.))
                    .border_color(color!(t, card_border))
                    .rounded(px(t.radius_chip))
                    .px(px(5.)),
            );
    } else {
        let primary = name == "panel:add_body";
        let detail = name.starts_with("tree:detail:");
        let compact_caption =
            detail || nav || name.starts_with("compass:") || name == "inspector:config:add";
        let inverse = match name.as_str() {
            "source:mode:rust" => {
                w.read(|s| s.source().mode == crate::session::builtin::SourceMode::Rust)
            }
            "source:mode:program" => {
                w.read(|s| s.source().mode == crate::session::builtin::SourceMode::Program)
            }
            _ => false,
        };
        let mut caption = text(label.clone())
            .text_color(move || {
                if inverse {
                    color!(t, card)
                } else if primary {
                    color!(t, on_accent)
                } else if allowed.get() {
                    color!(t, chip_ink)
                } else {
                    color!(t, muted)
                }
            })
            .text_size(px(if compact_caption {
                t.text_micro
            } else if status_filter {
                t.text_caption
            } else {
                t.text_ui
            }));
        if detail {
            caption = caption.truncate().flex_1().min_w(px(0.));
            body = body.overflow_hidden().tooltip(tooltip_text(t, label));
        }
        body = body.child(caption);
    }
    if name.starts_with("tree:detail:") {
        body = body
            .h(px(t.row_height - 2.))
            .ml(px(21.))
            .px(px(0.))
            .bg(color!(t, card))
            .overflow_hidden();
    }
    if name == "panel:add_body" {
        body = body
            .bg(color!(t, accent))
            .hover(move |v| v.bg(color!(t, pressed)));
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
    let t = w.colors();
    let label = title.to_owned();
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{id}"),
        title.to_owned(),
        move || {
            act();
            Ok(())
        },
    ));
    pane(
        w,
        id,
        parts.bind_trigger(
            view()
                .flex_shrink_0()
                .h(px(t.control_height))
                .px(px(6.))
                .justify_center()
                .rounded(px(t.radius_control))
                .bg(color!(t, chip))
                .child(
                    text(label)
                        .text_size(px(t.text_ui))
                        .text_color(color!(t, chip_ink)),
                ),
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

fn app_bar(w: Window) -> View {
    let t = w.colors();
    let tabs = computed(move || {
        w.changed.get();
        w.read(|s| s.tabs().tabs)
    });
    let tab_space = signal(480_f32);
    let geometry = ribbon::ScrollGeometry::default();
    let sampled = geometry.clone();
    let separator = || {
        view()
            .w(px(1.))
            .h(px(14.))
            .flex_shrink_0()
            .bg(color!(t, rule))
    };
    row()
        .w_full()
        .h(px(t.app_bar_height))
        .flex_shrink_0()
        .gap(px(t.gap))
        .px(px(8.))
        .bg(color!(t, app_bar))
        .child(
            row()
                .px(px(8.))
                .flex_shrink_0()
                .child(pane(w, "appbar:brand", {
                    let ink = t.app_bar_ink;
                    let svg_text = include_str!("../../assets/wordmark.svg").replace(
                        "currentColor",
                        &format!(
                            "rgb({},{},{})",
                            (ink.r * 255.).round() as u8,
                            (ink.g * 255.).round() as u8,
                            (ink.b * 255.).round() as u8
                        ),
                    );
                    view().w(px(76.)).h(px(15.3)).child(
                        svg(nsh_core::element::ImageSrc::svg_markup(&svg_text))
                            .w_full()
                            .h_full(),
                    )
                })),
        )
        .child(separator())
        .child(button(w, "appbar:open", "Open…", "ui.picker", json!({})))
        .child(button(w, "appbar:save", "Save", "doc.save", json!({})))
        .child(ribbon::menu_button(
            w,
            crate::ribbon::RibbonMenu::Export,
            "appbar:export",
            "Export ▾",
        ))
        .child(separator())
        .child(button(w, "appbar:undo", "Undo", "edit.undo", json!({})))
        .child(button(w, "appbar:redo", "Redo", "doc.redo", json!({})))
        .child(workspace::modes(w))
        .child(separator())
        .child(
            scroll()
                .horizontal()
                .flex_1()
                .min_w(px(0.))
                .h(px(24.))
                .test_id("appbar:tab_scroll")
                .on_layout(move |b: &Bounds<Points>| tab_space.set(b.size.width.0))
                .on_scroll(move |e: &ScrollEvent| geometry.scroll(w, e.offset.x.0))
                .child(dynamic(move || {
                    provide_context(sampled.clone());
                    let tabs = tabs.get();
                    let cap = match tabs.len() {
                        1..=3 => 168.,
                        4..=5 => 136.,
                        count => (720. / count.max(1) as f32).clamp(52., 108.),
                    };
                    let available = (tab_space.get() - 166.) / tabs.len().max(1) as f32;
                    let cap = cap.min(available.max(52.));
                    let mut list = row().gap(px(4.)).h(px(24.));
                    for tab in tabs {
                        list = list.child(document_tab(w, tab, cap));
                    }
                    list.child(button(w, "appbar:new_tab", "New", "ui.new_tab", json!({})))
                        .child(button(
                            w,
                            "appbar:switcher",
                            "Documents",
                            "ui.switcher",
                            json!({}),
                        ))
                        .child(super::design::open(w))
                })),
        )
        .child(button(
            w,
            "appbar:theme",
            "Theme",
            "ui.toggle_theme",
            json!({}),
        ))
        .child(button(
            w,
            "appbar:palette",
            "Search commands…",
            "ui.palette",
            json!({}),
        ))
}

fn document_tab(w: Window, tab: crate::session::builtin::TabSummaryInfo, cap: f32) -> View {
    let t = w.colors();
    let active = tab.active;
    let index = tab.index;
    let label = if tab.dirty {
        format!("{}*", tab.name)
    } else {
        tab.name
    };
    let name = format!("appbar:tab:{index}");
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{name}"),
        label.clone(),
        move || w.run("ui.switch_tab", json!({"index":index})),
    ));
    let mut title = row()
        .gap(px(5.))
        .h(px(22.))
        .min_w(px(28.))
        .max_w(px(cap - 21.))
        .pl(px(if active { 6. } else { 8. }))
        .pr(px(4.))
        .overflow_hidden()
        .tooltip(tooltip_text(t, tab.title));
    if active {
        title = title.child(
            view()
                .w(px(2.))
                .h(px(10.))
                .rounded(px(1.))
                .bg(color!(t, accent))
                .flex_shrink_0(),
        );
    }
    title = title.child(
        text(label)
            .text_size(px(t.text_caption))
            .truncate()
            .text_color(if active {
                color!(t, app_bar_ink)
            } else {
                color!(t, app_bar_dim)
            }),
    );
    row()
        .min_w(px(52.))
        .h(px(24.))
        .flex_shrink_0()
        .rounded(px(t.radius_control))
        .border(px(1.))
        .border_color(if active {
            color!(t, card_border)
        } else {
            color!(t, app_bar)
        })
        .bg(if active {
            color!(t, app_bar_alt)
        } else {
            color!(t, app_bar)
        })
        .child(named(
            w,
            name,
            Some("ui.switch_tab".into()),
            Some(json!({"index":index})),
            parts.bind_trigger(title),
        ))
        .child(
            button(
                w,
                format!("appbar:tab:close:{index}"),
                "Close tab",
                "ui.close_tab",
                json!({"index":index}),
            )
            .mr(px(3.))
            .bg(if active {
                color!(t, app_bar_alt)
            } else {
                color!(t, app_bar)
            }),
        )
}

mod assembly_browser;
mod catalog;
mod divider;
mod metrics;
pub(super) mod ribbon;
mod status;

fn ribbon(w: Window) -> View {
    ribbon::render(w)
}

fn browser(w: Window) -> View {
    let t = w.colors();
    let rows = computed(move || {
        w.command_context.get();
        w.read(|s| {
            (
                s.session().name().to_owned(),
                assembly_browser::feature_rows(s),
            )
        })
    });
    col()
        .h_full()
        .px(px(t.card_padding))
        .gap(px(4.))
        .bg(color!(t, card))
        .child(
            row()
                .gap(px(5.))
                .h(px(28.))
                .border_b(px(1.))
                .border_color(color!(t, rule))
                .child(ribbon::glyph(
                    &t,
                    crate::icons::CadioIcon::DisplayLayers,
                    false,
                    14.,
                ))
                .child(
                    text("Browser")
                        .text_size(px(t.text_body))
                        .text_color(color!(t, dim))
                        .flex_1(),
                )
                .child(
                    text(move || format!("{} bodies", rows.get().1.len()))
                        .text_size(px(t.text_micro))
                        .text_color(color!(t, chip_ink))
                        .px(px(4.))
                        .rounded(px(t.radius_chip))
                        .bg(color!(t, chip)),
                ),
        )
        .child(scroll().flex_1().child(dynamic(move || {
            let (document, rows) = rows.get();
            let tree_label = |s| {
                text(s)
                    .truncate()
                    .text_size(px(t.text_body))
                    .text_color(color!(t, ink))
            };
            let mut list = col()
                .gap(px(2.))
                .child(
                    row()
                        .gap(px(6.))
                        .h(px(24.))
                        .child(ribbon::glyph(
                            &t,
                            crate::icons::CadioIcon::FolderOpen,
                            true,
                            14.,
                        ))
                        .child(tree_label(document)),
                )
                .child(pane(
                    w,
                    "tree:bodies",
                    row()
                        .gap(px(5.))
                        .px(px(10.))
                        .h(px(22.))
                        .child(ribbon::glyph(
                            &t,
                            crate::icons::CadioIcon::DisplayLayers,
                            false,
                            12.,
                        ))
                        .child(tree_label("Bodies".into())),
                ));
            if rows.is_empty() {
                list = list.child(
                    text("Start a document or open an example").text_color(color!(t, muted)),
                );
                for example in crate::gallery::GALLERY_EXAMPLES {
                    let path = crate::gallery::resolve_gallery_path(example.file);
                    if std::path::Path::new(&path).is_file() {
                        list = list.child(button(
                            w,
                            format!("start:gallery:{}", example.slug),
                            example.title,
                            "ui.open_tab",
                            json!({"path":path}),
                        ));
                    }
                }
            }
            let mut rail = col()
                .ml(px(15.))
                .pl(px(5.))
                .border_l(px(1.))
                .border_color(color!(t, rule));
            for feature in rows {
                rail = rail.child(assembly_browser::feature(w, feature));
            }
            list.child(rail)
                .child(document_metadata::tree_mates(w))
                .child(catalog::panel(w, "tree"))
        })))
}

fn properties(w: Window) -> View {
    let t = w.colors();
    let report = computed(move || {
        w.changed.get();
        w.read(|s| {
            let mut rows = Vec::new();
            if s.panels().measure {
                let m = s.session().measure_selection();
                rows.push(format!("Measure   {}   {}", m.primary_label, m.formatted));
            }
            rows.join("\n")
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
    col()
        .h_full()
        .p(px(t.card_padding))
        .bg(color!(t, card))
        .child(
            row()
                .gap(px(3.))
                .h(px(24.))
                .border_b(px(1.))
                .border_color(color!(t, rule))
                .child(
                    text("Inspector")
                        .text_size(px(t.text_caption))
                        .text_color(color!(t, accent_ink))
                        .px(px(4.))
                        .rounded(px(t.radius_control))
                        .bg(color!(t, accent_soft)),
                )
                .child(
                    button(
                        w,
                        "inspector:mode:rust",
                        "Rust DSL",
                        "ui.source_mode",
                        json!({"mode":"rust"}),
                    )
                    .px(px(4.)),
                )
                .child(
                    button(
                        w,
                        "inspector:mode:program",
                        "Program",
                        "ui.source_mode",
                        json!({"mode":"program"}),
                    )
                    .px(px(4.)),
                )
                .child(view().flex_1())
                .child(
                    button(w, "dock:split", "Split", "ui.right_dock_split", json!({})).px(px(4.)),
                ),
        )
        .child(
            text(move || report.get())
                .text_color(color!(t, ink))
                .text_size(px(t.text_caption)),
        )
        .child(sketch::inspection(w))
        .child(scroll().flex_1().child(dynamic(move || {
            let mut panel = col()
                .gap(px(4.))
                .child(metrics::card(w))
                .child(assembly_browser::bill(w))
                .child(document_metadata::panel(w))
                .child(kinematics::panel(w))
                .child(pending::panel(w))
                .child(catalog::panel(w, "inspector"))
                .child(typed::panel(w))
                .child(super::parameters::panel(w))
                .child(metrics::body_card(w))
                .child(super::inspector::header(w))
                .child(document_metadata::provenance(w))
                .child(super::inspector::advanced::panel(w));
            if let Some((id, _)) = task.get() {
                let (label, fields) = w.read(|s| {
                    let label = s
                        .registry
                        .get(&id)
                        .map_or(id.as_str(), |c| c.label)
                        .to_owned();
                    let fields = s
                        .task
                        .as_ref()
                        .map(|task| {
                            crate::session::params::task_fields(&s.registry, &id, &task.params)
                        })
                        .unwrap_or_default();
                    (label, fields)
                });
                panel = panel.child(
                    text(label)
                        .text_color(color!(t, ink))
                        .text_size(px(t.text_lead)),
                );
                if w.read(|s| {
                    s.task.as_ref().is_some_and(|task| {
                        crate::typed_tasks::preview_tone(&task.command, &task.params).is_some()
                    })
                }) {
                    panel = panel.child(button(
                        w,
                        "task:preview",
                        "Toggle preview",
                        "ui.task_preview",
                        json!({}),
                    ));
                }
                if id == "doc.fillet" {
                    let fillet = computed(move || {
                        w.changed.get();
                        w.read(|s| {
                            s.task
                                .as_ref()
                                .filter(|task| task.command == "doc.fillet")
                                .map(|task| task.params.clone())
                        })
                    });
                    panel = panel.child(dynamic(move || {
                        let Some(base) = fillet.get() else {
                            return view();
                        };
                        let mut chordal = base.clone();
                        chordal["radius"] = json!(0);
                        chordal["chordal_width"] = json!(1.0);
                        if let Some(map) = chordal.as_object_mut() {
                            map.remove("overflow_mode");
                        }
                        let mut trim = base;
                        if let Some(map) = trim.as_object_mut() {
                            map.remove("chordal_width");
                        }
                        trim["overflow_mode"] = json!("trim_at_keep_edge");
                        if trim["radius"].as_f64().unwrap_or(0.) <= 0. {
                            trim["radius"] = json!(1.);
                        }
                        row()
                            .child(button(
                                w,
                                "task:fillet:mode:chordal",
                                "Chordal",
                                "ui.task",
                                json!({"command":id,"params":chordal}),
                            ))
                            .child(button(
                                w,
                                "task:fillet:mode:trim_at_keep_edge",
                                "Trim at keep edge",
                                "ui.task",
                                json!({"command":id,"params":trim}),
                            ))
                    }));
                }
                for f in fields {
                    let key = f.key;
                    if matches!(
                        f.kind,
                        crate::session::params::TaskFieldKind::Entity { .. }
                            | crate::session::params::TaskFieldKind::EntityList
                    ) {
                        let current = key.clone();
                        panel = panel
                            .child(
                                text(move || {
                                    w.changed.get();
                                    w.read(|s| {
                                        let task = s.task.as_ref()?;
                                        let value = task
                                            .params
                                            .get(&current)
                                            .map_or_else(|| "—".into(), Value::to_string);
                                        Some(format!(
                                            "{}{}   {value}",
                                            if task.active_slot.as_deref() == Some(current.as_str())
                                            {
                                                "• "
                                            } else {
                                                ""
                                            },
                                            current
                                        ))
                                    })
                                    .unwrap_or_default()
                                })
                                .text_color(color!(t, ink)),
                            )
                            .child(
                                row()
                                    .child(button(
                                        w,
                                        format!("task:slot:{key}"),
                                        format!("Pick {}", f.label),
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
                    let field = key.clone();
                    let value = computed(move || {
                        w.changed.get();
                        w.read(|s| {
                            s.task
                                .as_ref()
                                .map_or_else(String::new, |task| task.input_value(&field))
                        })
                    });
                    panel = panel.child(text(f.label).text_color(color!(t, dim))).child(
                        input()
                            .test_id(&format!("task:field:{key}"))
                            .value(move || value.get())
                            .h(px(t.control_height))
                            .text_color(color!(t, ink))
                            .bg(color!(t, chip))
                            .on_change(move |v: &str| {
                                let _ = w.run("ui.task_param", json!({"key":key,"value":v}));
                            }),
                    );
                }
                panel = panel
                    .child(button(
                        w,
                        "task:commit",
                        "Apply",
                        "ui.task_commit",
                        json!({}),
                    ))
                    .child(button(
                        w,
                        "task:cancel",
                        "Cancel",
                        "ui.task_cancel",
                        json!({}),
                    ));
            }
            panel
        })))
        .child(pending::ready(w))
}

fn palette(w: Window) -> View {
    let t = w.colors();
    let query = computed(move || {
        w.changed.get();
        w.read(|s| s.query.to_lowercase())
    });
    col()
        .w_full()
        .h(px(230.))
        .p(px(6.))
        .bg(color!(t, card_header))
        .child(
            input()
                .placeholder("Find command by name, identifier or group")
                .h(px(t.control_height))
                .bg(color!(t, chip))
                .text_color(color!(t, ink))
                .on_change(move |v: &str| {
                    let _ = w.run("ui.picker_query", json!({"query":v}));
                }),
        )
        .child(scroll().flex_1().child(dynamic(move || {
            let q = query.get();
            let found = w.read(|s| {
                s.registry
                    .commands()
                    .iter()
                    .filter(|c| {
                        q.is_empty()
                            || format!("{} {} {}", c.id, c.label, c.group.label())
                                .to_lowercase()
                                .contains(&q)
                    })
                    .map(|c| {
                        (
                            c.id,
                            c.label,
                            c.group.label(),
                            c.unavailable_reason(s.session()),
                            c.shortcut,
                        )
                    })
                    .collect::<Vec<_>>()
            });
            let mut list = col().gap(px(2.));
            for (id, label, group, reason, shortcut) in found {
                let shortcut = shortcut.map(super::shortcuts::label);
                let caption = format!(
                    "{label}    {group}    {}",
                    reason.or(shortcut.as_deref()).unwrap_or("")
                );
                if matches!(id, "ui.palette_run" | "system.press" | "ui.task") {
                    continue;
                }
                let (action, params) = ("ui.palette_run", json!({"command":id}));
                list = list.child(button(w, format!("palette:{id}"), caption, action, params));
            }
            list
        })))
}

/// Builds the desktop workbench around its embedded presentation surface. The same
/// root can be mounted in an NSH Core for keyboard and semantic-control tests.
pub fn workbench(
    state: Shared,
    changed: Signal<u64>,
    viewport: impl IntoElement,
) -> impl IntoElement {
    let state = stored(state);
    let command_context = computed(move || {
        changed.get();
        state.with(|state| {
            let wb = state.borrow();
            let doc = wb.session();
            CommandContext {
                tab: wb.active_tab_id(),
                revision: doc.revision(),
                rollback: doc.rollback(),
                undo: doc.undo_depth(),
                redo: doc.redo_depth(),
                pending: doc.pending().is_some(),
                file_undo: doc.has_design_undo(),
                review: wb.review().generation,
                picks: doc.view().selection().picks().to_vec(),
            }
        })
    });
    let layout = computed(move || {
        changed.get();
        state.with(|s| {
            let s = s.borrow();
            (
                s.sketch_open(),
                s.drawing().is_open(),
                s.panels().source,
                s.panels().measure,
                s.agent_open,
                s.dock_split,
                s.refusal_card().is_some(),
            )
        })
    });
    let catalog = catalog::watch(state, command_context);
    let w = Window {
        feature_edit: stored(super::parameters::FeatureEdit::default()),
        layout,
        catalog,
        state,
        changed,
        command_context,
    };
    let t = w.colors();
    let updater = super::updates::Updater::new();
    #[cfg(target_os = "macos")]
    desktop_menu(w, updater);
    effect(move || {
        changed.get();
        let target = w.state.with(|s| s.borrow_mut().save_picker.take());
        if let Some(target) = target {
            spawn(async move {
                use nsh_core::file_dialog::{FileFilter, SaveDialog};
                match pick_save_path(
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
            spawn(async move {
                match pick_paths(nsh_core::file_dialog::OpenDialog::files()).await {
                    Ok(Some(paths)) => {
                        for path in paths {
                            let _ = w.run("ui.open_tab", json!({"path":path}));
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        w.state.with(|s| s.borrow_mut().status = e);
                        w.notify();
                    }
                }
            });
        }
    });
    let dark = computed(move || {
        changed.get();
        w.read(|s| s.dark)
    });
    let colors = move || crate::theme::tokens(dark.get());
    // Keep the original desktop lane and divider widths in logical points.
    let left_width = signal(208_f32);
    let right_width = signal(None::<f32>);

    let drawing_open = computed(move || {
        changed.get();
        w.read(|s| s.drawing().is_open())
    });
    let split = computed(move || {
        changed.get();
        w.read(|s| s.dock_split)
    });
    let selected_ribbon = computed(move || {
        changed.get();
        w.read(|s| (s.ribbon.clone(), s.sketch_open(), s.drawing().is_open()))
    });
    let design_open = computed(move || {
        w.changed.get();
        w.read(|s| s.session().design().is_some())
    });
    let source_open = computed(move || {
        changed.get();
        w.read(|s| (s.panels().source, s.active_tab_id()))
    });
    let sketch_open = computed(move || {
        changed.get();
        w.read(Workbench::sketch_open)
    });
    let recovery_open = computed(move || {
        changed.get();
        w.read(|s| s.recovery_offered())
    });
    let palette_open = computed(move || {
        changed.get();
        w.read(|s| s.palette)
    });
    let agent_open = computed(move || {
        changed.get();
        w.read(|s| s.agent_open)
    });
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
    let side_width = move || {
        right_width.get().unwrap_or_else(|| {
            if design_open.get() || (source_open.get().0 && !split.get()) {
                356.
            } else {
                244.
            }
        })
    };
    col()
        .w_full()
        .h_full()
        .bg(move || color!(colors(), viewport))
        .child(dynamic(move || {
            dark.get();
            app_bar(w)
        }))
        .child(documents::panels(w))
        .child(super::inspector::refusal_card(w))
        .child(dynamic(move || {
            if recovery_open.get() {
                row()
                    .child(text("Unsaved work is available for recovery"))
                    .child(button(
                        w,
                        "recovery:recover",
                        "Recover",
                        "doc.recover",
                        json!({}),
                    ))
                    .child(button(
                        w,
                        "recovery:discard",
                        "Discard recovery",
                        "doc.discard_recovery",
                        json!({}),
                    ))
            } else {
                view()
            }
        }))
        .child(dynamic(move || {
            dark.get();
            selected_ribbon.get();
            ribbon(w)
        }))
        .child(dynamic(move || {
            if !sketch_open.get() {
                return view();
            }
            sketch::bar(w)
        }))
        .child(dynamic(move || {
            if palette_open.get() {
                palette(w)
            } else {
                view()
            }
        }))
        .child(
            row()
                .w_full()
                .flex_1()
                .min_h(px(0.))
                .child(dynamic(move || {
                    dark.get();
                    pane(
                        w,
                        "card:browser",
                        view()
                            .w(move || px(left_width.get()))
                            .h_full()
                            .flex_shrink_0()
                            .child(pane(w, "browser", browser(w).w_full())),
                    )
                }))
                .child(divider::handle(
                    w,
                    "browser",
                    1.,
                    move || left_width.get_untracked(),
                    move |v| left_width.set(v),
                ))
                .child(
                    view()
                        .h_full()
                        .flex_1()
                        .min_w(px(0.))
                        .style_when(move || drawing_open.get(), |v| v.hidden())
                        .relative()
                        .child(viewport)
                        .child(
                            canvas(move || sketch::paint(w))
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
                .child(divider::handle(
                    w,
                    "properties",
                    -1.,
                    side_width,
                    move |v| right_width.set(Some(v)),
                ))
                .child(dynamic(move || {
                    dark.get();
                    if source_open.get().0 && !split.get() {
                        return view()
                            .w(move || px(side_width()))
                            .h_full()
                            .flex_shrink_0()
                            .child(super::source::panel(w));
                    }
                    if design_open.get() {
                        return super::design::panel(w)
                            .w(move || px(side_width()))
                            .flex_shrink_0();
                    }
                    pane(
                        w,
                        "panel:properties",
                        view()
                            .w(move || px(side_width()))
                            .h_full()
                            .flex_shrink_0()
                            .child(pane(w, "properties", properties(w).w_full())),
                    )
                })),
        )
        .child(super::review::panels(w))
        .child(dynamic(move || {
            if source_open.get().0 && split.get() {
                super::source::panel(w)
            } else {
                view()
            }
        }))
        .child(dynamic(move || {
            if agent_open.get() {
                super::journal::panel(w, false)
            } else {
                view()
            }
        }))
        .child(super::inspector::history(w))
        .child(status::strip(
            w,
            dark,
            status,
            updater.control(move || color!(colors(), dim), t.text_caption),
        ))
        .child(bindings)
        .child(ribbon::menu_overlay(w))
}

mod documents;
mod typed;

#[cfg(target_os = "macos")]
fn desktop_menu(w: Window, updater: super::updates::Updater) {
    use nsh_core::{
        desktop::MenuRole,
        element::desktop::{MenuItem as Item, set_application_menu},
    };
    let command = |title: &str, id: &'static str| {
        Item::new(title).on_select(move || {
            let _ = w.run(id, json!({}));
        })
    };
    let channel = |title: &str, name: &'static str| {
        Item::new(title)
            .disabled(!updater.installed())
            .on_select(move || updater.channel(name))
    };
    set_application_menu(Some(vec![
        Item::submenu(
            "Cadio",
            [
                Item::role(MenuRole::About),
                Item::separator(),
                Item::new("Check for Updates…")
                    .disabled(!updater.installed())
                    .on_select(move || updater.check()),
                Item::submenu(
                    "Update Channel",
                    [channel("Stable", "stable"), channel("Beta", "beta")],
                ),
                Item::separator(),
                Item::role(MenuRole::Hide),
                Item::role(MenuRole::Quit),
            ],
        ),
        Item::submenu(
            "File",
            [
                command("New Document", "ui.new_tab"),
                command("Open…", "ui.picker"),
                command("Save", "doc.save"),
                command("Close Tab", "ui.close_tab"),
            ],
        ),
        Item::submenu(
            "Edit",
            [
                command("Undo Document", "edit.undo"),
                command("Redo Document", "doc.redo"),
                Item::separator(),
                Item::role(MenuRole::Cut),
                Item::role(MenuRole::Copy),
                Item::role(MenuRole::Paste),
                Item::role(MenuRole::SelectAll),
            ],
        ),
        Item::submenu(
            "View",
            [
                command("Fit Model", "view.fit"),
                command("Toggle Theme", "ui.toggle_theme"),
                Item::role(MenuRole::ToggleFullScreen),
            ],
        ),
        Item::submenu(
            "Window",
            [Item::role(MenuRole::Minimize), Item::role(MenuRole::Zoom)],
        ),
    ]));
}

mod sketch;

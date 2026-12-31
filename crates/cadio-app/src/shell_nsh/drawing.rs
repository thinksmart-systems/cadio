//! Interactive, document-owned drawing sheets. The native SVG element draws the same vector
//! geometry and annotations as the exchange writer, including hidden lines and projected detail.
use super::controls::{Window, named, pane};
use super::drawing_actions::{
    add_auto_dimension, add_view_popover, create_production_sheet, export_path_for_sheet,
    sheet_picker_popover,
};
use super::focus::focus_icon;
use crate::{
    drawing::DrawingViewState,
    icons::FocusIcon,
    session::{SectionAxis, Session},
};
use cadio_exchange::svg::{svg_engineering_drawing_annotated, svg_resolved_sheet};
use nsh_core::{
    PointerEvents,
    element::{ImageSrc, input},
    prelude::*,
};
use nsh_ui_sdk::{ButtonPartsConfig, PopoverPartsConfig, use_button_parts, use_popover_parts};
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Clone, PartialEq, Eq)]
struct SourceKey {
    revision: u64,
    sheet: Option<String>,
    quick: bool,
    section: bool,
    axis: SectionAxis,
    offset: Option<u64>,
}

#[derive(Default)]
pub(super) struct DrawingWorkbench {
    open: bool,
    prefer_quick: bool,
    view: DrawingViewState,
    source: Option<(SourceKey, Option<Arc<str>>)>,
    error: Option<String>,
    last_export: Option<String>,
}

impl DrawingWorkbench {
    pub(super) fn is_open(&self) -> bool {
        self.open
    }
    pub(super) fn close(&mut self) {
        self.open = false;
        self.last_export = None;
    }
    pub(super) fn set_quick_mode(&mut self) {
        self.prefer_quick = true;
        self.view.set_sheet(None);
        self.source = None;
        self.error = None;
        self.last_export = None;
    }
    pub(super) fn set_export_notice(&mut self, notice: String) {
        self.last_export = Some(notice);
    }
    pub(super) fn export_notice(&self) -> Option<&str> {
        self.last_export.as_deref()
    }
    pub(super) fn effective_sheet(&self, session: &Session) -> Option<String> {
        if self.prefer_quick {
            None
        } else {
            self.view
                .sheet()
                .filter(|name| session.drawing_sheets().contains_key(*name))
                .map(str::to_owned)
                .or_else(|| session.drawing_sheets().keys().next().cloned())
        }
    }
    fn sync_active_sheet(&mut self, session: &Session) {
        if self.prefer_quick {
            return;
        }
        if let Some(current) = self.view.sheet()
            && !session.drawing_sheets().contains_key(current)
        {
            let fallback = session.drawing_sheets().keys().next().cloned();
            self.view.set_sheet(fallback);
            self.source = None;
            self.error = None;
            self.last_export = None;
        }
    }
    fn update_quick(&mut self, session: &Session, params: &Value, result: &mut Value) {
        if params.get("reset").and_then(Value::as_bool) == Some(true) {
            self.view.reset_view();
        }
        if let Some(zoom) = params.get("zoom").and_then(Value::as_f64) {
            self.view.zoom = (zoom as f32).clamp(0.25, 8.0);
        }
        if let Some(pan) = params.get("pan").and_then(Value::as_array)
            && let (Some(x), Some(y)) = (
                pan.first().and_then(Value::as_f64),
                pan.get(1).and_then(Value::as_f64),
            )
        {
            self.view.pan = [x as f32, y as f32];
        }
        if let Some(inc) = params.get("include_section").and_then(Value::as_bool)
            && inc != self.view.include_section
        {
            self.view.toggle_section();
        }
        if let Some(axis_val) = params.get("section_axis")
            && let Ok(axis) = serde_json::from_value::<SectionAxis>(axis_val.clone())
        {
            self.view.set_section_axis(axis);
        }
        if let Some(offset) = params.get("section_offset").and_then(Value::as_f64) {
            self.view.set_section_offset(Some(offset));
        }
        let explicit_open = params.get("open").and_then(Value::as_bool);
        let has_config = params.get("zoom").is_some_and(|v| !v.is_null())
            || params.get("pan").is_some_and(|v| !v.is_null())
            || params.get("reset").is_some_and(|v| !v.is_null())
            || params.get("include_section").is_some_and(|v| !v.is_null())
            || params.get("section_axis").is_some_and(|v| !v.is_null())
            || params.get("section_offset").is_some_and(|v| !v.is_null());
        self.open = match explicit_open {
            Some(open) => open,
            None if has_config => true,
            None => !self.open,
        };
        let (view_count, linear_annotations, diameter_annotations) = if self.open {
            let drawing = self.view.drawing_for_session(session);
            let mut linear = 0usize;
            let mut diameter = 0usize;
            for ann in [
                Some(&drawing.top_annotations),
                Some(&drawing.front_annotations),
                Some(&drawing.right_annotations),
                drawing.section_annotations.as_ref(),
            ]
            .into_iter()
            .flatten()
            {
                for dim in &ann.dimensions {
                    match dim {
                        cadio_kernel::hlr::DrawingDimension::Linear { .. } => linear += 1,
                        cadio_kernel::hlr::DrawingDimension::Diameter { .. } => diameter += 1,
                        cadio_kernel::hlr::DrawingDimension::Centerline { .. } => {}
                    }
                }
            }
            (4 + usize::from(drawing.section.is_some()), linear, diameter)
        } else {
            (if self.view.include_section { 5 } else { 4 }, 0, 0)
        };
        result["open"] = json!(self.open);
        result["zoom"] = json!(self.view.zoom);
        result["pan"] = json!(self.view.pan);
        result["include_section"] = json!(self.view.include_section);
        result["section_axis"] = json!(self.view.section_axis);
        result["section_offset"] = json!(self.view.section_offset);
        result["view_count"] = json!(view_count);
        result["linear_annotations"] = json!(linear_annotations);
        result["diameter_annotations"] = json!(diameter_annotations);
    }
    pub(super) fn command(&mut self, session: &Session, params: &Value, result: &mut Value) {
        if params.get("sheet").and_then(Value::as_str).is_some() {
            self.prefer_quick = false;
            self.last_export = None;
        } else {
            self.sync_active_sheet(session);
        }
        if self.prefer_quick {
            self.update_quick(session, params, result);
        } else {
            self.view.update(&mut self.open, session, params, result);
        }
        if !self.open {
            self.last_export = None;
        }
    }
    fn key(&self, session: &Session) -> SourceKey {
        SourceKey {
            revision: session.revision(),
            sheet: if self.prefer_quick {
                None
            } else {
                self.view.sheet().map(str::to_owned)
            },
            quick: self.prefer_quick,
            section: self.view.include_section,
            axis: self.view.section_axis,
            offset: self.view.section_offset.map(f64::to_bits),
        }
    }
    pub(super) fn markup(&mut self, session: &Session) -> Option<Arc<str>> {
        if !self.open {
            return None;
        }
        self.sync_active_sheet(session);
        let key = self.key(session);
        if let Some((cached, src)) = &self.source
            && key == *cached
        {
            return src.clone();
        }
        let resolved = if self.prefer_quick {
            None
        } else {
            self.view.resolved_sheet(session).cloned()
        };
        let source = if !self.prefer_quick && self.view.refusal().is_some() {
            Ok(None)
        } else if let Some(sheet) = resolved.as_ref() {
            svg_resolved_sheet(sheet)
                .map(Some)
                .map_err(|e| e.to_string())
        } else {
            let overlay = self.view.gdt_overlay.clone();
            Ok(Some(svg_engineering_drawing_annotated(
                self.view.drawing_for_session(session),
                &overlay,
                session.unit(),
            )))
        };
        let (source, error) = match source {
            Ok(src) => (src.map(Arc::<str>::from), None),
            Err(e) => (None, Some(e)),
        };
        self.error = error;
        self.source = Some((self.key(session), source.clone()));
        source
    }
}

fn zoom(w: Window, factor: f32) {
    if factor.is_finite() && factor > 0. {
        let scale = w.read(|s| s.drawing().view.zoom);
        let _ = w.run(
            "ui.drawing_view",
            json!({"zoom":(scale*factor).clamp(0.25,8.)}),
        );
    }
}

struct FocusBarBtn {
    name: &'static str,
    label: &'static str,
    icon: Option<FocusIcon>,
    cmd: &'static str,
    params: Value,
    active: bool,
    emphasize: bool,
}

fn focus_bar_btn(w: Window, spec: FocusBarBtn) -> View {
    let FocusBarBtn {
        name,
        label,
        icon,
        cmd,
        params,
        active,
        emphasize,
    } = spec;
    let t = w.colors();
    let run_params = params.clone();
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{name}"),
        label,
        move || w.run(cmd, run_params.clone()),
    ));
    let mut inner = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(5.))
        .h_full()
        .px(px(9.))
        .flex_shrink_0()
        .cursor(Cursor::Pointer)
        .bg(move || {
            if active {
                crate::theme::nsh::accent_soft()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .hover(move |v| {
            v.bg(move || {
                if active {
                    crate::theme::nsh::accent_soft()
                } else {
                    crate::theme::nsh::secondary()
                }
            })
        });
    if let Some(ic) = icon {
        let ink = if active { t.accent_ink } else { t.dim };
        inner = inner.child(focus_icon(ic, ink, 13.));
    }
    inner = inner.child(
        text(label)
            .text_size(px(t.text_caption))
            .font_weight(FontWeight::MEDIUM)
            .text_color(move || {
                if active {
                    crate::theme::nsh::accent_ink()
                } else if emphasize {
                    crate::theme::nsh::foreground()
                } else {
                    crate::theme::nsh::dim()
                }
            }),
    );
    named(
        w,
        name.to_owned(),
        Some(cmd.to_owned()),
        Some(params),
        parts.bind_trigger(inner),
    )
}

fn focus_drawing_bar(w: Window) -> View {
    let t = w.colors();
    let sheet_menu_open = signal(false);
    let view_menu_open = signal(false);
    effect(move || {
        w.changed.get();
        if (sheet_menu_open.get_untracked() || view_menu_open.get_untracked())
            && w.read(|s| !s.drawing().is_open() || s.status == "ui.escape")
        {
            let _ = sheet_menu_open.try_set(false);
            let _ = view_menu_open.try_set(false);
        }
    });
    let sheet_popover = use_popover_parts(
        PopoverPartsConfig::new(
            "cadio.drawing:sheet_popover",
            "Drawing sheets",
            move || sheet_menu_open.try_get().unwrap_or(false),
            move |next| {
                if next {
                    let _ = view_menu_open.try_set(false);
                    w.workbench_event(|s| {
                        if s.status == "ui.escape" {
                            s.status.clear();
                        }
                        Ok(())
                    });
                }
                let _ = sheet_menu_open.try_set(next);
            },
        )
        .close_on_escape(true)
        .close_on_outside_click(true),
    );
    let view_popover = use_popover_parts(
        PopoverPartsConfig::new(
            "cadio.drawing:add_view_popover",
            "Add drawing view",
            move || view_menu_open.try_get().unwrap_or(false),
            move |next| {
                if next {
                    let _ = sheet_menu_open.try_set(false);
                    w.workbench_event(|s| {
                        if s.status == "ui.escape" {
                            s.status.clear();
                        }
                        Ok(())
                    });
                }
                let _ = view_menu_open.try_set(next);
            },
        )
        .close_on_escape(true)
        .close_on_outside_click(true),
    );
    let state = computed(move || {
        w.changed.get();
        w.read(|s| {
            let d = &s.drawing().view;
            let doc = s.session();
            let sheets: Vec<String> = doc.drawing_sheets().keys().cloned().collect();
            let effective = s.drawing().effective_sheet(doc);
            let export_path = effective
                .as_deref()
                .and_then(|name| export_path_for_sheet(doc, name, sheets.len() > 1));
            (
                d.include_section,
                d.section_axis,
                d.section_offset,
                effective,
                sheets,
                export_path,
                doc.unit().as_str(),
                s.drawing().export_notice().map(str::to_owned),
            )
        })
    });
    let vdiv = || view().w(px(1.)).h(px(14.)).bg(crate::theme::nsh::border);
    view()
        .absolute()
        .top(px(10.))
        .left(px(0.))
        .right(px(0.))
        .z_index(25)
        .flex()
        .flex_col()
        .items_center()
        .gap(px(4.))
        .pointer_events(PointerEvents::BoxNone)
        .child(dynamic(move || {
            let (section, axis, offset, sheet, sheets, path, unit, export_notice) = state.get();
            let mut bar = view()
                .test_id("drawing:toolbar")
                .flex()
                .flex_row()
                .items_center()
                .h(px(26.))
                .bg(crate::theme::nsh::card)
                .border(px(1.))
                .border_color(crate::theme::nsh::border)
                .pointer_events(PointerEvents::Auto);
            if let Some(sheet_name) = &sheet {
                let picker_open = sheet_menu_open.get();
                let toggle_sheet = sheet_popover.clone();
                let picker_parts = use_button_parts(ButtonPartsConfig::new(
                    "cadio.drawing:sheet_picker",
                    format!("Sheet {sheet_name}"),
                    move || toggle_sheet.toggle(),
                ));
                bar = bar
                    .child(named(
                        w,
                        "drawing:sheet_picker".to_owned(),
                        None,
                        None,
                        picker_parts.bind_trigger(
                            view()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.))
                                .h_full()
                                .px(px(9.))
                                .cursor(Cursor::Pointer)
                                .bg(move || {
                                    if picker_open {
                                        crate::theme::nsh::accent_soft()
                                    } else {
                                        AdaptiveColor::TRANSPARENT
                                    }
                                })
                                .hover(|v| v.bg(crate::theme::nsh::secondary))
                                .child(
                                    text(format!("{sheet_name} ▾"))
                                        .max_w(px(120.))
                                        .truncate()
                                        .text_size(px(t.text_caption))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(crate::theme::nsh::foreground),
                                ),
                        ),
                    ))
                    .child(vdiv());
            } else {
                if !sheets.is_empty() {
                    let picker_open = sheet_menu_open.get();
                    let toggle_sheet = sheet_popover.clone();
                    let picker_parts = use_button_parts(ButtonPartsConfig::new(
                        "cadio.drawing:sheet_picker",
                        "Switch drawing sheet",
                        move || toggle_sheet.toggle(),
                    ));
                    bar = bar
                        .child(named(
                            w,
                            "drawing:sheet_picker".to_owned(),
                            None,
                            None,
                            picker_parts.bind_trigger(
                                view()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .h_full()
                                    .px(px(9.))
                                    .cursor(Cursor::Pointer)
                                    .bg(move || {
                                        if picker_open {
                                            crate::theme::nsh::accent_soft()
                                        } else {
                                            AdaptiveColor::TRANSPARENT
                                        }
                                    })
                                    .hover(|v| v.bg(crate::theme::nsh::secondary))
                                    .child(
                                        text("Quick 4-View ▾")
                                            .text_size(px(t.text_caption))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(crate::theme::nsh::dim),
                                    ),
                            ),
                        ))
                        .child(vdiv());
                }
                let new_sheet_parts = use_button_parts(ButtonPartsConfig::new(
                    "cadio.drawing:new_sheet",
                    "New drawing sheet",
                    move || {
                        let _ = sheet_menu_open.try_set(false);
                        let _ = view_menu_open.try_set(false);
                        create_production_sheet(w)
                    },
                ));
                bar = bar
                    .child(named(
                        w,
                        "drawing:new_sheet".to_owned(),
                        None,
                        None,
                        new_sheet_parts.bind_trigger(
                            view()
                                .flex()
                                .flex_row()
                                .items_center()
                                .h_full()
                                .px(px(9.))
                                .cursor(Cursor::Pointer)
                                .hover(|v| v.bg(crate::theme::nsh::secondary))
                                .child(
                                    text("+ Sheet")
                                        .text_size(px(t.text_caption))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(crate::theme::nsh::foreground),
                                ),
                        ),
                    ))
                    .child(vdiv());
            }
            bar = bar.child(focus_bar_btn(
                w,
                FocusBarBtn {
                    name: "drawing:zoom_fit",
                    label: "Fit",
                    icon: Some(FocusIcon::ViewFit),
                    cmd: "ui.drawing_view",
                    params: json!({"reset": true}),
                    active: false,
                    emphasize: false,
                },
            ));
            if let Some(sheet_name) = &sheet {
                let add_view_open = view_menu_open.get();
                let toggle_view = view_popover.clone();
                let add_view_parts = use_button_parts(ButtonPartsConfig::new(
                    "cadio.drawing:add_view_trigger",
                    "Add view",
                    move || toggle_view.toggle(),
                ));
                let dim_sheet = sheet_name.clone();
                let add_dim_parts = use_button_parts(ButtonPartsConfig::new(
                    "cadio.drawing:add_dim",
                    "Add dimension",
                    move || {
                        let _ = sheet_menu_open.try_set(false);
                        let _ = view_menu_open.try_set(false);
                        add_auto_dimension(w, &dim_sheet)
                    },
                ));
                bar = bar
                    .child(vdiv())
                    .child(named(
                        w,
                        "drawing:add_view_trigger".to_owned(),
                        None,
                        None,
                        add_view_parts.bind_trigger(
                            view()
                                .flex()
                                .flex_row()
                                .items_center()
                                .h_full()
                                .px(px(8.))
                                .cursor(Cursor::Pointer)
                                .bg(move || {
                                    if add_view_open {
                                        crate::theme::nsh::accent_soft()
                                    } else {
                                        AdaptiveColor::TRANSPARENT
                                    }
                                })
                                .hover(|v| v.bg(crate::theme::nsh::secondary))
                                .child(
                                    text("+ View")
                                        .text_size(px(t.text_caption))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || {
                                            if add_view_open {
                                                crate::theme::nsh::accent_ink()
                                            } else {
                                                crate::theme::nsh::dim()
                                            }
                                        }),
                                ),
                        ),
                    ))
                    .child(vdiv())
                    .child(named(
                        w,
                        "drawing:add_dim".to_owned(),
                        None,
                        None,
                        add_dim_parts.bind_trigger(
                            view()
                                .flex()
                                .flex_row()
                                .items_center()
                                .h_full()
                                .px(px(8.))
                                .cursor(Cursor::Pointer)
                                .hover(|v| v.bg(crate::theme::nsh::secondary))
                                .child(
                                    text("+ Dim")
                                        .text_size(px(t.text_caption))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(crate::theme::nsh::dim),
                                ),
                        ),
                    ));
            } else {
                bar = bar.child(vdiv()).child(focus_bar_btn(
                    w,
                    FocusBarBtn {
                        name: "drawing:toggle_section",
                        label: "Section",
                        icon: Some(FocusIcon::SectionCutaway),
                        cmd: "ui.drawing_view",
                        params: json!({"include_section": !section}),
                        active: section,
                        emphasize: false,
                    },
                ));
            }
            bar = bar.child(vdiv());
            if let Some(sheet_name) = &sheet {
                #[cfg(target_arch = "wasm32")]
                let export_base = path.or_else(|| Some(format!("{sheet_name}.cadio")));
                #[cfg(not(target_arch = "wasm32"))]
                let export_base = path;
                if let Some(base_path) = export_base {
                    for (idx, (name, label, ext)) in [
                        ("drawing:export_sheet", "PDF", "pdf"),
                        ("drawing:export_sheet_svg", "SVG", "svg"),
                        ("drawing:export_sheet_dxf", "DXF", "dxf"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        if idx > 0 {
                            bar = bar.child(
                                text("·")
                                    .text_size(px(t.text_micro))
                                    .text_color(crate::theme::nsh::muted_foreground),
                            );
                        }
                        let out = std::path::Path::new(&base_path).with_extension(ext);
                        let file_name = out
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or(label)
                            .to_owned();
                        let params = json!({"sheet": sheet_name, "path": out});
                        let run_params = params.clone();
                        let parts = use_button_parts(ButtonPartsConfig::new(
                            format!("cadio.{name}"),
                            label,
                            move || {
                                let res = w.run("doc.export_drawing_sheet", run_params.clone());
                                if res.is_ok() {
                                    let notice = format!("Exported {file_name}");
                                    w.workbench_event(|s| {
                                        s.drawing_mut().set_export_notice(notice.clone());
                                        s.status = notice;
                                        Ok(())
                                    });
                                }
                                res
                            },
                        ));
                        bar = bar.child(named(
                            w,
                            name.to_owned(),
                            Some("doc.export_drawing_sheet".to_owned()),
                            Some(params),
                            parts.bind_trigger(
                                view()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_center()
                                    .h_full()
                                    .px(px(9.))
                                    .flex_shrink_0()
                                    .cursor(Cursor::Pointer)
                                    .hover(|v| v.bg(crate::theme::nsh::secondary))
                                    .child(
                                        text(label)
                                            .text_size(px(t.text_caption))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(crate::theme::nsh::dim),
                                    ),
                            ),
                        ));
                    }
                } else {
                    let save_parts = use_button_parts(ButtonPartsConfig::new(
                        "cadio.drawing:export_sheet",
                        "Save to export",
                        move || w.run("doc.save", json!({})),
                    ));
                    bar = bar.child(named(
                        w,
                        "drawing:export_sheet".to_owned(),
                        Some("doc.save".to_owned()),
                        Some(json!({})),
                        save_parts.bind_trigger(
                            view()
                                .flex()
                                .flex_row()
                                .items_center()
                                .h_full()
                                .px(px(8.))
                                .cursor(Cursor::Pointer)
                                .hover(|v| v.bg(crate::theme::nsh::secondary))
                                .child(
                                    text("Save to export")
                                        .text_size(px(t.text_micro))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(crate::theme::nsh::accent_ink),
                                ),
                        ),
                    ));
                }
            } else {
                for (idx, (name, label, cmd, params)) in [
                    (
                        "drawing:export_pdf",
                        "PDF",
                        "doc.export_pdf",
                        json!({"include_section": section}),
                    ),
                    (
                        "drawing:export_svg",
                        "SVG",
                        "doc.export_svg",
                        json!({"sheet": true}),
                    ),
                    (
                        "drawing:export_dxf",
                        "DXF",
                        "doc.export_dxf",
                        json!({"sheet": true}),
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    if idx > 0 {
                        bar = bar.child(
                            text("·")
                                .text_size(px(t.text_micro))
                                .text_color(crate::theme::nsh::muted_foreground),
                        );
                    }
                    let run_params = params.clone();
                    let parts = use_button_parts(ButtonPartsConfig::new(
                        format!("cadio.{name}"),
                        label,
                        move || {
                            let res = w.run(cmd, run_params.clone());
                            if res.is_ok() {
                                let notice = format!("Exported {label}");
                                w.workbench_event(|s| {
                                    s.drawing_mut().set_export_notice(notice.clone());
                                    s.status = notice;
                                    Ok(())
                                });
                            }
                            res
                        },
                    ));
                    bar = bar.child(named(
                        w,
                        name.to_owned(),
                        Some(cmd.to_owned()),
                        Some(params),
                        parts.bind_trigger(
                            view()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_center()
                                .h_full()
                                .px(px(9.))
                                .flex_shrink_0()
                                .cursor(Cursor::Pointer)
                                .hover(|v| v.bg(crate::theme::nsh::secondary))
                                .child(
                                    text(label)
                                        .text_size(px(t.text_caption))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(crate::theme::nsh::dim),
                                ),
                        ),
                    ));
                }
            }
            bar = bar.child(vdiv()).child(focus_bar_btn(
                w,
                FocusBarBtn {
                    name: "drawing:close",
                    label: "Done",
                    icon: None,
                    cmd: "ui.drawing_view",
                    params: json!({"open": false}),
                    active: false,
                    emphasize: true,
                },
            ));

            let mut stack = view()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.))
                .pointer_events(PointerEvents::BoxNone)
                .child(pane(w, "drawing:toolbar", bar));

            if sheet_menu_open.get() {
                stack = stack.child(sheet_picker_popover(
                    w,
                    &sheets,
                    sheet.as_deref(),
                    sheet_menu_open,
                    &sheet_popover,
                ));
            } else if view_menu_open.get()
                && let Some(sheet_name) = &sheet
            {
                stack = stack.child(add_view_popover(
                    w,
                    sheet_name,
                    view_menu_open,
                    &view_popover,
                ));
            } else if let Some(notice) = export_notice {
                stack = stack.child(pane(
                    w,
                    "drawing:export_status",
                    view()
                        .px(px(8.))
                        .h(px(22.))
                        .flex()
                        .flex_row()
                        .items_center()
                        .bg(crate::theme::nsh::card)
                        .border(px(1.))
                        .border_color(crate::theme::nsh::border)
                        .pointer_events(PointerEvents::None)
                        .child(
                            text(notice)
                                .font_family("monospace")
                                .text_size(px(t.text_micro))
                                .text_color(crate::theme::nsh::ok),
                        ),
                ));
            }

            if section && sheet.is_none() {
                let mut sub = view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.))
                    .h(px(28.))
                    .px(px(6.))
                    .bg(crate::theme::nsh::card)
                    .border(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .pointer_events(PointerEvents::Auto);
                for a in [SectionAxis::X, SectionAxis::Y, SectionAxis::Z] {
                    let chosen = a == axis;
                    let name = format!("drawing:axis:{}", a.as_str());
                    let label = a.label();
                    let params = json!({"section_axis": a});
                    let run_params = params.clone();
                    let parts = use_button_parts(ButtonPartsConfig::new(
                        format!("cadio.{name}"),
                        label,
                        move || w.run("ui.drawing_view", run_params.clone()),
                    ));
                    sub = sub.child(named(
                        w,
                        name,
                        Some("ui.drawing_view".into()),
                        Some(params),
                        parts.bind_trigger(
                            view()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_center()
                                .h(px(20.))
                                .px(px(7.))
                                .cursor(Cursor::Pointer)
                                .bg(move || {
                                    if chosen {
                                        crate::theme::nsh::accent_soft()
                                    } else {
                                        AdaptiveColor::TRANSPARENT
                                    }
                                })
                                .hover(move |v| {
                                    v.bg(move || {
                                        if chosen {
                                            crate::theme::nsh::accent_soft()
                                        } else {
                                            crate::theme::nsh::secondary()
                                        }
                                    })
                                })
                                .child(
                                    text(label)
                                        .text_size(px(t.text_micro))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || {
                                            if chosen {
                                                crate::theme::nsh::accent_ink()
                                            } else {
                                                crate::theme::nsh::dim()
                                            }
                                        }),
                                ),
                        ),
                    ));
                }
                let base_offset = offset.unwrap_or_else(|| {
                    w.read(|s| {
                        s.session().scene_bounds().map_or(0.0, |b| match axis {
                            SectionAxis::X => f64::from((b.min.x + b.max.x) * 0.5),
                            SectionAxis::Y => f64::from((b.min.y + b.max.y) * 0.5),
                            SectionAxis::Z => f64::from((b.min.z + b.max.z) * 0.5),
                        })
                    })
                });
                let step_btn = |name: &'static str, label: &'static str, delta: f64| {
                    let next = base_offset + delta;
                    let params = json!({"section_offset": next});
                    let run_params = params.clone();
                    let parts = use_button_parts(ButtonPartsConfig::new(
                        format!("cadio.{name}"),
                        label,
                        move || w.run("ui.drawing_view", run_params.clone()),
                    ));
                    named(
                        w,
                        name.to_owned(),
                        Some("ui.drawing_view".into()),
                        Some(params),
                        parts.bind_trigger(
                            view()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_center()
                                .w(px(18.))
                                .h(px(20.))
                                .cursor(Cursor::Pointer)
                                .hover(|v| v.bg(crate::theme::nsh::secondary))
                                .child(
                                    text(label)
                                        .text_size(px(t.text_micro))
                                        .text_color(crate::theme::nsh::dim),
                                ),
                        ),
                    )
                };
                let offset_str = offset.map(|v| format!("{v:.1}")).unwrap_or_default();
                let close_parts = use_button_parts(ButtonPartsConfig::new(
                    "cadio.drawing:section:close",
                    "Hide section",
                    move || w.run("ui.drawing_view", json!({"include_section": false})),
                ));
                let close_btn = named(
                    w,
                    "drawing:section:close".into(),
                    Some("ui.drawing_view".into()),
                    Some(json!({"include_section": false})),
                    close_parts.bind_trigger(
                        view()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .w(px(20.))
                            .h(px(20.))
                            .cursor(Cursor::Pointer)
                            .hover(|v| v.bg(crate::theme::nsh::secondary))
                            .child(focus_icon(FocusIcon::Close, t.dim, 12.)),
                    ),
                );
                sub = sub
                    .child(vdiv())
                    .child(
                        text("Offset")
                            .text_size(px(t.text_micro))
                            .text_color(crate::theme::nsh::muted_foreground),
                    )
                    .child(step_btn("drawing:section_offset_dec", "−", -2.0))
                    .child(
                        input()
                            .test_id("drawing:section_offset")
                            .value(offset_str)
                            .placeholder("Centre")
                            .w(px(52.))
                            .h(px(20.))
                            .px(px(4.))
                            .font_family("monospace")
                            .tabular_nums()
                            .text_size(px(t.text_micro))
                            .bg(crate::theme::nsh::muted)
                            .text_color(crate::theme::nsh::foreground)
                            .on_submit(move |raw: &str| {
                                if let Ok(v) = raw.trim().parse::<f64>()
                                    && v.is_finite()
                                {
                                    let _ = w.run("ui.drawing_view", json!({"section_offset": v}));
                                }
                            }),
                    )
                    .child(step_btn("drawing:section_offset_inc", "+", 2.0))
                    .child(
                        text(unit)
                            .font_family("monospace")
                            .text_size(px(t.text_micro))
                            .text_color(crate::theme::nsh::muted_foreground),
                    )
                    .child(vdiv())
                    .child(close_btn);
                stack = stack.child(pane(w, "drawing:section_bar", sub));
            }
            stack
        }))
}

fn focus_drawing_zoom_stack(w: Window) -> View {
    let t = w.colors();
    let zoom_val = computed(move || {
        w.changed.get();
        w.read(|s| s.drawing().view.zoom)
    });
    let hdiv = || view().w_full().h(px(1.)).bg(crate::theme::nsh::border);
    let stack = dynamic(move || {
        let z = zoom_val.get();
        let next_in = (z * 1.25).min(8.0);
        let next_out = (z / 1.25).max(0.25);
        let zoom_in_parts = use_button_parts(ButtonPartsConfig::new(
            "cadio.drawing:zoom_in",
            "Zoom in",
            move || w.run("ui.drawing_view", json!({"zoom": next_in})),
        ));
        let zoom_out_parts = use_button_parts(ButtonPartsConfig::new(
            "cadio.drawing:zoom_out",
            "Zoom out",
            move || w.run("ui.drawing_view", json!({"zoom": next_out})),
        ));
        let reset_parts = use_button_parts(ButtonPartsConfig::new(
            "cadio.drawing:zoom_reset",
            "Reset zoom",
            move || w.run("ui.drawing_view", json!({"reset": true})),
        ));
        view()
            .flex()
            .flex_col()
            .bg(crate::theme::nsh::card)
            .border(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(named(
                w,
                "drawing:zoom_in".into(),
                Some("ui.drawing_view".into()),
                Some(json!({"zoom": next_in})),
                zoom_in_parts.bind_trigger(
                    view()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .w(px(36.))
                        .h(px(26.))
                        .cursor(Cursor::Pointer)
                        .hover(|v| v.bg(crate::theme::nsh::secondary))
                        .child(focus_icon(FocusIcon::ZoomPlus, t.dim, 13.)),
                ),
            ))
            .child(hdiv())
            .child(named(
                w,
                "drawing:zoom_out".into(),
                Some("ui.drawing_view".into()),
                Some(json!({"zoom": next_out})),
                zoom_out_parts.bind_trigger(
                    view()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .w(px(36.))
                        .h(px(26.))
                        .cursor(Cursor::Pointer)
                        .hover(|v| v.bg(crate::theme::nsh::secondary))
                        .child(focus_icon(FocusIcon::ZoomMinus, t.dim, 13.)),
                ),
            ))
            .child(hdiv())
            .child(named(
                w,
                "drawing:zoom_reset".into(),
                Some("ui.drawing_view".into()),
                Some(json!({"reset": true})),
                reset_parts.bind_trigger(
                    view()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .w(px(36.))
                        .h(px(24.))
                        .cursor(Cursor::Pointer)
                        .hover(|v| v.bg(crate::theme::nsh::secondary))
                        .child(
                            text(format!("{:.0}%", z * 100.0))
                                .font_family("monospace")
                                .tabular_nums()
                                .text_size(px(t.text_micro))
                                .text_color(crate::theme::nsh::dim),
                        ),
                ),
            ))
    });
    pane(
        w,
        "drawing:zoom_stack",
        view()
            .absolute()
            .right(px(12.))
            .bottom(px(14.))
            .z_index(25)
            .child(stack),
    )
}

pub(super) fn panel(w: Window) -> View {
    let source = computed(move || {
        w.changed.get();
        w.drawing_markup()
    });
    let settings = computed(move || {
        w.changed.get();
        w.read(|s| s.drawing().view.zoom)
    });
    let pan = computed(move || {
        w.changed.get();
        w.read(|s| s.drawing().view.pan)
    });
    let drag = signal(None::<[f32; 2]>);
    let surface = view()
        .test_id("drawing:canvas")
        .flex_1()
        .min_h(px(0.))
        .w_full()
        .overflow_hidden()
        .bg(crate::theme::nsh::background)
        .on_wheel(move |e: &WheelEvent| {
            let lines = match e.delta {
                WheelDelta::Points(v) => v.y.0 / 40.,
                WheelDelta::Lines(v) => v.y,
            };
            zoom(w, (-lines * 0.12).exp());
        })
        .on_pinch(move |e: &PinchEvent| zoom(w, 1. + e.delta.0))
        .on_press_down(move |e: &PressEvent| drag.set(Some([e.position.x.0, e.position.y.0])))
        .on_mouse_move(move |e: &MouseEvent| {
            if !matches!(
                e.pressed_button,
                Some(MouseButton::Left | MouseButton::Middle)
            ) {
                drag.set(None);
                return;
            }
            let point = [e.position.x.0, e.position.y.0];
            if let Some(prev) = drag.get_untracked() {
                let [x, y] = w.read(|s| s.drawing().view.pan);
                let _ = w.run(
                    "ui.drawing_view",
                    json!({"pan":[x+point[0]-prev[0], y+point[1]-prev[1]]}),
                );
            }
            drag.set(Some(point));
        })
        .on_press_up(move |_: &PressEvent| drag.set(None))
        .on_mouse_leave(move |_: &MouseEvent| drag.set(None))
        .child(dynamic(move || {
            let paper = crate::theme::tokens(false);
            let area = view()
                .w_full()
                .h_full()
                .pt(px(44.))
                .pb(px(18.))
                .px(px(28.))
                .translate_x(move || px(pan.get()[0]))
                .translate_y(move || px(pan.get()[1]));
            match source.get() {
                Some(src) => area.child(
                    view()
                        .w_full()
                        .h_full()
                        .scale(move || settings.get())
                        .bg(color!(paper, card))
                        .child(svg(ImageSrc::svg_markup(&src)).w_full().h_full()),
                ),
                None => area,
            }
        }));
    let warning = dynamic(move || {
        w.changed.get();
        let message = w.read(|s| {
            let d = s.drawing();
            (!d.prefer_quick)
                .then(|| d.view.refusal())
                .flatten()
                .map(|r| format!("Stale drawing · {r}"))
                .or_else(|| d.error.clone())
        });
        match message {
            Some(message) => view()
                .test_id("drawing:refusal_banner")
                .px(px(12.))
                .py(px(4.))
                .child(text(message).text_color(crate::theme::nsh::warning)),
            None => view(),
        }
    });
    let stage = view()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.))
        .w_full()
        .overflow_hidden()
        .child(pane(w, "drawing:canvas", surface))
        .child(focus_drawing_bar(w))
        .child(focus_drawing_zoom_stack(w));
    pane(
        w,
        "drawing:view",
        view()
            .test_id("drawing:view")
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .overflow_hidden()
            .h_full()
            .child(warning)
            .child(stage),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell_nsh::state::Workbench;

    #[test]
    fn panning_uses_the_same_authored_svg_as_sheet_export() {
        let mut bench = Workbench::new();
        bench.call("doc.create_body", json!({})).unwrap();
        bench
            .call(
                "doc.create_drawing_sheet",
                json!({"name":"production","size":"a3","scale":1.}),
            )
            .unwrap();
        bench.call("doc.add_drawing_view",json!({"sheet":"production","view":"front","kind":"orthographic","direction":"front","origin_mm":[20.,40.]})).unwrap();
        bench.call("ui.drawing_view", json!({"open":true})).unwrap();
        let image = bench
            .drawing_markup()
            .expect("display the production sheet");
        assert!(image.contains("viewBox=\"0 0 420 297\""));
        assert!(image.contains("FRONT"));
        bench
            .call("ui.drawing_view", json!({"pan":[2.,-3.],"zoom":1.5}))
            .unwrap();
        assert!(
            Arc::ptr_eq(&image, &bench.drawing_markup().unwrap()),
            "a view change must not rebuild vector geometry"
        );
        let path = std::env::temp_dir().join(format!(
            "cadio-displayed-sheet-{}-{}.svg",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        bench
            .call(
                "doc.export_drawing_sheet",
                json!({"sheet":"production","path":path}),
            )
            .unwrap();
        assert_eq!(&*image, std::fs::read_to_string(&path).unwrap());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn drawing_workbench_markup_renders_balloons_breaks_and_hides_stale_balloon_markup() {
        let mut bench = Workbench::new();
        let beam = bench
            .call(
                "doc.create_body",
                json!({
                    "name": "shaft",
                    "width": 160.0,
                    "height": 20.0,
                    "below": 10.0,
                    "above": 10.0,
                }),
            )
            .unwrap()
            .result["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let edge_id = bench
            .session()
            .features()
            .iter()
            .find(|f| f.id == beam)
            .and_then(|f| f.body.as_ref())
            .and_then(|body| {
                body.edges.iter().find_map(|e| {
                    let cadio_model::CurveDef::Line {
                        direction, length, ..
                    } = body.curve(e.curve)?
                    else {
                        return None;
                    };
                    (((direction.x * *length).abs() - 160.0).abs() <= 1e-3).then_some(e.id.value())
                })
            })
            .expect("160mm edge");
        bench
            .call(
                "doc.create_drawing_sheet",
                json!({ "name": "shop", "size": "a3" }),
            )
            .unwrap();
        bench
            .call(
                "doc.add_drawing_view",
                json!({
                    "sheet": "shop",
                    "view": "front",
                    "kind": "orthographic",
                    "direction": "front",
                    "origin_mm": [140.0, 90.0],
                }),
            )
            .unwrap();
        bench
            .call(
                "doc.add_drawing_annotation",
                json!({
                    "sheet": "shop",
                    "view": "front",
                    "kind": "linear",
                    "body": beam,
                    "entity_id": edge_id,
                    "start_mm": [-80.0, 10.0],
                    "end_mm": [80.0, 10.0],
                    "offset_mm": [0.0, 26.0],
                }),
            )
            .unwrap();
        bench
            .call(
                "doc.add_drawing_break",
                json!({
                    "sheet": "shop",
                    "view": "front",
                    "orientation": "horizontal",
                    "start_mm": -40.0,
                    "end_mm": 40.0,
                    "gap_mm": 8.0,
                    "style": "zigzag",
                }),
            )
            .unwrap();
        bench
            .call(
                "doc.add_drawing_balloons",
                json!({ "sheet": "shop", "view": "front", "occurrences": [&beam] }),
            )
            .unwrap();
        bench
            .call("ui.drawing_view", json!({ "open": true, "sheet": "shop" }))
            .unwrap();

        let svg = bench.drawing_markup().expect("live broken sheet markup");
        assert!(svg.contains("<g id=\"bom-balloons\""));
        assert!(svg.contains("<g id=\"callout\""));
        assert!(svg.contains(">160.00<"));
        assert!(!svg.contains(">88.00<"));

        // Live parameter edit 160 -> 195 updates markup immediately.
        bench
            .call(
                "doc.set_params",
                json!({
                    "id": beam,
                    "params": { "width": 195.0 }
                }),
            )
            .unwrap();
        let updated = bench.drawing_markup().expect("updated markup");
        assert!(updated.contains(">195.00<"));
        assert!(!updated.contains(">123.00<"));

        // Deleting the ballooned body suppresses stale balloon SVG markup cleanly.
        bench
            .call("doc.delete_feature", json!({ "id": beam }))
            .unwrap();
        assert!(
            bench.drawing_markup().is_none(),
            "stale balloon sheet suppresses outdated SVG markup"
        );

        // Switching to Quick 4-View and updating view settings (zoom/section/fit) must NOT
        // re-select or re-resolve the stale production sheet or leak its refusal onto quick mode.
        bench.drawing_mut().set_quick_mode();
        let zoom_out = bench
            .call(
                "ui.drawing_view",
                json!({ "zoom": 1.5, "include_section": true }),
            )
            .unwrap()
            .result;
        assert!(
            zoom_out["sheet"].is_null(),
            "quick mode update must not re-select a production sheet: {zoom_out}"
        );
        assert!(
            zoom_out.get("stale").is_none_or(Value::is_null),
            "quick mode update must not emit a stale production-sheet refusal: {zoom_out}"
        );
        assert!(bench.drawing().view.sheet().is_none());
        assert!(bench.drawing().view.refusal().is_none());
        assert!(
            bench.drawing_markup().is_some(),
            "quick mode must keep rendering even when a production sheet is stale"
        );
    }
}

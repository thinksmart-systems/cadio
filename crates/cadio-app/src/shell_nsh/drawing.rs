//! Interactive, document-owned drawing sheets. The native SVG element draws the same vector
//! geometry and annotations as the exchange writer, including hidden lines and projected detail.
use super::controls::{Window, button, named, pane, ui};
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
use nsh_ui_sdk::{ButtonPartsConfig, use_button_parts};
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Clone, PartialEq, Eq)]
struct SourceKey {
    revision: u64,
    sheet: Option<String>,
    section: bool,
    axis: SectionAxis,
    offset: Option<u64>,
}

#[derive(Default)]
pub(super) struct DrawingWorkbench {
    open: bool,
    view: DrawingViewState,
    source: Option<(SourceKey, Option<Arc<str>>)>,
    error: Option<String>,
}

impl DrawingWorkbench {
    pub(super) fn is_open(&self) -> bool {
        self.open
    }
    pub(super) fn close(&mut self) {
        self.open = false;
    }
    pub(super) fn command(&mut self, session: &Session, params: &Value, result: &mut Value) {
        self.view.update(&mut self.open, session, params, result);
    }
    fn key(&self, session: &Session) -> SourceKey {
        SourceKey {
            revision: session.revision(),
            sheet: self.view.sheet().map(str::to_owned),
            section: self.view.include_section,
            axis: self.view.section_axis,
            offset: self.view.section_offset.map(f64::to_bits),
        }
    }
    pub(super) fn markup(&mut self, session: &Session) -> Option<Arc<str>> {
        if !self.open {
            return None;
        }
        let key = self.key(session);
        if let Some((cached, src)) = &self.source
            && key == *cached
        {
            return src.clone();
        }
        let resolved = self.view.resolved_sheet(session).cloned();
        let source = if self.view.refusal().is_some() {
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

fn save_path(session: &Session) -> Option<String> {
    let source = std::path::Path::new(session.path()?);
    let name = format!("{}_sheet.pdf", source.file_stem()?.to_string_lossy());
    Some(source.with_file_name(name).display().to_string())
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

pub(super) fn inspector(w: Window, catalog: View) -> View {
    let t = w.colors();
    let model = computed(move || {
        w.changed.get();
        w.read(|s| {
            let v = &s.drawing().view;
            (
                v.sheet().map(str::to_owned),
                v.include_section,
                v.section_axis,
                v.section_offset,
                v.zoom,
                save_path(s.session()),
                s.session().unit().as_str(),
            )
        })
    });
    let label = move |value: String| {
        text(value)
            .text_color(crate::theme::nsh::foreground)
            .text_size(px(t.text_body))
    };
    let body = dynamic(move || {
        let (sheet, section, axis, offset, zoom, path, unit) = model.get();
        let mut rows = view()
            .flex()
            .flex_col()
            .gap(px(7.))
            .child(label(
                sheet
                    .clone()
                    .unwrap_or_else(|| "Four-view projection".into()),
            ))
            .child(label(format!("Zoom   {:.0}%   ·   {unit}", zoom * 100.)));
        if sheet.is_some() {
            rows = rows.child(label(
                path.unwrap_or_else(|| "Save the document to export its sheet".into()),
            ));
        } else if section {
            rows = rows.child(label(format!(
                "Section   {}   ·   {}",
                axis.label(),
                offset.map_or_else(|| "Centre".into(), |x| format!("{x:.2} {unit}"))
            )));
            let mut axes = view().flex().flex_row().gap(px(2.));
            for a in [SectionAxis::X, SectionAxis::Y, SectionAxis::Z] {
                axes = axes.child(
                    button(
                        w,
                        format!("drawing:axis:{}", a.as_str()),
                        a.label(),
                        "ui.drawing_view",
                        json!({"section_axis":a}),
                    )
                    .bg(move || {
                        if a == axis {
                            crate::theme::nsh::accent_soft()
                        } else {
                            crate::theme::nsh::secondary()
                        }
                    }),
                );
            }
            rows = rows.child(axes).child(label(
                "PDF uses a Y-centre section. SVG and DXF export the projection.".into(),
            ));
        } else {
            rows = rows.child(label("Export projection · PDF / SVG / DXF".into()));
        }
        rows
    });
    pane(
        w,
        "drawing:inspector",
        view()
            .flex()
            .flex_col()
            .w_full()
            .h_full()
            .bg(crate::theme::nsh::card)
            .child(ui::panel_header(w, "Drawing", None, None))
            .child(
                scroll().flex_1().min_h(px(0.)).p(px(t.card_padding)).child(
                    view()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(body)
                        .child(catalog),
                ),
            ),
    )
}

pub(super) fn tools(w: Window) -> View {
    let t = w.colors();
    let settings = computed(move || {
        w.changed.get();
        w.read(|s| {
            let d = s.drawing();
            (
                d.view.zoom,
                d.view.include_section,
                d.view.sheet().map(str::to_owned),
                save_path(s.session()),
                s.window_width < 1010.,
            )
        })
    });
    let tools = dynamic(move || {
        let (z, section, sheet, path, small) = settings.get();
        let mut bar = view()
            .test_id("drawing:toolbar")
            .flex()
            .flex_row()
            .h(px(29.))
            .items_center()
            .gap(px(2.))
            .child(
                text(format!(
                    "{} {:.0}%",
                    if small {
                        ""
                    } else if sheet.is_some() {
                        "Sheet ·"
                    } else {
                        "Projection ·"
                    },
                    z * 100.
                ))
                .text_size(px(t.text_ui))
                .text_color(crate::theme::nsh::foreground),
            );
        for (name, label, id, params) in [
            (
                "drawing:zoom_in",
                "+",
                "ui.drawing_view",
                json!({"zoom":(z*1.25).min(8.)}),
            ),
            (
                "drawing:zoom_out",
                "−",
                "ui.drawing_view",
                json!({"zoom":(z/1.25).max(0.25)}),
            ),
            (
                "drawing:zoom_fit",
                "Fit",
                "ui.drawing_view",
                json!({"reset":true}),
            ),
            (
                "drawing:toggle_section",
                "Section",
                "ui.drawing_view",
                json!({"include_section":!section}),
            ),
            (
                "drawing:close",
                "Close",
                "ui.drawing_view",
                json!({"open":false}),
            ),
        ] {
            // Authored views own their section geometry. Only projections can toggle it.
            if name == "drawing:toggle_section" && sheet.is_some() {
                continue;
            }
            bar = bar.child(
                button(w, name, label, id, params)
                    .px(px(if small { 4. } else { 8. }))
                    .h(px(25.))
                    .bg(move || {
                        if name == "drawing:toggle_section" && section {
                            crate::theme::nsh::accent_soft()
                        } else {
                            crate::theme::nsh::secondary()
                        }
                    }),
            );
        }
        if let Some(sheet) = sheet {
            if !small {
                bar = bar.child(
                    text(sheet.clone())
                        .max_w(px(140.))
                        .truncate()
                        .text_color(crate::theme::nsh::foreground),
                );
            }
            if let Some(path) = path {
                for (name, label, extension) in [
                    ("drawing:export_sheet", "Sheet PDF", "pdf"),
                    ("drawing:export_sheet_svg", "Sheet SVG", "svg"),
                    ("drawing:export_sheet_dxf", "Sheet DXF", "dxf"),
                ] {
                    let path = std::path::Path::new(&path).with_extension(extension);
                    bar = bar.child(
                        button(
                            w,
                            name,
                            if small {
                                extension.to_uppercase()
                            } else {
                                label.into()
                            },
                            "doc.export_drawing_sheet",
                            json!({"sheet":sheet,"path":path}),
                        )
                        .h(px(25.)),
                    );
                }
            } else {
                bar = bar.child(pane(
                    w,
                    "drawing:export_sheet",
                    view()
                        .accessible(true)
                        .role(AccessibilityRole::Button)
                        .label("Save the document to export its sheet")
                        .accessibility_state(AccessibilityState {
                            disabled: true,
                            ..Default::default()
                        })
                        .child(
                            text("Save first to export")
                                .text_color(crate::theme::nsh::muted_foreground),
                        ),
                ));
            }
        } else {
            for (name, label, id, params) in [
                (
                    "drawing:export_pdf",
                    "PDF",
                    "doc.export_pdf",
                    json!({"include_section":section}),
                ),
                (
                    "drawing:export_svg",
                    "SVG",
                    "doc.export_svg",
                    json!({"sheet":true}),
                ),
                (
                    "drawing:export_dxf",
                    "DXF",
                    "doc.export_dxf",
                    json!({"sheet":true}),
                ),
            ] {
                bar = bar.child(
                    button(w, name, label, id, params)
                        .px(px(if small { 4. } else { 8. }))
                        .h(px(25.))
                        .bg(move || {
                            if name == "drawing:toggle_section" && section {
                                crate::theme::nsh::accent_soft()
                            } else {
                                crate::theme::nsh::secondary()
                            }
                        }),
                );
            }
        }
        pane(w, "drawing:toolbar", bar)
    });
    view().child(tools)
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
    let state = computed(move || {
        w.changed.get();
        w.read(|s| {
            let d = &s.drawing().view;
            (
                d.include_section,
                d.section_axis,
                d.section_offset,
                d.sheet().map(str::to_owned),
                save_path(s.session()),
                s.session().unit().as_str(),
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
            let (section, axis, offset, sheet, path, unit) = state.get();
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
                bar = bar
                    .child(
                        text(sheet_name.clone())
                            .max_w(px(120.))
                            .truncate()
                            .px(px(9.))
                            .text_size(px(t.text_caption))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(crate::theme::nsh::foreground),
                    )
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
            if sheet.is_none() {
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
                if let Some(base_path) = path {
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
                        bar = bar.child(focus_bar_btn(
                            w,
                            FocusBarBtn {
                                name,
                                label,
                                icon: None,
                                cmd: "doc.export_drawing_sheet",
                                params: json!({"sheet": sheet_name, "path": out}),
                                active: false,
                                emphasize: false,
                            },
                        ));
                    }
                } else {
                    bar = bar.child(pane(
                        w,
                        "drawing:export_sheet",
                        view()
                            .px(px(8.))
                            .accessible(true)
                            .role(AccessibilityRole::Button)
                            .label("Save the document to export its sheet")
                            .accessibility_state(AccessibilityState {
                                disabled: true,
                                ..Default::default()
                            })
                            .child(
                                text("Save to export")
                                    .text_size(px(t.text_micro))
                                    .text_color(crate::theme::nsh::muted_foreground),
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
                    bar = bar.child(focus_bar_btn(
                        w,
                        FocusBarBtn {
                            name,
                            label,
                            icon: None,
                            cmd,
                            params,
                            active: false,
                            emphasize: false,
                        },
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
    let focus_mode = computed(move || {
        w.changed.get();
        w.read(super::state::Workbench::focus_mode)
    });
    let primary = computed(move || {
        w.changed.get();
        w.read(|s| s.ribbon == "Drawing")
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
            let in_focus = focus_mode.get();
            let area = view()
                .w_full()
                .h_full()
                .style_when(in_focus, |v| v.pt(px(44.)).pb(px(18.)).px(px(28.)))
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
            s.drawing()
                .view
                .refusal()
                .map(|r| format!("Stale drawing · {r}"))
                .or_else(|| s.drawing().error.clone())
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
        .child(dynamic(move || {
            if focus_mode.get() {
                focus_drawing_bar(w)
            } else {
                view().pointer_events(PointerEvents::None)
            }
        }))
        .child(dynamic(move || {
            if focus_mode.get() {
                focus_drawing_zoom_stack(w)
            } else {
                view().pointer_events(PointerEvents::None)
            }
        }));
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
            .child(dynamic(move || {
                if focus_mode.get() || primary.get() {
                    view()
                } else {
                    tools(w)
                }
            }))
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
    }
}

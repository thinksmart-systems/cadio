//! Interactive, document-owned drawing sheets. The native SVG element draws the same vector
//! geometry and annotations as the exchange writer, including hidden lines and projected detail.
use super::controls::{Window, button, pane};
use crate::{
    drawing::DrawingViewState,
    session::{SectionAxis, Session},
};
use cadio_exchange::svg::{svg_engineering_drawing_annotated, svg_resolved_sheet};
use nsh_core::element::ImageSrc;

use nsh_core::prelude::*;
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
    pub(super) fn ribbon(&self) -> (f32, bool) {
        (self.view.zoom, self.view.include_section)
    }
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
        let source = if let Some(sheet) = self.view.resolved_sheet(session) {
            svg_resolved_sheet(sheet)
                .map(Some)
                .map_err(|e| e.to_string())
        } else if self.view.refusal().is_some() {
            Ok(None)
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

pub(super) fn panel(w: Window) -> View {
    let t = w.colors();
    let source = computed(move || {
        w.changed.get();
        w.drawing_markup()
    });
    let settings = computed(move || {
        w.changed.get();
        w.read(|s| {
            let d = s.drawing();
            (
                d.view.zoom,
                d.view.include_section,
                d.view.sheet().map(str::to_owned),
                save_path(s.session()),
            )
        })
    });
    let tools = dynamic(move || {
        let (z, section, sheet, path) = settings.get();
        let mut bar = view()
            .test_id("drawing:toolbar")
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .p(px(t.gap))
            .gap(px(t.gap))
            .bg(color!(t, card_header))
            .child(
                text(format!("Drawing · {:.0}%", z * 100.))
                    .text_size(px(t.text_ui))
                    .text_color(color!(t, ink)),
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
            bar = bar.child(button(w, name, label, id, params));
        }
        if let Some(sheet) = sheet {
            bar = bar.child(text(sheet.clone()).text_color(color!(t, ink)));
            if let Some(path) = path {
                for (name, label, extension) in [
                    ("drawing:export_sheet", "Sheet PDF", "pdf"),
                    ("drawing:export_sheet_svg", "Sheet SVG", "svg"),
                    ("drawing:export_sheet_dxf", "Sheet DXF", "dxf"),
                ] {
                    let path = std::path::Path::new(&path).with_extension(extension);
                    bar = bar.child(button(
                        w,
                        name,
                        label,
                        "doc.export_drawing_sheet",
                        json!({"sheet":sheet,"path":path}),
                    ));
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
                        .child(text("Save first to export").text_color(color!(t, muted))),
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
                    "Projection SVG",
                    "doc.export_svg",
                    json!({"sheet":true}),
                ),
                (
                    "drawing:export_dxf",
                    "Projection DXF",
                    "doc.export_dxf",
                    json!({"sheet":true}),
                ),
            ] {
                bar = bar.child(button(w, name, label, id, params));
            }
        }
        pane(w, "drawing:toolbar", bar)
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
        .bg(color!(t, viewport))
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
                .translate_x(move || px(pan.get()[0]))
                .translate_y(move || px(pan.get()[1]));
            match source.get() {
                Some(src) => area.child(
                    view()
                        .w_full()
                        .h_full()
                        .scale(move || settings.get().0)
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
            Some(message) => view().child(text(message).text_color(color!(t, warning))),
            None => view(),
        }
    });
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
            .child(tools)
            .child(warning)
            .child(pane(w, "drawing:canvas", surface)),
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
}

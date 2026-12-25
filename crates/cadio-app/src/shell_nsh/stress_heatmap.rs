//! Floating viewport stress-heatmap legend and mandatory early-warning disclaimer banner.
//!
//! Visible whenever `observe.stress_estimate` has applied a stress overlay matching the current
//! document revision. Dismissing the overlay clears transient view state only (zero document
//! mutation or undo entries).

use nsh_core::prelude::*;

use super::controls::{Window, pane};

const LEGEND_STEPS: usize = 12;

/// Floating top-center viewport banner showing FEA summary metrics, color scale, and the
/// mandatory early-warning non-certification disclaimer.
pub(super) fn overlay(w: Window) -> View {
    let active = computed(move || {
        w.changed.get();
        w.read(|wb| {
            let session = wb.session();
            session
                .view()
                .active_stress_heatmap(session.revision())
                .cloned()
        })
    });

    view()
        .absolute()
        .left(px(0.))
        .right(px(0.))
        .top(px(10.))
        .flex()
        .flex_col()
        .items_center()
        .pointer_events(nsh_core::PointerEvents::BoxNone)
        .child(dynamic(move || {
            let Some(info) = active.get() else {
                return view().pointer_events(nsh_core::PointerEvents::None);
            };
            let t = w.colors();

            let mut ramp = view()
                .flex()
                .flex_row()
                .items_center()
                .h(px(8.))
                .rounded(px(t.radius_chip))
                .border(px(1.))
                .border_color(crate::theme::nsh::border);
            for step in 0..LEGEND_STEPS {
                let ratio = (step as f32) / ((LEGEND_STEPS - 1) as f32);
                let swatch = crate::theme::stress_heatmap_color(ratio);
                ramp = ramp.child(view().w(px(10.)).h(px(6.)).bg(swatch));
            }

            let metrics = format!(
                "{} · Peak {:.2} MPa · Max disp {:.4} mm · SF {:.2}",
                info.body_id, info.peak_von_mises_mpa, info.max_displacement_mm, info.safety_factor
            );
            let peak_label = format!("{:.1} MPa", info.peak_von_mises_mpa);
            let disclaimer = info.disclaimer.clone();

            let dismiss = view()
                .h(px(20.))
                .px(px(6.))
                .flex()
                .items_center()
                .rounded(px(t.radius_control))
                .border(px(1.))
                .border_color(crate::theme::nsh::border)
                .cursor(Cursor::Pointer)
                .child(
                    text("Dismiss")
                        .text_size(px(t.text_micro))
                        .text_color(crate::theme::nsh::muted_foreground),
                )
                .on_press(move |_: &PressEvent| {
                    w.viewport_event(|wb| {
                        wb.session_mut().view_mut().set_stress_heatmap(None);
                        Ok(())
                    });
                });

            let card = view()
                .flex()
                .flex_col()
                .gap(px(4.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(t.radius_card))
                .border(px(1.))
                .border_color(crate::theme::nsh::warning)
                .bg(crate::theme::nsh::card)
                .child(
                    view()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            text("EARLY-WARNING FEA")
                                .text_size(px(t.text_micro))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(crate::theme::nsh::warning),
                        )
                        .child(
                            text(disclaimer)
                                .text_size(px(t.text_caption))
                                .text_color(crate::theme::nsh::foreground),
                        )
                        .child(pane(w, "stress_heatmap:dismiss", dismiss)),
                )
                .child(
                    view()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            text(metrics)
                                .text_size(px(t.text_caption))
                                .text_color(crate::theme::nsh::muted_foreground),
                        )
                        .child(
                            text("0")
                                .text_size(px(t.text_micro))
                                .text_color(crate::theme::nsh::muted_foreground),
                        )
                        .child(ramp)
                        .child(
                            text(peak_label)
                                .text_size(px(t.text_micro))
                                .text_color(crate::theme::nsh::muted_foreground),
                        ),
                );

            pane(w, "viewport:stress_heatmap", card)
        }))
}

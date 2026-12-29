//! Native viewport surface quality diagnostics wiring & floating HUD controls
//! for Zebra reflection stripes (`view.zebra`) and exact `SurfaceEval` Curvature Combs
//! (`view.curvature_comb`).
//!
//! Strictly display-only: interacting with these controls dispatches `view.zebra` and
//! `view.curvature_comb` commands without mutating document revision or undo history.

use std::sync::Arc;

use nsh_core::{PointerEvents, prelude::*};
use serde_json::json;

use super::{Shared, command};
use crate::gpu;
use crate::session::{CurvatureCombOverlay, Session, Sketch3DOverlay, ZebraConfig};

/// Immutable per-frame surface diagnostic snapshot published from the UI thread to `ModelRenderer`.
#[derive(Clone, Debug)]
pub(super) struct SurfaceDiagnosticsSnapshot {
    pub(super) zebra: ZebraConfig,
    pub(super) curvature_comb: Option<Arc<CurvatureCombOverlay>>,
    pub(super) sketch3d_overlay: Option<Arc<Sketch3DOverlay>>,
    pub(super) pmi_overlay: Option<Arc<gpu::Pmi3DOverlay>>,
    pub(super) cam_overlay: Option<Arc<gpu::CamToolpathOverlay>>,
}

impl SurfaceDiagnosticsSnapshot {
    pub(super) fn capture(session: &Session) -> Self {
        Self {
            zebra: session.view().zebra(),
            curvature_comb: session.resolve_curvature_comb(),
            sketch3d_overlay: session.resolve_sketch3d_overlay().map(Arc::new),
            pmi_overlay: gpu::build_pmi_3d_overlay(session).map(Arc::new),
            cam_overlay: gpu::build_cam_toolpath_overlay(session).map(Arc::new),
        }
    }

    pub(super) fn changed_since(&self, previous: &Self) -> bool {
        if self.zebra != previous.zebra {
            return true;
        }
        let key = |o: &Option<Arc<CurvatureCombOverlay>>| {
            o.as_ref().map(|c| (c.generation, c.document_revision))
        };
        let sk_key = |o: &Option<Arc<Sketch3DOverlay>>| {
            o.as_ref().map(|s| {
                (
                    s.document_revision,
                    s.curves.len(),
                    s.nodes.len(),
                    s.glyphs.len(),
                )
            })
        };
        let pmi_key = |o: &Option<Arc<gpu::Pmi3DOverlay>>| {
            o.as_ref()
                .map(|p| (p.document_revision, p.content_hash, p.indicators.len()))
        };
        let cam_key = |o: &Option<Arc<gpu::CamToolpathOverlay>>| {
            o.as_ref().map(|c| {
                (
                    c.document_revision,
                    c.content_hash,
                    c.segments.len(),
                    c.workplane_origins.len(),
                )
            })
        };
        key(&self.curvature_comb) != key(&previous.curvature_comb)
            || sk_key(&self.sketch3d_overlay) != sk_key(&previous.sketch3d_overlay)
            || pmi_key(&self.pmi_overlay) != pmi_key(&previous.pmi_overlay)
            || cam_key(&self.cam_overlay) != cam_key(&previous.cam_overlay)
    }

    /// Studio RT path tracer yields to the real-time rasterizer while surface diagnostics are active.
    pub(super) fn blocks_studio_rt(&self) -> bool {
        self.zebra.enabled
            || self.curvature_comb.is_some()
            || self.pmi_overlay.is_some()
            || self.cam_overlay.is_some()
    }

    /// Upload active Zebra config, Curvature Comb, 3D Sketch, PMI, and CAM overlay buffers to the GPU renderer.
    pub(super) fn apply(&self, renderer: &gpu::Renderer) {
        renderer.set_zebra(self.zebra);
        renderer.set_curvature_comb(self.curvature_comb.as_deref());
        renderer.set_sketch3d_overlay(self.sketch3d_overlay.as_deref());
        renderer.set_pmi_overlay(self.pmi_overlay.as_deref());
        renderer.set_cam_overlay(self.cam_overlay.as_deref());
    }
}

/// Floating top-center viewport HUD bar visible whenever Zebra or Curvature Comb is enabled.
pub(super) fn overlay(state: Shared, changed: Signal<u64>) -> View {
    let diag_state = state.clone();
    let active = computed(move || {
        changed.get();
        let wb = diag_state.borrow();
        let session = wb.session();
        let zebra = session.view().zebra();
        let comb = session.resolve_curvature_comb();
        let dark = wb.dark;
        (zebra.enabled || comb.is_some()).then_some((zebra, comb, dark))
    });

    view()
        .absolute()
        .left(px(0.))
        .right(px(0.))
        .top(px(10.))
        .flex()
        .flex_col()
        .items_center()
        .pointer_events(PointerEvents::BoxNone)
        .child(dynamic(move || {
            let Some((zebra, comb, dark)) = active.get() else {
                return view().pointer_events(PointerEvents::None);
            };
            let t = crate::theme::tokens(dark);
            let mut row = view()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .px(px(10.))
                .py(px(5.))
                .rounded(px(t.radius_card))
                .border(px(1.))
                .border_color(crate::theme::nsh::border)
                .bg(crate::theme::nsh::card);

            if zebra.enabled {
                let s_dec = state.clone();
                let s_inc = state.clone();
                let s_axis = state.clone();
                let s_rot = state.clone();
                let s_off = state.clone();
                let dec_count = zebra.stripe_count.saturating_sub(4).max(1);
                let inc_count = (zebra.stripe_count + 4).min(128);
                let next_axis = zebra.axis.next().as_str();
                let next_angle = ((zebra.orientation_deg + 15.0) % 180.0).round();

                row = row
                    .child(
                        text("ZEBRA")
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(crate::theme::nsh::accent_ink),
                    )
                    .child(pill_button(t, "-", move || {
                        command(
                            &s_dec,
                            changed,
                            "view.zebra",
                            json!({ "enabled": true, "stripe_count": dec_count }),
                        );
                    }))
                    .child(
                        text(format!("{} bands", zebra.stripe_count))
                            .text_size(px(t.text_caption))
                            .text_color(crate::theme::nsh::foreground),
                    )
                    .child(pill_button(t, "+", move || {
                        command(
                            &s_inc,
                            changed,
                            "view.zebra",
                            json!({ "enabled": true, "stripe_count": inc_count }),
                        );
                    }))
                    .child(pill_button(
                        t,
                        &format!("Axis: {}", zebra.axis.as_str().to_uppercase()),
                        move || {
                            command(
                                &s_axis,
                                changed,
                                "view.zebra",
                                json!({ "enabled": true, "axis": next_axis }),
                            );
                        },
                    ))
                    .child(pill_button(
                        t,
                        &format!("{:.0}°", zebra.orientation_deg),
                        move || {
                            command(
                                &s_rot,
                                changed,
                                "view.zebra",
                                json!({ "enabled": true, "orientation_deg": next_angle }),
                            );
                        },
                    ))
                    .child(pill_button(t, "Off", move || {
                        command(&s_off, changed, "view.zebra", json!({ "enabled": false }));
                    }));
            }

            if let Some(info) = comb {
                let s_metric = state.clone();
                let s_scale_down = state.clone();
                let s_scale_up = state.clone();
                let s_off = state.clone();
                let next_metric = info.metric.next().as_str();
                let scale_down = (info.scale * 0.5).max(0.25);
                let scale_up = (info.scale * 2.0).min(1000.0);

                row = row
                    .child(
                        text("CURVATURE")
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(crate::theme::nsh::ok),
                    )
                    .child(pill_button(t, info.metric.label(), move || {
                        command(
                            &s_metric,
                            changed,
                            "view.curvature_comb",
                            json!({ "enabled": true, "metric": next_metric }),
                        );
                    }))
                    .child(pill_button(t, "-", move || {
                        command(
                            &s_scale_down,
                            changed,
                            "view.curvature_comb",
                            json!({ "enabled": true, "scale": scale_down }),
                        );
                    }))
                    .child(
                        text(format!(
                            "x{:.2} · κ [{:.4}, {:.4}]",
                            info.scale, info.min_curvature, info.max_curvature
                        ))
                        .text_size(px(t.text_caption))
                        .text_color(crate::theme::nsh::muted_foreground),
                    )
                    .child(pill_button(t, "+", move || {
                        command(
                            &s_scale_up,
                            changed,
                            "view.curvature_comb",
                            json!({ "enabled": true, "scale": scale_up }),
                        );
                    }))
                    .child(pill_button(t, "Off", move || {
                        command(
                            &s_off,
                            changed,
                            "view.curvature_comb",
                            json!({ "enabled": false }),
                        );
                    }));
            }

            row
        }))
}

fn pill_button(t: crate::theme::Tokens, label: &str, on_click: impl Fn() + 'static) -> View {
    view()
        .h(px(20.))
        .px(px(6.))
        .flex()
        .items_center()
        .rounded(px(t.radius_control))
        .border(px(1.))
        .border_color(crate::theme::nsh::border)
        .cursor(Cursor::Pointer)
        .child(
            text(label.to_owned())
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::foreground),
        )
        .on_press(move |_: &PressEvent| on_click())
}

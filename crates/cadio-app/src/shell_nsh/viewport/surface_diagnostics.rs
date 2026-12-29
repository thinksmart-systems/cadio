//! Native viewport surface quality diagnostics wiring & floating HUD controls
//! for Zebra reflection stripes (`view.zebra`) and exact `SurfaceEval` Curvature Combs
//! (`view.curvature_comb`).
//!
//! Strictly display-only: interacting with these controls dispatches `view.zebra` and
//! `view.curvature_comb` commands without mutating document revision or undo history.

use std::cell::RefCell;
use std::sync::Arc;

use nsh_core::{PointerEvents, prelude::*};
use serde_json::json;

use super::{Shared, command};
use crate::gpu;
use crate::session::{CurvatureCombOverlay, Session, Sketch3DOverlay, ZebraConfig};

#[derive(Clone, Debug, Default)]
struct CachedViewportOverlays {
    key: Option<(u64, u64, u64)>,
    pmi: Option<Arc<gpu::Pmi3DOverlay>>,
    cam: Option<Arc<gpu::CamToolpathOverlay>>,
}

std::thread_local! {
    static VIEWPORT_OVERLAY_CACHE: RefCell<CachedViewportOverlays> =
        RefCell::new(CachedViewportOverlays::default());
}

fn fnv1a_mix(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x1000_0000_01b3);
    }
    hash
}

fn overlay_cache_key(session: &Session) -> (u64, u64, u64) {
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    let mm_per_unit = session.unit().millimetres_per_unit();
    h = fnv1a_mix(h, &mm_per_unit.to_bits().to_le_bytes());
    h = fnv1a_mix(h, &session.view().explode().to_bits().to_le_bytes());
    if let Some(isolated) = session.view().isolated() {
        h = fnv1a_mix(h, &[1]);
        h = fnv1a_mix(h, isolated.as_bytes());
    } else {
        h = fnv1a_mix(h, &[0]);
    }
    if let Some(bounds) = session.scene_bounds() {
        for v in [
            bounds.min.x,
            bounds.min.y,
            bounds.min.z,
            bounds.max.x,
            bounds.max.y,
            bounds.max.z,
        ] {
            h = fnv1a_mix(h, &v.to_bits().to_le_bytes());
        }
    }
    for feature in session.computed_features() {
        h = fnv1a_mix(h, feature.id.as_bytes());
        h = fnv1a_mix(h, &[u8::from(feature.suppressed), u8::from(feature.hidden)]);
    }
    let pmi = session.pmi_model();
    h = fnv1a_mix(h, &(pmi.datums.len() as u64).to_le_bytes());
    for datum in &pmi.datums {
        h = fnv1a_mix(h, datum.id.as_bytes());
        h = fnv1a_mix(h, &[datum.label as u8]);
        h = fnv1a_mix(h, datum.anchor.body_id.as_bytes());
        if let Some(fid) = datum.anchor.face_id {
            h = fnv1a_mix(h, &fid.to_le_bytes());
        }
        if let Some(aid) = datum.anchor.anchor_id.as_deref() {
            h = fnv1a_mix(h, aid.as_bytes());
        }
    }
    h = fnv1a_mix(h, &(pmi.frames.len() as u64).to_le_bytes());
    for frame in &pmi.frames {
        h = fnv1a_mix(h, frame.id.as_bytes());
        h = fnv1a_mix(h, frame.target.body_id.as_bytes());
        if let Some(fid) = frame.target.face_id {
            h = fnv1a_mix(h, &fid.to_le_bytes());
        }
        if let Some(aid) = frame.target.anchor_id.as_deref() {
            h = fnv1a_mix(h, aid.as_bytes());
        }
        h = fnv1a_mix(h, &(frame.datum_frame.len() as u64).to_le_bytes());
    }
    let toolpaths = session.cam_toolpaths();
    h = fnv1a_mix(h, &(toolpaths.len() as u64).to_le_bytes());
    for (id, tp) in toolpaths {
        h = fnv1a_mix(h, id.as_bytes());
        h = fnv1a_mix(h, tp.body_id.as_bytes());
        h = fnv1a_mix(h, &(tp.moves.len() as u64).to_le_bytes());
        h = fnv1a_mix(h, &tp.safe_z_mm.to_bits().to_le_bytes());
    }
    (session.scene_key(), session.revision(), h)
}

fn cached_pmi_and_cam(
    session: &Session,
) -> (
    Option<Arc<gpu::Pmi3DOverlay>>,
    Option<Arc<gpu::CamToolpathOverlay>>,
) {
    let key = overlay_cache_key(session);
    VIEWPORT_OVERLAY_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if cache.key == Some(key) {
            return (cache.pmi.clone(), cache.cam.clone());
        }
        let pmi = gpu::build_pmi_3d_overlay(session).map(Arc::new);
        let cam = gpu::build_cam_toolpath_overlay(session).map(Arc::new);
        cache.key = Some(key);
        cache.pmi = pmi.clone();
        cache.cam = cam.clone();
        (pmi, cam)
    })
}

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
        let (pmi_overlay, cam_overlay) = cached_pmi_and_cam(session);
        Self {
            zebra: session.view().zebra(),
            curvature_comb: session.resolve_curvature_comb(),
            sketch3d_overlay: session.resolve_sketch3d_overlay().map(Arc::new),
            pmi_overlay,
            cam_overlay,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{Registry, UiSnapshot, builtin};

    fn run(reg: &Registry, session: &mut Session, id: &str, params: serde_json::Value) {
        let ui = UiSnapshot::default();
        reg.call(id, params, session, &ui)
            .unwrap_or_else(|e| panic!("command `{id}` failed: {e}"));
    }

    #[test]
    fn surface_diagnostics_capture_caches_pmi_and_cam_overlays_across_camera_moves_and_invalidates_on_edit_or_tab_switch()
     {
        let reg = Registry::new(builtin());
        let mut tab1 = Session::new();
        run(
            &reg,
            &mut tab1,
            "doc.create_body",
            json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
        );
        let body1 = tab1.features()[0].id.clone();
        run(
            &reg,
            &mut tab1,
            "doc.add_datum_feature",
            json!({
                "id": "datum_a",
                "label": "A",
                "body_id": body1,
                "anchor_id": "top",
                "datum_kind": "plane"
            }),
        );
        run(
            &reg,
            &mut tab1,
            "doc.generate_toolpath",
            json!({
                "body_id": body1,
                "name": "Face Top",
                "tool": {
                    "tool_number": 1,
                    "kind": "flat_end_mill",
                    "diameter_mm": 6.0,
                    "flute_length_mm": 20.0,
                    "corner_radius_mm": 0.0,
                    "spindle_rpm": 12000.0,
                    "feed_mm_min": 800.0,
                    "plunge_mm_min": 250.0
                },
                "operation": {
                    "kind": "facing",
                    "stock_z_top_mm": 6.0,
                    "target_z_mm": 5.0,
                    "stepover_mm": 4.0,
                    "axial_depth_mm": 1.0
                }
            }),
        );

        let snap1 = SurfaceDiagnosticsSnapshot::capture(&tab1);
        assert!(snap1.pmi_overlay.is_some());
        assert!(snap1.cam_overlay.is_some());

        // Camera-only orbit/pan/zoom must reuse exact cached Arc allocations.
        tab1.view_mut().camera_mut().orbit(0.4, 0.2);
        let snap2 = SurfaceDiagnosticsSnapshot::capture(&tab1);
        assert!(Arc::ptr_eq(
            snap1.pmi_overlay.as_ref().expect("pmi1"),
            snap2.pmi_overlay.as_ref().expect("pmi2")
        ));
        assert!(Arc::ptr_eq(
            snap1.cam_overlay.as_ref().expect("cam1"),
            snap2.cam_overlay.as_ref().expect("cam2")
        ));

        // Switching to a second tab with identical revision and counts invalidates the cache.
        let mut tab2 = Session::new();
        run(
            &reg,
            &mut tab2,
            "doc.create_body",
            json!({ "width": 40.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
        );
        let body2 = tab2.features()[0].id.clone();
        run(
            &reg,
            &mut tab2,
            "doc.add_datum_feature",
            json!({
                "id": "datum_a",
                "label": "A",
                "body_id": body2,
                "anchor_id": "top",
                "datum_kind": "plane"
            }),
        );
        run(
            &reg,
            &mut tab2,
            "doc.generate_toolpath",
            json!({
                "body_id": body2,
                "name": "Face Top",
                "tool": {
                    "tool_number": 1,
                    "kind": "flat_end_mill",
                    "diameter_mm": 6.0,
                    "flute_length_mm": 20.0,
                    "corner_radius_mm": 0.0,
                    "spindle_rpm": 12000.0,
                    "feed_mm_min": 800.0,
                    "plunge_mm_min": 250.0
                },
                "operation": {
                    "kind": "facing",
                    "stock_z_top_mm": 6.0,
                    "target_z_mm": 5.0,
                    "stepover_mm": 4.0,
                    "axial_depth_mm": 1.0
                }
            }),
        );
        assert_eq!(tab1.revision(), tab2.revision());
        let snap_tab2 = SurfaceDiagnosticsSnapshot::capture(&tab2);
        assert!(!Arc::ptr_eq(
            snap1.pmi_overlay.as_ref().expect("pmi1"),
            snap_tab2.pmi_overlay.as_ref().expect("pmi_tab2")
        ));
        assert!(!Arc::ptr_eq(
            snap1.cam_overlay.as_ref().expect("cam1"),
            snap_tab2.cam_overlay.as_ref().expect("cam_tab2")
        ));
    }

    #[test]
    fn viewport_isolation_filters_pmi_and_keeps_isolated_hidden_body() {
        let reg = Registry::new(builtin());
        let mut session = Session::new();
        run(
            &reg,
            &mut session,
            "doc.create_body",
            json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
        );
        run(
            &reg,
            &mut session,
            "doc.create_body",
            json!({ "width": 16.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
        );
        let body_a = session.features()[0].id.clone();
        let body_b = session.features()[1].id.clone();
        run(
            &reg,
            &mut session,
            "doc.place",
            json!({ "id": body_b, "x": 30.0, "y": 0.0, "z": 0.0 }),
        );
        run(
            &reg,
            &mut session,
            "doc.add_datum_feature",
            json!({
                "id": "datum_a",
                "label": "A",
                "body_id": body_a,
                "anchor_id": "top",
                "datum_kind": "plane"
            }),
        );
        run(
            &reg,
            &mut session,
            "doc.add_datum_feature",
            json!({
                "id": "datum_b",
                "label": "B",
                "body_id": body_b,
                "anchor_id": "top",
                "datum_kind": "plane"
            }),
        );

        let all = gpu::build_pmi_3d_overlay(&session).expect("both datums visible");
        assert_eq!(all.indicators.len(), 2);

        // Isolating body A hides body B's PMI indicators.
        session.view_mut().set_isolated(Some(body_a.clone()));
        let iso = gpu::build_pmi_3d_overlay(&session).expect("isolated body A datum");
        assert_eq!(iso.indicators.len(), 1);
        assert_eq!(
            iso.indicators[0].kind,
            gpu::Pmi3DIndicatorKind::Datum { label: 'A' }
        );

        // Even when body A is marked hidden, isolating body A still shows its PMI (matching Session::scene).
        session
            .set_feature_hidden(&body_a, true)
            .expect("hide body A");
        let iso_hidden = gpu::build_pmi_3d_overlay(&session).expect("isolated hidden body A datum");
        assert_eq!(iso_hidden.indicators.len(), 1);
        assert_eq!(
            iso_hidden.indicators[0].kind,
            gpu::Pmi3DIndicatorKind::Datum { label: 'A' }
        );
    }
}

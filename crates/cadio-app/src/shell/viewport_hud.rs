//! Floating viewport navigation pill, live section plane HUD, exact B-Rep
//! measure card, and contextual right-click viewport menu.

use gpui_kit::component::Sizable as _;
use gpui_kit::{
    Div, FontWeight, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point,
    Stateful, div, prelude::*, px, relative,
};
use serde_json::{Value, json};

use crate::handles::{named, named_command, named_disabled, named_div};
use crate::session::{SectionAxis, SectionPlane};
use crate::theme::Tokens;

use super::gizmo::GizmoMode;
use super::{CadioIcon, Shell, icon};

#[derive(Clone, Debug)]
pub(super) struct ViewportMenu {
    pub x: f32,
    pub y: f32,
    pub has_planar_face: bool,
    pub entity: Option<String>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct SectionDrag {
    pub axis: SectionAxis,
    pub start_x: f32,
    pub start_offset: f32,
    pub span: f32,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ExplodeDrag {
    pub start_x: f32,
    pub start_factor: f32,
}

impl Shell {
    pub(super) fn section_range(&self, axis: SectionAxis) -> (f32, f32, f32) {
        let (min, max) = self
            .session
            .scene_bounds()
            .map(|b| match axis {
                SectionAxis::X => (b.min.x, b.max.x),
                SectionAxis::Y => (b.min.y, b.max.y),
                SectionAxis::Z => (b.min.z, b.max.z),
            })
            .unwrap_or((-20.0, 20.0));
        let extent = (max - min).abs().max(4.0);
        let pad = extent * 0.1;
        let step = ((extent * 0.1) * 100.0).round() / 100.0;
        (min - pad, max + pad, step.max(0.25))
    }

    pub(super) fn drag_section(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.section_drag else {
            return;
        };
        let dx = f32::from(event.position.x) - drag.start_x;
        let next = drag.start_offset + (dx / 140.0) * drag.span;
        if self
            .call(
                "view.section",
                json!({
                    "enabled": true,
                    "axis": drag.axis,
                    "offset": (next * 100.0).round() / 100.0,
                }),
                cx,
            )
            .is_ok()
        {
            cx.notify();
        }
    }

    pub(super) fn drag_explode(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.explode_drag else {
            return;
        };
        let dx = f32::from(event.position.x) - drag.start_x;
        let next = (drag.start_factor + (dx / 120.0) * 100.0)
            .clamp(0.0, 100.0)
            .round();
        if self
            .call("view.explode", json!({ "factor": next }), cx)
            .is_ok()
        {
            cx.notify();
        }
    }

    pub(super) fn open_viewport_menu_at(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if self.sketch.is_some() {
            return;
        }
        self.tree_menu = None;
        self.switcher = false;
        self.gizmo_inline = None;

        if let Some((x, y)) = self.viewport_point(event.position, cx) {
            if let Some(edge_pick) = self.edge_under(x, y) {
                let already = self.session.view().selection().picks().contains(&edge_pick);
                if !already {
                    let _ = self.call(
                        "select.at",
                        json!({ "x": x, "y": y, "additive": false }),
                        cx,
                    );
                }
            } else if !self.has_active_task_preview()
                && self.takes_faces()
                && let Some((entity, index)) = self.gpu_pick(x, y)
            {
                let already = self.session.view().selection().picks().iter().any(|p| {
                    p.kind == cadio_viewer::PickKind::Face
                        && p.index == index
                        && p.entity.to_string() == entity
                });
                if !already {
                    let _ = self.call(
                        "select.face",
                        json!({ "entity": entity, "index": index, "additive": false }),
                        cx,
                    );
                }
            }
        }

        let _ = self.call(
            "ui.viewport_menu",
            json!({
                "x": f32::from(event.position.x),
                "y": f32::from(event.position.y),
            }),
            cx,
        );
        cx.notify();
    }

    pub(super) fn nav_bar(&self, t: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let ortho =
            self.session.view().camera().projection() == cadio_viewer::Projection::Orthographic;
        let section_on = self.session.view().section().enabled;
        let measure_on = self.measure_open;
        let grid_on = self.session.view().grid();
        let box_on = self.box_select_mode;
        let gizmo_on = matches!(self.gizmo_mode, GizmoMode::Move | GizmoMode::Rotate);
        let explode_on = self.explode_open || self.session.view().explode() > 0.0;

        let icon_btn = |name: &'static str, glyph: CadioIcon, cmd: &'static str, active: bool| {
            let fg = if active { t.accent_ink } else { t.dim };
            let bg = if active { t.accent_soft } else { t.card };
            let el = div()
                .id(name)
                .flex()
                .items_center()
                .justify_center()
                .size(px(t.control_height))
                .rounded(px(t.radius_control))
                .bg(bg)
                .cursor_pointer()
                .hover(|style| style.bg(t.hover))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| this.run_command(cmd, cx)))
                .child(icon(glyph).xsmall().text_color(fg));
            named_command(name, cmd, json!({}), el)
        };

        let proj_btn = {
            let el = div()
                .id("nav:projection")
                .flex()
                .items_center()
                .justify_center()
                .h(px(t.control_height))
                .px(px(6.))
                .rounded(px(t.radius_control))
                .bg(if ortho { t.accent_soft } else { t.card })
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if ortho { t.accent_ink } else { t.dim })
                .cursor_pointer()
                .hover(|style| style.bg(t.hover))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, _, cx| this.run_command("view.projection", cx)))
                .child(if ortho { "Ortho" } else { "Persp" });
            named_command("nav:projection", "view.projection", json!({}), el)
        };

        named(
            "viewport:nav",
            div()
                .flex()
                .items_center()
                .gap(px(2.))
                .p_1()
                .rounded(px(t.radius_card))
                .bg(t.card)
                .border_1()
                .border_color(t.card_border)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .child(icon_btn("nav:fit", CadioIcon::ZoomFit, "view.fit", false))
                .child(proj_btn)
                .child(icon_btn(
                    "nav:normal_to",
                    CadioIcon::NormalTo,
                    "view.normal_to",
                    false,
                ))
                .child(icon_btn(
                    "nav:section",
                    CadioIcon::SectionPlane,
                    "view.section",
                    section_on,
                ))
                .child(icon_btn(
                    "nav:measure",
                    CadioIcon::Measure,
                    "ui.toggle_measure",
                    measure_on,
                ))
                .child(icon_btn(
                    "nav:grid",
                    CadioIcon::ViewGrid,
                    "view.toggle_grid",
                    grid_on,
                ))
                .child(icon_btn(
                    "nav:box_select",
                    CadioIcon::BoxSelect,
                    "select.box_mode",
                    box_on,
                ))
                .child(icon_btn(
                    "nav:gizmo",
                    CadioIcon::AxisTriad,
                    "ui.gizmo_mode",
                    gizmo_on,
                ))
                .child(icon_btn(
                    "nav:explode",
                    CadioIcon::ExplodeView,
                    "view.explode",
                    explode_on,
                )),
        )
    }

    pub(super) fn patch_bar(
        &self,
        t: &Tokens,
        viewport_w: f32,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if self.task.is_some()
            || self.sketch.is_some()
            || self.picker.is_some()
            || self.confirm.is_some()
            || self.switcher
        {
            return None;
        }
        let patch = self.pending_patch.as_ref()?;
        let drifted = patch.has_drift(&self.session);
        let added = patch.added_ids.len();
        let removed = patch.removed_ids.len();
        let modified = patch.modified_ids.len();
        let delta_v = if patch.review.volume_delta.abs() < 1e-6 {
            0.0
        } else {
            patch.review.volume_delta
        };
        let summary = if drifted {
            format!(
                "Patch · +{added} / -{removed} / ~{modified} · ΔV {delta_v:+.1} {}³ · DRIFT",
                patch.review.unit
            )
        } else {
            format!(
                "Patch · +{added} / -{removed} / ~{modified} · ΔV {delta_v:+.1} {}³",
                patch.review.unit
            )
        };

        let accept_btn = {
            let base = div()
                .id("patch-bar-accept")
                .flex()
                .items_center()
                .justify_center()
                .h(px(t.control_height))
                .px(px(7.))
                .rounded(px(t.radius_control))
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .child("Accept");
            if drifted {
                named_disabled(
                    "patch:accept",
                    "ui.patch_accept",
                    json!({}),
                    base.bg(t.chip).text_color(t.muted),
                )
            } else {
                named_command(
                    "patch:accept",
                    "ui.patch_accept",
                    json!({}),
                    base.bg(t.ok)
                        .text_color(t.on_accent)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.pressed))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, _, cx| {
                            let _ = this.call("ui.patch_accept", json!({}), cx);
                            cx.notify();
                        })),
                )
            }
        };

        let reject_btn = named_command(
            "patch:reject",
            "ui.patch_reject",
            json!({}),
            div()
                .id("patch-bar-reject")
                .flex()
                .items_center()
                .justify_center()
                .h(px(t.control_height))
                .px(px(7.))
                .rounded(px(t.radius_control))
                .bg(t.chip)
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.ink)
                .whitespace_nowrap()
                .cursor_pointer()
                .hover(|s| s.bg(t.hover))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, _, cx| {
                    let _ = this.call("ui.patch_reject", json!({}), cx);
                    cx.notify();
                }))
                .child("Reject"),
        );

        let (top_offset, left_inset, right_inset, card_max_w) =
            self.floating_banner_layout(t, viewport_w, 420.0);
        let card = named(
            "patch:bar",
            div()
                .id("viewport-patch-bar")
                .flex()
                .items_center()
                .gap(px(6.))
                .max_w(px(card_max_w))
                .px(px(8.))
                .py(px(4.))
                .rounded(px(t.radius_card))
                .bg(t.card)
                .border_1()
                .border_color(if drifted { t.axis_x } else { t.ok })
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .size(px(6.))
                        .rounded_full()
                        .flex_none()
                        .bg(if drifted { t.axis_x } else { t.ok }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_size(px(t.text_caption))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if drifted { t.axis_x } else { t.ink })
                        .child(summary),
                )
                .child(accept_btn)
                .child(reject_btn),
        );

        Some(
            div()
                .absolute()
                .top(px(top_offset))
                .left(px(left_inset))
                .right(px(right_inset))
                .flex()
                .justify_center()
                .child(card),
        )
    }

    /// Compute non-overlapping `(top_offset, left_inset, right_inset, max_card_width)` inside
    /// the viewport for floating top banners (`task:banner` and `patch:bar`) across `1280×720`,
    /// `1440×900`, `3840×2160`, and narrow side-pane configurations.
    pub(super) fn floating_banner_layout(
        &self,
        t: &Tokens,
        vw: f32,
        desired_max_width: f32,
    ) -> (f32, f32, f32, f32) {
        let mut stack_height = 0.0_f32;
        let mut stack_count = 0_usize;
        if self.session.view().isolated().is_some() {
            stack_height += 36.0;
            stack_count += 1;
        }
        if self.session.view().section().enabled {
            stack_height += 64.0;
            stack_count += 1;
        }
        if self.measure_open {
            let detail_rows = self.session.measure_selection().details.len().min(4) as f32;
            stack_height += 62.0
                + if detail_rows > 0.0 {
                    10.0 + detail_rows * 16.0
                } else {
                    0.0
                };
            stack_count += 1;
        }
        if self.explode_open {
            stack_height += 64.0;
            stack_count += 1;
        }
        if stack_count > 1 {
            stack_height += t.gap * (stack_count - 1) as f32;
        }

        let compass_reserve = 122.0;
        let compass_bottom = t.gap + 116.0;
        let stack_reserve = t.gap + 228.0 + t.gap;

        if stack_count == 0 {
            if vw >= 340.0 {
                let avail = (vw - t.gap - compass_reserve).max(160.0);
                (t.gap, t.gap, compass_reserve, desired_max_width.min(avail))
            } else {
                (
                    compass_bottom,
                    t.gap,
                    t.gap,
                    desired_max_width.min((vw - 2.0 * t.gap).max(120.0)),
                )
            }
        } else {
            let middle_avail = vw - stack_reserve - compass_reserve;
            if middle_avail >= 320.0 {
                (
                    t.gap,
                    stack_reserve,
                    compass_reserve,
                    desired_max_width.min(middle_avail),
                )
            } else {
                let below_top = (t.gap + stack_height + t.gap).max(compass_bottom);
                let full_avail = (vw - 2.0 * t.gap).max(160.0);
                (below_top, t.gap, t.gap, desired_max_width.min(full_avail))
            }
        }
    }

    pub(super) fn viewport_hud_stack(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<Div> {
        if self.sketch.is_some() {
            return None;
        }
        let isolate = self.isolate_banner(t, cx);
        let section = self.section_bar(t, cx);
        let measure = self.measure_bar(t, cx);
        let explode = self.explode_bar(t, cx);
        if isolate.is_none() && section.is_none() && measure.is_none() && explode.is_none() {
            return None;
        }
        Some(
            div()
                .absolute()
                .top(px(t.gap))
                .left(px(t.gap))
                .flex()
                .flex_col()
                .items_start()
                .gap(px(t.gap))
                .children(isolate)
                .children(section)
                .children(measure)
                .children(explode),
        )
    }

    fn isolate_banner(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let isolated_id = self.session.view().isolated()?;
        let label = self
            .session
            .features()
            .iter()
            .find(|f| f.id == isolated_id)
            .map(|f| format!("Isolated: {} ({})", f.name, f.id))
            .unwrap_or_else(|| format!("Isolated: {isolated_id}"));
        Some(named_div(
            "isolate:banner",
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .w(px(228.))
                .p(px(6.))
                .rounded(px(t.radius_card))
                .bg(t.card)
                .border_1()
                .border_color(t.accent)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .child(icon(CadioIcon::Isolate).xsmall().text_color(t.accent_ink))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_size(px(t.text_caption))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.ink)
                        .child(label),
                )
                .child(named_command(
                    "isolate:exit",
                    "ui.unisolate",
                    json!({}),
                    div()
                        .id("isolate-exit")
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(px(t.row_height))
                        .px(px(6.))
                        .rounded(px(t.radius_control))
                        .bg(t.accent_soft)
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.accent_ink)
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .hover(|style| style.bg(t.hover))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, _, cx| {
                            let _ = this.call("ui.unisolate", json!({}), cx);
                            cx.notify();
                        }))
                        .child("Exit Isolate"),
                )),
        ))
    }

    fn explode_bar(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if !self.explode_open {
            return None;
        }
        let factor = self.session.view().explode().clamp(0.0, 100.0);
        let minus_factor = (factor - 10.0).max(0.0).round();
        let plus_factor = (factor + 10.0).min(100.0).round();

        let pill = |name: &'static str, params: Value, label: &'static str| {
            let p_click = params.clone();
            named_command(
                name,
                "view.explode",
                params,
                div()
                    .id(name)
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(t.row_height))
                    .px(px(6.))
                    .rounded(px(t.radius_control))
                    .bg(t.chip)
                    .text_size(px(t.text_micro))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.ink)
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.call("view.explode", p_click.clone(), cx);
                        cx.notify();
                    }))
                    .child(label),
            )
        };

        Some(named_div(
            "explode:bar",
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .w(px(228.))
                .p(px(6.))
                .rounded(px(t.radius_card))
                .bg(t.card)
                .border_1()
                .border_color(t.card_border)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(
                            icon(CadioIcon::ExplodeView)
                                .xsmall()
                                .text_color(t.accent_ink),
                        )
                        .child(
                            div()
                                .text_size(px(t.text_caption))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.ink)
                                .child("Explode"),
                        )
                        .child(div().flex_1())
                        .child(pill("explode:reset", json!({ "factor": 0.0 }), "Reset"))
                        .child(pill("explode:close", json!({ "open": false }), "Done")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(pill(
                            "explode:minus",
                            json!({ "factor": minus_factor }),
                            "−",
                        ))
                        .child(
                            div().flex_1().child(named(
                                "explode:slider",
                                div()
                                    .id("explode-factor-slider")
                                    .relative()
                                    .w_full()
                                    .h(px(t.row_height))
                                    .rounded(px(t.radius_control))
                                    .bg(t.status)
                                    .border_1()
                                    .border_color(t.rule)
                                    .overflow_hidden()
                                    .cursor_ew_resize()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                            this.explode_drag = Some(ExplodeDrag {
                                                start_x: f32::from(event.position.x),
                                                start_factor: factor,
                                            });
                                            cx.stop_propagation();
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .absolute()
                                            .left_0()
                                            .top_0()
                                            .bottom_0()
                                            .w(relative(factor / 100.0))
                                            .bg(t.accent_soft),
                                    ),
                            )),
                        )
                        .child(named(
                            "explode:value",
                            div()
                                .flex_none()
                                .min_w(px(34.))
                                .h(px(t.row_height))
                                .px(px(4.))
                                .rounded(px(t.radius_chip))
                                .bg(t.chip)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(t.text_micro))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.ink)
                                .child(format!("{factor:.0}%")),
                        ))
                        .child(pill("explode:plus", json!({ "factor": plus_factor }), "+")),
                ),
        ))
    }

    fn section_bar(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let section: SectionPlane = self.session.view().section();
        if !section.enabled {
            return None;
        }
        let unit = self.session.unit().as_str();
        let (min_off, max_off, step) = self.section_range(section.axis);
        let span = (max_off - min_off).max(1.0);
        let minus_offset = ((section.offset - step) * 100.0).round() / 100.0;
        let plus_offset = ((section.offset + step) * 100.0).round() / 100.0;
        let axis_label = section.axis.label();
        let current_axis = section.axis;
        let current_offset = section.offset;

        let pill = |name: &'static str,
                    cmd: &'static str,
                    params: Value,
                    label: &'static str,
                    active: bool| {
            let p_click = params.clone();
            named_command(
                name,
                cmd,
                params,
                div()
                    .id(name)
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(t.row_height))
                    .px(px(6.))
                    .rounded(px(t.radius_control))
                    .bg(if active { t.accent_soft } else { t.chip })
                    .text_size(px(t.text_micro))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if active { t.accent_ink } else { t.ink })
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.call(cmd, p_click.clone(), cx);
                        cx.notify();
                    }))
                    .child(label),
            )
        };

        Some(named_div(
            "section:bar",
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .w(px(228.))
                .p(px(6.))
                .rounded(px(t.radius_card))
                .bg(t.card)
                .border_1()
                .border_color(t.card_border)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(
                            icon(CadioIcon::SectionPlane)
                                .xsmall()
                                .text_color(t.accent_ink),
                        )
                        .child(
                            div()
                                .text_size(px(t.text_caption))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.ink)
                                .child("Section"),
                        )
                        .child(div().flex_1())
                        .child(pill(
                            "section:axis:x",
                            "view.section",
                            json!({ "axis": "x" }),
                            "X",
                            section.axis == SectionAxis::X,
                        ))
                        .child(pill(
                            "section:axis:y",
                            "view.section",
                            json!({ "axis": "y" }),
                            "Y",
                            section.axis == SectionAxis::Y,
                        ))
                        .child(pill(
                            "section:axis:z",
                            "view.section",
                            json!({ "axis": "z" }),
                            "Z",
                            section.axis == SectionAxis::Z,
                        ))
                        .child(pill(
                            "section:flip",
                            "view.section",
                            json!({ "flip": !section.flip }),
                            "Flip",
                            section.flip,
                        ))
                        .child(pill(
                            "section:close",
                            "view.section",
                            json!({ "enabled": false }),
                            "Done",
                            false,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(pill(
                            "section:minus",
                            "view.section",
                            json!({ "offset": minus_offset }),
                            "−",
                            false,
                        ))
                        .child(
                            div().flex_1().child(named(
                                "section:offset",
                                div()
                                    .id("section-offset-slider")
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .h(px(t.row_height))
                                    .px_2()
                                    .rounded(px(t.radius_control))
                                    .bg(t.status)
                                    .border_1()
                                    .border_color(t.rule)
                                    .cursor_ew_resize()
                                    .text_size(px(t.text_caption))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.ink)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                            this.section_drag = Some(SectionDrag {
                                                axis: current_axis,
                                                start_x: f32::from(event.position.x),
                                                start_offset: current_offset,
                                                span,
                                            });
                                            cx.stop_propagation();
                                            cx.notify();
                                        }),
                                    )
                                    .child(format!("{axis_label} = {:.2} {unit}", section.offset)),
                            )),
                        )
                        .child(pill(
                            "section:plus",
                            "view.section",
                            json!({ "offset": plus_offset }),
                            "+",
                            false,
                        )),
                ),
        ))
    }

    fn measure_bar(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if !self.measure_open {
            return None;
        }
        let report = self.session.measure_selection();
        let has_picks = report.kind != "none";

        let action_btn = |name: &'static str, cmd: &'static str, label: &'static str| {
            named_command(
                name,
                cmd,
                json!({}),
                div()
                    .id(name)
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(t.row_height))
                    .px(px(6.))
                    .rounded(px(t.radius_control))
                    .bg(t.chip)
                    .text_size(px(t.text_micro))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.dim)
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.call(cmd, json!({}), cx);
                        cx.notify();
                    }))
                    .child(label),
            )
        };

        let mut card = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .w(px(228.))
            .p(px(6.))
            .rounded(px(t.radius_card))
            .bg(t.card)
            .border_1()
            .border_color(t.card_border)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(icon(CadioIcon::Measure).xsmall().text_color(t.accent_ink))
                    .child(
                        div()
                            .text_size(px(t.text_caption))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.ink)
                            .child("Measure"),
                    )
                    .child(div().flex_1())
                    .children(
                        has_picks.then(|| action_btn("measure:clear", "select.clear", "Clear")),
                    )
                    .child(action_btn("measure:close", "ui.toggle_measure", "Done")),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .px_1()
                    .child(named(
                        "measure:value",
                        div()
                            .text_size(if has_picks {
                                px(t.text_lead)
                            } else {
                                px(t.text_caption)
                            })
                            .font_weight(if has_picks {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if has_picks { t.ink } else { t.muted })
                            .child(report.formatted.clone()),
                    ))
                    .children(has_picks.then(|| {
                        named(
                            "measure:kind",
                            div()
                                .flex_shrink_0()
                                .px(px(4.))
                                .rounded(px(t.radius_chip))
                                .bg(t.chip)
                                .text_size(px(t.text_micro))
                                .text_color(t.muted)
                                .child(report.primary_label.clone()),
                        )
                    })),
            );

        if !report.details.is_empty() {
            let mut details = div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .pt(px(2.))
                .border_t_1()
                .border_color(t.rule);
            for d in report.details.iter().take(4) {
                details = details.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px_1()
                        .text_size(px(t.text_micro))
                        .child(div().text_color(t.muted).child(d.label.clone()))
                        .child(div().text_color(t.dim).child(d.value.clone())),
                );
            }
            card = card.child(named("measure:details", details));
        }

        Some(named_div("measure:bar", card))
    }

    pub(super) fn viewport_menu_overlay(
        &self,
        t: &Tokens,
        viewport_size: gpui_kit::Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let menu = self.viewport_menu.as_ref()?;
        let ortho =
            self.session.view().camera().projection() == cadio_viewer::Projection::Orthographic;

        let mut rows: Vec<(&'static str, String, &'static str, Value)> = Vec::new();
        if menu.has_planar_face {
            rows.push((
                "viewport:menu:normal_to",
                "Normal to face".to_owned(),
                "view.normal_to",
                json!({}),
            ));
            rows.push((
                "viewport:menu:sketch",
                "Sketch on face".to_owned(),
                "sketch.begin",
                json!({ "on_face": true }),
            ));
            rows.push((
                "viewport:menu:measure",
                if self.measure_open {
                    "Hide measure".to_owned()
                } else {
                    "Measure".to_owned()
                },
                "ui.toggle_measure",
                json!({}),
            ));
            rows.push((
                "viewport:menu:section",
                if self.session.view().section().enabled {
                    "Disable section".to_owned()
                } else {
                    "Section plane".to_owned()
                },
                "view.section",
                json!({}),
            ));
            rows.push((
                "viewport:menu:fillet",
                "Fillet…".to_owned(),
                "ui.task",
                json!({ "command": "doc.fillet" }),
            ));
            if let Some(fid) = &menu.entity {
                rows.push((
                    "viewport:menu:hide",
                    "Hide body".to_owned(),
                    "doc.set_hidden",
                    json!({ "id": fid, "hidden": true }),
                ));
            }
        } else {
            rows.push((
                "viewport:menu:fit",
                "Fit view".to_owned(),
                "view.fit",
                json!({}),
            ));
            rows.push((
                "viewport:menu:projection",
                if ortho {
                    "Switch to Perspective".to_owned()
                } else {
                    "Switch to Orthographic".to_owned()
                },
                "view.projection",
                json!({}),
            ));
            rows.push((
                "viewport:menu:section",
                if self.session.view().section().enabled {
                    "Disable section".to_owned()
                } else {
                    "Section plane".to_owned()
                },
                "view.section",
                json!({}),
            ));
            rows.push((
                "viewport:menu:measure",
                if self.measure_open {
                    "Hide measure".to_owned()
                } else {
                    "Measure tool".to_owned()
                },
                "ui.toggle_measure",
                json!({}),
            ));
            rows.push((
                "viewport:menu:grid",
                if self.session.view().grid() {
                    "Hide grid".to_owned()
                } else {
                    "Show grid".to_owned()
                },
                "view.toggle_grid",
                json!({}),
            ));
        }

        let mut card = div()
            .flex()
            .flex_col()
            .w(px(176.))
            .p(px(t.card_padding / 2.))
            .rounded(px(t.radius_card))
            .bg(t.card)
            .border_1()
            .border_color(t.card_border)
            .shadow_md();

        for (idx, (name, label, command, params)) in rows.into_iter().enumerate() {
            let click_params = params.clone();
            card = card.child(named_command(
                name,
                command,
                params,
                div()
                    .id(("viewport-menu-row", idx))
                    .flex()
                    .items_center()
                    .h(px(t.row_height + 4.))
                    .px_2()
                    .rounded(px(t.radius_control))
                    .text_size(px(t.text_body))
                    .text_color(t.ink)
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.viewport_menu = None;
                        let _ = this.call(command, click_params.clone(), cx);
                        cx.notify();
                    }))
                    .child(label),
            ));
        }

        let win_w = f32::from(viewport_size.width);
        let win_h = f32::from(viewport_size.height);
        let max_left = (win_w - 188.0).max(8.0);
        let max_top = (win_h - 210.0).max(80.0);
        let left = menu.x.clamp(8.0, max_left);
        let top = menu.y.clamp(80.0, max_top);

        Some(named_div(
            "viewport:menu",
            div()
                .absolute()
                .top(px(top))
                .left(px(left))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .child(card),
        ))
    }
}

pub(super) fn paint_measure_leader(
    window: &mut gpui_kit::Window,
    anchor_a: Point<Pixels>,
    anchor_b: Point<Pixels>,
    accent: gpui_kit::Rgba,
    halo: gpui_kit::Rgba,
) {
    let mut halo_path = gpui_kit::PathBuilder::stroke(px(4.0));
    halo_path.move_to(anchor_a);
    halo_path.line_to(anchor_b);
    if let Ok(path) = halo_path.build() {
        window.paint_path(path, halo);
    }

    let mut line = gpui_kit::PathBuilder::stroke(px(2.0));
    line.move_to(anchor_a);
    line.line_to(anchor_b);
    if let Ok(path) = line.build() {
        window.paint_path(path, accent);
    }

    for pt in [anchor_a, anchor_b] {
        window.paint_quad(gpui_kit::fill(
            gpui_kit::Bounds {
                origin: gpui_kit::point(pt.x - px(3.0), pt.y - px(3.0)),
                size: gpui_kit::size(px(6.0), px(6.0)),
            },
            accent,
        ));
    }
}

//! Feature-tree browser card and feature context menu.

use gpui_kit::component::Sizable as _;
use gpui_kit::{
    Div, FontWeight, IntoElement, MouseButton, MouseDownEvent, Pixels, Point, Rgba, Stateful, div,
    prelude::*, px,
};
use serde_json::{Value, json};

use crate::handles::{named, named_command, named_div};
use crate::session::Feature;
use crate::theme::Tokens;

use super::{CadioIcon, Shell, card_header, feature_glyph, icon};

/// Floating context menu anchored to a feature row in the browser.
#[derive(Clone, Debug)]
pub(super) struct TreeMenu {
    pub feature_id: String,
    pub anchor_y: f32,
}

impl Shell {
    pub(super) fn browser(&self, t: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let mut tree = div().flex().flex_col().gap(px(2.));

        tree = tree.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .h(px(t.row_height + 6.))
                .px_1()
                .rounded(px(t.radius_control))
                .text_size(px(t.text_ui))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.ink)
                .child(icon(CadioIcon::FolderOpen).small().text_color(t.accent))
                .child(
                    div()
                        .min_w_0()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(self.session.name().to_owned()),
                ),
        );

        let count = self.session.features().len();
        tree = tree.child(named(
            "tree:bodies",
            div()
                .id("tree-group:bodies")
                .flex()
                .items_center()
                .gap_2()
                .h(px(t.row_height + 4.))
                .pl_3()
                .pr_1()
                .rounded(px(t.radius_control))
                .child(icon(CadioIcon::DisplayLayers).xsmall().text_color(t.muted))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(t.text_body))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.dim)
                        .child("Bodies"),
                )
                .child(
                    div()
                        .px_1()
                        .rounded(px(t.radius_chip))
                        .bg(t.chip)
                        .text_size(px(t.text_micro))
                        .text_color(t.chip_ink)
                        .child(count.to_string()),
                ),
        ));

        if count == 0 {
            tree = tree.child(
                div()
                    .pl_6()
                    .py_1()
                    .text_size(px(t.text_body))
                    .text_color(t.muted)
                    .child("No bodies yet — press b or click Add body"),
            );
        }

        let selection = self.session.view().selection();
        let computed = self.session.rollback();
        let mut feature_rail = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .ml_3()
            .pl_2()
            .border_l_1()
            .border_color(t.rule);

        for (index, feature) in self.session.features().iter().enumerate() {
            let id = feature.id.clone();
            let picked = selection
                .picks()
                .iter()
                .any(|pick| pick.entity.to_string() == feature.id);
            let preselected = selection
                .preselect()
                .is_some_and(|pick| pick.entity.to_string() == feature.id);
            let rolled_back = index >= computed;
            let dimmed = rolled_back || feature.suppressed || feature.hidden;
            let (background, ink) = if rolled_back {
                (t.card, t.muted)
            } else if dimmed {
                if picked {
                    (t.accent_soft, t.muted)
                } else if preselected {
                    (t.hover, t.muted)
                } else {
                    (t.card, t.muted)
                }
            } else if picked {
                (t.accent_soft, t.accent_ink)
            } else if preselected {
                (t.hover, t.ink)
            } else {
                (t.card, t.ink)
            };
            let chosen = feature.id.clone();
            let right_id = feature.id.clone();
            let vis_id = feature.id.clone();
            let is_hidden = feature.hidden;
            let row_icon = feature_glyph(feature);
            let icon_color = if picked && !dimmed {
                t.accent_ink
            } else if dimmed {
                t.muted
            } else {
                t.dim
            };
            let status_badge: Option<&'static str> = if rolled_back {
                Some("rolled back")
            } else if feature.suppressed {
                Some("suppressed")
            } else if feature.hidden {
                Some("hidden")
            } else {
                None
            };

            let mut row_node = div().flex().flex_col();
            row_node = row_node.child(named_command(
                format!("tree:feature:{}", feature.id),
                "select.entity",
                json!({ "entity": feature.id, "additive": false }),
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .h(px(t.row_height + 6.))
                    .pl_1()
                    .pr_1()
                    .rounded(px(t.radius_control))
                    .id(format!("tree-row:{}", feature.id))
                    .bg(background)
                    .text_size(px(t.text_ui))
                    .font_weight(if picked {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(ink)
                    .cursor_pointer()
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        this.preselect_row(&id, *hovered, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.open_tree_menu(&right_id, Some(event.position), cx);
                            cx.notify();
                        }),
                    )
                    .on_click(
                        cx.listener(move |this, event: &gpui_kit::ClickEvent, window, cx| {
                            this.tree_menu = None;
                            if !event.modifiers().shift
                                && this.detect_row_double_click(&chosen, event)
                            {
                                this.activate_feature_edit(&chosen, window, cx);
                            } else {
                                let additive = event.modifiers().shift;
                                let _ = this.call(
                                    "select.entity",
                                    json!({ "entity": chosen.clone(), "additive": additive }),
                                    cx,
                                );
                            }
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .child(
                                div()
                                    .w(px(2.))
                                    .h(px(14.))
                                    .flex_none()
                                    .rounded_full()
                                    .bg(if picked { t.accent } else { background }),
                            )
                            .child(icon(row_icon).xsmall().text_color(icon_color))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(feature.name.clone()),
                            )
                            .children(status_badge.map(|badge| {
                                div()
                                    .flex_none()
                                    .px_1()
                                    .rounded(px(t.radius_chip))
                                    .bg(t.chip)
                                    .text_size(px(t.text_micro))
                                    .text_color(t.muted)
                                    .child(badge)
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .flex_none()
                            .child(
                                div()
                                    .px_1()
                                    .rounded(px(t.radius_chip))
                                    .bg(t.chip)
                                    .text_size(px(t.text_micro))
                                    .text_color(t.chip_ink)
                                    .child(feature.id.clone()),
                            )
                            .child(named_command(
                                format!("tree:vis:{}", feature.id),
                                "doc.set_hidden",
                                json!({ "id": feature.id, "hidden": !is_hidden }),
                                div()
                                    .id(format!("tree-vis:{}", feature.id))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(18.))
                                    .rounded(px(t.radius_chip))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(t.hover))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        let _ = this.call(
                                            "doc.set_hidden",
                                            json!({ "id": vis_id.clone(), "hidden": !is_hidden }),
                                            cx,
                                        );
                                        cx.notify();
                                    }))
                                    .child(
                                        icon(if is_hidden {
                                            CadioIcon::EyeOff
                                        } else {
                                            CadioIcon::Eye
                                        })
                                        .xsmall()
                                        .text_color(if is_hidden { t.muted } else { t.dim }),
                                    ),
                            )),
                    ),
            ));

            let mut detail_label = feature_kind_label(feature).to_owned();
            if feature.placement != crate::session::Placement::default() {
                let at = &feature.placement;
                detail_label.push_str(&format!(" · ({:.0}, {:.0}, {:.0})", at.x, at.y, at.z));
                for angle in [at.spin, at.tilt, at.roll] {
                    if angle != 0.0 {
                        detail_label.push_str(&format!(" · {angle:.0}°"));
                    }
                }
            }
            let detail_id = feature.id.clone();
            row_node = row_node.child(
                div()
                    .ml_3()
                    .pl_2()
                    .border_l_1()
                    .border_color(t.rule)
                    .child(named_command(
                        format!("tree:detail:{}", feature.id),
                        "select.entity",
                        json!({ "entity": feature.id, "additive": false }),
                        div()
                            .flex()
                            .items_center()
                            .h(px(t.row_height - 2.))
                            .px_1()
                            .rounded(px(t.radius_control))
                            .id(format!("tree-detail:{}", feature.id))
                            .text_size(px(t.text_micro))
                            .text_color(t.muted)
                            .cursor_pointer()
                            .hover(|style| style.bg(t.hover))
                            .on_click(cx.listener(
                                move |this, event: &gpui_kit::ClickEvent, _, cx| {
                                    let additive = event.modifiers().shift;
                                    let _ = this.call(
                                    "select.entity",
                                    json!({ "entity": detail_id.clone(), "additive": additive }),
                                    cx,
                                );
                                    cx.notify();
                                },
                            ))
                            .child(
                                div()
                                    .min_w_0()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(detail_label),
                            ),
                    )),
            );

            feature_rail = feature_rail.child(row_node);
        }

        if count > 0 {
            tree = tree.child(feature_rail);
        }

        // The two groups that only appear for documents that state them are built in their own
        // functions: the browser is one deep frame in every frame the shell paints, and a group's
        // locals belong to the group, not to every document that has neither links nor sheets.
        tree = tree.children(self.linked_parts_group(t, cx));
        tree = tree.children(self.drawings_group(t, cx));

        let mates = self.session.mates();
        if !mates.is_empty() {
            tree = tree.child(named(
                "tree:mates",
                div()
                    .id("tree-group:mates")
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(t.row_height + 4.))
                    .pl_3()
                    .pr_1()
                    .rounded(px(t.radius_control))
                    .child(icon(CadioIcon::FitTolerance).xsmall().text_color(t.muted))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(t.text_body))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.dim)
                            .child("Mates"),
                    )
                    .child(
                        div()
                            .px_1()
                            .rounded(px(t.radius_chip))
                            .bg(t.chip)
                            .text_size(px(t.text_micro))
                            .text_color(t.chip_ink)
                            .child(mates.len().to_string()),
                    ),
            ));
            let mut mate_rail = div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .ml_3()
                .pl_2()
                .border_l_1()
                .border_color(t.rule);
            for mate in mates {
                let child_entity = mate.child.entity.clone();
                let kind_label = mate.kind.name();
                mate_rail = mate_rail.child(named_command(
                    format!("tree:mate:{}", mate.id),
                    "select.entity",
                    json!({ "entity": child_entity, "additive": false }),
                    div()
                        .id(format!("tree-mate:{}", mate.id))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .h(px(t.row_height + 2.))
                        .px_1()
                        .rounded(px(t.radius_control))
                        .bg(t.card)
                        .text_size(px(t.text_micro))
                        .text_color(t.ink)
                        .cursor_pointer()
                        .hover(|style| style.bg(t.hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let _ = this.call(
                                "select.entity",
                                json!({ "entity": child_entity.clone(), "additive": false }),
                                cx,
                            );
                            cx.notify();
                        }))
                        .child(
                            div()
                                .min_w_0()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(format!("{} · {kind_label}", mate.id)),
                        )
                        .child(
                            div()
                                .flex_none()
                                .px_1()
                                .rounded(px(t.radius_chip))
                                .bg(t.chip)
                                .text_color(t.dim)
                                .child(mate.child.entity.clone()),
                        ),
                ));
            }
            tree = tree.child(mate_rail);
        }

        named_div(
            "card:browser",
            div()
                .flex()
                .flex_col()
                .w(px(self.browser_width))
                .h_full()
                .bg(t.card)
                .overflow_hidden()
                .child(
                    card_header(t)
                        .child(icon(CadioIcon::FolderOpen).xsmall())
                        .child("Browser")
                        .child(div().flex_1())
                        .child(
                            div()
                                .px_1()
                                .rounded(px(t.radius_chip))
                                .bg(t.chip)
                                .text_size(px(t.text_caption))
                                .text_color(t.chip_ink)
                                .child({
                                    let n = self.session.features().len();
                                    format!("{n} {}", if n == 1 { "body" } else { "bodies" })
                                }),
                        ),
                )
                .child(
                    div()
                        .id("browser-body")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .p_1()
                        .px(px(t.card_padding))
                        .child(tree),
                ),
        )
    }

    /// The external parts this document links, each with the file it reads and whether that file
    /// changed since it was read. One press reloads every link whose file changed.
    fn linked_parts_group(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<Div> {
        let links = self.session.linked_components();
        if links.is_empty() {
            return None;
        }
        let mut tree = div();
        tree = tree.child(named(
            "tree:links",
            div()
                .id("tree-group:links")
                .flex()
                .items_center()
                .gap_2()
                .h(px(t.row_height + 4.))
                .pl_3()
                .pr_1()
                .rounded(px(t.radius_control))
                .child(
                    icon(CadioIcon::ComponentInstance)
                        .xsmall()
                        .text_color(t.muted),
                )
                .child(
                    div()
                        .flex_1()
                        .text_size(px(t.text_body))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.dim)
                        .child("Linked parts"),
                )
                .child(named_command(
                    "tree:links:reload",
                    "doc.reload_links",
                    json!({}),
                    div()
                        .id("tree-links-reload")
                        .flex_none()
                        .px_1()
                        .rounded(px(t.radius_chip))
                        .bg(t.chip)
                        .text_size(px(t.text_micro))
                        .text_color(t.accent_ink)
                        .cursor_pointer()
                        .hover(|style| style.bg(t.hover))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let _ = this.call("doc.reload_links", json!({}), cx);
                            cx.notify();
                        }))
                        .child("Reload"),
                ))
                .child(
                    div()
                        .px_1()
                        .rounded(px(t.radius_chip))
                        .bg(t.chip)
                        .text_size(px(t.text_micro))
                        .text_color(t.chip_ink)
                        .child(links.len().to_string()),
                ),
        ));
        let mut rail = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .ml_3()
            .pl_2()
            .border_l_1()
            .border_color(t.rule);
        for link in &links {
            let definition = link.definition.clone();
            rail = rail.child(named_command(
                format!("tree:link:{}", link.definition),
                "doc.reload_links",
                json!({ "definition": link.definition }),
                div()
                    .id(format!("tree-link:{}", link.definition))
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .px_1()
                    .py_1()
                    .rounded(px(t.radius_control))
                    .bg(t.card)
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.call(
                            "doc.reload_links",
                            json!({ "definition": definition.clone() }),
                            cx,
                        );
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                icon(CadioIcon::ComponentInstance)
                                    .xsmall()
                                    .text_color(t.dim),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(t.text_ui))
                                    .text_color(t.ink)
                                    .child(link.definition.clone()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .px_1()
                                    .rounded(px(t.radius_chip))
                                    .bg(t.chip)
                                    .text_size(px(t.text_micro))
                                    .text_color(if link.changed { t.warning } else { t.muted })
                                    .child(if link.changed { "changed" } else { "current" }),
                            ),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(t.text_micro))
                            .text_color(t.muted)
                            .child(format!(
                                "{} · {} {}",
                                link.path,
                                link.quantity,
                                if link.quantity == 1 { "part" } else { "parts" }
                            )),
                    ),
            ));
        }
        Some(tree.child(rail))
    }

    /// The production drawing sheets this document states: each sheet, the views on it, and the
    /// dimension counts that make an empty sheet and a finished one distinguishable at a glance.
    fn drawings_group(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<Div> {
        if !self.session.has_drawing_sheets() {
            return None;
        }
        let mut tree = div();
        {
            let sheets = self.session.drawing_sheets();
            tree = tree.child(named(
                "tree:sheets",
                div()
                    .id("tree-group:sheets")
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(t.row_height + 4.))
                    .pl_3()
                    .pr_1()
                    .rounded(px(t.radius_control))
                    .child(
                        icon(CadioIcon::InspectDocument)
                            .xsmall()
                            .text_color(t.muted),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(t.text_body))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.dim)
                            .child("Drawings"),
                    )
                    .child(
                        div()
                            .px_1()
                            .rounded(px(t.radius_chip))
                            .bg(t.chip)
                            .text_size(px(t.text_micro))
                            .text_color(t.chip_ink)
                            .child(sheets.len().to_string()),
                    ),
            ));
            let mut sheet_rail = div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .ml_3()
                .pl_2()
                .border_l_1()
                .border_color(t.rule);
            for (name, sheet) in sheets {
                let open_name = name.clone();
                let mut row = div()
                    .id(format!("tree-sheet:{name}"))
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .px_1()
                    .py_1()
                    .rounded(px(t.radius_control))
                    .bg(if self.drawing_view_state.sheet() == Some(name.as_str()) {
                        t.accent_soft
                    } else {
                        t.card
                    })
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.call(
                            "ui.drawing_view",
                            json!({ "open": true, "sheet": open_name.clone() }),
                            cx,
                        );
                        cx.notify();
                    }));
                row = row.child(named_command(
                    format!("tree:sheet:{name}"),
                    "ui.drawing_view",
                    json!({ "open": true, "sheet": name.clone() }),
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(t.text_ui))
                                .text_color(t.ink)
                                .child(name.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .px_1()
                                .rounded(px(t.radius_chip))
                                .bg(t.chip)
                                .text_size(px(t.text_micro))
                                .text_color(t.muted)
                                .child(format!(
                                    "{:.0}x{:.0} mm",
                                    sheet.size_mm()[0],
                                    sheet.size_mm()[1]
                                )),
                        ),
                ));
                if !sheet.views.is_empty() {
                    let mut view_rail = div()
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .ml_2()
                        .pl_1()
                        .border_l_1()
                        .border_color(t.rule);
                    for (view, spec) in &sheet.views {
                        let annotations = sheet.annotations_of(view).len();
                        view_rail = view_rail.child(named(
                            format!("tree:sheet:{}:view:{}", name, view),
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .h(px(t.row_height - 2.))
                                .px_1()
                                .rounded(px(t.radius_control))
                                .text_size(px(t.text_micro))
                                .text_color(t.muted)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(format!(
                                            "{} · {}",
                                            spec.label(),
                                            view_kind_label(spec)
                                        )),
                                )
                                .children((annotations > 0).then(|| {
                                    div()
                                        .flex_none()
                                        .px_1()
                                        .rounded(px(t.radius_chip))
                                        .bg(t.chip)
                                        .text_color(t.chip_ink)
                                        .child(format!("{annotations} dim"))
                                })),
                        ));
                    }
                    row = row.child(view_rail);
                }
                sheet_rail = sheet_rail.child(row);
            }
            Some(tree.child(sheet_rail))
        }
    }
    fn open_tree_menu(
        &mut self,
        id: &str,
        position: Option<Point<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        if self.call("ui.tree_menu", json!({ "id": id }), cx).is_ok()
            && let (Some(pos), Some(menu)) = (position, self.tree_menu.as_mut())
        {
            menu.anchor_y = f32::from(pos.y);
        }
    }

    pub(super) fn tree_menu_overlay(
        &self,
        t: &Tokens,
        window_height: f32,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let menu = self.tree_menu.as_ref()?;
        let (pos, feature) = self
            .session
            .features()
            .iter()
            .enumerate()
            .find(|(_, feature)| feature.id == menu.feature_id)?;
        let computed = self.session.rollback();
        let (rollback_index, rollback_label) = if pos < computed {
            (pos, "Rollback here")
        } else {
            (pos + 1, "Roll forward here")
        };
        let fid = feature.id.clone();
        let is_profile = feature
            .recipe
            .as_ref()
            .is_some_and(|recipe| recipe.command == cadio_model::commands::CREATE_PROFILE);
        let is_isolated = self.session.view().isolated() == Some(fid.as_str());
        let mut rows: Vec<(&'static str, &'static str, &'static str, Value, Rgba)> = Vec::new();
        if is_profile {
            rows.push((
                "tree:menu:edit",
                "Edit Sketch…",
                "sketch.edit",
                json!({ "id": fid }),
                t.accent_ink,
            ));
        }
        rows.push((
            "tree:menu:isolate",
            if is_isolated {
                "Exit Isolate"
            } else {
                "Isolate"
            },
            if is_isolated {
                "ui.unisolate"
            } else {
                "ui.isolate"
            },
            if is_isolated {
                json!({})
            } else {
                json!({ "id": fid })
            },
            t.ink,
        ));
        rows.push((
            "tree:menu:zoom",
            "Zoom to Feature",
            "view.zoom_feature",
            json!({ "id": fid }),
            t.ink,
        ));
        rows.extend([
            (
                "tree:menu:visibility",
                if feature.hidden { "Show" } else { "Hide" },
                "doc.set_hidden",
                json!({ "id": fid, "hidden": !feature.hidden }),
                t.ink,
            ),
            (
                "tree:menu:suppress",
                if feature.suppressed {
                    "Unsuppress"
                } else {
                    "Suppress"
                },
                "doc.set_suppressed",
                json!({ "id": fid, "suppressed": !feature.suppressed }),
                t.ink,
            ),
            (
                "tree:menu:rollback",
                rollback_label,
                "doc.rollback",
                json!({ "index": rollback_index }),
                t.ink,
            ),
            (
                "tree:menu:rename",
                "Rename…",
                "ui.task",
                json!({
                    "command": "doc.rename_feature",
                    "params": { "id": fid, "name": feature.name },
                }),
                t.ink,
            ),
            (
                "tree:menu:delete",
                "Delete",
                "doc.delete_feature",
                json!({ "id": fid }),
                t.warning,
            ),
        ]);

        let mut card = div()
            .flex()
            .flex_col()
            .w(px(164.))
            .p(px(t.card_padding / 2.))
            .rounded(px(t.radius_card))
            .bg(t.card)
            .border_1()
            .border_color(t.card_border)
            .shadow_md();

        for (idx, (name, label, command, params, color)) in rows.into_iter().enumerate() {
            let click_params = params.clone();
            card = card.child(named_command(
                name,
                command,
                params,
                div()
                    .id(("tree-menu-row", idx))
                    .flex()
                    .items_center()
                    .h(px(t.row_height + 4.))
                    .px_2()
                    .rounded(px(t.radius_control))
                    .text_size(px(t.text_body))
                    .text_color(color)
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tree_menu = None;
                        let _ = this.call(command, click_params.clone(), cx);
                        cx.notify();
                    }))
                    .child(label),
            ));
        }

        let max_top = (window_height - 230.0).max(80.0);
        let menu_top = menu.anchor_y.clamp(80.0, max_top);
        Some(named_div(
            "tree:menu",
            div()
                .absolute()
                .top(px(menu_top))
                .left(px(self.browser_width + t.gap))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .child(card),
        ))
    }
}

fn view_kind_label(spec: &cadio_model::drawing::DrawingViewSpec) -> &'static str {
    use cadio_model::drawing::DrawingViewSpec;
    match spec {
        DrawingViewSpec::Orthographic { .. } => "ortho",
        DrawingViewSpec::Isometric { .. } => "iso",
        DrawingViewSpec::Section { .. } => "section",
        DrawingViewSpec::Detail { .. } => "detail",
        DrawingViewSpec::Auxiliary { .. } => "auxiliary",
    }
}

fn feature_kind_label(feature: &Feature) -> &'static str {
    match feature
        .recipe
        .as_ref()
        .map(|recipe| recipe.command.as_str())
    {
        Some("doc.create_body") => "Box",
        Some("doc.create_cylinder") => "Cylinder",
        Some("doc.create_slot") => "Slot",
        Some(cadio_model::commands::CREATE_PROFILE) => "Profile",
        Some("doc.revolve") => "Revolve",
        Some(cadio_model::commands::SWEEP) => "Sweep",
        Some(cadio_model::commands::LOFT) => "Loft",
        Some(cadio_model::commands::DATUM_PLANE) => "Datum Plane",
        Some(cadio_model::commands::DATUM_AXIS) => "Datum Axis",
        Some("doc.cut_hole") => "Hole",
        Some("doc.union_rod") => "Rod",
        Some("doc.fillet" | "doc.fillet_four" | "doc.fillet_top") => "Fillet",
        Some(cadio_model::commands::FILLET_VARIABLE) => "Var Fillet",
        Some(cadio_model::commands::CHAMFER) => "Chamfer",
        Some(cadio_model::commands::DRAFT) => "Draft",
        Some("doc.shell") => "Shell",
        Some("doc.cut") => "Cut",
        Some(
            "doc.boolean"
            | "doc.combine"
            | "doc.combine_union"
            | "doc.combine_removal"
            | "doc.combine_intersection"
            | "doc.union"
            | "doc.subtract"
            | "doc.intersect",
        ) => "Boolean",
        Some("doc.occurrence") => "Instance",
        Some(_) => "Built",
        None => "Fixture body",
    }
}

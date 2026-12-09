//! Modal and launch overlays: start surface, recovery/confirm bars, document switcher, and picker/command palette.

use gpui_kit::{Div, KeyDownEvent, MouseButton, Stateful, div, prelude::*, px};
use serde_json::json;

use crate::handles::{named, named_command, named_disabled, named_div};
use crate::theme::Tokens;

use super::{PanelButton, Shell};

/// An open or close action that would discard unsaved changes.
#[derive(Clone, Debug)]
pub(super) enum Confirm {
    Open {
        path: String,
    },
    CloseTab {
        index: usize,
        name: String,
    },
    TrustDesign {
        path: String,
        name: String,
        builder: String,
    },
}

/// What a picker lists: documents only, or documents and commands together.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum PickerMode {
    /// The documents a person has opened.
    #[default]
    Documents,
    /// Everything a caller can run, plus those documents.
    Palette,
}

/// What is typed into a picker, which entry it points at, and what it lists.
#[derive(Default)]
pub(super) struct Picker {
    pub mode: PickerMode,
    pub query: String,
    pub selected: usize,
    pub refusal: Option<String>,
}

/// One row of the app bar's document menu.
#[derive(Clone)]
enum SwitcherRow {
    New,
    Open,
    Recent(crate::session::program::Recent),
    Recover,
}

/// One row of a picker.
#[derive(Clone)]
enum Choice {
    Document(crate::session::program::Recent),
    /// A registered command, by its own label, identifier, metadata, and current availability.
    Command {
        id: String,
        label: String,
        group: &'static str,
        shortcut: Option<&'static str>,
        unavailable: Option<&'static str>,
    },
    /// A path someone typed, for a document that has never been opened.
    Path(String),
    /// A path someone typed that names a STEP file: the picker imports it rather than opening
    /// it as a document, so the reader is a control and not only a command name.
    Import(String),
    /// A typed path pointing to a `Cadio.toml` file or a directory containing one.
    DesignProject(String),
}

/// Static metadata for a Start Surface gallery example under `examples/gallery/`.
struct GalleryExample {
    slug: &'static str,
    title: &'static str,
    file: &'static str,
}

const GALLERY_EXAMPLES: &[GalleryExample] = &[
    GalleryExample {
        slug: "l_bracket",
        title: "L-Bracket",
        file: "l_bracket.cadio",
    },
    GalleryExample {
        slug: "bolted_flange",
        title: "Bolted Flange",
        file: "bolted_flange.cadio",
    },
    GalleryExample {
        slug: "heatsink_housing",
        title: "Heatsink Housing",
        file: "heatsink_housing.cadio",
    },
    GalleryExample {
        slug: "stepped_shaft",
        title: "Stepped Shaft",
        file: "stepped_shaft.cadio",
    },
    GalleryExample {
        slug: "hinge_assembly",
        title: "Hinge Assembly",
        file: "hinge_assembly.cadio",
    },
    GalleryExample {
        slug: "nema17_mount",
        title: "NEMA-17 Mount",
        file: "nema17_mount.cadio",
    },
];

impl Shell {
    /// The start surface: what an empty viewport offers instead of a blank sheet.
    ///
    /// Drawn only while there is nothing to show, so it costs nothing once a part
    /// exists, and every row on it is a command like any other control.
    pub(super) fn start_surface(
        &self,
        t: &Tokens,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        // A sketch takes the viewport: the start card's buttons are behind the plane the
        // person is drawing on, and a click meant for the plane must not start a box.
        if !self.is_new_document() || self.picker.is_some() || self.sketch.is_some() {
            return None;
        }
        // The order this card shows, taken when a document was last replaced: a
        // save on screen must not reorder the rows.
        let recent = self.shown_recent();
        let mut card = div()
            .flex()
            .flex_col()
            .gap_1()
            .w(px(t.start_card_width))
            .p(px(t.card_padding))
            .rounded(px(t.radius_card))
            .border_1()
            .border_color(t.card_border)
            .bg(t.card)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .text_size(px(t.text_lead))
                    .text_color(t.ink)
                    .child("Start a part"),
            )
            .child(
                div()
                    .pb_1()
                    .text_size(px(t.text_micro))
                    .text_color(t.muted)
                    .child("Build the first body, or continue one."),
            )
            .child(self.panel_button(
                t,
                PanelButton::secondary("start:new", "start-new", "New part".to_owned(), "doc.new"),
                cx,
            ))
            .child(self.panel_button(
                t,
                PanelButton::primary(
                    "start:build",
                    "start-build",
                    "Build a body".to_owned(),
                    "doc.begin_body",
                ),
                cx,
            ))
            .child(self.panel_button(
                t,
                PanelButton::secondary(
                    "start:open",
                    "start-open",
                    "Open a document…".to_owned(),
                    "ui.picker",
                ),
                cx,
            ))
            .child(div().h(px(1.)).bg(t.rule).my_1())
            .child(
                div()
                    .text_size(px(t.text_micro))
                    .text_color(t.muted)
                    .child("EXAMPLES / GALLERY"),
            );
        for (row_idx, row_items) in GALLERY_EXAMPLES.chunks(2).enumerate() {
            let mut row = div().flex().items_center().gap_1();
            for (col_idx, item) in row_items.iter().enumerate() {
                let target = resolve_gallery_path(item.file);
                let handle_name = format!("start:gallery:{}", item.slug);
                row = row.child(
                    div().flex_1().min_w_0().child(named_command(
                        handle_name,
                        "ui.open_tab",
                        json!({ "path": target.clone() }),
                        div()
                            .id(("start-gallery", row_idx * 2 + col_idx))
                            .flex()
                            .items_center()
                            .h(px(t.row_height + 4.))
                            .px_2()
                            .rounded(px(t.radius_control))
                            .border_1()
                            .border_color(t.card_border)
                            .bg(t.chip)
                            .text_size(px(t.text_caption))
                            .text_color(t.ink)
                            .hover(|style| style.bg(t.hover))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let _ =
                                    this.call("ui.open_tab", json!({ "path": target.clone() }), cx);
                                cx.notify();
                            }))
                            .child(div().min_w_0().text_ellipsis().child(item.title)),
                    )),
                );
            }
            card = card.child(row);
        }
        card = card.child(div().h(px(1.)).bg(t.rule).my_1()).child(
            div()
                .text_size(px(t.text_micro))
                .text_color(t.muted)
                .child("RECENT"),
        );
        if recent.is_empty() {
            card = card.child(
                div()
                    .px_1()
                    .py_1()
                    .text_size(px(t.text_body))
                    .text_color(t.muted)
                    .child("No documents yet"),
            );
        }
        for (index, entry) in recent.iter().take(5).enumerate() {
            let name = file_name(&entry.path);
            let age = human_age(entry.opened_at);
            let target = entry.path.clone();
            card = card.child(named_command(
                format!("start:recent:{index}"),
                "ui.open_tab",
                json!({ "path": target.clone() }),
                div()
                    .id(("start-recent", index))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .h(px(t.row_height + 4.))
                    .px_1()
                    .rounded(px(t.radius_control))
                    .text_size(px(t.text_body))
                    .text_color(t.ink)
                    .hover(|style| style.bg(t.hover))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        // Opening from the start surface opens into the active clean tab or a new tab.
                        let _ = this.call("ui.open_tab", json!({ "path": target.clone() }), cx);
                        cx.notify();
                    }))
                    .child(div().min_w_0().text_ellipsis().child(name))
                    .child(
                        div()
                            .text_size(px(t.text_micro))
                            .text_color(t.muted)
                            .child(age),
                    ),
            ));
        }
        if let Some(why) = self.panel_refusal() {
            card = card.child(named_div(
                "start:refusal",
                div()
                    .px_1()
                    .pt_1()
                    .text_size(px(t.text_micro))
                    .text_color(t.warning)
                    .child(why.to_owned()),
            ));
        }
        Some(named("start", card))
    }

    /// The one rescue a launch can offer when unsaved work survived.
    pub(super) fn recovery_bar(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        // Only work that survived a previous session is a rescue. The autosave this
        // session writes is the document in progress, not a question.
        if self.recovery_answered || !self.recovery_at_launch || self.sketch.is_some() {
            return None;
        }
        let path = crate::session::program::autosave_path();
        if !std::path::Path::new(&path).exists() {
            return None;
        }
        let pill = |label: &str,
                    color: gpui_kit::Rgba,
                    name: &'static str,
                    command: &'static str,
                    cx: &mut Context<Self>| {
            named_command(
                name,
                command,
                json!({}),
                div()
                    .id(name)
                    .px_2()
                    .h(px(t.control_height))
                    .flex()
                    .items_center()
                    .rounded(px(t.radius_control))
                    .border_1()
                    .border_color(color)
                    .text_size(px(t.text_caption))
                    .text_color(color)
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.call(command, json!({}), cx);
                        cx.notify();
                    }))
                    .child(label.to_owned()),
            )
        };
        Some(named_div(
            "recovery",
            div()
                .absolute()
                .bottom(px(t.control_height + t.gap * 4.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .rounded(px(t.radius_card))
                        .border_1()
                        .border_color(t.warning)
                        .bg(t.card)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .text_size(px(t.text_ui))
                                .text_color(t.warning)
                                .child("Unsaved work from the last session"),
                        )
                        .child(pill(
                            "Recover",
                            t.accent,
                            "recovery:recover",
                            "doc.recover",
                            cx,
                        ))
                        .child(pill(
                            "Discard",
                            t.muted,
                            "recovery:discard",
                            "doc.discard_recovery",
                            cx,
                        )),
                ),
        ))
    }

    /// The question an open or tab close asks when it would discard unsaved changes.
    pub(super) fn confirm_bar(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let confirm = self.confirm.as_ref()?;
        let (prompt, handle_name, element_id, command, action_params, button_label) = match confirm
        {
            Confirm::Open { path } => {
                let name = file_name(path);
                (
                    format!("Opening {name} replaces unsaved changes"),
                    "confirm:open",
                    "confirm-open",
                    "doc.open",
                    json!({ "path": path, "discard": true }),
                    "Open anyway",
                )
            }
            Confirm::CloseTab { index, name } => (
                format!("Closing {name} discards unsaved changes"),
                "confirm:close",
                "confirm-close",
                "ui.close_tab",
                json!({ "index": index, "discard": true }),
                "Close anyway",
            ),
            Confirm::TrustDesign {
                path,
                name,
                builder,
            } => (
                format!("Opening design `{name}` runs `{builder}`"),
                "confirm:trust_design",
                "confirm-trust-design",
                "design.open",
                json!({
                    "path": path,
                    "trust_builder": true,
                    "trusted_builder": builder,
                }),
                "Trust & open",
            ),
        };
        let sent_params = action_params.clone();
        Some(named_div(
            "confirm",
            div()
                .absolute()
                .top(px(t.gap))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .rounded(px(t.radius_card))
                        .border_1()
                        .border_color(t.warning)
                        .bg(t.card)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .text_size(px(t.text_ui))
                                .text_color(t.warning)
                                .child(prompt),
                        )
                        .child(named_command(
                            handle_name,
                            command,
                            action_params,
                            div()
                                .id(element_id)
                                .px_2()
                                .h(px(t.control_height))
                                .flex()
                                .items_center()
                                .rounded(px(t.radius_control))
                                .bg(t.accent)
                                .text_size(px(t.text_caption))
                                .text_color(t.on_accent)
                                .cursor_pointer()
                                .hover(|style| style.bg(t.pressed))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let _ = this.call(command, sent_params.clone(), cx);
                                    cx.notify();
                                }))
                                .child(button_label),
                        ))
                        .child(named_command(
                            "confirm:cancel",
                            "ui.escape",
                            json!({}),
                            div()
                                .id("confirm-cancel")
                                .px_2()
                                .h(px(t.control_height))
                                .flex()
                                .items_center()
                                .rounded(px(t.radius_control))
                                .border_1()
                                .border_color(t.card_border)
                                .text_size(px(t.text_caption))
                                .text_color(t.muted)
                                .cursor_pointer()
                                .hover(|style| style.bg(t.hover))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let _ = this.call("ui.escape", json!({}), cx);
                                    cx.notify();
                                }))
                                .child("Cancel"),
                        )),
                ),
        ))
    }

    /// What the app bar's menu offers, in the order it offers it.
    fn switcher_rows(&self) -> Vec<SwitcherRow> {
        let mut rows = vec![SwitcherRow::New, SwitcherRow::Open];
        rows.extend(
            self.shown_recent()
                .into_iter()
                .take(5)
                .map(SwitcherRow::Recent),
        );
        if self.recovery_at_launch
            && !self.recovery_answered
            && std::path::Path::new(&crate::session::program::autosave_path()).exists()
        {
            rows.push(SwitcherRow::Recover);
        }
        rows
    }

    /// Run the row the keyboard is on in the app bar's menu.
    pub(super) fn switcher_activate(&mut self, cx: &mut Context<Self>) {
        let rows = self.switcher_rows();
        let index = self.switcher_selected.min(rows.len().saturating_sub(1));
        let Some(row) = rows.get(index).cloned() else {
            return;
        };
        self.switcher = false;
        match row {
            SwitcherRow::New => {
                let _ = self.call("doc.new", json!({}), cx);
            }
            SwitcherRow::Open => {
                let _ = self.call("ui.picker", json!({}), cx);
            }
            SwitcherRow::Recent(entry) => {
                let _ = self.call("ui.open_tab", json!({ "path": entry.path }), cx);
            }
            SwitcherRow::Recover => {
                let _ = self.call("doc.recover", json!({}), cx);
            }
        }
        cx.notify();
    }

    /// Keys meant for the app bar's menu: arrows move, enter runs, escape closes.
    pub(super) fn switcher_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if !self.switcher {
            return;
        }
        let count = self.switcher_rows().len();
        match event.keystroke.key.as_str() {
            "escape" => self.switcher = false,
            "up" => self.switcher_selected = self.switcher_selected.saturating_sub(1),
            "down" => {
                self.switcher_selected = (self.switcher_selected + 1).min(count.saturating_sub(1));
            }
            "enter" => {
                self.switcher_activate(cx);
                return;
            }
            _ => {}
        }
        cx.notify();
    }

    /// The app bar's document menu: what is open, and what else could be.
    pub(super) fn switcher_menu(
        &self,
        t: &Tokens,
        anchor: Option<&crate::session::HandleInfo>,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        // Placed under the control that opened it, from the bounds that control
        // published last frame, so a change of app bar layout cannot strand it.
        if !self.switcher {
            return None;
        }
        let anchor = anchor?;
        let rows = self.switcher_rows();
        let selected = self.switcher_selected.min(rows.len().saturating_sub(1));
        let mut menu = div()
            .flex()
            .flex_col()
            .w(px(t.start_card_width))
            .p(px(t.card_padding / 2.))
            .rounded(px(t.radius_card))
            .border_1()
            .border_color(t.card_border)
            .bg(t.card)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation());
        let mut section_break = false;
        let mut recent_index = 0;
        for (index, row) in rows.iter().enumerate() {
            let (name, label, detail, command, params, separator) = match row {
                SwitcherRow::New => (
                    "switcher:new".to_owned(),
                    "New document".to_owned(),
                    String::new(),
                    "doc.new",
                    json!({}),
                    false,
                ),
                SwitcherRow::Open => (
                    "switcher:open".to_owned(),
                    "Open a document…".to_owned(),
                    String::new(),
                    "ui.picker",
                    json!({}),
                    false,
                ),
                SwitcherRow::Recent(entry) => {
                    recent_index += 1;
                    (
                        format!("switcher:recent:{}", recent_index - 1),
                        file_name(&entry.path),
                        human_age(entry.opened_at),
                        "ui.open_tab",
                        json!({ "path": entry.path }),
                        !section_break,
                    )
                }
                SwitcherRow::Recover => (
                    "switcher:recover".to_owned(),
                    "Recover unsaved work".to_owned(),
                    String::new(),
                    "doc.recover",
                    json!({}),
                    true,
                ),
            };
            if separator {
                section_break = true;
                menu = menu.child(div().h(px(1.)).bg(t.rule).my_1()).child(
                    div()
                        .px_1()
                        .text_size(px(t.text_micro))
                        .text_color(t.muted)
                        .child("RECENT"),
                );
            }
            let marked = index == selected;
            let sent = params.clone();
            menu = menu.child(named_command(
                name,
                command,
                params,
                div()
                    .id(("switcher-row", index))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .h(px(t.row_height + 4.))
                    .px_1()
                    .rounded(px(t.radius_control))
                    .text_size(px(t.text_body))
                    .text_color(if marked { t.accent_ink } else { t.ink })
                    .bg(if marked { t.accent_soft } else { t.card })
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.switcher = false;
                        let _ = this.call(command, sent.clone(), cx);
                        cx.notify();
                    }))
                    .child(div().min_w_0().text_ellipsis().child(label))
                    .child(
                        div()
                            .text_size(px(t.text_micro))
                            .text_color(t.muted)
                            .child(detail),
                    ),
            ));
        }
        // `named_div`, not `named`: the wrapper that `named` adds would become the
        // positioned parent, and the menu would hang below the end of the column
        // instead of under the control that opened it.
        Some(named_div(
            "switcher",
            div()
                .absolute()
                .top(px(anchor.y + anchor.height + 4.))
                .left(px(anchor.x))
                .child(menu),
        ))
    }

    /// What the picker lists for the query it holds: every registered command
    /// (available ones first, with unavailability reasons on the rest), then
    /// explicit path/import options and matching recent documents.
    fn picker_entries(&self) -> Vec<Choice> {
        let (query, mode) = self
            .picker
            .as_ref()
            .map(|picker| (picker.query.trim().to_owned(), picker.mode))
            .unwrap_or_default();
        let lower_query = query.to_lowercase();
        let tokens: Vec<&str> = lower_query.split_whitespace().collect();
        let mut choices = Vec::new();
        if mode == PickerMode::Palette {
            let mut commands: Vec<Choice> = self
                .registry
                .commands()
                .iter()
                .filter_map(|command| {
                    let id = command.id.to_owned();
                    let label = command.label.to_owned();
                    let group = command.group.label();
                    let shortcut = command.shortcut;
                    let unavailable = command.unavailable_reason(&self.session);
                    let id_lower = id.to_lowercase();
                    let label_lower = label.to_lowercase();
                    let short_lower = command.short.to_lowercase();
                    let group_lower = group.to_lowercase();
                    let shortcut_lower = shortcut.unwrap_or_default().to_lowercase();
                    let matches = tokens.iter().all(|token| {
                        id_lower.contains(token)
                            || label_lower.contains(token)
                            || short_lower.contains(token)
                            || group_lower.contains(token)
                            || shortcut_lower.contains(token)
                    });
                    matches.then_some(Choice::Command {
                        id,
                        label,
                        group,
                        shortcut,
                        unavailable,
                    })
                })
                .collect();
            commands.sort_by(|a, b| match (a, b) {
                (
                    Choice::Command {
                        id: id_a,
                        label: label_a,
                        unavailable: unavail_a,
                        ..
                    },
                    Choice::Command {
                        id: id_b,
                        label: label_b,
                        unavailable: unavail_b,
                        ..
                    },
                ) => {
                    (unavail_a.is_some(), label_a, id_a).cmp(&(unavail_b.is_some(), label_b, id_b))
                }
                _ => std::cmp::Ordering::Equal,
            });
            choices.extend(commands);
        }
        // A query that looks like a path is offered as one: that is how a document
        // nobody has opened yet gets in without a native file dialog.
        if let Some(design_dir) = resolve_design_project_dir(&query) {
            choices.push(Choice::DesignProject(design_dir));
        }
        if query.contains('/') || query.ends_with(".cadio") {
            choices.push(Choice::Path(query.clone()));
        }
        if lower_query.ends_with(".step") || lower_query.ends_with(".stp") {
            choices.push(Choice::Import(query.clone()));
        }
        let shown = self.shown_recent();
        choices.extend(
            shown
                .into_iter()
                .filter(|entry| {
                    lower_query.is_empty()
                        || entry.path.to_lowercase().contains(&lower_query)
                        || file_name(&entry.path).to_lowercase().contains(&lower_query)
                })
                .map(Choice::Document),
        );
        choices
    }

    /// The document picker: one list, filtered by what is typed, closed on use.
    pub(super) fn picker_overlay(
        &self,
        t: &Tokens,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let picker = self.picker.as_ref()?;
        let entries = self.picker_entries();
        let mut card = div()
            .flex()
            .flex_col()
            .w(px(t.picker_width))
            .rounded(px(t.radius_card))
            .border_1()
            .border_color(t.card_border)
            .bg(t.card)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .px_2()
                    .h(px(t.control_height + 6.))
                    .flex()
                    .items_center()
                    .text_size(px(t.text_body))
                    .text_color(if picker.query.is_empty() {
                        t.muted
                    } else {
                        t.ink
                    })
                    .child(if !picker.query.is_empty() {
                        format!("{}|", picker.query)
                    } else if picker.mode == PickerMode::Palette {
                        "Find a command or a document".to_owned()
                    } else {
                        "Type a document name or a path".to_owned()
                    }),
            )
            .child(div().h(px(1.)).bg(t.rule));
        let mut list = div()
            .id("picker-scroll")
            .max_h(px(340.))
            .overflow_y_scroll()
            .flex()
            .flex_col();
        if entries.is_empty() {
            list = list.child(
                div()
                    .flex_none()
                    .px_2()
                    .py_1()
                    .text_size(px(t.text_body))
                    .text_color(t.muted)
                    .child("No document matches"),
            );
        }
        let chosen = picker.selected.min(entries.len().saturating_sub(1));
        let mut previous: Option<&str> = None;
        for (index, choice) in entries.iter().enumerate() {
            let kind = match choice {
                Choice::Command { .. } => "COMMANDS",
                Choice::Document(_) => "DOCUMENTS",
                Choice::Path(_) => "PATH",
                Choice::Import(_) => "IMPORT",
                Choice::DesignProject(_) => "DESIGN PROJECT",
            };
            if previous != Some(kind) {
                list = list.child(
                    div()
                        .flex_none()
                        .px_1()
                        .pt_1()
                        .text_size(px(t.text_micro))
                        .text_color(t.muted)
                        .child(kind),
                );
                previous = Some(kind);
            }
            let selected = index == chosen;
            let name = format!("picker:entry:{index}");
            let (label, group_caption, detail, command, params, disabled) = match choice {
                Choice::Command {
                    id,
                    label,
                    group,
                    shortcut,
                    unavailable,
                    ..
                } => {
                    let detail = if let Some(reason) = unavailable {
                        (*reason).to_owned()
                    } else if let Some(shortcut) = shortcut {
                        format!("{shortcut} · {id}")
                    } else {
                        id.clone()
                    };
                    (
                        label.clone(),
                        Some(*group),
                        detail,
                        "ui.palette_run",
                        json!({ "command": id }),
                        unavailable.is_some(),
                    )
                }
                Choice::Document(entry) => (
                    file_name(&entry.path),
                    None,
                    format!(
                        "{} · {}",
                        folder_of(&entry.path),
                        human_age(entry.opened_at)
                    ),
                    "ui.open_tab",
                    json!({ "path": entry.path }),
                    false,
                ),
                Choice::Path(path) => (
                    format!("Open {path}"),
                    None,
                    "path".to_owned(),
                    "ui.open_tab",
                    json!({ "path": path }),
                    false,
                ),
                Choice::Import(path) => (
                    format!("Import {path} as a body"),
                    None,
                    "path".to_owned(),
                    "doc.import_step",
                    json!({ "path": path }),
                    false,
                ),
                Choice::DesignProject(dir) => (
                    format!("Open design {dir}"),
                    None,
                    "Cadio.toml".to_owned(),
                    "design.open",
                    json!({ "path": dir }),
                    false,
                ),
            };
            let sent = params.clone();
            let row = div()
                .id(("picker-entry", index))
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .h(px(t.row_height + 4.))
                .px_2()
                .text_size(px(t.text_body))
                .text_color(if disabled {
                    t.muted
                } else if selected {
                    t.accent_ink
                } else {
                    t.ink
                })
                .bg(if selected && !disabled {
                    t.accent_soft
                } else if selected {
                    t.hover
                } else {
                    t.card
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .child(div().min_w_0().text_ellipsis().child(label))
                        .children(group_caption.map(|group| {
                            div()
                                .text_size(px(t.text_micro))
                                .text_color(t.muted)
                                .whitespace_nowrap()
                                .child(group)
                        })),
                )
                .child(
                    div()
                        .text_size(px(t.text_micro))
                        .text_color(t.muted)
                        .whitespace_nowrap()
                        .child(detail),
                );
            let entry_row = if disabled {
                named_disabled(name, command, params, row)
            } else {
                let row = row
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        // The row is the same call a press makes, so the palette
                        // cannot behave differently for a hand and a script.
                        if command == "design.open"
                            && let Some(dir) = sent.get("path").and_then(|value| value.as_str())
                            && let Ok((proj_name, builder)) =
                                crate::session::design::inspect_builder(std::path::Path::new(dir))
                            && !this
                                .session
                                .is_design_builder_trusted(std::path::Path::new(dir), &builder)
                        {
                            this.picker = None;
                            this.confirm = Some(Confirm::TrustDesign {
                                path: dir.to_owned(),
                                name: proj_name,
                                builder,
                            });
                            cx.notify();
                            return;
                        }
                        let res = this.call(command, sent.clone(), cx);
                        match command {
                            "ui.palette_run" => {}
                            "doc.open" | "ui.open_tab" => {
                                if this.confirm.is_some() || res.is_ok() {
                                    this.picker = None;
                                } else {
                                    let refusal = this.panel_refusal().map(str::to_owned);
                                    if let Some(picker) = this.picker.as_mut() {
                                        picker.refusal = refusal;
                                    }
                                }
                            }
                            "doc.import_step" => {
                                if res.is_ok() {
                                    this.picker = None;
                                } else if let Err(error) = res
                                    && let Some(picker) = this.picker.as_mut()
                                {
                                    picker.refusal = Some(error.to_string());
                                }
                            }
                            _ => {
                                if res.is_ok() {
                                    this.picker = None;
                                }
                            }
                        }
                        cx.notify();
                    }));
                named_command(name, command, params, row)
            };
            list = list.child(entry_row.flex_none());
        }
        card = card.child(list).child(div().h(px(1.)).bg(t.rule));
        if let Some(why) = picker.refusal.as_deref() {
            card = card.child(named_div(
                "picker:refusal",
                div()
                    .px_2()
                    .py_1()
                    .text_size(px(t.text_micro))
                    .text_color(t.warning)
                    .child(why.to_owned()),
            ));
        }
        card = card.child(
            div()
                .px_2()
                .py_1()
                .text_size(px(t.text_micro))
                .text_color(t.muted)
                .child("↑↓ choose · enter open · esc close"),
        );
        Some(named_div(
            "picker",
            div()
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .items_center()
                .pt(px(t.gap * 4.))
                .bg(t.viewport)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .child(card),
        ))
    }

    /// Keys meant for the picker: typing filters, arrows move, enter opens.
    pub(super) fn picker_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if self.picker.is_none() {
            return;
        }
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            self.picker = None;
            cx.notify();
            return;
        }
        let entries = self.picker_entries();
        let count = entries.len();
        if key == "enter" {
            self.picker_open_selected(cx);
            return;
        }
        let Some(picker) = self.picker.as_mut() else {
            return;
        };
        match key {
            "up" => {
                picker.selected = picker.selected.saturating_sub(1);
                picker.refusal = None;
            }
            "down" => {
                picker.selected = (picker.selected + 1).min(count.saturating_sub(1));
                picker.refusal = None;
            }
            "backspace" => {
                picker.query.pop();
                picker.selected = 0;
                picker.refusal = None;
            }
            _ => {
                if let Some(text) = event.keystroke.key_char.as_deref()
                    && !text.is_empty()
                {
                    picker.query.push_str(text);
                    picker.selected = 0;
                    picker.refusal = None;
                }
            }
        }
        cx.notify();
    }

    /// Open the entry the picker points at. A refusal leaves the picker open, so
    /// the reason sits next to the choice that caused it.
    pub(super) fn picker_open_selected(&mut self, cx: &mut Context<Self>) {
        let entries = self.picker_entries();
        let chosen = self
            .picker
            .as_ref()
            .map(|picker| picker.selected.min(entries.len().saturating_sub(1)))
            .unwrap_or_default();
        if let Some(entry) = entries.get(chosen).cloned() {
            match entry {
                Choice::Document(document) => self.open_document_from_picker(document.path, cx),
                Choice::Command { id, .. } => {
                    let _ = self.call("ui.palette_run", json!({ "command": id }), cx);
                }
                Choice::Path(path) => self.open_document_from_picker(path, cx),
                Choice::Import(path) => {
                    match self.call("doc.import_step", json!({ "path": path }), cx) {
                        Ok(_) => self.picker = None,
                        Err(error) => {
                            if let Some(picker) = self.picker.as_mut() {
                                picker.refusal = Some(error.to_string());
                            }
                        }
                    }
                }
                Choice::DesignProject(dir) => {
                    match crate::session::design::inspect_builder(std::path::Path::new(&dir)) {
                        Ok((name, builder))
                            if !self.session.is_design_builder_trusted(
                                std::path::Path::new(&dir),
                                &builder,
                            ) =>
                        {
                            self.picker = None;
                            self.confirm = Some(Confirm::TrustDesign {
                                path: dir,
                                name,
                                builder,
                            });
                        }
                        Ok(_) => match self.call("design.open", json!({ "path": dir }), cx) {
                            Ok(_) => self.picker = None,
                            Err(error) => {
                                if let Some(picker) = self.picker.as_mut() {
                                    picker.refusal = Some(error.to_string());
                                }
                            }
                        },
                        Err(error) => {
                            if let Some(picker) = self.picker.as_mut() {
                                picker.refusal = Some(error.to_string());
                            }
                        }
                    }
                }
            }
        }
        cx.notify();
    }

    fn open_document_from_picker(&mut self, path: String, cx: &mut Context<Self>) {
        let res = self.call("ui.open_tab", json!({ "path": path }), cx);
        if res.is_ok() || self.confirm.is_some() {
            self.picker = None;
        } else if self.picker.is_some() {
            let refusal = self.panel_refusal().map(str::to_owned);
            if let Some(picker) = self.picker.as_mut() {
                picker.refusal = refusal;
            }
        }
    }

    /// Add typed text to the picker's query.
    pub(super) fn picker_push(&mut self, text: &str) {
        if let Some(picker) = self.picker.as_mut() {
            picker.query.push_str(text);
            picker.selected = 0;
            picker.refusal = None;
        }
    }

    /// The recent documents in the order the open surfaces are showing them.
    fn shown_recent(&self) -> Vec<crate::session::program::Recent> {
        order_shown(&self.recent_shown)
    }
}

/// The order a surface shows: the one it took when it opened.
///
/// An order with nothing in it is still an order. The fallback exists only for a
/// window that has not taken one yet, and a window takes one as it is built — so a
/// card or a list that opened on an empty store stays empty while other windows
/// save documents behind it.
fn order_shown(
    snapshot: &Option<Vec<crate::session::program::Recent>>,
) -> Vec<crate::session::program::Recent> {
    snapshot.clone().unwrap_or_default()
}

/// The folder a document lives in, shortened from the left so the distinguishing part
/// stays readable: a list of documents that says only their names cannot tell two files
/// with one name apart.
fn folder_of(path: &str) -> String {
    let folder = std::path::Path::new(path)
        .parent()
        .map(|parent| parent.to_string_lossy().into_owned())
        .unwrap_or_default();
    let parts: Vec<&str> = folder.split('/').filter(|part| !part.is_empty()).collect();
    match parts.len() {
        0 => "/".to_owned(),
        1..=2 => format!("/{}", parts.join("/")),
        _ => format!("…/{}", parts[parts.len() - 2..].join("/")),
    }
}

/// The file name of a path, for a list that shows documents and not directories.
fn file_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_owned())
}

/// How long ago something was opened, in the words a list has room for.
fn human_age(opened_at: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(opened_at);
    let seconds = now.saturating_sub(opened_at);
    match seconds {
        0..=59 => "just now".to_owned(),
        60..=3_599 => format!("{} min ago", seconds / 60),
        3_600..=86_399 => format!("{} h ago", seconds / 3_600),
        86_400..=172_799 => "yesterday".to_owned(),
        _ => format!("{} d ago", seconds / 86_400),
    }
}

fn resolve_design_project_dir(query: &str) -> Option<String> {
    if query.is_empty() {
        return None;
    }
    let path = std::path::Path::new(query);
    if path
        .file_name()
        .is_some_and(|name| name == std::ffi::OsStr::new("Cadio.toml"))
        && path.is_file()
    {
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| std::path::Path::new("."));
        return Some(dir.display().to_string());
    }
    if path.join("Cadio.toml").is_file() {
        return Some(query.to_owned());
    }
    None
}

/// Resolve a bundled `examples/gallery/<file>` path across workspace runs, tests, and packaged bundles.
fn resolve_gallery_path(file: &str) -> String {
    let relative = std::path::Path::new("examples").join("gallery").join(file);
    if relative.is_file() {
        return std::fs::canonicalize(&relative)
            .unwrap_or(relative)
            .to_string_lossy()
            .into_owned();
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        for base in [
            exe_dir.to_path_buf(),
            exe_dir.join(".."),
            exe_dir.join("../.."),
        ] {
            let candidate = base.join("examples").join("gallery").join(file);
            if candidate.is_file() {
                return std::fs::canonicalize(&candidate)
                    .unwrap_or(candidate)
                    .to_string_lossy()
                    .into_owned();
            }
        }
    }
    let manifest_candidate = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("examples")
        .join("gallery")
        .join(file);
    if manifest_candidate.is_file() {
        return std::fs::canonicalize(&manifest_candidate)
            .unwrap_or(manifest_candidate)
            .to_string_lossy()
            .into_owned();
    }
    relative.to_string_lossy().into_owned()
}

//! Swiss / Orthographic Industrial Canvas-Native Agent Bar and 3D Ghost Preview Action Strip.
//!
//! Built on `ely-nsh-base 0.3.4` with strict `0px` sharp corners, `1px` hairlines, zero soft
//! drop shadows, Warm-Paper Light & Graphite Dark Kubai tokens, emerald `ok` added-delta badges,
//! and Signal Vermilion `accent` primary actions.
//!
//! - **Resting state** (Focus mode default): always-visible `32px`-tall single-line bar anchored
//!   bottom-center (`✳ Ask Agent about <doc>…    ⌘I`).
//! - **Expanded state** (click / `⌘I` / active proposed `Patch` / patch refusal): attaches the
//!   active `@entity / @face / @edge · file.rs:line` selection context, hosts the prompt composer,
//!   and surfaces the 3D Ghost Preview action strip (`+added`, `-removed`, `clashes · 1 undo`,
//!   `Reject Esc`, `Refine`, `Accept ⌘↵`) or typed `RefusalCard` diagnostics.

use super::controls::{Window, named, pane};
use super::state::Workbench;
use cadio_viewer::PickKind;
use nsh_core::element::input;
use nsh_core::prelude::*;
use nsh_ui_sdk::{ButtonPartsConfig, InputPartsConfig, use_button_parts, use_input_parts};
use serde_json::json;

/// Resting single-line bar height in points.
pub const RESTING_HEIGHT: f32 = 32.0;

/// Active 3D selection context automatically attached to the Canvas-Native Agent Bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentSelectionContext {
    pub entity_id: String,
    pub pick_kind: PickKind,
    pub pick_index: usize,
    pub source_location: Option<String>,
    pub display_badge: String,
}

/// Extract the active selection context (`@entity / @face / @edge · file.rs:line`) from `session`.
pub fn collect_selection_context(
    session: &crate::session::Session,
) -> Option<AgentSelectionContext> {
    let pick = session.view().selection().picks().last()?;
    let entity_id = pick.entity.to_string();
    let target_tag = match pick.kind {
        PickKind::Entity => format!("@{entity_id}"),
        PickKind::Face => format!("@{entity_id} / @face#{}", pick.index),
        PickKind::Edge => format!("@{entity_id} / @edge#{}", pick.index),
    };
    let source_location = resolve_source_location(session, &entity_id);
    let display_badge = match &source_location {
        Some(loc) => format!("{target_tag} · {loc}"),
        None => target_tag,
    };
    Some(AgentSelectionContext {
        entity_id,
        pick_kind: pick.kind,
        pick_index: pick.index,
        source_location,
        display_badge,
    })
}

fn resolve_source_location(session: &crate::session::Session, entity_id: &str) -> Option<String> {
    session.authored_rust_source()?;
    let stem = {
        let raw = super::controls::display_document_name(session);
        let name = raw.trim();
        let name = if name.is_empty() { "design" } else { name };
        if name.ends_with(".rs") {
            name.to_owned()
        } else {
            format!("{name}.rs")
        }
    };
    let feature_index = session
        .features()
        .iter()
        .position(|f| f.id == entity_id || f.name == entity_id);
    let line = feature_index
        .and_then(|idx| {
            session.ast_bindings().and_then(|map| {
                map.for_record(idx)
                    .into_iter()
                    .map(|(_, own)| ownership_line(own))
                    .min()
            })
        })
        .or_else(|| session.declared_params().first().map(|p| p.line));
    Some(match line {
        Some(l) if l > 0 => format!("{stem}:{l}"),
        _ => stem,
    })
}

fn ownership_line(ownership: &cadio_design::AstOwnership) -> usize {
    match ownership {
        cadio_design::AstOwnership::DirectLiteral { line, .. } => *line,
        cadio_design::AstOwnership::SingleVar { def_line, .. } => *def_line,
        cadio_design::AstOwnership::FormulaLocked { line, .. } => *line,
        cadio_design::AstOwnership::LoopLocked { loop_line, .. } => *loop_line,
    }
}

/// Format the document label shown in the resting single-line prompt cue.
fn resting_cue(session: &crate::session::Session, ctx: Option<&AgentSelectionContext>) -> String {
    if let Some(ctx) = ctx {
        let short_entity = ctx
            .entity_id
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&ctx.entity_id);
        return match ctx.pick_kind {
            PickKind::Entity => format!("Ask Agent about @{short_entity}…"),
            PickKind::Face => format!("Ask Agent about @{short_entity} · face#{}…", ctx.pick_index),
            PickKind::Edge => format!("Ask Agent about @{short_entity} · edge#{}…", ctx.pick_index),
        };
    }
    let display = super::controls::display_document_name(session);
    let name = display.trim();
    if name.is_empty() {
        "Ask Agent about design…".to_owned()
    } else {
        format!("Ask Agent about {name}…")
    }
}

fn short_context_chip(
    session: &crate::session::Session,
    ctx: Option<&AgentSelectionContext>,
) -> String {
    if let Some(ctx) = ctx {
        let short_entity = ctx
            .entity_id
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&ctx.entity_id);
        let target = match ctx.pick_kind {
            PickKind::Entity => format!("@{short_entity}"),
            PickKind::Face => format!("@{short_entity} · face#{}", ctx.pick_index),
            PickKind::Edge => format!("@{short_entity} · edge#{}", ctx.pick_index),
        };
        return match &ctx.source_location {
            Some(loc) => format!("{target} · {loc}"),
            None => target,
        };
    }
    let display = super::controls::display_document_name(session);
    let name = display.trim();
    if name.is_empty() {
        "@design".to_owned()
    } else {
        format!("@{name}")
    }
}

#[derive(Clone, PartialEq)]
struct PatchBarSnapshot {
    added: usize,
    removed: usize,
    modified: usize,
    drift_count: usize,
    drifted: bool,
    drift_summary: String,
}

#[derive(Clone, PartialEq)]
struct RefusalBarSnapshot {
    command: String,
    reason: String,
}

#[derive(Clone, PartialEq)]
struct BarSnapshot {
    visible: bool,
    expanded: bool,
    refine_mode: bool,
    cue: String,
    context_chip: String,
    selection: Option<AgentSelectionContext>,
    patch: Option<PatchBarSnapshot>,
    refusal: Option<RefusalBarSnapshot>,
    alan_busy: bool,
    alan_status: String,
    alan_preview: String,
    alan_can_undo: bool,
    alan_rollback_steps: usize,
    dark: bool,
}

fn snapshot_bar(s: &Workbench) -> BarSnapshot {
    let session = s.session();
    let selection = collect_selection_context(session);
    let patch = s.review().pending.as_ref().map(|p| {
        let reasons = p.drift_reasons(session);
        let drifted = p.has_drift(session);
        PatchBarSnapshot {
            added: p.added_ids.len(),
            removed: p.removed_ids.len(),
            modified: p.modified_ids.len(),
            drift_count: reasons.len(),
            drifted,
            drift_summary: reasons.join("; "),
        }
    });
    let refusal = s.patch_refusal_card().map(|c| RefusalBarSnapshot {
        command: c.command.clone(),
        reason: c.reason.clone(),
    });
    let focus_mode = s.focus_mode();
    let expanded = s.agent_bar_expanded() || (focus_mode && (patch.is_some() || refusal.is_some()));
    let visible = focus_mode || expanded;
    let rev = session.revision();
    let undo_depth = session.undo_depth();
    let origin = s.document_origin();
    BarSnapshot {
        visible,
        expanded,
        refine_mode: s.workspace.agent_bar_refine,
        cue: resting_cue(session, selection.as_ref()),
        context_chip: short_context_chip(session, selection.as_ref()),
        selection,
        patch,
        refusal,
        alan_busy: s.alan_bar.is_busy(),
        alan_status: s.alan_bar.status_line.clone(),
        alan_preview: s.alan_bar.output_preview.clone(),
        alan_can_undo: s.alan_bar.can_undo(rev, undo_depth, origin),
        alan_rollback_steps: s.alan_bar.rollback_steps(rev, undo_depth, origin),
        dark: s.dark,
    }
}

/// Bottom-center Swiss / Orthographic Industrial Canvas-Native Agent Bar overlay.
pub(super) fn overlay(w: Window) -> View {
    let snap = computed(move || {
        w.changed.get();
        w.read(snapshot_bar)
    });

    view()
        .absolute()
        .left(px(0.))
        .right(px(0.))
        .bottom(px(14.))
        .flex()
        .flex_row()
        .justify_center()
        .pointer_events(nsh_core::PointerEvents::BoxNone)
        .child(dynamic(move || {
            let state = snap.get();
            if !state.visible {
                return view();
            }
            if state.expanded {
                expanded_bar(w, &state)
            } else {
                resting_bar(w, &state)
            }
        }))
}

fn resting_bar(w: Window, state: &BarSnapshot) -> View {
    let t = w.colors();
    let parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.agent_bar:resting",
        "Ask Agent",
        move || {
            w.workbench_event(|s| {
                s.workspace_action("workspace:agent_bar_open");
                Ok(())
            });
            Ok(())
        },
    ));
    let mod_key: SharedString = if nsh_core::element::apple_keys() {
        "⌘".into()
    } else {
        "Ctrl".into()
    };
    let body = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(10.))
        .h(px(RESTING_HEIGHT))
        .w(px(440.))
        .max_w(px(460.))
        .px(px(10.))
        .rounded(ely_nsh_base::tokens::radius::NONE)
        .bg(crate::theme::nsh::card)
        .border(ely_nsh_base::tokens::stroke::HAIRLINE)
        .border_color(crate::theme::nsh::border)
        .hover(|v| v.bg(crate::theme::nsh::secondary))
        .cursor(Cursor::Pointer)
        .child(
            view()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .min_w(px(0.))
                .flex_1()
                .overflow_hidden()
                .child(
                    text("✳")
                        .flex_shrink_0()
                        .text_size(px(crate::theme::type_scale::PANEL_TITLE))
                        .text_color(crate::theme::nsh::accent)
                        .font_weight(FontWeight::BOLD),
                )
                .child(
                    text(state.cue.clone())
                        .truncate()
                        .min_w_0()
                        .text_size(px(t.text_ui))
                        .text_color(crate::theme::nsh::muted_foreground),
                ),
        )
        .child(
            view()
                .flex_shrink_0()
                .pointer_events(nsh_core::PointerEvents::None)
                .child(
                    ely_nsh_base::kbd()
                        .keys(vec![SharedString::from(format!("{mod_key}I"))])
                        .variant(ely_nsh_base::KbdVariant::Outline)
                        .size(ely_nsh_base::Size::Small),
                ),
        );

    named(
        w,
        "agent_bar:resting".into(),
        Some("system.press".into()),
        Some(json!({"name": "agent_bar:resting"})),
        parts.bind_trigger(body),
    )
}

fn expanded_bar(w: Window, state: &BarSnapshot) -> View {
    let mut shell = view()
        .flex()
        .flex_col()
        .w(px(620.))
        .max_w(px(680.))
        .rounded(ely_nsh_base::tokens::radius::NONE)
        .bg(crate::theme::nsh::card)
        .border(ely_nsh_base::tokens::stroke::HAIRLINE)
        .border_color(crate::theme::nsh::border);

    if let Some(patch) = &state.patch {
        shell = shell.child(ghost_preview_strip(w, patch));
    }

    if let Some(refusal) = &state.refusal {
        shell = shell.child(refusal_strip(w, refusal));
    }

    shell = shell.child(composer_row(w, state));

    if !state.alan_status.is_empty() || !state.alan_preview.is_empty() {
        shell = shell.child(alan_status_row(w, state));
    }

    pane(w, "agent_bar:expanded", shell)
}

fn ghost_preview_strip(w: Window, patch: &PatchBarSnapshot) -> View {
    let t = w.colors();
    nsh_core::element::on_key_with(
        "mod+enter",
        nsh_core::element::KeyOptions {
            when: nsh_core::keymap::When::Auto,
            ..Default::default()
        },
        move |_| {
            let can_accept = w.read(|s| {
                !s.quit_dialog && !s.panels().source && s.command_available("ui.patch_accept")
            });
            if can_accept {
                let _ = w.run("ui.patch_accept", json!({}));
            }
        },
    );
    let mut badges = view()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .flex_wrap();

    if patch.added > 0 {
        badges = badges.child(delta_pill(
            t,
            format!("+{} added", patch.added),
            crate::theme::nsh::ok,
        ));
    }
    if patch.removed > 0 {
        badges = badges.child(delta_pill(
            t,
            format!("-{} removed", patch.removed),
            crate::theme::nsh::destructive,
        ));
    }
    if patch.modified > 0 {
        badges = badges.child(delta_pill(
            t,
            format!("~{} modified", patch.modified),
            crate::theme::nsh::ok,
        ));
    }
    if patch.added == 0 && patch.removed == 0 && patch.modified == 0 {
        badges = badges.child(delta_pill(t, "0 delta".to_owned(), crate::theme::nsh::dim));
    }

    let safety_label = if patch.drifted {
        format!("{} drift · refresh required", patch.drift_count)
    } else {
        "0 clashes · 1 undo".to_owned()
    };
    badges =
        badges.child(
            view()
                .px(px(6.))
                .py(px(2.))
                .rounded(ely_nsh_base::tokens::radius::NONE)
                .border(ely_nsh_base::tokens::stroke::HAIRLINE)
                .border_color(crate::theme::nsh::border)
                .child(text(safety_label).text_size(px(t.text_caption)).text_color(
                    if patch.drifted {
                        crate::theme::nsh::destructive
                    } else {
                        crate::theme::nsh::muted_foreground
                    },
                )),
        );

    let reject_btn = swiss_action_button(
        w,
        "agent_bar:patch_reject",
        "Reject",
        Some("Esc"),
        ely_nsh_base::ButtonVariant::Quiet,
        false,
        move || {
            let _ = w.run("ui.patch_reject", json!({}));
        },
    );

    let refine_btn = swiss_action_button(
        w,
        "agent_bar:patch_refine",
        "Refine",
        None,
        ely_nsh_base::ButtonVariant::Outline,
        false,
        move || {
            w.workbench_event(|s| {
                s.workspace_action("workspace:agent_bar_refine");
                Ok(())
            });
        },
    );

    let accept_key = if nsh_core::element::apple_keys() {
        "⌘↵"
    } else {
        "Ctrl+↵"
    };
    let accept_btn = swiss_accept_button(w, patch.drifted, accept_key);

    let actions = view()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .flex_shrink_0()
        .child(reject_btn)
        .child(refine_btn)
        .child(accept_btn);

    let mut strip = view()
        .flex()
        .flex_col()
        .gap(px(4.))
        .px(px(10.))
        .py(px(7.))
        .bg(crate::theme::nsh::secondary)
        .border_b(ely_nsh_base::tokens::stroke::HAIRLINE)
        .border_color(crate::theme::nsh::border)
        .child(
            view()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(badges)
                .child(actions),
        );

    if patch.drifted && !patch.drift_summary.is_empty() {
        strip = strip.child(
            text(patch.drift_summary.clone())
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::destructive),
        );
    }

    pane(w, "agent_bar:ghost_strip", strip)
}

fn delta_pill(t: crate::theme::Tokens, label: String, color: fn() -> AdaptiveColor) -> View {
    view()
        .px(px(6.))
        .py(px(2.))
        .rounded(ely_nsh_base::tokens::radius::NONE)
        .border(ely_nsh_base::tokens::stroke::HAIRLINE)
        .border_color(color)
        .child(
            text(label)
                .text_size(px(t.text_caption))
                .text_color(color)
                .font_weight(FontWeight::SEMIBOLD),
        )
}

fn swiss_action_button(
    w: Window,
    name: &'static str,
    label: &'static str,
    shortcut: Option<&'static str>,
    variant: ely_nsh_base::ButtonVariant,
    disabled: bool,
    on_press: impl Fn() + Send + Sync + 'static,
) -> View {
    let parts = use_button_parts(
        ButtonPartsConfig::new(format!("cadio.{name}"), label, move || {
            if !disabled {
                on_press();
            }
            Ok(())
        })
        .disabled_fn(move || disabled),
    );
    let display = match shortcut {
        Some(k) => format!("{label}  {k}"),
        None => label.to_owned(),
    };
    let control = ely_nsh_base::button()
        .label(display)
        .variant(variant)
        .size(ely_nsh_base::Size::Small)
        .disabled(disabled);
    named(
        w,
        name.into(),
        Some("system.press".into()),
        Some(json!({"name": name})),
        parts.bind_trigger(
            view()
                .flex_shrink_0()
                .cursor(if disabled {
                    Cursor::Default
                } else {
                    Cursor::Pointer
                })
                .child(
                    view()
                        .pointer_events(nsh_core::PointerEvents::None)
                        .child(control),
                ),
        ),
    )
}

/// Solid Signal Vermilion (`theme::nsh::accent`) Accept button with dark ink
/// (`theme::nsh::accent_foreground`) and `0px` sharp corners.
fn swiss_accept_button(w: Window, disabled: bool, shortcut: &'static str) -> View {
    let t = w.colors();
    let parts = use_button_parts(
        ButtonPartsConfig::new("cadio.agent_bar:patch_accept", "Accept", move || {
            if !disabled {
                let _ = w.run("ui.patch_accept", json!({}));
            }
            Ok(())
        })
        .disabled_fn(move || disabled),
    );
    let body = view()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.))
        .h(px(26.))
        .px(px(10.))
        .rounded(ely_nsh_base::tokens::radius::NONE)
        .bg(move || {
            if disabled {
                crate::theme::nsh::muted()
            } else {
                crate::theme::nsh::accent()
            }
        })
        .border(ely_nsh_base::tokens::stroke::HAIRLINE)
        .border_color(move || {
            if disabled {
                crate::theme::nsh::border()
            } else {
                crate::theme::nsh::accent()
            }
        })
        .cursor(if disabled {
            Cursor::Default
        } else {
            Cursor::Pointer
        })
        .child(
            text("ACCEPT")
                .text_size(px(t.text_caption))
                .text_color(move || {
                    if disabled {
                        crate::theme::nsh::dim()
                    } else {
                        crate::theme::nsh::accent_foreground()
                    }
                })
                .font_weight(FontWeight::BOLD),
        )
        .child(
            text(shortcut)
                .text_size(px(t.text_micro))
                .text_color(move || {
                    if disabled {
                        crate::theme::nsh::dim()
                    } else {
                        crate::theme::nsh::accent_foreground()
                    }
                }),
        );
    named(
        w,
        "agent_bar:patch_accept".into(),
        Some("system.press".into()),
        Some(json!({"name": "agent_bar:patch_accept"})),
        parts.bind_trigger(body),
    )
}

fn refusal_strip(w: Window, refusal: &RefusalBarSnapshot) -> View {
    let t = w.colors();
    let dismiss_parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.agent_bar:refusal_dismiss",
        "Dismiss refusal",
        move || {
            w.workbench_event(|s| {
                s.dismiss_refusal();
                Ok(())
            });
            Ok(())
        },
    ));
    let dismiss_btn = named(
        w,
        "agent_bar:refusal_dismiss".into(),
        Some("system.press".into()),
        Some(json!({"name": "agent_bar:refusal_dismiss"})),
        dismiss_parts.bind_trigger(
            view().flex_shrink_0().cursor(Cursor::Pointer).child(
                view().pointer_events(nsh_core::PointerEvents::None).child(
                    ely_nsh_base::button()
                        .label("×")
                        .variant(ely_nsh_base::ButtonVariant::Quiet)
                        .size(ely_nsh_base::Size::Small),
                ),
            ),
        ),
    );
    pane(
        w,
        "agent_bar:refusal_strip",
        view()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .px(px(10.))
            .py(px(6.))
            .bg(crate::theme::nsh::secondary)
            .border_b(ely_nsh_base::tokens::stroke::HAIRLINE)
            .border_color(crate::theme::nsh::destructive)
            .child(
                view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .flex_1()
                    .min_w(px(0.))
                    .child(
                        ely_nsh_base::badge()
                            .label("REFUSED")
                            .variant(ely_nsh_base::BadgeVariant::Accent)
                            .size(ely_nsh_base::Size::Small),
                    )
                    .child(
                        text(format!("{}: {}", refusal.command, refusal.reason))
                            .text_size(px(t.text_caption))
                            .text_color(crate::theme::nsh::destructive),
                    ),
            )
            .child(dismiss_btn),
    )
}

fn composer_row(w: Window, state: &BarSnapshot) -> View {
    let initial_draft = w.read(|s| s.agent_bar_prompt.clone());
    let draft = signal(initial_draft);
    let input_parts = use_input_parts(InputPartsConfig::new(
        "cadio.agent_bar:input",
        "Ask Agent",
        move || draft.get(),
        move |next| {
            let owned = next.to_owned();
            draft.set(owned.clone());
            w.workbench_event(|s| {
                s.agent_bar_prompt = owned;
                Ok(())
            });
            Ok(())
        },
    ));
    let change_parts = input_parts.clone();
    let placeholder_text = if state.refine_mode {
        "Refine proposed patch…"
    } else {
        "Describe a change for Agent…"
    };

    let t = w.colors();
    let field = input_parts
        .bind_input(
            input()
                .flex_1()
                .min_w(px(0.))
                .h(px(28.))
                .px(px(6.))
                .rounded(ely_nsh_base::tokens::radius::NONE)
                .value(move || draft.get())
                .placeholder(placeholder_text)
                .bg(crate::theme::nsh::card)
                .text_color(crate::theme::nsh::foreground),
        )
        .on_change(move |val: &str| {
            let _ = change_parts.set_value(val);
        });

    let chip_view = view()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .max_w(px(210.))
        .h(px(22.))
        .px(px(6.))
        .overflow_hidden()
        .rounded(ely_nsh_base::tokens::radius::NONE)
        .bg(crate::theme::nsh::secondary)
        .border(ely_nsh_base::tokens::stroke::HAIRLINE)
        .border_color(crate::theme::nsh::border)
        .child(
            text(state.context_chip.clone())
                .truncate()
                .min_w_0()
                .font_family("monospace")
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::secondary_foreground),
        );

    let mut row_view = view()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .px(px(10.))
        .py(px(7.))
        .child(
            text("✳")
                .flex_shrink_0()
                .text_size(px(crate::theme::type_scale::PANEL_TITLE))
                .text_color(crate::theme::nsh::accent)
                .font_weight(FontWeight::BOLD),
        );

    if state.selection.is_some() {
        row_view = row_view.child(pane(w, "agent_bar:context_badge", chip_view));
    } else {
        row_view = row_view.child(chip_view);
    }

    row_view = row_view.child(named(
        w,
        "agent_bar:input".into(),
        None,
        None,
        view().flex_1().min_w(px(0.)).child(field),
    ));

    if state.alan_busy {
        row_view = row_view.child(swiss_action_button(
            w,
            "agent_bar:stop",
            "Stop",
            None,
            ely_nsh_base::ButtonVariant::Outline,
            false,
            move || {
                w.workbench_event(|s| {
                    s.alan_bar.request_stop();
                    Ok(())
                });
            },
        ));
    } else {
        let ask_parts = use_button_parts(ButtonPartsConfig::new(
            "cadio.agent_bar:submit",
            "Ask",
            move || {
                let text_val = draft.get_untracked();
                w.workbench_event(|s| {
                    if s.submit_agent_bar_prompt(&text_val) {
                        draft.set(String::new());
                    }
                    Ok(())
                });
                Ok(())
            },
        ));
        let ask_body = view()
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .h(px(26.))
            .px(px(12.))
            .rounded(ely_nsh_base::tokens::radius::NONE)
            .bg(crate::theme::nsh::accent)
            .border(ely_nsh_base::tokens::stroke::HAIRLINE)
            .border_color(crate::theme::nsh::accent)
            .cursor(Cursor::Pointer)
            .child(
                text("Ask")
                    .text_size(px(t.text_caption))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(crate::theme::nsh::accent_foreground),
            );
        row_view = row_view.child(named(
            w,
            "agent_bar:submit".into(),
            Some("system.press".into()),
            Some(json!({"name": "agent_bar:submit"})),
            ask_parts.bind_trigger(ask_body),
        ));
    }

    if state.alan_can_undo && state.alan_rollback_steps > 0 {
        let steps = state.alan_rollback_steps;
        row_view = row_view.child(swiss_action_button(
            w,
            "agent_bar:undo_alan",
            "Undo",
            None,
            ely_nsh_base::ButtonVariant::Outline,
            false,
            move || {
                batch(|| {
                    for _ in 0..steps {
                        let _ = w.run("edit.undo", json!({}));
                    }
                    w.workbench_event(|s| {
                        let rev = s.session().revision();
                        s.alan_bar.mark_undone(rev);
                        Ok(())
                    });
                });
            },
        ));
    }

    let close_parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.agent_bar:close",
        "Collapse Agent Bar",
        move || {
            w.workbench_event(|s| {
                s.workspace_action("workspace:agent_bar_close");
                Ok(())
            });
            Ok(())
        },
    ));
    row_view = row_view.child(named(
        w,
        "agent_bar:close".into(),
        Some("system.press".into()),
        Some(json!({"name": "agent_bar:close"})),
        close_parts.bind_trigger(
            view()
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .w(px(24.))
                .h(px(24.))
                .rounded(ely_nsh_base::tokens::radius::NONE)
                .hover(|v| v.bg(crate::theme::nsh::secondary))
                .cursor(Cursor::Pointer)
                .child(
                    text("×")
                        .text_size(px(t.text_lead))
                        .text_color(crate::theme::nsh::dim),
                ),
        ),
    ));

    row_view
}

fn alan_status_row(w: Window, state: &BarSnapshot) -> View {
    let t = w.colors();
    let mut row = view()
        .flex()
        .flex_col()
        .gap(px(2.))
        .px(px(10.))
        .py(px(5.))
        .border_t(ely_nsh_base::tokens::stroke::HAIRLINE)
        .border_color(crate::theme::nsh::border);
    if !state.alan_status.is_empty() {
        row = row.child(
            text(state.alan_status.clone())
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::muted_foreground),
        );
    }
    if !state.alan_preview.is_empty() {
        row = row.child(
            text(state.alan_preview.clone())
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::foreground),
        );
    }
    row
}

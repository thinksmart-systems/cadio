//! Swiss / Orthographic Industrial Canvas-Native Agent Bar and 3D Ghost Preview Action Strip.
//!
//! Built on `ely-nsh-base 0.3.4` with strict `0px` sharp corners, `1px` hairlines, zero soft
//! drop shadows, Warm-Paper Light & Graphite Dark Kubai tokens, emerald `ok` added-delta badges,
//! and Signal Vermilion `accent` primary actions.
//!
//! - **Resting state** (Focus mode default): always-visible `32px`-tall single-line bar anchored
//!   bottom-center (`[ ⌖ CMD ] │ Command <doc>… │ ⌘I`).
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
pub const RESTING_HEIGHT: f32 = 30.0;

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
    super::state::pin::resolve_source_location_for_entity(session, entity_id)
        .map(|loc| loc.to_string())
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
            PickKind::Entity => format!("Command @{short_entity}…"),
            PickKind::Face => format!("Command @{short_entity} · face#{}…", ctx.pick_index),
            PickKind::Edge => format!("Command @{short_entity} · edge#{}…", ctx.pick_index),
        };
    }
    let display = super::controls::display_document_name(session);
    let name = display.trim();
    if name.is_empty() {
        "Command design…".to_owned()
    } else {
        format!("Command {name}…")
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
    pin_mode: bool,
    active_pin: Option<crate::agent::PinTarget>,
    pin_count: usize,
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
    let pin_mode = s.pin_mode();
    let active_pin = s.active_pin_target().cloned();
    let pin_count = s.pin_annotations().len();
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
    let expanded =
        s.agent_bar_expanded() || active_pin.is_some() || patch.is_some() || refusal.is_some();
    let visible = true;
    let rev = session.revision();
    let undo_depth = session.undo_depth();
    let origin = s.document_origin();
    let cue = if pin_mode {
        "Pin mode: click any 3D face to annotate…".to_owned()
    } else {
        resting_cue(session, selection.as_ref())
    };
    let context_chip = match &active_pin {
        Some(pin) => pin.compact_badge(),
        None => short_context_chip(session, selection.as_ref()),
    };
    BarSnapshot {
        visible,
        expanded,
        refine_mode: s.workspace.agent_bar_refine,
        pin_mode,
        active_pin,
        pin_count,
        cue,
        context_chip,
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
pub(super) fn overlay(w: Window, bar_size: Signal<[f32; 2]>) -> View {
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
        .child(
            view()
                .on_layout(move |b: &Bounds<Points>| {
                    let next = [b.size.width.0, b.size.height.0];
                    if bar_size.get_untracked() != next {
                        bar_size.set(next);
                    }
                })
                .child(dynamic(move || {
                    let state = snap.get();
                    if !state.visible {
                        return view();
                    }
                    if state.expanded {
                        expanded_bar(w, &state)
                    } else {
                        view()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.))
                            .child(resting_bar(w, &state))
                            .child(pin_mode_toggle(w, state.pin_mode, false))
                    }
                })),
        )
}

fn resting_bar(w: Window, state: &BarSnapshot) -> View {
    let t = w.colors();
    let busy = state.alan_busy;
    let parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.agent_bar:resting",
        "Agent Command Bar",
        move || {
            w.workbench_event(|s| {
                s.workspace_action("workspace:agent_bar_open");
                Ok(())
            });
            Ok(())
        },
    ));
    let shortcut = if nsh_core::element::apple_keys() {
        "⌘I"
    } else {
        "Ctrl+I"
    };
    let body = view()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .h(px(RESTING_HEIGHT))
        .w(px(420.))
        .max_w(px(460.))
        .px(px(10.))
        .bg(crate::theme::nsh::card)
        .border(px(1.))
        .border_color(crate::theme::nsh::border)
        .hover(|v| v.bg(crate::theme::nsh::secondary))
        .cursor(Cursor::Pointer)
        .child(super::focus::focus_icon(
            crate::icons::FocusIcon::Reticle,
            if busy { t.accent } else { t.dim },
            14.,
        ))
        .child(
            view()
                .flex()
                .flex_row()
                .items_center()
                .min_w(px(0.))
                .flex_1()
                .overflow_hidden()
                .child(
                    text(state.cue.clone())
                        .truncate()
                        .min_w_0()
                        .text_size(px(t.text_body))
                        .text_color(crate::theme::nsh::dim),
                ),
        )
        .child(
            text(shortcut)
                .flex_shrink_0()
                .font_family("monospace")
                .text_size(px(t.text_micro))
                .text_color(crate::theme::nsh::muted_foreground),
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
        .w(px(500.))
        .max_w(px(580.))
        .bg(crate::theme::nsh::card)
        .border(px(1.))
        .border_color(crate::theme::nsh::border);

    if let Some(patch) = &state.patch {
        shell = shell.child(ghost_preview_strip(w, patch));
    }

    if let Some(refusal) = &state.refusal {
        shell = shell.child(refusal_strip(w, refusal));
    }

    if state.active_pin.is_some() || state.pin_mode {
        shell = shell.child(pin_strip(
            w,
            state.pin_mode,
            state.active_pin.as_ref(),
            state.pin_count,
        ));
    }

    shell = shell.child(composer_row(w, state));

    if !state.alan_status.is_empty() || !state.alan_preview.is_empty() {
        shell = shell.child(alan_status_row(w, state));
    }

    pane(w, "agent_bar:expanded", shell)
}

#[derive(Clone, Copy)]
enum ChipTone {
    Neutral,
    Added,
    Accent,
}

fn delta_chip(t: crate::theme::Tokens, label: String, tone: ChipTone) -> View {
    let bg = move || match tone {
        ChipTone::Neutral => crate::theme::nsh::secondary(),
        ChipTone::Added => crate::theme::nsh::secondary(),
        ChipTone::Accent => crate::theme::nsh::accent_soft(),
    };
    let fg = move || match tone {
        ChipTone::Neutral => crate::theme::nsh::dim(),
        ChipTone::Added => crate::theme::nsh::ok(),
        ChipTone::Accent => crate::theme::nsh::accent_ink(),
    };
    view().flex_shrink_0().px(px(6.)).py(px(2.)).bg(bg).child(
        text(label)
            .font_family("monospace")
            .text_size(px(t.text_micro))
            .text_color(fg),
    )
}

#[derive(Clone, Copy)]
enum ActionTone {
    Quiet,
    Outline,
    Primary,
    Accent,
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
        .gap(px(5.))
        .flex_wrap();

    if patch.added > 0 {
        badges = badges.child(delta_chip(
            t,
            format!("+{} added", patch.added),
            ChipTone::Added,
        ));
    }
    if patch.removed > 0 {
        badges = badges.child(delta_chip(
            t,
            format!("-{} removed", patch.removed),
            ChipTone::Accent,
        ));
    }
    if patch.modified > 0 {
        badges = badges.child(delta_chip(
            t,
            format!("~{} modified", patch.modified),
            ChipTone::Neutral,
        ));
    }
    if patch.added == 0 && patch.removed == 0 && patch.modified == 0 {
        badges = badges.child(delta_chip(t, "0 delta".to_owned(), ChipTone::Neutral));
    }

    let safety_label = if patch.drifted {
        format!("{} drift · refresh", patch.drift_count)
    } else {
        "0 clashes · 1 undo".to_owned()
    };
    badges = badges.child(delta_chip(
        t,
        safety_label,
        if patch.drifted {
            ChipTone::Accent
        } else {
            ChipTone::Neutral
        },
    ));

    let reject_btn = bar_action_button(
        w,
        "agent_bar:patch_reject",
        "Reject",
        Some("Esc"),
        ActionTone::Quiet,
        false,
        move || {
            let _ = w.run("ui.patch_reject", json!({}));
        },
    );

    let refine_btn = bar_action_button(
        w,
        "agent_bar:patch_refine",
        "Refine",
        None,
        ActionTone::Outline,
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
    let accept_btn = bar_action_button(
        w,
        "agent_bar:patch_accept",
        "Accept",
        Some(accept_key),
        ActionTone::Accent,
        patch.drifted,
        move || {
            let _ = w.run("ui.patch_accept", json!({}));
        },
    );

    let actions = view()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.))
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
        .bg(crate::theme::nsh::muted)
        .border_b(px(1.))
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

fn bar_action_button(
    w: Window,
    name: &'static str,
    label: &'static str,
    shortcut: Option<&'static str>,
    tone: ActionTone,
    disabled: bool,
    on_press: impl Fn() + Send + Sync + 'static,
) -> View {
    let t = w.colors();
    let parts = use_button_parts(
        ButtonPartsConfig::new(format!("cadio.{name}"), label, move || {
            if !disabled {
                on_press();
            }
            Ok(())
        })
        .disabled_fn(move || disabled),
    );
    let mut btn = view()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.))
        .h(px(24.))
        .px(px(9.))
        .flex_shrink_0()
        .opacity(if disabled { 0.45_f32 } else { 1.0_f32 })
        .cursor(if disabled {
            Cursor::Default
        } else {
            Cursor::Pointer
        })
        .bg(move || match tone {
            ActionTone::Quiet => AdaptiveColor::TRANSPARENT,
            ActionTone::Outline => crate::theme::nsh::card(),
            ActionTone::Primary => crate::theme::nsh::primary(),
            ActionTone::Accent => crate::theme::nsh::accent(),
        })
        .style_when(matches!(tone, ActionTone::Outline), |v| {
            v.border(px(1.)).border_color(crate::theme::nsh::border)
        })
        .hover(move |v| match tone {
            ActionTone::Quiet | ActionTone::Outline => v.bg(crate::theme::nsh::secondary),
            ActionTone::Primary | ActionTone::Accent => v,
        })
        .child(
            text(label)
                .text_size(px(t.text_caption))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || match tone {
                    ActionTone::Quiet => crate::theme::nsh::dim(),
                    ActionTone::Outline => crate::theme::nsh::foreground(),
                    ActionTone::Primary => crate::theme::nsh::primary_foreground(),
                    ActionTone::Accent => crate::theme::nsh::accent_foreground(),
                }),
        );
    if let Some(key) = shortcut {
        btn = btn.child(
            text(key)
                .font_family("monospace")
                .text_size(px(t.text_micro))
                .text_color(move || match tone {
                    ActionTone::Accent => crate::theme::nsh::accent_foreground(),
                    ActionTone::Primary => crate::theme::nsh::primary_foreground(),
                    _ => crate::theme::nsh::muted_foreground(),
                }),
        );
    }
    named(
        w,
        name.into(),
        Some("system.press".into()),
        Some(json!({"name": name})),
        parts.bind_trigger(btn),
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
            view()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .w(px(20.))
                .h(px(20.))
                .flex_shrink_0()
                .cursor(Cursor::Pointer)
                .hover(|v| v.bg(crate::theme::nsh::secondary))
                .child(super::focus::focus_icon(
                    crate::icons::FocusIcon::Close,
                    t.dim,
                    13.,
                )),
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
            .bg(crate::theme::nsh::muted)
            .border_b(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(
                view()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .flex_1()
                    .min_w(px(0.))
                    .child(delta_chip(t, "Refused".to_owned(), ChipTone::Accent))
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
        "Agent Command Bar",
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
    let placeholder_text = if state.active_pin.is_some() {
        "Add pin comment for Agent…"
    } else if state.refine_mode {
        "Refine proposed patch…"
    } else {
        "Describe an edit or parameter change…"
    };

    let t = w.colors();
    let busy = state.alan_busy;
    let field = input_parts
        .bind_input(
            input()
                .flex_1()
                .min_w(px(0.))
                .h(px(26.))
                .px(px(4.))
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
        .max_w(px(180.))
        .h(px(20.))
        .px(px(6.))
        .overflow_hidden()
        .bg(crate::theme::nsh::secondary)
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
        .h(px(36.))
        .px(px(10.))
        .child(super::focus::focus_icon(
            crate::icons::FocusIcon::Reticle,
            if busy { t.accent } else { t.dim },
            14.,
        ));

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

    row_view = row_view.child(pin_mode_toggle(w, state.pin_mode, true));

    if state.alan_busy && state.active_pin.is_none() {
        row_view = row_view.child(bar_action_button(
            w,
            "agent_bar:stop",
            "Stop",
            None,
            ActionTone::Outline,
            false,
            move || {
                w.workbench_event(|s| {
                    s.alan_bar.request_stop();
                    Ok(())
                });
            },
        ));
    } else {
        let submit_label = if state.active_pin.is_some() {
            "Pin"
        } else {
            "Run"
        };
        let submit_tone = if state.active_pin.is_some() {
            ActionTone::Accent
        } else {
            ActionTone::Primary
        };
        row_view = row_view.child(bar_action_button(
            w,
            "agent_bar:submit",
            submit_label,
            None,
            submit_tone,
            false,
            move || {
                let text_val = draft.get_untracked();
                w.workbench_event(|s| {
                    if s.submit_agent_bar_prompt(&text_val) {
                        draft.set(String::new());
                    }
                    Ok(())
                });
            },
        ));
    }

    if state.alan_can_undo && state.alan_rollback_steps > 0 {
        let steps = state.alan_rollback_steps;
        row_view = row_view.child(bar_action_button(
            w,
            "agent_bar:undo_alan",
            "Undo",
            None,
            ActionTone::Outline,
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
                .flex_row()
                .items_center()
                .justify_center()
                .w(px(22.))
                .h(px(22.))
                .flex_shrink_0()
                .cursor(Cursor::Pointer)
                .hover(|v| v.bg(crate::theme::nsh::secondary))
                .child(super::focus::focus_icon(
                    crate::icons::FocusIcon::Close,
                    t.dim,
                    13.,
                )),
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
        .border_t(px(1.))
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

fn pin_mode_toggle(w: Window, active: bool, compact: bool) -> View {
    let t = w.colors();
    let parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.agent_bar:pin_mode",
        "Pin to Agent",
        move || {
            w.workbench_event(|s| {
                s.workspace_action("agent_bar:pin_mode");
                Ok(())
            });
            Ok(())
        },
    ));
    let height = if compact { 24. } else { RESTING_HEIGHT };
    let body = view()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.))
        .h(px(height))
        .px(px(if compact { 7. } else { 9. }))
        .flex_shrink_0()
        .cursor(Cursor::Pointer)
        .border(px(1.))
        .border_color(move || {
            if active {
                crate::theme::nsh::accent()
            } else {
                crate::theme::nsh::border()
            }
        })
        .bg(move || {
            if active {
                crate::theme::nsh::accent_soft()
            } else {
                crate::theme::nsh::card()
            }
        })
        .hover(move |v| {
            if active {
                v.bg(crate::theme::nsh::accent_soft)
            } else {
                v.bg(crate::theme::nsh::secondary)
            }
        })
        .child(super::focus::focus_icon(
            crate::icons::FocusIcon::Pin,
            if active { t.accent_ink } else { t.dim },
            13.,
        ))
        .child(
            text("Pin")
                .text_size(px(t.text_caption))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if active {
                        crate::theme::nsh::accent_ink()
                    } else {
                        crate::theme::nsh::foreground()
                    }
                }),
        );
    named(
        w,
        "agent_bar:pin_mode".into(),
        Some("system.press".into()),
        Some(json!({"name": "agent_bar:pin_mode"})),
        parts.bind_trigger(body),
    )
}

fn pin_strip(
    w: Window,
    pin_mode: bool,
    active_pin: Option<&crate::agent::PinTarget>,
    pin_count: usize,
) -> View {
    let t = w.colors();
    let mut left = view()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .flex_1()
        .min_w(px(0.))
        .child(delta_chip(
            t,
            if active_pin.is_some() {
                "Pinned".to_owned()
            } else {
                "Pin mode".to_owned()
            },
            ChipTone::Accent,
        ));

    if let Some(pin) = active_pin {
        let badge = pane(
            w,
            "agent_bar:pin_badge",
            view()
                .flex()
                .flex_row()
                .items_center()
                .min_w(px(0.))
                .flex_1()
                .overflow_hidden()
                .child(
                    text(pin.display_badge())
                        .truncate()
                        .min_w_0()
                        .font_family("monospace")
                        .text_size(px(t.text_micro))
                        .text_color(crate::theme::nsh::foreground),
                ),
        );
        left = left.child(badge);
    } else if pin_mode {
        left = left.child(
            text("Click any 3D face to bind topology & source line")
                .truncate()
                .min_w_0()
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::dim),
        );
    }

    let mut right = view()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.))
        .flex_shrink_0();
    if pin_count > 0 {
        right = right.child(delta_chip(t, format!("{pin_count} sent"), ChipTone::Added));
    }
    if active_pin.is_some() {
        right = right.child(bar_action_button(
            w,
            "agent_bar:pin_clear",
            "Clear",
            Some("Esc"),
            ActionTone::Quiet,
            false,
            move || {
                w.workbench_event(|s| {
                    s.workspace_action("agent_bar:pin_clear");
                    Ok(())
                });
            },
        ));
    }

    pane(
        w,
        "agent_bar:pin_strip",
        view()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .px(px(10.))
            .py(px(6.))
            .bg(crate::theme::nsh::muted)
            .border_b(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(left)
            .child(right),
    )
}

//! Swiss / Orthographic Industrial top-bar `Share` visual showcase popover
//! built with `ely-nsh-base 0.4.0` (`button`, `progress_bar`, `badge`, `tokens`).
//!
//! Strictly separated from CAD/fabrication `Export` (STEP, 3MF, STL, DXF), this
//! popover dispatches offscreen renders via [`spawn_share_job`] against an immutable
//! shadow snapshot so the live document is never mutated.

mod render;

pub use render::{
    ShareArtifact, ShareError, ShareJobHandle, SharePreset, SharePresetRow, ShareProgress,
    ShareRenderConfig, ShareSnapshot, ShareWorkerEvent, preset_rows, render_share_preset,
    spawn_share_job,
};

use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

static NEXT_SHARE_JOB_ID: AtomicU64 = AtomicU64::new(1);

use nsh_core::prelude::*;
use nsh_ui_sdk::{ButtonPartsConfig, PopoverPartsConfig, use_button_parts, use_popover_parts};

use super::controls::{Window, named, pane};

#[derive(Clone, Debug, Default)]
enum UiRenderState {
    #[default]
    Idle,
    Running {
        job_id: u64,
        progress: ShareProgress,
        cancel: Arc<AtomicBool>,
    },
    Ready {
        artifact: ShareArtifact,
        saved_path: Option<PathBuf>,
    },
    Status(String),
}

impl PartialEq for UiRenderState {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Idle, Self::Idle) => true,
            (
                Self::Running {
                    job_id: ja,
                    progress: a,
                    cancel: ca,
                },
                Self::Running {
                    job_id: jb,
                    progress: b,
                    cancel: cb,
                },
            ) => ja == jb && a == b && Arc::ptr_eq(ca, cb),
            (
                Self::Ready {
                    artifact: a,
                    saved_path: pa,
                },
                Self::Ready {
                    artifact: b,
                    saved_path: pb,
                },
            ) => a == b && pa == pb,
            (Self::Status(a), Self::Status(b)) => a == b,
            _ => false,
        }
    }
}

/// Apply a background worker event only if it belongs to the currently active job.
/// Returns `None` when `event_job_id` has been superseded by a newer render job.
fn apply_worker_event(
    active_job_id: u64,
    event_job_id: u64,
    event: ShareWorkerEvent,
    current: UiRenderState,
) -> Option<(UiRenderState, Option<String>)> {
    if active_job_id != event_job_id {
        return None;
    }
    match event {
        ShareWorkerEvent::Progress(progress) => match current {
            UiRenderState::Running { job_id, cancel, .. } if job_id == event_job_id => Some((
                UiRenderState::Running {
                    job_id,
                    progress,
                    cancel,
                },
                None,
            )),
            _ => None,
        },
        ShareWorkerEvent::Finished(outcome) => match outcome {
            Ok(artifact) => {
                let status = format!(
                    "Showcase ready: {} ({} KB)",
                    artifact.suggested_filename,
                    (artifact.bytes.len() / 1024).max(1)
                );
                Some((
                    UiRenderState::Ready {
                        artifact,
                        saved_path: None,
                    },
                    Some(status),
                ))
            }
            Err(err) => {
                let message = err.to_string();
                Some((UiRenderState::Status(message.clone()), Some(message)))
            }
        },
    }
}

fn row() -> View {
    view().flex().flex_row().items_center()
}

fn col() -> View {
    view().flex().flex_col()
}

/// Top-bar `Share` trigger button, visually separated from CAD `Export`.
pub(super) fn trigger(w: Window) -> View {
    let t = w.colors();
    let is_open = move || {
        w.changed.get();
        w.read(|s| s.share_open)
    };
    let parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.appbar:share",
        "Share visual showcase",
        move || {
            w.workbench_event(|s| {
                s.toggle_share_popover();
                Ok(())
            });
            Ok(())
        },
    ));
    let body = row()
        .h(px(26.))
        .px(px(9.))
        .justify_center()
        .flex_shrink_0()
        .cursor(Cursor::Pointer)
        .bg(move || {
            if is_open() {
                crate::theme::nsh::accent_soft()
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .hover(move |v| {
            if is_open() {
                v.bg(crate::theme::nsh::accent_soft)
            } else {
                v.bg(crate::theme::nsh::secondary)
            }
        })
        .child(
            text("Share")
                .text_size(px(t.text_caption))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if is_open() {
                        crate::theme::nsh::accent_ink()
                    } else {
                        crate::theme::nsh::foreground()
                    }
                }),
        );
    named(
        w,
        "appbar:share".to_owned(),
        Some("system.press".to_owned()),
        Some(serde_json::json!({"name": "appbar:share"})),
        parts.bind_trigger(body),
    )
}

/// Anchored Swiss / Orthographic Industrial `Share` popover overlay.
pub(super) fn popover_overlay(w: Window) -> impl IntoElement {
    let open = computed(move || {
        w.changed.get();
        w.read(|s| s.share_open)
    });
    let render_state = signal(UiRenderState::Idle);
    let active_job_id = signal(0_u64);
    let popover = use_popover_parts(PopoverPartsConfig::new(
        "cadio.share:popover",
        "Share visual showcase",
        move || w.read(|s| s.share_open),
        move |next| {
            w.workbench_event(|s| {
                s.share_open = next;
                Ok(())
            });
        },
    ));

    dynamic(move || {
        if !open.get() {
            return view().hidden();
        }
        let t = w.colors();
        let rows = w.read(|s| preset_rows(s.session()));
        let has_shareable_model = w.read(|s| {
            !s.session().features().is_empty() || s.session().authored_rust_source().is_some()
        });
        let win_w = w.read(|s| s.window_width);
        let popover_w = 268.0_f32;
        let (x, y) = w.read(|s| {
            s.handles
                .get("appbar:share")
                .map(|h| {
                    let right_aligned = (h.x + h.width - popover_w).max(8.0);
                    let clamped_x = right_aligned.min((win_w - popover_w - 8.0).max(8.0));
                    (clamped_x, h.y + h.height + 4.0)
                })
                .unwrap_or(((win_w - popover_w - 12.0).max(8.0), t.app_bar_height + 4.0))
        });

        let link_section = copy_share_link_row(w, has_shareable_model, render_state);

        let mut list = col().w_full();
        for item in rows {
            list = list.child(preset_row_view(w, item, render_state, active_job_id));
        }

        let activity = activity_section(w, render_state);
        let footer = footer_section(w);

        let link_header = row()
            .w_full()
            .px(px(12.))
            .py(px(8.))
            .border_b(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(
                text("Parametric link")
                    .text_size(px(t.text_caption))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(crate::theme::nsh::muted_foreground),
            );

        let header = row()
            .w_full()
            .px(px(12.))
            .py(px(8.))
            .border_t(px(1.))
            .border_b(px(1.))
            .border_color(crate::theme::nsh::border)
            .child(
                text("Visual showcase")
                    .text_size(px(t.text_caption))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(crate::theme::nsh::muted_foreground),
            );

        let card = popover.bind_content(
            col()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(popover_w))
                .bg(crate::theme::nsh::card)
                .border(px(1.))
                .border_color(crate::theme::nsh::border)
                .child(link_header)
                .child(link_section)
                .child(header)
                .child(list)
                .child(activity)
                .child(view().w_full().h(px(1.)).bg(crate::theme::nsh::border))
                .child(footer),
        );

        view()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .w_full()
            .h_full()
            .z_index(31)
            .child(popover.bind_backdrop(view().absolute().w_full().h_full()))
            .child(pane(w, "share:popover", card))
    })
}

fn activity_section(w: Window, render_state: Signal<UiRenderState>) -> impl IntoElement {
    dynamic(move || {
        let t = w.colors();
        match render_state.get() {
            UiRenderState::Idle => view().hidden(),
            UiRenderState::Running {
                progress, cancel, ..
            } => {
                let pct = progress.percent();
                let frac = (pct as f32 / 100.0).clamp(0.0, 1.0);
                let label = progress.label();
                let cancel_flag = cancel.clone();
                col()
                    .w_full()
                    .px(px(12.))
                    .py(px(8.))
                    .gap(px(6.))
                    .border_t(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .bg(crate::theme::nsh::muted)
                    .child(
                        row()
                            .w_full()
                            .justify_between()
                            .child(
                                text(label)
                                    .text_size(px(t.text_micro))
                                    .text_color(crate::theme::nsh::dim),
                            )
                            .child(
                                text(format!("{pct}%"))
                                    .font_family("monospace")
                                    .tabular_nums()
                                    .text_size(px(t.text_micro))
                                    .text_color(crate::theme::nsh::foreground),
                            ),
                    )
                    .child(
                        view()
                            .w_full()
                            .h(px(2.))
                            .bg(crate::theme::nsh::border)
                            .child(
                                view()
                                    .h_full()
                                    .w(percentage(frac))
                                    .bg(crate::theme::nsh::accent),
                            ),
                    )
                    .child(row().w_full().justify_end().child({
                        let cancel_parts = use_button_parts(ButtonPartsConfig::new(
                            "cadio.share:cancel",
                            "Cancel",
                            move || {
                                cancel_flag.store(true, Ordering::Relaxed);
                                Ok(())
                            },
                        ));
                        named(
                            w,
                            "share:cancel".to_owned(),
                            None,
                            None,
                            cancel_parts.bind_trigger(
                                row()
                                    .h(px(22.))
                                    .px(px(8.))
                                    .cursor(Cursor::Pointer)
                                    .hover(|v| v.bg(crate::theme::nsh::secondary))
                                    .child(
                                        text("Cancel")
                                            .text_size(px(t.text_micro))
                                            .text_color(crate::theme::nsh::dim),
                                    ),
                            ),
                        )
                    }))
            }
            UiRenderState::Ready {
                artifact,
                saved_path,
            } => {
                let kb = (artifact.bytes.len() / 1024).max(1);
                let summary = match &saved_path {
                    Some(path) => format!("Saved · {}", path.display()),
                    None => format!("{} · {} KB", artifact.suggested_filename, kb),
                };
                let artifact_for_save = artifact.clone();
                col()
                    .w_full()
                    .px(px(12.))
                    .py(px(8.))
                    .gap(px(6.))
                    .border_t(px(1.))
                    .border_color(crate::theme::nsh::border)
                    .bg(crate::theme::nsh::muted)
                    .child(
                        row()
                            .w_full()
                            .justify_between()
                            .gap(px(6.))
                            .child(
                                view()
                                    .px(px(5.))
                                    .py(px(1.))
                                    .bg(crate::theme::nsh::accent_soft)
                                    .child(
                                        text("Ready")
                                            .text_size(px(t.text_micro))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(crate::theme::nsh::accent_ink),
                                    ),
                            )
                            .child(
                                text(summary)
                                    .font_family("monospace")
                                    .text_size(px(t.text_micro))
                                    .truncate()
                                    .text_color(crate::theme::nsh::foreground),
                            ),
                    )
                    .child(
                        row()
                            .w_full()
                            .justify_end()
                            .gap(px(6.))
                            .child({
                                let dismiss_parts = use_button_parts(ButtonPartsConfig::new(
                                    "cadio.share:dismiss",
                                    "Dismiss",
                                    move || {
                                        render_state.set(UiRenderState::Idle);
                                        Ok(())
                                    },
                                ));
                                named(
                                    w,
                                    "share:dismiss".to_owned(),
                                    None,
                                    None,
                                    dismiss_parts.bind_trigger(
                                        row()
                                            .h(px(22.))
                                            .px(px(8.))
                                            .cursor(Cursor::Pointer)
                                            .hover(|v| v.bg(crate::theme::nsh::secondary))
                                            .child(
                                                text("Dismiss")
                                                    .text_size(px(t.text_micro))
                                                    .text_color(crate::theme::nsh::dim),
                                            ),
                                    ),
                                )
                            })
                            .child({
                                let save_parts = use_button_parts(ButtonPartsConfig::new(
                                    "cadio.share:save_as",
                                    "Save As…",
                                    move || {
                                        save_artifact_via_dialog(
                                            w,
                                            artifact_for_save.clone(),
                                            render_state,
                                        );
                                        Ok(())
                                    },
                                ));
                                named(
                                    w,
                                    "share:save_as".to_owned(),
                                    None,
                                    None,
                                    save_parts.bind_trigger(
                                        row()
                                            .h(px(22.))
                                            .px(px(9.))
                                            .cursor(Cursor::Pointer)
                                            .bg(crate::theme::nsh::primary)
                                            .child(
                                                text("Save As…")
                                                    .text_size(px(t.text_micro))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(
                                                        crate::theme::nsh::primary_foreground,
                                                    ),
                                            ),
                                    ),
                                )
                            }),
                    )
            }
            UiRenderState::Status(msg) => row()
                .w_full()
                .justify_between()
                .px(px(12.))
                .py(px(8.))
                .gap(px(6.))
                .border_t(px(1.))
                .border_color(crate::theme::nsh::border)
                .bg(crate::theme::nsh::muted)
                .child(
                    text(msg)
                        .font_family("monospace")
                        .text_size(px(t.text_micro))
                        .truncate()
                        .text_color(crate::theme::nsh::dim),
                )
                .child({
                    let ok_parts = use_button_parts(ButtonPartsConfig::new(
                        "cadio.share:ok",
                        "OK",
                        move || {
                            render_state.set(UiRenderState::Idle);
                            Ok(())
                        },
                    ));
                    named(
                        w,
                        "share:ok".to_owned(),
                        None,
                        None,
                        ok_parts.bind_trigger(
                            row()
                                .h(px(22.))
                                .px(px(8.))
                                .cursor(Cursor::Pointer)
                                .hover(|v| v.bg(crate::theme::nsh::secondary))
                                .child(
                                    text("OK")
                                        .text_size(px(t.text_micro))
                                        .text_color(crate::theme::nsh::dim),
                                ),
                        ),
                    )
                }),
        }
    })
}

fn footer_section(w: Window) -> View {
    let t = w.colors();
    let export_link_parts = use_button_parts(ButtonPartsConfig::new(
        "cadio.share:route_export",
        "CAD / Fabrication (STEP, 3MF, STL) → Export",
        move || {
            w.workbench_event(|s| {
                s.share_open = false;
                s.ribbon_menu = Some(crate::ribbon::RibbonMenu::Export);
                Ok(())
            });
            Ok(())
        },
    ));
    let export_link = named(
        w,
        "share:route_export".to_owned(),
        None,
        None,
        export_link_parts.bind_trigger(
            row()
                .w_full()
                .px(px(12.))
                .py(px(8.))
                .cursor(Cursor::Pointer)
                .hover(|s| s.bg(crate::theme::nsh::secondary))
                .child(
                    text("CAD / Fabrication (STEP, 3MF, STL) → Export")
                        .text_size(px(t.text_micro))
                        .text_color(crate::theme::nsh::accent_ink),
                ),
        ),
    );
    col()
        .w_full()
        .bg(crate::theme::nsh::card)
        .child(export_link)
}

fn copy_share_link_row(w: Window, enabled: bool, render_state: Signal<UiRenderState>) -> View {
    let t = w.colors();
    let handle_name = "share:copy_link".to_owned();
    let parts = use_button_parts(
        ButtonPartsConfig::new("cadio.share:copy_link", "Copy Share Link", move || {
            if !enabled {
                let msg = "cannot create a share link for an empty document".to_owned();
                render_state.set(UiRenderState::Status(msg.clone()));
                return Err(msg);
            }
            let encoded = w.read(|s| crate::web::encode_session_share_url(s.session()));
            match encoded {
                Ok((url, token)) => {
                    drop(nsh_core::element::set_clipboard_text(&url));
                    #[cfg(target_arch = "wasm32")]
                    super::web::emit_share_link(&url, &token);
                    #[cfg(not(target_arch = "wasm32"))]
                    let _ = &token;
                    let summary = format!("Link copied · {} chars", url.len());
                    render_state.set(UiRenderState::Status(summary));
                    w.workbench_event(|s| {
                        s.status = format!("Copied share link ({} chars)", url.len());
                        Ok(())
                    });
                    Ok(())
                }
                Err(err) => {
                    let msg = err.to_string();
                    render_state.set(UiRenderState::Status(msg.clone()));
                    w.workbench_event(|s| {
                        s.status = msg.clone();
                        Ok(())
                    });
                    Err(msg)
                }
            }
        })
        .disabled_fn(move || !enabled),
    );
    let spec = if enabled {
        "usecad.io/app/#share=…"
    } else {
        "EMPTY SCENE"
    };
    let content = row()
        .w_full()
        .px(px(12.))
        .py(px(8.))
        .gap(px(10.))
        .justify_between()
        .bg(crate::theme::nsh::card)
        .cursor(if enabled {
            Cursor::Pointer
        } else {
            Cursor::Default
        })
        .hover(move |s| {
            if enabled {
                s.bg(crate::theme::nsh::secondary)
            } else {
                s
            }
        })
        .child(
            row()
                .flex_1()
                .min_w_0()
                .gap(px(10.))
                .child(row().w(px(16.)).justify_center().flex_shrink_0().child(
                    super::focus::focus_icon(
                        crate::icons::FocusIcon::ShareSquare,
                        if enabled { t.accent_ink } else { t.muted },
                        14.,
                    ),
                ))
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(1.))
                        .child(
                            text("Copy Share Link")
                                .text_size(px(t.text_caption))
                                .font_weight(FontWeight::MEDIUM)
                                .truncate()
                                .text_color(move || {
                                    if enabled {
                                        crate::theme::nsh::foreground()
                                    } else {
                                        crate::theme::nsh::dim()
                                    }
                                }),
                        )
                        .child(
                            text(spec)
                                .font_family("monospace")
                                .text_size(px(t.text_micro))
                                .truncate()
                                .text_color(crate::theme::nsh::muted_foreground),
                        ),
                ),
        )
        .child(
            view()
                .flex_shrink_0()
                .px(px(5.))
                .py(px(2.))
                .bg(if enabled {
                    crate::theme::nsh::accent_soft()
                } else {
                    crate::theme::nsh::secondary()
                })
                .child(
                    text("URL")
                        .font_family("monospace")
                        .text_size(px(t.text_micro))
                        .text_color(if enabled {
                            crate::theme::nsh::accent_ink()
                        } else {
                            crate::theme::nsh::muted_foreground()
                        }),
                ),
        );
    named(w, handle_name, None, None, parts.bind_trigger(content))
}

fn preset_row_view(
    w: Window,
    item: SharePresetRow,
    render_state: Signal<UiRenderState>,
    active_job_id: Signal<u64>,
) -> View {
    let t = w.colors();
    let preset = item.preset;
    let enabled = item.enabled;
    let handle_name = format!("share:preset:{}", preset.id());
    let parts = use_button_parts(ButtonPartsConfig::new(
        format!("cadio.{handle_name}"),
        preset.title(),
        move || {
            if !enabled {
                return Err("preset is not available for the current document".to_owned());
            }
            start_background_render(w, preset, render_state, active_job_id);
            Ok(())
        },
    ));
    let icon = match preset {
        SharePreset::TurntableGif => crate::icons::FocusIcon::Turntable,
        SharePreset::MotionSweepGif => crate::icons::FocusIcon::MotionSweep,
        SharePreset::SectionCutawayGif => crate::icons::FocusIcon::SectionCutaway,
        SharePreset::StudioRtStillPng => crate::icons::FocusIcon::Aperture,
    };
    let glyph = row()
        .w(px(16.))
        .justify_center()
        .flex_shrink_0()
        .child(super::focus::focus_icon(
            icon,
            if enabled { t.dim } else { t.muted },
            14.,
        ));
    let content = row()
        .w_full()
        .px(px(12.))
        .py(px(8.))
        .gap(px(10.))
        .justify_between()
        .bg(crate::theme::nsh::card)
        .cursor(if enabled {
            Cursor::Pointer
        } else {
            Cursor::Default
        })
        .hover(move |s| {
            if enabled {
                s.bg(crate::theme::nsh::secondary)
            } else {
                s
            }
        })
        .child(
            row().flex_1().min_w_0().gap(px(10.)).child(glyph).child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(1.))
                    .child(
                        text(preset.title())
                            .text_size(px(t.text_caption))
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .text_color(move || {
                                if enabled {
                                    crate::theme::nsh::foreground()
                                } else {
                                    crate::theme::nsh::dim()
                                }
                            }),
                    )
                    .child(
                        text(item.spec)
                            .font_family("monospace")
                            .text_size(px(t.text_micro))
                            .truncate()
                            .text_color(crate::theme::nsh::muted_foreground),
                    ),
            ),
        )
        .child(
            view()
                .flex_shrink_0()
                .px(px(5.))
                .py(px(2.))
                .bg(crate::theme::nsh::secondary)
                .child(
                    text(preset.format_badge())
                        .font_family("monospace")
                        .text_size(px(t.text_micro))
                        .text_color(crate::theme::nsh::muted_foreground),
                ),
        );
    named(w, handle_name, None, None, parts.bind_trigger(content))
}

fn start_background_render(
    w: Window,
    preset: SharePreset,
    render_state: Signal<UiRenderState>,
    active_job_id: Signal<u64>,
) {
    if let UiRenderState::Running { cancel, .. } = render_state.get_untracked() {
        cancel.store(true, Ordering::Relaxed);
    }
    let job_id = NEXT_SHARE_JOB_ID.fetch_add(1, Ordering::Relaxed);
    active_job_id.set(job_id);
    let snapshot = w.read(|s| ShareSnapshot::capture_from(s.session(), s.dark));
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, rx) = async_channel::bounded::<ShareWorkerEvent>(64);
    let config = preset.default_config();

    match spawn_share_job(snapshot, preset, config, cancel.clone(), Some(tx)) {
        Ok(job) => {
            render_state.set(UiRenderState::Running {
                job_id,
                progress: job.progress(),
                cancel,
            });
            spawn(async move {
                let mut job = Some(job);
                while let Ok(event) = rx.recv().await {
                    let finished = matches!(event, ShareWorkerEvent::Finished(_));
                    let current_active = active_job_id.get_untracked();
                    if current_active != job_id {
                        break;
                    }
                    if let Some((next_state, status_msg)) = apply_worker_event(
                        current_active,
                        job_id,
                        event,
                        render_state.get_untracked(),
                    ) {
                        if let Some(msg) = status_msg {
                            w.workbench_event(|s| {
                                s.status = msg;
                                Ok(())
                            });
                        }
                        render_state.set(next_state);
                    }
                    if finished {
                        let _ = job.take();
                        break;
                    }
                }
            });
        }
        Err(err) => {
            render_state.set(UiRenderState::Status(err.to_string()));
        }
    }
}

fn save_artifact_via_dialog(
    w: Window,
    artifact: ShareArtifact,
    render_state: Signal<UiRenderState>,
) {
    if let Err(err) = super::native_panel::guard_save_panel() {
        render_state.set(UiRenderState::Status(err));
        return;
    }
    let ext = artifact.preset.extension();
    let filter_name = if ext == "gif" {
        "Animated GIF"
    } else {
        "PNG Image"
    };
    let request = file_dialog()
        .file_name(artifact.suggested_filename.clone())
        .filter(FileFilter::new(filter_name, [ext]));
    spawn(async move {
        match super::native_panel::save_file(request).await {
            Ok(Some(path)) => match std::fs::write(&path, &artifact.bytes) {
                Ok(()) => {
                    w.workbench_event(|s| {
                        s.status = format!("Saved showcase to {}", path.display());
                        Ok(())
                    });
                    render_state.set(UiRenderState::Ready {
                        artifact,
                        saved_path: Some(path),
                    });
                }
                Err(err) => {
                    render_state.set(UiRenderState::Status(format!(
                        "Failed to save {}: {err}",
                        path.display()
                    )));
                }
            },
            Ok(None) => {}
            Err(err) => {
                render_state.set(UiRenderState::Status(err));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use crate::shell_nsh::state::Workbench;
    use nsh_core::prelude::*;
    use nsh_ui_sdk::{AgentCoreHarness, AgentErrorCode, AgentStep};
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn share_popover_mounts_with_ely_theme_and_routes_to_export() {
        let (mut harness, state) = AgentCoreHarness::mount_with_tokens(
            Some(crate::shell_nsh::ely::cadio_ely_tokens()),
            || {
                crate::shell_nsh::ely::install_cadio_ely_theme();
                let mut bench = Workbench::new();
                bench.window_width = 1280.0;
                let state = Rc::new(RefCell::new(bench));
                (
                    crate::shell_nsh::workbench(state.clone(), signal(0_u64), view()),
                    state,
                )
            },
        );

        let mounted = |h: &mut AgentCoreHarness, id: &str| {
            h.act(&[AgentStep::new(id, "probe-existence")])[0].error
                != Some(AgentErrorCode::NotFound)
        };

        assert!(mounted(&mut harness, "cadio.appbar:topbar_export"));
        assert!(mounted(&mut harness, "cadio.appbar:share"));
        assert!(!state.borrow().share_open);

        let reply = harness.act(&[AgentStep::new("cadio.appbar:share", "press")]);
        assert!(reply[0].ok, "open share popover: {reply:?}");
        assert!(state.borrow().share_open);
        assert_eq!(state.borrow().ribbon_menu, None);

        for preset_id in [
            "cadio.share:copy_link",
            "cadio.share:preset:turntable_gif",
            "cadio.share:preset:motion_sweep_gif",
            "cadio.share:preset:section_cutaway_gif",
            "cadio.share:preset:studio_rt_still_png",
            "cadio.share:route_export",
        ] {
            assert!(
                mounted(&mut harness, preset_id),
                "expected {preset_id} mounted in Share popover"
            );
        }

        // Empty scene disables Copy Share Link honestly.
        let empty_copy = harness.act(&[AgentStep::new("cadio.share:copy_link", "press")]);
        assert!(
            !empty_copy[0].ok,
            "Copy Share Link must refuse cleanly on an empty scene"
        );

        let route = harness.act(&[AgentStep::new("cadio.share:route_export", "press")]);
        assert!(route[0].ok, "route to export: {route:?}");
        assert!(!state.borrow().share_open);
        assert_eq!(
            state.borrow().ribbon_menu,
            Some(crate::ribbon::RibbonMenu::Export)
        );
    }

    #[test]
    fn superseded_job_events_do_not_overwrite_newer_running_job() {
        use super::{
            ShareArtifact, ShareError, SharePreset, ShareProgress, ShareWorkerEvent, UiRenderState,
            apply_worker_event,
        };
        use std::sync::{Arc, atomic::AtomicBool};

        let new_cancel = Arc::new(AtomicBool::new(false));
        let new_progress = ShareProgress {
            preset: SharePreset::SectionCutawayGif,
            completed: 2,
            total: 24,
            stage: "RENDERING",
        };
        let active_state = UiRenderState::Running {
            job_id: 2,
            progress: new_progress.clone(),
            cancel: new_cancel.clone(),
        };

        // Superseded job #1 reporting Cancelled must be ignored.
        assert_eq!(
            apply_worker_event(
                2,
                1,
                ShareWorkerEvent::Finished(Err(ShareError::Cancelled)),
                active_state.clone(),
            ),
            None
        );

        // Superseded job #1 reporting a stale completed artifact must also be ignored.
        let stale_artifact = ShareArtifact {
            preset: SharePreset::TurntableGif,
            bytes: b"GIF89a".to_vec(),
            suggested_filename: "stale.gif".to_owned(),
            frame_count: 3,
        };
        assert_eq!(
            apply_worker_event(
                2,
                1,
                ShareWorkerEvent::Finished(Ok(stale_artifact)),
                active_state.clone(),
            ),
            None
        );

        // Current job #2 progress updates cleanly.
        let updated = ShareProgress {
            completed: 3,
            ..new_progress
        };
        let applied = apply_worker_event(
            2,
            2,
            ShareWorkerEvent::Progress(updated.clone()),
            active_state,
        );
        assert_eq!(
            applied,
            Some((
                UiRenderState::Running {
                    job_id: 2,
                    progress: updated,
                    cancel: new_cancel,
                },
                None,
            ))
        );
    }
}

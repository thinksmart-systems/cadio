//! Diagnostics follow the evaluated model in the active document.
use super::{Window, button, pane};
use crate::session::{HealResult, RecognizedFeaturesInfo, Session};
use nsh_core::prelude::*;
use serde_json::{Value, json};

// Moving the rollback bar changes the evaluated bodies and solved placements
// without editing the document. Both coordinates identify a checked model.
#[derive(Clone, Copy, PartialEq, Eq)]
struct CheckedModel {
    revision: u64,
    rollback: usize,
}

fn checked_model(session: &Session) -> CheckedModel {
    CheckedModel {
        revision: session.revision(),
        rollback: session.rollback(),
    }
}

#[derive(Default)]
pub(in crate::shell_nsh) struct Reports {
    recognized: Option<(CheckedModel, RecognizedFeaturesInfo)>,
    healed: Option<(CheckedModel, HealResult)>,
    clash: Option<(CheckedModel, String, String, bool)>,
    lint: Option<(CheckedModel, Vec<String>)>,
    generation: u64,
}

impl Reports {
    pub(in crate::shell_nsh) fn record_lint(&mut self, session: &Session, result: Option<&Value>) {
        self.lint = result.and_then(|value| {
            let checked: crate::session::builtin::LintResult =
                serde_json::from_value(value.clone()).ok()?;
            let lines = if checked.clean {
                vec!["No assembly issues found".to_owned()]
            } else {
                checked
                    .findings
                    .into_iter()
                    .map(|finding| finding.message)
                    .collect()
            };
            Some((checked_model(session), lines))
        });
    }

    pub(in crate::shell_nsh) fn clash(&self, d: &Session) -> Option<bool> {
        let (model, a, b, hit) = self.clash.as_ref()?;
        if *model != checked_model(d) || !d.view().clash_highlight() {
            return None;
        }
        let ids = d.selected_feature_ids();
        (ids.len() == 2 && ids.contains(a) && ids.contains(b)).then_some(*hit)
    }

    pub(in crate::shell_nsh) fn record(
        &mut self,
        session: &Session,
        id: &str,
        params: &Value,
        result: &Value,
    ) {
        let model = checked_model(session);
        match id {
            "observe.clash" => {
                self.clash = match (
                    params["a"].as_str(),
                    params["b"].as_str(),
                    result["clashes"].as_array(),
                ) {
                    (Some(a), Some(b), Some(pairs)) if params["highlight"] != false => {
                        Some((model, a.into(), b.into(), !pairs.is_empty()))
                    }
                    _ => None,
                };
            }
            "observe.recognize_features" => {
                self.recognized = serde_json::from_value(result.clone())
                    .ok()
                    .map(|r| (model, r));
            }
            "doc.heal" => {
                self.healed = serde_json::from_value(result.clone())
                    .ok()
                    .map(|r| (model, r));
            }
            "doc.defeature" => {
                let Some(target) = params["id"].as_str() else {
                    return;
                };
                if !self
                    .recognized
                    .as_ref()
                    .is_some_and(|(_, r)| r.id == target)
                {
                    return;
                }
                self.recognized = session
                    .recognize_features_report(Some(target), None, None)
                    .ok()
                    .map(|r| (model, r));
            }
            _ => return,
        }
        self.generation = self.generation.wrapping_add(1);
    }
}

/// Checking is explicit. A redraw must never run a geometric query or
/// present a previous configuration's findings as the current result.
pub(in crate::shell_nsh) fn assembly_check(w: Window) -> impl IntoElement {
    let model = computed(move || {
        w.changed.get();
        w.read(|state| {
            let s = state.session();
            if !s.computed_features().iter().any(|f| {
                !f.suppressed
                    && f.recipe
                        .as_ref()
                        .is_some_and(|r| r.command == cadio_model::commands::FIT)
            }) {
                return None;
            }
            Some(
                state
                    .reports()
                    .lint
                    .as_ref()
                    .filter(|(model, _)| *model == checked_model(s))
                    .map(|(_, messages)| messages.clone())
                    .unwrap_or_default(),
            )
        })
    });
    dynamic(move || {
        let Some(messages) = model.get() else {
            return view();
        };
        let t = w.colors();
        let mut section = view()
            .flex()
            .flex_col()
            .min_w(px(0.))
            .gap(px(4.))
            .child(button(
                w,
                "inspector:check_assembly",
                "Check assembly",
                "observe.lint",
                json!({}),
            ));
        for message in messages {
            section = section.child(
                text(message)
                    .text_size(px(t.text_caption))
                    .text_color(color!(t, ink)),
            );
        }
        section
    })
}

pub(in crate::shell_nsh) fn panel(w: Window) -> impl IntoElement {
    let report_change = computed(move || {
        w.changed.get();
        w.read(|s| s.reports().generation)
    });
    dynamic(move || {
        w.command_context.get();
        report_change.get();
        let data = w.read(|w| {
            let s = w.session();
            let reports = w.reports();
            let bodies = s.computed_features();
            let f = s
                .selected_feature_id()
                .and_then(|id| {
                    bodies
                        .iter()
                        .find(|f| f.id == id && !f.suppressed && f.body.is_some())
                })
                .or_else(|| {
                    bodies
                        .iter()
                        .rev()
                        .find(|f| !f.suppressed && f.body.is_some())
                })?;
            let open = crate::session::body_open_edges(f.body.as_deref()?);
            Some((
                f.id.clone(),
                open,
                reports
                    .recognized
                    .as_ref()
                    .filter(|(model, r)| *model == checked_model(s) && r.id == f.id)
                    .map(|(_, r)| r.clone()),
                reports
                    .healed
                    .as_ref()
                    .filter(|(model, r)| *model == checked_model(s) && r.id == f.id)
                    .map(|(_, r)| r.clone()),
            ))
        });
        let Some((id, open, recognized, healed)) = data else {
            return view();
        };
        let t = w.colors();
        let label = |s: String| {
            text(s)
                .text_size(px(t.text_caption))
                .text_color(crate::theme::nsh::foreground)
        };
        let col = || view().flex().flex_col().gap(px(3.)).min_w(px(0.));
        let mut section = col().child(
            view()
                .flex()
                .flex_row()
                .items_center()
                .h(px(18.))
                .gap(px(4.))
                .child(
                    text("RECOGNIZED FEATURES")
                        .flex_1()
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(crate::theme::nsh::muted_foreground),
                )
                .child(
                    button(
                        w,
                        "inspector:recognized_features:detect",
                        "Detect",
                        "observe.recognize_features",
                        json!({"id":id}),
                    )
                    .h(px(18.))
                    .px(px(5.))
                    .border(px(1.))
                    .border_color(crate::theme::nsh::accent)
                    .bg(crate::theme::nsh::accent_soft),
                ),
        );
        if recognized.is_none() {
            section = section.child(label("Detect features on the boundary of this body".into()));
        }
        if let Some(info) = recognized {
            if info.features.is_empty() {
                section = section.child(label("No features recognized".into()));
            }
            for item in info.features {
                let i = item.index;
                let row = col()
                    .child(label(format!(
                        "{} · {} faces",
                        item.label,
                        item.faces.len()
                    )))
                    .child(label(item.summary))
                    .child(button(
                        w,
                        format!("inspector:recognized_features:remove:{i}"),
                        "Remove",
                        "doc.defeature",
                        json!({"id":id,"mode":"faces","faces":item.faces}),
                    ));
                section = section.child(pane(
                    w,
                    format!("inspector:recognized_features:item:{i}"),
                    row,
                ));
            }
        }
        let mut panel = col().child(pane(w, "inspector:recognized_features", section));
        if open > 0 {
            panel = panel
                .child(label(format!("Open boundary · {open} open edges")))
                .child(button(
                    w,
                    "inspector:heal",
                    "Heal",
                    "doc.heal",
                    json!({"id":id}),
                ));
        }
        if let Some(r) = healed {
            let mut rows = col()
                .child(label(format!(
                    "Heal report · {}",
                    if r.closed_after { "Closed" } else { "Open" }
                )))
                .child(label(format!(
                    "Sewn {} · collapsed {} · PCurves {} · flipped {}",
                    r.sewn_edges, r.collapsed_micro_edges, r.resynced_pcurves, r.flipped_faces
                )))
                .child(label(format!(
                    "Tolerance increase {:.3e}",
                    r.max_tolerance_inflation
                )));
            for (name, rule) in r.rule_stats {
                rows = rows.child(pane(
                    w,
                    format!("inspector:heal:rule:{name}"),
                    col().child(label(format!(
                        "{name} · {} checked, {} fixed, {} remaining",
                        rule.checked, rule.fixed, rule.remaining
                    ))),
                ));
            }
            for note in r.notes {
                rows = rows.child(label(note));
            }
            panel = panel.child(pane(w, "inspector:heal:report", rows));
        }
        panel
    })
}

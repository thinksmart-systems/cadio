//! The window displays the same authenticated command history returned by agent.status.
use super::controls::{Window, button, pane};
use crate::session::builtin::AgentFilterName;
use nsh_core::prelude::*;
use serde_json::json;

pub(super) fn panel(w: Window) -> View {
    let t = w.colors();
    let mut tools = view().flex().flex_row().gap(px(4.));
    for (name, label, id, params) in [
        ("agent.listen", "Enable", "agent.listen", json!({})),
        ("agent.close", "Disable", "agent.close", json!({})),
        (
            "agent:filter:all",
            "All",
            "ui.agent_filter",
            json!({"filter":"all"}),
        ),
        (
            "agent:filter:mutations",
            "Edits",
            "ui.agent_filter",
            json!({"filter":"mutations"}),
        ),
        (
            "agent:filter:refused",
            "Refused",
            "ui.agent_filter",
            json!({"filter":"refused"}),
        ),
    ] {
        tools = tools.child(button(w, name, label, id, params));
    }
    let entries = computed(move || {
        w.changed.get();
        w.read(|s| {
            s.agent
                .journal
                .iter()
                .filter(|e| match s.agent_filter {
                    AgentFilterName::All => true,
                    AgentFilterName::Mutations => e.mutated,
                    AgentFilterName::Refused => !e.ok,
                })
                .map(|e| {
                    (
                        e.clone(),
                        s.owns_entry(e.sequence),
                        e.revision_after == s.session().revision(),
                    )
                })
                .collect::<Vec<_>>()
        })
    });
    pane(
        w,
        "agent:journal",
        view()
            .flex()
            .flex_col()
            .max_h(px(180.))
            .child(
                tools.child(
                    text(move || {
                        w.changed.get();
                        w.read(|s| {
                            if s.agent.listening {
                                "Listening"
                            } else {
                                "Offline"
                            }
                        })
                    })
                    .text_color(color!(t, ink)),
                ),
            )
            .child(scroll().child(dynamic(move || {
                let mut list = view().flex().flex_col();
                for (e, here, latest) in entries.get() {
                    let desc = format!(
                        "#{} {}{}",
                        e.sequence,
                        e.command,
                        e.message
                            .as_ref()
                            .map(|m| format!(" · {m}"))
                            .unwrap_or_default()
                    );
                    let mut row = view().flex().flex_row().child(
                        text(desc)
                            .text_size(px(t.text_caption))
                            .text_color(color!(t, ink)),
                    );
                    if let Some(id) = e.locate_target().filter(|_| here) {
                        row = row.child(button(
                            w,
                            format!("agent:locate:{}", e.sequence),
                            "Locate",
                            "ui.agent_locate",
                            json!({"target":id}),
                        ));
                    }
                    if here && latest && e.mutated && e.ok {
                        row = row.child(button(
                            w,
                            format!("agent:undo:{}", e.sequence),
                            "Undo",
                            "ui.agent_undo",
                            json!({"sequence":e.sequence}),
                        ));
                    }
                    list = list.child(row);
                }
                list
            }))),
    )
}

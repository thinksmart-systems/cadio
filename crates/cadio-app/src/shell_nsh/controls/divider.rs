//! Captured pointer drag keeps a sidebar's divider attached after the pointer crosses the canvas.
use super::*;
use nsh_ui_sdk::{SplitPanePartsConfig, SplitterConfig, use_split_pane_parts};

pub(super) fn handle(
    w: Window,
    name: &str,
    direction: f32,
    width: impl Fn() -> f32 + Send + Sync + 'static,
    set: impl Fn(f32) + Send + Sync + 'static,
) -> View {
    let properties = name == "properties";
    let set = std::sync::Arc::new(set);
    let clamp_width = move |next: f64| {
        let editor = properties && w.read(|s| s.panels().source || s.session().design().is_some());
        let max = if editor { 640.0 } else { 420.0 };
        next.clamp(148.0, max) as f32
    };
    let set_resize = std::sync::Arc::clone(&set);
    let set_move = std::sync::Arc::clone(&set);
    let set_cancel = std::sync::Arc::clone(&set);
    let splitter = SplitterConfig::new()
        .bounds(148.0, if properties { 640.0 } else { 420.0 })
        .default_size(f64::from(width()))
        .inverted(direction < 0.0);
    let parts = use_split_pane_parts(
        SplitPanePartsConfig::new(
            format!("cadio.split:{name}"),
            format!("{name} split divider"),
            splitter,
        )
        .on_resize(move |next| set_resize(clamp_width(next))),
    );
    let grant_parts = parts.clone();
    let move_parts = parts.clone();
    let release_parts = parts.clone();
    let cancel_parts = parts.clone();
    let dark = computed(move || {
        w.changed.get();
        w.read(|s| s.dark)
    });
    pane(
        w,
        format!("split:{name}"),
        parts.bind_divider(
            view()
                .w(px(5.))
                .mx(px(-2.))
                .items_center()
                .flex()
                .flex_col()
                .h_full()
                .flex_shrink_0()
                .cursor(nsh_core::Cursor::ColResize)
                .child(
                    view()
                        .w(px(1.))
                        .h_full()
                        .bg(move || color!(crate::theme::tokens(dark.get()), rule))
                        .pointer_events(nsh_core::PointerEvents::None),
                )
                .claim_touches(TouchClaim::on_start())
                .on_responder_grant(move |e: &ResponderEvent| {
                    let _ = grant_parts.set_size(f64::from(width()));
                    grant_parts.begin_drag(f64::from(e.page.x.0));
                })
                .on_responder_move(move |e: &ResponderEvent| {
                    if move_parts.is_dragging() {
                        let next = move_parts.update_drag(f64::from(e.page.x.0));
                        set_move(clamp_width(next));
                    }
                })
                .on_responder_release(move |_: &ResponderEvent| {
                    let _ = release_parts.end_drag();
                })
                .on_responder_terminate(move |_: &ResponderEvent| {
                    let restored = cancel_parts.cancel_drag();
                    set_cancel(clamp_width(restored));
                }),
        ),
    )
}

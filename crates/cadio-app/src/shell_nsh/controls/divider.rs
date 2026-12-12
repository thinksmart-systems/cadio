//! Captured pointer drag keeps a sidebar's divider attached after the pointer crosses the canvas.
use super::*;
pub(super) fn handle(
    w: Window,
    name: &str,
    direction: f32,
    width: impl Fn() -> f32 + 'static,
    set: impl Fn(f32) + 'static,
) -> View {
    let properties = name == "properties";
    let start = signal(None::<(f32, f32)>);
    let dark = computed(move || {
        w.changed.get();
        w.read(|s| s.dark)
    });
    pane(
        w,
        format!("split:{name}"),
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
            .on_responder_grant(move |e: &ResponderEvent| start.set(Some((e.page.x.0, width()))))
            .on_responder_move(move |e: &ResponderEvent| {
                if let Some((x, initial)) = start.get_untracked() {
                    let editor = properties
                        && w.read(|s| s.panels().source || s.session().design().is_some());
                    let max = if editor { 640. } else { 420. };
                    set((initial + direction * (e.page.x.0 - x)).clamp(148., max));
                }
            })
            .on_responder_release(move |_: &ResponderEvent| start.set(None))
            .on_responder_terminate(move |_: &ResponderEvent| start.set(None)),
    )
}

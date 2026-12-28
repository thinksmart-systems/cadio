//! Viewport context action helper.
use super::*;

pub(in crate::shell_nsh) fn command(w: Window, id: &str, label: &str) -> View {
    let t = w.colors();
    inspection::press(
        w,
        id,
        label,
        row().justify_center().h(px(25.)).child(
            text(label.to_owned())
                .text_size(px(t.text_ui))
                .text_color(crate::theme::nsh::foreground),
        ),
    )
}

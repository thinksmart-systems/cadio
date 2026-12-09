//! Bespoke Silicon Valley geometric typographic `CADIO` wordmark (crossbarless
//! upward arrow `Λ`, true-circle geometry, pure monochrome token tint).

use gpui_kit::component::Icon;
use gpui_kit::{Div, Stateful, div, prelude::*, px};

use crate::handles::named;
use crate::theme::Tokens;

const WIDTH: f32 = 76.0;
const HEIGHT: f32 = 15.3;

const WORDMARK_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="139" height="28" viewBox="0 0 139 28" fill="currentColor" fill-rule="evenodd">
  <path d="M 22.69 6.70 A 11.35 11.35 0 1 0 22.69 21.30 L 20.47 19.43 A 8.45 8.45 0 1 1 20.47 8.57 Z" />
  <path d="M 42.50 1.90 L 54.00 25.00 L 50.76 25.00 L 42.50 8.41 L 34.24 25.00 L 31.00 25.00 Z" />
  <path d="M 64.50 3.00 L 75.50 3.00 A 11.00 11.00 0 0 1 75.50 25.00 L 64.50 25.00 Z M 67.40 5.90 L 75.50 5.90 A 8.10 8.10 0 0 1 75.50 22.10 L 67.40 22.10 Z" />
  <path d="M 98.50 3.00 H 101.40 V 25.00 H 98.50 Z" />
  <path d="M 124.75 2.65 A 11.35 11.35 0 1 0 124.75 25.35 A 11.35 11.35 0 1 0 124.75 2.65 Z M 124.75 5.55 A 8.45 8.45 0 1 0 124.75 22.45 A 8.45 8.45 0 1 0 124.75 5.55 Z" />
</svg>"#;

/// Pure monochrome Silicon Valley geometric `CADIO` wordmark published as `appbar:brand`.
pub(super) fn wordmark(t: &Tokens) -> Stateful<Div> {
    named(
        "appbar:brand",
        div()
            .w(px(WIDTH))
            .h(px(HEIGHT))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(
                Icon::default()
                    .data(WORDMARK_SVG)
                    .w(px(WIDTH))
                    .h(px(HEIGHT))
                    .text_color(t.app_bar_ink),
            ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wordmark_svg_is_pure_monochrome_geometric_wordmark_with_matching_aspect() {
        let svg = std::str::from_utf8(WORDMARK_SVG).expect("wordmark SVG is valid UTF-8");
        assert!(svg.starts_with("<svg "), "missing <svg root");
        assert!(
            svg.contains("viewBox=\"0 0 139 28\""),
            "unexpected viewBox in {svg}"
        );
        assert!(
            svg.contains("fill=\"currentColor\""),
            "must use currentColor"
        );
        assert!(
            svg.contains("fill-rule=\"evenodd\""),
            "counters require evenodd fill-rule"
        );
        assert!(
            !svg.contains('#') && !svg.contains("rgb"),
            "wordmark SVG must not hardcode color literals"
        );
        assert_eq!(svg.matches("<path ").count(), 5, "expected 5 letter paths");

        let box_ratio = WIDTH / HEIGHT;
        let svg_ratio = 139.0_f32 / 28.0_f32;
        assert!(
            (box_ratio - svg_ratio).abs() <= 0.05,
            "aspect mismatch: box={box_ratio:.3} vs svg={svg_ratio:.3}"
        );
    }
}

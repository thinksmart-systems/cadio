//! Cadio Kubai <-> ELY (`ely-nsh-base`) theme bridge.
//!
//! `ely-nsh-base` components resolve every color role dynamically from the active
//! `nsh_base::theme()` token table (`ely_nsh_base::tokens::color::*`). Cadio's
//! `assets/theme.json` defines all required shadcn/NSH and `ely-*` roles in Kubai
//! Light and Dark palettes with `0px` sharp corners so any `ely_nsh_base::*`
//! component renders natively in Cadio's visual system.

use nsh_core::{Points, Rgba};

/// Resolved Cadio Kubai <-> ELY theme snapshot for a given appearance mode.
#[derive(Clone, Copy, Debug)]
pub struct CadioElyTheme {
    pub dark: bool,
    pub background: Rgba,
    pub surface: Rgba,
    pub foreground: Rgba,
    pub accent: Rgba,
    pub on_accent: Rgba,
    pub border: Rgba,
    pub signal: Rgba,
    pub corner_radius: Points,
    pub hairline_stroke: Points,
}

/// Return Cadio's Kubai NSH token table, complete with all `ely-*` and `chart-*`
/// color roles consumed by `ely_nsh_base` components.
pub fn cadio_ely_tokens() -> nsh_core::element::Tokens {
    crate::theme::nsh::default_tokens()
}

/// Install Cadio's Kubai + ELY design tokens into the active NSH runtime with
/// zero-frame restyle suppression for mounted `ely_nsh_base` components.
pub fn install_cadio_ely_theme() {
    ely_nsh_base::motion::restyle(crate::theme::nsh::apply_default);
}

/// Resolve Cadio's Kubai Light (`dark = false`) or Dark (`dark = true`) palette
/// paired with ELY's sharp-corner and hairline geometry tokens.
pub fn cadio_ely_theme(dark: bool) -> CadioElyTheme {
    let tokens = crate::theme::tokens(dark);
    CadioElyTheme {
        dark,
        background: tokens.viewport,
        surface: tokens.card,
        foreground: tokens.ink,
        accent: tokens.accent,
        on_accent: tokens.on_accent,
        border: tokens.card_border,
        signal: tokens.ok,
        corner_radius: ely_nsh_base::tokens::radius::NONE,
        hairline_stroke: ely_nsh_base::tokens::stroke::HAIRLINE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::{
        ApproxTextEngine, Core,
        element::{AdaptiveColor, Component, Root, Scope, effect},
        prelude::*,
    };
    use std::cell::RefCell;

    fn assert_rgba_eq(actual: Rgba, expected: Rgba, label: &str) {
        let tol = 1.5 / 255.0;
        assert!(
            (actual.r - expected.r).abs() <= tol
                && (actual.g - expected.g).abs() <= tol
                && (actual.b - expected.b).abs() <= tol
                && (actual.a - expected.a).abs() <= tol,
            "{label}: actual={actual:?}, expected={expected:?}"
        );
    }

    fn resolve_adaptive(color: AdaptiveColor, dark: bool) -> Rgba {
        let hsla = if dark { color.dark } else { color.light };
        hsla.into()
    }

    #[test]
    fn cadio_ely_theme_preserves_sharp_corners_and_signal_accent() {
        for dark in [false, true] {
            let expected = crate::theme::tokens(dark);
            let theme = cadio_ely_theme(dark);
            assert_eq!(theme.dark, dark);
            assert_eq!(theme.corner_radius, px(0.0));
            assert_eq!(theme.corner_radius, ely_nsh_base::tokens::radius::NONE);
            assert_eq!(
                theme.hairline_stroke,
                ely_nsh_base::tokens::stroke::HAIRLINE
            );
            assert_rgba_eq(theme.background, expected.viewport, "background");
            assert_rgba_eq(theme.surface, expected.card, "surface");
            assert_rgba_eq(theme.foreground, expected.ink, "foreground");
            assert_rgba_eq(theme.accent, expected.accent, "accent");
            assert_rgba_eq(theme.on_accent, expected.on_accent, "on_accent");
            assert_rgba_eq(theme.border, expected.card_border, "border");
            assert_rgba_eq(theme.signal, expected.ok, "signal");
        }
    }

    #[test]
    fn cadio_ely_tokens_satisfy_all_ely_color_roles_and_mount_ely_button() {
        thread_local! {
            static CAPTURED: RefCell<Option<[AdaptiveColor; 6]>> =
                const { RefCell::new(None) };
        }
        CAPTURED.with(|cell| *cell.borrow_mut() = None);

        struct ElyProbe;
        impl Component for ElyProbe {
            type Props = ();
            type Event = nsh_core::element::NoEvent;
            fn view(_: (), _: Scope<Self::Event>) -> impl IntoElement {
                install_cadio_ely_theme();
                effect(|| {
                    use ely_nsh_base::tokens::color as ec;
                    // Touch every ELY color role so any missing token panics immediately.
                    let _ = (
                        ec::card_foreground(),
                        ec::popover(),
                        ec::popover_foreground(),
                        ec::primary(),
                        ec::primary_foreground(),
                        ec::secondary(),
                        ec::secondary_foreground(),
                        ec::muted(),
                        ec::muted_foreground(),
                        ec::accent_foreground(),
                        ec::destructive(),
                        ec::input(),
                        ec::ring(),
                        ec::chart_1(),
                        ec::chart_2(),
                        ec::chart_3(),
                        ec::chart_4(),
                        ec::chart_5(),
                        ec::led_off(),
                        ec::inverse(),
                        ec::inverse_foreground(),
                        ec::inverse_accent(),
                        ec::inverse_line(),
                        ec::disabled(),
                        ec::hatch(),
                    );
                    CAPTURED.with(|cell| {
                        *cell.borrow_mut() = Some([
                            ec::background(),
                            ec::card(),
                            ec::foreground(),
                            ec::accent(),
                            ec::border(),
                            ec::signal(),
                        ]);
                    });
                });
                ely_nsh_base::button()
                    .label("EXTRUDE")
                    .variant(ely_nsh_base::ButtonVariant::Accent)
            }
        }

        let mut core = Core::new(ApproxTextEngine, size(px(320.), px(120.)));
        core.set_tokens(cadio_ely_tokens());
        core.mount_root(&Root::new::<ElyProbe>(|| ()));
        let _ = core.commit();

        let [bg, surface, fg, accent, border, signal] =
            CAPTURED.with(|cell| cell.borrow().expect("ELY color probe ran"));
        for dark in [false, true] {
            let expected = cadio_ely_theme(dark);
            assert_rgba_eq(resolve_adaptive(bg, dark), expected.background, "ely bg");
            assert_rgba_eq(
                resolve_adaptive(surface, dark),
                expected.surface,
                "ely surface",
            );
            assert_rgba_eq(resolve_adaptive(fg, dark), expected.foreground, "ely fg");
            assert_rgba_eq(
                resolve_adaptive(accent, dark),
                expected.accent,
                "ely accent",
            );
            assert_rgba_eq(
                resolve_adaptive(border, dark),
                expected.border,
                "ely border",
            );
            assert_rgba_eq(
                resolve_adaptive(signal, dark),
                expected.signal,
                "ely signal",
            );
        }
    }
}

//! Design tokens. Every colour, radius and dimension the shell paints comes from
//! here, so a feature module cannot introduce a stray colour or an off-scale size.

#[cfg(feature = "nsh-workbench")]
pub(crate) use nsh_core::{Rgba, color::rgb};

// A command-line-only build still uses the same palette for explicit PNG capture.
#[cfg(not(feature = "nsh-workbench"))]
mod headless {
    #[derive(Clone, Copy, Debug)]
    pub struct Rgba {
        pub r: f32,
        pub g: f32,
        pub b: f32,
        pub a: f32,
    }
    pub fn rgb(value: u32) -> Rgba {
        let [_, r, g, b] = value.to_be_bytes();
        Rgba {
            r: r as f32 / 255.,
            g: g as f32 / 255.,
            b: b as f32 / 255.,
            a: 1.,
        }
    }
}
#[cfg(not(feature = "nsh-workbench"))]
pub(crate) use headless::{Rgba, rgb};

#[derive(Clone, Copy, Debug)]
pub struct IconPalette {
    pub base_fill: Rgba,
    pub base_light: Rgba,
    pub base_dark: Rgba,
    pub base_stroke: Rgba,
    pub accent_fill: Rgba,
    pub accent_soft: Rgba,
    pub accent_stroke: Rgba,
    pub sketch_stroke: Rgba,
    pub sketch_fill: Rgba,
    pub constraint_stroke: Rgba,
    pub guide_stroke: Rgba,
    pub danger_stroke: Rgba,
}

#[derive(Clone, Copy, Debug)]
pub struct Tokens {
    /// Document and workspace chrome.
    pub app_bar: Rgba,
    /// Tabs and fields on the application bar.
    pub app_bar_alt: Rgba,
    pub app_bar_ink: Rgba,
    pub app_bar_dim: Rgba,

    /// Full-bleed sheet behind the floating cards.
    pub viewport: Rgba,
    /// Minor and major grid lines on the sheet.
    pub grid_minor: Rgba,
    pub grid_major: Rgba,
    pub sketch_grid: Rgba,

    pub card: Rgba,
    /// The status bar sits a step away from the cards.
    pub status: Rgba,
    pub card_header: Rgba,
    pub card_border: Rgba,

    pub ink: Rgba,
    pub dim: Rgba,
    pub muted: Rgba,

    /// Hover wash on rows, tiles and icon buttons.
    pub hover: Rgba,
    /// A pressed or armed control.
    pub pressed: Rgba,
    /// Small neutral chips such as an entity id or a count.
    pub chip: Rgba,
    pub chip_ink: Rgba,

    pub accent: Rgba,
    pub on_accent: Rgba,
    /// Selected rows, chips and the active tile.
    pub accent_soft: Rgba,
    pub accent_ink: Rgba,
    /// Hairline rules inside a card.
    pub rule: Rgba,

    /// A fixture body's faces and edges. Flat, because nothing is shaded yet.
    pub body_face: Rgba,
    pub body_edge: Rgba,
    /// The body being built, which is not in the document yet: a tint of the
    /// accent strong enough to read on either sheet.
    pub preview_face: Rgba,

    pub warning: Rgba,
    pub ok: Rgba,
    /// World axes, used by the view compass the same way the model will.
    pub axis_x: Rgba,
    pub axis_y: Rgba,
    pub axis_z: Rgba,
    /// Multi-tone semantic palette for 64x64 CAD ribbon icons.
    pub icons: IconPalette,

    pub radius_card: f32,
    pub radius_control: f32,
    pub radius_chip: f32,

    pub app_bar_height: f32,
    pub ribbon_tiles_height: f32,
    pub tabs_height: f32,
    pub tile_width: f32,
    pub tile_height: f32,
    pub tile_compact_height: f32,
    pub row_height: f32,
    pub control_height: f32,
    pub status_bar_height: f32,
    /// The history strip under the sheet, and the chips on it.
    pub history_height: f32,
    pub history_chip_height: f32,
    pub history_chip_min: f32,
    pub history_chip_max: f32,
    pub card_padding: f32,
    pub gap: f32,
    /// The start card in an empty viewport, and the picker that replaces it.
    pub start_card_width: f32,
    pub picker_width: f32,

    // Type scale. A handful of steps keeps labels, values and captions aligned
    // across cards instead of every call site picking its own size.
    pub text_micro: f32,
    pub text_caption: f32,
    pub text_body: f32,
    pub text_ui: f32,
    pub text_lead: f32,
}

/// Logical point sizes shared by light and dark presentations.
const TYPE: [f32; 5] = [10., 11., 12., 12., 14.];

const START_CARD_WIDTH: f32 = 300.;
const PICKER_WIDTH: f32 = 420.;

const RADIUS_CARD: f32 = 0.;
const RADIUS_CONTROL: f32 = 0.;
const RADIUS_CHIP: f32 = 0.;

/// Concentric inner corner radius (`outer - inset`, clamped at `0.0` so sharp 0 px
/// themes remain crisp and rounded themes track concentric nesting per Kubai 004).
pub const fn concentric_radius(outer: f32, inset: f32) -> f32 {
    let inner = outer - inset;
    if inner > 0. { inner } else { 0. }
}

/// Five-stop engineering stress heatmap colour ramp (blue -> cyan -> green -> amber -> signal red)
/// for normalized von Mises ratio `t` in `[0.0, 1.0]`.
pub fn stress_heatmap_color(t: f32) -> Rgba {
    const STOPS: [u32; 5] = [0x1d4ed8, 0x06b6d4, 0x22c55e, 0xf59e0b, 0xef4444];
    let clamped = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let scaled = clamped * ((STOPS.len() - 1) as f32);
    let idx = (scaled.floor() as usize).min(STOPS.len() - 2);
    let frac = scaled - (idx as f32);
    let a = rgb(STOPS[idx]);
    let b = rgb(STOPS[idx + 1]);
    Rgba {
        r: a.r + (b.r - a.r) * frac,
        g: a.g + (b.g - a.g) * frac,
        b: a.b + (b.b - a.b) * frac,
        a: 0.88,
    }
}

/// Curvature comb overlay colours derived strictly from theme tokens:
/// `(positive_quill, negative_quill, envelope, baseline)`.
pub fn curvature_comb_colors(dark_theme: bool) -> (Rgba, Rgba, Rgba, Rgba) {
    let t = tokens(dark_theme);
    (t.accent, t.axis_z, t.warning, t.ok)
}

/// 3D sketch overlay colours derived strictly from theme tokens:
/// `(line, arc, spline, constraint_glyph)`.
pub fn sketch3d_overlay_colors(dark_theme: bool) -> (Rgba, Rgba, Rgba, Rgba) {
    let t = tokens(dark_theme);
    (t.ok, t.accent, t.axis_z, t.warning)
}

/// Row and control metrics. Dense on purpose: a person working all day needs
/// more on screen than they need air around each item.
#[cfg(feature = "nsh-workbench")]
pub(crate) const NATIVE_STATUS_BAR: f32 = 23.;
pub(crate) const APP_BAR_HEIGHT: f32 = 37.;
const TABS_HEIGHT: f32 = 26.;
const RIBBON_HEIGHT: f32 = 68.;
const TILE_WIDTH: f32 = 54.;
const TILE_HEIGHT: f32 = 48.;
const TILE_COMPACT_HEIGHT: f32 = 25.;
const ROW_HEIGHT: f32 = 25.;
const CONTROL_HEIGHT: f32 = 23.;
const STATUS_BAR_HEIGHT: f32 = 20.;
pub(crate) const HISTORY_HEIGHT: f32 = 36.;
const HISTORY_CHIP_HEIGHT: f32 = 24.;
const HISTORY_CHIP_MIN: f32 = 84.;
const HISTORY_CHIP_MAX: f32 = 148.;
const CARD_PADDING: f32 = 6.;
const GAP: f32 = 4.;

pub(crate) const TOOL_ROW: f32 = 35.;
const SIGNAL: u32 = 0xff491c;
const INK: u32 = 0x181917;
const STOCK: u32 = 0xf4f2ea;
const PAPER: u32 = 0xfcfbf7;
const GRAPHITE: u32 = 0x20211f;

fn dark() -> Tokens {
    Tokens {
        app_bar: rgb(GRAPHITE),
        app_bar_alt: rgb(0x30322f),
        app_bar_ink: rgb(0xf5f4ed),
        app_bar_dim: rgb(0xb0b2ad),

        viewport: rgb(INK),
        grid_minor: rgb(0x242522),
        grid_major: rgb(0x30312e),
        sketch_grid: rgb(0x2a2b28),

        card: rgb(GRAPHITE),
        status: rgb(GRAPHITE),
        card_header: rgb(0x292b28),
        card_border: rgb(0x393b37),

        ink: rgb(0xf5f4ed),
        dim: rgb(0xb0b2ad),
        muted: rgb(0xa4a69f),

        hover: rgb(0x30322f),
        pressed: rgb(0x454843),
        chip: rgb(0x30322f),
        chip_ink: rgb(0xe3e3dd),

        accent: rgb(SIGNAL),
        on_accent: rgb(INK),
        accent_soft: rgb(0x572c1d),
        accent_ink: rgb(0xff9876),
        rule: rgb(0x393b37),

        body_face: rgb(0xc3c6c9),
        body_edge: rgb(0x252725),
        preview_face: Rgba {
            a: 0.35,
            ..rgb(0xff9876)
        },

        warning: rgb(0xffb677),
        ok: rgb(0x81c9ad),
        axis_x: rgb(0xd9534f),
        axis_y: rgb(0x3aa757),
        axis_z: rgb(0x3b7bfa),
        icons: IconPalette {
            base_fill: rgb(0x555753),
            base_light: rgb(0xa5a7a2),
            base_dark: rgb(0x3d403f),
            base_stroke: rgb(0xe9e9e5),
            accent_fill: rgb(0xff805d),
            accent_soft: rgb(0x572c1d),
            accent_stroke: rgb(0xff9876),
            sketch_stroke: rgb(0x46c17c),
            sketch_fill: rgb(0x1f4936),
            constraint_stroke: rgb(0xf07167),
            guide_stroke: rgb(0xb0b2ad),
            danger_stroke: rgb(0xd9534f),
        },

        radius_card: RADIUS_CARD,
        radius_control: RADIUS_CONTROL,
        radius_chip: RADIUS_CHIP,

        app_bar_height: APP_BAR_HEIGHT,
        ribbon_tiles_height: RIBBON_HEIGHT,
        tabs_height: TABS_HEIGHT,
        tile_width: TILE_WIDTH,
        tile_height: TILE_HEIGHT,
        tile_compact_height: TILE_COMPACT_HEIGHT,
        row_height: ROW_HEIGHT,
        control_height: CONTROL_HEIGHT,
        status_bar_height: STATUS_BAR_HEIGHT,
        history_height: HISTORY_HEIGHT,
        history_chip_height: HISTORY_CHIP_HEIGHT,
        history_chip_min: HISTORY_CHIP_MIN,
        history_chip_max: HISTORY_CHIP_MAX,
        card_padding: CARD_PADDING,
        start_card_width: START_CARD_WIDTH,
        picker_width: PICKER_WIDTH,
        gap: GAP,
        text_micro: TYPE[0],
        text_caption: TYPE[1],
        text_body: TYPE[2],
        text_ui: TYPE[3],
        text_lead: TYPE[4],
    }
}

fn light() -> Tokens {
    Tokens {
        app_bar: rgb(PAPER),
        app_bar_alt: rgb(0xecece5),
        app_bar_ink: rgb(INK),
        app_bar_dim: rgb(0x565852),

        viewport: rgb(STOCK),
        grid_minor: rgb(0xe9e7df),
        grid_major: rgb(0xd7d6cf),
        sketch_grid: rgb(0xe2e1d9),

        card: rgb(PAPER),
        status: rgb(PAPER),
        card_header: rgb(0xf2f1eb),
        card_border: rgb(0xd7d6cf),

        ink: rgb(INK),
        dim: rgb(0x565852),
        muted: rgb(0x666861),

        hover: rgb(0xecece5),
        pressed: rgb(0xd7d6cf),
        chip: rgb(0xecece5),
        chip_ink: rgb(0x363733),

        accent: rgb(SIGNAL),
        on_accent: rgb(INK),
        accent_soft: rgb(0xffe4d8),
        accent_ink: rgb(0xa72e09),
        rule: rgb(0xd7d6cf),

        body_face: rgb(0xcdd0d2),
        body_edge: rgb(0x686a64),
        preview_face: rgb(0xffc5ae),

        warning: rgb(0x923700),
        ok: rgb(0x216750),
        axis_x: rgb(0xd9534f),
        axis_y: rgb(0x3aa757),
        axis_z: rgb(0x2f6feb),
        icons: IconPalette {
            base_fill: rgb(0xd7d6cf),
            base_light: rgb(0xf4f2ea),
            base_dark: rgb(0xa9aaa4),
            base_stroke: rgb(0x333430),
            accent_fill: rgb(SIGNAL),
            accent_soft: rgb(0xffe4d8),
            accent_stroke: rgb(0xa72e09),
            sketch_stroke: rgb(0x1f8e54),
            sketch_fill: rgb(0xd2f1e0),
            constraint_stroke: rgb(0xd64541),
            guide_stroke: rgb(0x63645f),
            danger_stroke: rgb(0xc93b37),
        },

        radius_card: RADIUS_CARD,
        radius_control: RADIUS_CONTROL,
        radius_chip: RADIUS_CHIP,

        app_bar_height: APP_BAR_HEIGHT,
        ribbon_tiles_height: RIBBON_HEIGHT,
        tabs_height: TABS_HEIGHT,
        tile_width: TILE_WIDTH,
        tile_height: TILE_HEIGHT,
        tile_compact_height: TILE_COMPACT_HEIGHT,
        row_height: ROW_HEIGHT,
        control_height: CONTROL_HEIGHT,
        status_bar_height: STATUS_BAR_HEIGHT,
        history_height: HISTORY_HEIGHT,
        history_chip_height: HISTORY_CHIP_HEIGHT,
        history_chip_min: HISTORY_CHIP_MIN,
        history_chip_max: HISTORY_CHIP_MAX,
        card_padding: CARD_PADDING,
        start_card_width: START_CARD_WIDTH,
        picker_width: PICKER_WIDTH,
        gap: GAP,
        text_micro: TYPE[0],
        text_caption: TYPE[1],
        text_body: TYPE[2],
        text_ui: TYPE[3],
        text_lead: TYPE[4],
    }
}

pub fn tokens(dark_theme: bool) -> Tokens {
    if dark_theme { dark() } else { light() }
}

pub fn mode_label(dark_theme: bool) -> &'static str {
    if dark_theme { "dark" } else { "light" }
}

/// Format an `Rgba` color into `#rrggbb` (or `#rrggbbaa` when translucent) for SVG templates.
pub fn rgba_hex(color: Rgba) -> String {
    let channel = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let r = channel(color.r);
    let g = channel(color.g);
    let b = channel(color.b);
    let a = channel(color.a);
    if a == u8::MAX {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
    }
}

#[cfg(feature = "nsh-workbench")]
pub(crate) mod type_scale {
    pub const PANEL_TITLE: f32 = 12.5;
    pub const DIMENSION: f32 = 30.;
    pub const PARAM_HERO: f32 = 22.;
    pub const TITLE: f32 = 18.;
    pub const COVER: f32 = 48.;
    pub const START: f32 = 82.;
}

/// NSH 0.9 design-token bridge backed by `nsh_base::Theme::from_json` and
/// `nsh_core::element::set_tokens`, enabling zero-rebuild theme and appearance switches
/// while keeping CAD domain rendering palettes in [`Tokens`].
#[cfg(feature = "nsh-workbench")]
pub mod nsh {
    use std::sync::LazyLock;

    use nsh_core::{element::AdaptiveColor, platform::Appearance};

    /// Cadio's default shadcn/NSH `cssVars` theme aligned with standard semantic roles.
    pub const DEFAULT_THEME_JSON: &str = include_str!("../assets/theme.json");

    static DEFAULT_NSH_TOKENS: LazyLock<nsh_core::element::Tokens> = LazyLock::new(|| {
        nsh_base::Theme::from_json(DEFAULT_THEME_JSON)
            .map(nsh_base::Theme::into_tokens)
            .unwrap_or_else(|_| nsh_base::Theme::default().into_tokens())
    });

    /// Parse a standard NSH `cssVars` theme JSON into an [`nsh_base::Theme`].
    pub fn parse_theme(json: &str) -> Result<nsh_base::Theme, nsh_base::ThemeError> {
        nsh_base::Theme::from_json(json)
    }

    /// Return Cadio's default NSH design tokens (for `Root::tokens` and `set_tokens`).
    pub fn default_tokens() -> nsh_core::element::Tokens {
        DEFAULT_NSH_TOKENS.clone()
    }

    /// Apply Cadio's default design tokens and overlay scrollbar theme to the active NSH core.
    pub fn apply_default() {
        nsh_core::element::set_tokens(default_tokens());
        nsh_base::set_scrollbar_theme(Some(scrollbar_theme()));
    }

    /// Slim, translucent macOS/CAD-grade overlay scrollbar theme derived from NSH semantic tokens.
    pub fn scrollbar_theme() -> nsh_base::ScrollbarTheme {
        let mut motion = nsh_base::ScrollbarMotion::default();
        motion.idle = 1200.0;
        motion.enter = 120.0;
        motion.exit = 220.0;
        motion.entrance = nsh_base::ScrollbarEntrance::Fade;
        motion.thumb_hover_entrance = nsh_base::ScrollbarEntrance::Fade;

        let mut vertical = nsh_base::ScrollbarLook::default();
        vertical.class =
            Some("absolute inset-y-0 right-0 w-[9px] px-[2px] py-[4px] bg-transparent".into());
        vertical.thumb_class = Some(
            "w-full rounded-full bg-foreground/20 hover:bg-foreground/40 active:bg-foreground/55"
                .into(),
        );

        let mut horizontal = nsh_base::ScrollbarLook::default();
        horizontal.class =
            Some("absolute inset-x-0 bottom-0 h-[8px] py-[2px] px-[4px] bg-transparent".into());
        horizontal.thumb_class = Some(
            "h-full rounded-full bg-foreground/20 hover:bg-foreground/40 active:bg-foreground/55"
                .into(),
        );

        let mut theme = nsh_base::ScrollbarTheme::default();
        theme.mode = nsh_base::ScrollbarMode::Hover;
        theme.motion = motion;
        theme.min_thumb_length = nsh_core::geometry::px(32.0);
        theme.vertical = Some(vertical);
        theme.horizontal = Some(horizontal);
        theme
    }

    /// Apply any standard NSH `cssVars` theme JSON at runtime without rebuilding views.
    pub fn apply_json(json: &str) -> Result<(), nsh_base::ThemeError> {
        let theme = parse_theme(json)?;
        nsh_core::element::set_tokens(theme.into_tokens());
        Ok(())
    }

    /// Synchronize NSH's active appearance (`System`, `Dark`, or `Light`) with Cadio's mode.
    pub fn sync_appearance(follow_system: bool, dark: bool) {
        let appearance = if follow_system {
            Appearance::System
        } else if dark {
            Appearance::Dark
        } else {
            Appearance::Light
        };
        nsh_core::element::set_color_scheme(appearance);
    }

    fn custom(
        name: &str,
        fallback: impl FnOnce(&nsh_base::Theme) -> AdaptiveColor,
    ) -> AdaptiveColor {
        let theme = nsh_base::theme();
        theme.color(name).unwrap_or_else(|| fallback(&theme))
    }

    pub fn background() -> AdaptiveColor {
        nsh_base::theme().background
    }

    pub fn foreground() -> AdaptiveColor {
        nsh_base::theme().foreground
    }

    pub fn card() -> AdaptiveColor {
        nsh_base::theme().card
    }

    pub fn popover() -> AdaptiveColor {
        nsh_base::theme().popover
    }

    pub fn primary() -> AdaptiveColor {
        nsh_base::theme().primary
    }

    pub fn primary_foreground() -> AdaptiveColor {
        nsh_base::theme().primary_foreground
    }

    pub fn secondary() -> AdaptiveColor {
        nsh_base::theme().secondary
    }

    pub fn secondary_foreground() -> AdaptiveColor {
        nsh_base::theme().secondary_foreground
    }

    pub fn muted() -> AdaptiveColor {
        nsh_base::theme().muted
    }

    pub fn muted_foreground() -> AdaptiveColor {
        nsh_base::theme().muted_foreground
    }

    pub fn accent() -> AdaptiveColor {
        nsh_base::theme().accent
    }

    pub fn accent_foreground() -> AdaptiveColor {
        nsh_base::theme().accent_foreground
    }

    pub fn destructive() -> AdaptiveColor {
        nsh_base::theme().destructive
    }

    pub fn border() -> AdaptiveColor {
        nsh_base::theme().border
    }

    pub fn input() -> AdaptiveColor {
        nsh_base::theme().input
    }

    pub fn ring() -> AdaptiveColor {
        nsh_base::theme().ring
    }

    pub fn dim() -> AdaptiveColor {
        custom("cadio-dim", |t| t.muted_foreground)
    }

    pub fn pressed() -> AdaptiveColor {
        custom("cadio-pressed", |t| t.border)
    }

    pub fn accent_soft() -> AdaptiveColor {
        custom("cadio-accent-soft", |t| t.secondary)
    }

    pub fn accent_ink() -> AdaptiveColor {
        custom("cadio-accent-ink", |t| t.accent)
    }

    pub fn warning() -> AdaptiveColor {
        custom("cadio-warning", |t| t.accent)
    }

    /// Industrial CAD virtual cursor preset for `nsh_ui_sdk::AgentPresenceOverlay`:
    /// 0 px sharp-corner reticle, 1 px hairline highlight ring, and Cadio's signal accent.
    pub fn agent_cursor_style() -> nsh_ui_sdk::AgentCursorStyle {
        nsh_ui_sdk::AgentCursorStyle::industrial_reticle()
            .accent_hex(super::SIGNAL)
            .corner_radius(super::RADIUS_CONTROL)
            .border_width(1.0)
    }

    pub fn ok() -> AdaptiveColor {
        custom("cadio-ok", |t| t.primary)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn assert_color_matches(actual: AdaptiveColor, dark: bool, expected: crate::theme::Rgba) {
            let hsla = if dark { actual.dark } else { actual.light };
            let actual_rgba: nsh_core::Rgba = hsla.into();
            let tol = 1.5 / 255.0;
            assert!(
                (actual_rgba.r - expected.r).abs() <= tol
                    && (actual_rgba.g - expected.g).abs() <= tol
                    && (actual_rgba.b - expected.b).abs() <= tol,
                "dark={dark}: actual={actual_rgba:?}, expected={expected:?}"
            );
        }

        #[test]
        fn default_theme_json_parses_cleanly_and_matches_cadio_tokens() {
            let (parsed, ignored) = nsh_base::Theme::from_json_lenient(DEFAULT_THEME_JSON)
                .expect("default theme.json parses");
            assert!(
                ignored.is_empty(),
                "default theme.json should have no ignored entries: {ignored:?}"
            );
            assert_eq!(parsed.radius.0, 0.0);

            for dark in [false, true] {
                let legacy = crate::theme::tokens(dark);
                assert_color_matches(parsed.background, dark, legacy.viewport);
                assert_color_matches(parsed.foreground, dark, legacy.ink);
                assert_color_matches(parsed.card, dark, legacy.card);
                assert_color_matches(parsed.card, dark, legacy.status);
                assert_color_matches(parsed.card, dark, legacy.app_bar);
                assert_color_matches(parsed.popover, dark, legacy.card);
                assert_color_matches(parsed.secondary, dark, legacy.chip);
                assert_color_matches(parsed.secondary, dark, legacy.hover);
                assert_color_matches(parsed.secondary_foreground, dark, legacy.chip_ink);
                assert_color_matches(parsed.muted, dark, legacy.card_header);
                assert_color_matches(parsed.muted_foreground, dark, legacy.muted);
                assert_color_matches(parsed.accent, dark, legacy.accent);
                assert_color_matches(parsed.accent_foreground, dark, legacy.on_accent);
                assert_color_matches(parsed.border, dark, legacy.card_border);
                assert_color_matches(parsed.border, dark, legacy.rule);
                assert_color_matches(parsed.ring, dark, legacy.accent);
                assert_color_matches(
                    parsed.color("cadio-dim").expect("cadio-dim"),
                    dark,
                    legacy.dim,
                );
                assert_color_matches(
                    parsed.color("cadio-pressed").expect("cadio-pressed"),
                    dark,
                    legacy.pressed,
                );
                assert_color_matches(
                    parsed
                        .color("cadio-accent-soft")
                        .expect("cadio-accent-soft"),
                    dark,
                    legacy.accent_soft,
                );
                assert_color_matches(
                    parsed.color("cadio-accent-ink").expect("cadio-accent-ink"),
                    dark,
                    legacy.accent_ink,
                );
                assert_color_matches(
                    parsed.color("cadio-warning").expect("cadio-warning"),
                    dark,
                    legacy.warning,
                );
                assert_color_matches(parsed.color("cadio-ok").expect("cadio-ok"), dark, legacy.ok);
            }
        }

        #[test]
        fn apply_json_live_switches_dynamic_nsh_token_accessors() {
            use nsh_core::{
                ApproxTextEngine, Core,
                element::{Component, Root, Scope, effect},
                prelude::*,
            };
            use std::cell::RefCell;

            #[derive(Default)]
            struct Observed {
                mounts: usize,
                samples: Option<[AdaptiveColor; 16]>,
            }

            thread_local! {
                static OBSERVED: RefCell<Observed> = RefCell::new(Observed::default());
            }

            OBSERVED.with(|o| *o.borrow_mut() = Observed::default());

            struct TokenProbe;
            impl Component for TokenProbe {
                type Props = ();
                type Event = nsh_core::element::NoEvent;
                fn view(_: (), _: Scope<Self::Event>) -> impl IntoElement {
                    OBSERVED.with(|o| o.borrow_mut().mounts += 1);
                    effect(move || {
                        let snapshot = [
                            super::background(),
                            foreground(),
                            card(),
                            secondary(),
                            secondary_foreground(),
                            muted(),
                            muted_foreground(),
                            accent(),
                            accent_foreground(),
                            border(),
                            dim(),
                            pressed(),
                            accent_soft(),
                            accent_ink(),
                            warning(),
                            ok(),
                        ];
                        OBSERVED.with(|o| o.borrow_mut().samples = Some(snapshot));
                    });
                    view()
                        .bg(card)
                        .border_color(border)
                        .child(text("probe").text_color(foreground))
                }
            }

            let mut core = Core::new(ApproxTextEngine, size(px(400.), px(300.)));
            core.set_tokens(default_tokens());
            core.mount_root(&Root::new::<TokenProbe>(|| ()));
            let _ = core.commit();

            let (mounts, initial) = OBSERVED.with(|o| {
                let o = o.borrow();
                (o.mounts, o.samples.expect("initial token effect ran"))
            });
            assert_eq!(mounts, 1);
            for dark in [false, true] {
                let legacy = crate::theme::tokens(dark);
                assert_color_matches(initial[0], dark, legacy.viewport);
                assert_color_matches(initial[1], dark, legacy.ink);
                assert_color_matches(initial[2], dark, legacy.card);
                assert_color_matches(initial[3], dark, legacy.chip);
                assert_color_matches(initial[4], dark, legacy.chip_ink);
                assert_color_matches(initial[5], dark, legacy.card_header);
                assert_color_matches(initial[6], dark, legacy.muted);
                assert_color_matches(initial[7], dark, legacy.accent);
                assert_color_matches(initial[8], dark, legacy.on_accent);
                assert_color_matches(initial[9], dark, legacy.card_border);
                assert_color_matches(initial[10], dark, legacy.dim);
                assert_color_matches(initial[11], dark, legacy.pressed);
                assert_color_matches(initial[12], dark, legacy.accent_soft);
                assert_color_matches(initial[13], dark, legacy.accent_ink);
                assert_color_matches(initial[14], dark, legacy.warning);
                assert_color_matches(initial[15], dark, legacy.ok);
            }

            let alternate = r##"{
                "cssVars": {
                    "theme": { "radius": "0px" },
                    "light": {
                        "background": "#e8e6de",
                        "foreground": "#101210",
                        "card": "#faf9f5",
                        "secondary": "#dfe0d8",
                        "secondary-foreground": "#242622",
                        "muted": "#ecebe4",
                        "muted-foreground": "#595b54",
                        "accent": "#0066cc",
                        "accent-foreground": "#ffffff",
                        "border": "#c5c4bc",
                        "cadio-dim": "#474944",
                        "cadio-pressed": "#c5c4bc",
                        "cadio-accent-soft": "#d6e8ff",
                        "cadio-accent-ink": "#004499",
                        "cadio-warning": "#b45309",
                        "cadio-ok": "#15803d"
                    },
                    "dark": {
                        "background": "#101210",
                        "foreground": "#f0efe8",
                        "card": "#1a1c19",
                        "secondary": "#282a26",
                        "secondary-foreground": "#d8d8d0",
                        "muted": "#222420",
                        "muted-foreground": "#989a93",
                        "accent": "#3399ff",
                        "accent-foreground": "#0d1117",
                        "border": "#323430",
                        "cadio-dim": "#a8aaa4",
                        "cadio-pressed": "#3e403b",
                        "cadio-accent-soft": "#17324d",
                        "cadio-accent-ink": "#80c0ff",
                        "cadio-warning": "#f59e0b",
                        "cadio-ok": "#4ade80"
                    }
                }
            }"##;
            let alt_tokens = parse_theme(alternate)
                .expect("alternate theme.json parses")
                .into_tokens();
            core.set_tokens(alt_tokens);
            let _ = core.commit();

            // Live switch updates reactive theme::nsh::* readers without remounting the view.
            let (mounts, updated) = OBSERVED.with(|o| {
                let o = o.borrow();
                (o.mounts, o.samples.expect("updated token effect ran"))
            });
            assert_eq!(mounts, 1);
            assert_color_matches(updated[2], false, crate::theme::rgb(0xfaf9f5));
            assert_color_matches(updated[2], true, crate::theme::rgb(0x1a1c19));
            assert_color_matches(updated[7], false, crate::theme::rgb(0x0066cc));
            assert_color_matches(updated[7], true, crate::theme::rgb(0x3399ff));
            assert_color_matches(updated[10], false, crate::theme::rgb(0x474944));
            assert_color_matches(updated[10], true, crate::theme::rgb(0xa8aaa4));
            assert_color_matches(updated[12], false, crate::theme::rgb(0xd6e8ff));
            assert_color_matches(updated[12], true, crate::theme::rgb(0x17324d));
            assert_color_matches(updated[14], false, crate::theme::rgb(0xb45309));
            assert_color_matches(updated[14], true, crate::theme::rgb(0xf59e0b));
            assert_color_matches(updated[15], false, crate::theme::rgb(0x15803d));
            assert_color_matches(updated[15], true, crate::theme::rgb(0x4ade80));
        }

        #[test]
        fn alternate_css_vars_theme_json_parses() {
            let ortho = r##"{
                "cssVars": {
                    "theme": { "radius": "0px" },
                    "light": { "background": "#eae9e4", "card": "#f7f6f2", "accent": "#f74200", "border": "#111111" },
                    "dark": { "background": "#111111", "card": "#2d2c2a", "accent": "#ff4400", "border": "#9a9890" }
                }
            }"##;
            let parsed = parse_theme(ortho).expect("alternate cssVars theme parses");
            assert_eq!(parsed.radius.0, 0.0);
            assert!(parsed.color("background").is_some());
            assert!(parsed.color("accent").is_some());
        }

        #[test]
        fn concentric_radius_preserves_sharp_and_nested_corners() {
            assert_eq!(crate::theme::concentric_radius(0.0, 4.0), 0.0);
            assert_eq!(crate::theme::concentric_radius(8.0, 4.0), 4.0);
            assert_eq!(crate::theme::concentric_radius(4.0, 6.0), 0.0);
        }

        #[test]
        fn scrollbar_theme_uses_slim_translucent_token_overlay() {
            let theme = scrollbar_theme();
            assert_eq!(theme.mode, nsh_base::ScrollbarMode::Hover);
            assert_eq!(theme.min_thumb_length.0, 32.0);
            let v = theme.vertical.expect("vertical scrollbar look");
            assert!(
                v.class
                    .as_deref()
                    .is_some_and(|c| c.contains("bg-transparent") && c.contains("w-[9px]"))
            );
            assert!(v.thumb_class.as_deref().is_some_and(|c| {
                c.contains("rounded-full")
                    && c.contains("bg-foreground/20")
                    && c.contains("hover:bg-foreground/40")
            }));
            let h = theme.horizontal.expect("horizontal scrollbar look");
            assert!(
                h.class
                    .as_deref()
                    .is_some_and(|c| c.contains("bg-transparent") && c.contains("h-[8px]"))
            );
            assert!(
                h.thumb_class
                    .as_deref()
                    .is_some_and(|c| c.contains("rounded-full") && c.contains("bg-foreground/20"))
            );
        }
    }
}

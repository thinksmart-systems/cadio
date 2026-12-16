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
const HISTORY_HEIGHT: f32 = 36.;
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

    /// Apply Cadio's default design tokens to the active NSH core without rebuilding views.
    pub fn apply_default() {
        nsh_core::element::set_tokens(default_tokens());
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
                assert_color_matches(parsed.popover, dark, legacy.card);
                assert_color_matches(parsed.secondary, dark, legacy.chip);
                assert_color_matches(parsed.muted, dark, legacy.card_header);
                assert_color_matches(parsed.muted_foreground, dark, legacy.muted);
                assert_color_matches(parsed.accent, dark, legacy.accent);
                assert_color_matches(parsed.accent_foreground, dark, legacy.on_accent);
                assert_color_matches(parsed.border, dark, legacy.card_border);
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
            }

            for key in [
                "ely-led-off",
                "ely-inverse",
                "ely-inverse-foreground",
                "ely-inverse-accent",
                "ely-inverse-line",
                "ely-signal",
                "ely-disabled",
                "ely-hatch",
            ] {
                assert!(
                    parsed.color(key).is_some(),
                    "default theme.json must define required ely-nsh-base token `{key}`"
                );
            }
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
    }
}

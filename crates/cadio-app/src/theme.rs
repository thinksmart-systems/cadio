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
    /// The application bar: the darkest chrome in either presentation.
    pub app_bar: Rgba,
    /// Pills and fields on the application bar.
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

/// Both presentations share one type scale. At the 2x display this shell is
/// verified on, these are 17, 19, 21, 23 and 25 device pixels.
const TYPE: [f32; 5] = [8.5, 9.5, 10.5, 11.5, 12.5];

// Radii are weak on purpose: a professional tool shows structure with hairlines
// and alignment, not with soft shapes.
const START_CARD_WIDTH: f32 = 300.;
const PICKER_WIDTH: f32 = 420.;

const RADIUS_CARD: f32 = 4.;
const RADIUS_CONTROL: f32 = 3.;
const RADIUS_CHIP: f32 = 2.;

/// Row and control metrics. Dense on purpose: a person working all day needs
/// more on screen than they need air around each item.
#[cfg(feature = "nsh-workbench")]
pub(crate) const NATIVE_STATUS_BAR: f32 = 28.;
const APP_BAR_HEIGHT: f32 = 32.;
const TABS_HEIGHT: f32 = 26.;
const RIBBON_HEIGHT: f32 = 68.;
const TILE_WIDTH: f32 = 54.;
const TILE_HEIGHT: f32 = 48.;
const TILE_COMPACT_HEIGHT: f32 = 23.;
const ROW_HEIGHT: f32 = 18.;
const CONTROL_HEIGHT: f32 = 23.;
const STATUS_BAR_HEIGHT: f32 = 20.;
const HISTORY_HEIGHT: f32 = 38.;
const HISTORY_CHIP_HEIGHT: f32 = 24.;
const HISTORY_CHIP_MIN: f32 = 84.;
const HISTORY_CHIP_MAX: f32 = 148.;
const CARD_PADDING: f32 = 6.;
const GAP: f32 = 6.;

/// Shared neutral tones reused across dark and light presentations.
mod neutral {
    pub const WHITE: u32 = 0xffffff;
    pub const SLATE_950: u32 = 0x171d29;
    pub const SLATE_900: u32 = 0x232b3a;
    pub const SLATE_600: u32 = 0x5d6878;
    pub const SLATE_500: u32 = 0x6d7684;
    pub const SLATE_450: u32 = 0x7c8799;
    pub const SLATE_400: u32 = 0x8b95a7;
    pub const SLATE_300: u32 = 0x9aa3b0;
    pub const COOL_200: u32 = 0xe2e7ee;
    pub const COOL_100: u32 = 0xeff2f7;
}

/// Canonical dark-mode neutral ladder (deduplicated from 1-channel-apart grays).
mod dark_palette {
    pub const VIEWPORT: u32 = 0x14161a;
    pub const RECESS: u32 = 0x1a1d22;
    pub const SURFACE: u32 = 0x22252b;
    pub const ELEVATED: u32 = 0x2c3038;
    pub const BORDER: u32 = 0x343943;
    pub const ICON_DARK: u32 = 0x363f4e;
    pub const ICON_FILL: u32 = 0x4a5568;
}

/// Canonical light-mode neutral ladder:
/// - Whites: `#ffffff` (card/on_accent) + `#f4f6f9` (soft chrome/headers)
/// - Cool grays: `#eff2f7` (surface/canvas) + `#e2e7ee` (border/grid) + `#d4dce8` (major grid/fill)
mod light_palette {
    pub const SURFACE_SOFT: u32 = 0xf4f6f9;
    pub const GRID_MAJOR: u32 = 0xd4dce8;
    pub const BODY_FACE: u32 = 0xc3cddc;
    pub const ICON_DARK: u32 = 0xb4c0d2;
}

fn dark() -> Tokens {
    Tokens {
        app_bar: rgb(neutral::SLATE_950),
        app_bar_alt: rgb(neutral::SLATE_900),
        app_bar_ink: rgb(neutral::COOL_200),
        app_bar_dim: rgb(neutral::SLATE_400),

        viewport: rgb(dark_palette::VIEWPORT),
        grid_minor: rgb(dark_palette::RECESS),
        grid_major: rgb(dark_palette::SURFACE),
        sketch_grid: rgb(0x2a2b28),

        card: rgb(dark_palette::SURFACE),
        status: rgb(dark_palette::RECESS),
        card_header: rgb(dark_palette::RECESS),
        card_border: rgb(dark_palette::BORDER),

        ink: rgb(neutral::COOL_100),
        dim: rgb(neutral::SLATE_300),
        muted: rgb(neutral::SLATE_500),

        hover: rgb(dark_palette::ELEVATED),
        pressed: rgb(dark_palette::BORDER),
        chip: rgb(dark_palette::ELEVATED),
        chip_ink: rgb(neutral::SLATE_300),

        accent: rgb(0x3b7bfa),
        on_accent: rgb(neutral::WHITE),
        accent_soft: rgb(0x1e3160),
        accent_ink: rgb(0xbcd3ff),
        rule: rgb(dark_palette::ELEVATED),

        body_face: rgb(neutral::SLATE_300),
        body_edge: rgb(dark_palette::RECESS),
        preview_face: Rgba {
            a: 0.35,
            ..rgb(0x1e3160)
        },

        warning: rgb(0xe0a83c),
        ok: rgb(0x46c17c),
        axis_x: rgb(0xd9534f),
        axis_y: rgb(0x3aa757),
        axis_z: rgb(0x3b7bfa),
        icons: IconPalette {
            base_fill: rgb(dark_palette::ICON_FILL),
            base_light: rgb(neutral::SLATE_500),
            base_dark: rgb(dark_palette::ICON_DARK),
            base_stroke: rgb(neutral::COOL_200),
            accent_fill: rgb(0x4b8bff),
            accent_soft: rgb(0x284785),
            accent_stroke: rgb(0x8cb8ff),
            sketch_stroke: rgb(0x46c17c),
            sketch_fill: rgb(0x1f4936),
            constraint_stroke: rgb(0xf07167),
            guide_stroke: rgb(neutral::SLATE_450),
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
        app_bar: rgb(light_palette::SURFACE_SOFT),
        app_bar_alt: rgb(neutral::COOL_200),
        app_bar_ink: rgb(neutral::SLATE_950),
        app_bar_dim: rgb(neutral::SLATE_600),

        viewport: rgb(neutral::COOL_100),
        grid_minor: rgb(neutral::COOL_200),
        grid_major: rgb(light_palette::GRID_MAJOR),
        sketch_grid: rgb(0xe2e1d9),

        card: rgb(neutral::WHITE),
        status: rgb(light_palette::SURFACE_SOFT),
        card_header: rgb(light_palette::SURFACE_SOFT),
        card_border: rgb(neutral::COOL_200),

        ink: rgb(neutral::SLATE_950),
        dim: rgb(neutral::SLATE_600),
        muted: rgb(neutral::SLATE_400),

        hover: rgb(neutral::COOL_100),
        pressed: rgb(neutral::COOL_200),
        chip: rgb(neutral::COOL_100),
        chip_ink: rgb(neutral::SLATE_500),

        accent: rgb(0x2f6feb),
        on_accent: rgb(neutral::WHITE),
        accent_soft: rgb(0xc9dcfc),
        accent_ink: rgb(0x1a4fb8),
        rule: rgb(neutral::COOL_200),

        body_face: rgb(light_palette::BODY_FACE),
        body_edge: rgb(neutral::SLATE_500),
        preview_face: rgb(0xc4d9fb),

        warning: rgb(0xb5762a),
        ok: rgb(0x2f9e63),
        axis_x: rgb(0xd9534f),
        axis_y: rgb(0x3aa757),
        axis_z: rgb(0x2f6feb),
        icons: IconPalette {
            base_fill: rgb(light_palette::GRID_MAJOR),
            base_light: rgb(neutral::COOL_100),
            base_dark: rgb(light_palette::ICON_DARK),
            base_stroke: rgb(neutral::SLATE_900),
            accent_fill: rgb(0x2f6feb),
            accent_soft: rgb(0xbcd4fb),
            accent_stroke: rgb(0x1a4fb8),
            sketch_stroke: rgb(0x1f8e54),
            sketch_fill: rgb(0xd2f1e0),
            constraint_stroke: rgb(0xd64541),
            guide_stroke: rgb(neutral::SLATE_450),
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
    pub const TITLE: f32 = 18.;
}

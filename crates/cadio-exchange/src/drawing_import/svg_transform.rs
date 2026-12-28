//! 2D affine transform parsing and composition for SVG 1.1 `transform` attributes.
//!
//! Supports all standard SVG 1.1 transform functions (`translate`, `scale`, `rotate`,
//! `skewX`, `skewY`, `matrix`) and accumulates ancestor `<g transform="...">` stacks
//! deterministically.

use std::f64::consts::TAU;

use cadio_kernel::{
    flatten_cubic_bezier_2d, flatten_quadratic_bezier_2d, sample_ellipse_arc_2d,
    svg_arc_to_center_param,
};
use cadio_model::{DrawingImportError, ImportedCurve2D, Point2};

/// Standard SVG 1.1 2D affine transform matrix `[a, b, c, d, e, f]`:
/// `x' = a * x + c * y + e`, `y' = b * x + d * y + f`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Affine2D {
    pub(super) a: f64,
    pub(super) b: f64,
    pub(super) c: f64,
    pub(super) d: f64,
    pub(super) e: f64,
    pub(super) f: f64,
}

impl Default for Affine2D {
    fn default() -> Self {
        Self::identity()
    }
}

impl Affine2D {
    pub(super) const fn identity() -> Self {
        Self {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            e: 0.0,
            f: 0.0,
        }
    }

    /// Compose `self * rhs` (applies `rhs` first, then `self`, matching SVG attribute order).
    pub(super) fn then(self, rhs: Self) -> Self {
        Self {
            a: self.a * rhs.a + self.c * rhs.b,
            b: self.b * rhs.a + self.d * rhs.b,
            c: self.a * rhs.c + self.c * rhs.d,
            d: self.b * rhs.c + self.d * rhs.d,
            e: self.a * rhs.e + self.c * rhs.f + self.e,
            f: self.b * rhs.e + self.d * rhs.f + self.f,
        }
    }

    pub(super) fn apply(self, pt: [f64; 2]) -> [f64; 2] {
        [
            self.a * pt[0] + self.c * pt[1] + self.e,
            self.b * pt[0] + self.d * pt[1] + self.f,
        ]
    }

    /// Exact largest singular value (`sigma_max`) of the 2x2 linear part `[[a, c], [b, d]]`,
    /// guaranteeing chord-tolerance bounds remain valid under arbitrary rotations, scaling,
    /// and shear (e.g. `matrix(1 0 1 1 0 0)` has `sigma_max = (1 + sqrt(5)) / 2`).
    pub(super) fn max_linear_scale(self) -> f64 {
        let p = self.a * self.a + self.b * self.b;
        let r = self.c * self.c + self.d * self.d;
        let q = self.a * self.c + self.b * self.d;
        let sigma_max = (0.5 * ((p + r) + (p - r).hypot(2.0 * q))).max(0.0).sqrt();
        sigma_max.max(1e-9)
    }

    /// Returns `Some(scale)` when the linear part is an isotropic similarity (preserves circles).
    pub(super) fn uniform_scale(self) -> Option<f64> {
        let sx = self.a.hypot(self.b);
        let sy = self.c.hypot(self.d);
        if sx <= 1e-12 || sy <= 1e-12 {
            return None;
        }
        let dot = self.a * self.c + self.b * self.d;
        let max_s = sx.max(sy);
        if (sx - sy).abs() <= 1e-6 * max_s && dot.abs() <= 1e-6 * max_s * max_s {
            Some(0.5 * (sx + sy))
        } else {
            None
        }
    }

    fn translate(tx: f64, ty: f64) -> Self {
        Self {
            e: tx,
            f: ty,
            ..Self::identity()
        }
    }

    fn scale(sx: f64, sy: f64) -> Self {
        Self {
            a: sx,
            d: sy,
            ..Self::identity()
        }
    }

    fn rotate(deg: f64) -> Self {
        let (s, c) = deg.to_radians().sin_cos();
        Self {
            a: c,
            b: s,
            c: -s,
            d: c,
            e: 0.0,
            f: 0.0,
        }
    }
}

/// Parse an SVG 1.1 `transform="..."` attribute list left-to-right into a composed [`Affine2D`].
pub(super) fn parse_svg_transform(raw: &str, line: usize) -> Result<Affine2D, DrawingImportError> {
    let mut acc = Affine2D::identity();
    let mut rest = raw.trim();
    while !rest.is_empty() {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
        if rest.is_empty() {
            break;
        }
        let Some(open) = rest.find('(') else {
            return Err(DrawingImportError::Malformed {
                line,
                what: format!("invalid SVG transform `{raw}`"),
            });
        };
        let op = rest[..open].trim();
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find(')') else {
            return Err(DrawingImportError::Malformed {
                line,
                what: format!("unterminated SVG transform `{op}(...`"),
            });
        };
        let args_str = &after_open[..close];
        let nums: Result<Vec<f64>, _> = args_str
            .split(|c: char| c.is_ascii_whitespace() || c == ',')
            .filter(|s| !s.is_empty())
            .map(str::parse::<f64>)
            .collect();
        let nums = nums.map_err(|_| DrawingImportError::Malformed {
            line,
            what: format!("non-numeric argument in SVG transform `{op}({args_str})`"),
        })?;
        if nums.iter().any(|v| !v.is_finite()) {
            return Err(DrawingImportError::Malformed {
                line,
                what: format!("non-finite argument in SVG transform `{op}`"),
            });
        }
        let step = match op {
            "translate" => match nums.as_slice() {
                [tx] => Affine2D::translate(*tx, 0.0),
                [tx, ty] => Affine2D::translate(*tx, *ty),
                _ => {
                    return Err(DrawingImportError::Malformed {
                        line,
                        what: format!("SVG translate() expects 1 or 2 args, got {}", nums.len()),
                    });
                }
            },
            "scale" => match nums.as_slice() {
                [s] => Affine2D::scale(*s, *s),
                [sx, sy] => Affine2D::scale(*sx, *sy),
                _ => {
                    return Err(DrawingImportError::Malformed {
                        line,
                        what: format!("SVG scale() expects 1 or 2 args, got {}", nums.len()),
                    });
                }
            },
            "rotate" => match nums.as_slice() {
                [deg] => Affine2D::rotate(*deg),
                [deg, cx, cy] => Affine2D::translate(*cx, *cy)
                    .then(Affine2D::rotate(*deg))
                    .then(Affine2D::translate(-*cx, -*cy)),
                _ => {
                    return Err(DrawingImportError::Malformed {
                        line,
                        what: format!("SVG rotate() expects 1 or 3 args, got {}", nums.len()),
                    });
                }
            },
            "skewX" => match nums.as_slice() {
                [deg] => Affine2D {
                    c: deg.to_radians().tan(),
                    ..Affine2D::identity()
                },
                _ => {
                    return Err(DrawingImportError::Malformed {
                        line,
                        what: format!("SVG skewX() expects 1 arg, got {}", nums.len()),
                    });
                }
            },
            "skewY" => match nums.as_slice() {
                [deg] => Affine2D {
                    b: deg.to_radians().tan(),
                    ..Affine2D::identity()
                },
                _ => {
                    return Err(DrawingImportError::Malformed {
                        line,
                        what: format!("SVG skewY() expects 1 arg, got {}", nums.len()),
                    });
                }
            },
            "matrix" => match nums.as_slice() {
                [a, b, c, d, e, f] => Affine2D {
                    a: *a,
                    b: *b,
                    c: *c,
                    d: *d,
                    e: *e,
                    f: *f,
                },
                _ => {
                    return Err(DrawingImportError::Malformed {
                        line,
                        what: format!("SVG matrix() expects 6 args, got {}", nums.len()),
                    });
                }
            },
            other => {
                return Err(DrawingImportError::Malformed {
                    line,
                    what: format!("unsupported SVG transform function `{other}`"),
                });
            }
        };
        acc = acc.then(step);
        rest = &after_open[close + 1..];
    }
    Ok(acc)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AlignAxis {
    Min,
    Mid,
    Max,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PreserveAspectRatio {
    None,
    Align {
        x: AlignAxis,
        y: AlignAxis,
        slice: bool,
    },
}

impl Default for PreserveAspectRatio {
    fn default() -> Self {
        Self::Align {
            x: AlignAxis::Mid,
            y: AlignAxis::Mid,
            slice: false,
        }
    }
}

/// Parse an SVG 1.1 `preserveAspectRatio` attribute (e.g. `"xMidYMid meet"`, `"none"`,
/// `"xMaxYMin slice"`, with optional leading `"defer"`).
pub(super) fn parse_preserve_aspect_ratio(
    raw: &str,
    line: usize,
) -> Result<PreserveAspectRatio, DrawingImportError> {
    let mut parts = raw.split_ascii_whitespace();
    let Some(first) = parts.next() else {
        return Ok(PreserveAspectRatio::default());
    };
    let align_tok = if first == "defer" {
        parts.next().unwrap_or("xMidYMid")
    } else {
        first
    };
    if align_tok == "none" {
        if parts.next().is_some() {
            return Err(DrawingImportError::Malformed {
                line,
                what: format!("unexpected token after `none` in preserveAspectRatio `{raw}`"),
            });
        }
        return Ok(PreserveAspectRatio::None);
    }
    let (x, y) = match align_tok {
        "xMinYMin" => (AlignAxis::Min, AlignAxis::Min),
        "xMidYMin" => (AlignAxis::Mid, AlignAxis::Min),
        "xMaxYMin" => (AlignAxis::Max, AlignAxis::Min),
        "xMinYMid" => (AlignAxis::Min, AlignAxis::Mid),
        "xMidYMid" => (AlignAxis::Mid, AlignAxis::Mid),
        "xMaxYMid" => (AlignAxis::Max, AlignAxis::Mid),
        "xMinYMax" => (AlignAxis::Min, AlignAxis::Max),
        "xMidYMax" => (AlignAxis::Mid, AlignAxis::Max),
        "xMaxYMax" => (AlignAxis::Max, AlignAxis::Max),
        other => {
            return Err(DrawingImportError::Malformed {
                line,
                what: format!("invalid SVG preserveAspectRatio alignment `{other}`"),
            });
        }
    };
    let slice = match parts.next() {
        None | Some("meet") => false,
        Some("slice") => true,
        Some(other) => {
            return Err(DrawingImportError::Malformed {
                line,
                what: format!("invalid SVG preserveAspectRatio meetOrSlice `{other}`"),
            });
        }
    };
    if parts.next().is_some() {
        return Err(DrawingImportError::Malformed {
            line,
            what: format!("trailing tokens in SVG preserveAspectRatio `{raw}`"),
        });
    }
    Ok(PreserveAspectRatio::Align { x, y, slice })
}

/// Complete SVG 1.1 viewport-to-sheet-mm mapping combining `width`, `height`, `viewBox`,
/// and `preserveAspectRatio` (`meet` / `slice` / `none`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SvgViewport {
    pub(super) width_mm: f64,
    pub(super) height_mm: f64,
    pub(super) sx: f64,
    pub(super) sy: f64,
    pub(super) tx_mm: f64,
    pub(super) ty_mm: f64,
    pub(super) vb_x: f64,
    pub(super) vb_y: f64,
}

impl SvgViewport {
    pub(super) fn default_a4(mm_per_px: f64) -> Self {
        Self {
            width_mm: 297.0,
            height_mm: 210.0,
            sx: mm_per_px,
            sy: mm_per_px,
            tx_mm: 0.0,
            ty_mm: 0.0,
            vb_x: 0.0,
            vb_y: 0.0,
        }
    }

    pub(super) fn from_svg_attrs(
        w_mm: Option<f64>,
        h_mm: Option<f64>,
        view_box: Option<[f64; 4]>,
        par: PreserveAspectRatio,
        mm_per_px: f64,
        line: usize,
    ) -> Result<Self, DrawingImportError> {
        if let Some(w) = w_mm
            && w <= 0.0
        {
            return Err(DrawingImportError::Malformed {
                line,
                what: "SVG width must be positive".to_owned(),
            });
        }
        if let Some(h) = h_mm
            && h <= 0.0
        {
            return Err(DrawingImportError::Malformed {
                line,
                what: "SVG height must be positive".to_owned(),
            });
        }

        let Some([vx, vy, vw, vh]) = view_box else {
            return Ok(Self {
                width_mm: w_mm.unwrap_or(297.0),
                height_mm: h_mm.unwrap_or(210.0),
                sx: mm_per_px,
                sy: mm_per_px,
                tx_mm: 0.0,
                ty_mm: 0.0,
                vb_x: 0.0,
                vb_y: 0.0,
            });
        };

        let (width_mm, height_mm) = match (w_mm, h_mm) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, w * (vh / vw)),
            (None, Some(h)) => (h * (vw / vh), h),
            (None, None) => (vw, vh),
        };

        let raw_sx = width_mm / vw;
        let raw_sy = height_mm / vh;
        let (sx, sy, tx_mm, ty_mm) = match par {
            PreserveAspectRatio::None => (raw_sx, raw_sy, 0.0, 0.0),
            PreserveAspectRatio::Align { x, y, slice } => {
                let s = if slice {
                    raw_sx.max(raw_sy)
                } else {
                    raw_sx.min(raw_sy)
                };
                let tx = match x {
                    AlignAxis::Min => 0.0,
                    AlignAxis::Mid => 0.5 * (width_mm - vw * s),
                    AlignAxis::Max => width_mm - vw * s,
                };
                let ty = match y {
                    AlignAxis::Min => 0.0,
                    AlignAxis::Mid => 0.5 * (height_mm - vh * s),
                    AlignAxis::Max => height_mm - vh * s,
                };
                (s, s, tx, ty)
            }
        };

        Ok(Self {
            width_mm,
            height_mm,
            sx,
            sy,
            tx_mm,
            ty_mm,
            vb_x: vx,
            vb_y: vy,
        })
    }

    /// Affine transform from SVG user units directly into Y-down viewport millimetres.
    pub(super) fn to_mm_affine(self) -> Affine2D {
        Affine2D {
            a: self.sx,
            b: 0.0,
            c: 0.0,
            d: self.sy,
            e: self.tx_mm - self.sx * self.vb_x,
            f: self.ty_mm - self.sy * self.vb_y,
        }
    }

    /// Map a point already in Y-down viewport millimetres into Y-up sheet millimetres.
    pub(super) fn mm_down_to_sheet(self, pt_mm_down: [f64; 2]) -> [f64; 2] {
        [pt_mm_down[0], self.height_mm - pt_mm_down[1]]
    }

    /// Map a user-space point through `xform` and this viewport into Y-up sheet millimetres.
    pub(super) fn map_user_point(self, xform: Affine2D, pt: [f64; 2]) -> [f64; 2] {
        let total = self.to_mm_affine().then(xform);
        self.mm_down_to_sheet(total.apply(pt))
    }

    pub(super) fn avg_user_to_mm(self) -> f64 {
        0.5 * (self.sx + self.sy)
    }
}

/// Extract a CSS property value from an inline `style="..."` attribute, honoring last-wins
/// cascade order and `!important` precedence.
pub(super) fn inline_css_prop<'a>(style: &'a str, target_prop: &str) -> Option<&'a str> {
    let mut normal: Option<&'a str> = None;
    let mut important: Option<&'a str> = None;
    for decl in style.split(';') {
        let Some((key, raw_val)) = decl.split_once(':') else {
            continue;
        };
        if !key.trim().eq_ignore_ascii_case(target_prop) {
            continue;
        }
        let trimmed = raw_val.trim();
        let lower = trimmed.to_ascii_lowercase();
        if let Some(pos) = lower.rfind("!important") {
            let val = trimmed[..pos].trim();
            if !val.is_empty() {
                important = Some(val);
            }
        } else if !trimmed.is_empty() {
            normal = Some(trimmed);
        }
    }
    important.or(normal)
}

/// Resolve effective `(display_none, visible)` flags for an SVG element, giving inline CSS
/// `style` declarations precedence over presentation attributes and preserving `display:none`
/// subtree inheritance.
pub(super) fn resolve_svg_visibility_attrs(
    parent_display_none: bool,
    parent_visible: bool,
    attrs: &std::collections::BTreeMap<String, String>,
) -> (bool, bool) {
    let style = attrs.get("style").map(String::as_str);
    let display = style
        .and_then(|s| inline_css_prop(s, "display"))
        .or_else(|| attrs.get("display").map(String::as_str));
    let opacity_zero = style
        .and_then(|s| inline_css_prop(s, "opacity"))
        .or_else(|| attrs.get("opacity").map(String::as_str))
        .map(str::trim)
        .and_then(|raw| {
            raw.strip_suffix('%')
                .unwrap_or(raw)
                .trim()
                .parse::<f64>()
                .ok()
        })
        .is_some_and(|v| v.is_finite() && v <= 0.0);
    let display_none = parent_display_none
        || display.is_some_and(|v| v.trim().eq_ignore_ascii_case("none"))
        || opacity_zero;

    let visibility = style
        .and_then(|s| inline_css_prop(s, "visibility"))
        .or_else(|| attrs.get("visibility").map(String::as_str));
    let visible = match visibility.map(str::trim) {
        Some(v) if v.eq_ignore_ascii_case("hidden") || v.eq_ignore_ascii_case("collapse") => false,
        Some(v) if v.eq_ignore_ascii_case("visible") => true,
        _ => parent_visible,
    };
    (display_none, visible)
}

/// Build the W3C SVG 1.1 Section 9.2 path `d` string for a rounded `<rect>`.
pub(super) fn rounded_rect_path_d(x: f64, y: f64, w: f64, h: f64, rx: f64, ry: f64) -> String {
    let mut d = format!("M {:.12} {:.12}", x + rx, y);
    let sides = [
        (
            w - 2.0 * rx > 1e-9,
            format!(" H {:.12}", x + w - rx),
            x + w,
            y + ry,
        ),
        (
            h - 2.0 * ry > 1e-9,
            format!(" V {:.12}", y + h - ry),
            x + w - rx,
            y + h,
        ),
        (
            w - 2.0 * rx > 1e-9,
            format!(" H {:.12}", x + rx),
            x,
            y + h - ry,
        ),
        (h - 2.0 * ry > 1e-9, format!(" V {:.12}", y + ry), x + rx, y),
    ];
    for (has_edge, edge_cmd, ax, ay) in sides {
        if has_edge {
            d.push_str(&edge_cmd);
        }
        d.push_str(&format!(" A {rx:.12} {ry:.12} 0 0 1 {ax:.12} {ay:.12}"));
    }
    d.push_str(" Z");
    d
}

/// Derive transformed text height scale (sheet mm per user unit) and counter-clockwise Y-up
/// rotation angle (degrees) from the combined viewport + element affine transform, enforcing
/// orientation-preserving similarity (equal column norms, orthogonal axes, positive determinant).
pub(super) fn svg_text_scale_and_rotation(total: Affine2D) -> Result<(f64, f64), String> {
    let sx = total.a.hypot(total.b);
    let sy = total.c.hypot(total.d);
    let det = total.a * total.d - total.b * total.c;
    if !sx.is_finite() || !sy.is_finite() || !det.is_finite() || sx <= 1e-12 || sy <= 1e-12 {
        return Err(
            "degenerate <text> transform cannot be represented as a 2D CAD text note; skipped"
                .to_owned(),
        );
    }
    if det <= 0.0 {
        return Err(
            "reflected/mirrored <text> transform cannot be represented without altering glyph orientation; skipped"
                .to_owned(),
        );
    }
    let ortho_cos = (total.a * total.c + total.b * total.d).abs() / (sx * sy);
    if ortho_cos > 1e-4 {
        return Err(
            "sheared/skewed <text> transform cannot be represented without losing glyph shear; skipped"
                .to_owned(),
        );
    }
    if (sx - sy).abs() > 1e-4 * sx.max(sy) {
        return Err(format!(
            "nonuniform <text> scale ({sx:.4} vs {sy:.4}) cannot be represented without losing glyph stretch; skipped"
        ));
    }
    let text_scale = 0.5 * (sx + sy);
    let raw_rot = (-total.b).atan2(total.a).to_degrees();
    let rot_deg = if raw_rot.is_finite() && raw_rot.abs() > 1e-6 {
        raw_rot
    } else {
        0.0
    };
    Ok((text_scale, rot_deg))
}

pub(super) struct ResolvedSvgTextPlacement {
    pub(super) text_scale: f64,
    pub(super) rot_deg: f64,
    pub(super) font_user: f64,
    pub(super) font_mm: f64,
    pub(super) cursor_user: [f64; 2],
    pub(super) pos_mm: [f64; 2],
    pub(super) text_anchor: Option<String>,
}

/// Validate and resolve a `<text>` element's similarity transform, font size, anchor, and
/// scalar `(x, y, dx, dy)` placement in one pass.
pub(super) fn resolve_svg_text_placement(
    viewport: SvgViewport,
    elem_xform: Affine2D,
    attrs: &std::collections::BTreeMap<String, String>,
    parent_font_user: &Result<Option<f64>, String>,
    parent_anchor: Option<&str>,
    line: usize,
) -> Result<ResolvedSvgTextPlacement, String> {
    let (text_scale, rot_deg) =
        svg_text_scale_and_rotation(viewport.to_mm_affine().then(elem_xform))?;
    let default_font_user = if text_scale > 1e-12 {
        3.0 / text_scale
    } else {
        3.0
    };
    let font_user =
        resolve_svg_font_size(attrs, parent_font_user, line)?.unwrap_or(default_font_user);
    let [opt_x, opt_y, opt_dx, opt_dy] = resolve_svg_text_offsets(attrs, font_user, line)?;
    let ux = opt_x.unwrap_or(0.0) + opt_dx.unwrap_or(0.0);
    let uy = opt_y.unwrap_or(0.0) + opt_dy.unwrap_or(0.0);
    Ok(ResolvedSvgTextPlacement {
        text_scale,
        rot_deg,
        font_user,
        font_mm: font_user * text_scale,
        cursor_user: [ux, uy],
        pos_mm: viewport.map_user_point(elem_xform, [ux, uy]),
        text_anchor: resolve_svg_text_anchor(attrs, parent_anchor),
    })
}

/// Return `Some((property, value))` when an SVG element carries an active (non-`"none"`)
/// `clip-path`, `mask`, or `filter` via inline CSS `style` or presentation attribute. Inline CSS
/// `style` takes precedence over the corresponding presentation attribute.
pub(super) fn svg_unmapped_clip_or_mask(
    attrs: &std::collections::BTreeMap<String, String>,
) -> Option<(&'static str, String)> {
    let style = attrs.get("style").map(String::as_str);
    for prop in ["clip-path", "mask", "filter"] {
        let effective = style
            .and_then(|s| inline_css_prop(s, prop))
            .or_else(|| attrs.get(prop).map(String::as_str))
            .map(str::trim);
        if let Some(val) = effective
            && !val.is_empty()
            && !val.eq_ignore_ascii_case("none")
        {
            return Some((prop, val.to_owned()));
        }
    }
    None
}

pub(super) const MM_PER_INCH: f64 = 25.4;
pub(super) const MM_PER_PX: f64 = MM_PER_INCH / 96.0;

pub(super) fn parse_css_len_mm(raw: &str, line: usize) -> Result<f64, DrawingImportError> {
    let s = raw.trim();
    let (num_str, factor) = if let Some(n) = s.strip_suffix("mm") {
        (n, 1.0)
    } else if let Some(n) = s.strip_suffix("cm") {
        (n, 10.0)
    } else if let Some(n) = s.strip_suffix("in") {
        (n, MM_PER_INCH)
    } else if let Some(n) = s.strip_suffix("pt") {
        (n, MM_PER_INCH / 72.0)
    } else if let Some(n) = s.strip_suffix("pc") {
        (n, MM_PER_INCH / 6.0)
    } else if let Some(n) = s.strip_suffix("px") {
        (n, MM_PER_PX)
    } else if let Some(n) = s.strip_suffix('m') {
        (n, 1000.0)
    } else {
        (s, MM_PER_PX)
    };
    let val = num_str
        .trim()
        .parse::<f64>()
        .map_err(|_| DrawingImportError::Malformed {
            line,
            what: format!("invalid SVG length `{raw}`"),
        })?;
    if !val.is_finite() {
        return Err(DrawingImportError::Malformed {
            line,
            what: format!("non-finite SVG length `{raw}`"),
        });
    }
    Ok(val * factor)
}

pub(super) fn parse_view_box(raw: &str, line: usize) -> Result<[f64; 4], DrawingImportError> {
    let nums: Result<Vec<f64>, _> = raw
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(str::parse::<f64>)
        .collect();
    let nums = nums.map_err(|_| DrawingImportError::Malformed {
        line,
        what: format!("invalid SVG viewBox `{raw}`"),
    })?;
    if nums.len() != 4 || nums.iter().any(|v| !v.is_finite()) || nums[2] <= 0.0 || nums[3] <= 0.0 {
        return Err(DrawingImportError::Malformed {
            line,
            what: format!(
                "SVG viewBox must have 4 finite numbers with positive width/height: `{raw}`"
            ),
        });
    }
    Ok([nums[0], nums[1], nums[2], nums[3]])
}

pub(super) fn parse_coord(
    raw: Option<&String>,
    _user_to_mm: f64,
    default: f64,
    line: usize,
) -> Result<f64, DrawingImportError> {
    let Some(s) = raw else {
        return Ok(default);
    };
    let trimmed = s.trim();
    if let Ok(v) = trimmed.parse::<f64>()
        && v.is_finite()
    {
        return Ok(v);
    }
    // Per W3C SVG 1.1 Section 7.10, CSS length units on coordinate attributes convert directly
    // into local user units (`1px = 1 user unit`, `1mm = 96/25.4 user units`) so the enclosing
    // `viewBox` and `transform` scale them exactly once.
    let mm = parse_css_len_mm(trimmed, line)?;
    Ok(mm / MM_PER_PX)
}

pub(super) fn parse_points(raw: &str, line: usize) -> Result<Vec<[f64; 2]>, DrawingImportError> {
    let nums: Result<Vec<f64>, _> = raw
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(str::parse::<f64>)
        .collect();
    let nums = nums.map_err(|_| DrawingImportError::Malformed {
        line,
        what: format!("invalid SVG points list `{raw}`"),
    })?;
    if !nums.len().is_multiple_of(2) || nums.iter().any(|v| !v.is_finite()) {
        return Err(DrawingImportError::Malformed {
            line,
            what: "SVG points list must contain finite coordinate pairs".to_owned(),
        });
    }
    Ok(nums.as_chunks::<2>().0.to_vec())
}

pub(super) fn parse_hex_color(raw: &str) -> Option<[u8; 3]> {
    let hex = raw.trim().strip_prefix('#')?;
    if hex.len() == 6 {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some([r, g, b])
    } else {
        None
    }
}

pub(super) fn extract_numeric_mm(text: &str) -> Option<f64> {
    let cleaned: String = text
        .chars()
        .skip_while(|c| !c.is_ascii_digit() && *c != '.')
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    cleaned.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Parse a single scalar `<tspan>` positioning attribute (`x`, `y`, `dx`, or `dy`) in local user
/// units (supporting CSS units and `em` relative to `font_user_units`). Returns `Ok(None)` when
/// the attribute is absent, or `Err(multi_list_reason)` when the attribute contains a per-glyph
/// coordinate list or unsupported unit (`%`, `ex`, etc.).
pub(super) fn parse_single_tspan_coord(
    raw: Option<&String>,
    font_user_units: f64,
    line: usize,
) -> Result<Option<f64>, String> {
    let Some(val) = raw else {
        return Ok(None);
    };
    let tokens: Vec<&str> = val
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .collect();
    if tokens.is_empty() {
        return Ok(None);
    }
    if tokens.len() > 1 {
        return Err(format!("per-glyph coordinate list `{val}`"));
    }
    let tok = tokens[0];
    if let Some(num) = tok.strip_suffix("em")
        && let Ok(v) = num.trim().parse::<f64>()
        && v.is_finite()
    {
        return Ok(Some(v * font_user_units));
    }
    parse_coord(Some(&tok.to_owned()), 1.0, 0.0, line)
        .map(Some)
        .map_err(|_| format!("unsupported coordinate `{tok}`"))
}

/// Resolve scalar `(x, y, dx, dy)` positioning attributes on `<text>` in local user units,
/// rejecting per-glyph coordinate lists, unsupported units, and the per-glyph `rotate` attribute
/// with an explicit diagnostic reason.
pub(super) fn resolve_svg_text_offsets(
    attrs: &std::collections::BTreeMap<String, String>,
    font_user_units: f64,
    line: usize,
) -> Result<[Option<f64>; 4], String> {
    if attrs.contains_key("rotate") {
        return Err(
            "<text> with per-glyph `rotate` attribute is unsupported; skipped without silently dropping rotation"
                .to_owned(),
        );
    }
    let parse_one = |name: &str| {
        parse_single_tspan_coord(attrs.get(name), font_user_units, line).map_err(|e| {
            format!("<text> `{name}` ({e}) cannot be resolved to a single text anchor; skipped")
        })
    };
    Ok([
        parse_one("x")?,
        parse_one("y")?,
        parse_one("dx")?,
        parse_one("dy")?,
    ])
}

/// Parse an SVG `<path d="...">` into exact lines/arcs/polylines plus tolerance-bounded
/// flattened Bézier and elliptical-arc polylines.
pub(super) fn parse_svg_path_curves(
    d: &str,
    xform: Affine2D,
    viewport: SvgViewport,
    chord_tol_mm: f64,
    line: usize,
) -> Result<(Vec<ImportedCurve2D>, Option<f64>), DrawingImportError> {
    let tokens = tokenize_path_d(d);
    let mut i = 0usize;
    let mut cur = [0.0_f64, 0.0_f64];
    let mut start = [0.0_f64, 0.0_f64];
    let mut cmd: Option<char> = None;
    let mut curves = Vec::new();
    let mut approx_err: Option<f64> = None;
    let mut record_approx = |err_mm: f64| {
        approx_err = Some(match approx_err {
            Some(prev) => prev.max(err_mm),
            None => err_mm,
        });
    };

    let total = viewport.to_mm_affine().then(xform);
    let map = |p: [f64; 2]| viewport.mm_down_to_sheet(total.apply(p));
    let next_num = |idx: &mut usize| -> Result<f64, DrawingImportError> {
        let tok = tokens
            .get(*idx)
            .ok_or_else(|| DrawingImportError::Malformed {
                line,
                what: "unexpected end of SVG path coordinates".to_owned(),
            })?;
        *idx += 1;
        tok.parse::<f64>()
            .map_err(|_| DrawingImportError::Malformed {
                line,
                what: format!("invalid SVG path number `{tok}`"),
            })
    };

    while i < tokens.len() {
        let tok = &tokens[i];
        if tok.len() == 1 && tok.as_bytes()[0].is_ascii_alphabetic() {
            cmd = tok.chars().next();
            i += 1;
        }
        let Some(c) = cmd else {
            return Err(DrawingImportError::Malformed {
                line,
                what: format!("SVG path missing command before `{tok}`"),
            });
        };
        match c {
            'M' | 'm' => {
                let x = next_num(&mut i)?;
                let y = next_num(&mut i)?;
                cur = if c == 'm' {
                    [cur[0] + x, cur[1] + y]
                } else {
                    [x, y]
                };
                start = cur;
                cmd = Some(if c == 'm' { 'l' } else { 'L' });
            }
            'L' | 'l' => {
                let x = next_num(&mut i)?;
                let y = next_num(&mut i)?;
                let next = if c == 'l' {
                    [cur[0] + x, cur[1] + y]
                } else {
                    [x, y]
                };
                curves.push(ImportedCurve2D::Line {
                    start: map(cur),
                    end: map(next),
                });
                cur = next;
            }
            'H' | 'h' => {
                let x = next_num(&mut i)?;
                let next = if c == 'h' {
                    [cur[0] + x, cur[1]]
                } else {
                    [x, cur[1]]
                };
                curves.push(ImportedCurve2D::Line {
                    start: map(cur),
                    end: map(next),
                });
                cur = next;
            }
            'V' | 'v' => {
                let y = next_num(&mut i)?;
                let next = if c == 'v' {
                    [cur[0], cur[1] + y]
                } else {
                    [cur[0], y]
                };
                curves.push(ImportedCurve2D::Line {
                    start: map(cur),
                    end: map(next),
                });
                cur = next;
            }
            'C' | 'c' => {
                let x1 = next_num(&mut i)?;
                let y1 = next_num(&mut i)?;
                let x2 = next_num(&mut i)?;
                let y2 = next_num(&mut i)?;
                let x3 = next_num(&mut i)?;
                let y3 = next_num(&mut i)?;
                let (p1, p2, p3) = if c == 'c' {
                    (
                        [cur[0] + x1, cur[1] + y1],
                        [cur[0] + x2, cur[1] + y2],
                        [cur[0] + x3, cur[1] + y3],
                    )
                } else {
                    ([x1, y1], [x2, y2], [x3, y3])
                };
                let [m0, m1, m2, m3] = [map(cur), map(p1), map(p2), map(p3)];
                let flat = flatten_cubic_bezier_2d(
                    Point2::new(m0[0], m0[1]),
                    Point2::new(m1[0], m1[1]),
                    Point2::new(m2[0], m2[1]),
                    Point2::new(m3[0], m3[1]),
                    chord_tol_mm,
                );
                let pts: Vec<[f64; 2]> = flat.points.into_iter().map(|p| [p.x, p.y]).collect();
                curves.push(ImportedCurve2D::Polyline {
                    points: pts,
                    closed: false,
                });
                cur = p3;
                record_approx(flat.max_achieved_error);
            }
            'Q' | 'q' => {
                let x1 = next_num(&mut i)?;
                let y1 = next_num(&mut i)?;
                let x2 = next_num(&mut i)?;
                let y2 = next_num(&mut i)?;
                let (p1, p2) = if c == 'q' {
                    ([cur[0] + x1, cur[1] + y1], [cur[0] + x2, cur[1] + y2])
                } else {
                    ([x1, y1], [x2, y2])
                };
                let [m0, m1, m2] = [map(cur), map(p1), map(p2)];
                let flat = flatten_quadratic_bezier_2d(
                    Point2::new(m0[0], m0[1]),
                    Point2::new(m1[0], m1[1]),
                    Point2::new(m2[0], m2[1]),
                    chord_tol_mm,
                );
                let pts: Vec<[f64; 2]> = flat.points.into_iter().map(|p| [p.x, p.y]).collect();
                curves.push(ImportedCurve2D::Polyline {
                    points: pts,
                    closed: false,
                });
                cur = p2;
                record_approx(flat.max_achieved_error);
            }
            'A' | 'a' => {
                let rx = next_num(&mut i)?;
                let ry = next_num(&mut i)?;
                let rot_deg = next_num(&mut i)?;
                let large_flag = next_num(&mut i)?;
                let sweep_flag = next_num(&mut i)?;
                let x = next_num(&mut i)?;
                let y = next_num(&mut i)?;
                let next = if c == 'a' {
                    [cur[0] + x, cur[1] + y]
                } else {
                    [x, y]
                };
                if let Some(param) = svg_arc_to_center_param(
                    Point2::new(cur[0], cur[1]),
                    Point2::new(next[0], next[1]),
                    rx,
                    ry,
                    rot_deg,
                    large_flag != 0.0,
                    sweep_flag != 0.0,
                ) {
                    let is_circle = (param.rx - param.ry).abs() <= 1e-6 * param.rx.max(1.0);
                    if is_circle && let Some(uni_mm) = total.uniform_scale() {
                        let center = map([param.center.x, param.center.y]);
                        let p_start = map(cur);
                        let mid_u = param.point_at(param.start_rad + 0.5 * param.sweep_rad);
                        let p_mid = map([mid_u.x, mid_u.y]);
                        let p_end = map(next);
                        let a0 = (p_start[1] - center[1]).atan2(p_start[0] - center[0]);
                        let am = (p_mid[1] - center[1]).atan2(p_mid[0] - center[0]);
                        let a1 = (p_end[1] - center[1]).atan2(p_end[0] - center[0]);
                        let ccw = |from: f64, to: f64| (to - from).rem_euclid(TAU);
                        let (start_angle_rad, end_angle_rad) = if ccw(a0, am) <= ccw(a0, a1) + 1e-9
                        {
                            (a0, a0 + ccw(a0, a1))
                        } else {
                            (a1, a1 + ccw(a1, a0))
                        };
                        curves.push(ImportedCurve2D::Arc {
                            center,
                            radius: param.rx * uni_mm,
                            start_angle_rad,
                            end_angle_rad,
                            ccw: true,
                        });
                    } else {
                        let tol_user = (chord_tol_mm / total.max_linear_scale()).max(1e-9);
                        let flat = sample_ellipse_arc_2d(
                            param.center,
                            param.rx,
                            param.ry,
                            param.rot_rad,
                            param.start_rad,
                            param.sweep_rad,
                            tol_user,
                        );
                        let pts: Vec<[f64; 2]> =
                            flat.points.into_iter().map(|p| map([p.x, p.y])).collect();
                        curves.push(ImportedCurve2D::Polyline {
                            points: pts,
                            closed: false,
                        });
                        record_approx(flat.max_achieved_error * total.max_linear_scale());
                    }
                } else {
                    curves.push(ImportedCurve2D::Line {
                        start: map(cur),
                        end: map(next),
                    });
                }
                cur = next;
            }
            'Z' | 'z' => {
                if (cur[0] - start[0]).hypot(cur[1] - start[1]) > 1e-9 {
                    curves.push(ImportedCurve2D::Line {
                        start: map(cur),
                        end: map(start),
                    });
                }
                cur = start;
                cmd = None;
            }
            other => {
                return Err(DrawingImportError::Malformed {
                    line,
                    what: format!("unsupported SVG path command `{other}`"),
                });
            }
        }
    }
    Ok((curves, approx_err))
}

fn tokenize_path_d(d: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let bytes = d.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() || b == b',' {
            i += 1;
            continue;
        }
        if b.is_ascii_alphabetic() {
            tokens.push((b as char).to_string());
            i += 1;
            continue;
        }
        let start = i;
        if b == b'+' || b == b'-' {
            i += 1;
        }
        let mut saw_dot = false;
        while i < bytes.len() {
            let c = bytes[i];
            if c.is_ascii_digit() {
                i += 1;
            } else if c == b'.' && !saw_dot {
                saw_dot = true;
                i += 1;
            } else if (c == b'e' || c == b'E') && i > start {
                i += 1;
                if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
                    i += 1;
                }
            } else {
                break;
            }
        }
        if i > start {
            tokens.push(d[start..i].to_owned());
        } else {
            i += 1;
        }
    }
    tokens
}

/// Decode XML predefined entities (`&amp;`, `&lt;`, `&gt;`, `&quot;`, `&apos;`) and decimal /
/// hexadecimal numeric character references (`&#...;` / `&#x...;`) in a single non-recursive pass.
pub(super) fn unescape_xml(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_owned();
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after_amp = &rest[amp + 1..];
        if let Some(semi) = after_amp.find(';') {
            let entity = &after_amp[..semi];
            let decoded = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => decode_xml_char_ref(entity),
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after_amp[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after_amp;
    }
    out.push_str(rest);
    out
}

fn decode_xml_char_ref(entity: &str) -> Option<char> {
    let digits = entity.strip_prefix('#')?;
    let code = if let Some(hex) = digits
        .strip_prefix('x')
        .or_else(|| digits.strip_prefix('X'))
    {
        if hex.is_empty() {
            return None;
        }
        u32::from_str_radix(hex, 16).ok()?
    } else {
        if digits.is_empty() {
            return None;
        }
        digits.parse::<u32>().ok()?
    };
    if code == 0 {
        return None;
    }
    char::from_u32(code)
}

/// Resolve an element's inherited or explicit `font-size` in local user units, honoring inline
/// CSS `style` precedence over the presentation attribute, relative `em` and `%` inheritance,
/// and returning an explicit diagnostic error for unsupported values/keywords instead of silently
/// falling back to the inherited size.
pub(super) fn resolve_svg_font_size(
    attrs: &std::collections::BTreeMap<String, String>,
    parent_font_user: &Result<Option<f64>, String>,
    line: usize,
) -> Result<Option<f64>, String> {
    let raw = attrs
        .get("style")
        .and_then(|s| inline_css_prop(s, "font-size"))
        .or_else(|| attrs.get("font-size").map(String::as_str))
        .map(str::trim);
    let Some(val) = raw else {
        return parent_font_user.clone();
    };
    if val.is_empty() || val.eq_ignore_ascii_case("inherit") {
        return parent_font_user.clone();
    }
    if let Some(num) = val.strip_suffix('%') {
        if let Ok(pct) = num.trim().parse::<f64>()
            && pct.is_finite()
            && pct > 0.0
        {
            let base = parent_font_user.clone()?.unwrap_or(16.0);
            return Ok(Some((pct / 100.0) * base));
        }
        return Err(format!(
            "unsupported SVG `font-size` percentage `{val}` cannot be resolved to a physical text height"
        ));
    }
    if let Some(num) = val.strip_suffix("em") {
        if let Ok(mult) = num.trim().parse::<f64>()
            && mult.is_finite()
            && mult > 0.0
        {
            let base = parent_font_user.clone()?.unwrap_or(16.0);
            return Ok(Some(mult * base));
        }
        return Err(format!(
            "unsupported SVG `font-size` em value `{val}` cannot be resolved to a physical text height"
        ));
    }
    if let Ok(v) = parse_coord(Some(&val.to_owned()), 1.0, 0.0, line)
        && v.is_finite()
        && v > 0.0
    {
        return Ok(Some(v));
    }
    Err(format!(
        "unsupported SVG `font-size` value `{val}` cannot be resolved to a physical text height"
    ))
}

/// Resolve an element's inherited or explicit `text-anchor` (`"middle"`, `"end"`, or default
/// `"start"` represented as `None`), honoring inline CSS `style` precedence over presentation
/// attributes.
pub(super) fn resolve_svg_text_anchor(
    attrs: &std::collections::BTreeMap<String, String>,
    parent_anchor: Option<&str>,
) -> Option<String> {
    let raw = attrs
        .get("style")
        .and_then(|s| inline_css_prop(s, "text-anchor"))
        .or_else(|| attrs.get("text-anchor").map(String::as_str))
        .map(str::trim);
    match raw {
        Some(v) if v.eq_ignore_ascii_case("middle") => Some("middle".to_owned()),
        Some(v) if v.eq_ignore_ascii_case("end") => Some("end".to_owned()),
        Some(v) if v.eq_ignore_ascii_case("start") => None,
        _ => parent_anchor.map(str::to_owned),
    }
}

/// Inherited SVG 1.1 stroke/fill paint suppression state honoring inline CSS `style` precedence
/// (including `!important`) over presentation attributes.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct SvgPaintState {
    pub(super) stroke_explicit: bool,
    pub(super) stroke_suppressed: bool,
    pub(super) stroke_opacity_zero: bool,
    pub(super) stroke_width_zero: bool,
    pub(super) fill_suppressed: bool,
    pub(super) fill_opacity_zero: bool,
}

impl SvgPaintState {
    pub(super) fn resolve(self, attrs: &std::collections::BTreeMap<String, String>) -> Self {
        let mut next = self;
        let style = attrs.get("style").map(String::as_str);
        let prop = |name: &str| {
            style
                .and_then(|s| inline_css_prop(s, name))
                .or_else(|| attrs.get(name).map(String::as_str))
                .map(str::trim)
        };
        let is_none_paint =
            |v: &str| v.eq_ignore_ascii_case("none") || v.eq_ignore_ascii_case("transparent");
        let parse_opacity = |v: &str| -> Option<f64> {
            v.strip_suffix('%')
                .unwrap_or(v)
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
        };

        if let Some(v) = prop("stroke")
            && !v.is_empty()
            && !v.eq_ignore_ascii_case("inherit")
        {
            let none = is_none_paint(v);
            next.stroke_suppressed = none;
            next.stroke_explicit = !none;
        }
        if let Some(v) = prop("stroke-opacity")
            && !v.is_empty()
            && !v.eq_ignore_ascii_case("inherit")
            && let Some(op) = parse_opacity(v)
        {
            next.stroke_opacity_zero = op <= 0.0;
        }
        if let Some(v) = prop("stroke-width")
            && !v.is_empty()
            && !v.eq_ignore_ascii_case("inherit")
            && let Ok(w) = parse_css_len_mm(v, 1)
        {
            next.stroke_width_zero = w <= 0.0;
        }
        if let Some(v) = prop("fill")
            && !v.is_empty()
            && !v.eq_ignore_ascii_case("inherit")
        {
            next.fill_suppressed = is_none_paint(v);
        }
        if let Some(v) = prop("fill-opacity")
            && !v.is_empty()
            && !v.eq_ignore_ascii_case("inherit")
            && let Some(op) = parse_opacity(v)
        {
            next.fill_opacity_zero = op <= 0.0;
        }
        next
    }

    /// Return `true` when `local_tag` produces visible paint under this effective paint state.
    pub(super) fn is_element_painted(self, local_tag: &str) -> bool {
        let no_stroke =
            self.stroke_suppressed || self.stroke_opacity_zero || self.stroke_width_zero;
        let no_fill = self.fill_suppressed || self.fill_opacity_zero;
        match local_tag {
            "line" => !no_stroke,
            "rect" | "circle" | "ellipse" | "polyline" | "polygon" | "path" | "text" | "tspan" => {
                !no_fill || (self.stroke_explicit && !no_stroke)
            }
            _ => true,
        }
    }
}

pub(super) fn extract_titleblock_attrs(
    attrs: &std::collections::BTreeMap<String, String>,
    tb: &mut cadio_model::ImportedTitleBlock,
) {
    for (k, v) in attrs {
        if let Some(rest) = k.strip_prefix("data-")
            && rest != "layer"
            && rest != "titleblock"
        {
            tb.insert_tag(rest, v.clone());
        }
    }
}

pub(super) fn ensure_svg_layer(
    layers: &mut std::collections::BTreeMap<String, cadio_model::ImportedLayer>,
    layer: &str,
    semantic: cadio_model::drawing::LinetypeSemantic,
    visible: bool,
) {
    layers
        .entry(layer.to_owned())
        .and_modify(|existing| {
            existing.visible = existing.visible || visible;
        })
        .or_insert_with(|| cadio_model::ImportedLayer {
            name: layer.to_owned(),
            color_rgb: Some([0, 0, 0]),
            aci_color: None,
            linetype_name: "CONTINUOUS".to_owned(),
            semantic,
            visible,
            frozen: false,
        });
}

pub(super) fn find_tag_end(slice: &str) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (idx, b) in slice.bytes().enumerate() {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(idx),
            None => {}
        }
    }
    None
}

pub(super) fn local_tag_name(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, local)| local)
}

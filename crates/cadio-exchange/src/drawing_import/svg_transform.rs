//! 2D affine transform parsing and composition for SVG 1.1 `transform` attributes.
//!
//! Supports all standard SVG 1.1 transform functions (`translate`, `scale`, `rotate`,
//! `skewX`, `skewY`, `matrix`) and accumulates ancestor `<g transform="...">` stacks
//! deterministically.

use cadio_model::DrawingImportError;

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
    let display_none =
        parent_display_none || display.is_some_and(|v| v.trim().eq_ignore_ascii_case("none"));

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
/// rotation angle (degrees) from the combined viewport + element affine transform.
pub(super) fn svg_text_scale_and_rotation(total: Affine2D) -> (f64, f64) {
    let y_scale = total.c.hypot(total.d);
    let text_scale = if y_scale > 1e-12 {
        y_scale
    } else {
        total.max_linear_scale()
    };
    let raw_rot = (-total.b).atan2(total.a).to_degrees();
    let rot_deg = if raw_rot.is_finite() && raw_rot.abs() > 1e-6 {
        raw_rot
    } else {
        0.0
    };
    (text_scale, rot_deg)
}

/// Return `Some((property, value))` when an SVG element carries an active (non-`"none"`)
/// `clip-path` or `mask` via inline CSS `style` or presentation attribute. Inline CSS `style`
/// takes precedence over the corresponding presentation attribute.
pub(super) fn svg_unmapped_clip_or_mask(
    attrs: &std::collections::BTreeMap<String, String>,
) -> Option<(&'static str, String)> {
    let style = attrs.get("style").map(String::as_str);
    for prop in ["clip-path", "mask"] {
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

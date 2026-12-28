//! Inherited SVG 1.1 paint and stroke-dasharray style resolution.
//!
//! Honors inline CSS `style` declarations (including `!important`) over presentation
//! attributes, tracks direct and inherited stroke/fill paint suppression, and handles
//! explicit `stroke-dasharray: none` resets back to solid strokes.

use std::collections::BTreeMap;

use cadio_model::ImportedCurve2D;
use cadio_model::drawing::LinetypeSemantic;

use super::classify_linetype;
use super::svg_transform::inline_css_prop;

/// Inherited SVG 1.1 visibility state separating layout-removing `display: none` from
/// space-occupying `opacity: 0` and overridable `visibility: hidden`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SvgVisState {
    pub(super) display_none: bool,
    pub(super) opacity_zero: bool,
    pub(super) visible: bool,
}

impl Default for SvgVisState {
    fn default() -> Self {
        Self {
            display_none: false,
            opacity_zero: false,
            visible: true,
        }
    }
}

impl SvgVisState {
    pub(super) fn resolve(self, attrs: &BTreeMap<String, String>) -> Self {
        let style = attrs.get("style").map(String::as_str);
        let prop = |name: &str| {
            style
                .and_then(|s| inline_css_prop(s, name))
                .or_else(|| attrs.get(name).map(String::as_str))
                .map(str::trim)
        };
        let display_none =
            self.display_none || prop("display").is_some_and(|v| v.eq_ignore_ascii_case("none"));
        let opacity_zero = self.opacity_zero
            || prop("opacity")
                .and_then(|raw| {
                    raw.strip_suffix('%')
                        .unwrap_or(raw)
                        .trim()
                        .parse::<f64>()
                        .ok()
                })
                .is_some_and(|v| v.is_finite() && v <= 0.0);
        let visible = match prop("visibility") {
            Some(v) if v.eq_ignore_ascii_case("hidden") || v.eq_ignore_ascii_case("collapse") => {
                false
            }
            Some(v) if v.eq_ignore_ascii_case("visible") => true,
            _ => self.visible,
        };
        Self {
            display_none,
            opacity_zero,
            visible,
        }
    }

    pub(super) const fn non_overridably_hidden(self) -> bool {
        self.display_none || self.opacity_zero
    }

    pub(super) const fn is_visible(self) -> bool {
        !self.display_none && !self.opacity_zero && self.visible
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
    pub(super) fn resolve(self, attrs: &BTreeMap<String, String>) -> Self {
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
            let none = is_none_paint(v) || v.eq_ignore_ascii_case("initial");
            next.stroke_suppressed = none;
            next.stroke_explicit = !none;
        }
        if let Some(v) = prop("stroke-opacity")
            && !v.is_empty()
            && !v.eq_ignore_ascii_case("inherit")
        {
            if v.eq_ignore_ascii_case("initial") {
                next.stroke_opacity_zero = false;
            } else if let Some(op) = parse_opacity(v) {
                next.stroke_opacity_zero = op <= 0.0;
            }
        }
        if let Some(v) = prop("stroke-width")
            && !v.is_empty()
            && !v.eq_ignore_ascii_case("inherit")
        {
            if v.eq_ignore_ascii_case("initial") {
                next.stroke_width_zero = false;
            } else if let Some(is_zero) = parse_svg_stroke_width_is_zero(v) {
                next.stroke_width_zero = is_zero;
            }
        }
        if let Some(v) = prop("fill")
            && !v.is_empty()
            && !v.eq_ignore_ascii_case("inherit")
        {
            next.fill_suppressed = !v.eq_ignore_ascii_case("initial") && is_none_paint(v);
        }
        if let Some(v) = prop("fill-opacity")
            && !v.is_empty()
            && !v.eq_ignore_ascii_case("inherit")
        {
            if v.eq_ignore_ascii_case("initial") {
                next.fill_opacity_zero = false;
            } else if let Some(op) = parse_opacity(v) {
                next.fill_opacity_zero = op <= 0.0;
            }
        }
        next
    }

    pub(super) fn has_visible_stroke(self) -> bool {
        self.stroke_explicit
            && !(self.stroke_suppressed || self.stroke_opacity_zero || self.stroke_width_zero)
    }

    pub(super) fn has_visible_fill(self) -> bool {
        !(self.fill_suppressed || self.fill_opacity_zero)
    }

    /// Return `true` when `local_tag` produces visible paint under this effective paint state.
    pub(super) fn is_element_painted(self, local_tag: &str) -> bool {
        match local_tag {
            // SVG 1.1 initial `stroke` is `none` and `<line>` has no interior to fill.
            "line" => self.has_visible_stroke(),
            "rect" | "circle" | "ellipse" | "polyline" | "polygon" | "path" | "text" | "tspan" => {
                self.has_visible_fill() || self.has_visible_stroke()
            }
            _ => true,
        }
    }

    /// Return `true` when curve geometry (`<path>`, `<polyline>`, `<polygon>`) produces visible
    /// paint: either an active stroke or an active fill enclosing nonzero area.
    pub(super) fn is_geometry_painted(self, curves: &[ImportedCurve2D]) -> bool {
        !curves.is_empty()
            && (self.has_visible_stroke()
                || (self.has_visible_fill() && svg_curves_have_fillable_area(curves)))
    }
}

/// Parse an SVG 1.1 `stroke-width` length or percentage (unitless, `%`, `em`, `rem`, `ex`, `ch`,
/// `px`, `mm`, `cm`, `in`, `pt`, `pc`, `m`, viewport units) and return `Some(true)` when it is
/// zero (suppressing stroke paint), `Some(false)` when strictly positive, or `None` when invalid
/// (including negative lengths, which CSS/SVG ignores).
fn parse_svg_stroke_width_is_zero(raw: &str) -> Option<bool> {
    let lower = raw.trim().to_ascii_lowercase();
    let num_str = [
        "vmin", "vmax", "rem", "px", "mm", "cm", "in", "pt", "pc", "em", "ex", "ch", "vw", "vh",
        "%", "m",
    ]
    .iter()
    .find_map(|unit| lower.strip_suffix(unit))
    .unwrap_or(&lower)
    .trim();
    let val = num_str.parse::<f64>().ok()?;
    if !val.is_finite() || val < 0.0 {
        return None;
    }
    Some(val == 0.0)
}

/// Emit parsed SVG `<path>` subpaths into `content` and `report`, evaluating fill/stroke paint
/// visibility independently per explicit `M`/`m`/`Z` subpath so disjoint or vertex-touching
/// zero-area segments never inherit visibility from sibling fillable subpaths.
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_svg_path_subpaths(
    subpaths: Vec<super::svg_transform::SvgPathSubpath>,
    layer: &str,
    sem: LinetypeSemantic,
    vis: SvgVisState,
    paint: SvgPaintState,
    chord_tol: f64,
    line: usize,
    content: &mut cadio_model::ImportedDrawingContent,
    report: &mut cadio_model::DrawingImportReport,
) {
    if !paint.has_visible_stroke()
        && paint.has_visible_fill()
        && has_overlapping_fillable_subpaths(&subpaths)
    {
        if vis.is_visible() {
            report.record_unmapped(
                "<path>",
                layer.to_owned(),
                format!("line:{line}"),
                "overlapping fill-only compound <path> subpaths depend on SVG nonzero/evenodd winding rules; recorded unmapped without emitting ambiguous boundaries",
            );
        }
        return;
    }
    let mut any_painted = false;
    let mut any_visible = false;
    let mut painted_approx: Option<f64> = None;
    for subpath in subpaths {
        let subpath_painted = paint.is_geometry_painted(&subpath.curves);
        let subpath_visible = vis.is_visible() && subpath_painted;
        any_painted |= subpath_painted;
        any_visible |= subpath_visible;
        if subpath_painted && let Some(err_mm) = subpath.approx_err_mm {
            painted_approx = Some(painted_approx.map_or(err_mm, |prev| prev.max(err_mm)));
        }
        for curve in subpath.curves {
            content.entities.push(cadio_model::ImportedDrawingEntity {
                layer: layer.to_owned(),
                linetype: sem,
                curve,
                visible: subpath_visible,
            });
        }
        // Per SVG 1.1 Section 11.3, fill-only open subpaths implicitly close back to their
        // subpath origin when painted.
        if subpath_painted
            && !paint.has_visible_stroke()
            && (subpath.end_mm[0] - subpath.start_mm[0])
                .hypot(subpath.end_mm[1] - subpath.start_mm[1])
                > 1e-6
        {
            content.entities.push(cadio_model::ImportedDrawingEntity {
                layer: layer.to_owned(),
                linetype: sem,
                curve: ImportedCurve2D::Line {
                    start: subpath.end_mm,
                    end: subpath.start_mm,
                },
                visible: subpath_visible,
            });
        }
    }
    super::svg_transform::ensure_svg_layer(&mut content.layers, layer, sem, any_visible);
    if any_painted {
        if let Some(err_mm) = painted_approx {
            record_svg_approx(
                report,
                "path_curve",
                "<path>",
                layer,
                line,
                err_mm,
                chord_tol,
            );
        } else {
            report.record_preserved("path");
        }
    }
}

pub(super) fn record_svg_approx(
    report: &mut cadio_model::DrawingImportReport,
    kind: &str,
    tag: &str,
    layer: &str,
    line: usize,
    achieved_mm: f64,
    chord_tol: f64,
) {
    report.record_approximated(kind, achieved_mm.max(chord_tol));
    if achieved_mm > chord_tol + 1e-6 {
        report.record_unmapped(
            tag,
            layer.to_owned(),
            format!("line:{line}"),
            format!(
                "achieved chord deviation {achieved_mm:.4} mm exceeded requested {chord_tol:.4} mm at subdivision cap"
            ),
        );
    }
}

/// Return `true` when at least two area-enclosing subpaths in `subpaths` have overlapping 2D
/// AABBs, meaning fill-only compound winding (`nonzero`/`evenodd`) can cancel or invert regions.
fn has_overlapping_fillable_subpaths(subpaths: &[super::svg_transform::SvgPathSubpath]) -> bool {
    let aabbs: Vec<([f64; 2], [f64; 2])> = subpaths
        .iter()
        .filter(|sp| svg_curves_have_fillable_area(&sp.curves))
        .filter_map(|sp| subpath_aabb_mm(&sp.curves))
        .collect();
    for i in 0..aabbs.len() {
        let (a_min, a_max) = aabbs[i];
        for &(b_min, b_max) in &aabbs[(i + 1)..] {
            if a_min[0] < b_max[0] - 1e-6
                && b_min[0] < a_max[0] - 1e-6
                && a_min[1] < b_max[1] - 1e-6
                && b_min[1] < a_max[1] - 1e-6
            {
                return true;
            }
        }
    }
    false
}

fn subpath_aabb_mm(curves: &[ImportedCurve2D]) -> Option<([f64; 2], [f64; 2])> {
    let mut min_xy = [f64::INFINITY, f64::INFINITY];
    let mut max_xy = [f64::NEG_INFINITY, f64::NEG_INFINITY];
    let mut include = |p: [f64; 2]| {
        if p[0].is_finite() && p[1].is_finite() {
            min_xy[0] = min_xy[0].min(p[0]);
            min_xy[1] = min_xy[1].min(p[1]);
            max_xy[0] = max_xy[0].max(p[0]);
            max_xy[1] = max_xy[1].max(p[1]);
        }
    };
    for curve in curves {
        match curve {
            ImportedCurve2D::Line { start, end } => {
                include(*start);
                include(*end);
            }
            ImportedCurve2D::Polyline { points, .. } => {
                for &p in points {
                    include(p);
                }
            }
            ImportedCurve2D::Circle { center, radius } => {
                let r = radius.abs();
                include([center[0] - r, center[1] - r]);
                include([center[0] + r, center[1] + r]);
            }
            ImportedCurve2D::Arc {
                center,
                radius,
                start_angle_rad,
                end_angle_rad,
                ccw,
            } => {
                let r = radius.abs();
                let pt = |a: f64| [center[0] + r * a.cos(), center[1] + r * a.sin()];
                include(pt(*start_angle_rad));
                include(pt(*end_angle_rad));
                let tau = std::f64::consts::TAU;
                let s = start_angle_rad.rem_euclid(tau);
                let e = end_angle_rad.rem_euclid(tau);
                let span = if *ccw { e - s } else { s - e }.rem_euclid(tau);
                for k in 0..4 {
                    let a = f64::from(k) * std::f64::consts::FRAC_PI_2;
                    let off = if *ccw { a - s } else { s - a }.rem_euclid(tau);
                    if span <= 1e-9 || off <= span + 1e-9 {
                        include(pt(a));
                    }
                }
            }
        }
    }
    (min_xy[0].is_finite() && max_xy[0].is_finite()).then_some((min_xy, max_xy))
}

/// Return `true` when any connected subpath in `curves` encloses nonzero 2D area under SVG 1.1
/// fill semantics (circles, nonzero-sweep arcs, or polylines/linear chains with nonzero enclosed
/// area or strict self-intersections). Disjoint zero-area segments (e.g. `M10 20 H30`) return
/// `false`.
pub(super) fn svg_curves_have_fillable_area(curves: &[ImportedCurve2D]) -> bool {
    let mut subpath: Vec<[f64; 2]> = Vec::new();
    let flush_subpath = |pts: &mut Vec<[f64; 2]>| -> bool {
        let fillable = subpath_has_area(pts);
        pts.clear();
        fillable
    };
    let push_pt = |pts: &mut Vec<[f64; 2]>, p: [f64; 2]| {
        if pts
            .last()
            .is_none_or(|prev| (prev[0] - p[0]).hypot(prev[1] - p[1]) > 1e-9)
        {
            pts.push(p);
        }
    };
    for curve in curves {
        match curve {
            ImportedCurve2D::Circle { radius, .. } if *radius > 1e-6 => return true,
            ImportedCurve2D::Arc {
                radius,
                start_angle_rad,
                end_angle_rad,
                ..
            } if *radius > 1e-6 && (end_angle_rad - start_angle_rad).abs() > 1e-6 => return true,
            ImportedCurve2D::Line { start, end } => {
                if subpath
                    .last()
                    .is_some_and(|prev| (prev[0] - start[0]).hypot(prev[1] - start[1]) > 1e-6)
                    && flush_subpath(&mut subpath)
                {
                    return true;
                }
                push_pt(&mut subpath, *start);
                push_pt(&mut subpath, *end);
            }
            ImportedCurve2D::Polyline { points, closed } => {
                if let Some(first) = points.first()
                    && subpath
                        .last()
                        .is_some_and(|prev| (prev[0] - first[0]).hypot(prev[1] - first[1]) > 1e-6)
                    && flush_subpath(&mut subpath)
                {
                    return true;
                }
                for &p in points {
                    push_pt(&mut subpath, p);
                }
                if *closed && flush_subpath(&mut subpath) {
                    return true;
                }
            }
            _ => {}
        }
    }
    flush_subpath(&mut subpath)
}

fn subpath_has_area(raw: &[[f64; 2]]) -> bool {
    let mut pts = raw;
    while pts.len() > 1 {
        let first = pts[0];
        let last = pts[pts.len() - 1];
        if (first[0] - last[0]).hypot(first[1] - last[1]) <= 1e-9 {
            pts = &pts[..pts.len() - 1];
        } else {
            break;
        }
    }
    if pts.len() < 3 {
        return false;
    }
    let mut area_2 = 0.0;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        area_2 += a[0] * b[1] - b[0] * a[1];
    }
    if area_2.abs() > 1e-9 {
        return true;
    }
    // Self-intersecting polygons (e.g. symmetric bowties) can cancel in signed shoelace while
    // still enclosing nonzero filled area.
    let n = pts.len();
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        for j in (i + 2)..n {
            if i == 0 && j + 1 == n {
                continue;
            }
            if segments_strictly_intersect(a, b, pts[j], pts[(j + 1) % n]) {
                return true;
            }
        }
    }
    false
}

fn segments_strictly_intersect(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    let orient = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| {
        (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
    };
    let o1 = orient(a, b, c);
    let o2 = orient(a, b, d);
    let o3 = orient(c, d, a);
    let o4 = orient(c, d, b);
    ((o1 > 1e-9 && o2 < -1e-9) || (o1 < -1e-9 && o2 > 1e-9))
        && ((o3 > 1e-9 && o4 < -1e-9) || (o3 < -1e-9 && o4 > 1e-9))
}

/// Inherited SVG 1.1 `stroke-dasharray` state honoring inline CSS `style` precedence
/// (including `!important`) and explicit `"none"` resets back to solid strokes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum SvgDashState {
    /// No explicit `stroke-dasharray` has been declared on this element or its ancestors.
    #[default]
    Unset,
    /// Explicit solid stroke (`stroke-dasharray: none`, `initial`, or zero-gap/zero-sum list),
    /// overriding any inherited dash pattern or dashed/centerline layer default.
    ExplicitSolid,
    /// Explicit non-degenerate dash pattern (e.g. `"4,2"` or `"6,1.5,1.5,1.5"`).
    Pattern(String),
}

impl SvgDashState {
    pub(super) fn resolve(&self, attrs: &BTreeMap<String, String>) -> Self {
        let raw = attrs
            .get("style")
            .and_then(|s| inline_css_prop(s, "stroke-dasharray"))
            .or_else(|| attrs.get("stroke-dasharray").map(String::as_str))
            .map(str::trim);
        let Some(val) = raw else {
            return self.clone();
        };
        if val.is_empty()
            || val.eq_ignore_ascii_case("inherit")
            || val.eq_ignore_ascii_case("unset")
        {
            return self.clone();
        }
        if val.eq_ignore_ascii_case("none") || val.eq_ignore_ascii_case("initial") {
            return Self::ExplicitSolid;
        }
        let Some(nums) = parse_svg_dash_nums(val) else {
            return self.clone();
        };
        let all_zero = nums.iter().all(|&n| n == 0.0);
        let even_zero_gaps = nums.len() >= 2
            && nums.len() % 2 == 0
            && nums.iter().skip(1).step_by(2).all(|&g| g == 0.0);
        if all_zero || even_zero_gaps {
            return Self::ExplicitSolid;
        }
        Self::Pattern(val.to_owned())
    }

    pub(super) fn pattern_str(&self) -> Option<&str> {
        match self {
            Self::Pattern(p) => Some(p.as_str()),
            Self::Unset | Self::ExplicitSolid => None,
        }
    }
}

fn parse_svg_dash_nums(raw: &str) -> Option<Vec<f64>> {
    let mut nums = Vec::new();
    for tok in raw.split(|c: char| c == ',' || c.is_ascii_whitespace()) {
        if tok.is_empty() {
            continue;
        }
        let lower = tok.to_ascii_lowercase();
        let num_str = lower
            .strip_suffix("px")
            .or_else(|| lower.strip_suffix("mm"))
            .or_else(|| lower.strip_suffix("cm"))
            .or_else(|| lower.strip_suffix("in"))
            .or_else(|| lower.strip_suffix("pt"))
            .or_else(|| lower.strip_suffix("pc"))
            .or_else(|| lower.strip_suffix('%'))
            .unwrap_or(&lower);
        let val = num_str.parse::<f64>().ok()?;
        if !val.is_finite() || val < 0.0 {
            return None;
        }
        nums.push(val);
    }
    if nums.is_empty() { None } else { Some(nums) }
}

/// Resolve the effective Cadio [`LinetypeSemantic`] for an SVG element or group from its layer
/// name and inherited/explicit [`SvgDashState`].
pub(super) fn resolve_svg_linetype(layer: &str, dash: &SvgDashState) -> LinetypeSemantic {
    let base = classify_linetype(layer, "", None);
    match dash {
        SvgDashState::Unset => base,
        SvgDashState::ExplicitSolid => match base {
            LinetypeSemantic::HiddenDashed | LinetypeSemantic::Centerline => {
                LinetypeSemantic::VisibleThick
            }
            other => other,
        },
        SvgDashState::Pattern(pattern) => {
            if matches!(
                base,
                LinetypeSemantic::Dimension | LinetypeSemantic::Hatch | LinetypeSemantic::Callout
            ) {
                return base;
            }
            match parse_svg_dash_nums(pattern) {
                Some(nums) if nums.len() >= 3 => LinetypeSemantic::Centerline,
                Some(_) => LinetypeSemantic::HiddenDashed,
                None => base,
            }
        }
    }
}

/// Inherited SVG 1.1 Section 10 text-layout properties (`writing-mode`, `dominant-baseline`,
/// `direction`, `letter-spacing`, `word-spacing`, `kerning`, `glyph-orientation-horizontal`,
/// `glyph-orientation-vertical`) honoring inline CSS `style` precedence (`!important`),
/// `inherit`, `initial`, and child resets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct SvgTextLayoutState {
    pub(super) writing_mode: Option<String>,
    pub(super) dominant_baseline: Option<String>,
    pub(super) direction: Option<String>,
    pub(super) letter_spacing: Option<String>,
    pub(super) word_spacing: Option<String>,
    pub(super) kerning: Option<String>,
    pub(super) glyph_orientation_horizontal: Option<String>,
    pub(super) glyph_orientation_vertical: Option<String>,
}

fn is_svg_zero_length(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    let num_str = [
        "vmin", "vmax", "rem", "px", "mm", "cm", "in", "pt", "pc", "em", "ex", "ch", "vw", "vh",
        "%", "m",
    ]
    .iter()
    .find_map(|unit| lower.strip_suffix(unit))
    .unwrap_or(&lower)
    .trim();
    num_str
        .parse::<f64>()
        .is_ok_and(|v| v.is_finite() && v == 0.0)
}

fn is_svg_zero_angle(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    let num_str = ["grad", "turn", "deg", "rad"]
        .iter()
        .find_map(|unit| lower.strip_suffix(unit))
        .unwrap_or(&lower)
        .trim();
    num_str
        .parse::<f64>()
        .is_ok_and(|v| v.is_finite() && v == 0.0)
}

impl SvgTextLayoutState {
    pub(super) fn resolve(&self, attrs: &BTreeMap<String, String>) -> Self {
        let style = attrs.get("style").map(String::as_str);
        let prop = |name: &str| {
            style
                .and_then(|s| inline_css_prop(s, name))
                .or_else(|| attrs.get(name).map(String::as_str))
                .map(str::trim)
        };
        let resolve_prop = |parent: &Option<String>,
                            name: &str,
                            is_supported: fn(&str) -> bool|
         -> Option<String> {
            let Some(val) = prop(name) else {
                return parent.clone();
            };
            if val.is_empty()
                || val.eq_ignore_ascii_case("inherit")
                || val.eq_ignore_ascii_case("unset")
            {
                return parent.clone();
            }
            if val.eq_ignore_ascii_case("initial") || is_supported(val) {
                return None;
            }
            Some(val.to_owned())
        };
        Self {
            writing_mode: resolve_prop(&self.writing_mode, "writing-mode", |v| {
                v.eq_ignore_ascii_case("lr")
                    || v.eq_ignore_ascii_case("lr-tb")
                    || v.eq_ignore_ascii_case("horizontal-tb")
            }),
            dominant_baseline: resolve_prop(&self.dominant_baseline, "dominant-baseline", |v| {
                v.eq_ignore_ascii_case("auto") || v.eq_ignore_ascii_case("alphabetic")
            }),
            direction: resolve_prop(&self.direction, "direction", |v| {
                v.eq_ignore_ascii_case("ltr")
            }),
            letter_spacing: resolve_prop(&self.letter_spacing, "letter-spacing", |v| {
                v.eq_ignore_ascii_case("normal") || is_svg_zero_length(v)
            }),
            word_spacing: resolve_prop(&self.word_spacing, "word-spacing", |v| {
                v.eq_ignore_ascii_case("normal") || is_svg_zero_length(v)
            }),
            kerning: resolve_prop(&self.kerning, "kerning", |v| {
                v.eq_ignore_ascii_case("auto") || is_svg_zero_length(v)
            }),
            glyph_orientation_horizontal: resolve_prop(
                &self.glyph_orientation_horizontal,
                "glyph-orientation-horizontal",
                is_svg_zero_angle,
            ),
            glyph_orientation_vertical: resolve_prop(
                &self.glyph_orientation_vertical,
                "glyph-orientation-vertical",
                |v| v.eq_ignore_ascii_case("auto") || is_svg_zero_angle(v),
            ),
        }
    }

    pub(super) fn unmapped_reason(&self, local_tag: &str) -> Option<String> {
        for (name, value) in [
            ("writing-mode", self.writing_mode.as_deref()),
            ("dominant-baseline", self.dominant_baseline.as_deref()),
            ("direction", self.direction.as_deref()),
            ("letter-spacing", self.letter_spacing.as_deref()),
            ("word-spacing", self.word_spacing.as_deref()),
            ("kerning", self.kerning.as_deref()),
            (
                "glyph-orientation-horizontal",
                self.glyph_orientation_horizontal.as_deref(),
            ),
            (
                "glyph-orientation-vertical",
                self.glyph_orientation_vertical.as_deref(),
            ),
        ] {
            if let Some(val) = value {
                return Some(format!(
                    "<{local_tag}> with effective `{name}: {val}` is unsupported on 2D sheet import; skipped"
                ));
            }
        }
        None
    }
}

/// Return an explicit diagnostic reason when an SVG `<text>` or `<tspan>` carries unsupported
/// direct or inherited SVG 1.1 Section 10 glyph-layout attributes.
pub(super) fn svg_unmapped_text_attr(
    local_tag: &str,
    attrs: &BTreeMap<String, String>,
    effective_layout: &SvgTextLayoutState,
) -> Option<String> {
    let style = attrs.get("style").map(String::as_str);
    let prop = |name: &str| {
        style
            .and_then(|s| inline_css_prop(s, name))
            .or_else(|| attrs.get(name).map(String::as_str))
            .map(str::trim)
    };
    if attrs.contains_key("rotate") {
        return Some(format!(
            "<{local_tag}> with per-glyph `rotate` attribute is unsupported; skipped without silently dropping rotation"
        ));
    }
    if local_tag == "tspan"
        && (attrs.contains_key("transform")
            || style
                .and_then(|s| inline_css_prop(s, "transform"))
                .is_some_and(|v| !v.eq_ignore_ascii_case("none")))
    {
        return Some(
            "<tspan> with `transform` is unsupported; skipped without silently merging".to_owned(),
        );
    }
    if attrs
        .get("textLength")
        .is_some_and(|v| !v.trim().is_empty())
    {
        return Some(format!(
            "<{local_tag}> with `textLength` glyph scaling is unsupported; skipped without dropping width constraint"
        ));
    }
    if let Some(bs) = prop("baseline-shift")
        && !bs.is_empty()
        && !bs.eq_ignore_ascii_case("baseline")
        && !bs.eq_ignore_ascii_case("inherit")
        && !bs.eq_ignore_ascii_case("initial")
        && !bs.eq_ignore_ascii_case("unset")
        && !is_svg_zero_length(bs)
    {
        return Some(format!(
            "<{local_tag}> with `baseline-shift: {bs}` is unsupported on 2D sheet import; skipped"
        ));
    }
    if let Some(ab) = prop("alignment-baseline")
        && !ab.is_empty()
        && !ab.eq_ignore_ascii_case("auto")
        && !ab.eq_ignore_ascii_case("baseline")
        && !ab.eq_ignore_ascii_case("alphabetic")
        && !ab.eq_ignore_ascii_case("inherit")
        && !ab.eq_ignore_ascii_case("initial")
        && !ab.eq_ignore_ascii_case("unset")
    {
        return Some(format!(
            "<{local_tag}> with `alignment-baseline: {ab}` is unsupported on 2D sheet import; skipped"
        ));
    }
    if let Some(ub) = prop("unicode-bidi")
        && !ub.is_empty()
        && !ub.eq_ignore_ascii_case("normal")
        && !ub.eq_ignore_ascii_case("inherit")
        && !ub.eq_ignore_ascii_case("initial")
        && !ub.eq_ignore_ascii_case("unset")
    {
        return Some(format!(
            "<{local_tag}> with `unicode-bidi: {ub}` is unsupported on 2D sheet import; skipped"
        ));
    }
    effective_layout.unmapped_reason(local_tag)
}

/// Inherited SVG 1.1 `marker` / `marker-start` / `marker-mid` / `marker-end` state honoring
/// inline CSS `style` precedence (`!important`), `marker` shorthand vs longhand ordering, and
/// `none`/`inherit`/`initial`/`unset` resets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct SvgMarkerState {
    pub(super) marker_start: Option<String>,
    pub(super) marker_mid: Option<String>,
    pub(super) marker_end: Option<String>,
}

impl SvgMarkerState {
    pub(super) fn resolve(&self, attrs: &BTreeMap<String, String>) -> Self {
        let mut style_norm: [Option<String>; 3] = [None, None, None];
        let mut style_imp: [Option<String>; 3] = [None, None, None];
        if let Some(style) = attrs.get("style") {
            for decl in style.split(';') {
                let Some((k, v)) = decl.split_once(':') else {
                    continue;
                };
                let key = k.trim();
                let raw_val = v.trim();
                let (val, important) = match raw_val.rsplit_once('!') {
                    Some((prefix, suffix)) if suffix.trim().eq_ignore_ascii_case("important") => {
                        (prefix.trim(), true)
                    }
                    _ => (raw_val, false),
                };
                if val.is_empty() {
                    continue;
                }
                let slots: &[usize] = if key.eq_ignore_ascii_case("marker") {
                    &[0, 1, 2]
                } else if key.eq_ignore_ascii_case("marker-start") {
                    &[0]
                } else if key.eq_ignore_ascii_case("marker-mid") {
                    &[1]
                } else if key.eq_ignore_ascii_case("marker-end") {
                    &[2]
                } else {
                    continue;
                };
                for &slot in slots {
                    if important {
                        style_imp[slot] = Some(val.to_owned());
                    } else {
                        style_norm[slot] = Some(val.to_owned());
                    }
                }
            }
        }
        let attr_shorthand = attrs.get("marker").map(|s| s.trim());
        let apply = |parent: &Option<String>, slot: usize, attr_name: &str| -> Option<String> {
            let effective = style_imp[slot]
                .as_deref()
                .or(style_norm[slot].as_deref())
                .or_else(|| attrs.get(attr_name).map(|s| s.trim()))
                .or(attr_shorthand);
            let Some(val) = effective else {
                return parent.clone();
            };
            if val.is_empty()
                || val.eq_ignore_ascii_case("inherit")
                || val.eq_ignore_ascii_case("unset")
            {
                return parent.clone();
            }
            if val.eq_ignore_ascii_case("none") || val.eq_ignore_ascii_case("initial") {
                return None;
            }
            Some(val.to_owned())
        };
        Self {
            marker_start: apply(&self.marker_start, 0, "marker-start"),
            marker_mid: apply(&self.marker_mid, 1, "marker-mid"),
            marker_end: apply(&self.marker_end, 2, "marker-end"),
        }
    }

    pub(super) fn active_ref(&self) -> Option<(&'static str, &str)> {
        if let Some(ref v) = self.marker_start {
            return Some(("marker-start", v.as_str()));
        }
        if let Some(ref v) = self.marker_mid {
            return Some(("marker-mid", v.as_str()));
        }
        if let Some(ref v) = self.marker_end {
            return Some(("marker-end", v.as_str()));
        }
        None
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit tests fail fast"
)]
mod tests {
    use cadio_model::{ImportedCurve2D, Unit};

    use super::super::import_svg_drawing_str;

    #[test]
    fn svg_tspan_rotate_transform_and_unsupported_text_layout_attrs_are_diagnosed_unmapped() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="NOTES">
    <text x="10" y="20"><tspan rotate="90">DRILL</tspan></text>
    <text x="10" y="30"><tspan transform="rotate(45)">ROT_SPAN</tspan></text>
    <text x="10" y="40">PREFIX<tspan rotate="15">R</tspan>TRAILING</text>
    <text x="10" y="50" textLength="80">STRETCHED</text>
    <text x="10" y="60" writing-mode="tb">VERT_TEXT</text>
    <text x="10" y="70" writing-mode="lr-tb" dominant-baseline="alphabetic">NORMAL_OK</text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with rotated tspans and unsupported text layout attrs");
        let imp = sheet.imported.as_ref().expect("imported SVG");
        let labels: Vec<&str> = imp.texts.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(labels, vec!["PREFIX", "NORMAL_OK"]);
        assert_eq!(report.preserved_counts.get("text"), Some(&2));
        assert!(imp.texts.iter().all(|t| t.text != "DRILL"));

        assert!(
            report
                .unmapped_entities
                .iter()
                .any(|u| u.entity_type == "<tspan>" && u.reason.contains("rotate"))
        );
        assert!(
            report
                .unmapped_entities
                .iter()
                .any(|u| u.entity_type == "<tspan>" && u.reason.contains("transform"))
        );
        assert!(
            report
                .unmapped_entities
                .iter()
                .any(|u| u.entity_type == "<text>" && u.reason.contains("textLength"))
        );
        assert!(
            report
                .unmapped_entities
                .iter()
                .any(|u| u.entity_type == "<text>" && u.reason.contains("writing-mode"))
        );
    }

    #[test]
    fn svg_inherited_writing_mode_dominant_baseline_and_direction_validate_and_allow_resets() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="VERT_GRP" writing-mode="tb" stroke="black">
    <line x1="0" y1="5" x2="20" y2="5"/>
    <text x="10" y="20">INHERITED_VERT</text>
    <text x="10" y="30" writing-mode="lr-tb">RESET_HORIZ</text>
  </g>
  <g id="BASE_GRP" style="dominant-baseline: middle">
    <text x="10" y="45">INHERITED_MID_BASE</text>
    <text x="10" y="55" style="dominant-baseline: alphabetic">RESET_ALPHA_BASE</text>
  </g>
  <g id="RTL_GRP" direction="rtl">
    <text x="10" y="70">INHERITED_RTL</text>
    <text x="10" y="80" direction="ltr">RESET_LTR</text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with inherited writing-mode, dominant-baseline, and direction");
        let imp = sheet.imported.as_ref().expect("imported SVG");
        assert_eq!(imp.entities.len(), 1);
        assert_eq!(report.preserved_counts.get("line"), Some(&1));

        let labels: Vec<&str> = imp.texts.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(labels, vec!["RESET_HORIZ", "RESET_ALPHA_BASE", "RESET_LTR"]);
        assert_eq!(report.preserved_counts.get("text"), Some(&3));

        assert_eq!(report.unmapped_entities.len(), 3);
        assert!(
            report
                .unmapped_entities
                .iter()
                .all(|u| u.entity_type == "<text>")
        );
        assert!(report.unmapped_entities[0].reason.contains("writing-mode"));
        assert!(
            report.unmapped_entities[1]
                .reason
                .contains("dominant-baseline")
        );
        assert!(report.unmapped_entities[2].reason.contains("direction"));
    }

    #[test]
    fn svg_visibility_hidden_and_unpainted_spans_do_not_concatenate_following_text() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="NOTES">
    <text x="10" y="15">A<tspan display="none">BBB</tspan>C</text>
    <text x="10" y="25">A<tspan visibility="hidden">BBB</tspan>C</text>
    <text x="10" y="35"><tspan visibility="hidden">BBB</tspan>C</text>
    <text x="10" y="45">D<tspan opacity="0">BBB</tspan>E</text>
    <text x="10" y="55">F<tspan fill="none">BBB</tspan>G</text>
    <text x="10" y="65">KEEP<tspan visibility="hidden"> DROP</tspan></text>
    <text x="10" y="75"><tspan visibility="hidden">BBB</tspan><tspan x="10" y="85">EXPLICIT_X</tspan></text>
    <text x="50" y="15">A<tspan display="none"> </tspan>C</text>
    <text x="50" y="25">H<tspan visibility="hidden"> </tspan>I</text>
    <text x="50" y="35">J<tspan opacity="0"> </tspan>K</text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG contrasting display=none vs space-occupying hidden spans");
        let imp = sheet.imported.as_ref().expect("imported SVG");
        let labels: Vec<&str> = imp.texts.iter().map(|t| t.text.as_str()).collect();
        // `display="none"` collapses cleanly to "AC"; space-occupying invisible/unpainted spans
        // (including whitespace-only spans) retain preceding text without shifting/merging
        // subsequent text, and explicit-x spans after hidden spans still emit cleanly.
        assert_eq!(
            labels,
            vec!["AC", "A", "D", "F", "KEEP", "EXPLICIT_X", "AC", "H", "J"]
        );
        assert_eq!(report.unmapped_entities.len(), 6);
        assert!(
            report
                .unmapped_entities
                .iter()
                .all(|u| u.entity_type == "<text>" && u.reason.contains("glyph advance"))
        );
    }

    #[test]
    fn svg_display_none_positioned_tspan_does_not_mutate_cursor_or_split_parent_run() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="NOTES">
    <text x="10" y="20"><tspan display="none" x="30" y="40">B</tspan><tspan x="50">C</tspan></text>
    <text x="10" y="30">A<tspan style="display: none" x="30" y="60">B</tspan>C</text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with positioned display=none tspans");
        assert!(
            report.unmapped_entities.is_empty(),
            "display=none positioned tspans must not trigger unmapped diagnostics: {:?}",
            report.unmapped_entities
        );
        let imp = sheet.imported.as_ref().expect("imported SVG");
        assert_eq!(imp.texts.len(), 2);

        // `C` inherits y=20 (sheet Y-up 80.0), NOT y=40 from the display="none" span.
        assert_eq!(imp.texts[0].text, "C");
        assert!((imp.texts[0].position_mm[0] - 50.0).abs() < 1e-6);
        assert!((imp.texts[0].position_mm[1] - 80.0).abs() < 1e-6);

        // `A` + `C` collapses cleanly to `"AC"` at (10, 30) -> sheet (10, 70).
        assert_eq!(imp.texts[1].text, "AC");
        assert!((imp.texts[1].position_mm[0] - 10.0).abs() < 1e-6);
        assert!((imp.texts[1].position_mm[1] - 70.0).abs() < 1e-6);
    }

    #[test]
    fn svg_default_font_size_scales_with_transform_and_em_offsets() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="NOTES">
    <text x="10" y="20">A</text>
    <text x="10" y="20" transform="scale(2)">B</text>
    <text x="10" y="20" dy="1em">A_EM</text>
    <text x="10" y="20" dy="1em" transform="scale(2)">B_EM</text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with default font-size and scale(2)");
        assert!(report.unmapped_entities.is_empty());
        let texts = &sheet.imported.as_ref().expect("imported SVG").texts;
        assert_eq!(texts.len(), 4);

        let (a, b, a_em, b_em) = (&texts[0], &texts[1], &texts[2], &texts[3]);
        assert!(
            (b.height_mm - 2.0 * a.height_mm).abs() < 1e-6,
            "transform=\"scale(2)\" must double default height: A={} B={}",
            a.height_mm,
            b.height_mm
        );
        // `dy="1em"` shifts downward in Y-up sheet coordinates by `height_mm` for both A and B.
        let shift_a = a.position_mm[1] - a_em.position_mm[1];
        let shift_b = b.position_mm[1] - b_em.position_mm[1];
        assert!((shift_a - a.height_mm).abs() < 1e-6);
        assert!((shift_b - b.height_mm).abs() < 1e-6);
        assert!((shift_b - 2.0 * shift_a).abs() < 1e-6);
    }

    #[test]
    fn svg_zero_area_unstroked_paths_polylines_and_polygons_are_not_visible_or_preserved() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="UNSTROKED">
    <path d="M10 20 H30"/>
    <path d="M10 30 H30 M10 40 H30"/>
    <polyline points="0,0 20,0"/>
    <polyline points="0,5 10,5 20,5"/>
    <polygon points="0,10 10,10 20,10"/>
    <path d="M50 10 L70 10 L60 30 Z"/>
    <polygon points="50,40 70,40 60,60"/>
    <path d="M10 50 H30" stroke="black"/>
    <polyline points="10,60 30,60" stroke="black"/>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG contrasting zero-area unstroked vs stroked/filled paths and polylines");
        assert!(report.unmapped_entities.is_empty());
        let imp = sheet.imported.as_ref().expect("imported SVG");
        // Only the 2 filled triangles (path triangle = 3 lines + polygon triangle = 1 polyline)
        // plus the 2 stroked open geometries (1 path line + 1 polyline) are visible.
        let visible_count = imp.entities.iter().filter(|e| e.visible).count();
        assert_eq!(visible_count, 3 + 1 + 1 + 1);
        assert_eq!(report.preserved_counts.get("path"), Some(&2));
        assert_eq!(report.preserved_counts.get("polygon"), Some(&1));
        assert_eq!(report.preserved_counts.get("polyline"), Some(&1));
    }

    #[test]
    fn svg_mixed_subpath_unstroked_path_resolves_fill_visibility_per_subpath() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="MIXED_DISJOINT">
    <path d="M10 20 H30 M50 10 L70 10 L60 30 Z"/>
  </g>
  <g id="MIXED_TOUCHING">
    <path d="M10 20 H30 M30 20 L50 20 L40 40 Z"/>
  </g>
  <g id="MIXED_STROKED" stroke="black">
    <path d="M10 20 H30 M50 10 L70 10 L60 30 Z"/>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with mixed fillable and zero-area subpaths");
        assert!(report.unmapped_entities.is_empty());
        let imp = sheet.imported.as_ref().expect("imported SVG");

        let vis_on = |layer: &str| {
            imp.entities
                .iter()
                .filter(|e| e.layer == layer)
                .map(|e| e.visible)
                .collect::<Vec<_>>()
        };
        // Both disjoint and vertex-touching unstroked paths keep the zero-area segment hidden
        // and only mark the 3 triangle edges visible.
        assert_eq!(vis_on("MIXED_DISJOINT"), vec![false, true, true, true]);
        assert_eq!(vis_on("MIXED_TOUCHING"), vec![false, true, true, true]);
        // When stroked, all 4 edges across both subpaths are visible.
        assert_eq!(vis_on("MIXED_STROKED"), vec![true, true, true, true]);
        assert_eq!(report.preserved_counts.get("path"), Some(&3));
    }

    #[test]
    fn svg_percentage_and_relative_zero_stroke_widths_suppress_paint() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="PCT_ZERO" stroke="black">
    <line x1="0" y1="5" x2="20" y2="5" stroke-width="0%"/>
    <line x1="0" y1="10" x2="20" y2="10" stroke-width="0em"/>
    <line x1="0" y1="15" x2="20" y2="15" style="stroke-width: 0%"/>
    <line x1="0" y1="20" x2="20" y2="20" stroke-width="1%"/>
  </g>
  <g id="INHERITED_PCT_ZERO" stroke="black" stroke-width="0%">
    <line x1="0" y1="30" x2="20" y2="30"/>
    <line x1="0" y1="35" x2="20" y2="35" stroke-width="0.5em"/>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with percentage and relative stroke widths");
        assert!(report.unmapped_entities.is_empty());
        let imp = sheet.imported.as_ref().expect("imported SVG");
        let vis: Vec<bool> = imp.entities.iter().map(|e| e.visible).collect();
        assert_eq!(vis, vec![false, false, false, true, false, true]);
        assert_eq!(report.preserved_counts.get("line"), Some(&2));
    }

    #[test]
    fn svg_fill_only_open_paths_and_polylines_emit_implicit_closure_while_stroked_stay_open() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="FILL_OPEN_PATH">
    <path d="M10 10 L30 10 L20 30"/>
  </g>
  <g id="FILL_OPEN_ARC">
    <path d="M10 50 A20 20 0 0 1 50 50"/>
  </g>
  <g id="FILL_OPEN_POLYLINE">
    <polyline points="60,10 80,10 70,30"/>
  </g>
  <g id="STROKED_OPEN" fill="none" stroke="black">
    <path d="M10 70 L30 70 L20 90"/>
    <polyline points="60,70 80,70 70,90"/>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG contrasting fill-only vs stroked open contours");
        assert!(report.unmapped_entities.is_empty());
        let imp = sheet.imported.as_ref().expect("imported SVG");

        let on = |layer: &str| -> Vec<&ImportedCurve2D> {
            imp.entities
                .iter()
                .filter(|e| e.layer == layer && e.visible)
                .map(|e| &e.curve)
                .collect()
        };

        // 1. Unstroked open triangle path emits all 3 closed edges (including [20,70]->[10,90]).
        let fill_tri = on("FILL_OPEN_PATH");
        assert_eq!(fill_tri.len(), 3);
        assert!(matches!(
            fill_tri[2],
            ImportedCurve2D::Line { start, end }
                if (start[0] - 20.0).abs() < 1e-6 && (start[1] - 70.0).abs() < 1e-6
                    && (end[0] - 10.0).abs() < 1e-6 && (end[1] - 90.0).abs() < 1e-6
        ));

        // 2. Unstroked open arc emits Arc + implicit closing chord [50,50]->[10,50].
        let fill_arc = on("FILL_OPEN_ARC");
        assert_eq!(fill_arc.len(), 2);
        assert!(matches!(fill_arc[0], ImportedCurve2D::Arc { .. }));
        assert!(matches!(
            fill_arc[1],
            ImportedCurve2D::Line { start, end }
                if (start[0] - 50.0).abs() < 1e-6 && (start[1] - 50.0).abs() < 1e-6
                    && (end[0] - 10.0).abs() < 1e-6 && (end[1] - 50.0).abs() < 1e-6
        ));

        // 3. Unstroked filled polyline is promoted to closed=true.
        let fill_poly = on("FILL_OPEN_POLYLINE");
        assert_eq!(fill_poly.len(), 1);
        assert!(matches!(
            fill_poly[0],
            ImportedCurve2D::Polyline { closed: true, .. }
        ));

        // 4. Stroked fill="none" path & polyline stay open (2 edges, closed=false).
        let stroked = on("STROKED_OPEN");
        assert_eq!(stroked.len(), 3);
        assert!(matches!(stroked[0], ImportedCurve2D::Line { .. }));
        assert!(matches!(stroked[1], ImportedCurve2D::Line { .. }));
        assert!(matches!(
            stroked[2],
            ImportedCurve2D::Polyline { closed: false, .. }
        ));
    }

    #[test]
    fn svg_overlapping_fill_only_compound_paths_report_unmapped_while_disjoint_and_stroked_preserve()
     {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="120mm" height="100mm" viewBox="0 0 120 100">
  <g id="CANCELLED_NONZERO">
    <path d="M10 10H30V30H10Z M10 10V30H30V10Z"/>
  </g>
  <g id="NESTED_EVENODD">
    <path fill-rule="evenodd" d="M40 10H70V40H40Z M48 18H62V32H48Z"/>
  </g>
  <g id="HIDDEN_OVERLAP" visibility="hidden">
    <path d="M10 10H30V30H10Z M10 10V30H30V10Z"/>
  </g>
  <g id="DISJOINT_FILL">
    <path d="M10 50H25V65H10Z M40 50H55V65H40Z"/>
  </g>
  <g id="STROKED_COINCIDENT" stroke="black">
    <path d="M70 50H90V70H70Z M70 50V70H90V50Z"/>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with overlapping and disjoint compound paths");
        let imp = sheet.imported.as_ref().expect("imported SVG");

        let vis_count = |layer: &str| {
            imp.entities
                .iter()
                .filter(|e| e.layer == layer && e.visible)
                .count()
        };

        // Overlapping fill-only compound paths emit zero entities and record unmapped.
        assert_eq!(vis_count("CANCELLED_NONZERO"), 0);
        assert_eq!(vis_count("NESTED_EVENODD"), 0);
        assert_eq!(vis_count("HIDDEN_OVERLAP"), 0);
        assert!(imp.entities.iter().all(|e| e.layer != "CANCELLED_NONZERO"));
        assert!(imp.entities.iter().all(|e| e.layer != "NESTED_EVENODD"));

        assert_eq!(report.unmapped_entities.len(), 2);
        assert!(
            report
                .unmapped_entities
                .iter()
                .all(|u| u.entity_type == "<path>" && u.reason.contains("nonzero/evenodd"))
        );
        let unmapped_layers: Vec<&str> = report
            .unmapped_entities
            .iter()
            .map(|u| u.layer.as_str())
            .collect();
        assert_eq!(unmapped_layers, vec!["CANCELLED_NONZERO", "NESTED_EVENODD"]);

        // Disjoint fill-only dual squares (8 edges) and stroked coincident contours (8 edges) preserve.
        assert_eq!(vis_count("DISJOINT_FILL"), 8);
        assert_eq!(vis_count("STROKED_COINCIDENT"), 8);
        assert_eq!(report.preserved_counts.get("path"), Some(&2));
    }

    #[test]
    fn svg_letter_word_spacing_kerning_glyph_orientation_and_bidi_layout_attrs_diagnose_unmapped() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="SPACING">
    <text x="10" y="15" letter-spacing="5">DIRECT_LS</text>
    <text x="10" y="25" style="letter-spacing: 2px !important" letter-spacing="normal">STYLE_LS</text>
    <text x="10" y="35" word-spacing="4">DIRECT_WS</text>
    <text x="10" y="45" kerning="1.5">DIRECT_KERN</text>
    <text x="10" y="55" glyph-orientation-horizontal="90deg">DIRECT_GOH</text>
    <text x="10" y="65" alignment-baseline="middle">DIRECT_AB</text>
    <text x="10" y="75" unicode-bidi="bidi-override">DIRECT_BIDI</text>
    <text x="10" y="85" letter-spacing="normal" word-spacing="0px" kerning="auto" glyph-orientation-horizontal="0deg" alignment-baseline="alphabetic" unicode-bidi="normal">NEUTRAL_OK</text>
  </g>
  <g id="INHERITED_LS" letter-spacing="5">
    <text x="50" y="15">INHERITED_SKIP</text>
    <text x="50" y="25" letter-spacing="normal">RESET_NORMAL_OK</text>
    <text x="50" y="35" letter-spacing="0">RESET_ZERO_OK</text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with letter/word spacing and Section 10 text layout props");
        let imp = sheet.imported.as_ref().expect("imported SVG");
        let labels: Vec<&str> = imp.texts.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(
            labels,
            vec!["NEUTRAL_OK", "RESET_NORMAL_OK", "RESET_ZERO_OK"]
        );
        assert_eq!(report.preserved_counts.get("text"), Some(&3));

        assert_eq!(report.unmapped_entities.len(), 8);
        for needle in [
            "letter-spacing",
            "word-spacing",
            "kerning",
            "glyph-orientation-horizontal",
            "alignment-baseline",
            "unicode-bidi",
        ] {
            assert!(
                report
                    .unmapped_entities
                    .iter()
                    .any(|u| u.entity_type == "<text>" && u.reason.contains(needle)),
                "expected unmapped diagnostic for `{needle}`, got {:?}",
                report.unmapped_entities
            );
        }
    }

    #[test]
    fn svg_marker_references_diagnose_unmapped_with_inheritance_shorthand_and_resets() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="120mm" height="100mm" viewBox="0 0 120 100">
  <defs>
    <marker id="arrow" viewBox="0 0 10 10" refX="5" refY="5" markerWidth="6" markerHeight="6">
      <path d="M 0 0 L 10 5 L 0 10 z"/>
    </marker>
    <marker id="dot" viewBox="0 0 6 6" refX="3" refY="3" markerWidth="4" markerHeight="4">
      <circle cx="3" cy="3" r="2"/>
    </marker>
  </defs>
  <g id="DIRECT">
    <line x1="5" y1="10" x2="25" y2="10" stroke="black" marker-end="url(#arrow)"/>
    <line x1="5" y1="20" x2="25" y2="20" marker-end="url(#arrow)"/>
    <path d="M 5 30 L 25 30 L 25 45" style="marker: url(#dot)" stroke="black" fill="none"/>
  </g>
  <g id="INHERITED" marker-start="url(#arrow)" stroke="black">
    <polyline points="40,10 55,10 55,25" fill="none"/>
    <line x1="40" y1="35" x2="60" y2="35" marker-start="none"/>
    <rect x="40" y="45" width="15" height="10"/>
  </g>
  <g id="HIDDEN_MARKER" display="none" marker-end="url(#arrow)">
    <line x1="5" y1="80" x2="25" y2="80" stroke="black"/>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with direct, shorthand, inherited, reset, and hidden markers");
        let imp = sheet.imported.as_ref().expect("imported SVG");

        // Only the reset line and the rect (markers do not apply to <rect>) emit geometry.
        assert!(imp.entities.iter().all(|e| e.layer != "DIRECT"));
        assert!(imp.entities.iter().all(|e| e.layer != "HIDDEN_MARKER"));
        let kept_inherited: Vec<_> = imp
            .entities
            .iter()
            .filter(|e| e.layer == "INHERITED" && e.visible)
            .collect();
        assert_eq!(kept_inherited.len(), 2);
        assert_eq!(report.preserved_counts.get("line"), Some(&1));
        assert_eq!(report.preserved_counts.get("rect"), Some(&1));
        assert_eq!(report.preserved_counts.get("path"), None);
        assert_eq!(report.preserved_counts.get("polyline"), None);

        // 4 visible marker-bearing elements (2 lines, 1 path, 1 polyline); hidden group emits 0.
        assert_eq!(report.unmapped_entities.len(), 4);
        assert!(
            report
                .unmapped_entities
                .iter()
                .all(|u| u.reason.contains("marker symbols"))
        );
        let types: Vec<&str> = report
            .unmapped_entities
            .iter()
            .map(|u| u.entity_type.as_str())
            .collect();
        assert_eq!(types, vec!["<line>", "<line>", "<path>", "<polyline>"]);
    }

    #[test]
    fn svg_zero_radius_and_zero_size_shapes_skip_cleanly_while_negative_radii_error() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="SHAPES" stroke="black">
    <circle cx="10" cy="10" r="0"/>
    <circle cx="15" cy="15" r="0"><title>zero</title></circle>
    <circle cx="20" cy="20"/>
    <ellipse cx="30" cy="30" rx="0" ry="10"/>
    <ellipse cx="40" cy="40" rx="10" ry="0"></ellipse>
    <rect x="5" y="5" width="0" height="10"></rect>
    <circle cx="60" cy="60" r="8"/>
    <text x="10" y="85">KEPT_NOTE</text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with zero-radius circle/ellipse and zero-width rect must succeed");
        assert!(report.unmapped_entities.is_empty());
        let imp = sheet.imported.as_ref().expect("imported SVG");
        assert_eq!(imp.entities.len(), 1);
        assert!(matches!(
            imp.entities[0].curve,
            ImportedCurve2D::Circle { radius, .. } if (radius - 8.0).abs() < 1e-6
        ));
        assert_eq!(imp.texts.len(), 1);
        assert_eq!(imp.texts[0].text, "KEPT_NOTE");
        assert_eq!(report.preserved_counts.get("circle"), Some(&1));

        for bad_shape in [
            r#"<circle cx="10" cy="10" r="-5"/>"#,
            r#"<ellipse cx="10" cy="10" rx="-1" ry="5"/>"#,
        ] {
            let bad = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="50mm" height="50mm">{bad_shape}</svg>"#
            );
            assert!(matches!(
                import_svg_drawing_str(&bad, Unit::Millimetre, None),
                Err(cadio_model::DrawingImportError::Malformed { .. })
            ));
        }
    }
}

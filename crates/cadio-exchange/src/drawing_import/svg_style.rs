//! Inherited SVG 1.1 paint and stroke-dasharray style resolution.
//!
//! Honors inline CSS `style` declarations (including `!important`) over presentation
//! attributes, tracks direct and inherited stroke/fill paint suppression, and handles
//! explicit `stroke-dasharray: none` resets back to solid strokes.

use std::collections::BTreeMap;

use cadio_model::drawing::LinetypeSemantic;

use super::classify_linetype;
use super::svg_transform::{inline_css_prop, parse_css_len_mm};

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
            } else if let Ok(w) = parse_css_len_mm(v, 1) {
                next.stroke_width_zero = w <= 0.0;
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

    /// Return `true` when `local_tag` produces visible paint under this effective paint state.
    pub(super) fn is_element_painted(self, local_tag: &str) -> bool {
        let no_stroke =
            self.stroke_suppressed || self.stroke_opacity_zero || self.stroke_width_zero;
        let no_fill = self.fill_suppressed || self.fill_opacity_zero;
        match local_tag {
            // SVG 1.1 initial `stroke` is `none` and `<line>` has no interior to fill.
            "line" => self.stroke_explicit && !no_stroke,
            "rect" | "circle" | "ellipse" | "polyline" | "polygon" | "path" | "text" | "tspan" => {
                !no_fill || (self.stroke_explicit && !no_stroke)
            }
            _ => true,
        }
    }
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

/// Return an explicit diagnostic reason when an SVG `<text>` or `<tspan>` carries unsupported
/// glyph-layout attributes (`rotate`, `<tspan>` `transform`, `textLength`, non-horizontal
/// `writing-mode`, non-baseline `baseline-shift`, or non-alphabetic `dominant-baseline`).
pub(super) fn svg_unmapped_text_attr(
    local_tag: &str,
    attrs: &BTreeMap<String, String>,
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
    if let Some(wm) = prop("writing-mode")
        && !wm.is_empty()
        && !wm.eq_ignore_ascii_case("lr")
        && !wm.eq_ignore_ascii_case("lr-tb")
        && !wm.eq_ignore_ascii_case("horizontal-tb")
        && !wm.eq_ignore_ascii_case("inherit")
        && !wm.eq_ignore_ascii_case("initial")
    {
        return Some(format!(
            "<{local_tag}> with `writing-mode: {wm}` is unsupported on 2D sheet import; skipped"
        ));
    }
    if let Some(bs) = prop("baseline-shift")
        && !bs.is_empty()
        && !bs.eq_ignore_ascii_case("baseline")
        && !bs.eq_ignore_ascii_case("inherit")
        && !bs.eq_ignore_ascii_case("initial")
        && !matches!(bs, "0" | "0px" | "0mm" | "0%")
    {
        return Some(format!(
            "<{local_tag}> with `baseline-shift: {bs}` is unsupported on 2D sheet import; skipped"
        ));
    }
    if let Some(db) = prop("dominant-baseline")
        && !db.is_empty()
        && !db.eq_ignore_ascii_case("auto")
        && !db.eq_ignore_ascii_case("alphabetic")
        && !db.eq_ignore_ascii_case("inherit")
        && !db.eq_ignore_ascii_case("initial")
    {
        return Some(format!(
            "<{local_tag}> with `dominant-baseline: {db}` is unsupported on 2D sheet import; skipped"
        ));
    }
    None
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit tests fail fast"
)]
mod tests {
    use cadio_model::Unit;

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
}

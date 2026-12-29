//! Title-block text line parsing for imported 2D DXF and SVG engineering drawings.

use cadio_model::ImportedTitleBlock;

/// Parse a free-form title-block text line into structured [`ImportedTitleBlock`] fields.
///
/// Handles:
/// - Pipe-delimited composite metadata lines such as `"REV A | mm | 1:1"`, `"REV B | mm | 1.5:1"`,
///   or DXF's `"A mm | 1:1"` without erroneously splitting ratio scales on `':'`.
/// - Standalone ratio scales such as `"1:1"`, `"1.5:1"`, or `"1:2"`.
/// - `KEY: VALUE` pairs such as `"SCALE: 1:2"`, `"REV: C"`, or `"DWG NO: BRK-101"`.
/// - Positional fallback (`title`, then `drawing_number`) for untagged header lines.
pub(crate) fn parse_title_block_text_line(text: &str, tb: &mut ImportedTitleBlock) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }
    if trimmed.contains('|') {
        let segments: Vec<&str> = trimmed
            .split('|')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if !segments.is_empty()
            && segments
                .iter()
                .all(|seg| is_composite_metadata_segment(seg))
        {
            for seg in segments {
                parse_composite_segment(seg, tb);
            }
            return;
        }
    }
    if is_scale_ratio(trimmed) {
        tb.scale = Some(trimmed.to_owned());
        return;
    }
    if let Some((k, v)) = split_key_value_colon(trimmed) {
        tb.insert_tag(k, v.to_owned());
        return;
    }
    if tb.title.is_none() {
        tb.title = Some(trimmed.to_owned());
    } else if tb.drawing_number.is_none() {
        tb.drawing_number = Some(trimmed.to_owned());
    }
}

fn is_composite_metadata_segment(seg: &str) -> bool {
    if is_scale_ratio(seg) || split_key_value_colon(seg).is_some() || is_known_unit_token(seg) {
        return true;
    }
    let upper = seg.to_ascii_uppercase();
    if let Some(rest) = upper.strip_prefix("REV ")
        && !rest.trim().is_empty()
    {
        return true;
    }
    let parts: Vec<&str> = seg.split_whitespace().collect();
    parts.len() == 2 && is_known_unit_token(parts[1])
}

fn parse_composite_segment(seg: &str, tb: &mut ImportedTitleBlock) {
    if seg.is_empty() {
        return;
    }
    if is_scale_ratio(seg) {
        tb.scale = Some(seg.to_owned());
        return;
    }
    if let Some((k, v)) = split_key_value_colon(seg) {
        tb.insert_tag(k, v.to_owned());
        return;
    }
    let upper = seg.to_ascii_uppercase();
    if let Some(rest) = upper.strip_prefix("REV ") {
        let rev_val = seg[seg.len() - rest.len()..].trim();
        if !rev_val.is_empty() {
            tb.insert_tag("rev", rev_val.to_owned());
            return;
        }
    }
    if is_known_unit_token(seg) {
        tb.insert_tag("unit", seg.to_owned());
        return;
    }
    // Compact DXF metadata segment such as "A mm" (revision followed by unit).
    let parts: Vec<&str> = seg.split_whitespace().collect();
    if parts.len() == 2 && is_known_unit_token(parts[1]) {
        tb.insert_tag("rev", parts[0].to_owned());
        tb.insert_tag("unit", parts[1].to_owned());
    }
}

fn is_scale_ratio(text: &str) -> bool {
    let Some((lhs, rhs)) = text.split_once(':') else {
        return false;
    };
    if rhs.contains(':') {
        return false;
    }
    let lhs = lhs.trim();
    let rhs = rhs.trim();
    if lhs.is_empty() || rhs.is_empty() {
        return false;
    }
    matches!(
        (lhs.parse::<f64>(), rhs.parse::<f64>()),
        (Ok(a), Ok(b)) if a.is_finite() && b.is_finite() && a > 0.0 && b > 0.0
    )
}

fn split_key_value_colon(text: &str) -> Option<(&str, &str)> {
    let (k, v) = text.split_once(':')?;
    let key = k.trim();
    let val = v.trim();
    if key.is_empty() || val.is_empty() {
        return None;
    }
    // Guard against numeric prefixes like "1:1" or "1.5:1".
    if key.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return None;
    }
    Some((key, val))
}

fn is_known_unit_token(token: &str) -> bool {
    matches!(
        token.trim().to_ascii_lowercase().as_str(),
        "mm" | "cm" | "m" | "in" | "inch" | "inches" | "ft"
    )
}

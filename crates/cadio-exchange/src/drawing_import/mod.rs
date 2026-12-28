//! Pure-Rust 2D Engineering Drawing Import (`DXF R12 AC1009`, `DXF R2010 AC1024`, and `SVG 1.1`).
//!
//! Loads existing 2D engineering drawings into a neutral Cadio [`DrawingSheet`], preserving
//! layers, linetypes, 2D entities, dimensions, callouts, and title-block metadata while
//! emitting a deterministic [`DrawingImportReport`] accounting for every preserved,
//! approximated, and unmapped entity. Proprietary `.dwg` files are refused upfront by name.

pub mod dxf_sheet;
pub mod svg_sheet;
mod svg_transform;

use std::path::Path;

use cadio_model::drawing::LinetypeSemantic;
use cadio_model::{DrawingImportError, DrawingImportReport, DrawingSheet, Unit};

pub use dxf_sheet::import_dxf_drawing_str;
pub use svg_sheet::import_svg_drawing_str;

/// Default chord tolerance in millimetres when tessellating cubic splines / Bézier curves
/// into 2D sheet polylines.
pub const DEFAULT_DRAWING_CHORD_TOLERANCE_MM: f64 = 0.05;

/// Import an existing 2D engineering drawing (`.dxf` or `.svg`) from `path` into a neutral
/// Cadio [`DrawingSheet`] alongside a deterministic [`DrawingImportReport`].
///
/// Refuses proprietary `.dwg` files (by extension or binary `AC10xx` header) upfront with
/// `DrawingImportError::UnsupportedFormat("DWG")`.
pub fn import_drawing(
    path: &Path,
    target_unit: Unit,
    chord_tolerance_mm: Option<f64>,
) -> Result<(DrawingSheet, DrawingImportReport), DrawingImportError> {
    if path.as_os_str().is_empty() {
        return Err(DrawingImportError::Io(
            "drawing import path must not be empty".to_owned(),
        ));
    }
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "dwg" {
        return Err(DrawingImportError::UnsupportedFormat("DWG".to_owned()));
    }
    let bytes = std::fs::read(path)
        .map_err(|err| DrawingImportError::Io(format!("{}: {err}", path.display())))?;
    import_drawing_bytes(&bytes, Some(&ext), target_unit, chord_tolerance_mm)
}

/// Import an existing 2D engineering drawing from raw bytes and an optional file extension hint.
pub fn import_drawing_bytes(
    bytes: &[u8],
    extension_hint: Option<&str>,
    target_unit: Unit,
    chord_tolerance_mm: Option<f64>,
) -> Result<(DrawingSheet, DrawingImportReport), DrawingImportError> {
    let chord_tol = validate_chord_tol(chord_tolerance_mm)?;
    if let Some(ext) = extension_hint {
        let lower = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        if lower == "dwg" {
            return Err(DrawingImportError::UnsupportedFormat("DWG".to_owned()));
        }
    }
    if looks_like_binary_dwg(bytes) {
        return Err(DrawingImportError::UnsupportedFormat("DWG".to_owned()));
    }

    let text = std::str::from_utf8(bytes).map_err(|_| DrawingImportError::Malformed {
        line: 1,
        what: "2D drawing file is not valid UTF-8/ASCII text".to_owned(),
    })?;

    let ext_lower = extension_hint.map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase());
    match ext_lower.as_deref() {
        Some("dxf") => import_dxf_drawing_str(text, target_unit, Some(chord_tol)),
        Some("svg") => import_svg_drawing_str(text, target_unit, Some(chord_tol)),
        Some(other) if !other.is_empty() => Err(DrawingImportError::UnsupportedFormat(
            other.to_ascii_uppercase(),
        )),
        _ => {
            let trimmed = text.trim_start();
            if trimmed.starts_with('<') {
                import_svg_drawing_str(text, target_unit, Some(chord_tol))
            } else {
                import_dxf_drawing_str(text, target_unit, Some(chord_tol))
            }
        }
    }
}

pub(crate) fn validate_chord_tol(
    chord_tolerance_mm: Option<f64>,
) -> Result<f64, DrawingImportError> {
    let tol = chord_tolerance_mm.unwrap_or(DEFAULT_DRAWING_CHORD_TOLERANCE_MM);
    if !tol.is_finite() || tol <= 0.0 {
        return Err(DrawingImportError::InvalidSheet(format!(
            "drawing import chord tolerance must be finite and positive, got {tol}"
        )));
    }
    Ok(tol)
}

fn looks_like_binary_dwg(bytes: &[u8]) -> bool {
    if bytes.len() >= 6
        && &bytes[0..4] == b"AC10"
        && bytes[4].is_ascii_digit()
        && bytes[5].is_ascii_digit()
    {
        // ASCII DXF starts with group code "0" / whitespace, whereas binary DWG starts directly with "AC10xx".
        return true;
    }
    false
}

/// Classify a DXF/SVG linetype name or stroke pattern into Cadio's [`LinetypeSemantic`].
pub(crate) fn classify_linetype(
    layer_name: &str,
    ltype_name: &str,
    dash_pattern: Option<&str>,
) -> LinetypeSemantic {
    let lt = ltype_name.trim().to_ascii_uppercase();
    let ly = layer_name.trim().to_ascii_uppercase();

    if ly.contains("DIM") {
        return LinetypeSemantic::Dimension;
    }
    if ly.contains("HATCH") {
        return LinetypeSemantic::Hatch;
    }
    if ly.contains("CALLOUT") || ly.contains("BALLOON") || ly.contains("LEADER") {
        return LinetypeSemantic::Callout;
    }
    if lt.contains("CENTER")
        || lt.contains("CENTRE")
        || lt.contains("DASHDOT")
        || lt.contains("PHANTOM")
        || ly.contains("CENTER")
    {
        return LinetypeSemantic::Centerline;
    }
    if lt.contains("HIDDEN") || lt.contains("DASH") || ly.contains("HIDDEN") {
        return LinetypeSemantic::HiddenDashed;
    }
    if let Some(dash) = dash_pattern {
        let nums: Vec<f64> = dash
            .split([',', ' '])
            .filter(|s| !s.is_empty())
            .filter_map(|s| s.parse::<f64>().ok())
            .collect();
        if nums.len() >= 4 {
            return LinetypeSemantic::Centerline;
        }
        if nums.len() >= 2 {
            return LinetypeSemantic::HiddenDashed;
        }
    }
    LinetypeSemantic::VisibleThick
}

pub(super) fn collect_mtext_string(fields: &[(i32, String, usize)]) -> String {
    let mut out = String::new();
    for (code, val, _) in fields {
        if *code == 3 || *code == 1 {
            out.push_str(val);
        }
    }
    out
}

pub(super) fn sanitize_mtext(raw: &str) -> String {
    decode_dxf_text_escapes(raw, true)
}

/// Split DXF `MTEXT` content on unescaped `\P` paragraph breaks while leaving escaped `\\`,
/// `\{`, `\}`, and `\~` sequences intact for [`decode_dxf_text_escapes`].
pub(super) fn split_dxf_mtext_paragraphs(raw: &str) -> Vec<&str> {
    let bytes = raw.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'\\' | b'{' | b'}' | b'~' => {
                    i += 2;
                    continue;
                }
                b'P' => {
                    parts.push(&raw[start..i]);
                    i += 2;
                    start = i;
                    continue;
                }
                _ => {}
            }
        }
        i += 1;
    }
    parts.push(&raw[start..]);
    parts
}

/// Detect unsupported DXF `MTEXT` inline formatting controls (stacked fractions `\S...;`, height
/// overrides `\H...;`, font/color/alignment/overline/underline/oblique/tracking/width/paragraph
/// controls, or unescaped `{`/`}` formatting groups) so they are reported unmapped rather than
/// leaking raw control syntax as preserved text.
pub(super) fn detect_unsupported_mtext_formatting(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'{' | b'}' => {
                return Some(
                    "DXF MTEXT inline formatting group `{...}` is unsupported in plain 2D text import"
                        .to_owned(),
                );
            }
            b'\\' if i + 1 < bytes.len() => {
                let next = bytes[i + 1];
                if matches!(next, b'\\' | b'{' | b'}' | b'~' | b'P') {
                    i += 2;
                    continue;
                }
                if (next == b'U' || next == b'u')
                    && i + 7 <= bytes.len()
                    && bytes[i + 2] == b'+'
                    && bytes[i + 3..i + 7].iter().all(u8::is_ascii_hexdigit)
                {
                    i += 7;
                    continue;
                }
                if next.is_ascii_alphabetic() {
                    return Some(format!(
                        "DXF MTEXT inline formatting control `\\{}` is unsupported in plain 2D text import",
                        next as char
                    ));
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    None
}

/// Decode DXF text escape sequences (`\\`, `\{`, `\}`, `\~`, `\U+XXXX` Unicode escapes,
/// `%%c`/`%%d`/`%%p`/`%%%`, and optionally `\P` -> space) in a single non-recursive pass.
pub(super) fn decode_dxf_text_escapes(raw: &str, replace_para_with_space: bool) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'\\' => {
                    out.push('\\');
                    i += 2;
                    continue;
                }
                b'{' => {
                    out.push('{');
                    i += 2;
                    continue;
                }
                b'}' => {
                    out.push('}');
                    i += 2;
                    continue;
                }
                b'~' => {
                    out.push(' ');
                    i += 2;
                    continue;
                }
                b'P' if replace_para_with_space => {
                    out.push(' ');
                    i += 2;
                    continue;
                }
                _ => {}
            }
            if (bytes[i + 1] == b'U' || bytes[i + 1] == b'u')
                && i + 7 <= bytes.len()
                && bytes[i + 2] == b'+'
                && let Ok(hex) = std::str::from_utf8(&bytes[i + 3..i + 7])
                && hex.bytes().all(|b| b.is_ascii_hexdigit())
                && let Ok(code) = u32::from_str_radix(hex, 16)
                && code != 0
                && let Some(ch) = char::from_u32(code)
            {
                out.push(ch);
                i += 7;
                continue;
            }
        } else if bytes[i] == b'%' && i + 2 < bytes.len() && bytes[i + 1] == b'%' {
            match bytes[i + 2] {
                b'c' | b'C' => {
                    out.push('\u{00D8}');
                    i += 3;
                    continue;
                }
                b'p' | b'P' => {
                    out.push('\u{00B1}');
                    i += 3;
                    continue;
                }
                b'd' | b'D' => {
                    out.push('\u{00B0}');
                    i += 3;
                    continue;
                }
                b'%' => {
                    out.push('%');
                    i += 3;
                    continue;
                }
                _ => {}
            }
        }
        if let Some(ch) = raw[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out.trim().to_owned()
}

/// Decode DXF `MTEXT` rotation (degrees), horizontal `text_anchor` (`1/4/7` start, `2/5/8` middle,
/// `3/6/9` end), and vertical attachment row (`0` top, `1` middle, `2` bottom) from groups
/// `50`, `11/21/31`, and `71`.
pub(super) fn parse_dxf_mtext_layout(
    fields: &[(i32, String, usize)],
    raw_text: &str,
) -> Result<(f64, Option<String>, u8), String> {
    if let Some(reason) = detect_unsupported_mtext_formatting(raw_text) {
        return Err(reason);
    }
    let rot_deg = parse_dxf_mtext_rotation_deg(fields)?;
    let attach = fields
        .iter()
        .find(|(c, _, _)| *c == 71)
        .and_then(|(_, v, _)| v.trim().parse::<i32>().ok())
        .unwrap_or(1);
    if !(1..=9).contains(&attach) {
        return Err(format!(
            "DXF MTEXT attachment point group 71 `{attach}` is outside valid 1..=9 range"
        ));
    }
    let anchor = match (attach - 1) % 3 {
        1 => Some("middle".to_owned()),
        2 => Some("end".to_owned()),
        _ => None,
    };
    let vert_row = ((attach - 1) / 3) as u8;
    Ok((rot_deg, anchor, vert_row))
}

/// Offset (in mm along the downward baseline normal) from the DXF `MTEXT` insertion point to
/// the first line's baseline for `vert_row` (`0` = Top `1..=3`, `1` = Middle `4..=6`,
/// `2` = Bottom `7..=9`).
pub(super) fn mtext_first_line_down_offset(
    vert_row: u8,
    line_count: usize,
    height_mm: f64,
    line_step: f64,
) -> f64 {
    let extra_lines = line_count.saturating_sub(1) as f64;
    match vert_row {
        0 => height_mm,
        1 => 0.5 * height_mm - 0.5 * extra_lines * line_step,
        _ => -extra_lines * line_step,
    }
}

/// Parse DXF HEADER `$INSUNITS` (group `70`): `0` is unitless (`None`), `{1, 4, 5, 6}` map to
/// exact Cadio [`Unit`] values, and any other nonzero or non-integer value is refused upfront
/// rather than silently misinterpreting coordinates in `target_unit`.
pub(super) fn parse_dxf_insunits(
    raw: &str,
    line: usize,
) -> Result<Option<Unit>, DrawingImportError> {
    let num = raw
        .trim()
        .parse::<i32>()
        .map_err(|_| DrawingImportError::Malformed {
            line,
            what: format!("invalid DXF $INSUNITS value `{raw}`"),
        })?;
    match num {
        0 => Ok(None),
        1 => Ok(Some(Unit::Inch)),
        4 => Ok(Some(Unit::Millimetre)),
        5 => Ok(Some(Unit::Centimetre)),
        6 => Ok(Some(Unit::Metre)),
        other => Err(DrawingImportError::Malformed {
            line,
            what: format!(
                "unsupported DXF $INSUNITS code `{other}` (supported: 0=unitless, 1=in, 4=mm, 5=cm, 6=m)"
            ),
        }),
    }
}

/// Decode DXF `MTEXT` orientation in degrees per the DXF specification: group `50` carries radians,
/// groups `11/21/31` carry the WCS X-axis direction vector, and whichever is supplied last takes
/// precedence. Out-of-plane 3D or degenerate direction vectors return an explicit diagnostic error.
pub(super) fn parse_dxf_mtext_rotation_deg(fields: &[(i32, String, usize)]) -> Result<f64, String> {
    #[derive(Clone, Copy)]
    enum Orient {
        Radians(f64),
        Direction,
    }
    let mut dir = [0.0_f64; 3];
    let mut last: Option<Orient> = None;
    for (code, val, _) in fields {
        let Ok(num) = val.trim().parse::<f64>() else {
            continue;
        };
        if !num.is_finite() {
            continue;
        }
        match *code {
            50 => last = Some(Orient::Radians(num)),
            11 => {
                dir[0] = num;
                last = Some(Orient::Direction);
            }
            21 => {
                dir[1] = num;
                last = Some(Orient::Direction);
            }
            31 => {
                dir[2] = num;
                last = Some(Orient::Direction);
            }
            _ => {}
        }
    }
    match last {
        None => Ok(0.0),
        Some(Orient::Radians(rad)) => Ok(rad.to_degrees()),
        Some(Orient::Direction) => {
            if dir[2].abs() > 1e-6 {
                return Err(format!(
                    "DXF MTEXT 3D non-planar direction vector ({:.4}, {:.4}, {:.4}) is unsupported in 2D sheet import",
                    dir[0], dir[1], dir[2]
                ));
            }
            if dir[0].hypot(dir[1]) <= 1e-12 {
                return Err(
                    "DXF MTEXT degenerate zero XY direction vector (11/21) cannot determine text orientation"
                        .to_owned(),
                );
            }
            Ok(dir[1].atan2(dir[0]).to_degrees())
        }
    }
}

/// Choose a standard [`cadio_model::SheetSize`] matching `[w, h]` in mm (or `Custom`).
pub(crate) fn sheet_size_from_extents(width_mm: f64, height_mm: f64) -> cadio_model::SheetSize {
    let w = width_mm.max(10.0);
    let h = height_mm.max(10.0);
    for (std_size, [sw, sh]) in [
        (cadio_model::SheetSize::A4, [297.0, 210.0]),
        (cadio_model::SheetSize::A3, [420.0, 297.0]),
        (cadio_model::SheetSize::A2, [594.0, 420.0]),
    ] {
        if (w - sw).abs() <= 1.5 && (h - sh).abs() <= 1.5 {
            return std_size;
        }
    }
    cadio_model::SheetSize::Custom {
        width_mm: w,
        height_mm: h,
    }
}

/// Return `true` when DXF extrusion-direction group codes `210`/`220`/`230` specify a non-`+Z`
/// OCS normal (such as `(0, 0, -1)` mirrored circles/arcs or tilted 3D planes).
pub(crate) fn dxf_has_non_pos_z_ocs(etype: &str, fields: &[(i32, String, usize)]) -> bool {
    if !matches!(
        etype,
        "CIRCLE"
            | "ARC"
            | "LWPOLYLINE"
            | "POLYLINE"
            | "ELLIPSE"
            | "SPLINE"
            | "TEXT"
            | "MTEXT"
            | "DIMENSION"
            | "LEADER"
            | "MLEADER"
    ) {
        return false;
    }
    let (mut ex, mut ey, mut ez) = (None, None, None);
    for (code, val, _) in fields {
        match *code {
            210 => ex = val.trim().parse::<f64>().ok(),
            220 => ey = val.trim().parse::<f64>().ok(),
            230 => ez = val.trim().parse::<f64>().ok(),
            _ => {}
        }
    }
    if ex.is_none() && ey.is_none() && ez.is_none() {
        return false;
    }
    let (x, y, z) = (ex.unwrap_or(0.0), ey.unwrap_or(0.0), ez.unwrap_or(1.0));
    !(x.is_finite() && y.is_finite() && z.is_finite())
        || x.abs() > 1e-6
        || y.abs() > 1e-6
        || z <= 1e-6
}

pub(crate) type RawDxfEntity = (String, usize, Vec<(i32, String, usize)>);

/// Advance `idx_ent` past trailing `VERTEX`/`SEQEND` sub-entities belonging to a skipped `POLYLINE`.
pub(crate) fn dxf_skip_polyline_children(raw_entities: &[RawDxfEntity], idx_ent: &mut usize) {
    while *idx_ent + 1 < raw_entities.len() {
        match raw_entities[*idx_ent + 1].0.as_str() {
            "VERTEX" => *idx_ent += 1,
            "SEQEND" => {
                *idx_ent += 1;
                break;
            }
            _ => break,
        }
    }
}

pub(crate) fn compute_dxf_sheet_size(
    content: &cadio_model::ImportedDrawingContent,
    lim_min: Option<[f64; 2]>,
    lim_max: Option<[f64; 2]>,
    ext_min: Option<[f64; 2]>,
    ext_max: Option<[f64; 2]>,
    to_mm: f64,
) -> (f64, f64) {
    if let (Some(lo), Some(hi)) = (lim_min, lim_max) {
        let w = (hi[0] - lo[0]) * to_mm;
        let h = (hi[1] - lo[1]) * to_mm;
        if w > 10.0 && h > 10.0 {
            return (w, h);
        }
    }
    if let (Some(lo), Some(hi)) = (ext_min, ext_max) {
        let w = (hi[0] - lo[0]) * to_mm;
        let h = (hi[1] - lo[1]) * to_mm;
        if w > 10.0 && h > 10.0 {
            return (w, h);
        }
    }
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    let mut include = |p: [f64; 2]| {
        lo[0] = lo[0].min(p[0]);
        lo[1] = lo[1].min(p[1]);
        hi[0] = hi[0].max(p[0]);
        hi[1] = hi[1].max(p[1]);
    };
    for ent in &content.entities {
        match &ent.curve {
            cadio_model::ImportedCurve2D::Line { start, end } => {
                include(*start);
                include(*end);
            }
            cadio_model::ImportedCurve2D::Circle { center, radius }
            | cadio_model::ImportedCurve2D::Arc { center, radius, .. } => {
                include([center[0] - radius, center[1] - radius]);
                include([center[0] + radius, center[1] + radius]);
            }
            cadio_model::ImportedCurve2D::Polyline { points, .. } => {
                for p in points {
                    include(*p);
                }
            }
        }
    }
    if lo[0].is_finite() && hi[0].is_finite() {
        ((hi[0] - lo[0]).max(20.0), (hi[1] - lo[1]).max(20.0))
    } else {
        (297.0, 210.0)
    }
}

pub(crate) fn aci_to_rgb(aci: i32) -> [u8; 3] {
    match aci {
        1 => [255, 0, 0],
        2 => [255, 255, 0],
        3 => [0, 255, 0],
        4 => [0, 255, 255],
        5 => [0, 0, 255],
        6 => [255, 0, 255],
        8 | 9 => [128, 128, 128],
        _ => [0, 0, 0],
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit tests fail fast"
)]
mod tests {
    use super::import_svg_drawing_str;
    use cadio_model::Unit;

    #[test]
    fn svg_clip_path_and_mask_are_reported_unmapped_and_skipped_without_unclipped_geometry() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <defs>
    <clipPath id="c1"><rect x="0" y="0" width="50" height="50"/></clipPath>
    <mask id="m1"><rect x="0" y="0" width="50" height="50"/></mask>
  </defs>
  <g id="KEPT">
    <line x1="0" y1="0" x2="40" y2="0" clip-path="none" style="mask: none"/>
    <line x1="0" y1="10" x2="40" y2="10" clip-path="url(#c1)" style="clip-path: none"/>
    <rect x="0" y="0" width="80" height="80" clip-path="url(#c1)"/>
    <circle cx="50" cy="50" r="20" style="mask: url(#m1) !important; mask: none"/>
    <text x="10" y="20" clip-path="url(#c1)">CLIPPED_LABEL</text>
  </g>
  <g id="CLIPPED_GROUP" style="clip-path: url(#c1)">
    <line x1="0" y1="20" x2="90" y2="20"/>
    <circle cx="30" cy="30" r="10"/>
  </g>
  <g id="MASKED_GROUP" mask="url(#m1)">
    <rect x="5" y="5" width="30" height="30"/>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("valid SVG with kept and clipped elements");
        let imported = sheet.imported.as_ref().expect("imported SVG content");

        // Only the two unclipped lines (`clip-path="none"` and CSS `clip-path: none` override)
        // are emitted and counted as preserved.
        assert_eq!(imported.entities.len(), 2);
        assert!(imported.texts.is_empty());
        assert_eq!(report.preserved_counts.get("line").copied(), Some(2));
        assert!(!report.preserved_counts.contains_key("rect"));
        assert!(!report.preserved_counts.contains_key("circle"));
        assert!(!report.preserved_counts.contains_key("text"));

        // Every clipped/masked element and container is explicitly reported unmapped.
        assert_eq!(report.unmapped_entities.len(), 5);
        let kinds: Vec<&str> = report
            .unmapped_entities
            .iter()
            .map(|u| u.entity_type.as_str())
            .collect();
        assert_eq!(kinds, vec!["<rect>", "<circle>", "<text>", "<g>", "<g>"]);
        assert!(
            report
                .unmapped_entities
                .iter()
                .all(|u| u.reason.contains("clip-path") || u.reason.contains("mask"))
        );
        assert_eq!(report.unmapped_entities[3].layer, "CLIPPED_GROUP");
        assert_eq!(report.unmapped_entities[4].layer, "MASKED_GROUP");
        assert!(!imported.layers.contains_key("CLIPPED_GROUP"));
        assert!(!imported.layers.contains_key("MASKED_GROUP"));
    }

    #[test]
    fn svg_positioned_tspan_emits_separate_notes_and_reports_unresolvable_offsets() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="NOTES">
    <text x="10" y="20" font-size="4">
      <tspan x="10" y="20">DRILL</tspan>
      <tspan x="10" dy="6">Ø10 THRU</tspan>
      <tspan x="10" dy="1.5em">2 PLACES</tspan>
    </text>
    <text x="10" y="50" font-size="4">NOTE <tspan font-weight="bold">A</tspan></text>
    <text x="10" y="70" font-size="4">PREFIX<tspan dx="5">SHIFTED</tspan><tspan x="10 20">LIST</tspan></text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("valid SVG with positioned and unpositioned tspans");
        let imported = sheet.imported.as_ref().expect("imported content");

        // Multi-line positioned tspans produce distinct notes at their resolved Y-up mm positions,
        // unpositioned inline tspan concatenates cleanly, and unresolvable tspans are reported.
        assert_eq!(imported.texts.len(), 5);
        assert_eq!(imported.texts[0].text, "DRILL");
        assert!((imported.texts[0].position_mm[0] - 10.0).abs() < 1e-6);
        assert!((imported.texts[0].position_mm[1] - 80.0).abs() < 1e-6);

        assert_eq!(imported.texts[1].text, "Ø10 THRU");
        assert!((imported.texts[1].position_mm[0] - 10.0).abs() < 1e-6);
        assert!((imported.texts[1].position_mm[1] - 74.0).abs() < 1e-6);

        assert_eq!(imported.texts[2].text, "2 PLACES");
        assert!((imported.texts[2].position_mm[0] - 10.0).abs() < 1e-6);
        assert!((imported.texts[2].position_mm[1] - 68.0).abs() < 1e-6);

        assert_eq!(imported.texts[3].text, "NOTE A");
        assert_eq!(imported.texts[4].text, "PREFIX");

        assert_eq!(report.unmapped_entities.len(), 2);
        assert!(
            report
                .unmapped_entities
                .iter()
                .all(|u| u.entity_type == "<tspan>")
        );
    }

    #[test]
    fn svg_unpositioned_hidden_tspan_does_not_leak_into_visible_parent_text() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="NOTES">
    <text x="10" y="20">DRILL<tspan display="none"> DO NOT USE</tspan></text>
    <text x="10" y="30">REAM<tspan style="display: none"> SECRET</tspan> H7</text>
    <text x="10" y="40">BORE<tspan visibility="hidden"> HIDDEN<tspan visibility="visible"> Ø12</tspan></tspan></text>
    <text x="10" y="50">TAP<tspan display="none"> NO<tspan visibility="visible"> STILL NO</tspan></tspan></text>
  </g>
</svg>"##;

        let (sheet, _report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("valid SVG with hidden tspans");
        let imported = sheet.imported.as_ref().expect("imported content");
        let texts: Vec<&str> = imported.texts.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(texts, vec!["DRILL", "REAM H7", "BORE Ø12", "TAP"]);
        assert!(imported.texts.iter().all(|t| t.visible));
    }

    #[test]
    fn svg_style_blocks_and_filter_attributes_are_explicitly_reported_unmapped() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <style>.hidden { display: none; }</style>
  <defs>
    <style>.muted { visibility: hidden; }</style>
    <filter id="f1"><feGaussianBlur stdDeviation="2"/></filter>
  </defs>
  <g id="OUTLINE">
    <line x1="0" y1="0" x2="50" y2="0" filter="none"/>
    <rect x="0" y="0" width="20" height="20" filter="url(#f1)"/>
    <circle cx="20" cy="20" r="5" style="filter: blur(2px)"/>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("valid SVG with style blocks and filter attributes");
        let imported = sheet.imported.as_ref().expect("imported content");
        assert_eq!(imported.entities.len(), 1);
        assert_eq!(report.preserved_counts.get("line").copied(), Some(1));
        assert!(!report.preserved_counts.contains_key("rect"));
        assert!(!report.preserved_counts.contains_key("circle"));

        let kinds: Vec<&str> = report
            .unmapped_entities
            .iter()
            .map(|u| u.entity_type.as_str())
            .collect();
        assert_eq!(kinds, vec!["<style>", "<style>", "<rect>", "<circle>"]);
        assert!(report.unmapped_entities[2].reason.contains("filter"));
        assert!(report.unmapped_entities[3].reason.contains("filter"));
    }

    #[test]
    fn svg_xml_numeric_character_references_decode_in_single_pass() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="NOTES" data-title="&#216;10 SHAFT &amp;#216;">
    <text x="10" y="20">&#216;10 &#177;0.1</text>
    <text x="10" y="30">&#xD8;12 &#xB1;0.05 &amp;#216;</text>
  </g>
</svg>"##;

        let (sheet, _report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with decimal and hex XML character references");
        let imported = sheet.imported.as_ref().expect("imported content");
        assert_eq!(imported.texts.len(), 2);
        assert_eq!(imported.texts[0].text, "Ø10 ±0.1");
        assert_eq!(imported.texts[1].text, "Ø12 ±0.05 &#216;");
        assert_eq!(
            imported.title_block.title.as_deref(),
            Some("Ø10 SHAFT &#216;")
        );
    }

    #[test]
    fn dxf_disconnected_c_minus_1_spline_reports_unmapped_without_bridging() {
        use super::import_dxf_drawing_str;

        let dxf = "\
0\nSECTION\n2\nENTITIES\n\
0\nLINE\n8\nOUTLINE\n10\n0.0\n20\n0.0\n11\n20.0\n21\n0.0\n\
0\nSPLINE\n8\nCURVE\n70\n8\n71\n1\n72\n6\n73\n4\n74\n0\n\
40\n0.0\n40\n0.0\n40\n0.5\n40\n0.5\n40\n1.0\n40\n1.0\n\
10\n0.0\n20\n0.0\n10\n1.0\n20\n0.0\n10\n10.0\n20\n10.0\n10\n11.0\n20\n10.0\n\
0\nENDSEC\n0\nEOF\n";

        let (sheet, report) = import_dxf_drawing_str(dxf, Unit::Millimetre, Some(0.01))
            .expect("DXF with valid line and disconnected spline");
        let imported = sheet.imported.as_ref().expect("imported content");
        assert_eq!(
            imported.entities.len(),
            1,
            "disconnected spline must not emit a fabricated bridge polyline"
        );
        assert!(
            report
                .unmapped_entities
                .iter()
                .any(|u| u.entity_type == "SPLINE"),
            "disconnected C^-1 spline must be reported unmapped: {:?}",
            report.unmapped_entities
        );
    }

    #[test]
    fn svg_dim_callout_labels_avoid_synthetic_leaders_and_inherit_group_font_size() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="200mm" viewBox="0 0 100 100" style="font-size: 6">
  <g id="dimensions">
    <line x1="10" y1="20" x2="50" y2="20"/>
    <text x="30" y="18">40.00</text>
  </g>
  <g id="CALLOUTS" font-size="10">
    <text x="15" y="40">DRILL</text>
  </g>
  <g id="NOTES" font-size="1.5em">
    <text x="10" y="70">SCALED</text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with dimensions, callouts, and inherited font-size");
        // No synthetic [x + 6, y + 4] LeaderNote annotations fabricated on import.
        assert!(
            sheet.annotations.values().flatten().next().is_none(),
            "SVG dimension/callout text must not fabricate synthetic LeaderNote stems"
        );
        let imported = sheet.imported.as_ref().expect("imported content");
        assert_eq!(imported.dimensions.len(), 1);
        assert_eq!(imported.callouts.len(), 1);
        assert_eq!(imported.texts.len(), 3);
        assert_eq!(report.preserved_counts.get("dimension_text"), Some(&1));
        assert_eq!(report.preserved_counts.get("callout_text"), Some(&1));

        // 200mm / 100 viewBox = 2.0 mm/user scale:
        // 1. `<g id="dimensions">` inherits root `style="font-size: 6"` -> 6 * 2 = 12 mm at exact [60, 164].
        assert_eq!(imported.texts[0].text, "40.00");
        assert!((imported.texts[0].position_mm[0] - 60.0).abs() < 1e-6);
        assert!((imported.texts[0].position_mm[1] - 164.0).abs() < 1e-6);
        assert!((imported.texts[0].height_mm - 12.0).abs() < 1e-6);

        // 2. `<g id="CALLOUTS" font-size="10">` -> 10 * 2 = 20 mm at exact [30, 120].
        assert_eq!(imported.texts[1].text, "DRILL");
        assert!((imported.texts[1].position_mm[0] - 30.0).abs() < 1e-6);
        assert!((imported.texts[1].position_mm[1] - 120.0).abs() < 1e-6);
        assert!((imported.texts[1].height_mm - 20.0).abs() < 1e-6);

        // 3. `<g id="NOTES" font-size="1.5em">` inherits root 6 * 1.5 = 9 user units -> 9 * 2 = 18 mm.
        assert_eq!(imported.texts[2].text, "SCALED");
        assert!((imported.texts[2].height_mm - 18.0).abs() < 1e-6);
    }

    #[test]
    fn svg_text_anchor_inherits_and_round_trips_through_svg_dxf_and_pdf() {
        use cadio_kernel::hlr::{ResolvedAnnotation, ResolvedSheet, ResolvedView, TitleBlock};
        use cadio_model::drawing::{AnnotationGeometry, LinetypeSemantic, ToleranceSpec};

        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100" text-anchor="middle">
  <g id="NOTES">
    <text x="50" y="20">CENTER</text>
  </g>
  <g id="ALIGNED" style="text-anchor: end">
    <text x="80" y="40">RIGHT<tspan x="85" y="50">SPAN</tspan></text>
    <text x="10" y="60" text-anchor="start">LEFT</text>
  </g>
</svg>"##;

        let (sheet, _report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with inherited and overridden text-anchor");
        let imported = sheet.imported.as_ref().expect("imported content");
        assert_eq!(imported.texts.len(), 4);
        assert_eq!(imported.texts[0].text, "CENTER");
        assert_eq!(imported.texts[0].text_anchor.as_deref(), Some("middle"));
        assert_eq!(imported.texts[1].text, "RIGHT");
        assert_eq!(imported.texts[1].text_anchor.as_deref(), Some("end"));
        assert_eq!(imported.texts[2].text, "SPAN");
        assert_eq!(imported.texts[2].text_anchor.as_deref(), Some("end"));
        assert_eq!(imported.texts[3].text, "LEFT");
        assert_eq!(imported.texts[3].text_anchor, None);

        let annotations: Vec<ResolvedAnnotation> = imported
            .texts
            .iter()
            .map(|note| ResolvedAnnotation {
                geometry: AnnotationGeometry::LeaderNote {
                    anchor_mm: note.position_mm,
                    knee_mm: note.position_mm,
                    text: note.text.clone(),
                },
                tolerance: ToleranceSpec::None,
                datums: Vec::new(),
                linetype: LinetypeSemantic::Dimension,
                label_override: None,
                text_height_mm: Some(note.height_mm),
                text_rotation_deg: Some(note.rotation_deg),
                text_anchor: note.text_anchor.clone(),
            })
            .collect();
        let resolved = ResolvedSheet {
            size_mm: [100.0, 100.0],
            title_block: TitleBlock::default(),
            views: vec![ResolvedView {
                name: "imported".to_owned(),
                label: "IMPORTED".to_owned(),
                bounds_mm: ([0.0, 0.0], [100.0, 100.0]),
                curves: Vec::new(),
                callouts: Vec::new(),
                annotations,
            }],
        };

        // SVG round-trip preserves text-anchor attributes.
        let svg_out = crate::svg::svg_resolved_sheet(&resolved).expect("SVG export");
        assert!(svg_out.contains("text-anchor=\"middle\""));
        assert!(svg_out.contains("text-anchor=\"end\""));
        let (re_svg, _) =
            import_svg_drawing_str(&svg_out, Unit::Millimetre, None).expect("re-import SVG");
        let re_svg_texts = &re_svg.imported.as_ref().expect("re-imported SVG").texts;
        assert!(
            re_svg_texts
                .iter()
                .any(|t| t.text == "CENTER" && t.text_anchor.as_deref() == Some("middle"))
        );
        assert!(
            re_svg_texts
                .iter()
                .any(|t| t.text == "RIGHT" && t.text_anchor.as_deref() == Some("end"))
        );

        // DXF round-trip preserves group 72 alignment + alignment point (11/21).
        let dxf_out = crate::dxf::dxf_resolved_sheet_text(&resolved).expect("DXF export");
        let dxf_drawing = crate::dxf::read_dxf_str(&dxf_out).expect("read exported DXF");
        assert!(dxf_drawing.entities.iter().any(|e| matches!(
            e,
            crate::dxf::DxfEntity::Text { text, halign: 1, position, .. }
                if text == "CENTER" && (position[0] - 50.0).abs() < 1e-3
        )));
        assert!(dxf_drawing.entities.iter().any(|e| matches!(
            e,
            crate::dxf::DxfEntity::Text { text, halign: 2, position, .. }
                if text == "RIGHT" && (position[0] - 80.0).abs() < 1e-3
        )));
        let (re_dxf, _) =
            super::import_dxf_drawing_str(&dxf_out, Unit::Millimetre, None).expect("re-import DXF");
        let re_dxf_texts = &re_dxf.imported.as_ref().expect("re-imported DXF").texts;
        assert!(
            re_dxf_texts
                .iter()
                .any(|t| t.text == "CENTER" && t.text_anchor.as_deref() == Some("middle"))
        );
        assert!(
            re_dxf_texts
                .iter()
                .any(|t| t.text == "RIGHT" && t.text_anchor.as_deref() == Some("end"))
        );

        // PDF export renders valid bytes and shifts middle/end anchors left of the nominal X.
        let pdf_bytes = crate::pdf::pdf_resolved_sheet_bytes(&resolved).expect("PDF export");
        let pdf_text = String::from_utf8_lossy(&pdf_bytes);
        assert!(pdf_text.starts_with("%PDF-1.4"));
        assert!(pdf_text.contains("(CENTER) Tj"));
        assert!(pdf_text.contains("(RIGHT) Tj"));
        assert!(pdf_text.contains("(LEFT) Tj"));
    }

    #[test]
    fn svg_cdata_preserves_literal_text_without_entity_unescaping_and_rejects_unterminated() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <title><![CDATA[PLATE &lt;A&gt;]]></title>
  <style><![CDATA[.hid { display: none; } /* a > b */]]></style>
  <g id="NOTES">
    <text x="10" y="20">DRILL &#216;10 <![CDATA[THRU &amp; <RAW>]]></text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with XML CDATA sections");
        let imported = sheet.imported.as_ref().expect("imported content");
        assert_eq!(imported.texts.len(), 1);
        assert_eq!(imported.texts[0].text, "DRILL Ø10 THRU &amp; <RAW>");
        assert_eq!(
            imported.title_block.title.as_deref(),
            Some("PLATE &lt;A&gt;")
        );
        assert!(
            report
                .unmapped_entities
                .iter()
                .any(|u| u.entity_type == "<style>"),
            "style block with CDATA must still be reported unmapped"
        );

        let unterminated = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm">
  <text x="10" y="20"><![CDATA[unterminated</text>
</svg>"##;
        let err = import_svg_drawing_str(unterminated, Unit::Millimetre, None)
            .expect_err("unterminated CDATA must return Malformed");
        assert!(
            matches!(err, cadio_model::DrawingImportError::Malformed { ref what, .. } if what.contains("CDATA")),
            "expected Malformed CDATA error, got {err:?}"
        );
    }

    #[test]
    fn svg_trailing_text_after_positioned_tspan_reports_unmapped_without_merging() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="NOTES">
    <text x="10" y="20">A<tspan x="30">B</tspan>C</text>
    <text x="10" y="40">X<tspan x="30">Y</tspan>   <tspan x="60">Z</tspan></text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with trailing text after positioned tspan");
        let imported = sheet.imported.as_ref().expect("imported content");
        let labels: Vec<&str> = imported.texts.iter().map(|t| t.text.as_str()).collect();
        // `A` at x=10, `B` at x=30, `X` at x=10, `Y` at x=30, `Z` at x=60; trailing `C` is NOT merged into `A`.
        assert_eq!(labels, vec!["A", "B", "X", "Y", "Z"]);
        assert!((imported.texts[0].position_mm[0] - 10.0).abs() < 1e-6);
        assert!((imported.texts[1].position_mm[0] - 30.0).abs() < 1e-6);
        assert!((imported.texts[4].position_mm[0] - 60.0).abs() < 1e-6);

        assert_eq!(
            report.unmapped_entities.len(),
            1,
            "only trailing non-whitespace text `C` should be reported unmapped, not whitespace between positioned spans: {:?}",
            report.unmapped_entities
        );
        assert_eq!(report.unmapped_entities[0].entity_type, "<text>");
        assert!(
            report.unmapped_entities[0]
                .reason
                .contains("positioned <tspan>"),
            "unexpected reason: {}",
            report.unmapped_entities[0].reason
        );
    }

    #[test]
    fn svg_unpositioned_tspan_preserves_font_size_anchor_and_visible_override_or_reports_unmapped()
    {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="NOTES">
    <text x="10" y="20" font-size="10"><tspan font-size="5" text-anchor="middle">DRILL</tspan></text>
    <text x="10" y="40" visibility="hidden"><tspan visibility="visible">SHOWN</tspan></text>
    <text x="10" y="60" font-size="10">PREFIX <tspan font-size="5">SMALL</tspan></text>
    <text x="10" y="80" font-size="10"><tspan font-size="5">HEAD</tspan> TAIL</text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with unpositioned styled/visible-override tspans");
        let imported = sheet.imported.as_ref().expect("imported content");
        assert_eq!(imported.texts.len(), 4);

        // 1. `<tspan font-size="5" text-anchor="middle">` overrides parent font-size=10.
        assert_eq!(imported.texts[0].text, "DRILL");
        assert!((imported.texts[0].height_mm - 5.0).abs() < 1e-6);
        assert_eq!(imported.texts[0].text_anchor.as_deref(), Some("middle"));
        assert!(imported.texts[0].visible);

        // 2. `<text visibility="hidden"><tspan visibility="visible">SHOWN</tspan></text>` stays visible.
        assert_eq!(imported.texts[1].text, "SHOWN");
        assert!(imported.texts[1].visible);

        // 3. `PREFIX <tspan font-size="5">SMALL</tspan>` keeps `PREFIX` at 10mm and reports `<tspan>` unmapped.
        assert_eq!(imported.texts[2].text, "PREFIX");
        assert!((imported.texts[2].height_mm - 10.0).abs() < 1e-6);

        // 4. `<tspan font-size="5">HEAD</tspan> TAIL` emits `HEAD` at 5mm and reports trailing `TAIL` unmapped.
        assert_eq!(imported.texts[3].text, "HEAD");
        assert!((imported.texts[3].height_mm - 5.0).abs() < 1e-6);

        assert_eq!(
            report.unmapped_entities.len(),
            2,
            "expected unmapped `<tspan>` after `PREFIX` and trailing `<text>` after `HEAD`: {:?}",
            report.unmapped_entities
        );
        assert_eq!(report.unmapped_entities[0].entity_type, "<tspan>");
        assert_eq!(report.unmapped_entities[1].entity_type, "<text>");
    }

    #[test]
    fn svg_text_applies_dx_dy_offsets_and_reports_unmapped_coord_lists_and_rotate() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="NOTES">
    <text x="10" y="20" dx="5" dy="3">DRILL</text>
    <text x="10" y="40" font-size="4" dx="1.5em" dy="-0.5em">EM_SHIFT</text>
    <text x="10 20" y="60">LIST_X</text>
    <text x="10" y="80" rotate="15">GLYPH_ROT</text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with text dx/dy offsets and unsupported coord list / rotate");
        let imported = sheet.imported.as_ref().expect("imported content");
        assert_eq!(imported.texts.len(), 2);

        // 1. x=10+5=15, y=20+3=23 -> Y-up sheet [15, 77].
        assert_eq!(imported.texts[0].text, "DRILL");
        assert!((imported.texts[0].position_mm[0] - 15.0).abs() < 1e-6);
        assert!((imported.texts[0].position_mm[1] - 77.0).abs() < 1e-6);

        // 2. x=10 + 1.5*4 = 16, y=40 - 0.5*4 = 38 -> Y-up sheet [16, 62].
        assert_eq!(imported.texts[1].text, "EM_SHIFT");
        assert!((imported.texts[1].position_mm[0] - 16.0).abs() < 1e-6);
        assert!((imported.texts[1].position_mm[1] - 62.0).abs() < 1e-6);

        // 3 & 4. Multi-value x list and per-glyph rotate attribute are reported unmapped and skipped.
        assert_eq!(report.unmapped_entities.len(), 2);
        assert!(
            report
                .unmapped_entities
                .iter()
                .all(|u| u.entity_type == "<text>")
        );
        assert!(report.unmapped_entities[0].reason.contains("list"));
        assert!(report.unmapped_entities[1].reason.contains("rotate"));
    }

    #[test]
    fn dxf_mtext_splits_paragraph_breaks_along_rotated_baseline_normal() {
        use std::f64::consts::FRAC_PI_2;

        use super::import_dxf_drawing_str;

        let dxf = format!(
            "\
0\nSECTION\n2\nENTITIES\n\
0\nMTEXT\n8\nNOTES\n10\n20.0\n20\n50.0\n40\n3.0\n44\n1.0\n50\n0.0\n1\nDRILL\\P%%c10 THRU\n\
0\nMTEXT\n8\nNOTES\n10\n10.0\n20\n10.0\n40\n3.0\n50\n{FRAC_PI_2}\n1\nRAD1\\PRAD2\n\
0\nMTEXT\n8\nNOTES\n10\n30.0\n20\n10.0\n40\n3.0\n50\n0.0\n11\n0.0\n21\n1.0\n31\n0.0\n1\nDIR1\\PDIR2\n\
0\nMTEXT\n8\nNOTES\n10\n50.0\n20\n10.0\n40\n3.0\n11\n0.0\n21\n1.0\n31\n0.0\n50\n0.0\n1\nOVERRIDE\n\
0\nMTEXT\n8\nNOTES\n10\n70.0\n20\n10.0\n40\n3.0\n11\n0.0\n21\n0.0\n31\n1.0\n1\nOUT_OF_PLANE\n\
0\nENDSEC\n0\nEOF\n"
        );

        let (sheet, report) = import_dxf_drawing_str(&dxf, Unit::Millimetre, None)
            .expect("DXF with radian/direction/precedence/3D MTEXT orientations");
        let imported = sheet.imported.as_ref().expect("imported content");
        assert_eq!(report.preserved_counts.get("MTEXT"), Some(&4));
        assert_eq!(imported.texts.len(), 7);

        // 1. Horizontal MTEXT (rot=0, default 71=1 Top-Left, h=3, pitch=5):
        //    cap top at y=50 -> line 0 baseline at y=47, line 1 baseline at y=42.
        assert_eq!(imported.texts[0].text, "DRILL");
        assert!((imported.texts[0].position_mm[0] - 20.0).abs() < 1e-6);
        assert!((imported.texts[0].position_mm[1] - 47.0).abs() < 1e-6);
        assert_eq!(imported.texts[1].text, "Ø10 THRU");
        assert!((imported.texts[1].position_mm[0] - 20.0).abs() < 1e-6);
        assert!((imported.texts[1].position_mm[1] - 42.0).abs() < 1e-6);

        // 2. Group 50 = pi/2 radians => 90 deg CCW: down normal is +X (+3 for cap height, +5 pitch).
        assert_eq!(imported.texts[2].text, "RAD1");
        assert!((imported.texts[2].rotation_deg - 90.0).abs() < 1e-6);
        assert!((imported.texts[2].position_mm[0] - 13.0).abs() < 1e-6);
        assert_eq!(imported.texts[3].text, "RAD2");
        assert!((imported.texts[3].position_mm[0] - 18.0).abs() < 1e-6);
        assert!((imported.texts[3].position_mm[1] - 10.0).abs() < 1e-6);

        // 3. WCS direction (0, 1, 0) supplied AFTER group 50 = 0 overrides to 90 deg CCW.
        assert_eq!(imported.texts[4].text, "DIR1");
        assert!((imported.texts[4].rotation_deg - 90.0).abs() < 1e-6);
        assert!((imported.texts[4].position_mm[0] - 33.0).abs() < 1e-6);
        assert_eq!(imported.texts[5].text, "DIR2");
        assert!((imported.texts[5].position_mm[0] - 38.0).abs() < 1e-6);
        assert!((imported.texts[5].position_mm[1] - 10.0).abs() < 1e-6);

        // 4. Group 50 = 0 supplied AFTER direction (0, 1, 0) overrides back to 0 deg.
        assert_eq!(imported.texts[6].text, "OVERRIDE");
        assert!(imported.texts[6].rotation_deg.abs() < 1e-6);

        // 5. Out-of-plane 3D direction (0, 0, 1) is reported unmapped without emitting broken 2D text.
        assert_eq!(report.unmapped_entities.len(), 1);
        assert_eq!(report.unmapped_entities[0].entity_type, "MTEXT");
        assert!(report.unmapped_entities[0].reason.contains("non-planar"));
    }

    #[test]
    fn dxf_unicode_escapes_and_mtext_group_71_attachment_points() {
        use super::import_dxf_drawing_str;

        let dxf = "\
0\nSECTION\n2\nENTITIES\n\
0\nTEXT\n8\nNOTES\n10\n10.0\n20\n20.0\n40\n3.0\n1\n90\\U+00B0 \\U+00D810 \\U+00B10.05 \\\\U+00B0\n\
0\nMTEXT\n8\nNOTES\n10\n80.0\n20\n60.0\n40\n3.0\n71\n3\n1\nTOP_RIGHT\\PLINE2\n\
0\nMTEXT\n8\nNOTES\n10\n50.0\n20\n40.0\n40\n3.0\n71\n5\n1\nMID_CENTER\\PLINE2\n\
0\nMTEXT\n8\nNOTES\n10\n20.0\n20\n10.0\n40\n3.0\n71\n7\n1\nBOT_LEFT\\PLINE2\n\
0\nENDSEC\n0\nEOF\n";

        let (sheet, report) = import_dxf_drawing_str(dxf, Unit::Millimetre, None)
            .expect("DXF with \\U+XXXX escapes and MTEXT group 71 attachment points");
        assert!(report.unmapped_entities.is_empty());
        let imported = sheet.imported.as_ref().expect("imported content");
        assert_eq!(imported.texts.len(), 7);

        // 1. Single-pass Unicode escape decoding respects `\\` escaped backslashes.
        assert_eq!(imported.texts[0].text, "90° Ø10 ±0.05 \\U+00B0");

        // 2. 71=3 (Top-Right): anchor="end", cap top at y=60 -> baselines at y=57 and y=52.
        assert_eq!(imported.texts[1].text, "TOP_RIGHT");
        assert_eq!(imported.texts[1].text_anchor.as_deref(), Some("end"));
        assert!((imported.texts[1].position_mm[1] - 57.0).abs() < 1e-6);
        assert_eq!(imported.texts[2].text, "LINE2");
        assert_eq!(imported.texts[2].text_anchor.as_deref(), Some("end"));
        assert!((imported.texts[2].position_mm[1] - 52.0).abs() < 1e-6);

        // 3. 71=5 (Middle-Center): anchor="middle", 2-line block centered at y=40
        //    (block_h = 3 + 5 = 8 => [36, 44], baselines at y=41 and y=36).
        assert_eq!(imported.texts[3].text, "MID_CENTER");
        assert_eq!(imported.texts[3].text_anchor.as_deref(), Some("middle"));
        assert!((imported.texts[3].position_mm[1] - 41.0).abs() < 1e-6);
        assert_eq!(imported.texts[4].text, "LINE2");
        assert_eq!(imported.texts[4].text_anchor.as_deref(), Some("middle"));
        assert!((imported.texts[4].position_mm[1] - 36.0).abs() < 1e-6);

        // 4. 71=7 (Bottom-Left): anchor=None, line 1 baseline at y=10, line 0 at y=15.
        assert_eq!(imported.texts[5].text, "BOT_LEFT");
        assert_eq!(imported.texts[5].text_anchor, None);
        assert!((imported.texts[5].position_mm[1] - 15.0).abs() < 1e-6);
        assert_eq!(imported.texts[6].text, "LINE2");
        assert!((imported.texts[6].position_mm[1] - 10.0).abs() < 1e-6);
    }

    #[test]
    fn svg_non_similarity_text_transforms_report_unmapped_and_skip() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="NOTES">
    <text x="10" y="20" transform="translate(5 5) rotate(30) scale(2)">UNIFORM</text>
    <text x="10" y="40" transform="scale(2 1)">STRETCHED</text>
    <text x="10" y="60" transform="skewX(20)">SHEARED</text>
    <text x="10" y="80" transform="scale(-1 1)"><tspan>MIRRORED</tspan></text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with uniform, nonuniform, sheared, and reflected text transforms");
        let imported = sheet.imported.as_ref().expect("imported content");
        assert_eq!(imported.texts.len(), 1);
        assert_eq!(imported.texts[0].text, "UNIFORM");
        assert!((imported.texts[0].rotation_deg - (-30.0)).abs() < 1e-4);

        assert_eq!(report.unmapped_entities.len(), 3);
        assert!(
            report
                .unmapped_entities
                .iter()
                .all(|u| u.entity_type == "<text>")
        );
        assert!(report.unmapped_entities[0].reason.contains("nonuniform"));
        assert!(report.unmapped_entities[1].reason.contains("sheared"));
        assert!(report.unmapped_entities[2].reason.contains("reflected"));
    }

    #[test]
    fn dxf_insunits_refuses_unsupported_nonzero_and_non_integer_codes_while_accepting_zero() {
        use super::import_dxf_drawing_str;

        let make_dxf = |insunits: &str| {
            format!(
                "\
0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n{insunits}\n0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n0\nLINE\n8\n0\n10\n0.0\n20\n0.0\n11\n10.0\n21\n0.0\n0\nENDSEC\n0\nEOF\n"
            )
        };

        // $INSUNITS=0 (unitless) succeeds cleanly and adopts target_unit.
        let (_sheet, report) = import_dxf_drawing_str(&make_dxf("0"), Unit::Millimetre, None)
            .expect("unitless DXF ($INSUNITS=0) must succeed");
        assert_eq!(report.source_unit, None);

        // $INSUNITS=2 (feet) is explicitly refused instead of silently scaling 1 ft as 1 mm.
        let err_feet = import_dxf_drawing_str(&make_dxf("2"), Unit::Millimetre, None)
            .expect_err("unsupported $INSUNITS=2 must be refused");
        assert!(
            matches!(err_feet, cadio_model::DrawingImportError::Malformed { ref what, .. } if what.contains("$INSUNITS") && what.contains('2')),
            "expected explicit $INSUNITS=2 refusal, got {err_feet:?}"
        );

        // Non-integer $INSUNITS is also explicitly refused.
        let err_bad = import_dxf_drawing_str(&make_dxf("feet"), Unit::Millimetre, None)
            .expect_err("non-integer $INSUNITS must be refused");
        assert!(
            matches!(err_bad, cadio_model::DrawingImportError::Malformed { ref what, .. } if what.contains("$INSUNITS")),
            "expected explicit invalid $INSUNITS refusal, got {err_bad:?}"
        );
    }

    #[test]
    fn svg_zero_opacity_suppresses_subtree_and_sub_half_mm_text_heights_are_preserved() {
        use super::import_dxf_drawing_str;

        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="HIDDEN_OPACITY" opacity="0">
    <text x="10" y="20" opacity="1" visibility="visible">DO NOT USE</text>
  </g>
  <g id="HIDDEN_CSS" style="opacity: 0%">
    <text x="10" y="30">HIDDEN CSS</text>
  </g>
  <g id="VISIBLE_OVERRIDE" opacity="0" style="opacity: 1">
    <text x="10" y="40" font-size="0.2">FINE_SVG</text>
    <text x="10" y="50" font-size="1"><tspan font-size="0.25">FINE_TSPAN</tspan></text>
    <text x="10" y="60" font-size="2">KEPT<tspan opacity="0"> SECRET</tspan></text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with zero opacity and sub-0.5 mm text heights");
        assert!(report.unmapped_entities.is_empty());
        let imported = sheet.imported.as_ref().expect("imported content");
        let hidden_1 = imported
            .texts
            .iter()
            .find(|t| t.text == "DO NOT USE")
            .expect("DO NOT USE recorded with visible=false");
        assert!(
            !hidden_1.visible,
            "child inside opacity=\"0\" group must stay non-overridably hidden"
        );
        let hidden_2 = imported
            .texts
            .iter()
            .find(|t| t.text == "HIDDEN CSS")
            .expect("HIDDEN CSS recorded with visible=false");
        assert!(!hidden_2.visible);

        let fine_svg = imported
            .texts
            .iter()
            .find(|t| t.text == "FINE_SVG")
            .expect("FINE_SVG visible via style override");
        assert!(fine_svg.visible);
        assert!(
            (fine_svg.height_mm - 0.2).abs() < 1e-9,
            "expected exact 0.2 mm SVG text height, got {}",
            fine_svg.height_mm
        );
        let fine_tspan = imported
            .texts
            .iter()
            .find(|t| t.text == "FINE_TSPAN")
            .expect("FINE_TSPAN present");
        assert!((fine_tspan.height_mm - 0.25).abs() < 1e-9);
        let kept = imported
            .texts
            .iter()
            .find(|t| t.text == "KEPT")
            .expect("opacity=0 inline tspan must not leak into parent text");
        assert!(kept.visible);

        // DXF TEXT and MTEXT preserve exact sub-0.5 mm heights without clamping to 0.5 mm.
        let dxf = "\
0\nSECTION\n2\nENTITIES\n\
0\nTEXT\n8\nNOTES\n10\n10.0\n20\n20.0\n40\n0.2\n1\nFINE_DXF_TEXT\n\
0\nMTEXT\n8\nNOTES\n10\n10.0\n20\n30.0\n40\n0.15\n1\nFINE_DXF_MTEXT\n\
0\nENDSEC\n0\nEOF\n";
        let (dxf_sheet, _) = import_dxf_drawing_str(dxf, Unit::Millimetre, None)
            .expect("DXF with sub-0.5 mm text heights");
        let dxf_texts = &dxf_sheet.imported.as_ref().expect("imported DXF").texts;
        assert_eq!(dxf_texts.len(), 2);
        assert!((dxf_texts[0].height_mm - 0.2).abs() < 1e-9);
        assert!((dxf_texts[1].height_mm - 0.15).abs() < 1e-9);
    }

    #[test]
    fn dxf_mtext_inline_formatting_and_svg_percentage_or_keyword_font_size() {
        use super::import_dxf_drawing_str;

        // 1. DXF MTEXT with inline formatting controls reports unmapped while plain escapes decode.
        let dxf = "\
0\nSECTION\n2\nENTITIES\n\
0\nMTEXT\n8\nNOTES\n10\n10.0\n20\n20.0\n40\n3.0\n1\nOK\\~\\{BRACE\\}\n\
0\nMTEXT\n8\nNOTES\n10\n10.0\n20\n30.0\n40\n3.0\n1\n10\\S+0.1^-0.0;\n\
0\nMTEXT\n8\nNOTES\n10\n10.0\n20\n40.0\n40\n3.0\n1\n{\\H2x;BIG}\n\
0\nENDSEC\n0\nEOF\n";
        let (dxf_sheet, dxf_report) = import_dxf_drawing_str(dxf, Unit::Millimetre, None)
            .expect("DXF with plain and formatted MTEXT");
        let dxf_texts = &dxf_sheet.imported.as_ref().expect("imported DXF").texts;
        assert_eq!(dxf_texts.len(), 1);
        assert_eq!(dxf_texts[0].text, "OK {BRACE}");
        assert_eq!(dxf_report.preserved_counts.get("MTEXT"), Some(&1));
        assert_eq!(dxf_report.unmapped_entities.len(), 2);
        assert!(
            dxf_report
                .unmapped_entities
                .iter()
                .all(|u| u.entity_type == "MTEXT")
        );
        assert!(dxf_report.unmapped_entities[0].reason.contains("\\S"));
        assert!(dxf_report.unmapped_entities[1].reason.contains("{...}"));

        // 2. SVG percentage font-size resolves against parent font-size; unsupported keywords report unmapped.
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="PCT" font-size="10">
    <text x="10" y="20" font-size="50%">HALF</text>
    <text x="10" y="35"><tspan font-size="25%">QUARTER</tspan></text>
    <text x="10" y="50" font-size="large">BAD_KEYWORD</text>
  </g>
  <g id="BAD_GROUP" font-size="xx-large">
    <line x1="0" y1="0" x2="10" y2="0"/>
    <text x="10" y="65">INHERITED_BAD</text>
    <text x="10" y="80" font-size="4">EXPLICIT_OK</text>
  </g>
</svg>"##;
        let (svg_sheet, svg_report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with percentage and unsupported keyword font-size");
        let svg_imp = svg_sheet.imported.as_ref().expect("imported SVG");
        assert_eq!(svg_imp.entities.len(), 1);
        let labels: Vec<(&str, f64)> = svg_imp
            .texts
            .iter()
            .map(|t| (t.text.as_str(), t.height_mm))
            .collect();
        assert_eq!(labels.len(), 3);
        assert_eq!(labels[0].0, "HALF");
        assert!((labels[0].1 - 5.0).abs() < 1e-9);
        assert_eq!(labels[1].0, "QUARTER");
        assert!((labels[1].1 - 2.5).abs() < 1e-9);
        assert_eq!(labels[2].0, "EXPLICIT_OK");
        assert!((labels[2].1 - 4.0).abs() < 1e-9);

        assert_eq!(
            svg_report.unmapped_entities.len(),
            2,
            "expected unmapped reports for `large` and inherited `xx-large`: {:?}",
            svg_report.unmapped_entities
        );
        assert!(
            svg_report
                .unmapped_entities
                .iter()
                .all(|u| u.entity_type == "<text>" && u.reason.contains("font-size"))
        );
    }
}

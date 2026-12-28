//! Helper routines for DXF 2D drawing sheet import: text escape decoding, `MTEXT` layout and
//! orientation parsing, `$INSUNITS` validation, OCS checks, and sheet-origin normalization.

use cadio_model::drawing::{AnnotationGeometry, DrawingAnnotation};
use cadio_model::{DrawingImportError, ImportedCurve2D, ImportedDrawingContent, SheetSize, Unit};

use super::sheet_size_from_extents;

pub(crate) type RawDxfEntity = (String, usize, Vec<(i32, String, usize)>);

/// Tokenize an ASCII DXF stream into `(group_code, value, code_line)` pairs.
///
/// Preserves raw payload whitespace (stripping only trailing `\r`) on text-payload group codes
/// (`1`, `3`, `304`) so multi-chunk `MTEXT` continuation strings (`3` + `1`) retain significant
/// boundary spaces before concatenation.
pub(super) fn parse_dxf_pairs(text: &str) -> Result<Vec<(i32, String, usize)>, DrawingImportError> {
    let lines: Vec<&str> = text.lines().collect();
    if !lines.len().is_multiple_of(2) {
        return Err(DrawingImportError::Malformed {
            line: lines.len(),
            what: "DXF has an odd number of lines (unpaired group code)".to_owned(),
        });
    }
    let mut pairs = Vec::with_capacity(lines.len() / 2);
    for (pair_idx, chunk) in lines.as_chunks::<2>().0.iter().enumerate() {
        let code_line = pair_idx * 2 + 1;
        let code: i32 = chunk[0]
            .trim()
            .parse()
            .map_err(|_| DrawingImportError::Malformed {
                line: code_line,
                what: format!("invalid DXF group code `{}`", chunk[0].trim()),
            })?;
        let raw_val = chunk[1].trim_end_matches('\r');
        let value = if matches!(code, 1 | 3 | 304) {
            raw_val.to_owned()
        } else {
            raw_val.trim().to_owned()
        };
        pairs.push((code, value, code_line));
    }
    Ok(pairs)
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

/// Resolved layout for a DXF `TEXT` entity (whether `(11, 21)` is authoritative, rotation,
/// horizontal `text_anchor`, and downward offset along the rotated baseline normal to reach the
/// baseline from the alignment point).
pub(super) struct DxfTextLayout {
    pub(super) use_align_pt: bool,
    pub(super) rot_deg: f64,
    pub(super) text_anchor: Option<String>,
    pub(super) baseline_down_off_mm: f64,
}

/// Resolve DXF `TEXT` justification (groups `72` horizontal, `73` vertical) and rotation (`50`).
///
/// Per the DXF `TEXT` reference, whenever either group `72` or group `73` is nonzero, the
/// second alignment point `(11, 21)` is authoritative and `(10, 20)` is ignored. `Aligned`
/// (`72=3`), `Fit` (`72=5`), and invalid/out-of-range codes return `Err` so callers report an
/// explicit `UnmappedDrawingEntity` rather than silently relocating text.
pub(super) fn parse_dxf_text_layout(
    fields: &[(i32, String, usize)],
    height_mm: f64,
) -> Result<DxfTextLayout, String> {
    let parse_int_code = |code: i32| -> Result<i32, String> {
        match fields.iter().find(|(c, _, _)| *c == code) {
            None => Ok(0),
            Some((_, raw, _)) => raw.trim().parse::<i32>().map_err(|_| {
                format!("DXF TEXT justification group {code} has non-integer value `{raw}`")
            }),
        }
    };
    let parse_f64_code = |code: i32, default_val: f64, label: &str| -> Result<f64, String> {
        match fields.iter().find(|(c, _, _)| *c == code) {
            None => Ok(default_val),
            Some((_, raw, _)) => raw
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or_else(|| format!("DXF TEXT {label} group {code} has invalid value `{raw}`")),
        }
    };
    let halign = parse_int_code(72)?;
    let valign = parse_int_code(73)?;
    let gen_flags = parse_int_code(71)?;
    let width_factor = parse_f64_code(41, 1.0, "width factor")?;
    let oblique_deg = parse_f64_code(51, 0.0, "oblique angle")?;
    let rot_deg = fields
        .iter()
        .find(|(c, _, _)| *c == 50)
        .and_then(|(_, v, _)| v.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(0.0);

    if width_factor <= 0.0 || (width_factor - 1.0).abs() > 1e-6 {
        return Err(format!(
            "DXF TEXT relative X scale / width factor group 41 `{width_factor}` is unsupported on 2D sheet import; skipped without dropping horizontal scaling"
        ));
    }
    if oblique_deg.abs() > 1e-6 {
        return Err(format!(
            "DXF TEXT oblique angle group 51 `{oblique_deg}` is unsupported on 2D sheet import; skipped without dropping text slant"
        ));
    }
    if gen_flags != 0 {
        return Err(format!(
            "DXF TEXT generation flags group 71 `{gen_flags}` (mirrored/upside-down) is unsupported on 2D sheet import; skipped without dropping mirroring"
        ));
    }

    if !(0..=5).contains(&halign) || !(0..=3).contains(&valign) {
        return Err(format!(
            "DXF TEXT justification (group 72={halign}, group 73={valign}) is outside valid DXF ranges"
        ));
    }
    if matches!(halign, 3 | 5) {
        let mode = if halign == 3 { "Aligned" } else { "Fit" };
        return Err(format!(
            "DXF TEXT horizontal justification group 72={halign} ({mode}) depends on font glyph width stretching between (10,20) and (11,21); skipped without silently relocating"
        ));
    }
    if halign == 4 && valign != 0 {
        return Err(format!(
            "DXF TEXT Middle justification (group 72=4) with nonzero vertical group 73={valign} is unsupported"
        ));
    }

    let use_align_pt = halign != 0 || valign != 0;
    let text_anchor = match halign {
        1 | 4 => Some("middle".to_owned()),
        2 => Some("end".to_owned()),
        _ => None,
    };
    let baseline_down_off_mm = if halign == 4 {
        0.5 * height_mm
    } else {
        match valign {
            3 => height_mm,
            2 => 0.5 * height_mm,
            _ => 0.0,
        }
    };

    Ok(DxfTextLayout {
        use_align_pt,
        rot_deg,
        text_anchor,
        baseline_down_off_mm,
    })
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
    let attach = match fields.iter().find(|(c, _, _)| *c == 71) {
        None => 1,
        Some((_, raw_a, _)) => raw_a.trim().parse::<i32>().map_err(|_| {
            format!("DXF MTEXT attachment point group 71 has non-integer value `{raw_a}`")
        })?,
    };
    if !(1..=9).contains(&attach) {
        return Err(format!(
            "DXF MTEXT attachment point group 71 `{attach}` is outside valid 1..=9 range"
        ));
    }
    if let Some((_, raw_dir, _)) = fields.iter().find(|(c, _, _)| *c == 72) {
        let dir = raw_dir.trim().parse::<i32>().map_err(|_| {
            format!("DXF MTEXT drawing direction group 72 has non-integer value `{raw_dir}`")
        })?;
        if dir != 1 && dir != 5 {
            return Err(format!(
                "DXF MTEXT drawing direction group 72 `{dir}` is unsupported on 2D sheet import; skipped"
            ));
        }
    }
    if let Some((_, raw_w, _)) = fields.iter().find(|(c, _, _)| *c == 41) {
        let w = raw_w
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| {
                format!("DXF MTEXT reference rectangle width group 41 has invalid value `{raw_w}`")
            })?;
        if w.abs() > 1e-6 {
            return Err(format!(
                "DXF MTEXT width-constrained wrapping (group 41={w}) depends on font glyph advance metrics; skipped without emitting overflowing single-line text"
            ));
        }
    }
    if let Some((_, raw_col, _)) = fields.iter().find(|(c, _, _)| *c == 75) {
        let col = raw_col.trim().parse::<i32>().map_err(|_| {
            format!("DXF MTEXT column type group 75 has non-integer value `{raw_col}`")
        })?;
        if col != 0 {
            return Err(format!(
                "DXF MTEXT multi-column layout (group 75={col}) is unsupported on 2D sheet import; skipped"
            ));
        }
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

/// Return an explicit diagnostic reason when a DXF `POLYLINE` represents a 3D polyline (bit `8`)
/// or a polygon/polyface mesh (bits `16 | 32 | 64`) rather than a 2D polyline.
pub(crate) fn dxf_unsupported_polyline_reason(fields: &[(i32, String, usize)]) -> Option<String> {
    let flags = fields
        .iter()
        .find(|(c, _, _)| *c == 70)
        .and_then(|(_, v, _)| v.trim().parse::<i32>().ok())
        .unwrap_or(0);
    if (flags & (16 | 32 | 64)) != 0 {
        return Some(format!(
            "DXF polygon/polyface mesh POLYLINE (group 70={flags}) is unsupported on 2D sheet import; skipped without connecting mesh vertices"
        ));
    }
    if (flags & 8) != 0 {
        return Some(format!(
            "DXF 3D POLYLINE (group 70={flags}) is unsupported on 2D sheet import; skipped without flattening 3D vertices"
        ));
    }
    None
}

/// Return an explicit diagnostic reason when a DXF `DIMENSION` uses user-positioned text
/// (group `70` bit `128`) or explicit text rotation (nonzero/invalid group `53`) that cannot be
/// preserved in default-placed sheet annotations.
pub(crate) fn dxf_unsupported_dimension_reason(fields: &[(i32, String, usize)]) -> Option<String> {
    let raw_flags = fields
        .iter()
        .find(|(c, _, _)| *c == 70)
        .and_then(|(_, v, _)| v.trim().parse::<i32>().ok())
        .unwrap_or(0);
    if (raw_flags & 128) != 0 {
        return Some(format!(
            "DXF DIMENSION user-positioned text (group 70={raw_flags}, bit 128) cannot preserve manual label placement; skipped"
        ));
    }
    if let Some((_, raw_rot, _)) = fields.iter().find(|(c, _, _)| *c == 53) {
        match raw_rot.trim().parse::<f64>() {
            Ok(rot) if rot.is_finite() && rot.abs() <= 1e-6 => {}
            _ => {
                return Some(format!(
                    "DXF DIMENSION explicit text rotation (group 53=`{raw_rot}`) is unsupported on 2D sheet import; skipped"
                ));
            }
        }
    }
    None
}

/// Return an explicit diagnostic reason when a DXF `LEADER` or `MLEADER` carries arrowheads,
/// spline paths, hooklines, block content, multiple leader branches, or unsupported inline
/// MTEXT formatting that cannot be preserved faithfully as a plain straight polyline callout.
pub(crate) fn dxf_unsupported_leader_reason(
    etype: &str,
    fields: &[(i32, String, usize)],
) -> Option<String> {
    if etype == "LEADER" {
        if let Some((_, raw, _)) = fields.iter().find(|(c, _, _)| *c == 71) {
            match raw.trim().parse::<i32>() {
                Ok(0) => {}
                _ => {
                    return Some(format!(
                        "DXF LEADER arrowhead flag (group 71=`{raw}`) is unsupported on 2D sheet import; skipped without dropping arrowheads"
                    ));
                }
            }
        }
        if let Some((_, raw, _)) = fields.iter().find(|(c, _, _)| *c == 72) {
            match raw.trim().parse::<i32>() {
                Ok(0) => {}
                _ => {
                    return Some(format!(
                        "DXF LEADER spline path (group 72=`{raw}`) is unsupported on 2D sheet import; skipped without flattening spline to straight segments"
                    ));
                }
            }
        }
        if let Some((_, raw, _)) = fields.iter().find(|(c, _, _)| *c == 75) {
            match raw.trim().parse::<i32>() {
                Ok(0) => {}
                _ => {
                    return Some(format!(
                        "DXF LEADER hookline flag (group 75=`{raw}`) is unsupported on 2D sheet import; skipped without dropping hookline"
                    ));
                }
            }
        }
    } else if etype == "MLEADER" {
        if let Some((_, raw, _)) = fields.iter().find(|(c, _, _)| *c == 170) {
            match raw.trim().parse::<i32>() {
                Ok(1) => {}
                _ => {
                    return Some(format!(
                        "DXF MLEADER non-straight leader type (group 170=`{raw}`) is unsupported on 2D sheet import; skipped"
                    ));
                }
            }
        }
        if let Some((_, raw, _)) = fields.iter().find(|(c, _, _)| *c == 172) {
            match raw.trim().parse::<i32>() {
                Ok(0 | 2) => {}
                _ => {
                    return Some(format!(
                        "DXF MLEADER non-MTEXT content type (group 172=`{raw}`) is unsupported on 2D sheet import; skipped"
                    ));
                }
            }
        }
        for code in [42, 140] {
            if let Some((_, raw, _)) = fields.iter().find(|(c, _, _)| *c == code) {
                match raw.trim().parse::<f64>() {
                    Ok(sz) if sz.is_finite() && sz <= 0.0 => {}
                    _ => {
                        return Some(format!(
                            "DXF MLEADER arrowhead size (group {code}=`{raw}`) is unsupported on 2D sheet import; skipped without dropping arrowheads"
                        ));
                    }
                }
            }
        }
        if let Some((_, raw, _)) = fields.iter().find(|(c, _, _)| *c == 342) {
            let trimmed = raw.trim();
            if !trimmed.is_empty() && trimmed != "0" {
                return Some(format!(
                    "DXF MLEADER arrowhead block reference (group 342=`{trimmed}`) is unsupported on 2D sheet import; skipped without dropping arrowheads"
                ));
            }
        }
        let branch_count = fields
            .iter()
            .filter(|(c, v, _)| *c == 302 && v.trim().eq_ignore_ascii_case("LEADER_LINE{"))
            .count();
        if branch_count > 1 {
            return Some(format!(
                "DXF MLEADER with {branch_count} leader branches is unsupported on 2D sheet import; skipped without bridging branches"
            ));
        }
    }
    if let Some((_, raw, _)) = fields
        .iter()
        .find(|(c, _, _)| *c == 304)
        .or_else(|| fields.iter().find(|(c, _, _)| *c == 1))
        && let Some(reason) = detect_unsupported_mtext_formatting(raw)
    {
        return Some(format!("DXF {etype} text: {reason}"));
    }
    None
}

/// Combined pre-dispatch guard for DXF entities that must be skipped before layer registration:
/// paper-space / non-`Model` layout entities (`67`/`410`), mesh / 3D `POLYLINE` entities,
/// user-positioned or explicitly rotated `DIMENSION` text, and `LEADER`/`MLEADER` entities with
/// arrowheads, spline paths, hooklines, or unsupported formatting.
pub(crate) fn dxf_pre_dispatch_unmapped_reason(
    etype: &str,
    fields: &[(i32, String, usize)],
) -> Option<String> {
    if let Some(reason) = dxf_unsupported_space_reason(fields) {
        return Some(reason);
    }
    if etype == "POLYLINE" {
        return dxf_unsupported_polyline_reason(fields);
    }
    if etype == "DIMENSION" {
        return dxf_unsupported_dimension_reason(fields);
    }
    if matches!(etype, "LEADER" | "MLEADER") {
        return dxf_unsupported_leader_reason(etype, fields);
    }
    None
}

pub(crate) fn intersect_lines_2d(
    a1: [f64; 2],
    a2: [f64; 2],
    b1: [f64; 2],
    b2: [f64; 2],
) -> Option<[f64; 2]> {
    let da = [a2[0] - a1[0], a2[1] - a1[1]];
    let db = [b2[0] - b1[0], b2[1] - b1[1]];
    let denom = da[0] * db[1] - da[1] * db[0];
    if denom.abs() <= 1e-9 {
        return None;
    }
    let diff = [b1[0] - a1[0], b1[1] - a1[1]];
    let t = (diff[0] * db[1] - diff[1] * db[0]) / denom;
    let p = [a1[0] + t * da[0], a1[1] + t * da[1]];
    if p[0].is_finite() && p[1].is_finite() {
        Some(p)
    } else {
        None
    }
}

/// Resolved minor-arc (`<= 180°`) DXF angular dimension geometry.
#[derive(Clone, Copy)]
pub(crate) struct DxfAngularGeom {
    pub(crate) vertex: [f64; 2],
    pub(crate) start: [f64; 2],
    pub(crate) end: [f64; 2],
    pub(crate) radians: f64,
}

/// Resolve DXF type-2 (2-line) or type-5 (3-point) angular dimension geometry.
///
/// - For type-2 (`dim_type == 2`), uses the DXF arc location point `p16` (`16`/`26`) to select
///   the exact quadrant rays via Cramer's rule (`w = c1*u1 + c2*u2`); returns `None` when `p16`
///   lies on a defining line or when `p16` is omitted while either segment crosses the vertex.
/// - For type-5 (`dim_type == 5`), rejects reflex (`> 180°`) dimensions indicated by `raw_angle_rad`
///   (`> PI`) or arc point `p10` (`10`/`20`) lying outside the minor `< 180°` wedge.
pub(crate) fn resolve_dxf_angular_geometry(
    dim_type: i32,
    p13: Option<[f64; 2]>,
    p14: Option<[f64; 2]>,
    p15: Option<[f64; 2]>,
    p10: Option<[f64; 2]>,
    p16: Option<[f64; 2]>,
    raw_angle_rad: Option<f64>,
) -> Option<DxfAngularGeom> {
    if let Some(r) = raw_angle_rad
        && (!r.is_finite() || r <= 0.0 || r > std::f64::consts::PI + 1e-6)
    {
        return None;
    }

    let (vertex, start, end) = if dim_type == 5 {
        // 3-point angular: 15/25 = vertex, 13/23 and 14/24 = arm endpoints, 10/20 = arc point.
        let (v, s, e) = (p15?, p13?, p14?);
        let v1 = [s[0] - v[0], s[1] - v[1]];
        let v2 = [e[0] - v[0], e[1] - v[1]];
        let l1 = v1[0].hypot(v1[1]);
        let l2 = v2[0].hypot(v2[1]);
        if l1 <= 1e-6 || l2 <= 1e-6 {
            return None;
        }
        if let Some(arc_pt) = p10 {
            let w = [arc_pt[0] - v[0], arc_pt[1] - v[1]];
            let r_arc = w[0].hypot(w[1]);
            if r_arc <= 1e-6 {
                return None;
            }
            let wu = [w[0] / r_arc, w[1] / r_arc];
            let u1 = [v1[0] / l1, v1[1] / l1];
            let u2 = [v2[0] / l2, v2[1] / l2];
            let det = u1[0] * u2[1] - u1[1] * u2[0];
            if det.abs() > 1e-9 {
                let sign = det.signum();
                let s1 = (wu[0] * u2[1] - wu[1] * u2[0]) * sign;
                let s2 = (u1[0] * wu[1] - u1[1] * wu[0]) * sign;
                if s1 < -1e-6 || s2 < -1e-6 {
                    return None;
                }
            }
        }
        (v, s, e)
    } else {
        // 2-line angular (dim_type == 2): line 1 = (13/23 -> 14/24), line 2 = (15/25 -> 10/20),
        // arc point = 16/26.
        let (a1, a2, b1, b2) = (p13?, p14?, p15?, p10?);
        let v = intersect_lines_2d(a1, a2, b1, b2)?;
        let da = [a2[0] - a1[0], a2[1] - a1[1]];
        let db = [b2[0] - b1[0], b2[1] - b1[1]];
        let la = da[0].hypot(da[1]);
        let lb = db[0].hypot(db[1]);
        if la <= 1e-6 || lb <= 1e-6 {
            return None;
        }
        let u1 = [da[0] / la, da[1] / la];
        let u2 = [db[0] / lb, db[1] / lb];
        let det = u1[0] * u2[1] - u1[1] * u2[0];
        if det.abs() <= 1e-9 {
            return None;
        }
        if let Some(arc_pt) = p16 {
            let w = [arc_pt[0] - v[0], arc_pt[1] - v[1]];
            let r_arc = w[0].hypot(w[1]);
            if r_arc <= 1e-6 {
                return None;
            }
            let wu = [w[0] / r_arc, w[1] / r_arc];
            let cross_w2 = wu[0] * u2[1] - wu[1] * u2[0];
            let cross_1w = u1[0] * wu[1] - u1[1] * wu[0];
            if cross_w2.abs() <= 1e-6 || cross_1w.abs() <= 1e-6 {
                return None;
            }
            let c1 = cross_w2 / det;
            let c2 = cross_1w / det;
            let ray1 = [u1[0] * c1.signum(), u1[1] * c1.signum()];
            let ray2 = [u2[0] * c2.signum(), u2[1] * c2.signum()];
            let pick_on_ray = |p: [f64; 2], q: [f64; 2], ray: [f64; 2]| -> [f64; 2] {
                let tp = (p[0] - v[0]) * ray[0] + (p[1] - v[1]) * ray[1];
                let tq = (q[0] - v[0]) * ray[0] + (q[1] - v[1]) * ray[1];
                if tp > 1e-6 && tp >= tq {
                    p
                } else if tq > 1e-6 {
                    q
                } else {
                    let fallback = (p[0] - v[0])
                        .hypot(p[1] - v[1])
                        .max((q[0] - v[0]).hypot(q[1] - v[1]))
                        .max(r_arc);
                    [v[0] + ray[0] * fallback, v[1] + ray[1] * fallback]
                }
            };
            (v, pick_on_ray(a1, a2, ray1), pick_on_ray(b1, b2, ray2))
        } else {
            let ta1 = (a1[0] - v[0]) * u1[0] + (a1[1] - v[1]) * u1[1];
            let ta2 = (a2[0] - v[0]) * u1[0] + (a2[1] - v[1]) * u1[1];
            let tb1 = (b1[0] - v[0]) * u2[0] + (b1[1] - v[1]) * u2[1];
            let tb2 = (b2[0] - v[0]) * u2[0] + (b2[1] - v[1]) * u2[1];
            if ta1 * ta2 < -1e-12 || tb1 * tb2 < -1e-12 {
                return None;
            }
            let farther = |p: [f64; 2], q: [f64; 2]| {
                if (p[0] - v[0]).hypot(p[1] - v[1]) >= (q[0] - v[0]).hypot(q[1] - v[1]) {
                    p
                } else {
                    q
                }
            };
            (v, farther(a1, a2), farther(b1, b2))
        }
    };

    let v1 = [start[0] - vertex[0], start[1] - vertex[1]];
    let v2 = [end[0] - vertex[0], end[1] - vertex[1]];
    let l1 = v1[0].hypot(v1[1]);
    let l2 = v2[0].hypot(v2[1]);
    if l1 <= 1e-6 || l2 <= 1e-6 {
        return None;
    }
    let cross = v1[0] * v2[1] - v1[1] * v2[0];
    let dot = v1[0] * v2[0] + v1[1] * v2[1];
    let computed = cross.abs().atan2(dot);
    if computed <= 1e-6 {
        return None;
    }
    if let Some(r) = raw_angle_rad
        && (r - computed).abs() > 1e-2
    {
        return None;
    }
    // Canonicalize (start, end) to CCW minor-arc order so DXF arc exporters sweep the minor wedge.
    let (start, end) = if cross < 0.0
        || (cross.abs() <= 1e-9
            && dot < 0.0
            && dim_type == 5
            && p10.is_some_and(|a| v1[0] * (a[1] - vertex[1]) - v1[1] * (a[0] - vertex[0]) < 0.0))
    {
        (end, start)
    } else {
        (start, end)
    };
    let radians = raw_angle_rad
        .filter(|r| r.is_finite() && *r > 0.0)
        .unwrap_or(computed);
    Some(DxfAngularGeom {
        vertex,
        start,
        end,
        radians,
    })
}

/// Return an explicit diagnostic reason when a DXF entity belongs to paper space (group `67 != 0`
/// or invalid) or a non-`Model` layout tab (group `410` present and not `"Model"`), preventing
/// paper-space layouts from being silently superimposed onto model-space coordinates.
pub(crate) fn dxf_unsupported_space_reason(fields: &[(i32, String, usize)]) -> Option<String> {
    if let Some((_, raw_space, _)) = fields.iter().find(|(c, _, _)| *c == 67) {
        match raw_space.trim().parse::<i32>() {
            Ok(0) => {}
            Ok(1) => {
                let layout = fields
                    .iter()
                    .find(|(c, _, _)| *c == 410)
                    .map(|(_, v, _)| v.trim())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Paper_Space");
                return Some(format!(
                    "DXF paper-space entity (group 67=1, layout `{layout}`) is skipped rather than superimposed onto model space"
                ));
            }
            Ok(other) => {
                return Some(format!(
                    "DXF entity uses unsupported space indicator group 67={other}; skipped rather than merging into model space"
                ));
            }
            Err(_) => {
                return Some(format!(
                    "DXF entity has non-integer space indicator group 67=`{raw_space}`; skipped"
                ));
            }
        }
    }
    if let Some((_, raw_layout, _)) = fields.iter().find(|(c, _, _)| *c == 410) {
        let layout = raw_layout.trim();
        if !layout.is_empty() && !layout.eq_ignore_ascii_case("Model") {
            return Some(format!(
                "DXF non-Model layout entity (group 410=`{layout}`) is skipped rather than superimposed onto model space"
            ));
        }
    }
    None
}

/// Advance `idx_ent` past trailing sub-entities (`VERTEX`/`SEQEND` for `POLYLINE`, or
/// `ATTRIB`/`SEQEND` for `INSERT` with group `66 != 0`) belonging to a skipped parent entity.
pub(crate) fn dxf_skip_compound_children(
    etype: &str,
    fields: &[(i32, String, usize)],
    raw_entities: &[RawDxfEntity],
    idx_ent: &mut usize,
) {
    let child_kind = if etype == "POLYLINE" {
        Some("VERTEX")
    } else if etype == "INSERT"
        && fields
            .iter()
            .find(|(c, _, _)| *c == 66)
            .and_then(|(_, v, _)| v.trim().parse::<i32>().ok())
            .unwrap_or(0)
            != 0
    {
        Some("ATTRIB")
    } else {
        None
    };
    let Some(child_tag) = child_kind else {
        return;
    };
    while *idx_ent + 1 < raw_entities.len() {
        let next = raw_entities[*idx_ent + 1].0.as_str();
        if next == child_tag {
            *idx_ent += 1;
        } else if next == "SEQEND" {
            *idx_ent += 1;
            break;
        } else {
            break;
        }
    }
}

fn dxf_content_bounds(
    content: &ImportedDrawingContent,
    annotations: &[DrawingAnnotation],
) -> Option<([f64; 2], [f64; 2])> {
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    let mut include = |p: [f64; 2]| {
        if p[0].is_finite() && p[1].is_finite() {
            lo[0] = lo[0].min(p[0]);
            lo[1] = lo[1].min(p[1]);
            hi[0] = hi[0].max(p[0]);
            hi[1] = hi[1].max(p[1]);
        }
    };
    for ent in &content.entities {
        match &ent.curve {
            ImportedCurve2D::Line { start, end } => {
                include(*start);
                include(*end);
            }
            ImportedCurve2D::Circle { center, radius }
            | ImportedCurve2D::Arc { center, radius, .. } => {
                include([center[0] - radius, center[1] - radius]);
                include([center[0] + radius, center[1] + radius]);
            }
            ImportedCurve2D::Polyline { points, .. } => {
                for p in points {
                    include(*p);
                }
            }
        }
    }
    for t in &content.texts {
        include(t.position_mm);
    }
    for c in &content.callouts {
        for p in &c.vertices_mm {
            include(*p);
        }
    }
    for d in &content.dimensions {
        for p in &d.def_points_mm {
            include(*p);
        }
    }
    for ann in annotations {
        match &ann.geometry {
            AnnotationGeometry::Linear {
                start_mm,
                end_mm,
                offset_mm,
                ..
            } => {
                include(*start_mm);
                include(*end_mm);
                include(*offset_mm);
            }
            AnnotationGeometry::Angular {
                vertex_mm,
                start_mm,
                end_mm,
                ..
            } => {
                include(*vertex_mm);
                include(*start_mm);
                include(*end_mm);
            }
            AnnotationGeometry::Diameter {
                center_mm,
                radius_mm,
                ..
            }
            | AnnotationGeometry::Radius {
                center_mm,
                radius_mm,
                ..
            } => {
                include([center_mm[0] - radius_mm, center_mm[1] - radius_mm]);
                include([center_mm[0] + radius_mm, center_mm[1] + radius_mm]);
            }
            AnnotationGeometry::LeaderNote {
                anchor_mm, knee_mm, ..
            } => {
                include(*anchor_mm);
                include(*knee_mm);
            }
            AnnotationGeometry::Chamfer {
                start_mm, end_mm, ..
            } => {
                include(*start_mm);
                include(*end_mm);
            }
            AnnotationGeometry::CenterMark { center_mm, .. } => include(*center_mm),
            AnnotationGeometry::BomBalloon {
                anchor_mm,
                center_mm,
                ..
            } => {
                include(*anchor_mm);
                include(*center_mm);
            }
        }
    }
    (lo[0].is_finite() && hi[0].is_finite()).then_some((lo, hi))
}

fn translate_dxf_sheet_content(
    content: &mut ImportedDrawingContent,
    annotations: &mut [DrawingAnnotation],
    origin: [f64; 2],
) {
    let shift = |p: &mut [f64; 2]| {
        p[0] -= origin[0];
        p[1] -= origin[1];
    };
    for ent in &mut content.entities {
        match &mut ent.curve {
            ImportedCurve2D::Line { start, end } => {
                shift(start);
                shift(end);
            }
            ImportedCurve2D::Circle { center, .. } | ImportedCurve2D::Arc { center, .. } => {
                shift(center);
            }
            ImportedCurve2D::Polyline { points, .. } => {
                for p in points {
                    shift(p);
                }
            }
        }
    }
    for t in &mut content.texts {
        shift(&mut t.position_mm);
    }
    for c in &mut content.callouts {
        for p in &mut c.vertices_mm {
            shift(p);
        }
    }
    for d in &mut content.dimensions {
        for p in &mut d.def_points_mm {
            shift(p);
        }
    }
    for ann in annotations {
        match &mut ann.geometry {
            AnnotationGeometry::Linear {
                start_mm,
                end_mm,
                offset_mm,
                ..
            } => {
                shift(start_mm);
                shift(end_mm);
                shift(offset_mm);
            }
            AnnotationGeometry::Angular {
                vertex_mm,
                start_mm,
                end_mm,
                ..
            } => {
                shift(vertex_mm);
                shift(start_mm);
                shift(end_mm);
            }
            AnnotationGeometry::Diameter { center_mm, .. }
            | AnnotationGeometry::Radius { center_mm, .. }
            | AnnotationGeometry::CenterMark { center_mm, .. } => shift(center_mm),
            AnnotationGeometry::Chamfer {
                start_mm, end_mm, ..
            } => {
                shift(start_mm);
                shift(end_mm);
            }
            AnnotationGeometry::LeaderNote {
                anchor_mm, knee_mm, ..
            } => {
                shift(anchor_mm);
                shift(knee_mm);
            }
            AnnotationGeometry::BomBalloon {
                anchor_mm,
                center_mm,
                ..
            } => {
                shift(anchor_mm);
                shift(center_mm);
            }
        }
        for datum in &mut ann.datums {
            shift(&mut datum.anchor_mm);
        }
    }
}

/// Compute the DXF sheet size while honoring nonzero extent origins (`$LIMMIN`/`$EXTMIN`,
/// negative coordinates, or far-from-origin model coordinates) by translating all imported
/// geometry, texts, callouts, dimensions, and annotations into zero-origin sheet space.
pub(crate) fn normalize_dxf_sheet_origin(
    content: &mut ImportedDrawingContent,
    annotations: &mut [DrawingAnnotation],
    lim_min: Option<[f64; 2]>,
    lim_max: Option<[f64; 2]>,
    ext_min: Option<[f64; 2]>,
    ext_max: Option<[f64; 2]>,
    to_mm: f64,
) -> SheetSize {
    let explicit_window = [lim_min.zip(lim_max), ext_min.zip(ext_max)]
        .into_iter()
        .flatten()
        .find_map(|(lo, hi)| {
            let lo_mm = [lo[0] * to_mm, lo[1] * to_mm];
            let hi_mm = [hi[0] * to_mm, hi[1] * to_mm];
            let w = hi_mm[0] - lo_mm[0];
            let h = hi_mm[1] - lo_mm[1];
            (w > 10.0 && h > 10.0).then_some((lo_mm, hi_mm))
        });

    if let Some((lo_mm, hi_mm)) = explicit_window {
        if lo_mm[0].abs() > 1e-9 || lo_mm[1].abs() > 1e-9 {
            translate_dxf_sheet_content(content, annotations, lo_mm);
        }
        return sheet_size_from_extents(hi_mm[0] - lo_mm[0], hi_mm[1] - lo_mm[1]);
    }

    if let Some((geom_lo, geom_hi)) = dxf_content_bounds(content, annotations) {
        let span_x = (geom_hi[0] - geom_lo[0]).max(20.0);
        let span_y = (geom_hi[1] - geom_lo[1]).max(20.0);
        let far_or_negative = geom_lo[0] < 0.0
            || geom_lo[1] < 0.0
            || geom_lo[0] > span_x.max(100.0)
            || geom_lo[1] > span_y.max(100.0);
        if far_or_negative {
            translate_dxf_sheet_content(content, annotations, geom_lo);
            return sheet_size_from_extents(span_x, span_y);
        }
        return sheet_size_from_extents(geom_hi[0].max(20.0), geom_hi[1].max(20.0));
    }

    sheet_size_from_extents(297.0, 210.0)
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
    use cadio_model::Unit;

    use super::super::import_dxf_drawing_str;

    #[test]
    fn dxf_paper_space_and_non_model_layout_entities_are_diagnosed_without_superimposing() {
        let dxf = concat!(
            "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n",
            "0\nSECTION\n2\nENTITIES\n",
            // Model space (implicit, explicit 67=0, explicit 410=Model) — preserved.
            "0\nLINE\n8\nMODEL_GEOM\n10\n0.0\n20\n0.0\n11\n50.0\n21\n0.0\n",
            "0\nLINE\n8\nMODEL_GEOM\n67\n0\n410\nModel\n10\n50.0\n20\n0.0\n11\n50.0\n21\n30.0\n",
            // Paper space via group 67=1 (with layout name) — skipped before ensure_layer.
            "0\nLINE\n8\nPAPER_BORDER\n67\n1\n410\nLayout1\n10\n0.0\n20\n0.0\n11\n297.0\n21\n210.0\n",
            // Non-Model layout via group 410 without 67=1 — also skipped.
            "0\nCIRCLE\n8\nLAYOUT2_ONLY\n410\nLayout2\n10\n100.0\n20\n100.0\n40\n25.0\n",
            // Paper-space POLYLINE with VERTEX + SEQEND — child sub-entities skipped cleanly.
            "0\nPOLYLINE\n8\nPAPER_POLY\n67\n1\n66\n1\n",
            "0\nVERTEX\n8\nPAPER_POLY\n67\n1\n10\n1.0\n20\n1.0\n",
            "0\nVERTEX\n8\nPAPER_POLY\n67\n1\n10\n9.0\n20\n9.0\n",
            "0\nSEQEND\n8\nPAPER_POLY\n67\n1\n",
            // Paper-space INSERT with 66=1 + ATTRIB + SEQEND — paper title-block tags must not leak.
            "0\nINSERT\n8\nPAPER_TITLE\n67\n1\n410\nLayout1\n2\nTB_PAPER\n66\n1\n10\n0.0\n20\n0.0\n",
            "0\nATTRIB\n8\nPAPER_TITLE\n67\n1\n2\nPART_NUMBER\n1\nPAPER-LEAK\n",
            "0\nSEQEND\n8\nPAPER_TITLE\n67\n1\n",
            "0\nENDSEC\n0\nEOF\n",
        );

        let (sheet, report) = import_dxf_drawing_str(dxf, Unit::Millimetre, None)
            .expect("DXF with mixed model-space and paper-space entities");
        let imp = sheet.imported.as_ref().expect("imported DXF");

        assert_eq!(imp.entities.len(), 2);
        assert_eq!(report.preserved_counts.get("LINE"), Some(&2));
        assert!(!report.preserved_counts.contains_key("CIRCLE"));
        assert!(!report.preserved_counts.contains_key("POLYLINE"));
        assert!(!report.preserved_counts.contains_key("ATTRIB"));
        assert_eq!(imp.title_block, cadio_model::ImportedTitleBlock::default());

        // Paper-space-only layers must not pollute content.layers.
        assert!(imp.layers.contains_key("MODEL_GEOM"));
        assert!(!imp.layers.contains_key("PAPER_BORDER"));
        assert!(!imp.layers.contains_key("LAYOUT2_ONLY"));
        assert!(!imp.layers.contains_key("PAPER_POLY"));
        assert!(!imp.layers.contains_key("PAPER_TITLE"));

        // Exactly 4 unmapped entries (LINE, CIRCLE, POLYLINE, INSERT) — zero leaked VERTEX/ATTRIB/SEQEND.
        let kinds: Vec<&str> = report
            .unmapped_entities
            .iter()
            .map(|u| u.entity_type.as_str())
            .collect();
        assert_eq!(kinds, vec!["LINE", "CIRCLE", "POLYLINE", "INSERT"]);
        assert!(
            report
                .unmapped_entities
                .iter()
                .all(|u| u.reason.contains("model space"))
        );
    }

    #[test]
    fn dxf_mesh_and_3d_polylines_are_rejected_without_connecting_vertices() {
        let dxf = concat!(
            "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n",
            "0\nSECTION\n2\nENTITIES\n",
            // Valid 2D spline-fit POLYLINE (70=4): spline-frame control vertex (70=16) skipped,
            // fitted 2D vertices kept cleanly.
            "0\nPOLYLINE\n8\nOUTLINE\n66\n1\n70\n4\n",
            "0\nVERTEX\n8\nOUTLINE\n10\n0.0\n20\n0.0\n70\n8\n",
            "0\nVERTEX\n8\nOUTLINE\n10\n5.0\n20\n99.0\n70\n16\n",
            "0\nVERTEX\n8\nOUTLINE\n10\n10.0\n20\n0.0\n70\n8\n",
            "0\nSEQEND\n8\nOUTLINE\n",
            // Polygon mesh POLYLINE (70=16) — skipped with all VERTEX/SEQEND consumed.
            "0\nPOLYLINE\n8\nMESH_LAYER\n66\n1\n70\n16\n71\n2\n72\n2\n",
            "0\nVERTEX\n8\nMESH_LAYER\n10\n0.0\n20\n0.0\n30\n0.0\n70\n64\n",
            "0\nVERTEX\n8\nMESH_LAYER\n10\n10.0\n20\n0.0\n30\n1.0\n70\n64\n",
            "0\nVERTEX\n8\nMESH_LAYER\n10\n0.0\n20\n10.0\n30\n2.0\n70\n64\n",
            "0\nSEQEND\n8\nMESH_LAYER\n",
            // Polyface mesh POLYLINE (70=64) — skipped without emitting segments.
            "0\nPOLYLINE\n8\nPOLYFACE_LAYER\n66\n1\n70\n64\n71\n3\n72\n1\n",
            "0\nVERTEX\n8\nPOLYFACE_LAYER\n10\n0.0\n20\n0.0\n30\n0.0\n70\n192\n",
            "0\nVERTEX\n8\nPOLYFACE_LAYER\n10\n5.0\n20\n0.0\n30\n0.0\n70\n192\n",
            "0\nVERTEX\n8\nPOLYFACE_LAYER\n10\n5.0\n20\n5.0\n30\n0.0\n70\n192\n",
            "0\nVERTEX\n8\nPOLYFACE_LAYER\n70\n128\n71\n1\n72\n2\n73\n3\n",
            "0\nSEQEND\n8\nPOLYFACE_LAYER\n",
            // 3D POLYLINE (70=8) — skipped without flattening.
            "0\nPOLYLINE\n8\nPOLY3D_LAYER\n66\n1\n70\n8\n",
            "0\nVERTEX\n8\nPOLY3D_LAYER\n10\n0.0\n20\n0.0\n30\n0.0\n70\n32\n",
            "0\nVERTEX\n8\nPOLY3D_LAYER\n10\n10.0\n20\n10.0\n30\n10.0\n70\n32\n",
            "0\nSEQEND\n8\nPOLY3D_LAYER\n",
            "0\nENDSEC\n0\nEOF\n",
        );

        let (sheet, report) = import_dxf_drawing_str(dxf, Unit::Millimetre, None)
            .expect("DXF with 2D, mesh, polyface, and 3D polylines");
        let imp = sheet.imported.as_ref().expect("imported DXF");

        assert_eq!(imp.entities.len(), 1);
        assert_eq!(report.preserved_counts.get("POLYLINE"), Some(&1));
        assert!(matches!(
            &imp.entities[0].curve,
            cadio_model::ImportedCurve2D::Polyline { points, closed: false }
                if points.len() == 2
                    && (points[0][0] - 0.0).abs() < 1e-6
                    && (points[1][0] - 10.0).abs() < 1e-6
        ));
        assert!(!imp.layers.contains_key("MESH_LAYER"));
        assert!(!imp.layers.contains_key("POLYFACE_LAYER"));
        assert!(!imp.layers.contains_key("POLY3D_LAYER"));

        assert_eq!(report.unmapped_entities.len(), 3);
        assert!(
            report
                .unmapped_entities
                .iter()
                .all(|u| u.entity_type == "POLYLINE")
        );
        assert!(report.unmapped_entities[0].reason.contains("70=16"));
        assert!(report.unmapped_entities[1].reason.contains("70=64"));
        assert!(report.unmapped_entities[2].reason.contains("70=8"));
    }

    #[test]
    fn dxf_user_positioned_and_rotated_dimension_text_are_diagnosed_unmapped() {
        let dxf = concat!(
            "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n",
            "0\nSECTION\n2\nENTITIES\n",
            // Default placement (70=0 and 70=32 with benign unique-block bit 32) preserved cleanly.
            "0\nDIMENSION\n8\nDIMENSIONS\n70\n0\n13\n0.0\n23\n0.0\n14\n40.0\n24\n0.0\n10\n20.0\n20\n10.0\n42\n40.0\n",
            "0\nDIMENSION\n8\nDIMENSIONS\n70\n32\n13\n0.0\n23\n20.0\n14\n50.0\n24\n20.0\n10\n25.0\n20\n30.0\n42\n50.0\n",
            // User-positioned text (bit 128: 70=128 and 70=160 = 32|128) diagnosed unmapped.
            "0\nDIMENSION\n8\nMANUAL_DIM\n70\n128\n13\n0.0\n23\n40.0\n14\n40.0\n24\n40.0\n10\n20.0\n20\n50.0\n11\n80.0\n21\n60.0\n42\n40.0\n",
            "0\nDIMENSION\n8\nMANUAL_DIM\n70\n160\n13\n0.0\n23\n60.0\n14\n40.0\n24\n60.0\n10\n20.0\n20\n70.0\n11\n85.0\n21\n75.0\n42\n40.0\n",
            // Nonzero explicit dimension text rotation (group 53=45.0) diagnosed unmapped.
            "0\nDIMENSION\n8\nROT_DIM\n70\n32\n53\n45.0\n13\n0.0\n23\n80.0\n14\n40.0\n24\n80.0\n10\n20.0\n20\n90.0\n42\n40.0\n",
            "0\nENDSEC\n0\nEOF\n",
        );

        let (sheet, report) = import_dxf_drawing_str(dxf, Unit::Millimetre, None)
            .expect("DXF with default, user-positioned, and rotated DIMENSION text");
        let imp = sheet.imported.as_ref().expect("imported DXF");
        assert_eq!(imp.dimensions.len(), 2);
        assert_eq!(report.preserved_counts.get("DIMENSION"), Some(&2));
        assert_eq!(sheet.annotations.values().flatten().count(), 2);
        assert!(!imp.layers.contains_key("MANUAL_DIM"));
        assert!(!imp.layers.contains_key("ROT_DIM"));

        assert_eq!(report.unmapped_entities.len(), 3);
        assert!(
            report
                .unmapped_entities
                .iter()
                .all(|u| u.entity_type == "DIMENSION")
        );
        assert!(report.unmapped_entities[0].reason.contains("70=128"));
        assert!(report.unmapped_entities[1].reason.contains("70=160"));
        assert!(report.unmapped_entities[2].reason.contains("group 53"));
    }

    #[test]
    fn dxf_explicit_entity_and_layer_linetypes_override_layer_name_heuristics() {
        // Part 1: Undeclared HIDDEN/CENTER layers (no TABLES): explicit group 6 overrides
        // layer-name heuristics without poisoning the auto-created layer default for subsequent
        // BYLAYER / omitted group-6 entities.
        let dxf_undeclared = concat!(
            "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n",
            "0\nSECTION\n2\nENTITIES\n",
            "0\nLINE\n8\nHIDDEN\n6\nCONTINUOUS\n10\n0.0\n20\n0.0\n11\n10.0\n21\n0.0\n",
            "0\nLINE\n8\nCENTER\n6\nCONTINUOUS\n10\n0.0\n20\n5.0\n11\n10.0\n21\n5.0\n",
            "0\nLINE\n8\nCENTER\n6\nHIDDEN\n10\n0.0\n20\n10.0\n11\n10.0\n21\n10.0\n",
            "0\nLINE\n8\nHIDDEN\n10\n0.0\n20\n15.0\n11\n10.0\n21\n15.0\n",
            "0\nLINE\n8\nHIDDEN\n6\nBYLAYER\n10\n0.0\n20\n20.0\n11\n10.0\n21\n20.0\n",
            "0\nLINE\n8\nCENTER\n10\n0.0\n20\n25.0\n11\n10.0\n21\n25.0\n",
            "0\nLINE\n8\nHIDDEN\n6\nBYBLOCK\n10\n0.0\n20\n30.0\n11\n10.0\n21\n30.0\n",
            "0\nENDSEC\n0\nEOF\n",
        );

        let (sheet_u, _) = import_dxf_drawing_str(dxf_undeclared, Unit::Millimetre, None)
            .expect("DXF without TABLES");
        let imp_u = sheet_u.imported.as_ref().expect("imported DXF");
        let lts_u: Vec<cadio_model::drawing::LinetypeSemantic> =
            imp_u.entities.iter().map(|e| e.linetype).collect();
        assert_eq!(
            lts_u,
            vec![
                cadio_model::drawing::LinetypeSemantic::VisibleThick, // HIDDEN + 6=CONTINUOUS
                cadio_model::drawing::LinetypeSemantic::VisibleThick, // CENTER + 6=CONTINUOUS
                cadio_model::drawing::LinetypeSemantic::HiddenDashed, // CENTER + 6=HIDDEN
                cadio_model::drawing::LinetypeSemantic::HiddenDashed, // HIDDEN + omitted 6
                cadio_model::drawing::LinetypeSemantic::HiddenDashed, // HIDDEN + 6=BYLAYER
                cadio_model::drawing::LinetypeSemantic::Centerline,   // CENTER + omitted 6
                cadio_model::drawing::LinetypeSemantic::VisibleThick, // HIDDEN + 6=BYBLOCK
            ]
        );

        // Part 2: Declared TABLES LAYER records: explicit `6=CONTINUOUS` / solid LTYPE override
        // layer-name heuristics, while omitted group 6 on a LAYER retains the layer heuristic.
        let dxf_tables = concat!(
            "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n",
            "0\nSECTION\n2\nTABLES\n",
            "0\nTABLE\n2\nLTYPE\n",
            "0\nLTYPE\n2\nISO01W100\n73\n0\n",
            "0\nLTYPE\n2\nISO02W100\n73\n2\n49\n12.0\n49\n-3.0\n",
            "0\nENDTAB\n",
            "0\nTABLE\n2\nLAYER\n",
            "0\nLAYER\n2\nHIDDEN_SOLID\n62\n7\n6\nCONTINUOUS\n",
            "0\nLAYER\n2\nCENTER_SOLID\n62\n1\n6\nISO01W100\n",
            "0\nLAYER\n2\nHIDDEN_OMITTED\n62\n8\n",
            "0\nENDTAB\n",
            "0\nENDSEC\n",
            "0\nSECTION\n2\nENTITIES\n",
            "0\nLINE\n8\nHIDDEN_SOLID\n10\n0.0\n20\n0.0\n11\n10.0\n21\n0.0\n",
            "0\nLINE\n8\nCENTER_SOLID\n10\n0.0\n20\n5.0\n11\n10.0\n21\n5.0\n",
            "0\nLINE\n8\nCENTER_SOLID\n6\nISO02W100\n10\n0.0\n20\n10.0\n11\n10.0\n21\n10.0\n",
            "0\nLINE\n8\nHIDDEN_OMITTED\n10\n0.0\n20\n15.0\n11\n10.0\n21\n15.0\n",
            "0\nENDSEC\n0\nEOF\n",
        );

        let (sheet_t, _) =
            import_dxf_drawing_str(dxf_tables, Unit::Millimetre, None).expect("DXF with TABLES");
        let imp_t = sheet_t.imported.as_ref().expect("imported DXF");
        let lts_t: Vec<cadio_model::drawing::LinetypeSemantic> =
            imp_t.entities.iter().map(|e| e.linetype).collect();
        assert_eq!(
            lts_t,
            vec![
                cadio_model::drawing::LinetypeSemantic::VisibleThick, // LAYER HIDDEN_SOLID 6=CONTINUOUS
                cadio_model::drawing::LinetypeSemantic::VisibleThick, // LAYER CENTER_SOLID 6=ISO01W100 (0 dashes)
                cadio_model::drawing::LinetypeSemantic::HiddenDashed, // entity 6=ISO02W100 (2 dashes)
                cadio_model::drawing::LinetypeSemantic::HiddenDashed, // LAYER HIDDEN_OMITTED (no group 6)
            ]
        );
    }
}

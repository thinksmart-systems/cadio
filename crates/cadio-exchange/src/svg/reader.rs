//! Pure-Rust SVG 1.1 reader and 2D profile extractor.

use std::path::Path;

use cadio_model::{Point2, Profile, Segment, Turn, Unit};

use crate::contour2d::{ContourCollector, DEFAULT_PROFILE_CHORD_TOLERANCE_MM, ProfileImportReport};
use crate::dxf::mm_per;
use crate::threemf::tokenize_xml;

use super::{MM_PER_INCH, MM_PER_PX, SvgDrawing, SvgEntity, SvgError};

const MAX_BEZIER_DEPTH: usize = 12;

// ---------------------------------------------------------------------------
// Pure-Rust SVG 1.1 reader & 2D Profile extractor
// ---------------------------------------------------------------------------

/// Read an SVG 1.1 file from `path` into `SvgDrawing`.
pub fn read_svg(path: &Path) -> Result<SvgDrawing, SvgError> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| SvgError::Io(format!("{}: {error}", path.display())))?;
    read_svg_str(&text)
}

/// Read an SVG 1.1 file from `path` and extract validated closed `Profile`s in `target_unit`.
pub fn read_svg_profiles(path: &Path, target_unit: Unit) -> Result<Vec<Profile>, SvgError> {
    read_svg_profiles_with_report(path, target_unit).map(|(profiles, _)| profiles)
}

/// Read an SVG 1.1 file from `path` and extract validated closed `Profile`s in `target_unit`,
/// returning an explicit [`ProfileImportReport`] describing exact vs approximated curves.
pub fn read_svg_profiles_with_report(
    path: &Path,
    target_unit: Unit,
) -> Result<(Vec<Profile>, ProfileImportReport), SvgError> {
    let drawing = read_svg(path)?;
    svg_to_profiles_with_report(&drawing, target_unit)
}

/// Parse an SVG 1.1 XML string into `SvgDrawing`.
pub fn read_svg_str(text: &str) -> Result<SvgDrawing, SvgError> {
    let tags = tokenize_xml(text).map_err(|e| SvgError::MalformedXml(e.to_string()))?;
    let mut stack: Vec<String> = Vec::new();
    let mut seen_svg = false;
    let mut skip_depth = 0usize;

    let mut width_mm: Option<f64> = None;
    let mut height_mm: Option<f64> = None;
    let mut view_box: Option<[f64; 4]> = None;
    let mut user_to_mm = MM_PER_PX;
    let mut entities = Vec::new();

    for tag in &tags {
        if tag.is_open {
            let skipped_container = matches!(
                tag.name.as_str(),
                "defs" | "clipPath" | "mask" | "pattern" | "symbol"
            );
            if skip_depth > 0 || skipped_container {
                if !tag.is_close {
                    skip_depth += 1;
                    stack.push(tag.name.clone());
                }
                continue;
            }

            match tag.name.as_str() {
                "svg" => {
                    seen_svg = true;
                    width_mm = tag
                        .attrs
                        .get("width")
                        .map(|s| parse_css_length_mm(s))
                        .transpose()?;
                    height_mm = tag
                        .attrs
                        .get("height")
                        .map(|s| parse_css_length_mm(s))
                        .transpose()?;
                    view_box = tag
                        .attrs
                        .get("viewBox")
                        .map(|s| parse_view_box(s))
                        .transpose()?;

                    user_to_mm = resolve_user_to_mm(width_mm, height_mm, view_box)?;
                }
                "line" => {
                    let x1 = parse_user_coord(tag.attrs.get("x1"), user_to_mm, 0.0)?;
                    let y1 = parse_user_coord(tag.attrs.get("y1"), user_to_mm, 0.0)?;
                    let x2 = parse_user_coord(tag.attrs.get("x2"), user_to_mm, 0.0)?;
                    let y2 = parse_user_coord(tag.attrs.get("y2"), user_to_mm, 0.0)?;
                    entities.push(SvgEntity::Line { x1, y1, x2, y2 });
                }
                "rect" => {
                    let x = parse_user_coord(tag.attrs.get("x"), user_to_mm, 0.0)?;
                    let y = parse_user_coord(tag.attrs.get("y"), user_to_mm, 0.0)?;
                    let width = parse_user_coord(tag.attrs.get("width"), user_to_mm, 0.0)?;
                    let height = parse_user_coord(tag.attrs.get("height"), user_to_mm, 0.0)?;
                    let mut rx = parse_user_coord(tag.attrs.get("rx"), user_to_mm, 0.0)?;
                    let mut ry = parse_user_coord(tag.attrs.get("ry"), user_to_mm, 0.0)?;
                    if tag.attrs.contains_key("rx") && !tag.attrs.contains_key("ry") {
                        ry = rx;
                    } else if tag.attrs.contains_key("ry") && !tag.attrs.contains_key("rx") {
                        rx = ry;
                    }
                    entities.push(SvgEntity::Rect {
                        x,
                        y,
                        width,
                        height,
                        rx,
                        ry,
                    });
                }
                "circle" => {
                    let cx = parse_user_coord(tag.attrs.get("cx"), user_to_mm, 0.0)?;
                    let cy = parse_user_coord(tag.attrs.get("cy"), user_to_mm, 0.0)?;
                    let r = parse_user_coord(tag.attrs.get("r"), user_to_mm, 0.0)?;
                    entities.push(SvgEntity::Circle { cx, cy, r });
                }
                "polyline" => {
                    let raw = tag.attrs.get("points").ok_or_else(|| {
                        SvgError::MalformedXml("<polyline> missing `points`".to_owned())
                    })?;
                    entities.push(SvgEntity::Polyline {
                        points: parse_points_list(raw)?,
                    });
                }
                "polygon" => {
                    let raw = tag.attrs.get("points").ok_or_else(|| {
                        SvgError::MalformedXml("<polygon> missing `points`".to_owned())
                    })?;
                    entities.push(SvgEntity::Polygon {
                        points: parse_points_list(raw)?,
                    });
                }
                "path" => {
                    let d = tag
                        .attrs
                        .get("d")
                        .ok_or_else(|| SvgError::MalformedXml("<path> missing `d`".to_owned()))?
                        .clone();
                    entities.push(SvgEntity::Path { d });
                }
                _ => {}
            }

            if !tag.is_close {
                stack.push(tag.name.clone());
            }
        } else if tag.is_close {
            let expected = stack.pop().ok_or_else(|| {
                SvgError::MalformedXml(format!("unexpected closing tag </{}>", tag.name))
            })?;
            if expected != tag.name {
                return Err(SvgError::MalformedXml(format!(
                    "mismatched closing tag </{}> (expected </{expected}>)",
                    tag.name
                )));
            }
            skip_depth = skip_depth.saturating_sub(1);
        }
    }

    if !seen_svg {
        return Err(SvgError::MalformedXml(
            "missing <svg> root element".to_owned(),
        ));
    }
    if let Some(unclosed) = stack.last() {
        return Err(SvgError::MalformedXml(format!(
            "unclosed SVG element <{unclosed}>"
        )));
    }

    Ok(SvgDrawing {
        width_mm,
        height_mm,
        view_box,
        user_to_mm,
        entities,
    })
}

/// Convert a parsed `SvgDrawing` into closed 2D `Profile`s scaled into `target_unit`.
///
/// Flips SVG Y-down coordinates to engineering Y-up coordinates, scales by the document's
/// physical unit / `viewBox` ratio into `target_unit`, orients outer contours CCW and nested
/// holes CW, and validates every `Profile`.
pub fn svg_to_profiles(drawing: &SvgDrawing, target_unit: Unit) -> Result<Vec<Profile>, SvgError> {
    svg_to_profiles_with_report(drawing, target_unit).map(|(profiles, _)| profiles)
}

/// Convert a parsed `SvgDrawing` into closed 2D `Profile`s scaled into `target_unit`,
/// returning an explicit [`ProfileImportReport`] recording exact vs approximated entities.
pub fn svg_to_profiles_with_report(
    drawing: &SvgDrawing,
    target_unit: Unit,
) -> Result<(Vec<Profile>, ProfileImportReport), SvgError> {
    let scale = drawing.user_to_mm / mm_per(target_unit);
    let chord_tol = DEFAULT_PROFILE_CHORD_TOLERANCE_MM / mm_per(target_unit);
    let y_ref = drawing.view_box.map_or(0.0, |vb| vb[1] + vb[3]);
    let map_pt =
        |x: f64, y_down: f64| -> Point2 { Point2::new(x * scale, (y_ref - y_down) * scale) };

    let mut collector = ContourCollector::default();
    let mut report = ProfileImportReport::default();

    for entity in &drawing.entities {
        match entity {
            SvgEntity::Line { x1, y1, x2, y2 } => {
                let seg = Segment::Line {
                    from: map_pt(*x1, *y1),
                    to: map_pt(*x2, *y2),
                };
                collector
                    .push_open_segment(seg)
                    .map_err(SvgError::InvalidProfile)?;
                report.exact_entities += 1;
            }
            SvgEntity::Circle { cx, cy, r } => {
                collector
                    .push_circle(map_pt(*cx, *cy), *r * scale)
                    .map_err(SvgError::InvalidProfile)?;
                report.exact_entities += 1;
            }
            SvgEntity::Rect {
                x,
                y,
                width,
                height,
                rx,
                ry,
            } => {
                push_svg_rect(
                    &mut collector,
                    *x,
                    *y,
                    *width,
                    *height,
                    *rx,
                    *ry,
                    &map_pt,
                    scale,
                )?;
                report.exact_entities += 1;
            }
            SvgEntity::Polygon { points } => {
                if points.len() < 3 {
                    return Err(SvgError::InvalidProfile(
                        "<polygon> needs at least 3 points".to_owned(),
                    ));
                }
                let mut segs = Vec::with_capacity(points.len());
                for i in 0..points.len() {
                    let from = map_pt(points[i][0], points[i][1]);
                    let to = map_pt(
                        points[(i + 1) % points.len()][0],
                        points[(i + 1) % points.len()][1],
                    );
                    if from.distance(to) > 1e-9 * (1.0 + scale) {
                        segs.push(Segment::Line { from, to });
                    }
                }
                if segs.len() < 3 {
                    return Err(SvgError::InvalidProfile(
                        "<polygon> degenerates to fewer than 3 edges".to_owned(),
                    ));
                }
                collector
                    .push_closed_loop(segs)
                    .map_err(SvgError::InvalidProfile)?;
                report.exact_entities += 1;
            }
            SvgEntity::Polyline { points } => {
                if points.len() < 2 {
                    return Err(SvgError::InvalidProfile(
                        "<polyline> needs at least 2 points".to_owned(),
                    ));
                }
                let mapped: Vec<Point2> = points.iter().map(|p| map_pt(p[0], p[1])).collect();
                let max_coord = mapped
                    .iter()
                    .flat_map(|p| [p.x.abs(), p.y.abs()])
                    .fold(0.0f64, f64::max);
                let tol = 1e-6 * (1.0 + max_coord);
                let closes = mapped
                    .first()
                    .zip(mapped.last())
                    .is_some_and(|(a, b)| a.distance(*b) <= tol);
                let mut segs = Vec::new();
                for i in 0..mapped.len() - 1 {
                    if mapped[i].distance(mapped[i + 1]) > 1e-9 * (1.0 + max_coord) {
                        segs.push(Segment::Line {
                            from: mapped[i],
                            to: mapped[i + 1],
                        });
                    }
                }
                if closes && segs.len() >= 3 {
                    collector
                        .push_closed_loop(segs)
                        .map_err(SvgError::InvalidProfile)?;
                } else {
                    for seg in segs {
                        collector
                            .push_open_segment(seg)
                            .map_err(SvgError::InvalidProfile)?;
                    }
                }
                report.exact_entities += 1;
            }
            SvgEntity::Path { d } => {
                push_svg_path(&mut collector, d, &map_pt, scale, chord_tol, &mut report)?;
            }
        }
    }

    let profiles = collector
        .build_profiles()
        .map_err(SvgError::InvalidProfile)?;
    Ok((profiles, report))
}

#[allow(clippy::too_many_arguments)]
fn push_svg_rect(
    collector: &mut ContourCollector,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    rx_raw: f64,
    ry_raw: f64,
    map_pt: &dyn Fn(f64, f64) -> Point2,
    scale: f64,
) -> Result<(), SvgError> {
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return Err(SvgError::InvalidProfile(format!(
            "<rect> width and height must be positive, got ({w}, {h})"
        )));
    }
    if rx_raw < 0.0 || ry_raw < 0.0 {
        return Err(SvgError::InvalidProfile(
            "<rect> corner radius cannot be negative".to_owned(),
        ));
    }
    let rx = rx_raw.min(w * 0.5);
    let ry = ry_raw.min(h * 0.5);
    if rx == 0.0 && ry == 0.0 {
        // Screen Y-down rect corners; map_pt flips Y into CAD Y-up.
        let p0 = map_pt(x, y);
        let p1 = map_pt(x + w, y);
        let p2 = map_pt(x + w, y + h);
        let p3 = map_pt(x, y + h);
        let segs = vec![
            Segment::Line { from: p0, to: p1 },
            Segment::Line { from: p1, to: p2 },
            Segment::Line { from: p2, to: p3 },
            Segment::Line { from: p3, to: p0 },
        ];
        return collector
            .push_closed_loop(segs)
            .map_err(SvgError::InvalidProfile);
    }

    if (rx - ry).abs() > 1e-6 * rx.max(ry).max(1.0) {
        return Err(SvgError::Unsupported(format!(
            "elliptical <rect> corners (rx={rx}, ry={ry}) are not supported"
        )));
    }

    let r_svg = rx;
    let r = r_svg * scale;
    let x0 = x;
    let x1 = x + w;
    let y0 = y;
    let y1 = y + h;

    // Trace clockwise in SVG screen coordinates -> CCW in CAD Y-up coordinates.
    let mut segs = Vec::new();
    let add_line = |segs: &mut Vec<Segment>, a: (f64, f64), b: (f64, f64)| {
        let pa = map_pt(a.0, a.1);
        let pb = map_pt(b.0, b.1);
        if pa.distance(pb) > 1e-9 * (1.0 + scale) {
            segs.push(Segment::Line { from: pa, to: pb });
        }
    };
    let add_corner = |segs: &mut Vec<Segment>, c: (f64, f64), a: (f64, f64), b: (f64, f64)| {
        segs.push(Segment::Arc {
            centre: map_pt(c.0, c.1),
            radius: r,
            from: map_pt(a.0, a.1),
            to: map_pt(b.0, b.1),
            turn: Turn::Cw,
        });
    };

    // Top edge (left->right), top-right corner, right edge, bottom-right corner,
    // bottom edge, bottom-left corner, left edge, top-left corner.
    add_line(&mut segs, (x0 + r_svg, y0), (x1 - r_svg, y0));
    add_corner(
        &mut segs,
        (x1 - r_svg, y0 + r_svg),
        (x1 - r_svg, y0),
        (x1, y0 + r_svg),
    );
    add_line(&mut segs, (x1, y0 + r_svg), (x1, y1 - r_svg));
    add_corner(
        &mut segs,
        (x1 - r_svg, y1 - r_svg),
        (x1, y1 - r_svg),
        (x1 - r_svg, y1),
    );
    add_line(&mut segs, (x1 - r_svg, y1), (x0 + r_svg, y1));
    add_corner(
        &mut segs,
        (x0 + r_svg, y1 - r_svg),
        (x0 + r_svg, y1),
        (x0, y1 - r_svg),
    );
    add_line(&mut segs, (x0, y1 - r_svg), (x0, y0 + r_svg));
    add_corner(
        &mut segs,
        (x0 + r_svg, y0 + r_svg),
        (x0, y0 + r_svg),
        (x0 + r_svg, y0),
    );

    collector
        .push_closed_loop(segs)
        .map_err(SvgError::InvalidProfile)
}

fn push_svg_path(
    collector: &mut ContourCollector,
    d: &str,
    map_pt: &dyn Fn(f64, f64) -> Point2,
    scale: f64,
    chord_tol: f64,
    report: &mut ProfileImportReport,
) -> Result<(), SvgError> {
    let mut parser = PathDataParser::new(d);
    let mut cur = [0.0f64; 2];
    let mut sub_start = [0.0f64; 2];
    let mut has_subpath = false;
    let mut sub_segs: Vec<Segment> = Vec::new();
    let mut cmd: Option<char> = None;
    let mut last_cubic_ctrl: Option<[f64; 2]> = None;
    let mut last_quad_ctrl: Option<[f64; 2]> = None;

    let flush_subpath = |collector: &mut ContourCollector,
                         segs: &mut Vec<Segment>,
                         closed_cmd: bool,
                         cur_pt: [f64; 2],
                         start_pt: [f64; 2]|
     -> Result<(), SvgError> {
        if segs.is_empty() && !closed_cmd {
            return Ok(());
        }
        let p_cur = map_pt(cur_pt[0], cur_pt[1]);
        let p_start = map_pt(start_pt[0], start_pt[1]);
        let max_c = p_cur
            .x
            .abs()
            .max(p_cur.y.abs())
            .max(p_start.x.abs())
            .max(p_start.y.abs());
        let tol = 1e-6 * (1.0 + max_c);
        if closed_cmd {
            if p_cur.distance(p_start) > 1e-9 * (1.0 + max_c) {
                segs.push(Segment::Line {
                    from: p_cur,
                    to: p_start,
                });
            }
            if !segs.is_empty() {
                collector
                    .push_closed_loop(std::mem::take(segs))
                    .map_err(SvgError::InvalidProfile)?;
            }
        } else if p_cur.distance(p_start) <= tol && !segs.is_empty() {
            collector
                .push_closed_loop(std::mem::take(segs))
                .map_err(SvgError::InvalidProfile)?;
        } else {
            for seg in segs.drain(..) {
                collector
                    .push_open_segment(seg)
                    .map_err(SvgError::InvalidProfile)?;
            }
        }
        Ok(())
    };

    loop {
        parser.skip_ws_and_commas();
        if parser.is_eof() {
            break;
        }
        if let Some(ch) = parser.peek_command() {
            parser.advance();
            cmd = Some(ch);
            if ch == 'Z' || ch == 'z' {
                if has_subpath {
                    flush_subpath(collector, &mut sub_segs, true, cur, sub_start)?;
                    cur = sub_start;
                    has_subpath = false;
                }
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
                cmd = None;
                continue;
            }
        }
        let Some(active) = cmd else {
            return Err(SvgError::MalformedXml(format!(
                "SVG path `d` starts without command: `{d}`"
            )));
        };

        match active {
            'M' | 'm' => {
                let x = parser.read_number()?;
                let y = parser.read_number()?;
                if has_subpath {
                    flush_subpath(collector, &mut sub_segs, false, cur, sub_start)?;
                }
                let next = if active == 'm' {
                    [cur[0] + x, cur[1] + y]
                } else {
                    [x, y]
                };
                cur = next;
                sub_start = next;
                has_subpath = true;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
                // Implicit subsequent coordinate pairs after M/m are L/l.
                cmd = Some(if active == 'm' { 'l' } else { 'L' });
            }
            'L' | 'l' => {
                let x = parser.read_number()?;
                let y = parser.read_number()?;
                let next = if active == 'l' {
                    [cur[0] + x, cur[1] + y]
                } else {
                    [x, y]
                };
                let p0 = map_pt(cur[0], cur[1]);
                let p1 = map_pt(next[0], next[1]);
                if p0.distance(p1) > 1e-9 * (1.0 + scale) {
                    sub_segs.push(Segment::Line { from: p0, to: p1 });
                }
                report.exact_entities += 1;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
                cur = next;
            }
            'H' | 'h' => {
                let x = parser.read_number()?;
                let next = [if active == 'h' { cur[0] + x } else { x }, cur[1]];
                let p0 = map_pt(cur[0], cur[1]);
                let p1 = map_pt(next[0], next[1]);
                if p0.distance(p1) > 1e-9 * (1.0 + scale) {
                    sub_segs.push(Segment::Line { from: p0, to: p1 });
                }
                report.exact_entities += 1;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
                cur = next;
            }
            'V' | 'v' => {
                let y = parser.read_number()?;
                let next = [cur[0], if active == 'v' { cur[1] + y } else { y }];
                let p0 = map_pt(cur[0], cur[1]);
                let p1 = map_pt(next[0], next[1]);
                if p0.distance(p1) > 1e-9 * (1.0 + scale) {
                    sub_segs.push(Segment::Line { from: p0, to: p1 });
                }
                report.exact_entities += 1;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
                cur = next;
            }
            'A' | 'a' => {
                let rx = parser.read_number()?.abs();
                let ry = parser.read_number()?.abs();
                let _x_rot = parser.read_number()?;
                let large_arc = parser.read_flag()?;
                let sweep_flag = parser.read_flag()?;
                let x = parser.read_number()?;
                let y = parser.read_number()?;
                let next = if active == 'a' {
                    [cur[0] + x, cur[1] + y]
                } else {
                    [x, y]
                };
                let p0 = map_pt(cur[0], cur[1]);
                let p1 = map_pt(next[0], next[1]);
                if p0.distance(p1) > 1e-9 * (1.0 + scale) {
                    if rx == 0.0 || ry == 0.0 {
                        sub_segs.push(Segment::Line { from: p0, to: p1 });
                    } else {
                        if (rx - ry).abs() > 1e-6 * rx.max(ry).max(1.0) {
                            return Err(SvgError::Unsupported(format!(
                                "elliptical SVG path arc (rx={rx}, ry={ry}) is not supported"
                            )));
                        }
                        let arc =
                            svg_arc_to_cad_segment(p0, p1, rx * scale, large_arc, sweep_flag)?;
                        sub_segs.push(arc);
                    }
                }
                report.exact_entities += 1;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
                cur = next;
            }
            'C' | 'c' => {
                let x1 = parser.read_number()?;
                let y1 = parser.read_number()?;
                let x2 = parser.read_number()?;
                let y2 = parser.read_number()?;
                let x = parser.read_number()?;
                let y = parser.read_number()?;
                let (c1, c2, next) = if active == 'c' {
                    (
                        [cur[0] + x1, cur[1] + y1],
                        [cur[0] + x2, cur[1] + y2],
                        [cur[0] + x, cur[1] + y],
                    )
                } else {
                    ([x1, y1], [x2, y2], [x, y])
                };
                push_flattened_cubic(
                    &mut sub_segs,
                    map_pt(cur[0], cur[1]),
                    map_pt(c1[0], c1[1]),
                    map_pt(c2[0], c2[1]),
                    map_pt(next[0], next[1]),
                    chord_tol,
                    scale,
                );
                report.approximated = true;
                report.chord_tolerance = Some(chord_tol);
                report.approximated_entities += 1;
                last_cubic_ctrl = Some(c2);
                last_quad_ctrl = None;
                cur = next;
            }
            'S' | 's' => {
                let x2 = parser.read_number()?;
                let y2 = parser.read_number()?;
                let x = parser.read_number()?;
                let y = parser.read_number()?;
                let c1 = match last_cubic_ctrl {
                    Some(prev) => [2.0 * cur[0] - prev[0], 2.0 * cur[1] - prev[1]],
                    None => cur,
                };
                let (c2, next) = if active == 's' {
                    ([cur[0] + x2, cur[1] + y2], [cur[0] + x, cur[1] + y])
                } else {
                    ([x2, y2], [x, y])
                };
                push_flattened_cubic(
                    &mut sub_segs,
                    map_pt(cur[0], cur[1]),
                    map_pt(c1[0], c1[1]),
                    map_pt(c2[0], c2[1]),
                    map_pt(next[0], next[1]),
                    chord_tol,
                    scale,
                );
                report.approximated = true;
                report.chord_tolerance = Some(chord_tol);
                report.approximated_entities += 1;
                last_cubic_ctrl = Some(c2);
                last_quad_ctrl = None;
                cur = next;
            }
            'Q' | 'q' => {
                let x1 = parser.read_number()?;
                let y1 = parser.read_number()?;
                let x = parser.read_number()?;
                let y = parser.read_number()?;
                let (q1, next) = if active == 'q' {
                    ([cur[0] + x1, cur[1] + y1], [cur[0] + x, cur[1] + y])
                } else {
                    ([x1, y1], [x, y])
                };
                push_flattened_quadratic(
                    &mut sub_segs,
                    map_pt(cur[0], cur[1]),
                    map_pt(q1[0], q1[1]),
                    map_pt(next[0], next[1]),
                    chord_tol,
                    scale,
                );
                report.approximated = true;
                report.chord_tolerance = Some(chord_tol);
                report.approximated_entities += 1;
                last_quad_ctrl = Some(q1);
                last_cubic_ctrl = None;
                cur = next;
            }
            'T' | 't' => {
                let x = parser.read_number()?;
                let y = parser.read_number()?;
                let q1 = match last_quad_ctrl {
                    Some(prev) => [2.0 * cur[0] - prev[0], 2.0 * cur[1] - prev[1]],
                    None => cur,
                };
                let next = if active == 't' {
                    [cur[0] + x, cur[1] + y]
                } else {
                    [x, y]
                };
                push_flattened_quadratic(
                    &mut sub_segs,
                    map_pt(cur[0], cur[1]),
                    map_pt(q1[0], q1[1]),
                    map_pt(next[0], next[1]),
                    chord_tol,
                    scale,
                );
                report.approximated = true;
                report.chord_tolerance = Some(chord_tol);
                report.approximated_entities += 1;
                last_quad_ctrl = Some(q1);
                last_cubic_ctrl = None;
                cur = next;
            }
            other => {
                return Err(SvgError::Unsupported(format!(
                    "unsupported SVG path command `{other}`"
                )));
            }
        }
    }

    if has_subpath {
        flush_subpath(collector, &mut sub_segs, false, cur, sub_start)?;
    }
    Ok(())
}

fn push_flattened_quadratic(
    out: &mut Vec<Segment>,
    p0: Point2,
    q1: Point2,
    p2: Point2,
    chord_tol: f64,
    scale: f64,
) {
    // Exact degree elevation of quadratic Bezier (p0, q1, p2) to cubic (p0, c1, c2, p2).
    let c1 = Point2::new(
        p0.x + (2.0 / 3.0) * (q1.x - p0.x),
        p0.y + (2.0 / 3.0) * (q1.y - p0.y),
    );
    let c2 = Point2::new(
        p2.x + (2.0 / 3.0) * (q1.x - p2.x),
        p2.y + (2.0 / 3.0) * (q1.y - p2.y),
    );
    push_flattened_cubic(out, p0, c1, c2, p2, chord_tol, scale);
}

fn push_flattened_cubic(
    out: &mut Vec<Segment>,
    p0: Point2,
    p1: Point2,
    p2: Point2,
    p3: Point2,
    chord_tol: f64,
    scale: f64,
) {
    let mut pts = vec![p0];
    subdivide_cubic(p0, p1, p2, p3, chord_tol, 0, &mut pts);
    let min_len = 1e-9 * (1.0 + scale);
    let mut prev = pts[0];
    for &pt in &pts[1..] {
        if prev.distance(pt) > min_len {
            out.push(Segment::Line { from: prev, to: pt });
            prev = pt;
        }
    }
    if prev.distance(p3) > min_len {
        out.push(Segment::Line { from: prev, to: p3 });
    }
}

fn subdivide_cubic(
    p0: Point2,
    p1: Point2,
    p2: Point2,
    p3: Point2,
    chord_tol: f64,
    depth: usize,
    pts: &mut Vec<Point2>,
) {
    let d1 = point_to_segment_distance(p1, p0, p3);
    let d2 = point_to_segment_distance(p2, p0, p3);
    if d1.max(d2) <= chord_tol || depth >= MAX_BEZIER_DEPTH {
        pts.push(p3);
        return;
    }
    let m01 = midpoint(p0, p1);
    let m12 = midpoint(p1, p2);
    let m23 = midpoint(p2, p3);
    let m012 = midpoint(m01, m12);
    let m123 = midpoint(m12, m23);
    let mid = midpoint(m012, m123);
    subdivide_cubic(p0, m01, m012, mid, chord_tol, depth + 1, pts);
    subdivide_cubic(mid, m123, m23, p3, chord_tol, depth + 1, pts);
}

fn midpoint(a: Point2, b: Point2) -> Point2 {
    Point2::new(0.5 * (a.x + b.x), 0.5 * (a.y + b.y))
}

fn point_to_segment_distance(p: Point2, a: Point2, b: Point2) -> f64 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len_sq = dx * dx + dy * dy;
    if len_sq <= 1e-24 {
        return p.distance(a);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len_sq).clamp(0.0, 1.0);
    let proj = Point2::new(a.x + t * dx, a.y + t * dy);
    p.distance(proj)
}

/// Convert SVG endpoint-parameterized arc in Y-up CAD points to a `Segment::Arc`.
///
/// In SVG Y-down coordinates, `sweep_flag == false` (`0`) corresponds to `Turn::Ccw`
/// in Y-up engineering space, and `sweep_flag == true` (`1`) corresponds to `Turn::Cw`.
fn svg_arc_to_cad_segment(
    from: Point2,
    to: Point2,
    radius: f64,
    large_arc: bool,
    sweep_flag: bool,
) -> Result<Segment, SvgError> {
    if !radius.is_finite() || radius <= 0.0 {
        return Err(SvgError::InvalidProfile(format!(
            "SVG arc radius must be positive, got {radius}"
        )));
    }
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let d = dx.hypot(dy);
    if d <= 1e-12 {
        return Err(SvgError::InvalidProfile(
            "degenerate zero-chord SVG arc".to_owned(),
        ));
    }
    let half_d = 0.5 * d;
    if radius + 1e-6 * half_d.max(1.0) < half_d {
        return Err(SvgError::InvalidProfile(format!(
            "SVG arc radius {radius} is too small for chord length {d}"
        )));
    }
    let r = radius.max(half_d);
    let h = (r * r - half_d * half_d).max(0.0).sqrt();
    let mid_x = 0.5 * (from.x + to.x);
    let mid_y = 0.5 * (from.y + to.y);
    let nx = -dy / d;
    let ny = dx / d;

    let turn = if sweep_flag { Turn::Cw } else { Turn::Ccw };
    // For CCW: small arc center is to the left (+n), large arc is to the right (-n).
    // For CW: small arc center is to the right (-n), large arc is to the left (+n).
    let sign = match (turn, large_arc) {
        (Turn::Ccw, false) | (Turn::Cw, true) => 1.0,
        (Turn::Ccw, true) | (Turn::Cw, false) => -1.0,
    };
    let centre = Point2::new(mid_x + sign * h * nx, mid_y + sign * h * ny);
    Ok(Segment::Arc {
        centre,
        radius: r,
        from,
        to,
        turn,
    })
}

fn resolve_user_to_mm(
    width_mm: Option<f64>,
    height_mm: Option<f64>,
    view_box: Option<[f64; 4]>,
) -> Result<f64, SvgError> {
    match (width_mm, height_mm, view_box) {
        (Some(w_mm), Some(h_mm), Some(vb)) => {
            if vb[2] <= 0.0 || vb[3] <= 0.0 {
                return Err(SvgError::MalformedXml(
                    "SVG `viewBox` width and height must be positive".to_owned(),
                ));
            }
            let sx = w_mm / vb[2];
            let sy = h_mm / vb[3];
            if (sx - sy).abs() > 1e-3 * sx.max(sy).max(1.0) {
                return Err(SvgError::Unsupported(
                    "non-uniform SVG viewBox aspect ratio is not supported".to_owned(),
                ));
            }
            Ok(sx)
        }
        (Some(w_mm), None, Some(vb)) => {
            if vb[2] <= 0.0 {
                return Err(SvgError::MalformedXml(
                    "SVG `viewBox` width must be positive".to_owned(),
                ));
            }
            Ok(w_mm / vb[2])
        }
        (None, Some(h_mm), Some(vb)) => {
            if vb[3] <= 0.0 {
                return Err(SvgError::MalformedXml(
                    "SVG `viewBox` height must be positive".to_owned(),
                ));
            }
            Ok(h_mm / vb[3])
        }
        _ => Ok(MM_PER_PX),
    }
}

fn parse_css_length_mm(raw: &str) -> Result<f64, SvgError> {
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
    let v: f64 = num_str
        .trim()
        .parse()
        .map_err(|_| SvgError::MalformedXml(format!("invalid SVG length `{raw}`")))?;
    if !v.is_finite() {
        return Err(SvgError::MalformedXml(format!(
            "non-finite SVG length `{raw}`"
        )));
    }
    Ok(v * factor)
}

fn parse_user_coord(raw: Option<&String>, user_to_mm: f64, default: f64) -> Result<f64, SvgError> {
    let Some(raw) = raw else {
        return Ok(default);
    };
    let s = raw.trim();
    let has_unit = ["mm", "cm", "in", "pt", "pc", "px", "m"]
        .iter()
        .any(|u| s.ends_with(u));
    if has_unit {
        let mm = parse_css_length_mm(s)?;
        return Ok(mm / user_to_mm);
    }
    let v: f64 = s
        .parse()
        .map_err(|_| SvgError::MalformedXml(format!("invalid SVG coordinate `{raw}`")))?;
    if !v.is_finite() {
        return Err(SvgError::MalformedXml(format!(
            "non-finite SVG coordinate `{raw}`"
        )));
    }
    Ok(v)
}

fn parse_view_box(raw: &str) -> Result<[f64; 4], SvgError> {
    let nums: Vec<f64> = raw
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.parse::<f64>()
                .map_err(|_| SvgError::MalformedXml(format!("invalid viewBox number `{s}`")))
        })
        .collect::<Result<_, _>>()?;
    let [x, y, w, h] = nums.as_slice() else {
        return Err(SvgError::MalformedXml(format!(
            "viewBox must have 4 numbers, got `{raw}`"
        )));
    };
    if !x.is_finite() || !y.is_finite() || !w.is_finite() || !h.is_finite() {
        return Err(SvgError::MalformedXml("non-finite viewBox".to_owned()));
    }
    Ok([*x, *y, *w, *h])
}

fn parse_points_list(raw: &str) -> Result<Vec<[f64; 2]>, SvgError> {
    let mut parser = PathDataParser::new(raw);
    let mut pts = Vec::new();
    loop {
        parser.skip_ws_and_commas();
        if parser.is_eof() {
            break;
        }
        let x = parser.read_number()?;
        let y = parser.read_number()?;
        pts.push([x, y]);
    }
    Ok(pts)
}

struct PathDataParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> PathDataParser<'a> {
    fn new(s: &'a str) -> Self {
        Self {
            bytes: s.as_bytes(),
            pos: 0,
        }
    }

    fn is_eof(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn skip_ws_and_commas(&mut self) {
        while self.pos < self.bytes.len()
            && (self.bytes[self.pos].is_ascii_whitespace() || self.bytes[self.pos] == b',')
        {
            self.pos += 1;
        }
    }

    fn peek_command(&self) -> Option<char> {
        let b = *self.bytes.get(self.pos)?;
        if b.is_ascii_alphabetic() {
            Some(b as char)
        } else {
            None
        }
    }

    fn advance(&mut self) {
        self.pos += 1;
    }

    fn read_flag(&mut self) -> Result<bool, SvgError> {
        self.skip_ws_and_commas();
        let Some(&b) = self.bytes.get(self.pos) else {
            return Err(SvgError::MalformedXml(
                "unexpected end of SVG path arc".to_owned(),
            ));
        };
        self.pos += 1;
        match b {
            b'0' => Ok(false),
            b'1' => Ok(true),
            other => Err(SvgError::MalformedXml(format!(
                "expected SVG arc flag `0` or `1`, got `{}`",
                other as char
            ))),
        }
    }

    fn read_number(&mut self) -> Result<f64, SvgError> {
        self.skip_ws_and_commas();
        let start = self.pos;
        if matches!(self.bytes.get(self.pos), Some(b'+' | b'-')) {
            self.pos += 1;
        }
        let mut saw_digit = false;
        while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
            saw_digit = true;
            self.pos += 1;
        }
        if self.bytes.get(self.pos) == Some(&b'.') {
            self.pos += 1;
            while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                saw_digit = true;
                self.pos += 1;
            }
        }
        if !saw_digit {
            return Err(SvgError::MalformedXml(
                "expected number in SVG coordinate data".to_owned(),
            ));
        }
        if matches!(self.bytes.get(self.pos), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.bytes.get(self.pos), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let exp_start = self.pos;
            while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == exp_start {
                return Err(SvgError::MalformedXml(
                    "malformed exponent in SVG number".to_owned(),
                ));
            }
        }
        let slice = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| SvgError::MalformedXml("non-UTF-8 SVG number".to_owned()))?;
        let val: f64 = slice
            .parse()
            .map_err(|_| SvgError::MalformedXml(format!("invalid SVG number `{slice}`")))?;
        if !val.is_finite() {
            return Err(SvgError::MalformedXml("non-finite SVG number".to_owned()));
        }
        Ok(val)
    }
}
